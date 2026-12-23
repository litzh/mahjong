//! 一风赛在同一组模拟上另算名次，不改变牌张采样、原始净分或真实结算。
use super::{
    Sample,
    estimate::{BOOTSTRAP_STREAM, Ranked},
};
use crate::{
    Result,
    competition::{WIND, WindContext, rank},
    model::*,
    stats,
};
use serde::Serialize;

// 对照实验中一副两家分差变化的均方根约为 300 分。剩余庄次越多，
// 分差越容易被后续波动覆盖。只用此尺度平滑名次，不能当作实测胜率。
const GAP_SCALE: f64 = 300. * 6.;
pub(super) const SCALE: f64 = 1_000_000.;

#[derive(Debug, Serialize)]
pub(super) struct Projection {
    projected_rank: f64,
    first_rate: f64,
    finish_rate: f64,
}

#[derive(Debug, Serialize)]
pub(crate) struct Decision {
    #[serde(flatten)]
    context: WindContext,
    remaining: usize,
    rank: usize,
    net_choice: Action,
    pub(crate) leader: Action,
    compared_to: Action,
    mean_rank_gain: f64,
    ci95: Option<[f64; 2]>,
    pub(crate) changed: bool,
}

// 终场用实际名次，包含并列。未终场按三位对手各自领先的可能性估计名次。
// 分差相对剩余波动很小时近似线性，接近收官时跨过直接对手更重要。
fn forecast(scores: [i64; 4], seat: Seat, remaining: usize) -> f64 {
    if remaining == 0 {
        return rank(scores, seat) as f64;
    }
    let variance = GAP_SCALE * GAP_SCALE * remaining as f64;
    let mut result = 1.;
    for other in seat.others() {
        let gap = (scores[other.index()] - scores[seat.index()]) as f64;
        result += 0.5 + 0.5 * gap / (gap * gap + variance).sqrt();
    }
    result
}

pub(super) fn projection(
    context: WindContext,
    seat: Seat,
    branch: &super::Branch,
) -> (i64, bool, bool) {
    let end = branch.outcome.as_ref().expect("仅比较完整样本");
    let scores = SEATS.map(|s| {
        let k = s.index();
        context.balance[k] + end.delta[&s].0 + branch.repeat.map_or(0, |r| r.delta[k])
    });
    // 庄家和牌的分支已经追加模拟了一副，只有再次连庄才未交庄。
    let left =
        WIND - context.rotations - 1 + usize::from(branch.repeat.is_some_and(|r| r.continues));
    (
        (forecast(scores, seat, left) * SCALE).round() as i64,
        rank(scores, seat) == 1,
        left == 0,
    )
}

pub(super) fn evaluate(
    context: WindContext,
    seat: Seat,
    actions: &[Action],
    trials: &[Sample],
    seed: &str,
    ranking: &mut [Ranked],
    net_choice: &Action,
) -> Result<Decision> {
    let n = trials.len();
    let remaining = WIND - context.rotations;
    let mut columns = Vec::with_capacity(actions.len());
    for row in ranking.iter_mut() {
        let i = actions
            .iter()
            .position(|a| *a == row.action)
            .expect("入围动作");
        let (mut first, mut finished) = (0, 0);
        let mut values = Vec::with_capacity(n);
        for trial in trials {
            let (value, won, done) = projection(context, seat, &trial.branches[i]);
            first += usize::from(won);
            finished += usize::from(done);
            values.push(value);
        }
        let total = values.iter().sum::<i64>();
        row.wind = Some(Projection {
            projected_rank: total as f64 / (SCALE * n as f64),
            first_rate: first as f64 / n as f64,
            finish_rate: finished as f64 / n as f64,
        });
        columns.push((total, &row.action, values));
    }
    // 名次相同保留原来的净分决策。只有配对名次收益的区间下界大于零才改选。
    columns.sort_by_key(|(sum, action, _)| (*sum, *action != net_choice));
    let best = &columns[0];
    let other = if best.1 == net_choice {
        &columns[1]
    } else {
        columns
            .iter()
            .find(|c| c.1 == net_choice)
            .expect("净分决策始终入围")
    };
    let mut sums = Vec::with_capacity(stats::RESAMPLES);
    stats::bootstrap(n, seed, BOOTSTRAP_STREAM, |indices| {
        sums.push(indices.iter().map(|&i| other.2[i] - best.2[i]).sum());
    })?;
    let ci95 = stats::scaled_ci95(sums, n, SCALE);
    Ok(Decision {
        context,
        remaining,
        rank: rank(context.balance, seat),
        net_choice: net_choice.clone(),
        leader: best.1.clone(),
        compared_to: other.1.clone(),
        mean_rank_gain: (other.0 - best.0) as f64 / (n as f64 * SCALE),
        ci95,
        changed: best.1 != net_choice && ci95.is_some_and(|[lo, _]| lo > 0.),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Seat::*;

    #[test]
    fn tied_places_are_exact_only_when_the_last_dealer_passes() {
        let scores = [1200, 1200, 0, -2400];
        assert_eq!(forecast(scores, A, 0), 1.);
        assert_eq!(forecast(scores, B, 0), 1.);
        assert_eq!(forecast(scores, C, 0), 3.);
        assert_eq!(forecast(scores, D, 0), 4.);
        assert_eq!(forecast([0; 4], A, 1), 2.5);
        assert!(forecast(scores, A, 1) < forecast(scores, A, 12));
        assert!(forecast(scores, D, 1) > forecast(scores, D, 12));
        assert_eq!(forecast([1, 0, -2, 1], B, 0), 3.);
    }
}
