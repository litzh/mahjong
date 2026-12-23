//! 固定牌组以外的牌型距离。只看本人实牌容量，不读牌河、对手、番数或牌墙。
//! 每个状态同时记最优目标缺哪些牌、多哪些牌，合并并列拆法，避免反复试舍。
use crate::{
    model::{Kind, Position, Seat},
    tiles::{Mapping, Tile},
};
use serde::Serialize;
use std::collections::HashMap;

pub(crate) type Counts = [u8; 34];

pub(crate) fn count(tiles: &[Tile]) -> Counts {
    let mut hand = [0; 34];
    for &t in tiles {
        hand[t.index()] += 1;
    }
    hand
}

#[derive(Clone, Copy, Default)]
struct Match {
    kept: u8,
    need: u64,
    spare: u64,
}

impl Match {
    fn tile(t: Tile, have: u8, want: u8) -> Self {
        Self {
            kept: have.min(want),
            need: u64::from(want > have) << t.index(),
            spare: u64::from(have > want) << t.index(),
        }
    }

    // 各部分对应不同的实牌。癞子统一留到整手合并完再算一次。
    fn plus(self, rhs: Self) -> Self {
        Self {
            kept: self.kept + rhs.kept,
            need: self.need | rhs.need,
            spare: self.spare | rhs.spare,
        }
    }

    fn consider(&mut self, other: Self) {
        if other.kept > self.kept {
            *self = other;
        } else if other.kept == self.kept {
            self.need |= other.need;
            self.spare |= other.spare;
        }
    }
}

#[derive(Clone, Copy, Default)]
struct State {
    sets: u8,
    pair: u8,
    lai: u8,
    // 前面开始的顺子在本牌、下一牌各需要几张。
    now: u8,
    next: u8,
}

impl State {
    const COUNT: usize = 5 * 2 * 5 * 5 * 5;

    fn index(self) -> usize {
        let Self {
            sets,
            pair,
            lai,
            now,
            next,
        } = self;
        (((sets as usize * 2 + pair as usize) * 5 + lai as usize) * 5 + now as usize) * 5
            + next as usize
    }
}

type Entries = Vec<(State, Match)>;

// 只遍历实际可达的状态，按下标合并同一状态下的并列最优解。
struct Table {
    indices: [u16; State::COUNT],
    entries: Entries,
}

impl Table {
    fn new() -> Self {
        Self {
            indices: [u16::MAX; State::COUNT],
            entries: vec![],
        }
    }

    fn push(&mut self, state: State, value: Match) {
        let i = &mut self.indices[state.index()];
        if *i == u16::MAX {
            *i = self.entries.len() as u16;
            self.entries.push((state, value));
        } else {
            self.entries[*i as usize].1.consider(value);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Form {
    Jiang258,
    Peng,
    Qing,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Suit {
    form: Form,
    index: u8,
    hand: [u8; 9],
}

impl Suit {
    // 按牌面递增扫描。一次决定以本牌起头的所有顺子、本牌的刻子和将。
    // 先检查逻辑张数，再枚举实际牌与癞子各自的用量。
    fn solve(self, solver: &Solver) -> Entries {
        let mut rows = vec![(State::default(), Match::default())];
        let end = if self.index == 3 { 7 } else { 9 };
        for i in 0..end {
            let t = Tile(self.index * 9 + i);
            let pi = solver.map.pi.contains(&t);
            let cap = if t == solver.map.lai {
                0
            } else {
                solver.capacity[t.index()]
            };
            let can_run = self.form != Form::Peng && self.index < 3 && i < 7 && !pi;
            let anchor = self.form == Form::Jiang258 && t != solver.map.lai;
            let can_pair = !pi && (self.form != Form::Jiang258 || t.is_jiang());
            let mut table = Table::new();
            for (s, best) in rows {
                if pi && s.now > 0 {
                    continue;
                }
                let remaining = if pi { 0 } else { solver.sets - s.sets };
                let max_run = if can_run { remaining } else { 0 };
                for run in 0..=max_run {
                    for triplet in 0..=remaining - run {
                        for pair in 0..=u8::from(can_pair && s.pair == 0) {
                            let want = s.now + run + triplet * 3 + pair * 2;
                            if !solver.allow_over_four && want > solver.capacity[t.index()] {
                                continue;
                            }
                            // 258 将至少保留一张本牌。若将牌就是癞子本身，
                            // 两张本牌均计入癞子额度，由整手路线检查上限。
                            let min_real =
                                want.saturating_sub(4 - s.lai).max(pair * u8::from(anchor));
                            for real in min_real..=cap.min(want) {
                                let state = State {
                                    sets: s.sets + run + triplet,
                                    pair: s.pair + pair,
                                    lai: s.lai + want - real,
                                    now: s.next + run,
                                    next: run,
                                };
                                table.push(
                                    state,
                                    best.plus(Match::tile(t, self.hand[i as usize], real)),
                                );
                            }
                        }
                    }
                }
            }
            rows = table.entries;
        }
        rows
    }
}

fn combine(left: &Entries, right: &Entries, sets: u8, limit: u8) -> Entries {
    let mut table = Table::new();
    for &(a, x) in left {
        for &(b, y) in right {
            let s = State {
                sets: a.sets + b.sets,
                pair: a.pair + b.pair,
                lai: a.lai + b.lai,
                ..State::default()
            };
            if s.sets <= sets && s.pair <= 1 && s.lai <= limit {
                table.push(s, x.plus(y));
            }
        }
    }
    table.entries
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Pattern {
    PengPengHu,
    QingWan,
    QingBing,
    QingTiao,
    JiangYiSe,
    FengYiSe,
}

impl Pattern {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::PengPengHu => "peng_peng_hu",
            Self::QingWan | Self::QingBing | Self::QingTiao => "qing_yi_se",
            Self::JiangYiSe => "jiang_yi_se",
            Self::FengYiSe => "feng_yi_se",
        }
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct Routes {
    // 同一次求解保留各大和路线各自的缺牌并集，不能从整体最短路线反推。
    #[serde(skip)]
    pub(crate) big: [(Pattern, Option<Distance>); 6],
    normal: Option<i8>,
    special_258: Option<i8>,
    peng_peng_hu: Option<i8>,
    qing_yi_se: Qing,
    jiang_yi_se: Option<i8>,
    feng_yi_se: Option<i8>,
}

impl Routes {
    pub(crate) fn nearest_big_hand(&self) -> Option<i8> {
        [
            self.peng_peng_hu,
            self.jiang_yi_se,
            self.feng_yi_se,
            self.qing_yi_se.w,
            self.qing_yi_se.b,
            self.qing_yi_se.t,
        ]
        .into_iter()
        .flatten()
        .min()
    }
}

#[derive(Debug, Serialize)]
struct Qing {
    w: Option<i8>,
    b: Option<i8>,
    t: Option<i8>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Distance {
    pub shanten: i8,
    need: u64,
    spare: u64,
}

impl Distance {
    pub fn needs(self, tile: Tile) -> bool {
        self.need & (1 << tile.index()) != 0
    }

    pub fn discards(self) -> impl Iterator<Item = Tile> {
        Tile::all().filter(move |tile| self.spare & (1 << tile.index()) != 0)
    }
}

pub(crate) struct Progress {
    pub ordinary: Distance,
    pub special: Distance,
    pub routes: Routes,
}

// 一次分析共享四门局部表。牌组、皮癞映射和基础容量只在构造时确定。
// 后续单张杠只会降低可用癞子数，合并时按分支传入新上限。
pub(crate) struct Solver {
    map: Mapping,
    sets: u8,
    capacity: Counts,
    allow_over_four: bool,
    peng: bool,
    qing: [bool; 3],
    jiang: bool,
    feng: bool,
    cache: HashMap<Suit, Entries>,
}

impl Solver {
    pub fn new(p: &Position, seat: Seat) -> Self {
        let map = p.mapping().expect("计算向听时已知指示牌");
        let groups = p.groups(seat);
        let capacity = crate::shape::capacity(groups);
        let fixed = groups.iter().flat_map(|g| g.tiles.iter().copied());
        Self {
            map,
            sets: 4 - groups.len() as u8,
            capacity,
            allow_over_four: p.rules.lai_allow_over_four,
            peng: groups.iter().all(|m| m.kind != Kind::Chi),
            qing: std::array::from_fn(|s| fixed.clone().all(|t| t.suit() as usize == s)),
            jiang: fixed.clone().all(Tile::is_jiang),
            feng: fixed.clone().all(|t| t.suit() == 3),
            cache: HashMap::new(),
        }
    }

    fn grouped(&mut self, hand: &Counts, form: Form, focus: Option<u8>, limit: u8) -> Entries {
        let mut rows = vec![(State::default(), Match::default())];
        for index in 0..4 {
            if focus.is_some_and(|s| s != index) {
                continue;
            }
            let start = index as usize * 9;
            let len = (34 - start).min(9);
            let mut suit = Suit {
                form,
                index,
                hand: [0; 9],
            };
            suit.hand[..len].copy_from_slice(&hand[start..start + len]);
            if !self.cache.contains_key(&suit) {
                let values = suit.solve(self);
                self.cache.insert(suit, values);
            }
            rows = combine(&rows, &self.cache[&suit], self.sets, limit);
        }
        rows
    }

    pub fn solve(&mut self, mut hand: Counts, limit: u8) -> Progress {
        let lai = self.map.lai;
        let held = std::mem::take(&mut hand[lai.index()]);
        let sets = self.sets;
        let size = sets * 3 + 2;
        let distance = |v: Match| Distance {
            shanten: (size - v.kept) as i8 - 1,
            need: v.need,
            spare: v.spare,
        };
        let finish = |rows: &Entries, max_lai: u8| {
            let mut best: Option<Match> = None;
            for &(s, value) in rows {
                if s.sets == sets && s.pair == 1 && s.lai <= max_lai {
                    best.get_or_insert_default()
                        .consider(value.plus(Match::tile(lai, held, s.lai)));
                }
            }
            best
        };
        let basic = self.grouped(&hand, Form::Jiang258, None, limit);
        let normal = finish(&basic, 1);
        let special = finish(&basic, limit);
        let peng = if self.peng {
            finish(&self.grouped(&hand, Form::Peng, None, limit), limit)
        } else {
            None
        };
        let qing = [0, 1, 2].map(|s| {
            if !self.qing[s as usize] {
                return None;
            }
            let mut v = finish(&self.grouped(&hand, Form::Qing, Some(s), limit), limit)?;
            for t in Tile::all().filter(|t| t.suit() != s) {
                v = v.plus(Match::tile(t, hand[t.index()], 0));
            }
            Some(v)
        });
        // 散牌路线无需组面子。每种合规且尚有容量的实牌均可填补任一空位。
        let scatter = |allowed: fn(Tile) -> bool| {
            let mut v = Match::default();
            let mut capacity = 0;
            let mut logical = 0;
            for t in Tile::all() {
                if !self.map.pi.contains(&t) && allowed(t) {
                    logical += self.capacity[t.index()];
                }
                let (n, cap) = if t == lai {
                    (held, limit)
                } else if !self.map.pi.contains(&t) && allowed(t) {
                    (hand[t.index()], self.capacity[t.index()])
                } else {
                    v = v.plus(Match::tile(t, hand[t.index()], 0));
                    continue;
                };
                capacity += cap;
                v.kept += n;
                if cap > n {
                    v.need |= 1 << t.index();
                }
            }
            if v.kept == size {
                v.need = 0;
            }
            (capacity >= size && (self.allow_over_four || logical >= size)).then_some(v)
        };
        let jiang = if self.jiang {
            scatter(Tile::is_jiang)
        } else {
            None
        };
        let feng = if self.feng {
            scatter(|t| t.suit() == 3)
        } else {
            None
        };
        let best = |base: Option<Match>| {
            let mut v = base.expect("四组以内始终可补齐 258 将路线");
            for other in [peng, jiang, feng].into_iter().chain(qing).flatten() {
                v.consider(other);
            }
            distance(v)
        };
        let value = |v: Option<Match>| v.map(|x| distance(x).shanten);
        let [w, b, t] = qing.map(value);
        Progress {
            ordinary: best(normal),
            special: best(special),
            routes: Routes {
                big: [
                    (Pattern::PengPengHu, peng),
                    (Pattern::QingWan, qing[0]),
                    (Pattern::QingBing, qing[1]),
                    (Pattern::QingTiao, qing[2]),
                    (Pattern::JiangYiSe, jiang),
                    (Pattern::FengYiSe, feng),
                ]
                .map(|(pattern, v)| (pattern, v.map(distance))),
                normal: value(normal),
                special_258: value(special),
                peng_peng_hu: value(peng),
                qing_yi_se: Qing { w, b, t },
                jiang_yi_se: value(jiang),
                feng_yi_se: value(feng),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::Meld, shape};

    #[test]
    fn every_indicator_agrees_with_the_hu_solver_on_completion_tiles() {
        // 已吃三组。逐张加入实牌，用原判和器独立检验皮癞、将牌和成型边界。
        for indicator in Tile::all() {
            let map = Mapping::new(indicator);
            let suit = (indicator.suit() + 1) % 3;
            let groups = [0, 3, 6].map(|i| Meld {
                kind: Kind::Chi,
                tiles: (0..3).map(|j| Tile(9 * suit + i + j)).collect(),
                from: None,
                take: None,
            });
            let pair = Tile(suit * 9 + 7);
            let start = Tile(indicator.suit() * 9 + 1);
            let p = Position {
                indicator: Some(indicator),
                melds: [(Seat::A, groups.to_vec())].into(),
                ..Default::default()
            };
            let mut solver = Solver::new(&p, Seat::A);
            for hand in [
                [pair, pair, start, start.offset(1)],
                [pair, map.lai, start, start.offset(1)],
                [pair, pair, pair.offset(-2), pair.offset(-1)],
            ] {
                let before = solver.solve(count(&hand), 4);
                for tile in Tile::all() {
                    let shapes = shape::solve(&p, &hand, &groups, Some(tile));
                    let small_or_big = shapes
                        .legal
                        .iter()
                        .any(|s| shapes.lai_count <= 1 || !s.patterns.is_empty());
                    let any = !shapes.legal.is_empty();
                    for (d, ok) in [(before.ordinary, small_or_big), (before.special, any)] {
                        assert_eq!(
                            d.shanten == 0 && d.needs(tile),
                            ok,
                            "{map:?} {hand:?} {tile:?}"
                        );
                    }
                }
            }
        }
    }
}
