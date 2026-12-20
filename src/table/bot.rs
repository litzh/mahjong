//! 机器人只接收本座位可见的局面和合法动作，不访问牌墙或对手手牌。
use super::Policy;
use crate::{Result, model::*, score, tiles};

#[derive(Default)]
pub(super) struct Duties {
    pub push: bool,
    pub rain: Vec<u8>,
}
pub(super) fn duties(p: &Position, s: Seat) -> Duties {
    let Some(map) = p.mapping() else {
        return Duties::default();
    };
    let hand = p.hand.as_deref().unwrap_or_default();
    let held = hand.iter().filter(|t| map.pi.contains(t)).count();
    let mut rain = vec![];
    for other in s.others() {
        if let Some((from, suit)) = score::rain(p, other)
            && from != s
            && !p.xia_yu_done.contains(&other)
            && !rain.contains(&suit)
            && hand.iter().any(|&t| p.rules.rain_tile(map, suit, t))
        {
            rain.push(suit);
        }
    }
    Duties {
        push: score::push_obligation(p, s, held),
        rain,
    }
}

pub(super) fn decide(
    p: &Position,
    s: Seat,
    legal: &[Action],
    policy: Policy,
    seed: &str,
    rev: u64,
) -> Result<Action> {
    use Action::*;
    if legal.is_empty() {
        return Err(crate::invalid("该座位无行动权"));
    }
    let stream = 1 + 4 * rev + s.index() as u64;
    let pick = |choices: &[Action]| -> Result<Action> {
        let index = tiles::choose(seed, stream, choices.len())?.unwrap();
        Ok(choices[index].clone())
    };
    if policy == Policy::Uniform || legal.len() == 1 {
        return pick(legal);
    }
    if legal.contains(&Hu) {
        return Ok(Hu);
    }
    if matches!(p.phase, Some(Phase::Claim | Phase::Rob)) {
        return pick(legal);
    }
    let map = p.mapping().ok_or_else(|| crate::invalid("尚未翻牌"))?;
    let duty = duties(p, s);
    // 留住癞子。优先补皮，补后用新的局面重新决策。
    let priority = |action: &Action| match *action {
        DanGang {
            tile,
            replace: true,
        } if map.pi.contains(&tile) => 0,
        DanGang {
            tile,
            replace: false,
        } if map.pi.contains(&tile) && duty.push => 1,
        Discard { tile }
        | DanGang {
            tile,
            replace: false,
        } if duty
            .rain
            .iter()
            .any(|&suit| p.rules.rain_tile(map, suit, tile)) =>
        {
            2
        }
        DanGang { tile, .. } if map.pi.contains(&tile) => 3,
        Discard { .. } | JiaGang { .. } | AnGang { .. } => 4,
        _ => 5,
    };
    let best = legal.iter().map(priority).min().unwrap();
    let choices: Vec<_> = legal
        .iter()
        .filter(|x| priority(x) == best)
        .cloned()
        .collect();
    pick(&choices)
}
