//! L5 只从公开牌河和明副露估计各家的选择偏好。一次决策内冻结，所有候选共用。
use crate::{
    ai::perception::{Observation, Perception},
    competition::Form,
    model::{Action, Kind, Meld, Seats},
    tiles::Tile,
};
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod checks;
mod styles;

/// 未被认领的普通舍牌和明副露计数，不能据此得知某家有几次机会吃碰。
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Counts {
    chi: u32,
    peng: u32,
    discards: u32,
    outer: u32,
    jiang: u32,
}

fn outer(t: Tile) -> bool {
    t.suit() == 3 || matches!(t.rank(), 1 | 9)
}

impl Counts {
    pub(crate) fn observe(groups: &[Meld], river: impl Iterator<Item = Tile>) -> Self {
        let mut c = Self::default();
        for g in groups {
            match g.kind {
                Kind::Chi => c.chi += 1,
                Kind::Peng | Kind::DianGang | Kind::JiaGang => c.peng += 1,
                Kind::AnGang => (),
            }
        }
        for t in river {
            c.discards += 1;
            c.outer += u32::from(outer(t));
            c.jiang += u32::from(t.is_jiang());
        }
        c
    }

    pub(crate) fn valid(self, hands: u32) -> bool {
        u64::from(self.chi) + u64::from(self.peng) <= 4 * u64::from(hands)
            && self.discards <= 136 * hands
            && u64::from(self.outer) + u64::from(self.jiang) <= u64::from(self.discards)
    }

    // 四项比例与参考值的百分点差。小样本向中性收缩，归属不完整时不用开口密度。
    fn features(self, complete: bool) -> [i32; 4] {
        let deviation = |count: u32, n: u32, center: i64, prior: i64| {
            ((100 * i64::from(count) - center * i64::from(n)) / (i64::from(n) + prior)) as i32
        };
        let opened = self.chi + self.peng;
        [
            if complete {
                deviation(opened, opened + self.discards, 20, 12)
            } else {
                0
            },
            deviation(self.chi, opened, 45, 4),
            deviation(self.outer, self.discards, 50, 10),
            deviation(self.jiang, self.discards, 20, 10),
        ]
    }
}

/// 按固定座位累积一风内已结束各副的公开计数。旧存档缺少的副数不计入。
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct History {
    hands: u32,
    seats: [Counts; 4],
}
impl History {
    pub(crate) fn valid(&self, hands: u32) -> bool {
        (1..=hands).contains(&self.hands) && self.seats.iter().all(|c| c.valid(self.hands))
    }
    pub(crate) fn add(&mut self, rows: [Counts; 4]) {
        self.hands += 1;
        for (p, c) in self.seats.iter_mut().zip(rows) {
            p.chi += c.chi;
            p.peng += c.peng;
            p.discards += c.discards;
            p.outer += c.outer;
            p.jiang += c.jiang;
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct Habits {
    current: Counts,
    previous_hands: u32,
    previous: Counts,
    pub(crate) random_guard: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    style: Option<styles::Distribution>,
    pub(super) weights: Weights,
}

impl Habits {
    pub(crate) fn adjusted(self) -> bool {
        self.weights != Weights::NEUTRAL
    }
    pub(crate) fn has_prior(self) -> bool {
        self.previous_hands > 0
    }
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub(super) struct Weights {
    chi: u16,
    peng: u16,
    outer: u16,
    jiang: u16,
}

// 只在模拟代理已有的备选间调整概率。不把已排除的动作重新加入。
fn category(a: &Action) -> usize {
    match *a {
        Action::Chi { .. } => 0,
        Action::Peng | Action::DianGang => 1,
        Action::Discard { tile } if outer(tile) => 2,
        Action::Discard { tile } if tile.is_jiang() => 3,
        _ => 4,
    }
}

type Coefficients = [[i16; 8]; 4];
// fit_personal 在固定的独立混合桌拟合。行依次为吃、碰杠、弃幺九字、弃将。
// 两组四列依次为本副与此前各副的开口密度、吃占比、幺九字占比、将牌占比。
const MODEL: Coefficients = [
    [-300, 180, 200, -290, -150, 260, 230, -160],
    [-110, 60, 240, 80, 80, 80, 80, 40],
    [150, 60, 290, -10, 150, 140, 310, -50],
    [-310, -140, -250, 250, 150, -240, -150, 20],
];

fn features(current: Counts, previous: Counts, complete: bool) -> [i32; 8] {
    let mut x = [0; 8];
    x[..4].copy_from_slice(&current.features(complete));
    x[4..].copy_from_slice(&previous.features(true));
    x
}

fn factors(model: &Coefficients, x: [i32; 8]) -> [u16; 4] {
    model.map(|row| {
        let raw: i32 = row.iter().zip(x).map(|(&k, v)| i32::from(k) * v).sum();
        (100 + raw / 100).clamp(50, 200) as u16
    })
}

// 当基础随机的似然占比超过初始的三分之一，保留原混合模型。
// 直接用归一化前的似然，不受本轮抽样组数或提前停止的影响。
fn random_guard([basic, shape, adaptive]: [usize; 3]) -> bool {
    2 * basic > shape + adaptive
}

impl Weights {
    pub(super) const NEUTRAL: Self = Self {
        chi: 100,
        peng: 100,
        outer: 100,
        jiang: 100,
    };
    fn predict(current: Counts, previous: Counts, complete: bool) -> Self {
        let [chi, peng, outer, jiang] = factors(&MODEL, features(current, previous, complete));
        Self {
            chi,
            peng,
            outer,
            jiang,
        }
    }
    pub(super) fn adjust(self, actions: &[Action], weights: &mut [usize]) {
        let factors = [self.chi, self.peng, self.outer, self.jiang, 100];
        let mut active = actions
            .iter()
            .zip(weights.iter())
            .filter(|(_, w)| **w > 0)
            .map(|(a, _)| factors[category(a)]);
        let Some(first) = active.next() else {
            return;
        };
        // 比例不变时连随机流也保持原样。
        if active.all(|n| n == first) {
            return;
        }
        for (a, w) in actions.iter().zip(weights) {
            *w *= usize::from(factors[category(a)]);
        }
    }
}

pub(super) fn estimate(
    input: &Observation<'_>,
    memory: Perception,
    form: Option<Form>,
    mixes: &Seats<super::opponents::Mix>,
    version: u32,
) -> Seats<Habits> {
    let complete = memory.remembers_opening();
    let history = form
        .filter(|_| complete)
        .and_then(|f| f.personal)
        .unwrap_or_default();
    let p = &input.position;
    input
        .seat
        .others()
        .map(|s| {
            let current = if let Some(m) = &input.memory {
                let r = &m.rivers[&s];
                Counts::observe(p.groups(s), r.unordered.iter().chain(&r.recent).copied())
            } else {
                Counts::observe(p.groups(s), p.rivers[&s].iter().copied())
            };
            let previous = history.seats[s.index()];
            let random_guard = mixes[&s]
                .evidence
                .is_some_and(|e| random_guard(e.likelihood));
            let style = (version >= 2 && complete && !random_guard)
                .then(|| styles::estimate(current, previous))
                .flatten();
            let weights = if random_guard {
                Weights::NEUTRAL
            } else {
                let base = Weights::predict(current, previous, complete);
                style.map_or(base, |mix| mix.adjust(base))
            };
            (
                s,
                Habits {
                    current,
                    previous,
                    previous_hands: history.hands,
                    random_guard,
                    style,
                    weights,
                },
            )
        })
        .into_iter()
        .collect()
}
