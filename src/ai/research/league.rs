//! 同一副牌穷举四个座位上两种策略的 16 种配置。每条比较只替换一家的策略。
use super::capture::Capture;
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
    let mut tables = Vec::new();
    let mut quality = Quality::default();
    let mut capture = Capture::default();
    let mut rng = tiles::stream_rng(&cfg.bot_seed, 0x4341_5054_0000_0000 | index as u64)?;
    let initial = Game::create(
        &json!({"game_id":"study","ruleset":RULESET,"rules":cfg.rules,"dealer":dealer,
        "previous_jin_ding":cfg.previous_jin_ding,"setup":{"kind":"seeded","shuffle":tiles::SHUFFLE,"seed":wall_seed}}),
    )?;
    for mask in 0..16 {
        let players = cfg.players(mask);
        let mut game = initial.clone();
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
        let driver = Driver {
            players,
            seed: &cfg.bot_seed,
            limit: 1024,
        };
        let q = driver.play(&mut game, None, &mut |input, eval, action| {
            capture.observe(
                input,
                eval,
                action,
                mask,
                &mut rng,
                cfg.capture_per_tag != 0,
            )
        })?;
        quality.add(&q);
        if !game.ended() {
            return Err(error("UNFINISHED", "内战未终局，整组不参与评估"));
        }
        let outcome = game.summary()["outcome"].take();
        let mut load = json!({"game_id":"verify","record":game.export()});
        let replay = Game::load(&load)?;
        if replay.rev != game.rev || replay.summary()["outcome"] != outcome {
            return Err(error("REPLAY_MISMATCH", "内战回放与原始结算不一致"));
        }
        let results = SEATS
            .into_iter()
            .map(|s| Ok((s, ResultRow::read(&game, &outcome, s)?)))
            .collect::<Result<_>>()?;
        tables.push(Table {
            lineup,
            rev: game.rev,
            results,
            record: cfg.records.then(|| load["record"].take()),
        });
    }
    Ok(Wall {
        wall_seed,
        dealer,
        tables,
        quality,
        capture,
    })
}

fn summary(walls: &[Wall], seed: &str) -> Result<Value> {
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
        for wall in walls {
            let mut sum = 0;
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
                    before.push(a);
                    after.push(b);
                    let delta = b.result.net.0 - a.result.net.0;
                    changed += usize::from(delta != 0);
                    sum += delta;
                }
            }
            totals.push(sum);
        }
        let contrast = paired(
            &totals,
            before.len() / walls.len(),
            seed,
            0x4c45_4147_0000_0000,
            walls.iter().all(|w| w.quality.fallbacks == 0),
        )?;
        effects.push(
            json!({"other_candidates":others,"changed_net":changed,"paired":contrast,
            "baseline":outcomes(&before),"candidate":outcomes(&after)}),
        );
    }
    Ok(json!({"compositions":compositions,"effects":effects,"unit":"wall_seed"}))
}

pub(crate) fn self_play(p: &Value) -> Result<Value> {
    let cfg: Config = parse(p)?;
    if cfg.ruleset != RULESET || !p["baseline"].is_object() || !p["candidate"].is_object() {
        return Err(invalid("内战需要当前规则集和两种策略对象"));
    }
    validate(&cfg.players(1))?;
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
            examples.push(json!({"tag":tag,"wall_index":i,"lineup":walls[i].tables[mask].lineup,"rev":ex["rev"],"seat":ex["seat"],"selected":ex["selected"],
                "request":{"v":1,"id":format!("{tag}-{i}"),"method":"research.branch","params":params}}));
        }
    }
    let summary = summary(&walls, &cfg.bot_seed)?;
    Ok(
        json!({"status":"ok","version":VERSION,"config":cfg,"mode":"l5_peers",
        "games":walls.len()*16,"verified_replays":walls.len()*16,"quality":quality,
        "summary":summary,"opportunities":counts,"examples":examples,"walls":walls}),
    )
}
