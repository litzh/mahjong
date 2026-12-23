use crate::{
    model::*,
    score::judge,
    shape,
    tiles::Tile,
    validation::{consistent, read_position},
    *,
};
use serde_json::json;
mod progress;

fn selected(v: &Value) -> Result<Vec<Tile>> {
    let Some(x) = v.get("tiles") else {
        return Ok(Tile::all().collect());
    };
    let ts: Vec<Tile> = parse(x)?;
    let mut unique = ts.clone();
    unique.sort();
    unique.dedup();
    if unique.is_empty() || ts.len() != unique.len() {
        return Err(invalid("候选牌不能为空或重复"));
    }
    Ok(unique)
}
fn sources(v: &Value, w: Seat) -> Result<Vec<Source>> {
    if let Some(x) = v.get("sources") {
        let list: Vec<Source> = parse(x)?;
        if list.is_empty() || list.iter().any(|s| !s.valid(w)) {
            return Err(invalid("来牌来源错误"));
        }
        return Ok(list);
    }
    let mut list = vec![Source {
        kind: Origin::ZiMo,
        from: None,
    }];
    list.extend(SEATS.into_iter().filter(|s| *s != w).map(|s| Source {
        kind: Origin::DianPao,
        from: Some(s),
    }));
    Ok(list)
}
fn by_source(
    p: &Position,
    s: Seat,
    tile: Tile,
    left: u8,
    shapes: &shape::Shapes,
    srcs: &[Source],
) -> Vec<Value> {
    srcs.iter()
        .map(|&src| {
            if left == 0 {
                score::Judgment::rejected(src, "NO_UNSEEN_COPIES").summary
            } else {
                judge(
                    p,
                    s,
                    tile,
                    src,
                    shapes,
                    p.guo_shui.as_ref().and_then(|state| state.at(tile)),
                    None,
                )
                .summary
            }
        })
        .collect()
}

fn waits(p: &Position, s: Seat, counts: &[u8; 34], args: &Value) -> Result<Vec<Value>> {
    let mut list = vec![];
    let srcs = sources(args, s)?;
    for tile in selected(args)? {
        let shapes = shape::solve(p, p.hand.as_ref().unwrap(), p.groups(s), Some(tile));
        if !shapes.formed && args.get("tiles").is_none() {
            continue;
        }
        let left = 4 - counts[tile.index()];
        let by_source = by_source(p, s, tile, left, &shapes, &srcs);
        list.push(json!({"tile":tile,"unseen":left,"shape":shapes.formed,"by_source":by_source}))
    }
    Ok(list)
}

fn discard_action(mapping: tiles::Mapping, tile: Tile) -> Action {
    if mapping.special(tile) {
        Action::DanGang {
            tile,
            replace: false,
        }
    } else {
        Action::Discard { tile }
    }
}

pub(crate) fn after_discard(p: &Position, s: Seat, act: &Action) -> Position {
    let mut after = p.clone();
    after.drawn = None;
    // 能在本人的摸打阶段舍牌，先前的过水必已解除。
    after.guo_shui = None;
    let tile = match *act {
        Action::Discard { tile } => {
            after.rivers.entry(s).or_default().push(tile);
            tile
        }
        Action::DanGang { tile, .. } => {
            // 新增一条已知单张杠，不能把未知的历史当作此前没有单张杠。
            let path = format!("singles.{s:?}");
            if !p.singles.contains_key(&s) && !after.partial.contains(&path) {
                after.partial.push(path);
            }
            after.singles.entry(s).or_default().push(tile);
            tile
        }
        _ => unreachable!(),
    };
    let h = after.hand.as_mut().unwrap();
    h.remove(h.iter().position(|&t| t == tile).unwrap());
    // 只在公开证据充分时，把候选舍牌导致的停和带入后续听张分析。
    if p.rules.tui_jin_stop_hu && !act.requires_replacement() {
        let map = p.mapping().unwrap();
        let held = h.iter().filter(|t| map.pi.contains(t)).count();
        if p.rules
            .review_retained_pi(map.pi.contains(&tile), p.wall_left.is_some_and(|n| n > 13))
            && score::known_push(&after, s, held)
        {
            after.tui_jin_missed = true;
        }
    }
    after
}

pub(crate) fn run(method: &str, args: &Value) -> Result<Value> {
    match method {
        "rules.defaults" => {
            fields(args, &[])?;
            return Ok(json!({"ruleset":RULESET,"rules":Rules::default()}));
        }
        "rules.tiles" => {
            fields(args, &["indicator"])?;
            let t = parse(&args["indicator"])?;
            return Ok(json!(tiles::Mapping::new(t)));
        }
        "validate.position" | "validate.history" => {
            return validation::validate(args, method == "validate.history");
        }
        "analysis.counts" => fields(args, &["position", "tiles"])?,
        "analysis.shanten" => fields(args, &["position", "sources", "distance_only"])?,
        "analysis.waits" => fields(args, &["position", "tiles", "sources"])?,
        "analysis.discards" => fields(args, &["position", "actions"])?,
        "analysis.hu" => fields(args, &["position", "tile", "source", "events"])?,
        _ => return Err(error("UNKNOWN_METHOD", "未知分析方法")),
    }
    let p = read_position(&args["position"])?;
    let n = consistent(&p)?;
    if method == "analysis.counts" {
        let mut output = json!({});
        for tile in selected(args)? {
            let k = n[tile.index()];
            output[tile.code()] = json!({"known":k,"unseen":4-k})
        }
        return Ok(json!({"counts":output}));
    }
    let s = p.seat().ok_or_else(|| invalid("需要本人视角"))?;
    let incoming = if method == "analysis.hu" {
        let source: Source = parse(&args["source"])?;
        if !source.valid(s) {
            return Err(invalid("来牌来源错误"));
        }
        Some((parse::<Tile>(&args["tile"])?, source))
    } else {
        None
    };
    let mut missing = vec![];
    if p.indicator.is_none() {
        missing.push("indicator".to_owned())
    }
    if p.hand.is_none() || p.partial.iter().any(|v| v == "hand") {
        missing.push("hand".to_owned())
    }
    if !p.complete("melds", s) || p.groups(s).iter().any(|m| m.tiles.is_empty()) {
        missing.push(format!("melds.{s:?}"))
    }
    if !missing.is_empty() {
        let mut x = json!({"missing":missing});
        if method == "analysis.hu" {
            x["can_hu"] = Value::Null
        }
        if method == "analysis.shanten" {
            x["shanten"] = Value::Null;
            x["special_shanten"] = Value::Null;
        }
        return Ok(x);
    }
    let mapping = p.mapping().unwrap();
    let total = p.hand.as_ref().unwrap().len() + p.groups(s).len() * 3;
    if method == "analysis.shanten" {
        return progress::run(&p, s, &n, args, total);
    }
    if let Some((tile, src)) = incoming {
        if let Some(pending) = p.pending {
            if tile != pending.tile
                || src.from != Some(pending.from)
                || ((src.kind == Origin::QiangGang) != (p.phase == Some(Phase::Rob)))
            {
                return Err(invalid("待决牌不符"));
            }
        } else if let Some(draw) = p.drawn {
            if draw.tile != tile || src.kind != draw.source.origin() {
                return Err(invalid("本次摸牌不符"));
            }
        } else if n[tile.index()] == 4 {
            return Ok(score::Judgment::rejected(src, "NO_UNSEEN_COPIES").full);
        }
        if total + usize::from(p.drawn.is_none()) != 14 {
            return Err(invalid("加入来牌后的组合张数应为 14"));
        }
        let shapes = shape::solve(
            &p,
            p.hand.as_ref().unwrap(),
            p.groups(s),
            p.drawn.is_none().then_some(tile),
        );
        let mut result = judge(
            &p,
            s,
            tile,
            src,
            &shapes,
            p.guo_shui.as_ref().and_then(|state| state.at(tile)),
            None,
        )
        .full;
        if let Some(events) = args.get("events") {
            // 事件截至当前局面。以片段起点为基准，不能在终点局面上重复累加。
            let checked = validation::validate(
                &json!({"position":{"ruleset":RULESET,"rules":p.rules.saved(),"replay_version":p.replay_version,"viewer":s},"events":events}),
                true,
            )?;
            if checked["checks"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["status"] == "invalid" && c["name"] != "xia_yu")
            {
                return Err(
                    json!({"code":"POSITION_CONFLICT","message":"历史事件存在矛盾","details":checked}),
                );
            }
            result["history_check"] = checked;
        }
        return Ok(result);
    }
    if method == "analysis.waits" {
        if total != 13 {
            return Err(invalid("听牌分析需要来牌前的手牌"));
        }
        return Ok(json!({"waits":waits(&p,s,&n,args)?}));
    }
    if total != 14 || p.phase.is_some_and(|ph| ph != Phase::Turn) || p.actor.is_some_and(|a| a != s)
    {
        return Err(invalid("舍牌分析需要本人摸打阶段"));
    }
    let mut hand = p.hand.clone().unwrap();
    hand.sort();
    hand.dedup();
    let candidates: Vec<_> = hand
        .into_iter()
        .map(|tile| discard_action(mapping, tile))
        .collect();
    let actions = if let Some(xs) = args.get("actions") {
        parse::<Vec<Action>>(xs)?
    } else {
        candidates.clone()
    };
    let mut options = vec![];
    for act in actions {
        if !candidates.contains(&act) {
            return Err(invalid("无效的舍牌候选动作"));
        }
        let after = after_discard(&p, s, &act);
        // 只移动实牌，不从已见牌中扣除舍牌。
        options.push(json!({"action":act,"waits":waits(&after,s,&n,args)?}))
    }
    Ok(json!({"options":options}))
}

pub(crate) fn hand_progress(
    p: &Position,
    s: Seat,
    solver: &mut shanten::Solver,
) -> shanten::Progress {
    let lai = p.mapping().unwrap().lai;
    let limit = 4 - p.single(s).iter().filter(|&&t| t == lai).count() as u8;
    solver.solve(shanten::count(p.hand.as_ref().unwrap()), limit)
}

// 同一张牌有多个可和来源时只计一次。未开口仍可处于牌型零向听。
pub(crate) fn wins(p: &Position, s: Seat, tile: Tile, replacement: bool) -> Option<bool> {
    if p.openings(s) == 0 {
        return Some(false);
    }
    let solved = shape::solve(p, p.hand.as_ref().unwrap(), p.groups(s), Some(tile));
    let can = |kind, from| {
        score::judge(
            p,
            s,
            tile,
            Source { kind, from },
            &solved,
            p.guo_shui.as_ref().and_then(|state| state.at(tile)),
            None,
        )
        .summary["can_hu"]
            .as_bool()
    };
    if replacement {
        return can(Origin::GangShangHua, None);
    }
    let mut result = can(Origin::ZiMo, None);
    for from in s.others() {
        if result == Some(true) {
            break;
        }
        match can(Origin::DianPao, Some(from)) {
            Some(false) => (),
            answer => result = answer,
        }
    }
    result
}

// 评测只采集已开口、等待来牌的本人视角。不让机器人记忆或估分改变统计口径。
pub(crate) fn live_wait(p: &Position, s: Seat) -> Result<Option<bool>> {
    let mut solver = shanten::Solver::new(p, s);
    let distance = hand_progress(p, s, &mut solver).ordinary;
    if distance.shanten != 0 {
        return Ok(Some(false));
    }
    let known = validation::counts(p)?;
    let mut answer = Some(false);
    for tile in Tile::all().filter(|t| distance.needs(*t) && known[t.index()] < 4) {
        match wins(p, s, tile, false) {
            Some(true) => return Ok(Some(true)),
            None => answer = None,
            Some(false) => (),
        }
    }
    Ok(answer)
}
