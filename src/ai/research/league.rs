//! 同一副牌穷举四个座位上两种策略的 16 种配置。每条比较只替换一家的策略。
use super::capture::Capture;
use super::defense::{Pick, Policy};
use super::*;
use crate::{RULESET, Rules, parse};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Config {
    ruleset: String,
    #[serde(default, deserialize_with = "Rules::read_object")]
    rules: Rules,
    baseline: Profile,
    candidate: Profile,
    wall_seeds: Vec<String>,
    bot_seed: String,
    #[serde(default)]
    previous_jin_ding: Option<Seat>,
    #[serde(default = "one")]
    workers: usize,
    #[serde(default = "one")]
    capture_per_tag: usize,
    #[serde(default)]
    records: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    defense: Option<Experiment>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Experiment {
    #[serde(default)]
    baseline: Policy,
    candidate: Policy,
    #[serde(default = "defense::samples")]
    probe_samples: usize,
}

#[derive(Serialize, Clone)]
struct Attempt {
    seat: Seat,
    rev: u64,
    policy: Policy,
    original: tiles::Tile,
    pick: Pick,
    shanten: i8,
    #[serde(skip_serializing_if = "Option::is_none")]
    response: Option<Value>,
}

impl Config {
    fn players(&self, mask: usize) -> Players {
        SEATS.map(|s| {
            if mask & (1 << s.index()) == 0 {
                self.baseline
            } else {
                self.candidate
            }
        })
    }
}

#[derive(Serialize)]
struct Table {
    lineup: String,
    rev: u64,
    results: Seats<ResultRow>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    attempts: Vec<Attempt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    record: Option<Value>,
}

#[derive(Serialize)]
struct Wall {
    wall_seed: String,
    dealer: Seat,
    tables: Vec<Table>,
    quality: Quality,
    #[serde(skip)]
    capture: Capture,
}

fn play_wall(cfg: &Config, index: usize) -> Result<Wall> {
    let wall_seed = cfg.wall_seeds[index].clone();
    let dealer = SEATS[index % 4];
    let mut tables = BTreeMap::new();
    let mut quality = Quality::default();
    let mut capture = Capture::default();
    let mut rng = tiles::stream_rng(&cfg.bot_seed, 0x4341_5054_0000_0000 | index as u64)?;
    let initial = Game::create(
        &json!({"game_id":"study","ruleset":RULESET,"rules":cfg.rules,"dealer":dealer,
        "previous_jin_ding":cfg.previous_jin_ding,"setup":{"kind":"seeded","shuffle":tiles::SHUFFLE,"seed":wall_seed}}),
    )?;
    // 防守对照的基础 L5 完全相同。各配桌在第一次改打前共享同一条确定性路径。
    // 仅在出牌阶段分叉，响应仍由四家分别用自己的视角选择，按正常裁判顺序合并。
    type Fork = (Game, Vec<usize>, Option<(Seat, Action)>);
    let mut pending: Vec<Fork> = if cfg.defense.is_some() {
        vec![(initial, (0..16).collect(), None)]
    } else {
        (0..16)
            .rev()
            .map(|m| (initial.clone(), vec![m], None))
            .collect()
    };
    let mut logs: [Vec<Attempt>; 16] = std::array::from_fn(|_| Vec::new());
    while let Some((mut game, mut masks, force)) = pending.pop() {
        let driver = Driver {
            players: cfg.players(masks[0]),
            seed: &cfg.bot_seed,
            limit: 1024,
        };
        let q = driver.play(
            &mut game,
            force.as_ref().map(|(s, a)| (*s, a)),
            &mut |g, input, eval, action| {
                let mut extra = vec![];
                let mut actions = [action.clone(), action.clone()];
                let bit = 1 << input.seat.index();
                if let Some(ex) = &cfg.defense
                    && let Some(plan) = defense::analyze(
                        input,
                        eval,
                        action,
                        &cfg.bot_seed,
                        ex.probe_samples,
                        false,
                    )?
                {
                    quality.response_trials += plan.response_trials;
                    quality.review_pairs += plan.review_pairs;
                    quality.truncated_reviews += usize::from(plan.truncated);
                    extra.push("weak_hand");
                    if plan.small_raw.is_some() {
                        extra.push("small_raw");
                    }
                    if plan.small.is_some() {
                        extra.push("small");
                    }
                    if plan.feed.is_some() {
                        extra.push("feed");
                    }
                    for (k, policy) in [ex.baseline, ex.candidate].into_iter().enumerate() {
                        let pick = plan.pick(policy);
                        actions[k] = pick.action();
                        if pick.tile != plan.standard.tile {
                            for &mask in masks.iter().filter(|&&m| usize::from(m & bit != 0) == k) {
                                logs[mask].push(Attempt {
                                    seat: input.seat,
                                    rev: input.rev,
                                    policy,
                                    original: plan.standard.tile,
                                    shanten: plan.shanten,
                                    pick: pick.clone(),
                                    response: None,
                                });
                            }
                        }
                    }
                }
                for &mask in &masks {
                    let selected = &actions[usize::from(mask & bit != 0)];
                    capture.observe(
                        input,
                        (eval, &extra),
                        selected,
                        mask,
                        &mut rng,
                        cfg.capture_per_tag != 0,
                    );
                }
                let first = usize::from(masks[0] & bit != 0);
                if actions[0] != actions[1] {
                    let mut fork = vec![];
                    masks.retain(|&m| {
                        let keep = usize::from(m & bit != 0) == first;
                        if !keep {
                            fork.push(m)
                        }
                        keep
                    });
                    if !fork.is_empty() {
                        pending.push((
                            g.clone(),
                            fork,
                            Some((input.seat, actions[1 - first].clone())),
                        ));
                    }
                }
                Ok(actions[first].clone())
            },
        )?;
        quality.add(&q);
        if !game.ended() {
            return Err(error("UNFINISHED", "内战未终局，整组不参与评估"));
        }
        let outcome = game.summary()["outcome"].take();
        let load = json!({"game_id":"verify","record":game.export()});
        for mask in masks {
            let replay = Game::load(&load)?;
            if replay.rev != game.rev || replay.summary()["outcome"] != outcome {
                return Err(error("REPLAY_MISMATCH", "内战回放与原始结算不一致"));
            }
            let results = SEATS
                .into_iter()
                .map(|s| Ok((s, ResultRow::read(&game, &outcome, s)?)))
                .collect::<Result<_>>()?;
            let mut attempts = std::mem::take(&mut logs[mask]);
            for a in &mut attempts {
                let step = &load["record"]["steps"][a.rev as usize + 1];
                let event = step["events"]
                    .as_array()
                    .and_then(|es| es.iter().find(|e| e["type"] == "window_closed"))
                    .ok_or_else(|| error("REPLAY_MISMATCH", "改打后缺少响应窗口"))?;
                a.response = event["chosen"].as_object().map(|_| event["chosen"].clone());
            }
            let lineup = SEATS
                .into_iter()
                .map(|s| {
                    if mask & (1 << s.index()) == 0 {
                        'A'
                    } else {
                        'B'
                    }
                })
                .collect();
            tables.insert(
                mask,
                Table {
                    lineup,
                    rev: game.rev,
                    results,
                    attempts,
                    record: cfg.records.then(|| load["record"].clone()),
                },
            );
        }
    }
    Ok(Wall {
        wall_seed,
        dealer,
        tables: tables.into_values().collect(),
        quality,
        capture,
    })
}

// 以每个目标座位每副的实际改打为分母。一次选择最多有一个获胜响应。
#[derive(Default, Serialize)]
struct Intervention {
    hands: usize,
    attempts: usize,
    hits: usize,
    target_hits: usize,
    cheap: usize,
    target_cheap: usize,
    free: usize,
    heavy: usize,
    target_claims: usize,
    paid: i64,
}

impl Intervention {
    fn observe(&mut self, t: &Table, s: Seat) {
        let before = self.attempts;
        for a in t.attempts.iter().filter(|a| a.seat == s) {
            self.attempts += 1;
            let Some(response) = &a.response else {
                continue;
            };
            let target = a.pick.target.is_some_and(|w| response["seat"] == w.name());
            if response["action"]["type"] != "hu" {
                self.target_claims += usize::from(target);
                continue;
            }
            let paid = -t.results[&s].result.hu_delta.0;
            self.hits += 1;
            self.target_hits += usize::from(target);
            self.cheap += usize::from(paid <= defense::SMALL);
            self.target_cheap += usize::from(target && paid <= defense::SMALL);
            self.free += usize::from(paid == 0);
            self.heavy += usize::from(paid >= defense::LARGE);
            self.paid += paid;
        }
        self.hands += usize::from(self.attempts > before);
    }
    fn report(&self) -> Value {
        let mut value = json!(self);
        value["paid"] = json!(Points(self.paid));
        value["target_cheap_rate"] =
            json!((self.attempts > 0).then(|| self.target_cheap as f64 / self.attempts as f64));
        value["heavy_rate"] =
            json!((self.attempts > 0).then(|| self.heavy as f64 / self.attempts as f64));
        value
    }
}

fn summary(walls: &[Wall], seed: &str, experiment: bool) -> Result<Value> {
    let mut compositions = vec![];
    for count in 0..=4 {
        let mut sides = [vec![], vec![]];
        let mut games = 0;
        for wall in walls {
            for (mask, table) in wall.tables.iter().enumerate() {
                if mask.count_ones() != count {
                    continue;
                }
                games += 1;
                for s in SEATS {
                    sides[(mask >> s.index()) & 1].push(&table.results[&s]);
                }
            }
        }
        compositions.push(json!({"candidates":count,"games":games,
            "baseline":outcomes(&sides[0]),"candidate":outcomes(&sides[1])}));
    }
    let mut effects = vec![];
    for others in 0..4 {
        let mut totals = vec![];
        let mut before = vec![];
        let mut after = vec![];
        let mut changed = 0;
        let mut actions = [Intervention::default(), Intervention::default()];
        let (mut lost_wins, mut gained_wins, mut avoided, mut added, mut changed_walls) =
            (0, 0, 0, 0, 0);
        for wall in walls {
            let mut sum = 0;
            let prior_changes = changed;
            for (mask, table) in wall.tables.iter().enumerate() {
                if mask.count_ones() != others {
                    continue;
                }
                for s in SEATS {
                    let bit = 1 << s.index();
                    if mask & bit != 0 {
                        continue;
                    }
                    let a = &table.results[&s];
                    let b = &wall.tables[mask | bit].results[&s];
                    actions[0].observe(table, s);
                    actions[1].observe(&wall.tables[mask | bit], s);
                    lost_wins +=
                        usize::from(a.result.winner == Some(s) && b.result.winner != Some(s));
                    gained_wins +=
                        usize::from(a.result.winner != Some(s) && b.result.winner == Some(s));
                    let big = |r: &ResultRow| r.result.hu_delta.0 <= -defense::LARGE;
                    avoided += usize::from(big(a) && !big(b));
                    added += usize::from(!big(a) && big(b));
                    before.push(a);
                    after.push(b);
                    let delta = b.result.net.0 - a.result.net.0;
                    changed += usize::from(delta != 0);
                    sum += delta;
                }
            }
            changed_walls += usize::from(changed > prior_changes);
            totals.push(sum);
        }
        let contrast = paired(
            &totals,
            before.len() / walls.len(),
            seed,
            0x4c45_4147_0000_0000,
            walls
                .iter()
                .all(|w| w.quality.fallbacks == 0 && w.quality.truncated_reviews == 0),
        )?;
        let mut effect = json!({"other_candidates":others,"changed_net":changed,"paired":contrast,
            "baseline":outcomes(&before),"candidate":outcomes(&after)});
        if experiment {
            effect["interventions"] = json!({"baseline":actions[0].report(),"candidate":actions[1].report(),
                "changed_walls":changed_walls,"lost_wins":lost_wins,"gained_wins":gained_wins,
                "avoided_large":avoided,"added_large":added});
        }
        effects.push(effect);
    }
    Ok(json!({"compositions":compositions,"effects":effects,"unit":"wall_seed"}))
}

pub(crate) fn self_play(p: &Value) -> Result<Value> {
    let cfg: Config = parse(p)?;
    if cfg.ruleset != RULESET || !p["baseline"].is_object() || !p["candidate"].is_object() {
        return Err(invalid("内战需要当前规则集和两种策略对象"));
    }
    validate(&cfg.players(1))?;
    if let Some(ex) = &cfg.defense {
        defense::check(ex.probe_samples)?;
        if cfg.baseline != cfg.candidate {
            return Err(invalid("防守对照需要相同的基础 L5 配置"));
        }
    }
    tiles::validate_seed(&cfg.bot_seed)?;
    let mut seen = BTreeSet::new();
    for s in &cfg.wall_seeds {
        tiles::validate_seed(s)?;
        if !seen.insert(s) {
            return Err(invalid("内战牌墙种子不能重复"));
        }
    }
    if seen.is_empty() {
        return Err(invalid("内战至少需要一个牌墙种子"));
    }
    let mut walls = parallel(seen.len(), cfg.workers, |i| play_wall(&cfg, i))?;
    let mut quality = Quality::default();
    let mut counts = BTreeMap::<_, usize>::new();
    let mut picks = BTreeMap::<_, Vec<_>>::new();
    for (i, wall) in walls.iter_mut().enumerate() {
        quality.add(&wall.quality);
        let capture = std::mem::take(&mut wall.capture);
        for (tag, n) in capture.counts {
            *counts.entry(tag).or_default() += n;
        }
        for (tag, (priority, ex)) in capture.examples {
            picks.entry(tag).or_default().push((priority, i, ex));
        }
    }
    let mut examples = vec![];
    for (tag, mut entries) in picks {
        entries.sort_by_key(|e| e.0);
        for (priority, i, mut ex) in entries.into_iter().take(cfg.capture_per_tag) {
            let sample = tiles::derive_seed(&cfg.bot_seed, priority)?;
            let mask = ex["mask"].as_u64().unwrap() as usize;
            let params = json!({"position":ex["position"].take(),"actions":ex["actions"].take(),
                "players":cfg.players(mask),"sample_seed":sample,"samples":8,"workers":cfg.workers});
            let mut example = json!({"tag":tag,"wall_index":i,"lineup":walls[i].tables[mask].lineup,"rev":ex["rev"],"seat":ex["seat"],"selected":ex["selected"],
                "request":{"v":1,"id":format!("{tag}-{i}"),"method":"research.branch","params":params}});
            if let Some(exp) = &cfg.defense
                && matches!(tag, "weak_hand" | "small" | "small_raw" | "feed")
            {
                example["diagnose"] = json!({"v":1,"id":format!("check-{tag}-{i}"),"method":"research.defense","params":{
                    "profile":cfg.baseline,"bot_seed":cfg.bot_seed,"rev":ex["rev"],
                    "probe_samples":exp.probe_samples,"position":params["position"]}});
            }
            examples.push(example);
        }
    }
    let summary = summary(&walls, &cfg.bot_seed, cfg.defense.is_some())?;
    Ok(
        json!({"status":"ok","version":VERSION,"config":cfg,"mode":"l5_peers",
        "games":walls.len()*16,"verified_replays":walls.len()*16,"quality":quality,
        "summary":summary,"opportunities":counts,"examples":examples,"walls":walls}),
    )
}
