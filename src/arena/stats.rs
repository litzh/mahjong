//! 一副只取一次 outcome.delta。每副以六分之一分为单位累加，到报告均值时才转小数。
use super::{Arm, Group, runner::Moment};
use crate::score::Points;
use crate::{
    Result, Value,
    model::*,
    stats::{self, mean},
};
use serde_json::json;
use std::{collections::BTreeMap, time::Duration};

#[derive(Default)]
pub(super) struct Timings(BTreeMap<(&'static str, &'static str), Vec<u64>>);
impl Timings {
    pub fn record(&mut self, arm: &'static str, phase: Phase, count: usize, elapsed: Duration) {
        let key = match phase {
            _ if count == 1 => "forced",
            Phase::Turn => "turn",
            Phase::Claim => "claim",
            Phase::Rob => "rob",
            Phase::HaiDi => "hai_di",
            _ => unreachable!(),
        };
        self.0
            .entry((arm, key))
            .or_default()
            .push(elapsed.as_nanos() as u64);
    }
    pub fn merge(&mut self, other: Self) {
        for (key, mut samples) in other.0 {
            self.0.entry(key).or_default().append(&mut samples);
        }
    }
    pub fn report(self) -> Value {
        let mut result = json!({});
        for ((arm, key), mut samples) in self.0 {
            samples.sort_unstable();
            let n = samples.len();
            let median = (samples[(n - 1) / 2] as f64 + samples[n / 2] as f64) / 2000.;
            let p95 = samples[(95 * n).div_ceil(100) - 1] as f64 / 1000.;
            result[arm][key] = json!({"count":n,"median_us":median,"p95_us":p95});
        }
        result
    }
}

fn arm(groups: &[Group], select: fn(&super::Pair) -> &Arm) -> Value {
    let rows: Vec<_> = groups
        .iter()
        .flat_map(|g| {
            g.pairs.iter().flat_map(move |p| {
                select(p)
                    .rounds()
                    .iter()
                    .map(move |r| (p.target, r.deal.as_ref().map_or(g.dealer, |d| d.dealer), r))
            })
        })
        .collect();
    let n = rows.len();
    if n == 0 {
        return Value::Null;
    }
    let count = |k: usize| json!({"count":k,"rate":k as f64/n as f64});
    let score = |dealer: Option<bool>| {
        let mut games = 0;
        let mut total = 0;
        for &(s, d, r) in &rows {
            if dealer.is_none_or(|v| v == (s == d)) {
                games += 1;
                total += r.result.net.0;
            }
        }
        json!({"games":games,"total_net":Points(total),"mean_net":mean(total,games)})
    };
    let progress = |select: fn(&super::runner::Progress) -> Option<Moment>, live: bool| {
        let mut reached = Vec::<Moment>::new();
        let mut unknown = 0;
        for &(_, _, r) in &rows {
            if live && r.progress.wait_unknown {
                unknown += 1
            } else if let Some(m) = select(&r.progress) {
                reached.push(m)
            }
        }
        let avg = |f: fn(&Moment) -> u64| {
            (!reached.is_empty())
                .then(|| reached.iter().map(f).sum::<u64>() as f64 / reached.len() as f64)
        };
        json!({"reached":count(reached.len()),"not_reached":count(n-reached.len()-unknown),"unknown":unknown,
            "mean_rev":avg(|m|m.rev),"mean_discards":avg(|m|m.discards as u64)})
    };
    let breakdown = stats::breakdown(&rows.iter().map(|(_, _, r)| &r.result).collect::<Vec<_>>());
    let mut result = score(None);
    result["draw"] = breakdown.draw;
    result["attack"] = breakdown.attack;
    result["defense"] = breakdown.defense;
    result["dealer"] = score(Some(true));
    result["non_dealer"] = score(Some(false));
    result["decisions"] = json!(
        rows.iter()
            .map(|(_, _, r)| r.target_decisions)
            .sum::<usize>()
    );
    let mut reviews = super::runner::Reviews::default();
    for (_, _, round) in &rows {
        reviews.add(&round.search.stability);
    }
    if !reviews.empty() {
        result["stability"] = json!(reviews);
    }
    let mut ranks = [0usize; 4];
    let mut sole = 0;
    for p in groups.iter().flat_map(|g| &g.pairs) {
        if let Arm::Wind {
            rank, standings, ..
        } = select(p)
        {
            ranks[*rank - 1] += 1;
            sole += usize::from(*rank == 1 && standings[1].rank != 1);
        }
    }
    let matches: usize = ranks.iter().sum();
    if matches > 0 {
        let mut lian = 0;
        let mut fan = 0;
        for &(seat, _, round) in &rows {
            if round.result.winner == Some(seat)
                && round.result.jin_ding
                && let Some(previous) = round.deal.as_ref().and_then(|d| d.previous_jin_ding)
            {
                if previous == seat {
                    lian += 1;
                } else {
                    fan += 1;
                }
            }
        }
        result["wind"] = json!({"matches":matches,"ranks":ranks,
            "placement_evaluations":rows.iter().map(|(_,_,r)|r.search.placement_evaluations).sum::<usize>(),
            "placement_changes":rows.iter().map(|(_,_,r)|r.search.placement_changes).sum::<usize>(),
            "first_rate":ranks[0] as f64/matches as f64,"sole_first":sole,
            "mean_rank":ranks.iter().enumerate().map(|(i,n)|(i+1)*n).sum::<usize>() as f64/matches as f64,
            "mean_net":mean(rows.iter().map(|(_,_,r)|r.result.net.0).sum(),matches),
            "repeats":n-matches*crate::competition::WIND,"lian_jin":lian,"fan_jin":fan});
    }
    result["progress"] = json!({"first_open":progress(|p| p.first_open,false),
        "first_live_wait":progress(|p| p.first_live_wait,true),
        "first_enough":progress(|p| p.first_enough,false)});
    result["attack"]["da_hu"] = count(rows.iter().filter(|(_, _, r)| r.progress.da_hu).count());
    result["attack"]["hard_hu"] = count(rows.iter().filter(|(_, _, r)| r.progress.hard_hu).count());
    result
}

// 0 用于洗牌，低位流用于各座决策，最高三个流已用于 Web 牌桌的种子派生。
const BOOTSTRAP_STREAM: u64 = u64::MAX - 3;
// 每次抽整组的四个差值之和，固定专用流，绝不把同一副牌墙的八场当作独立观测。
fn paired(totals: &[i64], seed: &str, complete: bool) -> Result<Value> {
    paired_units(totals, seed, complete, 6.)
}
fn paired_units(totals: &[i64], seed: &str, complete: bool, scale: f64) -> Result<Value> {
    let n = totals.len();
    let mut sums = Vec::new();
    if complete && n >= 2 {
        stats::bootstrap(n, seed, BOOTSTRAP_STREAM, |indices| {
            sums.push(indices.iter().map(|&i| totals[i]).sum());
        })?;
    }
    let resamples = sums.len();
    let interval = stats::scaled_ci95(sums, 4 * n, scale);
    let delta = (n > 0).then(|| totals.iter().sum::<i64>() as f64 / (4 * n) as f64 / scale);
    Ok(json!({"unit":"wall_seed","samples":n,"mean_delta":delta,
        "ci95":interval,"resamples":resamples,"evidence":stats::evidence(interval)}))
}

pub(super) fn summarize(groups: &[Group], seed: &str, failures: &[Value]) -> Result<Value> {
    let totals: Vec<i64> = groups
        .iter()
        .map(|g| g.pairs.iter().map(|p| p.delta.0).sum())
        .collect();
    let mut comparison = paired(&totals, seed, failures.is_empty())?;
    if groups
        .first()
        .is_some_and(|g| matches!(g.pairs[0].candidate, Arm::Wind { .. }))
    {
        // 名次越小越好。和净分比较使用同一批整组样本，正值均为候选占优。
        let gains: Vec<i64> = groups
            .iter()
            .map(|g| {
                g.pairs
                    .iter()
                    .map(|p| {
                        let (Arm::Wind { rank: a, .. }, Arm::Wind { rank: b, .. }) =
                            (&p.candidate, &p.baseline)
                        else {
                            unreachable!("同一批评测使用相同赛制")
                        };
                        *b as i64 - *a as i64
                    })
                    .sum()
            })
            .collect();
        let ranks = paired_units(&gains, seed, failures.is_empty(), 1.)?;
        comparison["mean_rank_gain"] = ranks["mean_delta"].clone();
        comparison["rank_ci95"] = ranks["ci95"].clone();
        comparison["rank_evidence"] = ranks["evidence"].clone();
    } else if !groups.is_empty() {
        // 与净分用同一组牌墙抽样。正数为候选减少的点炮率和每副节省的点炮支出。
        let mut avoided = vec![];
        let mut saved = vec![];
        for g in groups {
            let (mut count, mut cost) = (0, 0);
            for pair in &g.pairs {
                for (sign, arm) in [(1, &pair.baseline), (-1, &pair.candidate)] {
                    let r = &arm.rounds()[0].result;
                    if stats::dealt_in(r) {
                        count += sign;
                        cost -= sign * r.hu_delta.0;
                    }
                }
            }
            avoided.push(count);
            saved.push(cost);
        }
        comparison["dian_pao_reduction"] = paired_units(&avoided, seed, failures.is_empty(), 1.)?;
        comparison["dian_pao_saved"] = paired(&saved, seed, failures.is_empty())?;
    }
    let pairs = groups.iter().flat_map(|g| &g.pairs);
    let rounds = pairs
        .clone()
        .flat_map(|p| p.candidate.rounds().iter().chain(p.baseline.rounds()));
    let games = rounds.clone().count();
    let decisions: usize = rounds.clone().map(|r| r.decisions).sum();
    let searches = rounds.map(|r| &r.search);
    let simulations = searches.clone().map(|s| s.simulations).sum::<usize>();
    let fallbacks = searches.map(|s| s.fallbacks).sum::<usize>();
    let failed = |code: &str| {
        failures
            .iter()
            .filter(|f| f["failure"]["code"] == code)
            .count()
    };
    Ok(json!({
        "completed_seeds":groups.len(),"games":games,"pairs":groups.len()*4,
        "candidate":arm(groups,|p|&p.candidate),"baseline":arm(groups,|p|&p.baseline),
        "paired":comparison,
        "quality":{"failed_seeds":failures.len(),"decisions":decisions,"verified_replays":games,
            "diverging_pairs":pairs.filter(|p|p.first_difference.is_some()).count(),
            "illegal_actions":failed("ILLEGAL_ACTION"),"unfinished":failed("UNFINISHED"),
            "replay_mismatches":failed("REPLAY_MISMATCH"),"fallbacks":fallbacks,"simulations":simulations}
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bootstrap_samples_whole_seeds_and_withholds_incomplete_intervals() {
        // 每组四个座位合计 240 个六分之一分，折合每副 10 分。
        let ranks = paired_units(&[4, 4], "991", true, 1.).unwrap();
        assert_eq!(ranks["mean_delta"], 1.);
        assert_eq!(ranks["ci95"], json!([1., 1.]));
        let positive = paired(&[240, 240], "991", true).unwrap();
        assert_eq!(positive["mean_delta"], 10.);
        assert_eq!(positive["ci95"], json!([10., 10.]));
        assert_eq!(positive["evidence"], "positive_interval");
        assert_eq!(
            paired(&[-240, -240], "991", true).unwrap()["evidence"],
            "negative_interval"
        );
        let mixed = paired(&[-240, 240], "991", true).unwrap();
        assert_eq!(mixed["ci95"], json!([-10., 10.]));
        assert_eq!(mixed["evidence"], "insufficient");
        for p in [
            paired(&[240], "991", true),
            paired(&[240, 240], "991", false),
        ] {
            let p = p.unwrap();
            assert!(p["ci95"].is_null());
            assert_eq!(p["resamples"], 0);
        }
        let failures = ["ILLEGAL_ACTION", "UNFINISHED", "REPLAY_MISMATCH"]
            .map(|code| json!({"failure":{"code":code}}));
        let report = summarize(&[], "991", &failures).unwrap();
        assert!(report["candidate"].is_null());
        assert!(report["paired"]["mean_delta"].is_null());
        assert_eq!(report["quality"]["failed_seeds"], 3);
        for field in ["illegal_actions", "unfinished", "replay_mismatches"] {
            assert_eq!(report["quality"][field], 1);
        }
    }
}
