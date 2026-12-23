//! 轻量续局模型。只用模拟玩家本人的观察和合法动作。每个样本的候选共用选牌流。
use crate::{
    Result,
    ai::{self, DecisionInput, Observation, basic, heuristic::suit_signal, perception::Perception},
    invalid,
    model::*,
    shanten::Counts,
    tiles::{Mapping, Tile},
};

const MELD: i32 = 21;

// 每门独立拆搭，每张牌只能使用一次。跳过皮癞，字牌不能组成顺子。
// 使用整数近似成组价值，不在每个模拟步骤穷举进张、判和与计番。
fn value(mut hand: [u8; 9], suited: bool) -> i32 {
    let Some(i) = hand.iter().position(|&n| n > 0) else {
        return 0;
    };
    hand[i] -= 1;
    let single = if !suited {
        0
    } else if i == 0 || i == 8 {
        1
    } else {
        2
    };
    let mut best = single + value(hand, suited);
    if hand[i] > 0 {
        let mut pair = hand;
        pair[i] -= 1;
        let eye = suited && i % 3 == 1;
        best = best.max(10 + 4 * i32::from(eye) + value(pair, suited));
        if pair[i] > 0 {
            pair[i] -= 1;
            best = best.max(MELD + value(pair, suited));
        }
    }
    if suited {
        if i < 7 && hand[i + 2] > 0 {
            let mut gap = hand;
            gap[i + 2] -= 1;
            best = best.max(7 + value(gap, true));
            if gap[i + 1] > 0 {
                gap[i + 1] -= 1;
                best = best.max(MELD + value(gap, true));
            }
        }
        if i < 8 && hand[i + 1] > 0 {
            hand[i + 1] -= 1;
            let open = i > 0 && i < 7;
            best = best.max(7 + 3 * i32::from(open) + value(hand, true));
        }
    }
    best
}

fn shape(counts: &Counts) -> i32 {
    counts
        .chunks(9)
        .enumerate()
        .map(|(i, suit)| {
            let mut hand = [0; 9];
            hand[..suit.len()].copy_from_slice(suit);
            value(hand, i < 3)
        })
        .sum()
}

struct Threat {
    seat: Seat,
    openings: usize,
    suit: Option<u8>,
}

struct Model<'a> {
    input: &'a Observation<'a>,
    map: Mapping,
    hand: Counts,
    suit: Option<u8>,
    threats: Option<[Threat; 3]>,
    late: bool,
}

impl<'a> Model<'a> {
    fn new(input: &'a Observation<'a>, defend: bool) -> Result<Self> {
        let p = input.position.as_ref();
        let map = p.mapping().ok_or_else(|| invalid("模拟缺少指示牌"))?;
        let mut hand = [0; 34];
        for &t in p.hand.as_deref().ok_or_else(|| invalid("模拟缺少手牌"))? {
            if !map.special(t) {
                hand[t.index()] += 1;
            }
        }
        let threats = defend.then(|| {
            input.seat.others().map(|seat| Threat {
                seat,
                openings: p.openings(seat),
                suit: suit_signal(p, seat),
            })
        });
        Ok(Self {
            input,
            map,
            hand,
            suit: if defend {
                suit_signal(p, input.seat)
            } else {
                None
            },
            threats,
            late: input.late(),
        })
    }

    fn danger(&self, tile: Tile, rob: bool) -> i32 {
        let Some(threats) = &self.threats else {
            return 0;
        };
        let mut risk = 0;
        for t in threats {
            if t.openings == 0 {
                continue;
            }
            let (seen, recent) = self.input.discarded(t.seat, tile);
            let mut cost = t.openings as i32 + 2 * i32::from(self.late);
            // 普通舍牌按实际出牌前的手牌判断。加杠被抢本已承包，不重复计险。
            let p = &self.input.position;
            if !rob
                && t.openings == 4
                && p.rules.legacy_exemption.is_none()
                && p.check_quan_qiu_ren_liability(t.seat, Origin::DianPao, tile)
                && !crate::score::protected_discard(p, self.input.seat, t.seat, tile)
                && !self
                    .map
                    .all_ordinary_jiang(p.hand.as_ref().unwrap().iter().copied())
            {
                cost += 7;
            }
            if t.suit == Some(tile.suit()) {
                // 同门两口时还要防第三口承包。近期打过也不能排除再吃碰或和牌。
                cost += if t.openings == 2 { 7 } else { 5 };
            }
            risk += (cost - i32::from(seen) - 2 * i32::from(recent)).max(0);
        }
        risk
    }

    fn claim(&self, used: &[Tile], kong: bool) -> i32 {
        let p = &self.input.position;
        let incoming = p.pending.expect("响应有待决牌").tile;
        let mut after = self.hand;
        for t in used {
            after[t.index()] -= 1;
        }
        // 吃碰要再舍一张，与过牌后的手牌在同一张数下比较。点杠则等待补牌。
        let remaining = if kong
            || p.hand
                .as_ref()
                .unwrap()
                .iter()
                .any(|t| self.map.pi.contains(t))
        {
            shape(&after)
        } else {
            Tile::all()
                .filter(|t| after[t.index()] > 0)
                .map(|t| {
                    let mut rest = after;
                    rest[t.index()] -= 1;
                    shape(&rest)
                })
                .max()
                .unwrap_or_default()
        };
        let first = p.openings(self.input.seat) == 0;
        let off_suit = self.suit.is_some_and(|s| s != incoming.suit());
        remaining + MELD + 4 * i32::from(first) + 3 * i32::from(kong) - 10 * i32::from(off_suit)
    }

    fn score(&self, action: &Action) -> i32 {
        use Action::*;
        match *action {
            Pass => shape(&self.hand) + 3,
            Chi { r#use } => self.claim(&r#use, false),
            Peng | DianGang => {
                let tile = self.input.position.pending.unwrap().tile;
                if *action == Peng {
                    self.claim(&[tile; 2], false)
                } else {
                    self.claim(&[tile; 3], true)
                }
            }
            AnGang { tile } => {
                let mut after = self.hand;
                after[tile.index()] -= 4;
                shape(&after) + MELD + 5
            }
            Discard { tile } | JiaGang { tile } => {
                let mut after = self.hand;
                after[tile.index()] -= 1;
                let kong = matches!(action, JiaGang { .. });
                let keep = self.suit == Some(tile.suit()) && !kong;
                shape(&after) - 5 * i32::from(keep) + 3 * i32::from(kong) - self.danger(tile, kong)
            }
            DanGang { replace, .. } => shape(&self.hand) + 3 * i32::from(replace),
            Hu => unreachable!("有和必和"),
        }
    }
}

// 只比较同档动作，保留基础策略的和牌、补皮、推金、下雨和留癞优先级。
pub(super) fn basic_weights(input: &Observation<'_>) -> Result<Vec<usize>> {
    let priorities = basic::priorities(input)?;
    let first = priorities
        .iter()
        .map(|r| r.random_priority())
        .min()
        .ok_or_else(|| invalid("模拟无合法动作"))?;
    Ok(priorities
        .iter()
        .map(|r| usize::from(r.random_priority() == first))
        .collect())
}

pub(super) fn weights(input: &Observation<'_>, defend: bool) -> Result<Vec<usize>> {
    let mut weights = basic_weights(input)?;
    if weights.iter().sum::<usize>() == 1 {
        return Ok(weights);
    }
    let model = Model::new(input, defend)?;
    let scores: Vec<_> = input
        .legal_actions
        .iter()
        .zip(&weights)
        .map(|(action, &w)| (w > 0).then(|| model.score(action)))
        .collect();
    let best = *scores.iter().flatten().max().expect("至少一项参与比较");
    // 只在成组价值与风险接近时保留不同打法。
    for (weight, score) in weights.iter_mut().zip(scores) {
        *weight = match score.map(|s| best - s) {
            Some(0) => 6,
            Some(1) => 3,
            Some(2) => 1,
            _ => 0,
        };
    }
    Ok(weights)
}

pub(super) fn choose(
    input: &DecisionInput<'_>,
    perception: Perception,
    seed: &str,
    model: Option<super::Model>,
    personal: Option<super::personal::Weights>,
) -> Result<Action> {
    let o = Observation::new(input, perception)?;
    let mut weights = match model {
        Some(m) => weights(&o, matches!(m, super::Model::Adaptive))?,
        None => basic_weights(&o)?,
    };
    let original = weights.iter().sum::<usize>();
    if let Some(profile) = personal {
        profile.adjust(input.legal_actions, &mut weights);
    }
    // 沿用原选牌流的分位区间，在区间内均匀细分。避免权重总数改变使所有动作重新洗牌。
    let total = weights.iter().sum::<usize>();
    let mut rng = crate::tiles::stream_rng(seed, ai::decision_stream(input.rev, input.seat)?)?;
    let mut index = crate::tiles::uniform(&mut rng, original);
    if original != total {
        index = (index * total + crate::tiles::uniform(&mut rng, total)) / original;
    }
    for (action, weight) in input.legal_actions.iter().zip(weights) {
        if index < weight {
            return Ok(action.clone());
        }
        index -= weight;
    }
    Err(invalid("模拟选牌权重无效"))
}

#[cfg(test)]
mod checks;
