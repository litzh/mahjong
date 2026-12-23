use serde_json::{Value, json};
use wuhan_mahjong::{Engine, RULESET, tiles};

fn query(e: &mut Engine, method: &str, params: Value) -> Value {
    e.request(json!({"v":1,"id":method,"method":method,"params":params}))
}
fn call(e: &mut Engine, method: &str, params: Value) -> Value {
    let r = query(e, method, params);
    assert!(r["result"].is_object(), "{r}");
    r["result"].clone()
}
fn create(e: &mut Engine, setup: Value) {
    call(
        e,
        "game.create",
        json!({"game_id":"g","dealer":"A","ruleset":RULESET,"setup":setup}),
    );
}
fn start() -> Engine {
    let mut e = Engine::play();
    create(
        &mut e,
        json!({"kind":"seeded","seed":"42","shuffle":tiles::SHUFFLE}),
    );
    e
}
fn ask(s: &str, level: u8, rev: u64) -> Value {
    json!({"game_id":"g","expect_rev":rev,"seat":s,"bot_seed":"17","profile":{"level":level}})
}
fn first(e: &mut Engine) {
    call(
        e,
        "game.act",
        json!({"game_id":"g","seat":"A","expect_rev":0,
          "action":{"type":"discard","tile":"4w"}}),
    );
}

#[test]
fn evaluation_and_decision_share_a_read_only_distribution() {
    let mut e = start();
    let mut req = ask("A", 1, 0);
    let pick = call(&mut e, "ai.decide", req.clone());
    let eval = call(&mut e, "ai.evaluate", req.clone());
    assert_eq!(eval["scope"], "all");
    assert_eq!(
        eval["profile"],
        json!({"level":1,"style":"balanced","strategy":"basic","version":1})
    );
    assert!(pick.get("evaluation").is_none());
    assert_eq!(
        pick["action"],
        json!({"type":"dan_gang","tile":"6z","replace":true})
    );
    let list = eval["candidates"].as_array().unwrap();
    let legal = call(&mut e, "game.view", json!({"game_id":"g","viewer":"A"}));
    assert_eq!(list.len(), legal["legal_actions"].as_array().unwrap().len());
    for (i, c) in list.iter().enumerate() {
        assert_eq!(c["action"], legal["legal_actions"][i]);
        assert_eq!(
            c["probability"],
            if c["action"] == pick["action"] {
                1.0
            } else {
                0.0
            }
        );
        assert!(c["score"].is_null());
        assert!(!c["reasons"].as_array().unwrap().is_empty());
    }
    req["explain"] = json!(true);
    let again = e.request(json!({"v":1,"id":"different","method":"ai.decide","params":req}));
    assert_eq!(again["result"]["action"], pick["action"]);
    assert_eq!(again["result"]["evaluation"], eval);
    assert_eq!(
        call(&mut e, "ai.decide", ask("B", 0, 0))["action"],
        Value::Null
    );
    assert_eq!(
        call(&mut e, "ai.evaluate", ask("B", 1, 0))["candidates"],
        json!([])
    );
    first(&mut e);
    assert_eq!(
        query(&mut e, "ai.decide", req)["error"]["code"],
        "STALE_REV"
    );
    let mut b = ask("B", 0, 1);
    let eval = call(&mut e, "ai.evaluate", b.clone());
    assert_eq!(eval["candidates"].as_array().unwrap().len(), 2);
    for c in eval["candidates"].as_array().unwrap() {
        assert_eq!(c["probability"], 0.5);
        assert_eq!(c["reasons"], json!(["UNIFORM"]));
    }
    let pass = json!({"type":"pass"});
    assert_eq!(call(&mut e, "ai.decide", b.clone())["action"], pass);
    b.as_object_mut().unwrap().remove("profile");
    assert_eq!(call(&mut e, "game.random_action", b)["action"], pass);
    for seat in ["D", "C"] {
        assert_eq!(call(&mut e, "ai.decide", ask(seat, 1, 1))["action"], pass);
    }
    assert_eq!(
        call(&mut e, "game.view", json!({"game_id":"g","viewer":"B"}))["rev"],
        1
    );
}

#[test]
fn hidden_hands_future_draws_and_unsubmitted_choices_are_isolated() {
    let (dice, mut wall) = tiles::seeded("42").unwrap();
    let mut before = Engine::study();
    create(&mut before, json!({"kind":"wall","wall":wall,"dice":dice}));
    // B 的视角不变，交换 A/C 的起手牌、D 的手牌和墙头、墙尾。
    wall.swap(0, 8);
    wall.swap(12, 54);
    wall.swap(55, 135);
    let mut after = Engine::study();
    create(&mut after, json!({"kind":"wall","wall":wall,"dice":dice}));
    for e in [&mut before, &mut after] {
        first(e);
    }
    let mut other = ask("C", 1, 1);
    other["explain"] = json!(true);
    call(&mut after, "ai.decide", other);
    for level in [0, 1, 2, 3] {
        let mut req = ask("B", level, 1);
        req["explain"] = json!(true);
        let left = call(&mut before, "ai.decide", req.clone());
        let right = call(&mut after, "ai.decide", req);
        assert_eq!(left, right);
    }
    for e in [&mut before, &mut after] {
        let steps = call(e, "replay.export", json!({"game_id":"g","viewer":"full"}));
        assert_eq!(steps["record"]["steps"].as_array().unwrap().len(), 1);
        assert!(steps.to_string().find("evaluation").is_none());
    }
}

#[test]
fn independent_subset_uses_the_same_rules_and_rejects_hidden_input() {
    let mut e = start();
    first(&mut e);
    let b = call(&mut e, "game.view", json!({"game_id":"g","viewer":"B"}));
    let events = call(
        &mut e,
        "game.events",
        json!({"game_id":"g","viewer":"B","after_rev":-1}),
    );
    let mut req = json!({"position":b["position"],"actions":b["legal_actions"],"events":events["events"],
        "rev":1,"profile":{"level":1},"bot_seed":"42"});
    let mut study = Engine::study();
    let subset = call(&mut study, "ai.evaluate", req.clone());
    assert_eq!(subset["scope"], "subset");
    assert_eq!(
        subset["candidates"],
        call(&mut e, "ai.evaluate", ask("B", 1, 1))["candidates"]
    );
    assert!(subset.get("action").is_none());
    req["actions"] = json!([{"type":"chi","use":["3w","5w"]}]);
    assert_eq!(
        call(&mut study, "ai.evaluate", req.clone())["candidates"][0]["probability"],
        1.0
    );
    for patch in [
        json!({"actions":[{"type":"peng"}]}),
        json!({"actions":[{"type":"chi","use":["2w","3w"]}]}),
        json!({"actions":[{"type":"hu"}]}),
        json!({"actions":[{"type":"pass","tile":"4w"}]}),
        json!({"actions":[{"type":"pass"},{"type":"pass"}]}),
        json!({"actions":[]}),
        json!({"game_id":"g"}),
        json!({"events":[{"rev":2,"type":"discard","seat":"C","tile":"4w"}]}),
        json!({"events":[{"rev":1,"type":"draw","seat":"C","tile":"4w"}]}),
        json!({"events":[{"rev":1,"type":"window_closed","responses":{"C":{"type":"pass"}}}]}),
    ] {
        let mut bad = req.clone();
        bad.as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert_eq!(
            query(&mut study, "ai.evaluate", bad)["error"]["code"],
            "INVALID_PARAMS",
            "{patch}"
        );
    }
    assert_eq!(
        query(&mut study, "ai.decide", req.clone())["error"]["code"],
        "INVALID_PARAMS"
    );
    req["position"].as_object_mut().unwrap().remove("hand");
    let unknown = call(&mut study, "ai.evaluate", req);
    assert_eq!(unknown["status"], "unknown");
    assert_eq!(unknown["missing"], json!(["hand"]));
    assert_eq!(unknown["candidates"], json!([]));
}

#[test]
fn invalid_configuration_never_falls_back() {
    let mut e = start();
    for profile in [
        json!([1]),
        json!({"level":1,"strategy":null}),
        json!({"level":6}),
        json!({"level":5,"version":3}),
        json!({"level":2,"style":"defensive"}),
        json!({"level":3,"style":"reckless"}),
        json!({"level":5,"strategy":"monte_carlo"}),
        json!({"level":4,"strategy":"heuristic"}),
        json!({"level":3,"strategy":"basic"}),
        json!({"level":1,"strategy":"uniform"}),
        json!({"level":0,"style":"fast"}),
        json!({"level":1,"version":2}),
        json!({"level":0,"overrides":{}}),
        json!({}),
    ] {
        let mut args = ask("A", 1, 0);
        args["profile"] = profile;
        for method in ["ai.evaluate", "ai.decide"] {
            assert_eq!(
                query(&mut e, method, args.clone())["error"]["code"],
                "INVALID_PARAMS"
            );
        }
    }
    for method in ["ai.evaluate", "ai.decide"] {
        let mut args = ask("B", 1, 0);
        args["bot_seed"] = json!("00");
        assert_eq!(
            query(&mut e, method, args)["error"]["code"],
            "INVALID_PARAMS"
        );
    }
}

#[test]
fn a_full_round_agrees_with_random_action_and_standalone_evaluation() {
    let mut e = start();
    let mut state = json!({"rev":0,"actor":"A"});
    for rev in 0..300 {
        if state["phase"] == "ended" {
            assert!(call(&mut e, "ai.decide", ask("C", 1, rev))["action"].is_null());
            return;
        }
        let mut choose = |seat: &str| {
            let view = call(&mut e, "game.view", json!({"game_id":"g","viewer":seat}));
            let legal = &view["legal_actions"];
            let mut level0 = ask(seat, 0, rev);
            let uniform = call(&mut e, "ai.decide", level0.clone());
            level0.as_object_mut().unwrap().remove("profile");
            assert_eq!(
                uniform["action"],
                call(&mut e, "game.random_action", level0)["action"]
            );
            let mut level1 = ask(seat, 1, rev);
            level1["explain"] = json!(true);
            let basic = call(&mut e, "ai.decide", level1);
            let subset = call(
                &mut e,
                "ai.evaluate",
                json!({"position":view["position"],"actions":legal,
                "profile":{"level":1},"bot_seed":"17","rev":rev}),
            );
            assert_eq!(
                subset["candidates"], basic["evaluation"]["candidates"],
                "{rev} {seat}"
            );
            let sum: f64 = subset["candidates"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c["probability"].as_f64().unwrap())
                .sum();
            assert!((sum - 1.).abs() < 1e-12);
            assert!(legal.as_array().unwrap().contains(&basic["action"]));
            if legal.as_array().unwrap().iter().any(|a| a["type"] == "hu") {
                assert_eq!(basic["action"]["type"], "hu");
            }
            if seat == "A" {
                uniform["action"].clone()
            } else {
                basic["action"].clone()
            }
        };
        let (method, mut params) = if let Some(actor) = state["actor"].as_str() {
            ("game.act", json!({"seat":actor,"action":choose(actor)}))
        } else {
            let mut responses = json!({});
            for s in ["A", "B", "C", "D"] {
                if state["pending"]["from"] != s {
                    responses[s] = choose(s);
                }
            }
            ("game.resolve", json!({"responses":responses}))
        };
        params["game_id"] = json!("g");
        params["expect_rev"] = json!(rev);
        let r =
            e.request(json!({"id":format!("step-{rev}"),"v":1,"method":method,"params":params}));
        assert_eq!(r["result"]["rev"], rev + 1, "{r}");
        state = r["result"].clone();
    }
    panic!("未能在 300 步内结束");
}

#[test]
fn independent_checks_replacement_limits_and_hu_qualification() {
    let mut e = Engine::study();
    let mut q = json!({"bot_seed":"17","profile":{"level":1},
        "position":{"ruleset":RULESET,"viewer":"A","phase":"turn","actor":"A","dealer":"B","indicator":"4b",
        "hand":["4w","5w","6w","7t","8t","9t","2t","3t","8w","8w","5z"],
        "melds":{"A":[{"type":"chi","tiles":["1w","2w","3w"],"from":"D","take":"1w"}],"B":[],"C":[],"D":[]},
        "singles":{"A":[],"B":[],"C":[],"D":[]}},
        "actions":[{"type":"dan_gang","tile":"5z","replace":true},{"type":"discard","tile":"8w"}]});
    assert_eq!(
        call(&mut e, "ai.evaluate", q.clone())["missing"],
        json!(["wall_left"])
    );
    q["position"]["wall_left"] = json!(13);
    assert_eq!(
        query(&mut e, "ai.evaluate", q.clone())["error"]["code"],
        "INVALID_PARAMS"
    );
    q["actions"][0]["replace"] = json!(false);
    assert_eq!(
        call(&mut e, "ai.evaluate", q.clone())["candidates"][0]["probability"],
        1.0
    );
    q["position"]["hand"][10] = json!("4t");
    q["position"]["phase"] = json!("hai_di");
    q["position"]["drawn"] = json!({"tile":"4t","source":"hai_di"});
    q["actions"] = json!([{"type":"hu"},{"type":"pass"}]);
    let result = call(&mut e, "ai.evaluate", q.clone());
    assert_eq!(result["candidates"][0]["reasons"], json!(["WIN"]));
    assert_eq!(result["candidates"][1]["probability"], 0.0);
    q["position"]["phase"] = json!("turn");
    q["position"]["drawn"]["source"] = json!("replacement");
    q["position"]["rules"] = json!({"gang_shang_hua_zi_mo":false});
    q["actions"][1] = json!({"type":"discard","tile":"4t"});
    assert_eq!(
        query(&mut e, "ai.evaluate", q)["error"]["code"],
        "INVALID_PARAMS"
    );
}
