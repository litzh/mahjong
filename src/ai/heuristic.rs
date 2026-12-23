//! L2 和 L3。把所有候选比较到舍牌后或补牌前的 13 个组合位置。
//! 候选只移动已见实牌，因此共用起始视角的库存。绝不从真实牌墙试摸。
use super::{Candidate, Observation, Reason, Style};
use crate::{
    Result, analysis, game, invalid,
    model::*,
    rules::RainAction,
    score,
    shanten::{Counts, Solver},
    shape,
    tiles::{Mapping, Tile},
};
use serde::Serialize;
mod tactics;
pub(super) use tactics::suit_signal;

#[derive(Debug, Serialize)]
pub struct Term {
    pub code: Reason,
    pub value: f64,
    pub weight: i32,
    pub points: i32,
}

#[derive(Debug, Serialize)]
pub struct Improvement {
    pub tile: Tile,
    pub unseen: u8,
}

/// 分母包含他家暗牌。改良和立即和牌有交集，不能直接相加。
#[derive(Debug, Serialize)]
pub struct Replacement {
    pub pool: u16,
    pub improving: u16,
    pub winning: Option<u16>,
    pub wall_after: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct Facts {
    pub shanten: i8,
    pub special_shanten: i8,
    pub improvements: Vec<Improvement>,
    pub unseen_total: u16,
    pub live_waits: Option<u16>,
    pub openings: usize,
    pub fixed_fan: u32,
    pub follow_up: Option<Action>,
    pub replacement: Option<Replacement>,
    pub missing: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tactics: Option<tactics::Plan>,
}

impl Candidate {
    fn term(&mut self, code: Reason, value: impl Into<f64>, weight: i32) {
        let value = value.into();
        let points = (value * f64::from(weight)).round() as i32;
        self.terms.push(Term {
            code,
            value,
            weight,
            points,
        });
        self.reasons.push(code);
        *self.score.get_or_insert(0.) += f64::from(points);
    }
}

struct Search<'a> {
    root: &'a Position,
    style: Style,
    seat: Seat,
    map: Mapping,
    known: Counts,
    can_replace: bool,
    missing: Vec<String>,
    tactics: Option<tactics::Context<'a>>,
}
impl<'a> Search<'a> {
    fn new(input: &'a Observation<'_>, intermediate: bool, style: Style) -> Result<Self> {
        let root = input.position.as_ref();
        let seat = input.seat;
        let map = root.mapping().ok_or_else(|| invalid("缺少指示牌"))?;
        if root.hand.is_none() || root.groups(seat).len() > 4 {
            return Err(invalid("需要本人手牌及合法牌组"));
        }
        let mut missing = vec![];
        for s in SEATS {
            for k in ["melds", "singles", "rivers"] {
                if !root.complete(k, s) {
                    missing.push(format!("{k}.{s:?}"));
                }
            }
            if root
                .groups(s)
                .iter()
                .filter(|m| m.open())
                .nth(2)
                .is_some_and(|m| m.from.is_none())
            {
                missing.push(format!("melds.{s:?}[第三次开口].from"));
            }
        }
        if root.dealer.is_none() {
            missing.push("dealer".into())
        }
        Ok(Self {
            root,
            style,
            seat,
            map,
            known: input.counts()?,
            can_replace: input.can_replace.unwrap_or(false),
            missing,
            tactics: intermediate.then(|| tactics::Context::new(input)),
        })
    }

    fn facts(&self, p: &Position, solver: &mut Solver, replace: bool) -> Facts {
        let distance = analysis::hand_progress(p, self.seat, solver);
        let d = distance.ordinary;
        let special = distance.special;
        let mut improvements = vec![];
        let mut unseen_total = 0;
        let mut live_waits = (d.shanten == 0).then_some(0u16);
        let mut pool = 0;
        let mut improving = 0;
        let mut winning = Some(0u16);
        let mut plan = self
            .tactics
            .as_ref()
            .map(|_| tactics::Plan::new(distance.routes));
        for tile in Tile::all() {
            let unseen = 4 - self.known[tile.index()];
            if unseen == 0 {
                continue;
            }
            let n = u16::from(unseen);
            if d.needs(tile) {
                improvements.push(Improvement { tile, unseen });
                unseen_total += n;
                if d.shanten == 0 {
                    let live = match &mut plan {
                        Some(plan) => plan.wait(p, self.seat, tile, unseen),
                        None => analysis::wins(p, self.seat, tile, false),
                    };
                    live_waits = live_waits
                        .zip(live)
                        .map(|(total, ok)| total + if ok { n } else { 0 });
                }
            }
            if replace {
                pool += n;
                if d.needs(tile) && d.shanten > 0 {
                    improving += n
                }
                if special.shanten == 0
                    && special.needs(tile)
                    && let Some(total) = winning
                {
                    winning = analysis::wins(p, self.seat, tile, true)
                        .map(|ok| total + if ok { n } else { 0 });
                }
            }
        }
        Facts {
            shanten: d.shanten,
            special_shanten: special.shanten,
            improvements,
            unseen_total,
            live_waits,
            openings: p.openings(self.seat),
            fixed_fan: score::fixed_fan(p, self.seat),
            follow_up: None,
            replacement: replace.then(|| Replacement {
                pool,
                improving,
                winning,
                wall_after: p.wall_left.and_then(|n| n.checked_sub(1)),
            }),
            missing: self.missing.clone(),
            tactics: plan,
        }
    }

    fn assess(
        &self,
        before: &Position,
        after: &Position,
        action: &Action,
        solver: &mut Solver,
        replace: bool,
    ) -> Candidate {
        use Reason::*;
        let s = self.seat;
        let mut c = Candidate::new(action.clone());
        let mut f = self.facts(after, solver, replace);
        c.term(Shanten, f.shanten, -160);
        c.term(
            if f.unseen_total == 0 {
                NoUnseen
            } else {
                Improvements
            },
            f.unseen_total,
            if self.style == Style::Aggressive {
                2
            } else {
                1
            },
        );
        if self.tactics.is_none()
            && let Some(live) = f.live_waits
            && live > 0
        {
            c.term(LiveWait, live, 2)
        }
        if self.root.openings(s) == 0 && f.openings > 0 {
            c.term(
                FirstOpen,
                1,
                if self.tactics.is_some() {
                    match self.style {
                        Style::Aggressive => 60,
                        Style::Defensive => 16,
                        Style::BigHand => 12,
                        Style::Balanced => 40,
                    }
                } else if f.shanten == 0 {
                    36
                } else {
                    20
                },
            );
        }
        let gain = f.fixed_fan - score::fixed_fan(self.root, s);
        if gain > 0 {
            c.term(FanGain, gain, if self.tactics.is_some() { 10 } else { 4 })
        }
        // 孤将的收益已包含在进张并集中。只在牌型较远时用一对实将破平。
        let hand = after.hand.as_ref().unwrap();
        if f.shanten > 0
            && hand.iter().any(|&t| {
                t.is_jiang()
                    && !self.map.special(t)
                    && hand.iter().filter(|&&x| x == t).count() == 2
            })
        {
            c.term(NaturalPair, 1, 1)
        }
        if matches!(action, Action::DanGang { tile, .. } if *tile == self.map.lai) {
            c.term(SpendLai, 1, -10)
        }
        if let Some(draw) = &f.replacement {
            c.term(Replacement, 1, 5);
            if draw.pool > 0 {
                if draw.improving > 0 {
                    c.term(
                        Reason::DrawImprovement,
                        f64::from(draw.improving) / f64::from(draw.pool),
                        100,
                    )
                }
                if let Some(n) = draw.winning
                    && n > 0
                {
                    c.term(ReplacementWin, f64::from(n) / f64::from(draw.pool), 300)
                }
            }
            if self.tactics.is_none() && matches!(action, Action::JiaGang { .. }) {
                let exposed = s
                    .others()
                    .iter()
                    .filter(|&&x| after.openings(x) > 0)
                    .count();
                if exposed > 0 {
                    c.term(RobRisk, exposed as u8, -2)
                }
            }
        } else if let Action::Discard { tile } | Action::DanGang { tile, .. } = *action {
            self.duties(before, after, tile, &mut c);
        }
        // 牌组与单张杠在一副中只增不减，公开计数足以排除重复的途中结算。
        let reached = |p: &Position, seat| {
            let (pi, gang) = p.gang_counts(seat);
            pi >= 7 || gang >= 10
        };
        if reached(after, s)
            && !reached(self.root, s)
            && (!after.legacy() || !SEATS.iter().any(|&seat| reached(self.root, seat)))
            && SEATS
                .iter()
                .all(|&x| after.complete("melds", x) && after.complete("singles", x))
        {
            c.term(Interim, 1, 320);
        }
        if let Some(context) = &self.tactics {
            context.assess(self, before, after, &mut f, &mut c);
        }
        c.facts = Some(f);
        c
    }

    fn duties(&self, before: &Position, after: &Position, tile: Tile, c: &mut Candidate) {
        let s = self.seat;
        let hand = after.hand.as_deref();
        let rules = before.rules;
        for other in s.others() {
            if let Some(suit) = score::rain_duty(before, s, other) {
                match rules.rain_action(self.map, suit, tile, hand) {
                    RainAction::Missed => c.term(Reason::MissRain, 1, -200),
                    RainAction::Met => c.term(Reason::Rain, 1, 0),
                    _ => (),
                }
            }
        }
        let pi = self.map.pi.contains(&tile);
        if rules.review_retained_pi(pi, self.can_replace)
            && push_remaining(before, after, s, self.map, pi)
        {
            c.term(Reason::RetainPiRisk, 1, -200);
        } else if pi && push_required(before, s, self.map) > 0 {
            c.term(Reason::PushPi, 1, 0)
        }
    }

    // 假设吃碰、点杠胜出或加杠未被抢。只改变副本中的本人手牌和牌组。
    fn meld(p: &Position, s: Seat, action: &Action) -> Result<Position> {
        let mut after = p.clone();
        after.drawn = None;
        after.guo_shui = None;
        after.phase = Some(Phase::Turn);
        after.actor = Some(s);
        let hand = after.hand.as_mut().unwrap();
        let mut take = |tile| -> Result<()> {
            let i = hand
                .iter()
                .position(|&t| t == tile)
                .ok_or_else(|| invalid("手牌缺少成组用牌"))?;
            hand.remove(i);
            Ok(())
        };
        let groups = after.melds.entry(s).or_default();
        match *action {
            Action::JiaGang { tile } => {
                take(tile)?;
                let m = groups
                    .iter_mut()
                    .find(|m| m.kind == Kind::Peng && m.tiles.first() == Some(&tile))
                    .ok_or_else(|| invalid("加杠缺少原碰"))?;
                m.kind = Kind::JiaGang;
                m.tiles.push(tile);
            }
            Action::AnGang { tile } => {
                for _ in 0..4 {
                    take(tile)?
                }
                groups.push(Meld {
                    kind: Kind::AnGang,
                    tiles: vec![tile; 4],
                    take: None,
                    from: None,
                });
            }
            _ => {
                let Pending { tile, from } =
                    after.pending.take().ok_or_else(|| invalid("缺少待决牌"))?;
                let (kind, mut tiles) = match action {
                    Action::Chi { r#use: pair } => (Kind::Chi, pair.to_vec()),
                    Action::Peng => (Kind::Peng, vec![tile; 2]),
                    Action::DianGang => (Kind::DianGang, vec![tile; 3]),
                    _ => return Err(invalid("无法展开此牌组")),
                };
                for &t in &tiles {
                    take(t)?
                }
                tiles.push(tile);
                tiles.sort();
                groups.push(Meld {
                    kind,
                    tiles,
                    from: Some(from),
                    take: Some(tile),
                });
            }
        }
        after.hand_sizes.insert(s, hand.len());
        after.opened.insert(s, after.openings(s) > 0);
        after.open_meld_count.insert(s, after.openings(s));
        Ok(after)
    }

    fn candidate(&self, p: &Position, a: &Action, solver: &mut Solver) -> Result<Candidate> {
        use Action::*;
        let s = self.seat;
        match a {
            Discard { .. } | DanGang { .. } => {
                let after = analysis::after_discard(p, s, a);
                Ok(self.assess(p, &after, a, solver, a.requires_replacement()))
            }
            Pass => Ok(self.assess(p, p, a, solver, false)),
            Chi { .. } | Peng | DianGang | AnGang { .. } | JiaGang { .. } => {
                let after = Self::meld(p, s, a)?;
                let mut next = Solver::new(&after, s);
                if !matches!(a, Chi { .. } | Peng) {
                    return Ok(self.assess(p, &after, a, &mut next, true));
                }
                // 吃碰后的行动只作估值。不能提前提交，也不能假定其他玩家都过。
                let actions = follow_ups(&after, s, self.can_replace);
                let mut best: Option<Candidate> = None;
                for follow in &actions {
                    let c = self.candidate(&after, follow, &mut next)?;
                    if best.as_ref().is_none_or(|old| c.score > old.score) {
                        best = Some(c)
                    }
                }
                let mut c = best.ok_or_else(|| invalid("吃碰后缺少合法动作"))?;
                c.facts.as_mut().unwrap().follow_up = Some(c.action);
                c.action = a.clone();
                // 只奖惩本次吃碰，后续舍牌已用同一风格评估。
                match self.style {
                    Style::Aggressive => c.term(Reason::ClaimPreference, 1, 18),
                    Style::Defensive => c.term(Reason::ClaimPreference, 1, -22),
                    Style::BigHand if matches!(a, Chi { .. }) => {
                        c.term(Reason::ClaimPreference, 1, -12)
                    }
                    _ => (),
                }
                c.reasons.push(Reason::FollowUp);
                Ok(c)
            }
            Hu => Err(invalid("和牌应优先处理")),
        }
    }
}

// 与启发式的比较时点一致，补牌前停止，吃碰按该候选已选择的后续动作展开。
pub(super) fn projected(p: &Position, s: Seat, c: &Candidate) -> Result<Position> {
    match c.action {
        Action::Pass => Ok(p.clone()),
        Action::Discard { .. } | Action::DanGang { .. } => {
            Ok(analysis::after_discard(p, s, &c.action))
        }
        _ => {
            let after = Search::meld(p, s, &c.action)?;
            Ok(match c.facts.as_ref().and_then(|f| f.follow_up.as_ref()) {
                Some(a @ (Action::Discard { .. } | Action::DanGang { .. })) => {
                    analysis::after_discard(&after, s, a)
                }
                Some(kong) => Search::meld(&after, s, kong)?,
                None => after,
            })
        }
    }
}

fn follow_ups(p: &Position, s: Seat, can_replace: bool) -> Vec<Action> {
    game::legal_actions(
        p,
        s,
        p.hand.as_ref().unwrap(),
        Phase::Turn,
        can_replace,
        false,
    )
}

// 仅在已知存在推金义务时返回持皮数。
fn push_required(p: &Position, s: Seat, map: Mapping) -> usize {
    let held = p
        .hand
        .iter()
        .flatten()
        .filter(|t| map.pi.contains(t))
        .count();
    if score::known_push(p, s, held) {
        held
    } else {
        0
    }
}

fn push_remaining(before: &Position, after: &Position, s: Seat, map: Mapping, pi: bool) -> bool {
    if before.legacy() {
        push_required(before, s, map) > usize::from(pi)
    } else {
        push_required(after, s, map) > 0
    }
}

// 独立评估时，除了明确要求补牌的动作，还应检查吃碰后的可选补牌和余 13 张时的推金豁免。
pub(super) fn needs_wall(p: &Position, s: Seat, actions: &[Action]) -> Result<bool> {
    let map = p.mapping().ok_or_else(|| invalid("缺少指示牌"))?;
    for a in actions {
        match a {
            Action::Chi { .. } | Action::Peng => {
                let after = Search::meld(p, s, a)?;
                if follow_ups(&after, s, true)
                    .iter()
                    .any(Action::requires_replacement)
                {
                    return Ok(true);
                }
            }
            Action::DanGang {
                tile,
                replace: false,
            } if map.pi.contains(tile)
                && p.rules.review_retained_pi(true, true)
                && push_remaining(p, &analysis::after_discard(p, s, a), s, map, true) =>
            {
                return Ok(true);
            }
            _ => (),
        }
    }
    Ok(false)
}

// 同色第四口后，若存在能同时履行下雨和推金的普通舍牌，优先履约。
// 仍可先杠补。义务冲突或记不清第三口来源时，沿用原有综合评分。
pub(super) fn ranked(input: &Observation<'_>, rows: &[Candidate]) -> Vec<usize> {
    let p = &input.position;
    let prefer_rain = !p.rules.legacy_rain
        && p.phase == Some(Phase::Turn)
        && rows.iter().any(|c| {
            c.reasons.contains(&Reason::Rain)
                && !c.reasons.contains(&Reason::MissRain)
                && !c.reasons.contains(&Reason::RetainPiRisk)
                && matches!(c.action, Action::Discard{tile} if input.seat.others().into_iter()
                    .any(|s| score::protected_discard(p, input.seat, s, tile)))
        });
    let mut rank: Vec<_> = (0..rows.len())
        .filter(|&i| !prefer_rain || !rows[i].reasons.contains(&Reason::MissRain))
        .collect();
    rank.sort_by_key(|&i| std::cmp::Reverse(rows[i].score.expect("候选已评分") as i32));
    rank
}

pub(super) fn evaluate(
    input: &Observation<'_>,
    candidates: &mut [Candidate],
    intermediate: bool,
    style: Style,
) -> Result<()> {
    if candidates.is_empty() {
        return Ok(());
    }
    let p = input.position.as_ref();
    let s = input.seat;
    if input.legal_actions.contains(&Action::Hu) {
        let (tile, src) = Source::current(
            p.phase.ok_or_else(|| invalid("缺少阶段"))?,
            p.drawn,
            p.pending,
        )
        .ok_or_else(|| invalid("缺少和牌来源"))?;
        p.mapping().ok_or_else(|| invalid("缺少指示牌"))?;
        let solved = shape::solve(
            p,
            p.hand.as_deref().ok_or_else(|| invalid("缺少手牌"))?,
            p.groups(s),
            src.from.map(|_| tile),
        );
        let j = score::judge(
            p,
            s,
            tile,
            src,
            &solved,
            p.guo_shui.as_ref().and_then(|state| state.at(tile)),
            None,
        );
        for c in candidates {
            if c.action == Action::Hu {
                c.weight = 1;
                c.reasons.push(Reason::Win);
                c.win = Some(j.full.clone());
            } else {
                c.reasons.push(Reason::SkipForWin)
            }
        }
        return Ok(());
    }
    if input.legal_actions == [Action::Pass] {
        candidates[0].weight = 1;
        candidates[0].reasons.push(Reason::OnlyAction);
        return Ok(());
    }
    let search = Search::new(input, intermediate, style)?;
    let mut solver = Solver::new(p, s);
    for c in candidates.iter_mut() {
        *c = search.candidate(p, &c.action, &mut solver)?;
    }
    // T=1，取分差不超过 2 的前三名。按 exp(-分差) × 1000 预量化，跨平台一致。
    let rank = ranked(input, candidates);
    let best = candidates[rank[0]].score.unwrap() as i32;
    if rank.len() < candidates.len() {
        for c in candidates
            .iter_mut()
            .filter(|c| c.reasons.contains(&Reason::MissRain))
        {
            c.reasons.push(Reason::BelowCutoff);
        }
    }
    for (i, index) in rank.into_iter().enumerate() {
        let c = &mut candidates[index];
        let gap = (best - c.score.unwrap() as i32) as usize;
        if intermediate {
            if i == 0 {
                c.weight = 1;
            } else {
                c.reasons.push(Reason::BelowCutoff);
            }
        } else if i < 3 && gap <= 2 {
            c.weight = [1000, 368, 135][gap];
        } else {
            c.reasons.push(Reason::BelowCutoff)
        }
    }
    Ok(())
}

#[cfg(feature = "web")]
pub(crate) fn overview(p: &Position, s: Seat) -> Result<serde_json::Value> {
    let observed = Observation::new(
        &super::DecisionInput {
            position: p,
            seat: s,
            rev: 0,
            legal_actions: &[],
        },
        super::Perception::FULL,
    )?;
    let search = Search::new(&observed, false, Style::Balanced)?;
    let mut solver = Solver::new(p, s);
    if p.hand.as_ref().unwrap().len() + 3 * p.groups(s).len() == 13 {
        return Ok(serde_json::json!(search.facts(p, &mut solver, false)));
    }
    let d = analysis::hand_progress(p, s, &mut solver);
    Ok(serde_json::json!({"shanten":d.ordinary.shanten,"special_shanten":d.special.shanten}))
}
