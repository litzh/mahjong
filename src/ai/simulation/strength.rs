//! 只从已经归属的公开牌河和明副露提取线索。训练标签和实战玩家配置不进入特征。
use super::{
    Config, Perception, Strategy,
    opponents::{Mix, proxy},
};
use crate::{
    Result,
    ai::Observation,
    competition::{Form, Reading},
    model::{Kind, Meld, Position, SEATS, Seats},
    tiles::{self, Tile},
};
use serde::Serialize;

#[cfg(test)]
mod checks;

const N: usize = 20;
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
struct Features([i16; N]);

impl Features {
    fn observe(river: &[Tile], groups: &[Meld]) -> Self {
        let mut x = [0; N];
        let river = &river[..river.len().min(7)];
        // 按先后分别统计第 1 张、第 2~3 张、第 4~7 张的字、幺九、将和其他中张。
        for (i, t) in river.iter().enumerate() {
            let offset = match i {
                0 => 0,
                1 | 2 => 4,
                _ => 8,
            };
            let kind = if t.suit() == 3 {
                0
            } else if matches!(t.rank(), 1 | 9) {
                1
            } else if t.is_jiang() {
                2
            } else {
                3
            };
            x[offset + kind] += 1;
        }
        // 同牌或同门相邻、嵌张只表示可能在拆搭。无法从牌河确定手牌结构。
        for pair in river.windows(2) {
            let [a, b] = [pair[0], pair[1]];
            if a == b {
                x[12] += 1;
            } else if a.suit() < 3 && a.suit() == b.suit() {
                match a.rank().abs_diff(b.rank()) {
                    1 => x[13] += 1,
                    2 => x[14] += 1,
                    _ => {}
                }
            }
        }
        let mut suits = [0u8; 4];
        for m in groups.iter().filter(|m| m.open()) {
            match m.kind {
                Kind::Chi => {
                    x[15] += 1;
                    if let Some(tile) = m.take
                        && m.tiles.iter().any(|t| *t < tile)
                        && m.tiles.iter().any(|t| *t > tile)
                    {
                        x[16] += 1;
                    }
                }
                Kind::Peng | Kind::JiaGang => x[17] += 1,
                Kind::DianGang => x[18] += 1,
                Kind::AnGang => unreachable!(),
            }
            if let Some(t) = m.tiles.first() {
                suits[t.suit() as usize] += 1;
            }
        }
        x[19] = i16::from(suits.into_iter().max().unwrap().saturating_sub(1));
        Self(x)
    }
}

// 以 L3 为参照的 L1、L2 对数几率，以及每个等级对应的三种续局打法（每行 20 份）。
// 参数在离线校准后冻结。版本由策略选择，切换计番选项不会暗中更换模型。
pub(super) struct Calibration {
    coefficients: [[i16; N]; 2],
    pub(super) policy_mix: [[usize; 3]; 3],
}

pub(super) const V6: Calibration = Calibration {
    coefficients: [
        [
            -22, 9, 30, 34, -5, -2, 20, 16, 1, -5, 7, 6, -5, 2, 6, -18, 2, -14, -7, -4,
        ],
        [
            -7, 10, 4, 17, 0, -2, 0, 6, 5, -3, -2, 2, -7, -6, 0, 1, 1, 1, 1, -1,
        ],
    ],
    policy_mix: [[20, 0, 0], [4, 15, 1], [2, 6, 12]],
};

// 按第 5 版牌谱的默认规则重训。只有 L1 对相邻牌的系数及 L2 的打法配比变动。
pub(super) const V8: Calibration = Calibration {
    coefficients: [
        [
            -22, 9, 30, 34, -5, -2, 20, 16, 1, -5, 7, 6, -5, 1, 6, -18, 2, -14, -7, -4,
        ],
        V6.coefficients[1],
    ],
    policy_mix: [[20, 0, 0], [4, 14, 2], [2, 6, 12]],
};

impl Features {
    fn reading(self, model: &Calibration) -> [i8; 2] {
        model.coefficients.map(|row| {
            row.iter()
                .zip(self.0)
                .map(|(w, n)| w * n)
                .sum::<i16>()
                .clamp(-64, 64) as i8
        })
    }
}

// 上层仅在本副结束时传入无玩家视角的公开牌面。没有任何手牌或机会窗口标签。
pub(crate) fn completed(p: &Position) -> (Reading, Reading) {
    let features = SEATS.map(|s| Features::observe(&p.rivers[&s], p.groups(s)));
    (
        features.map(|f| f.reading(&V6)),
        features.map(|f| f.reading(&V8)),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Evidence {
    pub chi: usize,
    pub peng: usize,
    pub kong: usize,
    pub links: usize,
    pub previous_hands: u32,
    pub likelihood: [usize; 3],
}

// 整数查表近似 exp(-d/16)。缩放至 10000，避免平台浮点差异进入动作抽样。
pub(super) fn likelihood<const N: usize>(logits: [i16; N]) -> [usize; N] {
    let peak = *logits.iter().max().unwrap();
    logits.map(|v| {
        let d = (peak - v) as usize;
        const EXP: [usize; 16] = [
            10000, 9394, 8825, 8290, 7788, 7316, 6873, 6456, 6065, 5698, 5353, 5028, 4724, 4437,
            4169, 3916,
        ];
        (0..d / 16)
            .fold(EXP[d % 16], |x, _| (x * 3679 + 5000) / 10000)
            .max(1)
    })
}

impl Calibration {
    pub(super) fn estimate(
        &self,
        river: &[Tile],
        groups: &[Meld],
        past: [i8; 2],
        hands: u32,
        samples: usize,
    ) -> Mix {
        let features = Features::observe(river, groups);
        let x = features.0;
        let [a, b] = features.reading(self);
        let weights = likelihood([
            i16::from(a) + i16::from(past[0]),
            i16::from(b) + i16::from(past[1]),
            0,
        ]);
        let evidence = Evidence {
            chi: x[15] as usize,
            peng: x[17] as usize,
            kong: x[18] as usize,
            links: (x[12] + x[13] + x[14]) as usize,
            previous_hands: hands,
            likelihood: weights,
        };
        let [basic, shape, adaptive] = self.allocate(weights, samples);
        Mix {
            opening_discards: river.len().min(7),
            basic,
            shape,
            adaptive,
            evidence: Some(evidence),
        }
    }

    fn allocate(&self, weights: [usize; 3], samples: usize) -> [usize; 3] {
        // 按三档估计加权，再用最大余数法分配有限组数。余数相同先取较强档。
        let raw = [0, 1, 2].map(|k| {
            weights
                .iter()
                .zip(self.policy_mix)
                .map(|(w, row)| w * row[k])
                .sum::<usize>()
                * samples
        });
        let sum = 20 * weights.iter().sum::<usize>();
        let mut quota = raw.map(|x| x / sum);
        let mut order = [2, 1, 0];
        order.sort_by_key(|&i| std::cmp::Reverse(raw[i] % sum));
        for &i in order.iter().take(samples - quota.iter().sum::<usize>()) {
            quota[i] += 1;
        }
        quota
    }
}

impl Config {
    pub(super) fn stratify(
        &mut self,
        input: &Observation<'_>,
        perception: Perception,
        form: Option<Form>,
        version: u32,
    ) -> Result<Seats<Mix>> {
        const STREAM: u64 = 0x5354_5241_5400_0000;
        let exact = perception.remembers_opening();
        let history = if exact {
            form.unwrap_or_default()
        } else {
            Form::default()
        };
        let (model, prior) = if version >= 8 {
            (&V8, history.logits_v8.unwrap_or(history.logits))
        } else {
            (&V6, history.logits)
        };
        self.lineups = vec![self.opponents; self.samples];
        let mut mixes = Seats::new();
        for (k, s) in input.seat.others().into_iter().enumerate() {
            let river: &[Tile] = if !exact {
                &[]
            } else if let Some(m) = &input.memory {
                &m.rivers[&s].recent
            } else {
                &input.position.rivers[&s]
            };
            let mix = model.estimate(
                river,
                input.position.groups(s),
                prior[s.index()],
                history.hands,
                self.samples,
            );
            // 分座位独立洗牌，固定各档总次数。重排候选、追加连庄都不重新抽取。
            let mut rng = tiles::stream_rng(&self.sample_seed, STREAM | s.index() as u64)?;
            let mut slots: Vec<_> = (0..self.samples).collect();
            for i in (1..self.samples).rev() {
                slots.swap(i, tiles::uniform(&mut rng, i + 1));
            }
            for (i, row) in self.lineups.iter_mut().enumerate() {
                row[k] = proxy(if slots[i] < mix.basic {
                    Strategy::Basic
                } else if slots[i] < mix.basic + mix.shape {
                    Strategy::Heuristic
                } else {
                    Strategy::Intermediate
                });
            }
            mixes.insert(s, mix);
        }
        Ok(mixes)
    }
}
