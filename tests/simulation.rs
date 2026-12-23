use serde_json::{Value, json};
use wuhan_mahjong::{Engine, tiles};

fn example(id: &str) -> Value {
    include_str!("../examples/simulation.jsonl")
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .find(|q| q["id"] == id)
        .unwrap()
}

fn ok(engine: &mut Engine, q: Value) -> Value {
    let mut reply = engine.request(q);
    assert!(reply["result"].is_object(), "{reply}");
    reply["result"].take()
}

fn snapshot(e: &mut Engine) -> Value {
    ok(
        e,
        json!({"id":"export","v":1,"method":"replay.export","params":{"game_id":"trial","viewer":"full"}}),
    )
}

#[test]
fn paired_continuations_are_read_only_reproducible_and_order_independent() {
    let mut e = Engine::study();
    ok(&mut e, example("start"));
    let initial = snapshot(&mut e);
    let mut q = example("sim");
    let first = ok(&mut e, q.clone());
    assert_eq!(first["complete_samples"], 2);
    assert_eq!(first["failures"], json!([]));
    let estimate = &first["estimate"];
    assert_eq!(estimate["samples"], 2);
    assert_eq!(estimate["resamples"], 2000);
    assert_eq!(estimate["ranking"][0]["mean_net"], 300.);
    assert_eq!(estimate["ranking"][0]["attack"]["hu"]["rate"], 0.5);
    assert_eq!(estimate["ranking"][1]["mean_net"], 0.);
    assert_eq!(estimate["pairs"][0]["ci95"], json!([0., 600.]));
    assert_eq!(estimate["pairs"][0]["evidence"], "insufficient");
    assert_eq!(
        first["trials"][0]["branches"][0]["outcome"]["delta"]["A"]["num"],
        600
    );
    for trial in first["trials"].as_array().unwrap() {
        for b in trial["branches"].as_array().unwrap() {
            let units: i64 = b["outcome"]["delta"]
                .as_object()
                .unwrap()
                .values()
                .map(|v| v["num"].as_i64().unwrap() * 6 / v["den"].as_i64().unwrap())
                .sum();
            assert_eq!(units, 0);
        }
    }
    q["id"] = json!("rerun");
    assert_eq!(ok(&mut e, q.clone()), first);
    q["params"]["actions"].as_array_mut().unwrap().reverse();
    q["params"]["summary_only"] = json!(true);
    let summary = ok(&mut e, q.clone());
    assert!(summary.get("trials").is_none());
    assert_eq!(summary["estimate"], *estimate);
    q["params"]["summary_only"] = json!(false);
    q["params"]["samples"] = json!(1);
    q["params"]["sample_offset"] = json!(1);
    let chunk = ok(&mut e, q);
    let one = &chunk["estimate"];
    assert_eq!(one["resamples"], 0);
    assert_eq!(one["ranking"][0]["rank"], 1);
    assert_eq!(one["ranking"][1]["rank"], 1);
    assert_eq!(one["ranking"][0]["action"], first["actions"][0]);
    assert!(one["ranking"][0]["ci95"].is_null());
    assert!(one["pairs"][0]["ci95"].is_null());
    assert_eq!(one["pairs"][0]["equal"], 1);
    for i in 0..2 {
        assert_eq!(
            chunk["trials"][0]["branches"][i],
            first["trials"][1]["branches"][1 - i]
        );
    }
    assert_eq!(snapshot(&mut e), initial);
}

#[test]
fn ranking_and_pairs_match_the_same_terminal_samples() {
    let mut e = Engine::study();
    ok(&mut e, example("start"));
    let mut q = example("rank");
    q["params"]["samples"] = json!(7);
    q["params"]["summary_only"] = json!(false);
    let result = ok(&mut e, q);
    let estimate = &result["estimate"];
    assert_eq!(estimate["samples"], 7);
    assert_eq!(estimate["failed_samples"], 0);
    assert_eq!(estimate["truncated_samples"], 0);
    let ranking = estimate["ranking"].as_array().unwrap();
    let pairs = estimate["pairs"].as_array().unwrap();
    assert_eq!(ranking.len(), 3);
    assert_eq!(pairs.len(), 3);
    // 逐一从原始终局重算。可验证排名列没有与传入顺序或其他座位混淆。
    let nets = |action: &Value| -> Vec<i64> {
        let idx = result["actions"]
            .as_array()
            .unwrap()
            .iter()
            .position(|a| a == action)
            .unwrap();
        result["trials"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                let d = &t["branches"][idx]["outcome"]["delta"]["A"];
                d["num"].as_i64().unwrap() * 6 / d["den"].as_i64().unwrap()
            })
            .collect()
    };
    for (i, row) in ranking.iter().enumerate() {
        let sum = nets(&row["action"]).iter().sum::<i64>();
        assert_eq!(row["rank"], i + 1);
        assert_eq!(
            row["total_net"]["num"].as_i64().unwrap() * 6,
            sum * row["total_net"]["den"].as_i64().unwrap()
        );
        assert_eq!(row["mean_net"], sum as f64 / 42.);
        assert_eq!(row["mean_net"], [1000. / 7., 0., -200. / 7.][i]);
    }
    for (pair, (i, j)) in pairs.iter().zip([(0, 1), (0, 2), (1, 2)]) {
        assert_eq!(pair["left"], ranking[i]["action"]);
        assert_eq!(pair["right"], ranking[j]["action"]);
        let differences: Vec<_> = nets(&pair["left"])
            .iter()
            .zip(nets(&pair["right"]))
            .map(|(a, b)| a - b)
            .collect();
        assert_eq!(
            pair["mean_delta"],
            differences.iter().sum::<i64>() as f64 / 42.
        );
        for (key, sign) in [("better", 1), ("equal", 0), ("worse", -1)] {
            assert_eq!(
                pair[key],
                differences.iter().filter(|v| v.signum() == sign).count()
            );
        }
    }
}

#[test]
fn one_truncated_branch_excludes_even_an_early_win_from_every_estimate() {
    let mut e = Engine::study();
    ok(&mut e, example("start"));
    let mut q = example("sim");
    q["params"]["samples"] = json!(3);
    q["params"]["max_steps"] = json!(151);
    let result = ok(&mut e, q);
    let partial = &result["trials"][0]["branches"];
    assert_eq!(partial[0]["outcome"]["delta"]["A"]["num"], 600);
    assert!(partial[1]["outcome"].is_null());
    let est = &result["estimate"];
    assert_eq!(result["valid_samples"], 3);
    assert_eq!(result["complete_samples"], 2);
    assert_eq!(est["samples"], 2);
    assert_eq!(est["truncated_samples"], 1);
    assert_eq!(est["ranking"][0]["mean_net"], 0.);
    assert_eq!(est["ranking"][0]["attack"]["hu"]["count"], 0);
    assert_eq!(est["ranking"][1]["mean_net"], -100.);
    assert_eq!(est["pairs"][0]["mean_delta"], 100.);
    assert_eq!(est["resamples"], 0);
    assert!(est["ranking"][0]["ci95"].is_null());
    assert!(est["pairs"][0]["ci95"].is_null());
    assert_eq!(est["pairs"][0]["evidence"], "insufficient");
}

#[test]
fn independent_position_and_two_distinct_hidden_deals_are_equivalent() {
    let (dice, mut wall) = tiles::seeded("42").unwrap();
    let mut engines = [Engine::study(), Engine::study()];
    for e in &mut engines {
        let mut q = example("start");
        q["params"]["setup"] = json!({"kind":"wall","wall":wall,"dice":dice});
        ok(e, q);
        // A 及指示牌不变。替换他家起手牌和墙头墙尾。
        wall.swap(4, 54);
        wall.swap(8, 135);
        wall[54..].reverse();
    }
    let [a, b] = &mut engines;
    assert_ne!(snapshot(a), snapshot(b));
    let mut q = example("sim");
    q["params"]["samples"] = json!(3);
    let result = ok(a, q.clone());
    assert_eq!(result["complete_samples"], 3);
    assert_eq!(ok(b, q.clone()), result);
    let view = ok(
        a,
        json!({"v":1,"id":"view","method":"game.view","params":{"game_id":"trial","viewer":"A"}}),
    );
    for k in ["game_id", "seat", "expect_rev"] {
        q["params"].as_object_mut().unwrap().remove(k);
    }
    q["params"]["position"] = view["position"].clone();
    assert_eq!(ok(&mut Engine::study(), q), result);
    let output = result.to_string();
    for key in [
        "wall",
        "hands",
        "hand",
        "initial",
        "responses",
        "private",
        "events",
    ] {
        assert!(!output.contains(&format!("\"{key}\":")));
    }
}

#[test]
fn simultaneous_claims_rob_and_passing_use_real_resolution() {
    let mut e = Engine::study();
    let claim = ok(&mut e, example("claim"));
    let branches = &claim["trials"][0]["branches"];
    // B 的吃被其他座位的碰截走。改选过，窗口仍由同一人碰，不摸牌。
    assert_eq!(branches[0]["won_claim"], false);
    for b in branches.as_array().unwrap() {
        assert_eq!(b["wall_left"], 82);
        assert_eq!(b["phase"], "turn");
    }
    let rob = ok(&mut e, example("rob"));
    assert_eq!(rob["valid_samples"], 1);
    assert_eq!(rob["complete_samples"], 0);
    assert_eq!(rob.get("estimate"), Some(&Value::Null));
    let b = &rob["trials"][0]["branches"];
    assert_eq!(b[0]["won_claim"], true);
    assert_eq!(
        b[0]["outcome"]["source"],
        json!({"type":"qiang_gang","from":"B"})
    );
    assert_eq!(b[0]["outcome"]["delta"]["B"]["num"], -280);
    assert_eq!(b[1]["wall_left"], 80);
    assert!(b[1]["outcome"].is_null());
    assert_eq!(b[1]["phase"], "turn");
}

#[test]
fn rejects_hidden_inputs_contradictions_and_unsupported_budgets() {
    let mut e = Engine::study();
    assert_eq!(
        Engine::play().request(example("rob"))["error"]["code"],
        "FORBIDDEN"
    );
    ok(&mut e, example("start"));
    let mut stale = example("sim");
    stale["params"]["expect_rev"] = json!(2);
    assert_eq!(e.request(stale)["error"]["code"], "STALE_REV");
    for (field, value) in [
        ("samples", json!(0)),
        ("samples", json!(257)),
        ("max_steps", json!(0)),
        ("sample_seed", json!("01")),
        ("sample_offset", json!(4294967296u64)),
        ("summary_only", json!("true")),
        ("profile", json!({"level":4})),
        ("opponents", json!([])),
        ("seat", json!("A")),
        ("wall", json!([])),
        ("actions", json!([])),
        ("actions", json!([{"type":"pass"},{"type":"pass"}])),
        ("actions", json!([{"type":"discard","tile":"2t"}])),
    ] {
        let mut q = example("rob");
        q["params"][field] = value;
        assert_eq!(e.request(q)["error"]["code"], "INVALID_PARAMS", "{field}");
    }
    let mut q = example("sim");
    q["params"]["samples"] = json!(256);
    assert_eq!(e.request(q)["error"]["code"], "INVALID_PARAMS");
    let mut q = example("sim");
    q["params"]["sample_offset"] = json!(u32::MAX);
    assert_eq!(e.request(q)["error"]["code"], "INVALID_PARAMS");
    for field in [
        "rivers",
        "hand",
        "previous_jin_ding",
        "wall_left",
        "singles",
    ] {
        let mut q = example("rob");
        q["params"]["position"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        let result = ok(&mut e, q);
        assert_eq!(result["status"], "unknown");
        assert_eq!(result.get("estimate"), Some(&Value::Null));
        assert!(
            result["missing"]
                .as_array()
                .unwrap()
                .iter()
                .any(|x| x.as_str().unwrap().starts_with(field))
        );
        assert_eq!(result["trials"], json!([]));
    }
    let mut q = example("rob");
    q["params"]["position"]["wall_left"] = json!(80);
    assert_eq!(e.request(q)["error"]["code"], "POSITION_CONFLICT");
    let mut q = example("rob");
    q["params"]["position"]["melds"]["B"] = json!([]);
    assert_eq!(e.request(q)["error"]["code"], "INVALID_PARAMS");
    let mut q = example("rob");
    q["params"]["position"]["hands"] = json!({"B":[]});
    assert_eq!(e.request(q)["error"]["code"], "INVALID_PARAMS");
    for (field, value) in [
        ("tui_jin_pending", json!(true)),
        ("xia_yu_missed", json!(["B"])),
        ("xia_yu_missed", json!(["A"])),
        ("xia_yu_missed", json!(["C", "C"])),
    ] {
        let mut q = example("rob");
        q["params"]["position"][field] = value;
        assert_eq!(e.request(q)["error"]["code"], "INVALID_PARAMS");
    }
}

#[test]
fn adaptive_players_can_be_mixed_without_losing_pairing_or_leaking_hands() {
    let mut e = Engine::study();
    ok(&mut e, example("start"));
    let before = snapshot(&mut e);
    let mut q = example("adaptive");
    let report = ok(&mut e, q.clone());
    assert_eq!(report["config"]["profile"], json!({"model":"adaptive"}));
    assert_eq!(report["complete_samples"], 2);
    assert_eq!(report["estimate"]["ranking"][0]["mean_net"], 480.);
    q["params"]["actions"].as_array_mut().unwrap().reverse();
    assert_eq!(ok(&mut e, q.clone())["estimate"], report["estimate"]);
    q["params"]["opponents"] = json!([
        {"model":"adaptive","perception":{"level":0}},
        {"level":1},
        {"model":"shape","perception":{"level":2}}
    ]);
    let mixed = ok(&mut e, q.clone());
    assert_eq!(mixed["config"]["opponents"][2]["model"], "shape");
    assert_eq!(mixed["complete_samples"], 2);
    assert_eq!(
        mixed["config"]["opponents"][0]["perception"]["discard_count"],
        "none"
    );
    assert_eq!(
        mixed["config"]["opponents"][2]["perception"]["discard_count"],
        "approximate"
    );
    assert!(!mixed.to_string().contains("\"hands\""));
    assert_eq!(ok(&mut e, q.clone()), mixed);
    for bad in [
        json!({"level":5}),
        json!({"model":"adaptive","level":1}),
        json!({"model":"adaptive","budget":{}}),
        json!({"model":"adaptive","perception":{"level":5}}),
        json!({"model":"unknown"}),
    ] {
        q["params"]["opponents"][0] = bad;
        assert_eq!(e.request(q.clone())["error"]["code"], "INVALID_PARAMS");
    }
    assert_eq!(snapshot(&mut e), before);
}

#[test]
fn continuation_profiles_and_step_limits_are_independent() {
    let mut e = Engine::study();
    ok(&mut e, example("start"));
    let mut q = example("sim");
    let p = &mut q["params"];
    p["profile"] = json!({"level":3,"perception":{"level":3}});
    p["opponents"] = json!([{"level":2,"perception":{"level":1}},{"level":1},{"level":0}]);
    p["samples"] = json!(1);
    p.as_object_mut().unwrap().remove("max_steps");
    let first = ok(&mut e, q.clone());
    assert_eq!(first["config"]["max_steps"], 1);
    assert_eq!(first["valid_samples"], 1);
    assert_eq!(first["complete_samples"], 0);
    for branch in first["trials"][0]["branches"].as_array().unwrap() {
        assert_eq!(branch["steps"], 1);
        assert!(branch["outcome"].is_null());
    }
    q["params"]["max_steps"] = json!(6);
    let next = ok(&mut e, q);
    assert_eq!(first["actions"], next["actions"]);
    assert_eq!(next["failures"], json!([]));
    for branch in next["trials"][0]["branches"].as_array().unwrap() {
        assert_eq!(branch["steps"], 6);
    }
}

#[test]
fn simulation_honors_rule_switches_and_personal_restrictions() {
    let mut e = Engine::study();
    let mut q = example("rob");
    let p = &mut q["params"]["position"];
    p["rules"] = json!({"tui_jin_stop_hu":true});
    p["tui_jin_missed"] = json!(true);
    q["params"].as_object_mut().unwrap().remove("actions");
    assert_eq!(ok(&mut e, q.clone())["actions"], json!([{"type":"pass"}]));
    q["params"]["position"]["rules"]["tui_jin_stop_hu"] = json!(false);
    assert_eq!(
        ok(&mut e, q.clone())["actions"],
        json!([{"type":"pass"},{"type":"hu"}])
    );
    q["params"]["position"]["phase"] = json!("claim");
    q["params"]["position"]["singles"]["A"] = json!(["5b", "5b"]);
    q["params"]["position"]["wall_left"] = json!(80);
    q["params"]["position"]["guo_shui"] = json!("blocked");
    assert_eq!(ok(&mut e, q.clone())["actions"], json!([{"type":"pass"}]));
    q["params"]["position"]
        .as_object_mut()
        .unwrap()
        .remove("guo_shui");
    assert_eq!(
        ok(&mut e, q)["actions"],
        json!([{"type":"pass"},{"type":"hu"}])
    );
}

#[test]
fn inferred_sampling_is_optional_reproducible_and_shared_across_actions() {
    let mut e = Engine::study();
    let mut q = example("inferred");
    let inferred = ok(&mut e, q.clone());
    assert_eq!(inferred["config"]["sampling"], "inferred");
    assert_eq!(
        inferred["assumptions"]["allocation"],
        "inferred_without_replacement"
    );
    assert_eq!(inferred["assumptions"]["inference"]["C"]["qing_suit"], "b");
    assert_eq!(inferred["complete_samples"], 4);
    assert_eq!(ok(&mut e, q.clone()), inferred);
    q["params"]["actions"].as_array_mut().unwrap().reverse();
    q["params"]["samples"] = json!(1);
    q["params"]["sample_offset"] = json!(2);
    let part = ok(&mut e, q.clone());
    for i in 0..2 {
        assert_eq!(
            part["trials"][0]["branches"][i],
            inferred["trials"][2]["branches"][1 - i]
        );
    }
    q = example("inferred");
    q["params"]["sampling"] = json!("uniform");
    let uniform = ok(&mut e, q.clone());
    assert!(uniform["assumptions"].get("inference").is_none());
    assert_ne!(inferred["trials"], uniform["trials"]);
    q["params"].as_object_mut().unwrap().remove("sampling");
    assert_eq!(ok(&mut e, q.clone()), uniform);
    for bad in [json!("unknown"), json!(true), json!(null)] {
        q["params"]["sampling"] = bad;
        assert_eq!(e.request(q.clone())["error"]["code"], "INVALID_PARAMS");
    }
    let mut rob = example("rob");
    rob["params"]["sampling"] = json!("inferred");
    let r = ok(&mut e, rob);
    assert_eq!(r["assumptions"]["inference"]["B"]["known_discards"], 0);
}
