use serde_json::{Value, json};
use wuhan_mahjong::{
    Engine,
    ai::{Profile, Strategy},
};

fn example(index: usize) -> Value {
    serde_json::from_str::<Value>(
        include_str!("../examples/l3.jsonl")
            .lines()
            .nth(index)
            .unwrap(),
    )
    .unwrap()["params"]
        .clone()
}

fn evaluate(args: &Value) -> Vec<Value> {
    let req = json!({"v":1,"id":"l3","method":"ai.evaluate","params":args});
    let mut engine = Engine::study();
    let r = engine.request(req.clone());
    assert_eq!(r["result"]["status"], "ok", "{:?}", r["error"]);
    assert_eq!(r, engine.request(req));
    let result = &r["result"];
    assert_eq!(result["profile"]["strategy"], "heuristic");
    assert_eq!(result["profile"]["level"], 3);
    let rows = result["candidates"].as_array().unwrap();
    let actions = args["actions"].as_array().unwrap();
    assert_eq!(rows.len(), actions.len());
    assert_eq!(rows.iter().filter(|r| r["probability"] == 1.).count(), 1);
    for (c, a) in rows.iter().zip(actions) {
        assert_eq!(c["action"], *a);
        if let Some(score) = c["score"].as_f64() {
            let total: f64 = c["terms"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t["points"].as_f64().unwrap())
                .sum();
            assert_eq!(total, score);
        }
    }
    rows.clone()
}

fn has(c: &Value, code: &str) -> bool {
    c["reasons"].as_array().unwrap().iter().any(|r| r == code)
}
fn wait<'a>(c: &'a Value, tile: &str) -> &'a Value {
    c["facts"]["tactics"]["waits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["tile"] == tile)
        .unwrap()
}

#[test]
fn four_sources_share_one_inventory_and_use_the_rule_judgement() {
    let mut p = example(0);
    let rows = evaluate(&p);
    let c = &rows[0];
    assert_eq!(c["probability"], 1.);
    assert_eq!(c["facts"]["tactics"]["stance"], "attack");
    let four = wait(c, "4t");
    let sources = four["by_source"].as_array().unwrap();
    assert_eq!(sources.len(), 4);
    assert_eq!(four["unseen"], 4);
    assert_eq!(sources[0]["source"]["type"], "zi_mo");
    assert_eq!(sources[0]["win_gain"], json!({"num":50,"den":1}));
    for row in &sources[1..3] {
        assert_eq!(row["can_hu"], false);
        assert_eq!(row["shortfall_by_seat"]["D"], 1);
    }
    assert_eq!(sources[3]["source"]["from"], "D");
    assert_eq!(sources[3]["can_hu"], true);
    assert_eq!(sources[3]["win_gain"], json!({"num":30,"den":1}));
    assert_eq!(c["facts"]["live_waits"], 8);
    assert!(has(c, "WAIT_VALUE"));
    p["position"]["singles"]["D"] = json!(["5z"]);
    assert!(
        wait(&evaluate(&p)[0], "4t")["by_source"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["can_hu"] == true)
    );
    p["position"]["singles"]
        .as_object_mut()
        .unwrap()
        .remove("D");
    let uncertain = evaluate(&p);
    let b = &wait(&uncertain[0], "4t")["by_source"][1];
    assert!(b["can_hu"].is_null() && b["shortfall_by_seat"]["D"].is_null());
    assert!(
        b["missing"]
            .as_array()
            .unwrap()
            .contains(&json!("singles.D"))
    );
}

#[test]
fn memory_filters_danger_and_wall_pressure_before_the_strategy() {
    let mut p = example(1);
    let full = evaluate(&p);
    let forgotten = evaluate(&example(2));
    let plan = &full[0]["facts"]["tactics"];
    assert_eq!(plan["stance"], "defend");
    assert_eq!(plan["threats"]["B"]["suit"], "w");
    assert!(has(&full[0], "FEED_SUIT"));
    assert_eq!(full[2]["probability"], 1.);
    assert_eq!(forgotten[1]["probability"], 1.);
    assert_eq!(forgotten[2]["facts"]["tactics"]["stance"], "balanced");
    assert_eq!(
        forgotten[2]["facts"]["tactics"]["threats"]["B"]["discarded_same"],
        false
    );

    p["profile"]["perception"] = json!({"discard_owner_memory":0});
    let anonymous = evaluate(&p);
    p["position"]["rivers"]["D"] = p["position"]["rivers"]["B"].take();
    p["position"]["rivers"]["B"] = json!([]);
    assert_eq!(anonymous, evaluate(&p));
    assert_eq!(
        anonymous[2]["facts"]["tactics"]["threats"]["B"]["recent_same"],
        false
    );
    p["profile"]["perception"] = json!({"wall":{"mode":"bucket","size":10}});
    let bucket = evaluate(&p);
    p["position"]["wall_left"] = json!(20);
    assert_eq!(bucket, evaluate(&p));
    p["position"]["wall_left"] = json!(52);
    assert_eq!(evaluate(&p)[0]["facts"]["tactics"]["stance"], "balanced");
}

#[test]
fn four_open_melds_can_rule_out_a_discard_without_reading_the_last_tile() {
    let mut p = example(1);
    p["position"]["melds"]["B"].as_array_mut().unwrap().extend([
        json!({"type":"chi","tiles":["1t","2t","3t"],"take":"1t","from":"A"}),
        json!({"type":"peng","tiles":["1z","1z","1z"],"take":"1z","from":"D"}),
    ]);
    p["position"]["singles"]["B"] = json!(["5z", "5z"]);
    let rows = evaluate(&p);
    assert!(has(&rows[0], "FULL_HAND_LIABILITY"));
    assert_eq!(
        rows[0]["facts"]["tactics"]["threats"]["B"]["possible_win"],
        true
    );
    for row in &rows[1..] {
        assert!(has(row, "LAST_TILE_EXCLUDED"));
        assert!(!has(row, "FULL_HAND_LIABILITY"));
        assert_eq!(row["facts"]["tactics"]["threats"]["B"]["risk_points"], 0);
    }
    p["position"]["hand"] = json!([
        "2w", "5w", "8w", "2b", "5t", "8b", "2t", "2t", "5t", "5t", "8t", "2b", "5w", "8w"
    ]);
    p["actions"] = json!([{"type":"discard","tile":"5w"}]);
    assert!(!has(&evaluate(&p)[0], "FULL_HAND_LIABILITY"));
}

#[test]
fn intermediate_round_trips_and_uses_a_stable_top_choice() {
    let profile = Profile::new(Strategy::Intermediate);
    let serialized = json!(profile);
    assert_eq!(
        serialized,
        json!({"level":3,"strategy":"heuristic","style":"balanced","version":1})
    );
    assert_eq!(
        serde_json::from_value::<Profile>(serialized).unwrap(),
        profile
    );
    let mut args = example(2);
    let a = evaluate(&args);
    args["bot_seed"] = json!("9977");
    assert_eq!(a, evaluate(&args));
    assert_eq!(a[1]["score"], a[2]["score"]);
    assert_eq!(a[1]["probability"], 1.);
    assert_eq!(a[2]["probability"], 0.);
}

#[test]
fn adding_fan_can_help_an_opponent_only_if_all_three_payments_reach_the_threshold() {
    let mut p = example(1);
    let pos = &mut p["position"];
    pos["melds"]["B"].as_array_mut().unwrap().pop();
    pos["melds"]["C"] = json!([{"type":"an_gang"}]);
    pos["melds"]["D"] = json!([{"type":"an_gang"}]);
    pos["singles"]["B"] = json!(["5z"]);
    pos["singles"]["A"] = json!(["5z"]);
    pos["hand"][0] = json!("3b");
    p["actions"] =
        json!([{"type":"dan_gang","tile":"3b","replace":true},{"type":"discard","tile":"3z"}]);
    let rows = evaluate(&p);
    assert!(has(&rows[0], "ASSIST_OPPONENT"));
    assert!(!has(&rows[1], "ASSIST_OPPONENT"));
    assert_eq!(
        rows[0]["facts"]["tactics"]["threats"]["B"]["assisted_draw"],
        true
    );
    p["position"]["rules"] = json!({"pi_fan":0});
    assert!(!has(&evaluate(&p)[0], "ASSIST_OPPONENT"));
    p["position"]["rules"] = json!({});
    p["position"]["melds"]["D"] = json!([]);
    assert!(!has(&evaluate(&p)[0], "ASSIST_OPPONENT"));
}

#[test]
fn near_big_hand_is_considered_but_does_not_override_an_immediate_win() {
    let mut p = example(1);
    p["position"]["hand"] = json!([
        "2w", "2w", "5w", "8w", "2b", "2b", "8b", "2t", "5t", "5t", "8t", "8t", "2z", "3z"
    ]);
    p["actions"] = json!([{"type":"discard","tile":"3z"},{"type":"discard","tile":"2t"}]);
    let rows = evaluate(&p);
    assert_eq!(rows[0]["facts"]["tactics"]["routes"]["jiang_yi_se"], 1);
    assert_eq!(rows[1]["facts"]["tactics"]["routes"]["jiang_yi_se"], 2);
    assert!(has(&rows[0], "BIG_HAND"));
    assert_eq!(rows[0]["probability"], 1.);
    let mut p = example(0);
    p["position"]["hand"][10] = json!("4t");
    p["position"]["drawn"] = json!({"tile":"4t","source":"normal"});
    p["actions"] = json!([{"type":"discard","tile":"4t"},{"type":"hu"}]);
    let rows = evaluate(&p);
    assert_eq!(rows[1]["probability"], 1.);
    assert_eq!(rows[1]["win"]["can_hu"], true);
    assert!(has(&rows[0], "SKIP_FOR_WIN"));
}

#[test]
fn four_open_melds_distinguish_a_jiang_discard_from_a_robbed_kong() {
    let mut p = example(1);
    p["position"]["melds"]["B"] = json!([
        {"type":"peng","tiles":["1w","1w","1w"],"take":"1w","from":"D"},
        {"type":"peng","tiles":["9w","9w","9w"],"take":"9w","from":"C"},
        {"type":"peng","tiles":["1z","1z","1z"],"take":"1z","from":"D"},
        {"type":"peng","tiles":["7b","7b","7b"],"take":"7b","from":"C"}
    ]);
    p["actions"] = json!([{"type":"discard","tile":"6w"},{"type":"discard","tile":"5w"}]);
    let rows = evaluate(&p);
    assert_eq!(
        rows[0]["facts"]["tactics"]["threats"]["B"]["possible_win"],
        true
    );
    assert!(!has(&rows[0], "FULL_HAND_LIABILITY"));
    assert!(has(&rows[1], "FULL_HAND_LIABILITY"));
    let mut concealed = p.clone();
    concealed["position"]["melds"]["B"][3] = json!({"type":"an_gang"});
    assert!(!has(&evaluate(&concealed)[1], "FULL_HAND_LIABILITY"));

    p["position"]["hand"] = json!([
        "4w", "6w", "8t", "4t", "6t", "8w", "1b", "6b", "9b", "2z", "5w"
    ]);
    p["position"]["melds"]["A"] =
        json!([{"type":"peng","tiles":["5w","5w","5w"],"take":"5w","from":"C"}]);
    p["actions"] = json!([{"type":"jia_gang","tile":"5w"}]);
    let rob = evaluate(&p);
    assert!(has(&rob[0], "ROB_RISK"));
    assert!(has(&rob[0], "FULL_HAND_LIABILITY"));
    p["position"]["rules"] = json!({"qiang_gang_fan":"zi_mo"});
    let draw = evaluate(&p);
    assert!(has(&draw[0], "ROB_RISK"));
    assert!(!has(&draw[0], "FULL_HAND_LIABILITY"));
    assert_eq!(
        draw[0]["facts"]["tactics"]["threats"]["B"]["risk_points"],
        rob[0]["facts"]["tactics"]["threats"]["B"]["risk_points"]
    );
}
