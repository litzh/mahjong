//! 每个样本为三家各抽一次打法，所有候选及连庄续副复用。绝不从补全局面推断水平。
use super::{Config, Model, Perception, Player, Profile, Strategy, basic};
use crate::{
    Result,
    ai::sampling::Signal,
    model::{Seat, Seats},
    tiles,
};
use serde::Serialize;

// 见 calibrate_opponent_models。依次按有序牌河长度 1..3、L1/L2/L3、read_weight 0..6 分桶。
pub(in crate::ai) const CALIBRATION: [[[usize; 7]; 3]; 3] = [
    [
        [0, 508, 0, 132, 0, 0, 0],
        [0, 215, 0, 425, 0, 0, 0],
        [0, 122, 0, 518, 0, 0, 0],
    ],
    [
        [413, 85, 16, 66, 0, 0, 55],
        [91, 61, 27, 131, 0, 0, 329],
        [78, 31, 27, 51, 0, 0, 453],
    ],
    [
        [387, 111, 32, 9, 18, 34, 31],
        [78, 68, 49, 11, 54, 87, 280],
        [67, 43, 17, 18, 47, 61, 379],
    ],
];

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub struct Mix {
    pub opening_discards: usize,
    pub basic: usize,
    pub shape: usize,
    pub adaptive: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<super::strength::Evidence>,
}

impl Mix {
    pub(super) fn estimate(opening_discards: usize, weight: u8) -> Self {
        // 三档先验相同。每档加 8 次伪计数，只有一张牌时再与先验各取一半。
        let [basic, shape, adaptive] = if opening_discards == 0 {
            [1; 3]
        } else {
            let w = CALIBRATION[opening_discards - 1].map(|row| row[weight as usize] + 8);
            if opening_discards == 1 {
                let total: usize = w.iter().sum();
                w.map(|x| 3 * x + total)
            } else {
                w
            }
        };
        Self {
            opening_discards,
            basic,
            shape,
            adaptive,
            evidence: None,
        }
    }
}

pub(super) fn proxy(level: Strategy) -> Player {
    let model = match level {
        Strategy::Uniform => return Player::Policy(Profile::new(Strategy::Uniform)),
        Strategy::Basic => return basic(),
        Strategy::Heuristic => Model::Shape,
        Strategy::Intermediate | Strategy::MonteCarlo | Strategy::Personalized => Model::Adaptive,
    };
    Player::Modeled {
        model,
        perception: Perception::FULL,
    }
}

impl Config {
    pub(super) fn set_models(
        &mut self,
        seat: Seat,
        perception: Perception,
        signals: Option<&Seats<Signal>>,
        reference: Option<[Strategy; 3]>,
    ) -> Option<Seats<Mix>> {
        if let Some(levels) = reference {
            self.opponents = levels.map(proxy);
            return None;
        }
        let others = seat.others();
        let mix = others.map(|s| {
            let signal = signals.and_then(|m| m.get(&s)).copied().unwrap_or_default();
            let n = if perception.remembers_opening() {
                signal.ordered_discards.min(3)
            } else {
                0
            };
            Mix::estimate(n, signal.read_weight)
        });
        self.mix = Some(mix);
        Some(others.into_iter().zip(mix).collect())
    }

    pub(super) fn players(&self, seat: Seat, index: u32) -> Result<Seats<Player>> {
        const LEVEL_STREAM: u64 = 0x4f50_504f_0000_0000;
        let lineup = if !self.lineups.is_empty() {
            self.lineups[(index - self.sample_offset) as usize]
        } else if let Some(mix) = self.mix {
            let mut rng = tiles::stream_rng(&self.sample_seed, LEVEL_STREAM | u64::from(index))?;
            mix.map(|m| {
                let n = tiles::uniform(&mut rng, m.basic + m.shape + m.adaptive);
                proxy(if n < m.basic {
                    Strategy::Basic
                } else if n < m.basic + m.shape {
                    Strategy::Heuristic
                } else {
                    Strategy::Intermediate
                })
            })
        } else {
            self.opponents
        };
        let mut players = Seats::from([(seat, self.profile)]);
        players.extend(seat.others().into_iter().zip(lineup));
        Ok(players)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn one_discard_stays_uncertain_and_strong_evidence_moves_the_mix_both_ways() {
        let one = Mix::estimate(1, 1);
        assert!(one.basic > one.shape && one.basic < one.shape + one.adaptive);
        let weak = Mix::estimate(3, 0);
        assert!(weak.basic > weak.shape + weak.adaptive);
        let strong = Mix::estimate(3, 6);
        assert!(strong.adaptive > strong.basic + strong.shape);
    }

    #[test]
    fn sample_index_fixes_the_same_lineup_for_repeated_deals_and_all_candidates() {
        let mut config: Config =
            serde_json::from_value(json!({"sample_seed":"321","samples":8})).unwrap();
        config.mix = Some([Mix::estimate(0, 0); 3]);
        let lineup = |i| json!(config.players(Seat::D, i).unwrap());
        let samples: Vec<_> = (0..8).map(lineup).collect();
        assert!(samples.windows(2).any(|pair| pair[0] != pair[1]));
        for i in (0..8).rev() {
            assert_eq!(lineup(i), samples[i as usize]);
        }
        // 不能通过 ai.simulate 注入内部权重。
        assert!(
            serde_json::from_value::<Config>(json!({"sample_seed":"321","samples":8,"mix":[]}))
                .is_err()
        );
    }
}
