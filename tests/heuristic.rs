use serde_json::{Value, json};
use wuhan_mahjong::{Engine, RULESET};

fn evaluate(position: Value, actions: Value) -> Vec<Value> {
    evaluate_level(position, actions, 2)
}
fn evaluate_level(position: Value, actions: Value, level: u8) -> Vec<Value> {
    let r = Engine::study().request(json!({"v":1,"id":"test","method":"ai.evaluate","params":{
        "position":position,"actions":actions,"bot_seed":"17","profile":{"level":level}
    }}));
    let result = &r["result"];
    assert_eq!(result["profile"]["strategy"], "heuristic", "{r}");
    let list = result["candidates"].as_array().unwrap();
    assert_eq!(list.len(), actions.as_array().unwrap().len(), "{r}");
    let mut sum = 0.;
    for (i, c) in list.iter().enumerate() {
        assert_eq!(actions[i], c["action"]);
        sum += c["probability"].as_f64().unwrap();
        if let Some(score) = c["score"].as_f64() {
            let parts = c["terms"]
                .as_array()
                .unwrap()
                .iter()
                .map(|term| term["points"].as_f64().unwrap())
                .sum::<f64>();
            assert_eq!(score, parts);
        }
    }
    assert!((sum - 1.).abs() < 1e-12);
    list.clone()
}
fn fixture(id: &str) -> Value {
    include_str!("../cases/shanten.jsonl")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|row| row["id"] == id)
        .unwrap()["params"]["position"]
        .clone()
}
fn reason(c: &Value, code: &str) -> bool {
    c["reasons"].as_array().unwrap().iter().any(|k| k == code)
}

#[test]
fn xp01_keep_both_jiang_until_the_extra_copies_are_visible() {
    let mut p = fixture("XP01");
    let actions = json!([{"type":"discard","tile":"3z"},{"type":"discard","tile":"2w"},
        {"type":"discard","tile":"8t"},{"type":"discard","tile":"3b"}]);
    let rows = evaluate(p.clone(), actions.clone());
    assert_eq!(rows[0]["probability"], 1.);
    for (c, (distance, unseen)) in rows.iter().zip([(1, 18), (1, 15), (1, 15), (2, 54)]) {
        assert_eq!(c["facts"]["shanten"], distance);
        assert_eq!(c["facts"]["unseen_total"], unseen);
    }
    // 每多见一张二万，打二万与打西的分差就缩小一分。
    for (visible, weight) in [(1, 135.), (2, 368.)] {
        p["rivers"]["D"] = json!(vec!["2w"; visible]);
        let rows = evaluate(p.clone(), actions.clone());
        assert_eq!(rows[0]["probability"], 1000. / (1000. + weight));
        assert_eq!(rows[1]["probability"], weight / (1000. + weight));
        assert_eq!(rows[2]["probability"], 0.);
    }
    p["rivers"]["D"] = json!(["2w", "2w", "2w"]);
    let rows = evaluate(p, actions);
    assert_eq!(rows[0]["score"], rows[1]["score"]);
    assert_eq!(rows[0]["probability"], 0.5);
    assert_eq!(rows[1]["probability"], 0.5);
}

#[test]
fn xp02_open_without_losing_waits_and_reconsider_after_claim() {
    let mut p = fixture("XP02");
    p["phase"] = json!("claim");
    p["wall_left"] = json!(40);
    p["pending"] = json!({"from":"D","tile":"7w"});
    let rows = evaluate(p, json!([{"type":"pass"},{"type":"chi","use":["5w","6w"]}]));
    assert_eq!(rows[0]["facts"]["live_waits"], 0);
    assert_eq!(rows[0]["facts"]["shanten"], 0);
    assert_eq!(rows[1]["facts"]["shanten"], 0);
    assert_eq!(
        rows[1]["facts"]["improvements"],
        rows[0]["facts"]["improvements"]
    );
    assert_eq!(rows[1]["facts"]["follow_up"]["type"], "discard");
    assert!(reason(&rows[1], "FIRST_OPEN"));
    assert_eq!(rows[1]["probability"], 1.);
}

#[test]
fn xp07_single_kong_compares_both_choices_and_counts_legal_winning_draws() {
    let mut p = fixture("XP07");
    let choices = json!([{"type":"dan_gang","tile":"5z","replace":true},
        {"type":"dan_gang","tile":"5z","replace":false},{"type":"discard","tile":"4w"}]);
    let rows = evaluate(p.clone(), choices.clone());
    let draw = &rows[0]["facts"]["replacement"];
    assert_eq!(draw["wall_after"], 13);
    assert_eq!(draw["pool"], 121);
    assert_eq!(draw["winning"], 12);
    assert_eq!(rows[0]["probability"], 1.);
    assert!(rows[1]["facts"]["replacement"].is_null());
    assert_eq!(rows[1]["facts"]["fixed_fan"], 2);
    assert_eq!(rows[2]["facts"]["fixed_fan"], 1);
    p["rivers"] = json!({"D":["4t","4t","4t","4t"]});
    let rows = evaluate(p.clone(), choices);
    assert_eq!(rows[0]["facts"]["replacement"]["winning"], 8);
    p["wall_left"] = json!(13);
    let rows = evaluate(
        p,
        json!([{"type":"dan_gang","tile":"5z","replace":false},{"type":"discard","tile":"4w"}]),
    );
    assert_eq!(rows[0]["probability"], 1.);
}

#[test]
fn xp08_withholding_pi_and_rain_change_scores_but_do_not_remove_actions() {
    let mut p = json!({"ruleset":RULESET,"viewer":"B","actor":"B","phase":"turn","wall_left":40,
        "indicator":"4b","dealer":"A","hand":["3b","5z","1w","2w","3w","4w","5w","6w","7w","8w","9w"],
        "melds":{"A":[{"type":"chi","tiles":["1w","2w","3w"],"from":"D","take":"1w"}],
        "B":[{"type":"an_gang","tiles":["1z","1z","1z","1z"]}],"C":[{"type":"an_gang"}],
        "D":[{"type":"an_gang"},{"type":"an_gang"}]},"singles":{"A":["5b","5b","5b"],"B":[],"C":[],"D":[]}});
    let actions =
        json!([{"type":"dan_gang","tile":"3b","replace":false},{"type":"discard","tile":"1w"}]);
    let rows = evaluate(p.clone(), actions.clone());
    assert!(rows.iter().all(|c| reason(c, "RETAIN_PI_RISK")));
    // 本家和 C 原本合计 5 番。打皮不补后达到 6 番，手里还剩红中也无须再推。
    let mut cleared = p.clone();
    cleared["singles"]["C"] = json!(["4b"]);
    cleared.as_object_mut().unwrap().remove("wall_left");
    for level in [2, 3] {
        let rows = evaluate_level(cleared.clone(), actions.clone(), level);
        assert!(!reason(&rows[0], "RETAIN_PI_RISK"));
        assert!(reason(&rows[0], "PUSH_PI"));
        assert!(reason(&rows[1], "RETAIN_PI_RISK"));
    }
    p["wall_left"] = json!(13);
    let rows = evaluate(p.clone(), actions.clone());
    assert!(!reason(&rows[0], "RETAIN_PI_RISK"));
    assert!(reason(&rows[1], "RETAIN_PI_RISK"));
    p.as_object_mut().unwrap().remove("wall_left");
    let r = Engine::play().request(json!({"v":1,"id":"push","method":"ai.evaluate","params":{
        "position":p,"actions":actions,"bot_seed":"17","profile":{"level":2}
    }}));
    assert_eq!(r["result"]["missing"], json!(["wall_left"]));
    p["rules"] = json!({"tui_jin_liability":"end_with_pi_exempt"});
    let rows = evaluate(p.clone(), actions.clone());
    assert!(!reason(&rows[0], "RETAIN_PI_RISK"));
    assert!(reason(&rows[1], "RETAIN_PI_RISK"));
    p["rules"] = json!({"tui_jin_liability":"off"});
    p["melds"]["A"] = json!([
        {"type":"chi","tiles":["1w","2w","3w"],"from":"D","take":"1w"},
        {"type":"chi","tiles":["4w","5w","6w"],"from":"D","take":"4w"},
        {"type":"chi","tiles":["7w","8w","9w"],"from":"D","take":"7w"}]);
    let rows = evaluate(p, actions);
    assert!(reason(&rows[0], "MISS_RAIN"));
    assert!(reason(&rows[1], "RAIN"));
    assert!(!reason(&rows[1], "RETAIN_PI_RISK"));
}

#[test]
fn claims_and_kongs_update_the_right_meld_and_opening_counts() {
    let mut p = fixture("XP02");
    p["phase"] = json!("claim");
    p["pending"] = json!({"from":"D","tile":"1z"});
    p["wall_left"] = json!(40);
    for i in 0..3 {
        p["hand"][i] = json!("1z");
    }
    let rows = evaluate(
        p.clone(),
        json!([{"type":"pass"},{"type":"peng"},{"type":"dian_gang"}]),
    );
    assert_eq!(rows[0]["facts"]["openings"], 0);
    assert_eq!(rows[1]["facts"]["openings"], 1);
    assert_eq!(rows[1]["facts"]["follow_up"]["type"], "jia_gang");
    assert_eq!(rows[2]["facts"]["openings"], 1);
    assert_eq!(rows[2]["facts"]["fixed_fan"], 2);
    assert_eq!(rows[2]["facts"]["replacement"]["pool"], 121);

    p.as_object_mut().unwrap().remove("pending");
    p["phase"] = json!("turn");
    p["actor"] = json!("A");
    p["hand"].as_array_mut().unwrap().push(json!("1z"));
    let row = &evaluate(p, json!([{"type":"an_gang","tile":"1z"}]))[0];
    assert_eq!(row["facts"]["openings"], 0);
    assert_eq!(row["facts"]["fixed_fan"], 2);
    assert_eq!(row["facts"]["replacement"]["pool"], 121);

    let mut p = fixture("XP07");
    p["melds"]["B"] = p["melds"]["A"].take();
    p["melds"]["B"][0]["from"] = json!("A");
    p["melds"]["A"] = json!([{"type":"peng","tiles":["1z","1z","1z"],"take":"1z","from":"D"}]);
    p["hand"][10] = json!("1z");
    for level in [2, 3] {
        let row = &evaluate_level(p.clone(), json!([{"type":"jia_gang","tile":"1z"}]), level)[0];
        assert_eq!(row["facts"]["openings"], 1);
        assert_eq!(row["facts"]["fixed_fan"], 2);
        assert!(reason(row, "ROB_RISK"));
    }
}

#[test]
fn sea_bottom_and_rob_kong_win_immediately_with_judgement() {
    let mut p = fixture("XP07");
    p["hand"][10] = json!("4t");
    p["phase"] = json!("hai_di");
    p["drawn"] = json!({"tile":"4t","source":"hai_di"});
    p["wall_left"] = json!(13);
    let actions = json!([{"type":"pass"},{"type":"hu"}]);
    let check = |p: Value, kind| {
        for level in [2, 3] {
            let rows = evaluate_level(p.clone(), actions.clone(), level);
            assert_eq!(rows[0]["probability"], 0.);
            assert!(reason(&rows[0], "SKIP_FOR_WIN"));
            assert_eq!(rows[1]["probability"], 1.);
            assert!(reason(&rows[1], "WIN"));
            assert_eq!(rows[1]["win"]["can_hu"], true);
            assert_eq!(rows[1]["win"]["source"]["type"], kind);
        }
    };
    check(p.clone(), "hai_di");
    p["hand"].as_array_mut().unwrap().pop();
    p.as_object_mut().unwrap().remove("drawn");
    p.as_object_mut().unwrap().remove("actor");
    p["phase"] = json!("rob");
    p["wall_left"] = json!(14);
    p["pending"] = json!({"from":"B","tile":"4t"});
    p["melds"]["B"] = json!([{"type":"peng","tiles":["4t","4t","4t"],"from":"C","take":"4t"}]);
    for seat in ["C", "D"] {
        p["melds"][seat] = json!([{"type":"an_gang"}]);
    }
    check(p, "qiang_gang");
}

#[test]
fn missing_wall_only_blocks_claims_with_a_possible_replacement() {
    let mut p = fixture("XP02");
    p["phase"] = json!("claim");
    p["pending"] = json!({"from":"D","tile":"7w"});
    let actions = json!([{"type":"pass"},{"type":"chi","use":["5w","6w"]}]);
    let rows = evaluate(p.clone(), actions.clone());
    assert_eq!(rows[1]["probability"], 1.);
    p["hand"][0] = json!("5z");
    let query = json!({"v":1,"id":"claim","method":"ai.evaluate","params":{
        "position":p,"actions":actions,"bot_seed":"17","profile":{"level":2}
    }});
    let answer = Engine::study().request(query);
    assert_eq!(answer["result"]["status"], "unknown");
    assert_eq!(answer["result"]["missing"], json!(["wall_left"]));
}

#[test]
fn interim_bonus_respects_red_rule_and_cannot_be_earned_twice() {
    let mut p = fixture("XP07");
    p["singles"]["A"] = json!(["3b", "3b", "3b", "4b", "4b", "4b"]);
    let actions = json!([{"type":"dan_gang","tile":"5z","replace":false}]);
    assert!(reason(&evaluate(p.clone(), actions.clone())[0], "INTERIM"));
    // B 已有十杠，不妨碍 A 获得七皮的计分奖励。
    let mut other = p.clone();
    other["melds"]["B"] = json!([{"type":"an_gang"},{"type":"an_gang"},{"type":"an_gang"}]);
    other["singles"]["B"] = json!(["5b", "5b"]);
    for level in [2, 3] {
        assert!(reason(
            &evaluate_level(other.clone(), actions.clone(), level)[0],
            "INTERIM"
        ));
    }
    p["rules"] = json!({"qi_pi_red":false});
    assert!(!reason(&evaluate(p.clone(), actions.clone())[0], "INTERIM"));
    p["rules"] = json!({});
    p["singles"]["A"].as_array_mut().unwrap().push(json!("3b"));
    assert!(!reason(&evaluate(p, actions)[0], "INTERIM"));
}

#[test]
fn documented_evaluation_favors_live_waits_and_does_not_consume_a_move() {
    let mut engine = Engine::play();
    for line in include_str!("../examples/ai.jsonl").lines() {
        let mut q: Value = serde_json::from_str(line).unwrap();
        let answer = engine.request(q.clone());
        let result = &answer["result"];
        assert!(result.is_object(), "{answer}");
        match q["id"].as_str().unwrap() {
            "l2-claim" => {
                assert_eq!(result["action"], json!({"type":"chi","use":["3w","5w"]}));
                let plan = &result["evaluation"]["candidates"][1]["facts"];
                assert_eq!(
                    plan["follow_up"],
                    json!({"type":"dan_gang","tile":"5z","replace":true})
                );
                assert_eq!(plan["shanten"], 2);
                q["params"].as_object_mut().unwrap().remove("explain");
                q["method"] = json!("ai.evaluate");
                assert_eq!(engine.request(q.clone())["result"], result["evaluation"]);
                q["method"] = json!("ai.decide");
                assert_eq!(engine.request(q)["result"]["action"], result["action"]);
            }
            "e1" => {
                let list = &result["candidates"];
                assert_eq!(list[0]["facts"]["unseen_total"], 12);
                assert_eq!(list[0]["facts"]["live_waits"], 8);
                assert_eq!(list[0]["probability"], 1.);
                assert_eq!(list[1]["facts"]["shanten"], 1);
                assert_eq!(list[1]["facts"]["unseen_total"], 27);
                assert!(reason(&list[1], "BELOW_CUTOFF"));
            }
            _ => (),
        }
    }
}
