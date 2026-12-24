//! v1 固定字节布局。只消费有座位视角的输入；分数、标签、种子与手牌特征分开存放。
use crate::{
    Result, Value,
    ai::{DecisionInput, Evaluation},
    invalid,
    model::*,
    tiles::Tile,
    validation,
};

pub const STATE: usize = 768;
pub const MAX_ACTIONS: usize = 24;
pub const ACTION: usize = 48;
pub const INPUT: usize = STATE + MAX_ACTIONS * ACTION;
pub const ROW: usize = INPUT + MAX_ACTIONS + 8;
pub const SCHEMA: &str = "wuhan-bc-1";
const fn yes(v: bool) -> u8 {
    if v { 4 } else { 0 }
}
fn rel(me: Seat, other: Seat) -> usize {
    (4 + other.index() - me.index()) % 4
}

pub(super) fn encode(
    input: &DecisionInput<'_>,
    events: &[Value],
    facts: Option<&Evaluation>,
) -> Result<[u8; INPUT]> {
    let p = input.position;
    let me = input.seat;
    if p.seat() != Some(me)
        || input.legal_actions.is_empty()
        || input.legal_actions.len() > MAX_ACTIONS
    {
        return Err(invalid("训练座位或合法动作数量异常"));
    }
    let mut x = [0; INPUT];
    let map = p.mapping().ok_or_else(|| invalid("缺指示牌"))?;
    let hand = crate::shanten::count(p.hand.as_deref().ok_or_else(|| invalid("缺手牌"))?);
    let known = validation::counts(p)?;
    for t in Tile::all() {
        let i = t.index();
        x[i] = hand[i];
        x[34 + i] = 4 - known[i];
        x[68 + i] = yes(map.pi.contains(&t));
        x[102 + i] = yes(map.lai == t);
        x[136 + i] = yes(p.indicator == Some(t));
        x[170 + i] = yes(p.drawn.is_some_and(|d| d.tile == t));
        x[204 + i] = yes(p.pending.is_some_and(|d| d.tile == t));
        x[238 + i] = match p.guo_shui.as_ref().and_then(|g| g.at(t)) {
            None => 0,
            Some(GuoShui::Blocked) => 4,
            Some(GuoShui::JinDingOnly) => 2,
        };
    }
    for s in SEATS {
        let r = rel(me, s);
        for t in p.rivers.get(&s).into_iter().flatten() {
            x[(8 + r) * 34 + t.index()] += 1;
        }
        for m in p.groups(s) {
            for t in &m.tiles {
                x[(12 + r) * 34 + t.index()] += 1;
            }
        }
        for t in p.single(s) {
            x[(16 + r) * 34 + t.index()] += 1;
        }
        let i = 680 + 8 * r;
        x[i..i + 8].copy_from_slice(&[
            yes(p.dealer == Some(s)),
            p.openings(s) as u8,
            p.hand_sizes[&s] as u8,
            p.groups(s).len() as u8,
            yes(p.xia_yu_done.contains(&s)),
            yes(p.xia_yu_missed.contains(&s)),
            yes(p.pending.is_some_and(|d| d.from == s)),
            crate::score::fixed_fan(p, s) as u8,
        ]);
    }
    x[712] = (p.wall_left.unwrap_or(0) / 4) as u8;
    x[713] = yes(p.tui_jin_missed);
    x[714] = yes(p.tui_jin_pending);
    x[715 + p.phase.unwrap() as usize] = 4;
    // 最近 10 个可见动作，按时间倒序。仅取 visible_events 已过滤的字段。
    let mut recent = 0;
    for e in events.iter().rev() {
        let kind = match e["type"].as_str() {
            Some("draw") => 1,
            Some("discard") => 2,
            Some("dan_gang") => 3,
            Some("meld") => 4,
            _ => continue,
        };
        let Some(s) = SEATS.into_iter().find(|s| e["seat"] == s.name()) else {
            continue;
        };
        let t = e
            .get("tile")
            .or_else(|| e["meld"].get("take"))
            .and_then(Value::as_str)
            .and_then(|s| Tile::try_from(s.to_owned()).ok());
        let j = 728 + 4 * recent;
        x[j..j + 4].copy_from_slice(&[
            kind,
            rel(me, s) as u8 + 1,
            t.map_or(0, |v| v.suit() + 1),
            t.map_or(0, Tile::rank),
        ]);
        recent += 1;
        if recent == 10 {
            break;
        }
    }
    for (i, a) in input.legal_actions.iter().enumerate() {
        use Action::*;
        let v = &mut x[STATE + i * ACTION..STATE + (i + 1) * ACTION];
        let pending = p.pending.map(|d| d.tile);
        let (kind, t) = match *a {
            Discard { tile } => (0, Some(tile)),
            DanGang { tile, replace } => (1 + usize::from(replace), Some(tile)),
            AnGang { tile } => (3, Some(tile)),
            JiaGang { tile } => (4, Some(tile)),
            Chi { r#use: pair } => {
                for t in pair {
                    v[26 + t.rank() as usize] += 1;
                }
                (5, pending)
            }
            Peng => (6, pending),
            DianGang => (7, pending),
            Hu => (8, pending.or(p.drawn.map(|d| d.tile))),
            Pass => (9, pending),
        };
        v[kind] = 4;
        if let Some(t) = t {
            v[10 + t.suit() as usize] = 4;
            v[14] = t.rank();
            v[15] = yes(t.is_jiang());
            v[16] = yes(map.pi.contains(&t));
            v[17] = yes(t == map.lai);
            v[18] = 4 - known[t.index()];
            v[19] = yes(p.drawn.is_some_and(|d| d.tile == t));
            for delta in -3i8..=3 {
                if delta == 0 || (t.suit() < 3 && (1..=9).contains(&(t.rank() as i8 + delta))) {
                    v[(23 + delta) as usize] = hand[if delta == 0 {
                        t.index()
                    } else {
                        t.offset(delta).index()
                    }];
                }
            }
        }
        // 可消融的辅助量。吃碰使用 L2 展开后的跟打局面，不输入权重、排名、理由或选牌。
        if let Some(ev) = facts {
            let c = &ev.candidates[i];
            if c.action != *a {
                return Err(invalid("特征与动作顺序不一致"));
            }
            if let Some(f) = &c.facts {
                let draw = f.replacement.as_ref();
                v[36..].copy_from_slice(&[
                    4,
                    (f.shanten + 1) as u8,
                    (f.special_shanten + 1) as u8,
                    f.unseen_total as u8,
                    f.live_waits.unwrap_or(0) as u8,
                    f.openings as u8,
                    f.fixed_fan as u8,
                    draw.map_or(0, |d| d.improving as u8),
                    draw.and_then(|d| d.winning).unwrap_or(0) as u8,
                    f.improvements.len() as u8,
                    yes(f.live_waits.is_some_and(|n| n > 0)),
                    yes(f.shanten == 0),
                ]);
            }
        }
    }
    Ok(x)
}
