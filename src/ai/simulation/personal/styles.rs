//! L5 v2 在 v1 的个人习惯基础上，按公开证据混合四种打法的修正量。
//! 表格顺序固定为均衡、进攻、防守、做大牌。配置中的真实风格不进入估计。
use super::{Counts, Weights};
use serde::Serialize;

pub(super) type Evidence = [u32; 5];
pub(super) type Rates = [[i16; 5]; 4];
pub(super) type Correction = [i16; 4];

// fit_styles 从自我对战统计吃、碰杠、弃幺九字、弃将、其他弃牌的相对对数频率。
pub(super) const RATES: Rates = [
    [0, 0, 0, 0, 0],
    [17, 17, -14, -22, 35],
    [-81, -1, 17, 13, -17],
    [-73, 44, -2, 15, 16],
];
pub(super) const DIVISOR: i64 = 16;
// 每行对应一种风格，四列依次为吃、碰杠、弃幺九字和弃将的修正百分点。
pub(super) const CORRECTIONS: [Correction; 4] = [
    [94, 89, 95, -71],
    [106, 89, 92, -77],
    [-127, -103, 102, -89],
    [-91, 97, 114, -102],
];

impl Counts {
    pub(super) fn evidence(self) -> Evidence {
        [
            self.chi,
            self.peng,
            self.outer,
            self.jiang,
            self.discards - self.outer - self.jiang,
        ]
    }
}

pub(super) fn combine(current: Counts, previous: Counts) -> Evidence {
    let a = current.evidence();
    let b = previous.evidence();
    std::array::from_fn(|i| a[i] + b[i])
}

// 千分比，加总恰为 1000。计算仅用整数，避免候选和回放跨平台漂移。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Distribution {
    balanced: u16,
    aggressive: u16,
    defensive: u16,
    big_hand: u16,
}

pub(super) fn probabilities(rates: Rates, divisor: i64, x: Evidence) -> [u16; 4] {
    let logits = rates.map(|row| {
        let score: i64 = row
            .into_iter()
            .zip(x)
            .map(|(k, v)| i64::from(k) * i64::from(v))
            .sum();
        score / divisor
    });
    let peak = *logits.iter().max().unwrap();
    let raw = super::super::strength::likelihood(logits.map(|v| (v - peak).max(-160) as i16));
    let total = raw.iter().sum::<usize>();
    let mut parts = raw.map(|v| (v * 1000 / total) as u16);
    let mut order = [0, 1, 2, 3];
    order.sort_by_key(|&k| std::cmp::Reverse(1000 * raw[k] % total));
    for &k in order
        .iter()
        .take(1000 - usize::from(parts.iter().sum::<u16>()))
    {
        parts[k] += 1;
    }
    parts
}

pub(super) fn estimate(current: Counts, previous: Counts) -> Option<Distribution> {
    let x = combine(current, previous);
    if x == [0; 5] {
        return None;
    }
    let [balanced, aggressive, defensive, big_hand] = probabilities(RATES, DIVISOR, x);
    Some(Distribution {
        balanced,
        aggressive,
        defensive,
        big_hand,
    })
}

pub(super) fn adjusted(base: [u16; 4], mix: [u16; 4], corrections: [Correction; 4]) -> [u16; 4] {
    std::array::from_fn(|k| {
        let delta: i32 = (0..4)
            .map(|j| i32::from(mix[j]) * i32::from(corrections[j][k]))
            .sum();
        (i32::from(base[k]) + delta / 1000).clamp(50, 200) as u16
    })
}

impl Distribution {
    pub(super) fn adjust(self, base: Weights) -> Weights {
        let [chi, peng, outer, jiang] = adjusted(
            [base.chi, base.peng, base.outer, base.jiang],
            [
                self.balanced,
                self.aggressive,
                self.defensive,
                self.big_hand,
            ],
            CORRECTIONS,
        );
        Weights {
            chi,
            peng,
            outer,
            jiang,
        }
    }
}
