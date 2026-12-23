//! 编译进 case.run 的独立牌局。只构造前提、提交操作、采集观测值。
//! 与线上对局不共享状态，不根据用例编号或期望值决定运行结果。
use super::*;
use serde::Deserialize;
use tiles::RED;

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Setup {
    rules: Rules,
    indicator: Option<Tile>,
    dealer: Option<Seat>,
    actor: Option<Seat>,
    deal: bool,
    hands: Seats<Vec<Tile>>,
    melds: Seats<Vec<Meld>>,
    singles: Seats<Vec<Tile>>,
    head: Vec<Tile>,
    tail: Vec<Tile>,
    wall_left: Option<usize>,
    drawn: Option<Drawn>,
    previous_jin_ding: Option<Seat>,
}
fn reserve(pool: &mut Vec<Tile>, t: Tile) -> Result<()> {
    let i = pool
        .iter()
        .position(|&x| x == t)
        .ok_or_else(|| invalid(&format!("局面超过四张 {}", t.code())))?;
    pool.remove(i);
    Ok(())
}

#[cfg(test)]
pub(super) fn fixture(start: &Value) -> Game {
    setup(parse(start).unwrap()).unwrap()
}

fn setup(x: Setup) -> Result<Game> {
    let dealer = x.dealer.unwrap_or(Seat::A);
    let actor = x.actor.unwrap_or(dealer);
    let mut g = Game::create(
        &json!({"game_id":"fixture","ruleset":RULESET,"rules":x.rules,"dealer":dealer,"previous_jin_ding":x.previous_jin_ding,
        "setup":{"kind":"seeded","shuffle":tiles::SHUFFLE,"seed":"42"}}),
    )?;
    if x.deal {
        let mut initial = g.initial;
        if let Some(ind) = x.indicator {
            let wall = initial["wall"].as_array_mut().unwrap();
            let i = wall.iter().position(|t| t == &ind.code()).unwrap();
            wall.swap(i, 53);
        }
        return Game::start("fixture".into(), initial, REPLAY_VERSION);
    }
    let map = Mapping::new(x.indicator.ok_or_else(|| invalid("缺少指示牌"))?);
    g.actor = Some(actor);
    g.drawn = x.drawn;
    g.map = map;
    g.board.indicator = Some(map.indicator);
    g.board.pi = Some(map.pi.to_vec());
    g.board.lai = Some(map.lai);
    g.board.melds.extend(x.melds);
    g.board.singles.extend(x.singles);
    g.hands = per_seat(|_| vec![]);
    g.hands.extend(x.hands);
    g.events.clear();
    validation::consistent(&g.board)?;
    let mut pool = Vec::from_iter(Tile::all().flat_map(|t| [t; 4]));
    for &t in std::iter::once(&map.indicator)
        .chain(g.hands.values().flatten())
        .chain(g.board.melds.values().flatten().flat_map(|m| &m.tiles))
        .chain(g.board.singles.values().flatten())
        .chain(&x.head)
        .chain(&x.tail)
    {
        reserve(&mut pool, t)?
    }
    // 未指定的手牌仅用普通牌填满，尽量避免影响拟测的同牌张数。
    for (&s, h) in &mut g.hands {
        let len = 13 + usize::from(actor == s) - 3 * g.board.groups(s).len();
        if h.len() > len {
            return Err(invalid("手牌过多"));
        }
        while h.len() < len {
            let i = pool
                .iter()
                .rposition(|t| !map.special(*t) && !h.contains(t))
                .or_else(|| pool.iter().rposition(|t| !map.special(*t)))
                .ok_or_else(|| invalid("缺少普通牌"))?;
            h.push(pool.remove(i))
        }
        h.sort()
    }
    if g.drawn.is_some_and(|d| !g.hands[&actor].contains(&d.tile)) {
        return Err(invalid("摸牌必须在手中"));
    }
    if let Some(left) = x.wall_left {
        if left < 13
            || x.head.len() + x.tail.len() > left
            || left > x.head.len() + x.tail.len() + pool.len()
        {
            return Err(invalid("牌墙余数错误"));
        }
        let mut s = dealer;
        while pool.len() + x.head.len() + x.tail.len() > left {
            let i = pool
                .iter()
                .position(|t| !map.special(*t))
                .ok_or_else(|| invalid("指定余牌不足以容纳特殊牌"))?;
            g.board.rivers.get_mut(&s).unwrap().push(pool.remove(i));
            s = s.next();
        }
    }
    g.wall = x
        .head
        .into_iter()
        .chain(pool)
        .chain(x.tail.into_iter().rev())
        .collect();
    if !g.conserved() {
        return Err(invalid("牌张不守恒"));
    }
    Ok(g)
}

// 用开局记录清点牌张，避免把亮出的指示牌再计入可用皮子。
fn inventory(g: &Game) -> Result<Value> {
    let mut wall: Vec<Tile> = parse(&g.initial["wall"])?;
    let suits: [usize; 4] =
        std::array::from_fn(|i| wall.iter().filter(|t| t.suit() as usize == i).count());
    let total = wall.len();
    wall.remove(53);
    Ok(
        json!({"suits":suits,"total":total,"ordinary_pi":wall.iter().filter(|&&t|t!=RED&&g.map.pi.contains(&t)).count(),
        "red":wall.iter().filter(|&&t|t==RED).count(),"lai":wall.iter().filter(|&&t|t==g.map.lai).count(),
        "dealt":g.hands.values().map(Vec::len).sum::<usize>()}),
    )
}
fn observe(g: &Game) -> Value {
    let mut r = json!({"phase":g.phase,"actor":g.actor,"wall_left":g.wall.len(),"drawn":g.drawn,"indicator":g.board.indicator,
        "pi":g.board.pi,"lai":g.board.lai,"pending":g.board.pending,"sea":g.sea,"entries":g.entries.len(),"outcome":g.outcome,
        "missed":g.obligations.missed,"missed_count":g.obligations.missed.len(),
        "withheld":g.obligations.tui_jin,"missed_push":g.obligations.missed_push,"previous_jin_ding":g.board.previous_jin_ding});
    if let Some(e) = g.entries.last() {
        r["last_entry"] = e.clone()
    }
    for s in SEATS {
        let (pi, gang) = g.board.gang_counts(s);
        let held = g.hands[&s].iter().filter(|t| g.map.pi.contains(t)).count();
        let actions = g.legal(s);
        let mut state = json!({"opened":g.board.openings(s)>0,"open_meld_count":g.board.openings(s),
            "hand_size":g.hands[&s].len(),"melds":g.board.groups(s),"singles":g.board.single(s),
            "fan":score::fixed_fan(&g.board,s),"pi_count":pi,"gang_count":gang,
            "can_hu":actions.contains(&Action::Hu),"action_count":actions.len(),"guo_shui":g.guo_shui.get(&s),
            "push_fan":score::push_fan(&g.board,s),"push":score::push_obligation(&g.board,s,held)});
        if let Some((t, source)) = g.source()
            && source.valid(s)
            && (source.from.is_some() || g.actor == Some(s))
        {
            state["judgment"] = g.judgment(s, t, source, false).summary;
        }
        r[s.name()] = state;
    }
    r
}

pub(crate) fn run(params: &Value) -> Result<Value> {
    fields(params, &["start", "steps", "payments", "next_indicator"])?;
    let start: Setup = parse(&params["start"])?;
    let dealt = start.deal;
    let mut g = setup(start)?;
    let mut out = json!({"start":observe(&g),"trace":{}});
    if dealt {
        out["inventory"] = inventory(&g)?
    }
    let steps = params["steps"]
        .as_array()
        .ok_or_else(|| invalid("缺少行牌步骤"))?;
    for (i, cmd) in steps.iter().enumerate() {
        let before = g.hands.clone();
        let rev = g.rev;
        let mut args = json!({"game_id":g.id,"expect_rev":rev});
        let method = if let Some(responses) = cmd.get("responses") {
            fields(cmd, &["responses"])?;
            let mut actions: Seats<Value> = parse(responses)?;
            if let Some(src) = g.board.pending {
                for s in src.from.others() {
                    actions.entry(s).or_insert(json!({"type":"pass"}));
                }
            }
            args["responses"] = json!(actions);
            "game.resolve"
        } else {
            fields(cmd, &["seat", "action"])?;
            args["seat"] = cmd.get("seat").cloned().unwrap_or(json!(g.actor));
            args["action"] = cmd["action"].clone();
            "game.act"
        };
        let result = g.write(method, &args);
        if !g.conserved() {
            return Err(invalid("行牌后牌张不守恒"));
        }
        let mut step = observe(&g);
        step["unchanged"] = json!(per_seat(|s| g.hands[&s] == before[&s]));
        // 拒绝下家的响应后可能立即自动摸牌，分别检查原牌是否仍在和净张数。
        step["retained"] = json!(per_seat(|s| {
            let mut remaining = g.hands[&s].clone();
            before[&s]
                .iter()
                .all(|&t| reserve(&mut remaining, t).is_ok())
        }));
        step["rev"] = json!(g.rev);
        match result {
            Ok(reply) => {
                step["ok"] = json!(true);
                if method == "game.resolve" {
                    step["chosen"] = reply["chosen"].clone();
                    step["public_window"] = g
                        .visible_events(None, rev as i64)
                        .into_iter()
                        .find(|e| e["type"] == "window_closed")
                        .unwrap();
                    step["recorded_responses"] =
                        g.steps.last().unwrap()["params"]["responses"].clone();
                    step["rejected_count"] = json!(reply["rejected"].as_object().unwrap().len());
                    step["rejected"] = reply["rejected"].clone()
                }
            }
            Err(e) => {
                if rev != g.rev || before != g.hands {
                    return Err(invalid("失败的动作改变了牌局"));
                }
                step["ok"] = json!(false);
                step["error"] = e;
            }
        }
        out["trace"][(i + 1).to_string()] = step;
    }
    if let Some(raw) = params.get("payments") {
        // R14–R18 给的是三笔已结算金额。责任人取自实际和牌结果。
        let amounts: Seats<i32> = parse(raw)?;
        let entry = g.entries.last().ok_or_else(|| invalid("缺少结算"))?;
        let w: Seat = parse(&entry["seat"])?;
        if amounts.len() != 3 || amounts.contains_key(&w) {
            return Err(invalid("需要三家应付额"));
        }
        let mut liable = BTreeSet::new();
        for item in entry["liability"].as_array().unwrap() {
            liable.insert(parse(&item["seat"])?);
        }
        out["distribution"] = json!(score::distribute(w, &amounts, &liable));
    }
    if let Some(ind) = params.get("next_indicator") {
        let end = g.outcome.as_ref().ok_or_else(|| invalid("尚未结束"))?;
        let next = setup(Setup {
            rules: g.rules(),
            deal: true,
            dealer: Some(parse(&end["next_dealer"])?),
            previous_jin_ding: parse(&end["previous_jin_ding"])?,
            indicator: Some(parse(ind)?),
            ..Default::default()
        })?;
        out["next"] = observe(&next);
        out["next"]["mapping"] = json!(next.map);
    }
    Ok(out)
}
