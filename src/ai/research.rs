//! 牌理研究只在 study 内可用。外层实战和假设分支共用同一个四家 L5 驱动。
mod branch;
mod capture;
mod defense;
mod league;
mod payoffs;
pub(crate) use branch::branch;
pub(crate) use defense::diagnose;
pub(crate) use league::self_play;
pub(crate) use payoffs::payoffs;

use super::{DecisionInput, Evaluation, Perception, Profile, Strategy, Study};
use crate::{
    Result, Value, error,
    game::Game,
    invalid,
    model::*,
    score::{Outcome, Points, SeatResult},
    stats, tiles,
};
use serde::Serialize;
use serde_json::json;
use std::thread;

const VERSION: u8 = 1;
type Players = [Profile; 4];

/// 复用 8.3 的第一轮小炮候选探测。后续实验独立配对，不使用同一批探测样本计分。
#[cfg(feature = "training")]
pub(crate) fn small_proposal(
    input: &DecisionInput<'_>,
    original: &Action,
    seed: &str,
) -> Result<Option<(Action, Option<Seat>)>> {
    let eval = Profile::new(Strategy::Intermediate).evaluate(input)?;
    let plan = defense::analyze(input, &eval, original, seed, defense::samples(), false)?;
    Ok(plan
        .and_then(|p| p.small_raw)
        .map(|pick| (pick.action(), pick.target)))
}

fn validate(players: &Players) -> Result<()> {
    if players.iter().any(|p| {
        p.strategy != Strategy::Personalized
            || p.perception != Perception::FULL
            || p.budget != players[0].budget
    }) {
        return Err(invalid("四家必须均为 L5、完整记忆且搜索预算相同"));
    }
    Ok(())
}

// 输入顺序决定抽样和汇总顺序，调度不进入任何随机流。
pub(crate) fn parallel<T: Send>(
    n: usize,
    workers: usize,
    work: impl Fn(usize) -> Result<T> + Sync,
) -> Result<Vec<T>> {
    if workers == 0 {
        return Err(invalid("workers 必须为正数"));
    }
    let width = workers
        .min(thread::available_parallelism().map_or(1, usize::from))
        .min(n);
    thread::scope(|scope| {
        let jobs = (0..width)
            .map(|k| {
                let work = &work;
                thread::Builder::new()
                    .spawn_scoped(scope, move || {
                        (k..n)
                            .step_by(width)
                            .map(|i| Ok((i, work(i)?)))
                            .collect::<Result<Vec<_>>>()
                    })
                    .map_err(|_| error("WORKER_FAILED", "无法启动评测线程"))
            })
            .collect::<Result<Vec<_>>>()?;
        let mut results = Vec::with_capacity(n);
        for job in jobs {
            results.extend(
                job.join()
                    .map_err(|_| error("WORKER_FAILED", "评测线程意外退出"))??,
            );
        }
        results.sort_unstable_by_key(|(i, _)| *i);
        Ok(results.into_iter().map(|(_, r)| r).collect())
    })
}

#[derive(Default, Serialize)]
struct Quality {
    #[serde(skip_serializing_if = "zero")]
    response_trials: usize,
    #[serde(skip_serializing_if = "zero")]
    review_pairs: usize,
    #[serde(skip_serializing_if = "zero")]
    truncated_reviews: usize,
    decisions: usize,
    searches: usize,
    simulations: usize,
    fallbacks: usize,
}

fn zero(n: &usize) -> bool {
    *n == 0
}

impl Quality {
    fn add(&mut self, other: &Self) {
        self.response_trials += other.response_trials;
        self.review_pairs += other.review_pairs;
        self.truncated_reviews += other.truncated_reviews;
        self.decisions += other.decisions;
        self.searches += other.searches;
        self.simulations += other.simulations;
        self.fallbacks += other.fallbacks;
    }
}

struct Driver<'a> {
    players: Players,
    seed: &'a str,
    limit: u64,
}

impl Driver<'_> {
    fn play(
        &self,
        game: &mut Game,
        force: Option<(Seat, &Action)>,
        choose: &mut impl FnMut(&Game, &DecisionInput<'_>, &Evaluation, &Action) -> Result<Action>,
    ) -> Result<Quality> {
        let mut q = Quality::default();
        let start = game.rev;
        while !game.ended() && game.rev - start < self.limit {
            let first = game.rev == start;
            let result = game.step_with(|g, s, _| {
                if first
                    && let Some((target, action)) = force
                    && s == target
                {
                    return Ok(action.clone());
                }
                let legal = g.legal(s);
                q.decisions += 1;
                if let [a] = &legal[..] {
                    return Ok(a.clone());
                }
                let input = DecisionInput {
                    seat: s,
                    rev: g.rev,
                    position: &g.position(Some(s)),
                    legal_actions: &legal,
                };
                let evaluation = self.players[s.index()].evaluate_inner(
                    &input,
                    self.seed,
                    None,
                    Some(Study::Peers),
                )?;
                if let Some(search) = &evaluation.search {
                    q.searches += 1;
                    q.simulations += search.simulations + search.repeat_simulations.unwrap_or(0);
                    q.fallbacks += usize::from(search.fallback.is_some());
                }
                let action = evaluation
                    .select(self.seed)?
                    .filter(|a| legal.contains(a))
                    .ok_or_else(|| error("ILLEGAL_ACTION", "内战策略没有给出合法选择"))?;
                choose(g, &input, &evaluation, &action)
            })?;
            if result["rejected"]
                .as_object()
                .is_some_and(|s| !s.is_empty())
            {
                return Err(error("REJECTED_RESPONSE", "内战响应有被拒绝的动作"));
            }
        }
        Ok(q)
    }
}

#[derive(Serialize)]
struct ResultRow {
    #[serde(flatten)]
    result: SeatResult,
    #[serde(skip)]
    end_rev: u64,
    da_hu: bool,
    hard_hu: bool,
}

impl ResultRow {
    fn read(game: &Game, outcome: &Value, seat: Seat) -> Result<Self> {
        let result = Outcome::read(outcome, seat)?.target;
        let won = result.winner == Some(seat);
        let shape = game.winning_shape.as_ref();
        Ok(Self {
            end_rev: game.rev,
            da_hu: won && shape.is_some_and(|s| s["size"] == "da_hu"),
            hard_hu: won && shape.is_some_and(|s| s["hard"] == true),
            result,
        })
    }
}

// 点炮、承包可能重叠。实付统一从和牌项读取，途中收付另外记。
fn outcomes(rows: &[&ResultRow]) -> Value {
    let n = rows.len();
    if n == 0 {
        return Value::Null;
    }
    let seats: Vec<_> = rows.iter().map(|r| &r.result).collect();
    let total = seats.iter().map(|r| r.net.0).sum();
    let mut out = json!(stats::breakdown(&seats));
    let rate = |k: usize| json!({"count":k,"rate":k as f64/n as f64});
    out["count"] = json!(n);
    out["total_net"] = json!(Points(total));
    out["mean_net"] = json!(stats::mean(total, n));
    out["attack"]["da_hu"] = rate(rows.iter().filter(|r| r.da_hu).count());
    out["attack"]["hard_hu"] = rate(rows.iter().filter(|r| r.hard_hu).count());
    out["defense"]["free_deal_in"] = rate(
        seats
            .iter()
            .filter(|r| stats::dealt_in(r) && r.hu_delta.0 == 0)
            .count(),
    );
    out["defense"]["large_payment"] = rate(
        seats
            .iter()
            .filter(|r| r.hu_delta.0 <= -defense::LARGE)
            .count(),
    );
    out["defense"]["mean_paid"] = json!(stats::mean(
        seats.iter().map(|r| (-r.hu_delta.0).max(0)).sum(),
        n
    ));
    out["mean_interim"] = json!(stats::mean(
        seats.iter().map(|r| r.net.0 - r.hu_delta.0).sum(),
        n
    ));
    out
}

// 先按独立牌墙（或同一未知牌样本）加总分差，再整组重抽。每组的比较数必须相同。
fn paired(
    totals: &[i64],
    per_group: usize,
    seed: &str,
    stream: u64,
    complete: bool,
) -> Result<Value> {
    let n = totals.len();
    let mut draws = vec![];
    if n >= 2 && complete {
        stats::bootstrap(n, seed, stream, |indices| {
            draws.push(indices.iter().map(|&i| totals[i]).sum())
        })?;
    }
    let count = n * per_group;
    let ci = stats::ci95(draws, count);
    Ok(
        json!({"groups":n,"pairs":count,"mean_delta":stats::mean(totals.iter().sum(),count),
        "ci95":ci,"resamples":if ci.is_some(){stats::RESAMPLES}else{0},"evidence":stats::evidence(ci)}),
    )
}

fn one() -> usize {
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inner_rollouts_keep_three_peers_without_style_or_weak_player_estimation() {
        let request: Value = serde_json::from_str(
            include_str!("../../examples/research-branches.jsonl")
                .lines()
                .next()
                .unwrap(),
        )
        .unwrap();
        let args = &request["params"];
        let p = crate::validation::read_position(&args["position"]).unwrap();
        let legal: Vec<Action> = crate::parse(&args["actions"]).unwrap();
        let profile: Profile = crate::parse(&json!({"level":5,"version":4})).unwrap();
        let input = DecisionInput {
            seat: Seat::C,
            rev: 37,
            position: &p,
            legal_actions: &legal,
        };
        let result = profile
            .evaluate_inner(&input, "11", None, Some(Study::Peers))
            .unwrap();
        let s = result.search.unwrap();
        assert!(s.fallback.is_none() && s.personal.is_none());
        let opponents = s.opponents.unwrap();
        assert_eq!(opponents.len(), 3);
        for m in opponents.values() {
            assert!(m.evidence.is_none());
            assert_eq!((m.basic, m.shape, m.adaptive), (0, 0, s.complete_samples));
        }
        let signals = s.inference.unwrap();
        assert_eq!(signals.len(), 3);
        assert!(signals.values().all(|s| s.read_weight == 6));
        let ordinary = profile
            .evaluate_seeded(&input, "11")
            .unwrap()
            .search
            .unwrap();
        assert!(ordinary.personal.is_some());
        assert!(
            ordinary
                .opponents
                .unwrap()
                .values()
                .all(|m| m.evidence.is_some())
        );
    }
}
