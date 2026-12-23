//! 配对模拟和四家对战共用精确分数、攻防统计与整组自助抽样。
use crate::{
    Result, Value,
    model::Origin,
    score::{Points, SeatResult},
    tiles,
};
use serde::Serialize;
use serde_json::json;

pub(crate) fn mean(units: i64, n: usize) -> Option<f64> {
    (n > 0).then(|| units as f64 / (6. * n as f64))
}

#[derive(Debug, Serialize)]
pub(crate) struct Breakdown {
    pub draw: Value,
    pub attack: Value,
    pub defense: Value,
}

pub(crate) fn dealt_in(r: &SeatResult) -> bool {
    r.source
        .is_some_and(|src| src.kind == Origin::DianPao && src.from == Some(r.seat))
}

/// 和牌损益只取和牌结算项，七皮和十杠已计入整副净分。每类责任每副至多记一次。
pub(crate) fn breakdown(rows: &[&SeatResult]) -> Breakdown {
    let n = rows.len();
    debug_assert!(n > 0);
    let count = |k: usize| json!({"count":k,"rate":k as f64/n as f64});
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
        for r in rows {
            if r.winner == Some(r.seat) && r.source.is_some_and(|src| src.kind == origin) {
                k += 1;
                gold += usize::from(r.jin_ding);
                gains += r.hu_delta.0;
            }
        }
        wins += k;
        by_source[json!(origin).as_str().unwrap()] = count(k);
    }
    let loss = |at_risk: fn(&SeatResult) -> bool| {
        let mut total = 0;
        let mut k = 0;
        for r in rows {
            if at_risk(r) {
                k += 1;
                total -= r.hu_delta.0;
            }
        }
        let mut stats = count(k);
        stats["total_loss"] = json!(Points(total));
        stats["mean_loss"] = json!(mean(total, k));
        stats
    };
    Breakdown {
        draw: count(rows.iter().filter(|r| r.winner.is_none()).count()),
        attack: json!({"hu":count(wins),"by_source":by_source,"jin_ding":count(gold),"mean_win_gain":mean(gains,wins)}),
        defense: json!({
            "dian_pao":loss(dealt_in),
            "robbed":loss(|r|r.source.is_some_and(|src|src.kind==Origin::QiangGang&&src.from==Some(r.seat))),
            "cheng_bao":loss(|r|r.liability.iter().any(|l|l["kind"]=="cheng_bao")),
            "pei_bao":loss(|r|r.liability.iter().any(|l|l["kind"]=="pei_bao"))
        }),
    }
}

pub(crate) const RESAMPLES: usize = 2000;

/// 一次回调是一轮有放回的整组抽样。所有候选使用完全相同的组号和重复次数。
pub(crate) fn bootstrap(
    n: usize,
    seed: &str,
    stream: u64,
    mut record: impl FnMut(&[usize]),
) -> Result<()> {
    debug_assert!(n >= 2);
    let mut rng = tiles::stream_rng(seed, stream)?;
    let mut indices = vec![0; n];
    for _ in 0..RESAMPLES {
        for index in &mut indices {
            *index = tiles::uniform(&mut rng, n);
        }
        record(&indices);
    }
    Ok(())
}

/// 每轮已按六分之一分累加，取分位后才除以观测数，避免先舍入再做差。
pub(crate) fn ci95(sums: Vec<i64>, n: usize) -> Option<[f64; 2]> {
    scaled_ci95(sums, n, 6.)
}

pub(crate) fn scaled_ci95(mut sums: Vec<i64>, n: usize, scale: f64) -> Option<[f64; 2]> {
    if sums.is_empty() {
        return None;
    }
    debug_assert_eq!(sums.len(), RESAMPLES);
    sums.sort_unstable();
    let lo = sums[RESAMPLES * 25 / 1000 - 1];
    let hi = sums[RESAMPLES * 975 / 1000 - 1];
    let divisor = scale * n as f64;
    Some([lo as f64 / divisor, hi as f64 / divisor])
}

pub(crate) fn evidence(interval: Option<[f64; 2]>) -> &'static str {
    match interval {
        Some([lo, _]) if lo > 0. => "positive_interval",
        Some([_, hi]) if hi < 0. => "negative_interval",
        _ => "insufficient",
    }
}
