//! L3。来牌逐来源交给判和器，做牌方向和防守只作估计，不能改变合法动作。
use super::{Candidate, Facts, Observation, Reason, Search, Style};
use crate::{Value, model::*, score, shanten::Routes, shape, tiles::Tile};
use serde::Serialize;
use serde_json::json;

#[derive(Debug, Serialize)]
pub struct Plan {
    pub(in crate::ai) routes: Routes,
    waits: Vec<Wait>,
    // 假定下一次普通自摸为小和、硬和，预测离起和还差几番。
    hard_draw_shortfall: Seats<Option<u32>>,
    stance: Stance,
    threats: Seats<Threat>,
}

#[derive(Debug, Serialize)]
struct Wait {
    tile: Tile,
    unseen: u8,
    by_source: Vec<Value>,
    #[serde(skip)]
    value: f64,
}

#[derive(Debug, Serialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Stance {
    Attack,
    Balanced,
    Defend,
}

#[derive(Debug, Serialize)]
struct Threat {
    openings: usize,
    fixed_fan: Option<u32>,
    suit: Option<&'static str>,
    // 下列项目是风险信号，不表示对手已经听牌或必然承包。
    discarded_same: bool,
    recent_same: bool,
    feed_third: bool,
    possible_win: Option<bool>,
    full_hand_liability: Option<bool>,
    assisted_draw: Option<bool>,
    risk_points: i32,
}

impl Plan {
    // 同一张未见牌可有多个来源，只有裁判实际选中该番种才记一次。
    pub(in crate::ai) fn winning_pattern(&self, tile: Tile, pattern: &str) -> bool {
        self.waits.iter().any(|w| {
            w.tile == tile
                && w.by_source.iter().any(|row| {
                    row["can_hu"] == true
                        && row["patterns"]
                            .as_array()
                            .is_some_and(|ps| ps.iter().any(|p| p == pattern))
                })
        })
    }

    pub(in crate::ai) fn feeds_or_liable(&self) -> bool {
        self.threats
            .values()
            .any(|t| t.feed_third || t.full_hand_liability == Some(true))
    }

    pub(in crate::ai) fn excluded(&self, seat: Seat) -> bool {
        self.threats
            .get(&seat)
            .is_some_and(|t| t.possible_win == Some(false))
    }

    pub(in crate::ai) fn risk(&self, seat: Seat) -> i32 {
        self.threats.get(&seat).map_or(0, |t| t.risk_points)
    }

    pub(super) fn new(routes: Routes) -> Self {
        Self {
            routes,
            waits: vec![],
            hard_draw_shortfall: Seats::new(),
            stance: Stance::Balanced,
            threats: Seats::new(),
        }
    }

    // 一种牌只加入一次。自摸和各家点炮是同一张牌的不同来源。
    pub(super) fn wait(
        &mut self,
        p: &Position,
        seat: Seat,
        tile: Tile,
        unseen: u8,
    ) -> Option<bool> {
        let solved = shape::solve(p, p.hand.as_deref().unwrap(), p.groups(seat), Some(tile));
        let mut wait = Wait {
            tile,
            unseen,
            by_source: Vec::with_capacity(4),
            value: 0.,
        };
        let mut live = Some(false);
        for from in std::iter::once(None).chain(seat.others().map(Some)) {
            let kind = if from.is_none() {
                Origin::ZiMo
            } else {
                Origin::DianPao
            };
            let src = Source { kind, from };
            let j = score::judge(
                p,
                seat,
                tile,
                src,
                &solved,
                p.guo_shui.as_ref().and_then(|g| g.at(tile)),
                None,
            );
            let mut row = j.summary;
            if let Some(fan) = row["fan_by_seat"].as_object() {
                let gaps: Seats<_> = seat
                    .others()
                    .into_iter()
                    .map(|s| {
                        let total = fan[s.name()].as_u64();
                        (s, total.map(|n| 6u64.saturating_sub(n)))
                    })
                    .collect();
                row["shortfall_by_seat"] = json!(gaps);
            }
            for key in ["size", "hard", "patterns", "missing"] {
                if let Some(v) = j.full.get(key) {
                    row[key] = v.clone();
                }
            }
            if row["can_hu"] == true {
                live = Some(true);
                // 历史责任未知时只比较可确认的番数价值，不补造结算。
                let gold = row["jin_ding"] == true;
                let base: i32 = seat
                    .others()
                    .into_iter()
                    .map(|s| {
                        if gold {
                            100
                        } else {
                            row["fan_by_seat"][s.name()]
                                .as_u64()
                                .map_or(0, |n| score::base(n as u32))
                        }
                    })
                    .sum();
                let gain = &j.full["settlement"]["delta"][seat.name()];
                let amount = gain["num"]
                    .as_f64()
                    .zip(gain["den"].as_f64())
                    .map(|(n, d)| n / d);
                row["win_gain"] = gain.clone();
                let value = amount.unwrap_or(f64::from(base)).min(600.);
                let weight = if from.is_none() { 2. } else { 1. };
                wait.value += weight * (2. + value / 75.) / 5.;
            } else if row["can_hu"].is_null() && live != Some(true) {
                live = None;
            }
            wait.by_source.push(row);
        }
        self.waits.push(wait);
        live
    }
}

pub(super) struct Context<'a> {
    input: &'a Observation<'a>,
    late: bool,
    fixed: Seats<Option<u32>>,
}

fn public_fan(p: &Position, seat: Seat) -> Option<u32> {
    (p.complete("melds", seat) && p.complete("singles", seat)).then(|| score::fixed_fan(p, seat))
}

// 暗杠牌面不可见。只在至少两组明面子同门时提出清一色假设。
pub(in crate::ai) fn suit_signal(p: &Position, s: Seat) -> Option<u8> {
    if p.openings(s) < 2 {
        return None;
    }
    let mut tiles = p
        .groups(s)
        .iter()
        .filter(|m| m.open())
        .flat_map(|m| &m.tiles);
    let suit = tiles.next()?.suit();
    (suit < 3 && tiles.all(|t| t.suit() == suit)).then_some(suit)
}

impl<'a> Context<'a> {
    pub(super) fn new(input: &'a Observation<'_>) -> Self {
        Self {
            input,
            late: input.late(),
            fixed: per_seat(|s| public_fan(&input.position, s)),
        }
    }

    fn progress(
        &self,
        search: &Search<'_>,
        after: &Position,
        facts: &mut Facts,
        c: &mut Candidate,
    ) {
        let seat = search.seat;
        let plan = facts.tactics.as_mut().unwrap();
        let fan = public_fan(after, seat);
        let mut shortfall = 0;
        for other in seat.others() {
            let gap = fan
                .zip(self.fixed[&other])
                .zip(after.dealer)
                .map(|((a, b), dealer)| {
                    let small = a + b + 2 + u32::from(dealer == seat || dealer == other);
                    6u32.saturating_sub(small)
                });
            if let Some(n) = gap {
                shortfall += n;
            }
            plan.hard_draw_shortfall.insert(other, gap);
        }
        if facts.shanten > 0 {
            // 有机会吃碰的进张。碰可以来自三家，吃仅来自上家，不重复加算同一来源。
            let hand = after.hand.as_deref().unwrap();
            if !self.late
                && let Action::Discard { tile } = c.action
                && tile.suit() == 3
                && !hand.contains(&tile)
                && plan
                    .routes
                    .nearest_big_hand()
                    .is_none_or(|n| n > facts.shanten)
            {
                c.term(Reason::IsolatedHonor, 1, 3);
            }
            let mut potential = 0;
            for card in &facts.improvements {
                let tile = card.tile;
                if search.map.special(tile) {
                    continue;
                }
                let sources = if hand.iter().filter(|&&t| t == tile).count() >= 2 {
                    3
                } else {
                    u16::from(
                        crate::game::chi_choices(search.map, hand, tile)
                            .next()
                            .is_some(),
                    )
                };
                potential += sources * u16::from(card.unseen);
            }
            if potential > 0 {
                c.term(Reason::ClaimPotential, f64::from(potential) / 5., 1);
            }
            if shortfall > 0 {
                c.term(Reason::FanShortfall, shortfall, -2);
            }
            if let Some(big) = plan.routes.nearest_big_hand() {
                let prefer_big = search.style == Style::BigHand && !self.late;
                let lead = ((if prefer_big { 4 } else { 2 }) + facts.shanten - big).max(0);
                if lead > 0 {
                    c.term(
                        Reason::BigHand,
                        lead,
                        if prefer_big {
                            26
                        } else if self.late {
                            1
                        } else {
                            3
                        },
                    );
                }
            }
        } else {
            let value = plan
                .waits
                .iter()
                .map(|w| w.value * f64::from(w.unseen))
                .sum::<f64>();
            if value > 0. {
                c.term(Reason::WaitValue, value.min(100.), 1);
            }
            if facts.live_waits == Some(0) {
                c.term(
                    Reason::NoLiveWait,
                    1,
                    if facts.unseen_total == 0 {
                        -145
                    } else if facts.openings == 0 {
                        -75
                    } else {
                        -65
                    },
                );
            }
        }
    }

    // 本家增加的番数是否让某家从硬自摸小和差番变为能和、或从能和变为金顶。
    fn assists_draw(
        &self,
        after: &Position,
        seat: Seat,
        other: Seat,
        now: Option<u32>,
    ) -> Option<bool> {
        let dealer = after.dealer?;
        let fixed = self.fixed[&other]?;
        let total = |s, own| fixed + own + 2 + u32::from(dealer == other || dealer == s);
        let mut old_min = total(seat, self.fixed[&seat]?);
        let mut new_min = total(seat, now?);
        for s in other.others().into_iter().filter(|&s| s != seat) {
            let fan = total(s, self.fixed[&s]?);
            old_min = old_min.min(fan);
            new_min = new_min.min(fan);
        }
        Some(
            [6, 10]
                .into_iter()
                .any(|line| old_min < line && new_min >= line),
        )
    }

    pub(super) fn assess(
        &self,
        search: &Search<'_>,
        before: &Position,
        after: &Position,
        facts: &mut Facts,
        c: &mut Candidate,
    ) {
        self.progress(search, after, facts, c);
        let seat = search.seat;
        let plan = facts.tactics.as_mut().unwrap();
        let fan = public_fan(after, seat);
        let pressured = seat.others().iter().any(|&s| {
            after.openings(s) >= 3
                || (after.openings(s) > 0 && (self.late || self.fixed[&s].is_some_and(|n| n >= 5)))
        });
        plan.stance = if facts.live_waits.is_some_and(|n| n > 0) {
            Stance::Attack
        } else if pressured && (facts.shanten >= 2 || self.late) {
            Stance::Defend
        } else {
            Stance::Balanced
        };
        let exposure = match c.action {
            Action::Discard { tile } | Action::JiaGang { tile } => Some(tile),
            _ => None,
        };
        let rob = matches!(c.action, Action::JiaGang { .. });
        let mut exposed = false;
        for other in seat.others() {
            let open = after.openings(other);
            if open == 0 {
                continue;
            }
            exposed = true;
            let fixed = self.fixed[&other];
            let suit = suit_signal(after, other);
            let mut t = Threat {
                openings: open,
                fixed_fan: fixed,
                suit: suit.map(|i| ["w", "b", "t"][i as usize]),
                discarded_same: false,
                recent_same: false,
                feed_third: false,
                possible_win: None,
                full_hand_liability: None,
                assisted_draw: self.assists_draw(after, seat, other, fan),
                risk_points: 0,
            };
            let start = c.score.unwrap();
            if t.assisted_draw == Some(true) {
                c.term(Reason::AssistOpponent, 1, if self.late { -9 } else { -3 });
            }
            if let Some(tile) = exposure {
                if open == 4 {
                    t.possible_win = Some(last_tile_possible(search, before, other, tile, rob));
                }
                let (same, recent) = self.input.discarded(other, tile);
                t.discarded_same = same;
                t.recent_same = recent;
                let on_suit = suit == Some(tile.suit());
                let outside = 4 - search.known[tile.index()];
                // 打过的牌仍可能和。牌少降低碰、对倒和单钓压力，不消除顺子风险。
                let mut danger =
                    open as i32 + i32::from(fixed.is_some_and(|n| n >= 4)) + i32::from(self.late);
                if tile.suit() < 3 && (3..=7).contains(&tile.rank()) {
                    danger += 1
                }
                if on_suit {
                    danger += 3
                } else if suit.is_some() {
                    danger -= 1
                }
                if outside <= 1 {
                    danger -= 1
                }
                if recent {
                    danger -= 2
                } else if same {
                    danger -= 1
                }
                let weight = match (search.style, plan.stance) {
                    (Style::Aggressive, _) => 1,
                    (Style::Defensive, Stance::Attack) => 3,
                    (Style::Defensive, Stance::Balanced) => 6,
                    (Style::Defensive, Stance::Defend) => 10,
                    (_, Stance::Attack) => 1,
                    (_, Stance::Balanced) => 2,
                    (_, Stance::Defend) => 4,
                };
                if t.possible_win == Some(false) {
                    c.term(Reason::LastTileExcluded, 1, 0);
                } else if rob {
                    c.term(Reason::RobRisk, danger.max(1), -weight * 2);
                } else {
                    c.term(Reason::DiscardRisk, danger.max(1), -weight);
                    t.feed_third = open == 2 && on_suit && (outside >= 2 || other == seat.next());
                    if t.feed_third {
                        c.term(Reason::FeedSuit, 1, -weight * 5);
                    }
                }
                let origin = if rob {
                    Origin::QiangGang
                } else {
                    Origin::DianPao
                };
                if t.possible_win != Some(false)
                    && before.check_quan_qiu_ren_liability(other, origin, tile)
                {
                    let protected = !rob && score::protected_discard(before, seat, other, tile);
                    if protected {
                        c.term(Reason::RainExemption, 1, 0);
                    }
                    let liability = !protected
                        && !after
                            .rules
                            .all_jiang(search.map, after.hand.as_deref().unwrap(), tile);
                    t.full_hand_liability = Some(liability);
                    if liability {
                        // 被抢杠本来就由本人承包。两条原因只承担一份，不重复扣分。
                        c.term(
                            Reason::FullHandLiability,
                            1,
                            if rob { 0 } else { -weight * 7 },
                        );
                    }
                }
            }
            t.risk_points = (start - c.score.unwrap()) as i32;
            plan.threats.insert(other, t);
        }
        // 失去未开口倍数要按本副的判定方式检查，暗杠和单张杠未必生效。
        if exposed
            && search.root.complete("singles", seat)
            && score::closed_for_multiplier(search.root, seat)
            && !score::closed_for_multiplier(after, seat)
        {
            c.term(Reason::ReduceClosedLoss, 1, if self.late { 15 } else { 6 });
        }
    }
}

// 四组均已明示时，对手仅剩一张手牌。只要存在未见牌可以和或缺证据，就保留风险。
// 不使用其他人的过水信息，加杠被抢时也不把新杠的番提前计入。
fn last_tile_possible(
    search: &Search<'_>,
    before: &Position,
    other: Seat,
    tile: Tile,
    rob: bool,
) -> bool {
    let src = Source {
        kind: if rob {
            Origin::QiangGang
        } else {
            Origin::DianPao
        },
        from: Some(search.seat),
    };
    Tile::all()
        .filter(|t| search.known[t.index()] < 4)
        .any(|t| {
            let shapes = shape::solve(before, &[t], before.groups(other), Some(tile));
            !shapes.legal.is_empty()
                && score::judge(before, other, tile, src, &shapes, None, None).summary["can_hu"]
                    != false
        })
}
