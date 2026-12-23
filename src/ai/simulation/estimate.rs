//! 一次观测是同一假设局面下所有候选的终局净分。所有列始终按样本编号对齐。
use super::{Config, Sample};
use crate::{
    Result,
    model::Action,
    score::{Points, SeatResult},
    stats,
};
use serde::Serialize;
use std::cmp::{Ordering, Reverse};

// 与分牌、模拟玩家选牌及 Arena 的重采样流分离。低 32 位为起始样本编号。
pub(super) const BOOTSTRAP_STREAM: u64 = 0x424f_4f54_0000_0000;

#[derive(Serialize)]
pub(super) struct Estimate {
    pub samples: usize,
    truncated_samples: usize,
    failed_samples: usize,
    resamples: usize,
    pub(super) ranking: Vec<Ranked>,
    pub(super) pairs: Vec<Comparison>,
}

#[derive(Debug, Serialize)]
struct Repeat {
    rate: f64,
    mean_current: f64,
    mean_extra: f64,
}

#[derive(Debug, Serialize)]
pub struct Ranked {
    pub rank: usize,
    pub action: Action,
    total_net: Points,
    pub mean_net: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) forecast: Option<super::defense::Forecast>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) wind: Option<super::placement::Projection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    repeat: Option<Repeat>,
    pub ci95: Option<[f64; 2]>,
    #[serde(flatten)]
    breakdown: stats::Breakdown,
}

#[derive(Serialize)]
pub(super) struct Comparison {
    left: Action,
    pub(super) right: Action,
    better: usize,
    equal: usize,
    worse: usize,
    pub(super) mean_delta: f64,
    pub(super) ci95: Option<[f64; 2]>,
    evidence: &'static str,
}

struct Column<'a> {
    action: &'a Action,
    order: usize,
    rows: Vec<&'a SeatResult>,
    total: i64,
    values: Vec<i64>,
    repeat: Option<Repeat>,
    sums: Vec<i64>,
}

impl Column<'_> {
    fn compare(&self, other: &Self) -> Comparison {
        let n = self.rows.len();
        let (mut better, mut equal, mut worse) = (0, 0, 0);
        for (a, b) in self.values.iter().zip(&other.values) {
            match a.cmp(b) {
                Ordering::Greater => better += 1,
                Ordering::Equal => equal += 1,
                Ordering::Less => worse += 1,
            }
        }
        // 同一轮抽样的总分先相减，再取差值分位数。两条边际区间不能直接相减。
        let differences = self
            .sums
            .iter()
            .zip(&other.sums)
            .map(|(a, b)| a - b)
            .collect();
        let ci95 = stats::ci95(differences, n);
        Comparison {
            left: self.action.clone(),
            right: other.action.clone(),
            better,
            equal,
            worse,
            mean_delta: stats::mean(self.total - other.total, n).unwrap(),
            ci95,
            evidence: stats::evidence(ci95),
        }
    }
}

pub(super) fn summarize(
    actions: &[Action],
    legal: &[Action],
    trials: &[Sample],
    failed_samples: usize,
    config: &Config,
) -> Result<Option<Estimate>> {
    let complete: Vec<_> = trials.iter().filter(|s| s.complete).collect();
    let n = complete.len();
    if n == 0 {
        return Ok(None);
    }
    let mut columns: Vec<_> = actions
        .iter()
        .enumerate()
        .map(|(index, action)| {
            let rows: Vec<_> = complete
                .iter()
                .map(|sample| {
                    &sample.branches[index]
                        .outcome
                        .as_ref()
                        .expect("完整样本各分支均已终局")
                        .target
                })
                .collect();
            let repeats = complete.iter().map(|s| s.branches[index].repeat);
            let values: Vec<_> = complete.iter().map(|s| s.branches[index].net()).collect();
            let total = values.iter().sum();
            let current = rows.iter().map(|r| r.net.0).sum::<i64>();
            let count = repeats.flatten().count();
            Column {
                action,
                order: legal.iter().position(|a| a == action).expect("已校验候选"),
                total,
                values,
                repeat: (count > 0).then(|| Repeat {
                    rate: count as f64 / n as f64,
                    mean_current: stats::mean(current, n).unwrap(),
                    mean_extra: stats::mean(total - current, n).unwrap(),
                }),
                rows,
                sums: vec![],
            }
        })
        .collect();
    // 分母相同，按精确整数总分比较。并列时按引擎的合法动作顺序展示。
    columns.sort_by_key(|c| (Reverse(c.total), c.order));

    // 截断样本可能系统性排除长对局。仅保留条件均值，不据此给出区间证据。
    let truncated_samples = trials.len() - n;
    if n >= 2 && truncated_samples == 0 && failed_samples == 0 {
        let stream = BOOTSTRAP_STREAM | u64::from(config.sample_offset);
        stats::bootstrap(n, &config.sample_seed, stream, |indices| {
            for c in &mut columns {
                c.sums.push(indices.iter().map(|&i| c.values[i]).sum());
            }
        })?;
    }
    let resamples = columns[0].sums.len();
    let mut pairs = Vec::new();
    for (i, left) in columns.iter().enumerate() {
        for right in &columns[i + 1..] {
            pairs.push(left.compare(right));
        }
    }
    let mut rank = 0;
    let mut last = None;
    let mut ranking = Vec::with_capacity(columns.len());
    for c in columns {
        if last != Some(c.total) {
            rank = ranking.len() + 1;
            last = Some(c.total);
        }
        ranking.push(Ranked {
            rank,
            action: c.action.clone(),
            total_net: Points(c.total),
            repeat: c.repeat,
            forecast: None,
            wind: None,
            mean_net: stats::mean(c.total, n).unwrap(),
            ci95: stats::ci95(c.sums, n),
            breakdown: stats::breakdown(&c.rows),
        });
    }
    Ok(Some(Estimate {
        samples: n,
        truncated_samples,
        failed_samples,
        resamples,
        ranking,
        pairs,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ai::simulation::Branch,
        model::{Phase, Seat},
        score::Outcome,
    };
    use serde_json::json;

    fn branch(units: i64) -> Branch {
        let net = json!({"A":Points(units),"B":Points(-units),"C":Points(0),"D":Points(0)});
        let end = json!({"kind":"huang_zhuang","entries":[],"delta":net});
        Branch {
            steps: 1,
            repeat: None,
            phase: Phase::Ended,
            wall_left: 9,
            won_claim: None,
            outcome: Some(Outcome::read(&end, Seat::A).unwrap()),
        }
    }

    fn config(samples: usize) -> Config {
        crate::parse(&json!({"sample_seed":"73","samples":samples})).unwrap()
    }

    #[test]
    fn bootstrapping_keeps_correlated_scores_paired_down_to_one_sixth() {
        // 两列模拟净分都大幅波动，但第二列每次恰好多得六分之一分。
        let actions = [Action::Pass, Action::Hu];
        let trials: Vec<_> = [-1200, 3600, -2400]
            .into_iter()
            .enumerate()
            .map(|(i, n)| Sample::new(i as u32, vec![branch(n), branch(n + 1)]))
            .collect();
        let estimate = summarize(&actions, &actions, &trials, 0, &config(3))
            .unwrap()
            .unwrap();
        assert_eq!(estimate.ranking[0].action, Action::Hu);
        assert_eq!(estimate.ranking[0].total_net, Points(3));
        assert_eq!(estimate.ranking[0].mean_net, 1. / 6.);
        assert_eq!(estimate.ranking[1].ci95, Some([-400., 600.]));
        let pair = &estimate.pairs[0];
        assert_eq!(pair.better, 3);
        assert_eq!(pair.mean_delta, 1. / 6.);
        assert_eq!(pair.ci95, Some([1. / 6.; 2]));
        assert_eq!(pair.evidence, "positive_interval");
    }

    #[test]
    fn failed_samples_do_not_dilute_scores_or_support_intervals() {
        let actions = [Action::Pass, Action::Hu];
        let trials = [
            Sample::new(0, vec![branch(-60), branch(60)]),
            Sample::new(2, vec![branch(-60), branch(60)]),
        ];
        let config = config(3);
        let est = summarize(&actions, &actions, &trials, 1, &config)
            .unwrap()
            .unwrap();
        assert_eq!(est.samples, 2);
        assert_eq!(est.failed_samples, 1);
        assert_eq!(est.truncated_samples, 0);
        assert_eq!(est.ranking[0].mean_net, 10.);
        assert_eq!(est.pairs[0].mean_delta, 20.);
        assert_eq!(est.resamples, 0);
        assert!(est.ranking[0].ci95.is_none());
        assert!(est.pairs[0].ci95.is_none());
        assert_eq!(est.pairs[0].evidence, "insufficient");
        assert!(
            summarize(&actions, &actions, &[], 3, &config)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn interim_gain_and_overlapping_liabilities_count_once_in_net() {
        // A 先收 300 分，再点炮承担 180 分。即使有两条承包原因，仍只放炮、承包各一次。
        let end = json!({
            "kind":"hu","winner":"B","source":{"type":"dian_pao","from":"A"},
            "delta":{"A":Points(720),"B":Points(480),"C":Points(-600),"D":Points(-600)},
            "entries":[
                {"kind":"qi_pi","seat":"A","delta":{"A":Points(1800),"B":Points(-600),"C":Points(-600),"D":Points(-600)}},
                {"kind":"hu","seat":"B","jin_ding":false,
                 "delta":{"A":Points(-1080),"B":Points(1080),"C":Points(0),"D":Points(0)},
                 "liability":[{"seat":"A","kind":"cheng_bao","reason":"tui_jin"},
                              {"seat":"A","kind":"cheng_bao","reason":"quan_qiu_ren"}]}
            ]
        });
        let mut b = branch(0);
        b.outcome = Some(Outcome::read(&end, Seat::A).unwrap());
        let actions = [Action::Pass];
        let est = summarize(
            &actions,
            &actions,
            &[Sample::new(0, vec![b])],
            0,
            &config(1),
        )
        .unwrap()
        .unwrap();
        assert!(est.pairs.is_empty());
        let row = &est.ranking[0];
        assert_eq!(row.total_net, Points(720));
        assert_eq!(row.mean_net, 120.);
        for category in ["dian_pao", "cheng_bao"] {
            let risk = &row.breakdown.defense[category];
            assert_eq!(risk["count"], 1);
            assert_eq!(risk["mean_loss"], 180.);
            assert_eq!(risk["total_loss"], json!(Points(1080)));
        }
        assert_eq!(row.breakdown.defense["robbed"]["count"], 0);
        assert!(row.breakdown.defense["pei_bao"]["mean_loss"].is_null());
    }
}
