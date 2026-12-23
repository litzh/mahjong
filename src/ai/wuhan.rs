//! L5 v3 比较开口、投皮和杠癞的条件收益，v4 再比较大和路线，v5 比较门子和二阶进张。
//! 牌形、过水、承包和实际和牌收益仍由听张分析和续局裁判决定。
use super::{Candidate, Observation, Reason, heuristic};
use crate::{Result, model::*, score, tiles::Mapping};
use serde::Serialize;
mod efficiency;
mod routes;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    DrawPi,
    StopPi,
    HoldPi,
    DrawLai,
    StopLai,
    HoldLai,
    Open,
    Claim,
    Pass,
    Kong,
    Discard,
}

#[derive(Debug, Serialize)]
pub struct Thresholds {
    hard_draw: Seats<u32>,
    soft_draw: Seats<u32>,
    hard_discard_sources: Vec<Seat>,
    soft_discard_sources: Vec<Seat>,
    six_gap: u32,
    gold_gap: u32,
}

#[derive(Debug, Serialize)]
pub struct Exposure {
    before: i32,
    after: i32,
}

#[derive(Debug, Serialize)]
pub struct Plan {
    pub(super) route: Route,
    pi_left: usize,
    lai_left: usize,
    thresholds: Thresholds,
    exposure: Seats<Exposure>,
    opening_adjustment: i32,
    fan_adjustment: i32,
    exposure_adjustment: i32,
    lai_adjustment: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub big_hand: Option<routes::Review>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub efficiency: Option<efficiency::Review>,
    priority: i32,
}

// hard_draw 是普通硬小和自摸。软和少一番，点炮只给出牌的那家加一番。
pub(super) struct Table {
    fixed: [u32; 4],
    dealer: Option<Seat>,
}

impl Table {
    pub(super) fn new(p: &Position) -> Self {
        Self {
            fixed: SEATS.map(|s| score::fixed_fan(p, s)),
            dealer: p.dealer,
        }
    }

    fn draw(&self, w: Seat, payer: Seat) -> u32 {
        self.fixed[w.index()]
            + self.fixed[payer.index()]
            + 2
            + u32::from(self.dealer == Some(w) || self.dealer == Some(payer))
    }

    pub(super) fn minimum(&self, w: Seat) -> u32 {
        w.others()
            .into_iter()
            .map(|s| self.draw(w, s))
            .min()
            .unwrap()
    }

    fn thresholds(&self, w: Seat) -> Thresholds {
        let draw = |soft: u32| {
            w.others()
                .into_iter()
                .map(|s| (s, self.draw(w, s) - soft))
                .collect()
        };
        let sources = |soft: u32| {
            w.others()
                .into_iter()
                .filter(|&from| {
                    w.others()
                        .into_iter()
                        .all(|s| self.draw(w, s) >= 6 + soft + u32::from(s != from))
                })
                .collect()
        };
        let floor = self.minimum(w);
        Thresholds {
            hard_draw: draw(0),
            soft_draw: draw(1),
            hard_discard_sources: sources(0),
            soft_discard_sources: sources(1),
            six_gap: 6u32.saturating_sub(floor),
            gold_gap: 10u32.saturating_sub(floor),
        }
    }

    // 只算我这一份，忽略尚未确定的承包转移，不按他家的暗牌推测是否能和。
    pub(super) fn payment(&self, p: &Position, winner: Seat, me: Seat) -> i32 {
        let floor = self.minimum(winner);
        if floor < 6 {
            return 0;
        }
        let gold = floor >= 10;
        let base = if gold {
            100
        } else {
            score::base(self.draw(winner, me))
        };
        base * score::multiplier(p, winner, me, gold, false)
    }
}

pub(crate) fn enough(p: &Position, s: Seat) -> bool {
    p.openings(s) > 0 && Table::new(p).minimum(s) >= 6
}

fn specials(p: &Position, map: Mapping) -> (usize, usize) {
    let hand = p.hand.as_deref().unwrap_or_default();
    (
        hand.iter().filter(|t| map.pi.contains(t)).count(),
        hand.iter().filter(|&&t| t == map.lai).count(),
    )
}

fn route(a: &Action, map: Mapping, first: bool, pi: usize, lai: usize) -> Route {
    use Route::*;
    match *a {
        Action::DanGang { tile, replace } if tile == map.lai => {
            if replace {
                DrawLai
            } else {
                StopLai
            }
        }
        Action::DanGang { replace, .. } => {
            if replace {
                DrawPi
            } else {
                StopPi
            }
        }
        Action::Discard { .. } if pi > 0 => HoldPi,
        Action::Discard { .. } if lai > 0 => HoldLai,
        Action::Discard { .. } => Discard,
        Action::Pass => Pass,
        Action::Chi { .. } | Action::Peng | Action::DianGang => {
            if first {
                Open
            } else {
                Claim
            }
        }
        _ => Kong,
    }
}

fn plan(input: &Observation<'_>, c: &Candidate, before: &Table, old: &Thresholds) -> Result<Plan> {
    let p = input.position.as_ref();
    let s = input.seat;
    let map = p.mapping().unwrap();
    let after = heuristic::projected(p, s, c)?;
    let (pi_left, lai_left) = specials(&after, map);
    let f = c.facts.as_ref().unwrap();
    let first = p.openings(s) == 0 && f.openings > 0;
    let route = route(&c.action, map, first, pi_left, lai_left);
    let mut now = Table { ..*before };
    now.fixed[s.index()] = f.fixed_fan;
    let thresholds = now.thresholds(s);
    let late = input.late();
    let opening_adjustment = if first {
        // 临近听牌、牌墙后段更重视首次开口。早期差番且牌型远，减少拆搭抢开的倾向。
        match (f.shanten, late, thresholds.six_gap) {
            (0, _, _) if f.live_waits.is_some_and(|n| n > 0) => 18,
            (_, true, _) => 12,
            (0..=1, _, 0) => 10,
            (2.., _, 1..) => -8,
            _ => 0,
        }
    } else {
        0
    };

    let crosses = |line| i32::from(before.minimum(s) < line && now.minimum(s) >= line);
    // 硬自摸到六番、软自摸到六番、三家同时到十番。已有活听时由实际听张得分主导。
    let sources = |x: &Thresholds| {
        if lai_left == 1 {
            x.soft_discard_sources.len()
        } else {
            x.hard_discard_sources.len()
        }
    };
    let gain = 12 * crosses(6)
        + 14 * crosses(10)
        + i32::from(lai_left == 1) * (10 * crosses(7) + 8 * crosses(11))
        + 3 * (sources(&thresholds) - sources(old)) as i32;
    let fan_adjustment = if lai_left > 1 || f.live_waits.is_some_and(|n| n > 0) {
        0
    } else if f.openings == 0 || f.shanten > 2 || pi_left > 0 {
        gain / 3
    } else {
        gain
    };
    let lai_adjustment = if c.reasons.contains(&Reason::SpendLai) {
        if lai_left > 0 {
            14
        } else if gain == 0 {
            -12
        } else {
            0
        }
    } else {
        0
    };

    let mut exposure = Seats::new();
    let mut cost = 0;
    for w in s.others().into_iter().filter(|&w| p.openings(w) > 0) {
        let from = before.payment(p, w, s);
        let to = now.payment(&after, w, s);
        if from != to {
            exposure.insert(
                w,
                Exposure {
                    before: from,
                    after: to,
                },
            );
            let change = (to - from).clamp(-100, 100);
            cost += change * if late || p.openings(w) >= 3 { 2 } else { 1 };
        }
    }
    // 硬自摸只是可能情景之一。与原有风险评分各取一半，只影响初筛。
    let prior: i32 = c
        .terms
        .iter()
        .filter(|t| matches!(t.code, Reason::AssistOpponent | Reason::ReduceClosedLoss))
        .map(|t| t.points)
        .sum();
    let exposure_adjustment = (-(cost / 4).clamp(-55, 35) - prior) / 2;
    let priority = c.score.unwrap() as i32
        + opening_adjustment
        + fan_adjustment
        + lai_adjustment
        + exposure_adjustment;
    Ok(Plan {
        route,
        pi_left,
        lai_left,
        thresholds,
        exposure,
        opening_adjustment,
        fan_adjustment,
        exposure_adjustment,
        lai_adjustment,
        big_hand: None,
        efficiency: None,
        priority,
    })
}

pub(super) fn shortlist(
    input: &Observation<'_>,
    rows: &mut [Candidate],
    profile: super::Profile,
    priors: Option<&[Option<super::simulation::defense::Prior>]>,
) -> Result<(Vec<usize>, Option<Action>, Option<Action>)> {
    let limit = profile.budget.candidates;
    let mut ranked = heuristic::ranked(input, rows);
    let table = Table::new(&input.position);
    let old = table.thresholds(input.seat);
    for c in rows.iter_mut() {
        c.wuhan = Some(plan(input, c, &table, &old)?);
    }
    let get = |i: usize| rows[i].wuhan.as_ref().unwrap();
    ranked.sort_by_key(|&i| std::cmp::Reverse(get(i).priority));
    let eligible = |i: usize| {
        !rows[i]
            .reasons
            .iter()
            .any(|r| matches!(r, Reason::MissRain | Reason::RetainPiRisk))
    };
    if ranked.iter().any(|&i| eligible(i)) {
        ranked.retain(|&i| eligible(i));
    }
    let v3 = ranked[0];
    let routes = profile.version >= 4;
    if routes {
        routes::rank(input, rows, &mut ranked, profile.style, priors)?;
    }
    let v4 = (profile.version >= 5).then(|| rows[ranked[0]].action.clone());
    if v4.is_some() {
        efficiency::rank(input, rows, &mut ranked, priors)?;
    }
    let get = |i: usize| rows[i].wuhan.as_ref().unwrap();
    let mut picked = vec![ranked[0]];
    let mut reserve = |routes: &[Route]| {
        if picked.len() < limit
            && !picked.iter().any(|&i| routes.contains(&get(i).route))
            && let Some(&i) = ranked.iter().find(|&&i| routes.contains(&get(i).route))
        {
            picked.push(i);
        }
    };
    use Route::*;
    reserve(&[Pass]);
    // 名额紧张先保留投与扣的对照，三名额再区分补与不补。
    reserve(&[DrawPi, StopPi]);
    reserve(&[HoldPi]);
    reserve(&[DrawPi]);
    reserve(&[StopPi]);
    // 杠掉最后一张癞子若退向听或拆掉活听，不为它挤掉普通舍牌。
    // 有多张癞、可途中结算或不损失进度时仍保留一次对照。
    let keep = ranked.iter().copied().find(|&i| get(i).route == HoldLai);
    let spend = ranked
        .iter()
        .copied()
        .find(|&i| matches!(get(i).route, DrawLai | StopLai));
    if let (Some(hold), Some(play)) = (keep, spend) {
        let current = rows[hold].facts.as_ref().unwrap();
        let next = rows[play].facts.as_ref().unwrap();
        if get(hold).lai_left > 1
            || rows[play].reasons.contains(&Reason::Interim)
            || (next.shanten <= current.shanten
                && next.live_waits.unwrap_or(0) >= current.live_waits.unwrap_or(0))
        {
            reserve(&[HoldLai]);
            reserve(&[DrawLai, StopLai]);
        }
    }
    if picked.len() < limit && !picked.contains(&v3) {
        picked.push(v3);
    }
    for i in ranked {
        if picked.len() == limit {
            break;
        }
        if !picked.contains(&i) {
            picked.push(i);
        }
    }
    Ok((picked, routes.then(|| rows[v3].action.clone()), v4))
}

#[cfg(test)]
mod checks {
    use super::*;
    use crate::tiles::{RED, Tile};
    use Seat::*;

    fn exposed() -> Meld {
        Meld {
            kind: Kind::Peng,
            tiles: vec![Tile(0); 3],
            from: Some(D),
            take: Some(Tile(0)),
        }
    }

    #[test]
    fn a_pi_can_enable_an_opponent_or_lower_our_closed_payment() {
        // AI 设计 §10.1。翻六筒，五筒为皮，庄家 B 普通硬自摸小和。
        let mut p = Position {
            dealer: Some(B),
            indicator: Some(Tile(14)),
            lai: Some(Tile(15)),
            melds: Seats::from([(A, vec![exposed()]), (B, vec![exposed()])]),
            singles: Seats::from([(C, vec![RED; 2]), (D, vec![Tile(14); 2])]),
            ..Default::default()
        };
        let pay = |p: &Position| Table::new(p).payment(p, B, A);
        assert_eq!(Table::new(&p).minimum(B), 5);
        assert_eq!(pay(&p), 0);
        p.singles.insert(A, vec![Tile(13)]);
        assert_eq!(pay(&p), 10);
        p.rules.pi_fan = 0;
        assert_eq!(pay(&p), 0);
        p.rules.pi_fan = 1;
        p.melds.remove(&A);
        p.singles = Seats::from([(B, vec![Tile(15); 2]), (C, vec![RED]), (D, vec![RED])]);
        assert_eq!(pay(&p), 80);
        p.singles.insert(A, vec![Tile(13)]);
        assert_eq!(pay(&p), 60);
        p.rules.pi_fan = 0;
        assert_eq!(pay(&p), 40);
        p.rules.pi_fan = 1;
        p.rules.closed_by_openings_only = true;
        // 其余三家都没开口。
        assert_eq!(pay(&p), 240);
    }

    #[test]
    fn a_single_payer_can_block_discards_and_gold() {
        let mut t = Table {
            fixed: [2, 1, 2, 2],
            dealer: Some(A),
        };
        let h = t.thresholds(A);
        assert_eq!(h.six_gap, 0);
        assert_eq!(h.hard_draw[&B], 6);
        assert_eq!(h.soft_draw[&B], 5);
        assert_eq!(h.hard_discard_sources, [B]);
        assert!(h.soft_discard_sources.is_empty());
        t.fixed[0] = 5;
        let p = Position {
            singles: per_seat(|_| vec![RED]),
            previous_jin_ding: Some(Some(A)),
            ..Default::default()
        };
        assert_eq!(t.thresholds(A).gold_gap, 1);
        assert_eq!(t.payment(&p, A, C), 80);
        t.fixed[1] += 1;
        assert_eq!(t.thresholds(A).gold_gap, 0);
        assert_eq!(t.payment(&p, A, C), 200);
    }
}
