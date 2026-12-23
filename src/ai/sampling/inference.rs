//! 根据采样前的本人观察为假设暗手加权。看不到真实 Game 或补记后的牌河。
use crate::{
    ai::{
        heuristic::suit_signal,
        perception::{DiscardCount, Memory, Perception},
    },
    model::*,
    shanten::Counts,
    tiles::{self, Mapping, Tile},
};
use rand_chacha::ChaCha20Rng;
use serde::Serialize;

// 只描述观察到的信号，不返回假设暗手。不同方向可以并存。
#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Signal {
    pub known_discards: usize,
    pub read_weight: u8,
    pub open_melds: usize,
    pub qing_suit: Option<&'static str>,
    pub peng_peng: bool,
    pub jiang_yi_se: bool,
    pub feng_yi_se: bool,
}

// 将牌河开头三张按字牌、幺九、将牌、其余中张分类。权重为 L2/L3 与
// L1 舍牌频率比的近似半比特值。越往后越受手牌变化影响，停止累加。
// 看不到开局顺序时，不能拿最近一张当作第一张，也不使用排序后的匿名牌。
fn read_weight(ordered: &[Tile], from_start: bool) -> u8 {
    if !from_start {
        return 2;
    }
    let evidence: i16 = ordered
        .iter()
        .zip([[3, -1, -5, -4], [2, 1, -4, -2], [2, 1, -2, -1]])
        .map(|(&tile, [honor, terminal, jiang, middle])| {
            if tile.suit() == 3 {
                honor
            } else if matches!(tile.rank(), 1 | 9) {
                terminal
            } else if tile.is_jiang() {
                jiang
            } else {
                middle
            }
        })
        .sum();
    // 0..6 为推断强度。单张弃牌不足以把一家判为随意或有章法。
    let weight = match evidence {
        ..=-3 => 0,
        -2..=-1 => 1,
        0 => 2,
        1 => 3,
        2 => 4,
        3 => 5,
        _ => 6,
    };
    if ordered.len() < 2 {
        weight.clamp(1, 3)
    } else {
        weight
    }
}

struct Prior {
    bias: [i16; 34],
    strength: i16,
    pung: bool,
}

impl Prior {
    fn new(
        p: &Position,
        memory: Option<&Memory>,
        seat: Seat,
        map: Mapping,
        weight_for: &impl Fn(&[Tile]) -> u8,
    ) -> (Self, Signal) {
        let groups = p.groups(seat).iter().filter(|m| m.open());
        let open_melds = groups.clone().count();
        let exposed = groups.clone().flat_map(|m| m.tiles.iter().copied());
        let suit = suit_signal(p, seat);
        let mut signal = Signal {
            open_melds,
            qing_suit: suit.map(|i| ["w", "b", "t"][i as usize]),
            peng_peng: open_melds >= 2 && groups.clone().all(|m| m.kind != Kind::Chi),
            jiang_yi_se: open_melds >= 2 && exposed.clone().all(Tile::is_jiang),
            feng_yi_se: open_melds >= 2 && exposed.clone().all(|t| t.suit() == 3),
            ..Signal::default()
        };
        let mut bias = [0i16; 34];
        let mut discard = |tile: Tile, recent: bool| {
            signal.known_discards += 1;
            bias[tile.index()] -= if recent { 10 } else { 5 };
            if tile.suit() < 3 {
                if tile.rank() > 1 {
                    bias[tile.index() - 1] -= if recent { 3 } else { 1 };
                }
                if tile.rank() < 9 {
                    bias[tile.index() + 1] -= if recent { 3 } else { 1 };
                }
            }
        };
        // 有归属、无顺序的弃牌不享受近期权重；匿名牌仅在实牌库存中扣除。
        let ordered = if let Some(memory) = memory {
            let river = &memory.rivers[&seat];
            for &tile in &river.unordered {
                discard(tile, false);
            }
            &river.recent
        } else {
            &p.rivers[&seat]
        };
        for (i, &tile) in ordered.iter().rev().enumerate() {
            discard(tile, i < 2);
        }
        // 已被认领的舍牌不在牌河中。缺少来源时不能借用模拟补全的供牌者。
        for m in p.melds.values().flatten() {
            if m.from == Some(seat)
                && let Some(tile) = m.take
            {
                discard(tile, false);
            }
        }
        if p.phase == Some(Phase::Claim)
            && let Some(pending) = p.pending
            && pending.from == seat
        {
            discard(pending.tile, true);
        }

        signal.read_weight = weight_for(ordered);
        let weight = i16::from(signal.read_weight);
        let strength = (signal.known_discards + open_melds * 2).min(6) as i16;
        let attenuate = |value: i16| value * weight / 6;
        for t in Tile::all() {
            let b = &mut bias[t.index()];
            *b = (*b).max(-16);
            // 有过普通舍牌后，手里仍扣皮的可能性较低。癞子则通常保留。
            if map.special(t) {
                *b = if signal.known_discards == 0 {
                    0
                } else if t == map.lai {
                    12
                } else {
                    -36
                };
                continue;
            }
            *b = attenuate(*b);
            let base = if t.suit() == 3 {
                -6
            } else if t.is_jiang() {
                2
            } else if matches!(t.rank(), 1 | 9) {
                -2
            } else {
                0
            };
            *b += base * strength.min(weight) / 6;
            if Some(t.suit()) == suit {
                *b += attenuate(if open_melds >= 3 { 10 } else { 6 });
            }
            if signal.jiang_yi_se && t.is_jiang() {
                *b += attenuate(5);
            }
            if signal.feng_yi_se && t.suit() == 3 {
                *b += attenuate(9);
            }
        }
        (
            Self {
                bias,
                strength: strength.min(weight),
                pung: signal.peng_peng,
            },
            signal,
        )
    }

    // 以 1/8 个二进制对数为单位。计算向删去一张的暗手中加回某牌的增量。
    // 同一面子的不同排列只算一次，字牌和皮癞不参与顺子搭配。
    fn add(&self, hand: &Counts, tile: Tile, map: Mapping) -> i16 {
        let i = tile.index();
        let bias = self.bias[i];
        if self.strength == 0 || map.special(tile) {
            return bias;
        }
        let bonus = match hand[i] {
            0 => 0,
            1 | 2 => {
                if self.pung {
                    14
                } else {
                    8
                }
            }
            _ => 2,
        };
        if hand[i] == 0 && tile.suit() < 3 {
            let has = |j: usize| hand[j] != 0 && !map.special(Tile(j as u8));
            let rank = tile.rank();
            let left = rank > 1 && has(i - 1);
            let right = rank < 9 && has(i + 1);
            let lo = rank > 2 && has(i - 2);
            let hi = rank < 8 && has(i + 2);
            let runs = i16::from(lo && left) + i16::from(left && right) + i16::from(right && hi);
            // 每类搭子单独定点量化，保证成组总权重与加牌次序无关。
            let scale = |n: i16| (n * self.strength + 3) / 6;
            let (near, gap, run) = if self.pung { (1, 1, 0) } else { (3, 2, 4) };
            return bias
                + scale(near) * (i16::from(left) + i16::from(right))
                + scale(gap) * (i16::from(lo) + i16::from(hi))
                + scale(run) * runs;
        }
        bias + bonus * self.strength / 6
    }
}

pub(super) struct Inference {
    pub signals: Seats<Signal>,
    priors: [Prior; 3],
    map: Mapping,
}

impl Inference {
    pub fn new(p: &Position, memory: Option<&Memory>, seat: Seat, perception: Perception) -> Self {
        let from_start = perception.discard_count == DiscardCount::Exact
            && perception.discard_owner_memory.is_none()
            && perception.discard_order_memory.is_none();
        Self::with_weights(p, memory, seat, |river| read_weight(river, from_start))
    }

    pub(super) fn with_weights(
        p: &Position,
        memory: Option<&Memory>,
        seat: Seat,
        weight_for: impl Fn(&[Tile]) -> u8,
    ) -> Self {
        let map = p.mapping().expect("已校验采样局面");
        let mut signals = Seats::new();
        let priors = seat.others().map(|s| {
            let (prior, signal) = Prior::new(p, memory, s, map, &weight_for);
            if signal.known_discards + signal.open_melds > 0 {
                signals.insert(s, signal);
            }
            prior
        });
        Self {
            signals,
            priors,
            map,
        }
    }

    // 对均匀分配的实牌做固定步数的 Metropolis 交换。每次从三家暗手中
    // 等概率选一个位置，再从全部位置选一个；正反提议对称，没有先发牌的座位优势。
    pub fn refine(&self, pool: &mut [Tile], sizes: [usize; 3], rng: &mut ChaCha20Rng) {
        if self.signals.is_empty() {
            return;
        }
        let mut counts = [[0u8; 34]; 3];
        let mut owner = [3usize; 136]; // 3 代表牌墙。下家从 pool 末尾取牌。
        let mut wall = pool.len();
        for (s, n) in sizes.into_iter().enumerate() {
            for i in wall - n..wall {
                owner[i] = s;
                counts[s][pool[i].index()] += 1;
            }
            wall -= n;
        }
        let hidden = pool.len() - wall;
        for _ in 0..8 * hidden {
            let i = wall + tiles::uniform(rng, hidden);
            let j = tiles::uniform(rng, pool.len());
            let (a, b) = (owner[i], owner[j]);
            let (x, y) = (pool[i], pool[j]);
            if a == b || x == y {
                continue;
            }
            counts[a][x.index()] -= 1;
            let mut delta = self.priors[a].add(&counts[a], y, self.map)
                - self.priors[a].add(&counts[a], x, self.map);
            if b < 3 {
                counts[b][y.index()] -= 1;
                delta += self.priors[b].add(&counts[b], x, self.map)
                    - self.priors[b].add(&counts[b], y, self.map);
            }
            if accept(delta, rng) {
                pool.swap(i, j);
            }
            counts[a][pool[i].index()] += 1;
            if b < 3 {
                counts[b][pool[j].index()] += 1;
            }
        }
    }
}

fn accept(delta: i16, rng: &mut ChaCha20Rng) -> bool {
    if delta >= 0 {
        return true;
    }
    // 2^(-k/8) 的定点近似。保持非零接受率，任何线索都不是禁牌条件。
    const FRACTIONS: [usize; 8] = [65536, 60097, 55109, 50535, 46341, 42495, 38968, 35734];
    let k = (-delta) as usize;
    let threshold = (FRACTIONS[k % 8] >> (k / 8).min(16)).max(1);
    tiles::uniform(rng, 65536) < threshold
}

#[cfg(test)]
mod tests;
