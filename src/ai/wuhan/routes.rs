//! v4 在 v3 初选上比较各条大和路线。只使用本人视角，路线重叠不累加。
use crate::{
    Result,
    ai::{Candidate, Facts, Observation, Reason, Style, simulation::defense::Prior},
    model::Action,
    shanten::{Counts, Pattern},
    tiles::Tile,
};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Path {
    pattern: Pattern,
    shanten: i8,
    unseen: u16,
    // 仅已开口且零向听时能由分来源裁判确认。
    live: Option<u16>,
    value: i32,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Guard {
    Duty,
    Liability,
    LiveWait,
    Danger,
}

#[derive(Debug, Serialize)]
pub struct Review {
    paths: Vec<Path>,
    lost: Vec<Pattern>,
    guard: Option<Guard>,
    adjustment: i32,
}

fn paths(f: &Facts, known: &Counts, late: bool, style: Style) -> Vec<Path> {
    let tactics = f.tactics.as_ref().unwrap();
    let mut paths = vec![];
    for (pattern, d) in tactics.routes.big {
        let Some(d) = d else { continue };
        if d.shanten > 2 || d.shanten > f.shanten + 1 {
            continue;
        }
        let mut unseen = 0u16;
        let mut live = (d.shanten == 0 && f.openings > 0).then_some(0);
        for t in Tile::all().filter(|&t| d.needs(t)) {
            let n = u16::from(4 - known[t.index()]);
            unseen += n;
            if n > 0
                && let Some(total) = &mut live
                && tactics.winning_pattern(t, pattern.name())
            {
                *total += n;
            }
        }
        // 未见进张只代表下一步改善，不保证最终能够做成。
        let available = live.unwrap_or(unseen);
        let mut value = match d.shanten {
            0 => 32,
            1 => 24,
            _ => 10,
        };
        value += i32::from(available.min(12));
        if d.shanten > f.shanten {
            value /= 2;
        }
        if f.openings == 0 {
            value = value * 3 / 4;
        }
        if late && live.is_none() {
            value /= 3;
        }
        if available == 0 {
            value = 0;
        }
        value = match style {
            Style::BigHand => value * 5 / 4,
            Style::Defensive => value * 2 / 3,
            _ => value,
        };
        paths.push(Path {
            pattern,
            shanten: d.shanten,
            unseen,
            live,
            value,
        });
    }
    paths.sort_by_key(|p| std::cmp::Reverse(p.value));
    paths
}

// 这些约束只阻止为了做大牌而增加优先级，合法动作和裁判结果不变。
fn guard(
    row: &Candidate,
    base: &Candidate,
    risk: Option<Prior>,
    reference: Option<Prior>,
) -> Option<Guard> {
    let f = row.facts.as_ref().unwrap();
    let old = base.facts.as_ref().unwrap();
    let tactics = f.tactics.as_ref().unwrap();
    if row
        .reasons
        .iter()
        .any(|r| matches!(r, Reason::MissRain | Reason::RetainPiRisk))
    {
        return Some(Guard::Duty);
    }
    if tactics.feeds_or_liable() {
        return Some(Guard::Liability);
    }
    if f.live_waits.unwrap_or(0) < old.live_waits.unwrap_or(0) {
        return Some(Guard::LiveWait);
    }
    if let Some(r) = risk {
        let (chance, loss) = reference.map_or((0., 0.), |p| (p.probability, p.loss));
        if r.probability > chance + 0.005 || r.loss > loss + 0.5 {
            return Some(Guard::Danger);
        }
    }
    // 吃碰后计划舍牌及抢杠风险没有单独的点炮预测，沿用各家公开威胁。
    if risk.is_none()
        && crate::model::SEATS
            .into_iter()
            .any(|s| tactics.risk(s) > old.tactics.as_ref().unwrap().risk(s) + 8)
    {
        return Some(Guard::Danger);
    }
    None
}

pub(super) fn rank(
    input: &Observation<'_>,
    rows: &mut [Candidate],
    ranked: &mut [usize],
    style: Style,
    priors: Option<&[Option<Prior>]>,
) -> Result<()> {
    let known = input.counts()?;
    let first = ranked[0];
    let prior = |i: usize| priors.and_then(|all| all[i]);
    let pass = rows.iter().position(|r| r.action == Action::Pass);
    let reviews: Vec<_> = rows
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let paths = paths(c.facts.as_ref().unwrap(), &known, input.late(), style);
            let guard = guard(c, &rows[first], prior(i), prior(first));
            Review {
                paths,
                guard,
                lost: vec![],
                adjustment: 0,
            }
        })
        .collect();
    // 响应时和“过”比较可保留的路线，舍牌时用 v3 初选作对照。
    let compare = pass.unwrap_or(first);
    let candidates: Vec<_> = reviews[compare]
        .paths
        .iter()
        .filter(|p| p.value > 0)
        .map(|p| p.pattern)
        .collect();
    let old = rows[first].facts.as_ref().unwrap();
    let prior_bonus = |c: &Candidate| {
        c.terms
            .iter()
            .filter(|t| t.code == Reason::BigHand)
            .map(|t| t.points)
            .sum::<i32>()
    };
    let old_bonus = prior_bonus(&rows[first]);
    let old_distance = old.shanten;
    let floor = if reviews[first].guard.is_none() {
        reviews[first].paths.first().map_or(0, |p| p.value)
    } else {
        0
    };
    for (i, (c, mut review)) in rows.iter_mut().zip(reviews).enumerate() {
        let facts = c.facts.as_ref().unwrap();
        let t = facts.tactics.as_ref().unwrap();
        for &pattern in &candidates {
            // 固定副露后不可能再完成的牌型才标作放弃，暂时落后不算断路。
            if t.routes
                .big
                .iter()
                .any(|(id, d)| *id == pattern && d.is_none())
            {
                review.lost.push(pattern);
            }
        }
        if i != first && review.guard.is_none() && facts.shanten <= old_distance + 1 {
            let value = review.paths.first().map_or(0, |p| p.value);
            // 只对比最好的单条路线。无进张时不给分，已有 L3 奖励的部分不重复加。
            review.adjustment = (value - floor - (prior_bonus(c) - old_bonus).max(0)).max(0);
        }
        let plan = c.wuhan.as_mut().unwrap();
        plan.priority += review.adjustment;
        plan.big_hand = Some(review);
    }
    ranked.sort_by_key(|&i| std::cmp::Reverse(rows[i].wuhan.as_ref().unwrap().priority));
    Ok(())
}
