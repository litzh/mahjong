use crate::rules::{GuoShuiMode, RainAction, RainDuration};
use crate::{model::*, score::rain, tiles::Tile, *};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn read_position(x: &Value) -> Result<Position> {
    let mut p: Position = parse(x)?;
    if matches!(p.replay_version, Some(1..=4)) {
        if p.rules.legacy_exemption.is_none() {
            p.rules = Rules::from_old_fields(x.get("rules").unwrap_or(&json!({})))?;
        }
    } else if p.rules.legacy_exemption.is_some() {
        return Err(invalid("全将豁免是固定规则，旧配置仅用于旧版牌谱"));
    }
    if p.legacy() {
        let legacy = p.rules.legacy();
        let rules = &x["rules"];
        for key in ["lai_allow_over_four", "tui_jin_repair", "tui_jin_stop_hu"] {
            if let Some(value) = rules.get(key)
                && value != &json!(legacy)[key]
            {
                return Err(invalid("旧谱不能覆盖新版规则"));
            }
        }
        p.rules = legacy;
    }
    if p.replay_version == Some(5) {
        p.rules.legacy_rain = true;
    }
    let compatible = match p.replay_version {
        None | Some(4..=REPLAY_VERSION) => true,
        Some(2 | 3) => !p.rules.dealer_continues,
        Some(1) => p.rules == Rules::V1,
        _ => false,
    };
    if p.ruleset != RULESET || !compatible {
        return Err(invalid("规则版本不匹配"));
    }
    if p.viewer != "public" && p.seat().is_none() {
        return Err(invalid("视角错误"));
    }
    if p.viewer == "public"
        && (p.hand.is_some()
            || p.drawn.is_some()
            || p.guo_shui.is_some()
            || p.tui_jin_missed
            || p.tui_jin_pending
            || !p.xia_yu_missed.is_empty()
            || !p.xia_yu_done.is_empty())
    {
        return Err(invalid("公开视角不能提供手牌、摸牌或本人限制状态"));
    }
    if p.tui_jin_missed && (p.legacy() || p.rules.tui_jin_liability == rules::TuiJinLiability::Off)
    {
        return Err(invalid("漏推记录与本副规则不符"));
    }
    if p.tui_jin_pending && !p.tui_jin_missed {
        return Err(invalid("待承包的推金责任须有漏推记录"));
    }
    if p.xia_yu_missed.iter().any(|&s| Some(s) == p.seat())
        || p.xia_yu_missed.iter().collect::<BTreeSet<_>>().len() != p.xia_yu_missed.len()
    {
        return Err(invalid("未下雨的对象不能为本人或重复座位"));
    }
    match (&p.guo_shui, p.rules.guo_shui) {
        (None, _) | (Some(GuoShuiState::All(_)), GuoShuiMode::All) => (),
        (Some(GuoShuiState::Tiles(map)), GuoShuiMode::SameTile) if !map.is_empty() => (),
        _ => return Err(invalid("过水状态与本副规则不符")),
    }
    if !p.xia_yu_done.is_empty()
        && (!matches!(
            p.rules.xia_yu_duration,
            RainDuration::NextTurn | RainDuration::FirstChance
        ) || p.xia_yu_done.iter().any(|&s| Some(s) == p.seat())
            || p.xia_yu_done.iter().collect::<BTreeSet<_>>().len() != p.xia_yu_done.len())
    {
        return Err(invalid("下雨状态与本副规则不符"));
    }
    if let Some(m) = p.mapping() {
        p.lai.get_or_insert(m.lai);
        p.pi.get_or_insert_with(|| m.pi.to_vec());
    }
    if p.hand_sizes.values().any(|&x| x > 14) || p.wall_left.is_some_and(|x| x > 136) {
        return Err(invalid("张数越界"));
    }
    for path in &p.partial {
        if path != "hand"
            && !SEATS.iter().any(|s| {
                ["singles", "rivers", "melds"]
                    .iter()
                    .any(|k| path == &format!("{k}.{s:?}"))
            })
        {
            return Err(invalid("未知的 partial 路径"));
        }
    }
    Ok(p)
}

// 独立评价和模拟在同一套阶段约束下接受手工局面。牌组与牌张已由 consistent 校验。
pub(crate) fn decision_phase(p: &Position, s: Seat, missing: &mut Vec<String>) -> Result<Phase> {
    let phase = p.phase.ok_or_else(|| invalid("需要指定行动阶段"))?;
    if !game::can_act(phase, p.actor, p.pending, s) {
        return Err(invalid("该座位无行动权或缺少当前行动人、待决牌"));
    }
    let response = matches!(phase, Phase::Claim | Phase::Rob);
    if response && (p.actor.is_some() || p.drawn.is_some())
        || !response && p.pending.is_some()
        || p.drawn
            .is_some_and(|d| matches!(d.source, DrawKind::HaiDi) != (phase == Phase::HaiDi))
        || phase == Phase::HaiDi && p.wall_left.is_some_and(|n| !(9..=13).contains(&n))
        || phase != Phase::HaiDi && p.wall_left.is_some_and(|n| !(13..=82).contains(&n))
        || phase == Phase::Rob && p.wall_left == Some(13)
    {
        return Err(invalid("阶段与待决牌、摸牌或牌墙张数不符"));
    }
    if let Some(pending) = p.pending {
        if p.mapping().is_some_and(|map| map.special(pending.tile)) {
            return Err(invalid("特殊牌不能进入响应窗口"));
        }
        if phase == Phase::Rob
            && !p
                .groups(pending.from)
                .iter()
                .any(|m| m.kind == Kind::Peng && m.tiles.first() == Some(&pending.tile))
        {
            if p.complete("melds", pending.from) {
                return Err(invalid("加杠者没有对应的碰"));
            }
            let key = format!("melds.{:?}", pending.from);
            if !missing.contains(&key) {
                missing.push(key);
            }
        }
    }
    Ok(phase)
}

pub(crate) fn counts(p: &Position) -> std::result::Result<[u8; 34], Value> {
    let mut n = [0u8; 34];
    let mut add = |t: Tile, path: String| {
        n[t.index()] += 1;
        if n[t.index()] > 4 {
            Err(
                json!({"name":"copies","status":"invalid","code":"TOO_MANY_COPIES","path":path,"details":{"tile":t,"known":5,"limit":4}}),
            )
        } else {
            Ok(())
        }
    };
    if let Some(t) = p.indicator {
        add(t, "indicator".into())?
    }
    for (i, &t) in p.hand.iter().flatten().enumerate() {
        add(t, format!("hand[{i}]"))?
    }
    for s in SEATS {
        for (i, m) in p.groups(s).iter().enumerate() {
            for (j, &t) in m.tiles.iter().enumerate() {
                add(t, format!("melds.{s:?}[{i}].tiles[{j}]"))?
            }
        }
        for (k, arr) in [("singles", &p.singles), ("rivers", &p.rivers)] {
            for (i, &t) in arr.get(&s).into_iter().flatten().enumerate() {
                add(t, format!("{k}.{s:?}[{i}]"))?
            }
        }
    }
    if let Some(pending) = p.pending {
        add(pending.tile, "pending.tile".into())?
    }
    Ok(n)
}
fn issue(name: &str, code: &str, path: &str) -> Value {
    json!({"name":name,"status":"invalid","code":code,"path":path})
}
fn ok(name: &str) -> Value {
    json!({"name":name,"status":"valid"})
}
fn unknown(name: &str, what: &str) -> Value {
    json!({"name":name,"status":"unknown","missing":[what]})
}

fn check_melds(p: &Position) -> Value {
    let mut insufficient = false;
    for s in SEATS {
        let n = p.openings(s);
        let complete = p.complete("melds", s);
        let count = p.open_meld_count.get(&s).copied();
        let opened = p.opened.get(&s).copied();
        if p.groups(s).len() > 4
            || count.is_some_and(|v| v > 4 || v < n || (complete && n != v))
            || opened.is_some_and(|v| {
                ((complete || n > 0) && v != (n > 0)) || count.is_some_and(|c| v != (c > 0))
            })
        {
            return issue("melds", "OPENING_MISMATCH", &format!("melds.{s:?}"));
        }
        for (i, m) in p.groups(s).iter().enumerate() {
            let bad = || issue("melds", "INVALID_MELD", &format!("melds.{s:?}[{i}]"));
            if !m.open() && (m.from.is_some() || m.take.is_some()) {
                return bad();
            }
            if !m.open() && m.tiles.is_empty() {
                insufficient = true;
                continue;
            }
            if m.tiles.len() != m.len_real()
                || m.from == Some(s)
                || m.take.is_some_and(|t| !m.tiles.contains(&t))
            {
                return bad();
            }
            if m.open() && (m.from.is_none() || m.take.is_none()) {
                insufficient = true
            }
            let t = m.tiles[0];
            if m.kind == Kind::Chi {
                if t.suit() == 3
                    || t.rank() > 7
                    || m.tiles != [t, t.offset(1), t.offset(2)]
                    || m.from.is_some_and(|from| from.next() != s)
                {
                    return bad();
                }
            } else if m.tiles.iter().any(|&x| x != t) {
                return bad();
            }
            if m.tiles
                .iter()
                .any(|&x| x == tiles::RED || p.mapping().is_some_and(|map| map.special(x)))
            {
                return bad();
            }
        }
        if let Some(m) = p.mapping() {
            if p.single(s).iter().any(|&t| !m.special(t))
                || p.rivers
                    .get(&s)
                    .into_iter()
                    .flatten()
                    .any(|&t| m.special(t))
            {
                return issue("melds", "SPECIAL_TILE_ZONE", s.name());
            }
        } else {
            insufficient = true
        }
    }
    if insufficient {
        unknown("melds", "缺少牌面或来源")
    } else {
        ok("melds")
    }
}
fn sizes(p: &Position) -> Value {
    let mut total = p.wall_left.unwrap_or_default()
        + usize::from(p.indicator.is_some())
        + usize::from(p.pending.is_some());
    let mut complete = p.wall_left.is_some() && p.indicator.is_some();
    if let Some(d) = p.drawn
        && p.hand.as_ref().is_some_and(|h| !h.contains(&d.tile))
        && !p.partial.iter().any(|v| v == "hand")
    {
        return issue("sizes", "DRAW_NOT_IN_HAND", "drawn");
    }
    for s in SEATS {
        let known = if Some(s) == p.seat() {
            p.hand.as_ref().map(Vec::len)
        } else {
            None
        };
        let partial = p.partial.iter().any(|v| v == "hand");
        let size = p
            .hand_sizes
            .get(&s)
            .copied()
            .or(if partial { None } else { known });
        if known.is_some_and(|n| n > 14 || size.is_some_and(|k| n > k || (!partial && n != k))) {
            return issue("sizes", "HAND_SIZE", "hand");
        }
        if p.complete("melds", s)
            && let Some(n) = size
        {
            let expected = match p.phase {
                Some(Phase::Claim | Phase::Rob | Phase::Waiting) => Some(13),
                Some(Phase::Turn) => p.actor.map(|a| if a == s { 14 } else { 13 }),
                _ => None,
            };
            if expected.is_some_and(|e| n + 3 * p.groups(s).len() != e) {
                return issue("sizes", "HAND_SIZE", s.name());
            }
        }
        total += size.or(known).unwrap_or_default()
            + p.groups(s).iter().map(Meld::len_real).sum::<usize>()
            + p.single(s).len()
            + p.rivers.get(&s).map_or(0, Vec::len);
        complete &= size.is_some()
            && ["melds", "rivers", "singles"]
                .iter()
                .all(|k| p.complete(k, s));
    }
    if total > 136 || complete && total != 136 {
        return issue("sizes", "TILE_TOTAL", "wall_left");
    }
    if complete {
        ok("sizes")
    } else {
        unknown("sizes", "牌张记录不完整")
    }
}
fn check(p: &Position, name: &str) -> Value {
    match name {
        "copies" => counts(p).map(|_| ok(name)).unwrap_or_else(|err| err),
        "sizes" => sizes(p),
        "melds" => check_melds(p),
        "mapping" => match p.mapping() {
            None => unknown(name, "indicator"),
            Some(m) if p.lai != Some(m.lai) || p.pi.as_deref() != Some(m.pi.as_slice()) => {
                issue(name, "MAPPING_CONFLICT", "indicator")
            }
            _ => ok(name),
        },
        _ => unreachable!(),
    }
}
pub(crate) fn consistent(p: &Position) -> Result<[u8; 34]> {
    for k in ["mapping", "sizes", "melds"] {
        let result = check(p, k);
        if result["status"] == "invalid" {
            return Err(
                json!({"code":"POSITION_CONFLICT","message":"局面存在矛盾","details":result}),
            );
        }
    }
    counts(p)
        .map_err(|v| json!({"code":"POSITION_CONFLICT","message":"同种实牌超过四张","details":v}))
}

fn history(p: &Position, events: &[Value], name: &str) -> Result<Value> {
    let mut actor = p.actor;
    let mut pending = p.pending;
    let mut last = None;
    let mut missing = None;
    let mut n = match counts(p) {
        Ok(n) => n,
        Err(mut bad) => {
            bad["name"] = json!(name);
            return Ok(bad);
        }
    };
    let mut rob = p.phase == Some(Phase::Rob);
    let mut map = p.mapping();
    let mut groups = p.clone();
    let mut hand = p.hand.clone();
    let mut checked = false;
    let mut rain_done = BTreeSet::new();
    if let Some(s) = p.seat() {
        rain_done.extend(p.xia_yu_done.iter().map(|&target| (s, target)));
    }
    // 允许以后补救时，一个片段结束后才能确定是否仍然漏打。
    let mut missed = BTreeMap::new();
    let mut uncertain = BTreeMap::new();
    for (i, e) in events.iter().enumerate() {
        let path = format!("events[{i}]");
        let rev = e["rev"].as_u64().ok_or_else(|| invalid("事件缺少版本"))?;
        if name == "order" && last.is_some_and(|r| r > rev) {
            return Ok(issue(name, "REV_ORDER", &path));
        }
        last = Some(rev);
        let k = string(e, "type")?;
        if !matches!(
            k,
            "started"
                | "indicator"
                | "draw"
                | "discard"
                | "dan_gang"
                | "jia_gang_pending"
                | "meld"
                | "window_closed"
                | "withdraw_claim"
                | "settled"
                | "ended"
        ) {
            return Err(invalid("未知事件"));
        }
        if k == "withdraw_claim" && name == "claims" {
            // 六.4、十.7–9。只有明确记录的现场报牌才涉及裁判判罚。
            let seat: Seat = parse(&e["seat"])?;
            let reported: Action = parse(&e["reported"])?;
            let Some(src) = pending else {
                missing = Some(unknown(name, "缺少报牌对应的待决牌"));
                continue;
            };
            if src.from == seat {
                return Ok(issue(name, "CLAIM_SOURCE", &path));
            }
            if reported == Action::Hu && e["before_take"] != true {
                // 取回和牌张后才发现错误，须能从报和时的局面证实不能和。
                // 仅当片段从该待决牌开始时，才有完整的起点快照可用。
                if e["before_take"] == false && i == 0 && p.seat() == Some(seat) {
                    let kind = if rob {
                        Origin::QiangGang
                    } else {
                        Origin::DianPao
                    };
                    let result = analysis::run(
                        "analysis.hu",
                        &json!({
                            "position":p,"tile":src.tile,"source":{"type":kind,"from":src.from}
                        }),
                    )?;
                    if result["can_hu"] == false {
                        let mut report = issue(name, "FALSE_HU", &path);
                        report["details"] = json!({"penalty":600,"reasons":result["reasons"]});
                        return Ok(report);
                    }
                }
                missing = Some(unknown(name, "需确认是否已取回和牌张及报和时的牌局"));
                continue;
            }
            if e["before_play"] != true || e["within_window"] != true {
                missing = Some(unknown(name, "需要裁判核对改报时间和场况"));
                continue;
            }
            let code = match reported {
                Action::Chi { .. } => "EMPTY_CHI",
                Action::Peng => "EMPTY_PENG",
                Action::DianGang => "EMPTY_GANG",
                Action::Hu => "EMPTY_HU",
                _ => return Err(invalid("非舍牌响应")),
            };
            return Ok(issue(name, code, &path));
        }
        let mut add = vec![];
        if k == "indicator" {
            let t = parse(&e["indicator"])?;
            map = Some(tiles::Mapping::new(t));
            add.push(t)
        }
        if k == "started" {
            actor = Some(parse(&e["dealer"])?);
            if e.get("hand").is_some() {
                hand = Some(parse(&e["hand"])?);
                add.extend(hand.iter().flatten().copied())
            }
        }
        if k == "window_closed" && e["chosen"].is_null() {
            actor = pending
                .take()
                .map(|v| if rob { v.from } else { v.from.next() })
        }
        if matches!(
            k,
            "draw" | "discard" | "dan_gang" | "jia_gang_pending" | "meld"
        ) {
            let seat: Seat = parse(&e["seat"])?;
            let own = p.seat() == Some(seat);
            if k == "meld" {
                let m: Meld = parse(&e["meld"])?;
                if matches!(m.kind, Kind::Peng | Kind::Chi | Kind::DianGang) {
                    if name == "claims" {
                        checked = true;
                        if m.kind == Kind::Chi && m.from.is_some_and(|s| s.next() != seat) {
                            return Ok(issue(name, "NOT_NEXT_SEAT", &path));
                        }
                        if pending.is_none() && i == 0 {
                            missing = Some(unknown(name, "缺少前一张舍牌"))
                        } else if m.from.is_none() || m.take.is_none() {
                            missing = Some(unknown(name, "缺少牌组来源"))
                        } else if !pending.is_some_and(|v| {
                            Some(v.from) == m.from && Some(v.tile) == m.take && v.from != seat
                        }) {
                            return Ok(issue(name, "CLAIM_SOURCE", &path));
                        }
                    }
                    pending = None;
                    actor = Some(seat);
                }
                if m.kind == Kind::JiaGang {
                    pending = None;
                    actor = Some(seat)
                } else {
                    let mut tiles = m.tiles.clone();
                    if let Some(t) = m.take
                        && let Some(idx) = tiles.iter().position(|&x| x == t)
                    {
                        tiles.remove(idx);
                    }
                    if own && hand.is_some() {
                        for t in tiles {
                            remove(&mut hand, t)
                        }
                    } else {
                        add.extend(tiles)
                    }
                    groups.melds.entry(seat).or_default().push(m);
                    if name == "xia_yu"
                        && !p.legacy()
                        && groups.openings(seat) == 4
                        && rain(&groups, seat).is_none()
                    {
                        missed.retain(|&(_, target), _| target != seat);
                        uncertain.retain(|&(_, target), _| target != seat);
                    }
                }
            } else {
                if name == "order" {
                    checked = true;
                    if actor.is_some_and(|s| s != seat) {
                        return Ok(issue(name, "TURN_ORDER", &path));
                    }
                    if actor.is_none() {
                        missing = Some(unknown(name, "actor"))
                    }
                }
                if k == "draw" {
                    if let Some(v) = e.get("tile") {
                        let t = parse(v)?;
                        if !own {
                            return Err(invalid("不得在同视角历史中指定对手摸牌"));
                        }
                        add.push(t);
                        if let Some(h) = &mut hand {
                            h.push(t)
                        }
                    }
                    actor = Some(seat);
                    if e["source"] == "hai_di" {
                        actor = Some(seat.next())
                    }
                } else {
                    let t = parse(&e["tile"])?;
                    if own && hand.is_some() {
                        remove(&mut hand, t)
                    } else {
                        add.push(t)
                    }
                    let end = k == "discard" || k == "dan_gang" && e["replace"] == false;
                    if k != "dan_gang" {
                        rob = k == "jia_gang_pending";
                        pending = Some(Pending {
                            from: seat,
                            tile: t,
                        })
                    }
                    if end {
                        actor = Some(seat.next())
                    }
                    if name == "xia_yu" && end {
                        for target in seat.others() {
                            if let Some((from, suit)) = rain(&groups, target)
                                && seat != from
                                && !rain_done.contains(&(seat, target))
                                && let Some(m) = map
                            {
                                checked = true;
                                let key = (seat, target);
                                let mode = p.rules.xia_yu_duration;
                                let known = if own { hand.as_deref() } else { None };
                                let action = p.rules.rain_action(m, suit, t, known);
                                let partial = p.partial.iter().any(|k| k == "hand");
                                let action = if partial && action == RainAction::NoTile {
                                    RainAction::Unknown
                                } else {
                                    action
                                };
                                if mode.finished(action) {
                                    rain_done.insert(key);
                                }
                                match action {
                                    RainAction::Missed
                                        if p.legacy() && mode != RainDuration::EveryTurnRepair =>
                                    {
                                        return Ok(issue(name, "MISSED_RAIN", &path));
                                    }
                                    RainAction::Missed => {
                                        missed
                                            .entry(key)
                                            .or_insert_with(|| issue(name, "MISSED_RAIN", &path));
                                    }
                                    RainAction::Met if mode == RainDuration::EveryTurnRepair => {
                                        missed.remove(&key);
                                        uncertain.remove(&key);
                                    }
                                    RainAction::Unknown => {
                                        let ordinary =
                                            if p.rules.xia_yu_tiles == rules::RainTiles::Ordinary {
                                                "普通"
                                            } else {
                                                ""
                                            };
                                        uncertain.insert(key,json!({"name":name,"status":"unknown","code":"MISSING_HAND_AT_DISCARD","path":path,"missing":[format!("{seat:?} 当时是否持有可打的{ordinary}{}",["万子","饼子","条子"][suit as usize])]}));
                                    }
                                    _ => (),
                                }
                            }
                        }
                    }
                }
            }
        }
        if name == "counts" {
            for t in add {
                checked = true;
                n[t.index()] += 1;
                if n[t.index()] > 4 {
                    return Ok(issue(name, "TOO_MANY_COPIES", &path));
                }
            }
        }
    }
    Ok(missed
        .into_values()
        .next()
        .or_else(|| uncertain.into_values().next())
        .or(missing)
        .unwrap_or_else(|| {
            if checked {
                ok(name)
            } else {
                unknown(name, "缺少相关事件")
            }
        }))
}
fn remove(hand: &mut Option<Vec<Tile>>, t: Tile) {
    if let Some(h) = hand
        && let Some(i) = h.iter().position(|&x| x == t)
    {
        h.remove(i);
    }
}
pub(crate) fn validate(params: &Value, hist: bool) -> Result<Value> {
    let p = read_position(&params["position"])?;
    let names = if hist {
        fields(params, &["position", "events", "checks"])?;
        ["order", "claims", "counts", "xia_yu"]
    } else {
        fields(params, &["position", "checks"])?;
        ["copies", "sizes", "mapping", "melds"]
    };
    let list: Vec<String> = if let Some(v) = params.get("checks") {
        parse(v)?
    } else {
        names.iter().map(|s| s.to_string()).collect()
    };
    if list.is_empty() || list.iter().collect::<BTreeSet<_>>().len() != list.len() {
        return Err(invalid("检查项为空或重复"));
    }
    let mut results = vec![];
    for name in list {
        if !names.contains(&name.as_str()) {
            return Err(invalid("未知检查项"));
        }
        let r = if hist {
            history(
                &p,
                params["events"]
                    .as_array()
                    .ok_or_else(|| invalid("需要事件列表"))?,
                &name,
            )?
        } else {
            check(&p, &name)
        };
        results.push(r);
    }
    let status = if results.iter().any(|x| x["status"] == "invalid") {
        "invalid"
    } else if results.iter().any(|x| x["status"] == "unknown") {
        "unknown"
    } else {
        "valid"
    };
    Ok(json!({"status":status,"checks":results}))
}
