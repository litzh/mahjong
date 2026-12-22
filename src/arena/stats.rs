//! 一副只取一次 outcome.delta。每副以六分之一分为单位累加，到报告均值时才转小数。
use super::{
    Group,
    runner::{Moment, Round},
};
use crate::{Result, Value, model::*, tiles};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::json;
use std::{collections::BTreeMap, time::Duration};

#[derive(Deserialize)]
struct Rational {
    num: i64,
    den: i64,
}

#[derive(Copy, Clone, Deserialize, Debug, PartialEq, Eq)]
#[serde(try_from = "Rational")]
pub(super) struct Points(pub i64);

impl TryFrom<Rational> for Points {
    type Error = &'static str;
    fn try_from(q: Rational) -> std::result::Result<Self, Self::Error> {
        if q.den <= 0 || 6 % q.den != 0 {
            return Err("结算分母须整除 6");
        }
        q.num.checked_mul(6 / q.den).map(Self).ok_or("结算越界")
    }
}
impl Serialize for Points {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        let factor = [6, 3, 2, 1].into_iter().find(|v| self.0 % v == 0).unwrap();
        json!({"num":self.0/factor,"den":6/factor}).serialize(s)
    }
}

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

fn mean(units: i64, n: usize) -> Option<f64> {
    (n > 0).then(|| units as f64 / (6. * n as f64))
}

fn arm(groups: &[Group], select: fn(&super::Pair) -> &Round) -> Value {
    let rows: Vec<_> = groups
        .iter()
        .flat_map(|g| g.pairs.iter().map(move |p| (p.target, g.dealer, select(p))))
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
                total += r.net.0;
            }
        }
        json!({"games":games,"total_net":Points(total),"mean_net":mean(total,games)})
    };
    let progress = |live: bool| {
        let mut reached = Vec::<Moment>::new();
        let mut unknown = 0;
        for &(_, _, r) in &rows {
            if live && r.progress.wait_unknown {
                unknown += 1
            } else if let Some(m) = if live {
                r.progress.first_live_wait
            } else {
                r.progress.first_open
            } {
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
    let mut wins = 0;
    let mut gains = 0;
    let mut gold = 0;
    let mut by_source = json!({});
    for origin in [
        Origin::ZiMo,
        Origin::GangShangHua,
        Origin::HaiDi,
        Origin::DianPao,
        Origin::QiangGang,
    ] {
        let mut k = 0;
        for &(s, _, r) in &rows {
            if r.winner == Some(s) && r.source.is_some_and(|src| src.kind == origin) {
                k += 1;
                gold += usize::from(r.jin_ding);
                gains += r.hu_delta.0;
            }
        }
        wins += k;
        by_source[json!(origin).as_str().unwrap()] = count(k);
    }
    // 同一副可以同时点炮和承包，各类别各记一次。损失只看和牌结算项。
    let loss = |at_risk: fn(Seat, &Round) -> bool| {
        let mut total = 0;
        let mut k = 0;
        for &(s, _, r) in &rows {
            if at_risk(s, r) {
                k += 1;
                total -= r.hu_delta.0;
            }
        }
        let mut stats = count(k);
        stats["total_loss"] = json!(Points(total));
        stats["mean_loss"] = json!(mean(total, k));
        stats
    };
    let mut result = score(None);
    result["dealer"] = score(Some(true));
    result["non_dealer"] = score(Some(false));
    result["decisions"] = json!(
        rows.iter()
            .map(|(_, _, r)| r.target_decisions)
            .sum::<usize>()
    );
    result["draw"] = count(rows.iter().filter(|(_, _, r)| r.winner.is_none()).count());
    result["attack"] = json!({"hu":count(wins),"by_source":by_source,"jin_ding":count(gold),"mean_win_gain":mean(gains,wins)});
    result["defense"] = json!({
        "dian_pao":loss(|s,r|r.source.is_some_and(|src|src.kind==Origin::DianPao&&src.from==Some(s))),
        "robbed":loss(|s,r|r.source.is_some_and(|src|src.kind==Origin::QiangGang&&src.from==Some(s))),
        "cheng_bao":loss(|_,r|r.liability.iter().any(|l|l["kind"]=="cheng_bao")),
        "pei_bao":loss(|_,r|r.liability.iter().any(|l|l["kind"]=="pei_bao"))
    });
    result["progress"] = json!({"first_open":progress(false),"first_live_wait":progress(true)});
    result
}

const RESAMPLES: usize = 2000;
// 0 用于洗牌，低位流用于各座决策，最高三个流已用于 Web 牌桌的种子派生。
const BOOTSTRAP_STREAM: u64 = u64::MAX - 3;
// 每次抽整组的四个差值之和，固定专用流，绝不把同一副牌墙的八场当作独立观测。
fn paired(totals: &[i64], seed: &str, complete: bool) -> Result<Value> {
    let n = totals.len();
    let mut report = json!({"unit":"wall_seed","samples":n,"mean_delta":mean(totals.iter().sum(),4*n),
        "ci95":null,"resamples":0,"evidence":"insufficient"});
    if !complete || n < 2 {
        return Ok(report);
    }
    let mut rng = tiles::stream_rng(seed, BOOTSTRAP_STREAM)?;
    let mut sums = Vec::with_capacity(RESAMPLES);
    for _ in 0..RESAMPLES {
        sums.push(
            (0..n)
                .map(|_| totals[tiles::uniform(&mut rng, n)])
                .sum::<i64>(),
        );
    }
    sums.sort_unstable();
    let lo = sums[RESAMPLES * 25 / 1000 - 1];
    let hi = sums[RESAMPLES * 975 / 1000 - 1];
    report["ci95"] = json!([mean(lo, 4 * n), mean(hi, 4 * n)]);
    report["resamples"] = json!(RESAMPLES);
    if lo > 0 || hi < 0 {
        report["evidence"] = json!(if lo > 0 {
            "positive_interval"
        } else {
            "negative_interval"
        });
    }
    Ok(report)
}

pub(super) fn summarize(groups: &[Group], seed: &str, failures: &[Value]) -> Result<Value> {
    let totals: Vec<i64> = groups
        .iter()
        .map(|g| g.pairs.iter().map(|p| p.delta.0).sum())
        .collect();
    let pairs = groups.iter().flat_map(|g| &g.pairs);
    let decisions: usize = pairs
        .clone()
        .map(|p| p.candidate.decisions + p.baseline.decisions)
        .sum();
    let failed = |code: &str| {
        failures
            .iter()
            .filter(|f| f["failure"]["code"] == code)
            .count()
    };
    Ok(json!({
        "completed_seeds":groups.len(),"games":groups.len()*8,"pairs":groups.len()*4,
        "candidate":arm(groups,|p|&p.candidate),"baseline":arm(groups,|p|&p.baseline),
        "paired":paired(&totals,seed,failures.is_empty())?,
        "quality":{"failed_seeds":failures.len(),"decisions":decisions,"verified_replays":groups.len()*8,
            "diverging_pairs":pairs.filter(|p|p.first_difference.is_some()).count(),
            "illegal_actions":failed("ILLEGAL_ACTION"),"unfinished":failed("UNFINISHED"),
            "replay_mismatches":failed("REPLAY_MISMATCH"),"fallbacks":0,"simulations":0}
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractional_points_stay_exact() {
        let cases = [
            (0, 1, 0),
            (1, 6, 1),
            (-2, 3, -4),
            (5, 2, 15),
            (-50, 1, -300),
        ];
        for (num, den, units) in cases {
            let q = json!({"num":num,"den":den});
            let points: Points = crate::parse(&q).unwrap();
            assert_eq!(points, Points(units));
            assert_eq!(json!(points), q);
        }
        for den in [0, 4, -2] {
            assert!(crate::parse::<Points>(&json!({"num":1,"den":den})).is_err());
        }
    }

    #[test]
    fn bootstrap_samples_whole_seeds_and_withholds_incomplete_intervals() {
        // 每组四个座位合计 240 个六分之一分，折合每副 10 分。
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
