//! v7 保留 v6 的整批打法配额和样本编号。首批只可提前保留 L3，改选须由后批复核。
use super::{Branch, Config, Model, Player, Sample, opponents::Mix, placement};
use crate::{
    ai::{Candidate, WindContext},
    model::*,
};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub(crate) struct Review {
    pub limit: usize,
    pub pilot_samples: usize,
    pub confirmation_samples: usize,
    pub net: Option<Check>,
    pub placement: Option<Check>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Check {
    pub outcome: &'static str,
    pilot_delta: f64,
    confirmation_delta: f64,
    pub strong_threats: Vec<Seat>,
}

impl Check {
    pub(crate) fn accepted(&self) -> bool {
        self.outcome == "confirmed"
    }
}

// 提前结束时报告实际用过的打法次数，保留原有的水平估计。
pub(super) fn recount(config: &Config, seat: Seat, mixes: &mut Seats<Mix>, used: usize) {
    for (k, s) in seat.others().into_iter().enumerate() {
        let m = mixes.get_mut(&s).expect("三家打法");
        [m.basic, m.shape, m.adaptive] = [0; 3];
        for players in &config.lineups[..used] {
            match players[k] {
                Player::Policy(_) => m.basic += 1,
                Player::Modeled {
                    model: Model::Shape,
                    ..
                } => m.shape += 1,
                Player::Modeled {
                    model: Model::Adaptive | Model::Wuhan,
                    ..
                } => m.adaptive += 1,
            }
        }
    }
}

// 两个目标统一为越大越好，全部用未取整展示的内部单位比较。
fn value(branch: &Branch, seat: Seat, wind: Option<WindContext>) -> i64 {
    match wind {
        Some(ctx) => -placement::projection(ctx, seat, branch).0,
        None => branch.net(),
    }
}

fn leader(batch: &[Sample], seat: Seat, wind: Option<WindContext>) -> usize {
    let total = |i: usize| {
        batch
            .iter()
            .map(|s| value(&s.branches[i], seat, wind))
            .sum::<i64>()
    };
    (0..batch[0].branches.len())
        .min_by_key(|&i| -total(i))
        .unwrap()
}

pub(super) fn expand(
    batch: &[Sample],
    seat: Seat,
    wind: Option<WindContext>,
    repeat_dealer: Option<Seat>,
) -> bool {
    // 连庄的追加模拟共享全局步数上限，先补齐再统一结算。
    batch.len() < 2
        || repeat_dealer.is_some_and(|d| {
            batch
                .iter()
                .flat_map(|s| &s.branches)
                .any(|b| b.outcome.as_ref().unwrap().winner == Some(d))
        })
        || leader(batch, seat, None) != 0
        || (wind.is_some() && leader(batch, seat, wind) != 0)
}

pub(super) struct Comparison<'a> {
    pub seat: Seat,
    pub actions: &'a [Action],
    pub rows: &'a [Candidate],
    pub opponents: &'a Seats<Mix>,
    pub trials: &'a [Sample],
    pub split: usize,
}

impl Comparison<'_> {
    pub fn check(&self, from: &Action, to: &Action, wind: Option<WindContext>) -> Check {
        let index = |a| self.actions.iter().position(|x| x == a).expect("入围动作");
        let (base, next) = (index(from), index(to));
        let risk = |a, s| {
            self.rows
                .iter()
                .find(|r| &r.action == a)
                .and_then(|r| r.facts.as_ref()?.tactics.as_ref())
                .map_or(0, |p| p.risk(s))
        };
        let threats = self
            .opponents
            .iter()
            .filter_map(|(&s, m)| {
                // 内战固定三家强手，既不推断等级也不虚构牌河证据。
                let strong = m
                    .evidence
                    .map_or(m.adaptive > 0 && m.basic + m.shape == 0, |e| {
                        let [weak, medium, strong] = e.likelihood;
                        strong >= weak + medium
                    });
                (strong && risk(to, s) > risk(from, s)).then_some(s)
            })
            .collect();
        let gains: Vec<_> = self
            .trials
            .iter()
            .map(|t| {
                value(&t.branches[next], self.seat, wind)
                    - value(&t.branches[base], self.seat, wind)
            })
            .collect();
        let (pilot, confirmation) = gains.split_at(self.split);
        let same = leader(&self.trials[..self.split], self.seat, wind) == next;
        assess(
            pilot,
            confirmation,
            same,
            threats,
            if wind.is_some() { placement::SCALE } else { 6. },
        )
    }
}

// 此处是改选保护条件。两批共享分层配额，不能解释为两次独立显著性检验。
fn assess(
    pilot: &[i64],
    confirmation: &[i64],
    same: bool,
    strong_threats: Vec<Seat>,
    scale: f64,
) -> Check {
    let a = pilot.iter().sum::<i64>();
    let b = confirmation.iter().sum::<i64>();
    let outcome = if !same || a <= 0 {
        "pilot_disagrees"
    } else if b <= 0 {
        "not_confirmed"
    } else if confirmation.len() > 1 && b <= *confirmation.iter().max().unwrap() {
        "single_gain"
    } else if !strong_threats.is_empty() && {
        // 加大对疑似强手的风险时，去掉最好结果并将最差损失重算一次。
        let both = pilot.iter().chain(confirmation).copied();
        a + b - both.clone().max().unwrap() + both.min().unwrap().min(0) <= 0
    } {
        "defense"
    } else {
        "confirmed"
    };
    Check {
        outcome,
        pilot_delta: a as f64 / (pilot.len() as f64 * scale),
        confirmation_delta: b as f64 / (confirmation.len() as f64 * scale),
        strong_threats,
    }
}

#[cfg(test)]
mod checks;
