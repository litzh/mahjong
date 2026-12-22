use serde_json::{Value, json};
use wuhan_mahjong::{Engine, ai::Profile};

fn fixture(id: &str) -> Value {
    include_str!("../cases/shanten.jsonl")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|row| row["id"] == id)
        .unwrap()["params"]["position"]
        .clone()
}
fn evaluate(p: &Value, actions: Value, perception: Value) -> Value {
    let mut profile = json!({"level":2});
    if !perception.is_null() {
        profile["perception"] = perception;
    }
    let r = Engine::study().request(json!({"v":1,"id":"p","method":"ai.evaluate",
        "params":{"position":p,"actions":actions,"profile":profile,"bot_seed":"17"}}));
    assert_eq!(r["result"]["status"], "ok", "{r}");
    r["result"].clone()
}
fn discards(p: &Value, perception: Value) -> Value {
    evaluate(
        p,
        json!([{"type":"discard","tile":"3z"},{"type":"discard","tile":"2w"}]),
        perception,
    )
}

#[test]
fn anonymous_pool_keeps_duplicates_without_double_counting_or_origin() {
    let mut p = fixture("XP01");
    p["rivers"]["D"] = json!(["2w", "9t", "2w", "2w"]);
    let full = discards(&p, Value::Null);
    assert_eq!(full, discards(&p, json!({"level":4})));
    assert!(full.get("observation").is_none());
    let one = discards(&p, json!({"discard_owner_memory":1}));
    assert_eq!(one["candidates"], full["candidates"]);
    assert_eq!(one["observation"]["rivers"]["D"]["recent"], json!(["2w"]));
    assert_eq!(one["observation"]["anonymous"], json!(["2w", "2w", "9t"]));

    let none = json!({"discard_owner_memory":0});
    let public = discards(&p, none.clone());
    assert_eq!(public["candidates"], full["candidates"]);
    assert_eq!(
        public["observation"]["anonymous"],
        json!(["2w", "2w", "2w", "9t"])
    );
    p["rivers"]["D"] = json!(["9t"]);
    p["rivers"]["B"] = json!(["2w", "2w"]);
    p["rivers"]["C"] = json!(["2w"]);
    assert_eq!(public, discards(&p, none));
}

#[test]
fn weaker_counting_changes_the_same_strategys_choice() {
    let mut p = fixture("XP01");
    p["rivers"]["D"] = json!(["2w", "2w", "2w"]);
    let rows = |level| discards(&p, json!({"level":level}))["candidates"].clone();
    assert_eq!(rows(0)[0]["facts"]["unseen_total"], 18);
    assert_eq!(rows(0)[0]["probability"], 1.);
    assert_eq!(rows(1)[0]["facts"]["unseen_total"], 17);
    assert_eq!(rows(4)[0]["facts"]["unseen_total"], 15);
    assert_eq!(rows(4)[0]["probability"], 0.5);
    p["rivers"]["D"] = json!(["2w", "2w", "2w", "6z", "8w", "9w"]);
    let approx = discards(&p, json!({"level":2}));
    assert_eq!(approx["observation"]["anonymous"], json!(["2w"]));
    assert_eq!(
        approx["observation"]["rivers"]["D"]["recent"],
        json!(["6z", "8w", "9w"])
    );
    assert_eq!(approx["candidates"][0]["facts"]["unseen_total"], 17);
}

#[test]
fn order_and_open_meld_source_are_independent_of_ownership() {
    let mut p = fixture("XP01");
    p["rivers"]["C"] = json!(["7w", "9t", "2w", "6z", "4z"]);
    let config = json!({"discard_owner_memory":4,"discard_order_memory":2,"meld_source_memory":1});
    let r = discards(&p, config.clone());
    let seen = &r["observation"];
    assert_eq!(seen["rivers"]["C"]["unordered"], json!(["2w", "9t"]));
    assert_eq!(seen["rivers"]["C"]["recent"], json!(["6z", "4z"]));
    assert_eq!(seen["anonymous"], json!(["7w"]));
    assert_eq!(seen["meld_sources"]["A"], json!([null, null, "D"]));
    p["rivers"]["C"] = json!(["7w", "2w", "9t", "6z", "4z"]);
    p["melds"]["A"][1]["from"] = json!("B");
    assert_eq!(r, discards(&p, config));
}

#[test]
fn wall_precision_does_not_leak_through_replacement_or_change_legal_actions() {
    let mut p = fixture("XP07");
    let choices = json!([{"type":"dan_gang","tile":"5z","replace":true},{"type":"dan_gang","tile":"5z","replace":false}]);
    let run = |p: &Value, m| evaluate(p, choices.clone(), json!({"level":m}));
    p["wall_left"] = json!(37);
    let expected = run(&p, 2);
    assert_eq!(
        expected["observation"]["wall"],
        json!({"mode":"bucket","min":30,"max":39})
    );
    assert_eq!(
        run(&p, 3)["observation"]["wall"],
        json!({"mode":"bucket","min":35,"max":39})
    );
    assert_eq!(
        run(&p, 1)["observation"]["wall"],
        json!({"mode":"stage","stage":"middle"})
    );
    assert_eq!(run(&p, 0)["observation"]["wall"], json!({"mode":"unknown"}));
    for m in 0..=4 {
        let r = run(&p, m);
        let c = &r["candidates"][0];
        assert_eq!(c["action"], choices[0]);
        assert_eq!(c["facts"]["replacement"]["winning"], 12);
        assert_eq!(
            c["facts"]["replacement"]["wall_after"],
            if m == 4 { json!(36) } else { Value::Null }
        );
    }
    p["wall_left"] = json!(31);
    assert_eq!(run(&p, 2), expected);
}

#[test]
fn the_pending_discard_survives_even_when_all_previous_discards_are_forgotten() {
    let mut p = fixture("XP02");
    p["phase"] = json!("claim");
    p["pending"] = json!({"from":"D","tile":"7w"});
    p["wall_left"] = json!(14);
    p["hand"][0] = json!("5z");
    let actions = json!([{"type":"pass"},{"type":"chi","use":["5w","6w"]}]);
    let masked = json!({"level":0});
    let r = evaluate(&p, actions.clone(), masked.clone());
    let f = &r["candidates"][1]["facts"];
    assert_eq!(
        f["follow_up"],
        json!({"type":"dan_gang","tile":"5z","replace":true})
    );
    assert_eq!(f["replacement"]["pool"], 121);
    assert_eq!(f["replacement"]["wall_after"], Value::Null);
    p["wall_left"] = json!(13);
    assert!(evaluate(&p, actions, masked)["candidates"][1]["facts"]["replacement"].is_null());
}

#[test]
fn rejects_invalid_profiles_and_mixed_presets() {
    for perception in [
        json!(null),
        json!([]),
        json!({"level":5}),
        json!({"level":1,"discard_count":"exact"}),
        json!({"discard_owner_memory":-1}),
        json!({"discard_order_memory":true}),
        json!({"discard_count":"some"}),
        json!({"meld_source_memory":3.4}),
        json!({"wall":{"mode":"bucket","size":0}}),
        json!({"wall":{"mode":"bucket","size":1}}),
        json!({"wall":{"mode":"bucket","size":83}}),
        json!({"wall":{"mode":"exact","size":10}}),
        json!({"wall":{"mode":"invalid"}}),
        json!({"other":0}),
    ] {
        assert!(
            serde_json::from_value::<Profile>(json!({"level":2,"perception":perception})).is_err(),
            "{perception}"
        );
    }
}

#[test]
fn all_strategies_get_the_same_filtered_view_and_only_use_legal_actions() {
    let mut engine = Engine::play();
    let mut call = |method: &str, params: Value| {
        let reply = engine.request(json!({"v":1,"id":method,"method":method,"params":params}));
        assert!(reply["result"].is_object(), "{reply}");
        reply["result"].clone()
    };
    let setup: Value =
        serde_json::from_str(include_str!("../examples/ai.jsonl").lines().next().unwrap()).unwrap();
    call("game.create", setup["params"].clone());
    let id = &setup["params"]["game_id"];
    call(
        "game.act",
        json!({"game_id":id,"expect_rev":0,"seat":"A","action":{"type":"discard","tile":"4w"}}),
    );
    let original = call("game.view", json!({"game_id":id,"viewer":"B"}));
    let actions = &original["legal_actions"];
    for m in 0..=4 {
        let mut previous = None;
        for level in 0..=3 {
            let profile = json!({"level":level,"perception":{"level":m}});
            let req = json!({"game_id":id,"expect_rev":1,"seat":"B","profile":profile,"bot_seed":"17","explain":true});
            let choice = call("ai.decide", req.clone());
            assert!(actions.as_array().unwrap().contains(&choice["action"]));
            let evaluation = &choice["evaluation"];
            if let Some(prev) = previous {
                assert_eq!(prev, evaluation["observation"]);
            }
            previous = Some(evaluation["observation"].clone());
            let standalone = call(
                "ai.evaluate",
                json!({"position":original["position"],"actions":actions,
                "rev":1,"bot_seed":"17","profile":profile}),
            );
            assert_eq!(standalone["candidates"], evaluation["candidates"]);
            assert_eq!(standalone["observation"], evaluation["observation"]);
            assert_eq!(call("ai.decide", req), choice);
        }
    }
    assert_eq!(
        call("game.view", json!({"game_id":id,"viewer":"B"})),
        original
    );
}

#[test]
fn forgetting_the_third_supplier_changes_rain_strategy_but_preserves_the_meld() {
    let mut p = fixture("XP01");
    p["hand"] = json!(["1w", "3b", "4b", "8t", "3z"]);
    p["melds"]["B"] = json!([
        {"type":"chi","tiles":["1w","2w","3w"],"from":"A","take":"1w"},
        {"type":"chi","tiles":["4w","5w","6w"],"from":"A","take":"4w"},
        {"type":"peng","tiles":["9w","9w","9w"],"from":"C","take":"9w"}
    ]);
    let run = |level, limit| {
        let reply=Engine::study().request(json!({"v":1,"id":"memory","method":"ai.evaluate","params":{
            "profile":{"level":level,"perception":{"meld_source_memory":limit}},
            "position":p,"actions":[{"type":"discard","tile":"1w"},{"type":"discard","tile":"3z"}],"bot_seed":"17"
        }}));
        assert_eq!(reply["result"]["status"], "ok", "{reply}");
        reply["result"]["candidates"].clone()
    };
    assert_eq!(run(1, 1)[0]["probability"], 1.);
    assert_eq!(run(1, 0)[0]["probability"], 0.5);
    let clear = run(2, 1);
    let vague = run(2, 0);
    assert_eq!(
        clear[1]["facts"]["unseen_total"],
        vague[1]["facts"]["unseen_total"]
    );
    assert_eq!(
        clear[1]["score"].as_f64().unwrap() + 200.,
        vague[1]["score"].as_f64().unwrap()
    );
}
