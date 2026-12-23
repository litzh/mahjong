//! 对局适配器负责取视角，独立评估只验证输入的动作子集。两者都不提交动作。
use crate::{
    ai::{DecisionInput, Evaluation, Profile},
    game::Game,
    model::*,
    *,
};
use serde_json::json;

fn report(e: &Evaluation, scope: &str) -> Value {
    let mut out = json!(e);
    out["scope"] = json!(scope);
    out["status"] = json!("ok");
    out
}

pub(super) fn request(game: Option<&Game>, method: &str, args: &Value) -> Result<Value> {
    if !args["profile"].is_object() {
        return Err(invalid("profile 必须是策略配置对象"));
    }
    let profile: Profile = parse(&args["profile"])?;
    let wind = args
        .get("wind")
        .map(|value| {
            fields(value, &["rotations", "scores", "form"])?;
            if let Some(form) = value.get("form") {
                fields(form, &["hands", "logits", "logits_v8", "personal"])?;
                if let Some(personal) = form.get("personal") {
                    fields(personal, &["hands", "seats"])?;
                    if let Some(rows) = personal["seats"].as_array() {
                        for row in rows {
                            fields(row, &["chi", "peng", "discards", "outer", "jiang"])?;
                        }
                    }
                }
            }
            if let Some(scores) = value["scores"].as_object() {
                for score in scores.values() {
                    fields(score, &["num", "den"])?;
                }
            }
            parse::<ai::WindContext>(value)
        })
        .transpose()?;
    let seed = string(args, "bot_seed")?;
    let reference = method == "arena.decide";
    let decide = method == "ai.decide" || reference;
    if !decide {
        tiles::validate_seed(seed)?;
        if args.get("position").is_some() {
            return independent(args, profile, wind);
        }
        fields(
            args,
            &[
                "game_id",
                "expect_rev",
                "seat",
                "profile",
                "bot_seed",
                "wind",
            ],
        )?;
    } else {
        let mut allowed = vec![
            "game_id",
            "expect_rev",
            "seat",
            "profile",
            "bot_seed",
            "explain",
            "wind",
        ];
        if reference {
            allowed.push("opponents");
        }
        fields(args, &allowed)?;
    }
    let id = string(args, "game_id")?;
    let g = game
        .filter(|g| g.id == id)
        .ok_or_else(|| error("GAME_NOT_FOUND", "没有找到该副牌"))?;
    g.check_rev(args)?;
    let seat: Seat = parse(&args["seat"])?;
    let evaluation = if reference {
        arena::reference_evaluation(g, seat, profile, seed, wind, parse(&args["opponents"])?)?
    } else {
        g.evaluate(seat, profile, seed, wind)?
    };
    if !decide {
        return Ok(report(&evaluation, "all"));
    }
    let explain = args
        .get("explain")
        .map(parse::<bool>)
        .transpose()?
        .unwrap_or(false);
    let mut result = json!({"rev":g.rev,"seat":seat,"action":evaluation.select(seed)?});
    if explain {
        result["evaluation"] = report(&evaluation, "all");
    }
    Ok(result)
}

fn read_actions(values: &Value) -> Result<Vec<Action>> {
    let mut actions = vec![];
    for value in values
        .as_array()
        .ok_or_else(|| invalid("需要候选动作数组"))?
    {
        let action = game::action(value)?;
        if actions.contains(&action) {
            return Err(invalid("候选动作重复"));
        }
        actions.push(action);
    }
    if actions.is_empty() {
        return Err(invalid("需要至少一个候选动作"));
    }
    Ok(actions)
}

pub(super) fn simulate(game: Option<&Game>, args: &Value) -> Result<Value> {
    let mut config = args.as_object().unwrap().clone();
    let view = if let Some(position) = config.remove("position") {
        if ["game_id", "seat", "expect_rev"]
            .iter()
            .any(|k| config.contains_key(*k))
        {
            return Err(invalid("独立局面和对局参数不能混用"));
        }
        validation::read_position(&position)?
    } else {
        let id = string(args, "game_id")?;
        let g = game
            .filter(|g| g.id == id)
            .ok_or_else(|| error("GAME_NOT_FOUND", "没有找到该副牌"))?;
        g.check_rev(args)?;
        for key in ["game_id", "seat", "expect_rev"] {
            config.remove(key);
        }
        g.position(Some(parse(&args["seat"])?))
    };
    let actions = config
        .remove("actions")
        .as_ref()
        .map(read_actions)
        .transpose()?;
    if config.get("profile").is_some_and(|v| !v.is_object())
        || config.get("opponents").is_some_and(|v| {
            !v.as_array()
                .is_some_and(|a| a.len() == 3 && a.iter().all(Value::is_object))
        })
    {
        return Err(invalid(
            "模拟策略须为 profile 对象或由三个对象组成的 opponents 数组",
        ));
    }
    ai::simulation::run(view, actions, parse(&Value::Object(config))?)
}

fn independent(args: &Value, profile: Profile, wind: Option<ai::WindContext>) -> Result<Value> {
    fields(
        args,
        &[
            "position", "actions", "profile", "bot_seed", "rev", "events", "wind",
        ],
    )?;
    let rev = args.get("rev").map(parse::<u64>).transpose()?.unwrap_or(0);
    let p = validation::read_position(&args["position"])?;
    let seat = p.seat().ok_or_else(|| invalid("需要本人视角"))?;
    validation::consistent(&p)?;
    if seat
        .others()
        .iter()
        .any(|&s| p.groups(s).iter().any(|m| !m.open() && !m.tiles.is_empty()))
    {
        return Err(invalid("不得提供他家暗杠牌面"));
    }
    if let Some(events) = args.get("events") {
        check_events(&p, seat, events, args.get("rev").map(|_| rev))?;
    }
    let actions = read_actions(&args["actions"])?;
    let missing = check_candidates(&p, seat, &actions, profile)?;
    if !missing.is_empty() {
        return Ok(
            json!({"seat":seat,"rev":rev,"profile":profile,"scope":"subset",
            "status":"unknown","missing":missing,"candidates":[]}),
        );
    }
    let evaluation = profile.evaluate_with_wind(
        &DecisionInput {
            seat,
            rev,
            position: &p,
            legal_actions: &actions,
        },
        string(args, "bot_seed")?,
        wind,
    )?;
    Ok(report(&evaluation, "subset"))
}

// 事件以当前局面为终点。当前策略只使用局面，不将外部输入的历史透传给策略。
fn check_events(p: &Position, seat: Seat, events: &Value, rev: Option<u64>) -> Result<()> {
    for e in events.as_array().ok_or_else(|| invalid("需要事件列表"))? {
        if e.get("private").is_some()
            || e.get("hands").is_some()
            || e.get("responses").is_some()
            || e["type"] == "ended"
            || (e["seat"] != seat.name()
                && e["meld"]["type"] == "an_gang"
                && e["meld"].get("tiles").is_some())
            || rev.is_some_and(|limit| e["rev"].as_u64().is_some_and(|v| v > limit))
        {
            return Err(invalid("只能提供截至当前版本的本人可见事件"));
        }
    }
    let result = validation::validate(
        &json!({
            "position":{"ruleset":RULESET,"rules":p.rules.saved(),"replay_version":p.replay_version,"viewer":seat},
            "events":events,"checks":["order","claims","counts"]
        }),
        true,
    )?;
    if result["status"] == "invalid" {
        return Err(error("POSITION_CONFLICT", "可见历史存在矛盾"));
    }
    Ok(())
}

fn check_candidates(
    p: &Position,
    s: Seat,
    actions: &[Action],
    profile: Profile,
) -> Result<Vec<String>> {
    let mut missing = vec![];
    let phase = validation::decision_phase(p, s, &mut missing)?;
    let response = matches!(phase, Phase::Claim | Phase::Rob);
    if p.mapping().is_none() {
        missing.push("indicator".into());
    }
    if p.hand.is_none() || p.partial.iter().any(|k| k == "hand") {
        missing.push("hand".into());
    }
    if !p.complete("melds", s) || p.groups(s).iter().any(|m| m.tiles.is_empty()) {
        missing.push(format!("melds.{s:?}"));
    }
    if !missing.is_empty() {
        return Ok(missing);
    }
    let hand = p.hand.as_ref().unwrap();
    if hand.len() + 3 * p.groups(s).len() != if response { 13 } else { 14 } {
        return Err(invalid("手牌张数与阶段不符"));
    }
    // 缺少墙余时仅允许对不依赖补牌的候选给出确定结论。
    if actions.iter().any(Action::requires_replacement) && p.wall_left.is_none() {
        missing.push("wall_left".into());
    }
    let hu = actions.contains(&Action::Hu);
    if hu {
        if let Some((tile, src)) = Source::current(phase, p.drawn, p.pending) {
            check_hu(p, s, tile, src, &mut missing)?;
        } else if p.openings(s) == 0 {
            return Err(invalid("未开口不能和牌"));
        } else {
            missing.push("drawn".into());
        }
    }
    let legal = game::legal_actions(p, s, hand, phase, p.wall_left.is_none_or(|n| n > 13), hu);
    if actions.iter().any(|a| !legal.contains(a)) {
        return Err(invalid("候选动作在当前局面不合法"));
    }
    profile.check_evidence(p, s, actions, &mut missing)?;
    missing.sort();
    missing.dedup();
    Ok(missing)
}

fn check_hu(
    p: &Position,
    s: Seat,
    tile: tiles::Tile,
    src: Source,
    missing: &mut Vec<String>,
) -> Result<()> {
    let shapes = shape::solve(
        p,
        p.hand.as_ref().unwrap(),
        p.groups(s),
        src.from.map(|_| tile),
    );
    let result = score::judge(
        p,
        s,
        tile,
        src,
        &shapes,
        p.guo_shui.as_ref().and_then(|state| state.at(tile)),
        None,
    )
    .summary;
    if result["can_hu"] == false {
        return Err(invalid("当前不能和牌"));
    }
    if result["can_hu"].is_null() {
        missing.extend(parse::<Vec<String>>(&result["missing"])?);
    }
    Ok(())
}
