//! M3：真实 L2 对局中按墙抽取机会。从行动者视角重新分配未知牌，
//! 同一个假设世界和机器人随机流各走两条分支，按原始牌墙重抽置信区间。
use crate::{
    RULESET, Result, Value,
    ai::{
        Candidate, DecisionInput, Evaluation, Profile, Reason, Strategy, research::parallel,
        sampling::Sampler,
    },
    error,
    game::Game,
    invalid,
    model::*,
    parse,
    score::{self, Outcome, SeatResult},
    stats, tiles,
};
use rand_core::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
struct Config {
    wall_start: u64,
    walls: usize,
    bot_seed: u64,
    sample_seed: u64,
    positions: usize,
    samples: u32,
    workers: usize,
    max_wall_left: usize,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    stop_loss: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            wall_start: 9100001,
            walls: 128,
            bot_seed: 9200001,
            sample_seed: 9300001,
            positions: 16,
            samples: 8,
            workers: 8,
            max_wall_left: 60,
            stop_loss: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Test {
    Pi,
    Lai,
    Pass,
    Defense,
    Small,
}

const TESTS: [(Test, &str); 5] = [
    (Test::Pi, "keep_pi"),
    (Test::Lai, "keep_lai"),
    (Test::Pass, "pass_hu"),
    (Test::Defense, "defense"),
    (Test::Small, "small"),
];

struct Case {
    wall: u64,
    rev: u64,
    seat: Seat,
    position: Position,
    baseline: Action,
    candidate: Action,
    facts: Value,
}

fn l2() -> Profile {
    Profile::new(Strategy::Heuristic)
}

fn selected(e: &Evaluation, seed: &str) -> Result<Action> {
    e.select(seed)?.ok_or_else(|| invalid("缺少 L2 动作"))
}

// 只用决策时已知的未见张数和判和器，不看实际牌墙是否还有和牌张。
fn live_replacement(c: &Candidate) -> bool {
    c.facts
        .as_ref()
        .and_then(|f| f.replacement.as_ref())
        .and_then(|r| r.winning)
        .is_some_and(|n| n > 0)
}

pub(super) fn pass_small(input: &DecisionInput<'_>, eval: &Evaluation) -> Result<Option<Action>> {
    if input.position.phase == Some(Phase::HaiDi)
        || !eval.candidates.iter().any(|c| {
            c.win
                .as_ref()
                .is_some_and(|w| w["size"] == "xiao_hu" && w["jin_ding"] != true)
        })
    {
        return Ok(None);
    }
    continue_play(input)
}

/// 只给出合法的继续动作，不用胜型、和额或冻结模型选择是否要和。
pub(super) fn continue_play(input: &DecisionInput<'_>) -> Result<Option<Action>> {
    if input.legal_actions.contains(&Action::Pass) {
        return Ok(Some(Action::Pass));
    }
    // 自摸时没有“过”按钮。排除和牌后按 L2 排序，舍普通牌继续打。
    let discards: Vec<_> = input
        .legal_actions
        .iter()
        .filter(|a| matches!(a, Action::Discard { .. }))
        .cloned()
        .collect();
    if discards.is_empty() {
        return Ok(None);
    }
    let alternatives = l2().evaluate(&DecisionInput {
        legal_actions: &discards,
        ..*input
    })?;
    Ok(best_discard(&alternatives).map(|c| c.action.clone()))
}

fn best_discard(eval: &Evaluation) -> Option<&Candidate> {
    eval.candidates
        .iter()
        .filter(|c| matches!(c.action, Action::Discard { .. }))
        .max_by_key(|c| c.score.unwrap_or_default() as i32)
}

// 用 L3 的公开风险项选一张退一向听的低风险牌。后续仍由四家 L2 续打。
// 风险项只用于定义对照，不纳入最终收益。
fn defense(input: &DecisionInput<'_>, attack: &Action) -> Result<Option<(Action, Value)>> {
    if !input
        .seat
        .others()
        .iter()
        .any(|&s| input.position.openings(s) >= 2)
    {
        return Ok(None);
    }
    let eval = Profile::new(Strategy::Intermediate).evaluate(input)?;
    let risk = |c: &Candidate| -> i32 {
        c.terms
            .iter()
            .filter(|t| {
                matches!(
                    t.code,
                    Reason::DiscardRisk | Reason::FeedSuit | Reason::FullHandLiability
                )
            })
            .map(|t| -t.points)
            .sum()
    };
    let Some(base) = eval.candidates.iter().find(|c| c.action == *attack) else {
        return Ok(None);
    };
    let distance = base.facts.as_ref().unwrap().shanten;
    let lower = eval
        .candidates
        .iter()
        .filter(|c| {
            matches!(c.action, Action::Discard { .. })
                && c.facts.as_ref().unwrap().shanten == distance + 1
                && !c.reasons.contains(&Reason::MissRain)
                && !c.reasons.contains(&Reason::RetainPiRisk)
                && risk(c) < risk(base)
        })
        .min_by_key(|c| (risk(c), -(c.score.unwrap() as i32)));
    Ok(lower.map(|c| {
        (
            c.action.clone(),
            json!({"shanten":distance, "base_risk":risk(base),
        "alternative_risk":risk(c)}),
        )
    }))
}

fn collect(cfg: &Config, index: usize) -> Result<[Option<Case>; TESTS.len()]> {
    let wall = cfg.wall_start + index as u64;
    let mut game = Game::create(&json!({"game_id":"branch", "ruleset":RULESET,
        "dealer":SEATS[index % 4], "setup":{"kind":"seeded","shuffle":tiles::SHUFFLE,
        "seed":wall.to_string()}}))?;
    let seed = tiles::derive_seed(&cfg.bot_seed.to_string(), wall)?;
    let choice_seed = tiles::derive_seed(&cfg.sample_seed.to_string(), 0x4341_5345)?;
    let mut rng = tiles::stream_rng(&choice_seed, wall)?;
    // 同一面墙每类只取一个机会，避免拖得越久的牌局权重越大。
    let mut cases = std::array::from_fn(|_| None);
    let mut priorities = [0u64; TESTS.len()];
    while !game.ended() {
        step(&mut game, |g, seat, phase| {
            let legal = g.legal(seat);
            if let [only] = &*legal {
                return Ok(only.clone());
            }
            let p = g.position(Some(seat));
            let input = DecisionInput {
                position: &p,
                seat,
                rev: g.rev,
                legal_actions: &legal,
            };
            let eval = l2().evaluate(&input)?;
            let action = selected(&eval, &seed)?;
            if g.remaining() > cfg.max_wall_left {
                return Ok(action);
            }
            let mut record = |test: Test, baseline: Action, candidate: Action, facts: Value| {
                let i = test as usize;
                let priority = rng.next_u64();
                if cases[i].is_none() || priority > priorities[i] {
                    priorities[i] = priority;
                    cases[i] = Some(Case {
                        wall,
                        rev: g.rev,
                        seat,
                        position: p.clone(),
                        baseline,
                        candidate,
                        facts,
                    });
                }
            };
            if cfg.stop_loss {
                // 每面墙只探测一个事先抽取的局面。预选不看放炮结果。
                if phase == Phase::Turn
                    && matches!(action, Action::Discard { .. })
                    && seat.others().iter().any(|&s| p.openings(s) >= 2)
                    && g.remaining() <= 58
                    && !eval
                        .candidates
                        .iter()
                        .filter(|c| matches!(c.action, Action::Discard { .. }))
                        .any(|c| {
                            c.facts
                                .as_ref()
                                .is_some_and(|f| f.live_waits.unwrap_or(0) > 0)
                        })
                {
                    record(Test::Small, action.clone(), action.clone(), json!({}));
                }
            } else if action == Action::Hu {
                if let Some(other) = pass_small(&input, &eval)? {
                    record(Test::Pass, Action::Hu, other, json!({"phase":phase}));
                }
            } else if phase == Phase::Turn
                && let Some(discard) = best_discard(&eval)
            {
                let map = p.mapping().unwrap();
                let hand = p.hand.as_ref().unwrap();
                let pi = hand.iter().filter(|t| map.pi.contains(t)).count();
                let lai = hand.iter().filter(|&&t| t == map.lai).count();
                for c in &eval.candidates {
                    let Action::DanGang {
                        tile,
                        replace: true,
                    } = c.action
                    else {
                        continue;
                    };
                    if live_replacement(c) {
                        continue;
                    }
                    let test = if map.pi.contains(&tile) && pi == 1 && lai > 0 {
                        Test::Pi
                    } else if tile == map.lai && lai >= 2 {
                        Test::Lai
                    } else {
                        continue;
                    };
                    let f = c.facts.as_ref().unwrap();
                    record(
                        test,
                        c.action.clone(),
                        discard.action.clone(),
                        json!({
                        "pi":pi,"lai":lai,"push":score::push_obligation(&p,seat,pi),
                        "openings":p.openings(seat),"after_gang_special_shanten":f.special_shanten,
                        "after_discard_shanten":discard.facts.as_ref().unwrap().shanten}),
                    );
                }
                if matches!(action, Action::Discard { .. })
                    && let Some((other, facts)) = defense(&input, &action)?
                {
                    record(Test::Defense, action.clone(), other, facts);
                }
            }
            Ok(action)
        })?;
    }
    if cfg.stop_loss
        && let Some(case) = cases[Test::Small as usize].as_mut()
    {
        let probe_seed = tiles::derive_seed(&seed, 0x4d33_5052_4f42_4500)?;
        let p = &case.position;
        let actions = crate::game::legal_actions(
            p,
            case.seat,
            p.hand.as_ref().unwrap(),
            Phase::Turn,
            p.wall_left.unwrap() > 13,
            false,
        );
        let input = DecisionInput {
            seat: case.seat,
            rev: case.rev,
            position: p,
            legal_actions: &actions,
        };
        if let Some((other, target)) =
            crate::ai::research::small_proposal(&input, &case.baseline, &probe_seed)?
        {
            case.candidate = other;
            case.facts = json!({"target":target,"probe_samples":48,"probe_seed":probe_seed});
        } else {
            cases[Test::Small as usize] = None;
        }
    }
    Ok(cases)
}

// 仅在带实验约束的本家行牌时调用。留最后一张皮或最后两张癞，直到
// 杠补有活和张、必须推金、不能再补或没有其它合法选择。保留条件为一次性。
#[derive(Default)]
struct Hold {
    intervened: usize,
    released: Option<&'static str>,
}

impl Hold {
    fn choose(
        &mut self,
        test: Test,
        p: &Position,
        eval: &Evaluation,
        seed: &str,
    ) -> Result<Action> {
        let original = selected(eval, seed)?;
        if self.released.is_some() || original == Action::Hu {
            return Ok(original);
        }
        let map = p.mapping().unwrap();
        let protected = |t| match test {
            Test::Pi => map.pi.contains(&t),
            Test::Lai => t == map.lai,
            _ => false,
        };
        let held = p
            .hand
            .as_ref()
            .unwrap()
            .iter()
            .filter(|&&t| protected(t))
            .count();
        let reserve = if test == Test::Pi { 1 } else { 2 };
        if held > reserve {
            return Ok(original);
        }
        if p.wall_left.unwrap() <= 13
            || (test == Test::Pi && score::push_obligation(p, eval.seat, held))
        {
            self.released = Some("obligation_or_wall");
            return Ok(original);
        }
        if let Some(c) = eval.candidates.iter().find(|c| {
            matches!(c.action, Action::DanGang { tile, replace:true } if protected(tile))
                && live_replacement(c)
        }) {
            self.released = Some("live_replacement");
            return Ok(c.action.clone());
        }
        let spends = |a: &Action| matches!(a, Action::DanGang {tile, ..} if protected(*tile));
        if !spends(&original) {
            return Ok(original);
        }
        if let Some(alt) = eval
            .candidates
            .iter()
            .filter(|c| !spends(&c.action))
            .max_by_key(|c| c.score.unwrap_or_default() as i32)
        {
            self.intervened += 1;
            return Ok(alt.action.clone());
        }
        self.released = Some("forced");
        Ok(original)
    }
}

fn step(game: &mut Game, choose: impl FnMut(&Game, Seat, Phase) -> Result<Action>) -> Result<()> {
    if game.rev >= 1024 {
        return Err(error("UNFINISHED", "M3 续打超出步数"));
    }
    let result = game.step_with(choose)?;
    if result["rejected"]
        .as_object()
        .is_some_and(|map| !map.is_empty())
    {
        return Err(error("REJECTED_RESPONSE", "M3 出现不合法的响应"));
    }
    Ok(())
}

/// M7 诊断。回到 M3 归档的真实牌墙，逐一核对本人视角和两种动作。
/// 使用原始对局派生的 L2 随机流，保留其他玩家的真实手牌及过水、责任历史。
pub fn replay_small(row: &Value, bot_seed: u64) -> Result<Value> {
    replay_original(row, bot_seed, Test::Pass)
}

/// M8 补充对照，同一面原始墙上比较杠补、只留一次和 M3 的持续保护。
pub fn replay_lai(row: &Value, bot_seed: u64) -> Result<Value> {
    replay_original(row, bot_seed, Test::Lai)
}

fn replay_original(row: &Value, bot_seed: u64, test: Test) -> Result<Value> {
    let wall: u64 = parse(&row["wall"])?;
    let rev: u64 = parse(&row["rev"])?;
    let seat: Seat = parse(&row["seat"])?;
    if wall == 0 || rev >= 1024 {
        return Err(invalid("M3 墙号或版本无效"));
    }
    let mut root = super::create(wall)?;
    let seed = tiles::derive_seed(&bot_seed.to_string(), wall)?;
    let normal = |g: &Game, s: Seat, _: Phase| {
        if let [only] = &*g.legal(s) {
            return Ok(only.clone());
        }
        selected(&g.evaluate(s, l2(), &seed, None)?, &seed)
    };
    while root.rev < rev && !root.ended() {
        step(&mut root, normal)?;
    }
    let position = root.position(Some(seat));
    if root.ended() || json!(position) != row["position"] {
        return Err(invalid("M3 归档与复原局面不同"));
    }
    let legal = root.legal(seat);
    let input = DecisionInput {
        seat,
        rev,
        position: &position,
        legal_actions: &legal,
    };
    let eval = l2().evaluate(&input)?;
    let (first, other) = if test == Test::Lai {
        let lai = position.mapping().unwrap().lai;
        let gang = Action::DanGang {
            tile: lai,
            replace: true,
        };
        if position.phase != Some(Phase::Turn)
            || legal.contains(&Action::Hu)
            || position
                .hand
                .iter()
                .flatten()
                .filter(|&&t| t == lai)
                .count()
                < 2
            || !eval
                .candidates
                .iter()
                .any(|c| c.action == gang && !live_replacement(c))
        {
            return Err(invalid("复原局面不符合 M3 留癞条件"));
        }
        let discard = best_discard(&eval).ok_or_else(|| invalid("无普通舍牌"))?;
        (gang, discard.action.clone())
    } else {
        let pass = pass_small(&input, &eval)?.ok_or_else(|| invalid("复原局面不可过小和"))?;
        (selected(&eval, &seed)?, pass)
    };
    if json!(first) != row["baseline"] || json!(other) != row["candidate"] {
        return Err(invalid("M3 归档与复原动作不同"));
    }
    let run = |first: Action, protect: bool| -> Result<Value> {
        let mut game = root.clone();
        let mut hold = Hold::default();
        step(&mut game, |g, s, phase| {
            if s == seat {
                Ok(first.clone())
            } else {
                normal(g, s, phase)
            }
        })?;
        while !game.ended() {
            step(&mut game, |g, s, phase| {
                if protect && s == seat && phase == Phase::Turn && g.legal(s).len() > 1 {
                    let eval = g.evaluate(s, l2(), &seed, None)?;
                    hold.choose(Test::Lai, &g.position(Some(s)), &eval, &seed)
                } else {
                    normal(g, s, phase)
                }
            })?;
        }
        super::verify(&game)?;
        let out = Outcome::read(&game.summary()["outcome"], seat)?.target;
        let hu = out.winner == Some(seat);
        Ok(json!({"net6":out.net.0, "hu":hu, "gold":hu && out.jin_ding}))
    };
    let mut result =
        json!({"wall":wall,"base":run(first,false)?,"other":run(other.clone(),false)?});
    if test == Test::Lai {
        result["protected"] = run(other, true)?;
    }
    Ok(result)
}

struct Run {
    result: SeatResult,
    big: bool,
    hold: Hold,
}

fn play(mut game: Game, case: &Case, test: Test, seed: &str, alternative: bool) -> Result<Run> {
    let mut hold = Hold::default();
    while !game.ended() {
        step(&mut game, |g, seat, phase| {
            if g.rev == 0 && seat == case.seat {
                return Ok(if alternative {
                    case.candidate.clone()
                } else {
                    case.baseline.clone()
                });
            }
            if let [only] = &*g.legal(seat) {
                return Ok(only.clone());
            }
            let eval = g.evaluate(seat, l2(), seed, None)?;
            if alternative
                && seat == case.seat
                && phase == Phase::Turn
                && matches!(test, Test::Pi | Test::Lai)
            {
                hold.choose(test, &g.position(Some(seat)), &eval, seed)
            } else {
                selected(&eval, seed)
            }
        })?;
    }
    let result = Outcome::read(&game.summary()["outcome"], case.seat)?.target;
    let big = result.winner == Some(case.seat)
        && game
            .winning_shape
            .as_ref()
            .is_some_and(|s| s["size"] == "da_hu");
    Ok(Run { result, big, hold })
}

fn summary(runs: &[&Run]) -> Value {
    if runs.is_empty() {
        return Value::Null;
    }
    let results: Vec<_> = runs.iter().map(|r| &r.result).collect();
    let mut out = json!(stats::breakdown(&results));
    out["mean_net"] = json!(stats::mean(
        results.iter().map(|r| r.net.0).sum(),
        results.len()
    ));
    out["da_hu"] = json!(runs.iter().filter(|r| r.big).count());
    out["hold_interventions"] = json!(runs.iter().map(|r| r.hold.intervened).sum::<usize>());
    out["release_when_live"] = json!(
        runs.iter()
            .filter(|r| r.hold.released == Some("live_replacement"))
            .count()
    );
    out
}

fn compare(cfg: &Config, test: Test, cases: &[&Case], available: usize) -> Result<Value> {
    let master = cfg.sample_seed.to_string();
    let n = cases.len();
    let per = cfg.samples as usize;
    let mut setups = vec![];
    for case in cases {
        let stream = 0x4d33_0000_0000_0000 | test as u64;
        let seed = tiles::derive_seed(&tiles::derive_seed(&master, case.wall)?, stream)?;
        setups.push((Sampler::new(case.position.clone())?, seed));
    }
    let pairs = parallel(n * per, cfg.workers, |id| {
        let case = cases[id / per];
        let (sampler, seed) = &setups[id / per];
        let sample = id % per;
        let root = sampler.draw(seed, sample as u32)?;
        let legal = root.legal(case.seat);
        if !legal.contains(&case.candidate) || !legal.contains(&case.baseline) {
            return Err(error("SAMPLE_CONFLICT", "重采样后分支动作失效"));
        }
        let bots = tiles::derive_seed(seed, 0x424f_5400_0000_0000 | sample as u64)?;
        let base = play(root.clone(), case, test, &bots, false)?;
        let alt = play(root, case, test, &bots, true)?;
        Ok((base, alt))
    })?;
    let mut totals = vec![];
    let mut rows = vec![];
    for (i, chunk) in pairs.chunks(per).enumerate() {
        let c = cases[i];
        let total = chunk
            .iter()
            .map(|(a, b)| b.result.net.0 - a.result.net.0)
            .sum::<i64>();
        totals.push(total);
        let nets: Vec<_> = chunk
            .iter()
            .map(|(a, b)| [a.result.net, b.result.net])
            .collect();
        rows.push(json!({"wall":c.wall, "rev":c.rev, "seat":c.seat,
            "position":c.position,"baseline":c.baseline,"candidate":c.candidate,"facts":c.facts,
            "sample_seed":setups[i].1,"net_pairs":nets,"mean_delta":stats::mean(total,per)}));
    }
    let mut sums = vec![];
    if n >= 2 {
        stats::bootstrap(n, &master, 0x4349_0000_0000_0000 | test as u64, |ix| {
            sums.push(ix.iter().map(|&i| totals[i]).sum());
        })?;
    }
    let ci = stats::ci95(sums, pairs.len());
    let (base, alt): (Vec<_>, Vec<_>) = pairs.iter().map(|(a, b)| (a, b)).unzip();
    Ok(
        json!({"positions":n,"available_walls":available,"samples":pairs.len(),
        "mean_delta":stats::mean(totals.iter().sum(),pairs.len()),"ci95":ci,
        "baseline":summary(&base),"candidate":summary(&alt), "rows":rows}),
    )
}

/// 每面墙每类至多贡献一个本家决策。只向采样器传决策前的本人视角。
pub fn diagnose(params: &Value) -> Result<Value> {
    let cfg: Config = parse(params)?;
    if cfg.walls == 0
        || cfg.positions == 0
        || cfg.workers == 0
        || cfg.samples == 0
        || cfg.wall_start.checked_add((cfg.walls - 1) as u64).is_none()
        || cfg
            .positions
            .min(cfg.walls)
            .checked_mul(cfg.samples as usize)
            .is_none()
    {
        return Err(invalid("M3 的数量和线程须为正数，种子和样本数不能溢出"));
    }
    let all = parallel(cfg.walls, cfg.workers, |i| collect(&cfg, i))?;
    let mut groups = json!({});
    let mut full = true;
    for (test, key) in TESTS {
        if cfg.stop_loss != (test == Test::Small) {
            continue;
        }
        let mut cases: Vec<_> = all
            .iter()
            .filter_map(|wall| wall[test as usize].as_ref())
            .collect();
        let available = cases.len();
        full &= available >= cfg.positions;
        let mut rng = tiles::stream_rng(
            &cfg.sample_seed.to_string(),
            0x5345_4c00_0000_0000 | test as u64,
        )?;
        tiles::shuffle(&mut rng, &mut cases);
        cases.truncate(cfg.positions);
        groups[key] = compare(&cfg, test, &cases, available)?;
    }
    Ok(
        json!({"status":if full {"ok"} else {"partial"}, "config":cfg,"groups":groups,
        "ruleset":RULESET,"replay_version":crate::REPLAY_VERSION,"bot_version":crate::ai::VERSION,
        "assumptions":{"sampling":"uniform","continuation":"L2","net_pairs":["baseline","candidate"],
            "scoring":"from_decision","other_private_history":"empty",
            "delta":"candidate_minus_baseline","bootstrap_unit":"wall","bootstrap_replicates":stats::RESAMPLES}}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_features_ignore_hidden_deal_and_archive_rebuilds() {
        let report = diagnose(&json!({"walls":16,"positions":3,"samples":1,"workers":2,
                                      "max_wall_left":82}))
        .unwrap();
        let rows = report["groups"]["pass_hu"]["rows"].as_array().unwrap();
        assert!(!rows.is_empty());
        for row in rows {
            let p: Position = parse(&row["position"]).unwrap();
            let s = p.seat().unwrap();
            let sampler = Sampler::new(p).unwrap();
            let features = |i| {
                let game = sampler
                    .draw(row["sample_seed"].as_str().unwrap(), i)
                    .unwrap();
                let input = DecisionInput {
                    seat: s,
                    rev: game.rev,
                    position: &game.position(Some(s)),
                    legal_actions: &game.legal(s),
                };
                let (_, pick, facts) = crate::training::small::option(&input).unwrap().unwrap();
                assert_eq!(json!(input.legal_actions[pick]), row["candidate"]);
                assert_eq!(facts.len(), 25);
                facts
            };
            assert_eq!(features(0), features(1));
            let real = replay_small(row, Config::default().bot_seed).unwrap();
            assert_eq!(real["wall"], row["wall"]);
            let mut changed = row.clone();
            changed["candidate"] = json!(Action::Hu);
            assert!(replay_small(&changed, Config::default().bot_seed).is_err());
        }
    }

    #[test]
    fn paired_results_are_deterministic_and_use_only_visible_tiles() {
        let mut args = json!({"walls":4,"workers":1,"positions":1,"samples":2,"max_wall_left":82});
        let groups = diagnose(&args).unwrap()["groups"].take();
        args["workers"] = json!(2);
        assert_eq!(groups, diagnose(&args).unwrap()["groups"]);
        let mut covered = 0;
        for group in groups.as_object().unwrap().values() {
            assert!(group["ci95"].is_null()); // 同一个局面的两个暗牌样本不能当作两面墙。
            for row in group["rows"].as_array().unwrap() {
                covered += 1;
                let p: Position = parse(&row["position"]).unwrap();
                let seat = p.seat().unwrap();
                assert_eq!(json!(seat), row["seat"]);
                assert!(p.hand.is_some());
                for s in seat.others() {
                    assert!(p.groups(s).iter().all(|m| m.open() || m.tiles.is_empty()));
                }
                let sampler = Sampler::new(p).unwrap();
                let mut hidden = vec![];
                for i in 0..2 {
                    let g = sampler
                        .draw(row["sample_seed"].as_str().unwrap(), i)
                        .unwrap();
                    assert_eq!(json!(g.position(Some(seat))), row["position"]);
                    assert_eq!(
                        g.remaining() as u64,
                        row["position"]["wall_left"].as_u64().unwrap()
                    );
                    hidden.push(seat.others().map(|s| g.position(Some(s)).hand));
                }
                assert_ne!(hidden[0], hidden[1]);
                if row["facts"]["pi"].is_number() {
                    let p: Position = parse(&row["position"]).unwrap();
                    let held = row["facts"]["pi"].as_u64().unwrap() as usize;
                    assert_eq!(row["facts"]["push"], score::push_obligation(&p, seat, held));
                }
                let net: Vec<[score::Points; 2]> = parse(&row["net_pairs"]).unwrap();
                assert_eq!(net.len(), 2);
                let delta = stats::mean(net.iter().map(|[a, b]| b.0 - a.0).sum(), net.len());
                assert_eq!(json!(delta), group["mean_delta"]);
            }
        }
        assert!(covered > 0);
    }

    #[test]
    fn hold_avoids_spending_the_last_pi_until_live() {
        let seat = Seat::A;
        for wall in 1..=64 {
            let game = Game::create(&json!({"game_id":"pi","ruleset":RULESET,"dealer":seat,
                "setup":{"kind":"seeded","shuffle":tiles::SHUFFLE,"seed":wall.to_string()}}))
            .unwrap();
            let p = game.position(Some(seat));
            let pi = p.pi.as_ref().unwrap();
            if p.hand
                .as_ref()
                .unwrap()
                .iter()
                .filter(|t| pi.contains(t))
                .count()
                != 1
            {
                continue;
            }
            let eval = game.evaluate(seat, l2(), "1", None).unwrap();
            let spends = |a: &Action| matches!(a, Action::DanGang { tile, replace: true } if pi.contains(tile));
            let a = selected(&eval, "1").unwrap();
            if !spends(&a) {
                continue;
            }
            let mut hold = Hold::default();
            let kept = hold.choose(Test::Pi, &p, &eval, "1").unwrap();
            assert!(!matches!(kept,Action::DanGang{tile,..} if pi.contains(&tile)));
            assert_eq!(hold.intervened, 1);
            assert_eq!(hold.released, None);
            return;
        }
        panic!("无候选测试局面");
    }

    #[test]
    fn release_pi_then_win_with_two_lai() {
        // B16，先让规则引擎确认杠中补张已有活听。命中第二张五筒癞时，
        // 即使在留多癞实验中也必须和牌，不能再把其中一张杠掉。
        let position = crate::validation::read_position(&json!({
            "ruleset":RULESET,"viewer":"A","dealer":"B","previous_jin_ding":null,
            "actor":"A","phase":"turn","wall_left":81,"indicator":"4b",
            "hand":["1w","2w","4w","5w","6w","8w","8w","5b","7t","8t","5z"],
            "melds":{"A":[{"type":"chi","tiles":["1w","2w","3w"],"take":"1w","from":"D"}],
                "B":[],"C":[],"D":[]},
            "rivers":{"A":[],"B":["9b"],"C":[],"D":[]},
            "singles":{"A":[],"B":[],"C":[],"D":[]}
        }))
        .unwrap();
        let sampler = Sampler::new(position).unwrap();
        for index in 0..512 {
            let mut game = sampler.draw("44", index).unwrap();
            let mut hold = Hold::default();
            step(&mut game, |g, s, _| {
                let eval = g.evaluate(s, l2(), "2", None)?;
                let a = hold.choose(Test::Pi, &g.position(Some(s)), &eval, "2")?;
                assert_eq!(
                    a,
                    Action::DanGang {
                        tile: tiles::RED,
                        replace: true
                    }
                );
                assert_eq!(hold.released, Some("live_replacement"));
                Ok(a)
            })
            .unwrap();
            let p = game.position(Some(Seat::A));
            if Some(p.drawn.unwrap().tile) != p.lai {
                continue;
            }
            assert!(game.legal(Seat::A).contains(&Action::Hu));
            step(&mut game, |g, s, _| {
                let eval = g.evaluate(s, l2(), "2", None)?;
                Hold::default().choose(Test::Lai, &p, &eval, "2")
            })
            .unwrap();
            assert!(game.ended());
            let outcome = game.summary()["outcome"].take();
            assert_eq!(outcome["winner"], "A");
            assert_eq!(outcome["source"]["type"], "gang_shang_hua");
            assert_eq!(game.winning_shape.unwrap()["size"], "da_hu");
            return;
        }
        panic!("未抽到 B16 的第二张癞子");
    }

    #[test]
    fn empty_and_invalid_requests() {
        assert!(diagnose(&json!({"samples":0})).is_err());
        assert!(diagnose(&json!({"wall_start":u64::MAX,"walls":2})).is_err());
        let r = diagnose(&json!({"walls":1,"max_wall_left":0})).unwrap();
        assert_eq!(r["status"], "partial");
        for g in r["groups"].as_object().unwrap().values() {
            assert_eq!(g["samples"], 0);
            assert!(g["mean_delta"].is_null() && g["ci95"].is_null());
        }
    }
}
