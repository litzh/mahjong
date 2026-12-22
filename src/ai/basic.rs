//! 机器人只接收本座位可见的局面和合法动作，不访问牌墙或对手手牌。
use super::{Observation, Reason};
use crate::{Result, model::*, score};

#[derive(Default)]
pub(crate) struct Duties {
    pub push: bool,
    pub rain: Vec<u8>,
}
pub(crate) fn duties(p: &Position, s: Seat) -> Duties {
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

pub(super) fn priorities(input: &Observation<'_>) -> Result<Vec<Reason>> {
    use Action::*;
    use Reason::*;
    let legal = input.legal_actions;
    if legal.len() <= 1 {
        return Ok(vec![OnlyAction; legal.len()]);
    }
    if legal.contains(&Hu) {
        return Ok(legal
            .iter()
            .map(|a| if *a == Hu { Win } else { SkipForWin })
            .collect());
    }
    let p = input.position.as_ref();
    if matches!(p.phase, Some(Phase::Claim | Phase::Rob)) {
        return Ok(vec![RandomResponse; legal.len()]);
    }
    let map = p.mapping().ok_or_else(|| crate::invalid("尚未翻牌"))?;
    let duty = duties(p, input.seat);
    // 保持第 1 版原有的六档优先次序。补牌后用新的局面重新决策。
    let priority = |action: &Action| match *action {
        DanGang {
            tile,
            replace: true,
        } if map.pi.contains(&tile) => ReplacePi,
        DanGang {
            tile,
            replace: false,
        } if map.pi.contains(&tile) && duty.push => PushPi,
        Discard { tile }
        | DanGang {
            tile,
            replace: false,
        } if duty
            .rain
            .iter()
            .any(|&suit| p.rules.rain_tile(map, suit, tile)) =>
        {
            Rain
        }
        DanGang { tile, .. } if map.pi.contains(&tile) => PlayPi,
        Discard { .. } | JiaGang { .. } | AnGang { .. } => Ordinary,
        _ => KeepLai,
    };
    Ok(legal.iter().map(priority).collect())
}

pub(super) fn check_duties(p: &Position, s: Seat, actions: &[Action], missing: &mut Vec<String>) {
    let map = p.mapping().unwrap();
    // 补皮优先于推金和下雨，不依赖它们的证据。
    if actions
        .iter()
        .any(|a| matches!(a, Action::DanGang{tile,replace:true} if map.pi.contains(tile)))
    {
        return;
    }
    let push = actions
        .iter()
        .any(|a| matches!(a, Action::DanGang{tile,replace:false} if map.pi.contains(tile)));
    if push && p.dealer.is_none() && p.rules.tui_jin_dealer {
        missing.push("dealer".into());
    }
    for seat in SEATS {
        if push && !p.complete("singles", seat) {
            missing.push(format!("singles.{seat:?}"));
        }
        if seat == s {
            continue;
        }
        let mut opened = p.groups(seat).iter().filter(|m| m.open());
        if !p.complete("melds", seat) || opened.nth(2).is_some_and(|m| m.from.is_none()) {
            missing.push(format!("melds.{seat:?}"));
        }
    }
}
