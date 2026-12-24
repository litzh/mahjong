//! M7 的特征入口只接受决策者视角，不接触牌墙、种子、其他人的响应或真实结算。
use super::branches::pass_small;
use crate::{
    Result, Value,
    ai::{DecisionInput, Profile, Strategy},
    analysis, invalid,
    model::*,
    score, shape,
    tiles::Tile,
    validation,
};

fn amount(win: &Value, s: Seat) -> Result<i64> {
    let points: score::Points = crate::parse(&win["settlement"]["delta"][s.name()])?;
    Ok(points.0 / 6)
}

pub(super) fn option(input: &DecisionInput<'_>) -> Result<Option<(u64, usize, Vec<i64>)>> {
    let eval = Profile::new(Strategy::Heuristic).evaluate(input)?;
    let Some(other) = pass_small(input, &eval)? else {
        return Ok(None);
    };
    let (i, f) = facts(input, &eval, other, false)?;
    Ok(Some((input.rev, i, f)))
}

/// M12 不按和牌类型过滤。末尾附的布尔量只用于评测时分组。
pub(crate) fn general(input: &DecisionInput<'_>) -> Result<Option<(usize, Vec<i64>, bool)>> {
    let Some(other) = super::branches::continue_play(input)? else {
        return Ok(None);
    };
    let eval = Profile::new(Strategy::Heuristic).evaluate(input)?;
    let small = input.position.phase != Some(Phase::HaiDi)
        && eval.candidates.iter().any(|c| {
            c.win
                .as_ref()
                .is_some_and(|w| w["size"] == "xiao_hu" && w["jin_ding"] != true)
        });
    let (index, f) = facts(input, &eval, other, true)?;
    Ok(Some((index, f, small)))
}

fn facts(
    input: &DecisionInput<'_>,
    eval: &crate::ai::Evaluation,
    other: Action,
    allow_unknown: bool,
) -> Result<(usize, Vec<i64>)> {
    let p = input.position;
    let s = input.seat;
    let win = eval
        .candidates
        .iter()
        .find_map(|c| c.win.as_ref())
        .ok_or_else(|| invalid("缺少和牌信息"))?;
    let index = input
        .legal_actions
        .iter()
        .position(|a| a == &other)
        .ok_or_else(|| invalid("过小和动作非法"))?;
    let after = match other {
        Action::Pass => p.clone(),
        Action::Discard { .. } => analysis::after_discard(p, s, &other),
        _ => return Err(invalid("不支持的过和动作")),
    };
    let map = p.mapping().unwrap();
    let known = validation::counts(p)?;
    let unseen = |t: Tile| i64::from(4 - known[t.index()]);
    let hand = after.hand.as_ref().unwrap();
    let others = s.others();
    let mut f = vec![
        if allow_unknown && win["settlement"].is_null() {
            -1
        } else {
            amount(win, s)?
        },
        p.wall_left.unwrap() as i64,
        i64::from(other != Action::Pass),
        i64::from(win["hard"] == true),
        // 风一色在裁判中没有数值型 self_fan，保留缺失标记。
        win["self_fan"].as_i64().unwrap_or(-1),
        i64::from(p.dealer == Some(s)),
        p.openings(s) as i64,
        hand.iter().filter(|&&t| t == map.lai).count() as i64,
        unseen(map.lai),
        map.pi.into_iter().map(unseen).sum(),
        Tile::all().map(unseen).sum(),
        others.iter().map(|&o| p.openings(o)).max().unwrap() as i64,
        others.iter().map(|&o| p.openings(o)).sum::<usize>() as i64,
        others
            .iter()
            .map(|&o| score::fixed_fan(p, o))
            .max()
            .unwrap() as i64,
        others.iter().map(|&o| score::fixed_fan(p, o)).sum::<u32>() as i64,
        others
            .iter()
            .filter(|&&o| score::closed_for_multiplier(p, o))
            .count() as i64,
        others
            .iter()
            .map(|&o| score::multiplier(p, s, o, true, false) as i64 * 100)
            .sum(),
    ];
    // 静态听张质量。按未见实牌计数，不估计真实墙内张数。点炮按三个来源累计，
    // 描述过水解除后的听口。期间实际可否接炮完全由两条分支各自的裁判决定。
    let mut waits = [0i64; 8];
    for t in Tile::all().filter(|&t| unseen(t) > 0) {
        let solved = shape::solve(&after, hand, after.groups(s), Some(t));
        if !solved.formed {
            continue;
        }
        for from in std::iter::once(None).chain(others.into_iter().map(Some)) {
            let kind = if from.is_some() {
                Origin::DianPao
            } else {
                Origin::ZiMo
            };
            let j = score::judge(&after, s, t, Source { kind, from }, &solved, None, None);
            if !j.can_hu() {
                continue;
            }
            let i = if from.is_some() { 4 } else { 0 };
            waits[i] += unseen(t);
            waits[i + 1] += unseen(t) * i64::from(j.full["jin_ding"] == true);
            waits[i + 2] += unseen(t) * i64::from(j.full["size"] == "da_hu");
            // 部分大和的承包证据不公开，不添加私有数据来补足缺失值。
            waits[i + 3] += unseen(t) * amount(&j.full, s).unwrap_or_default();
        }
    }
    f.extend(waits);
    Ok((index, f))
}
