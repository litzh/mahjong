use serde_json::{Value, json};
use wuhan_mahjong::{
    Engine,
    ai::{Profile, Strategy},
    tiles,
};

fn request(file: &str, id: &str) -> Value {
    file.lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|q| q["id"] == id)
        .unwrap()
}
fn example(id: &str) -> Value {
    request(include_str!("../examples/l4.jsonl"), id)
}
fn ok(e: &mut Engine, q: Value) -> Value {
    let mut reply = e.request(q);
    assert!(reply["result"].is_object(), "{reply}");
    reply["result"].take()
}
fn create() -> Engine {
    let mut e = Engine::play();
    ok(&mut e, example("start"));
    e
}

#[test]
fn the_interval_can_overrule_or_retain_l3_and_cutoffs_are_explicit() {
    let mut e = create();
    let baseline = ok(&mut e, example("baseline"))["action"].clone();
    let mut q = example("switch");
    let chosen = ok(&mut e, q.clone());
    let v = &chosen["evaluation"];
    assert_eq!(v["profile"]["strategy"], "monte_carlo");
    assert_eq!(v["search"]["simulations"], 12);
    assert_eq!(v["search"]["complete_samples"], 4);
    assert_eq!(v["search"]["baseline"], baseline);
    assert_eq!(v["search"]["leader"], chosen["action"]);
    assert_ne!(baseline, chosen["action"]);
    assert_eq!(v["search"]["ci95"], json!([20., 460.]));
    assert_eq!(v["search"]["evidence"], "positive_interval");
    let rows = v["candidates"].as_array().unwrap();
    assert_eq!(
        rows.iter().filter(|r| r.get("estimate").is_some()).count(),
        3
    );
    assert_eq!(rows.iter().filter(|r| r["probability"] == 1.).count(), 1);
    for row in rows {
        assert_eq!(
            row["probability"],
            if row["action"] == chosen["action"] {
                1.
            } else {
                0.
            }
        );
        if let Some(est) = row.get("estimate") {
            assert_eq!(est["action"], row["action"]);
            assert!(est["mean_net"].is_number());
            assert!(est["defense"]["dian_pao"]["rate"].is_number());
        }
    }
    q["params"].as_object_mut().unwrap().remove("explain");
    q["method"] = json!("ai.evaluate");
    assert_eq!(ok(&mut e, q), *v);
    let kept = ok(&mut e, example("keep"));
    assert_eq!(kept["action"], baseline);
    assert_ne!(kept["evaluation"]["search"]["leader"], baseline);
    assert_eq!(kept["evaluation"]["search"]["evidence"], "insufficient");
    assert!(kept["evaluation"]["search"]["fallback"].is_null());
    let limited = ok(&mut e, example("limit"));
    assert_eq!(limited["action"], baseline);
    assert_eq!(limited["evaluation"]["search"]["fallback"], "step_limit");
    assert!(
        limited["evaluation"]["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r.get("estimate").is_none())
    );
}

#[test]
fn the_model_is_frozen_and_only_changes_the_simulated_continuations() {
    let mut e = create();
    let old = ok(&mut e, example("switch"));
    let new = ok(&mut e, example("adaptive"));
    let a = &old["evaluation"];
    let b = &new["evaluation"];
    assert_eq!(a["profile"]["version"], 1);
    assert_eq!(b["profile"]["version"], 2);
    assert_eq!(a["search"]["baseline"], b["search"]["baseline"]);
    assert_ne!(old["action"], new["action"]);
    assert_eq!(b["search"]["ci95"], json!([-160., 440.]));
    for (left, right) in a["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .zip(b["candidates"].as_array().unwrap())
    {
        for field in ["action", "score", "facts", "terms"] {
            assert_eq!(left[field], right[field]);
        }
    }
    let mut q = example("adaptive");
    q["params"]["profile"]
        .as_object_mut()
        .unwrap()
        .remove("version");
    let third = ok(&mut e, q);
    assert_eq!(third["evaluation"]["profile"]["version"], 3);
    assert_eq!(third["evaluation"]["search"]["inference"], json!({}));
    assert_eq!(third["evaluation"]["candidates"], b["candidates"]);
    assert_eq!(third["action"], new["action"]);
    assert_eq!(ok(&mut e, example("adaptive")), new);
    assert_eq!(ok(&mut e, example("switch")), old);
}

#[test]
fn budgets_are_bounded_frozen_and_non_recursive() {
    let profile = Profile::new(Strategy::MonteCarlo);
    let v = json!(profile);
    assert_eq!(v["level"], 4);
    assert_eq!(v["version"], 3);
    assert_eq!(
        v["budget"],
        json!({"samples":8,"candidates":3,"max_steps":256})
    );
    assert_eq!(serde_json::from_value::<Profile>(v).unwrap(), profile);
    let mut e = create();
    for p in [
        json!({"level":3,"budget":{}}),
        json!({"level":3,"version":2}),
        json!({"level":4,"version":0}),
        json!({"level":4,"version":4}),
        json!({"level":4,"version":null}),
        json!({"model":"adaptive"}),
        json!({"level":4,"budget":null}),
        json!({"level":4,"budget":[]}),
        json!({"level":4,"budget":{"samples":1}}),
        json!({"level":4,"budget":{"samples":64}}),
        json!({"level":4,"budget":{"max_steps":257}}),
        json!({"level":4,"budget":{"candidates":1}}),
        json!({"level":4,"budget":{"other":0}}),
    ] {
        let mut q = example("switch");
        q["params"]["profile"] = p;
        assert_eq!(e.request(q)["error"]["code"], "INVALID_PARAMS");
    }
    let mut q = request(include_str!("../examples/simulation.jsonl"), "rob");
    q["params"]["opponents"][1] = json!({"level":4});
    assert_eq!(
        Engine::study().request(q)["error"]["code"],
        "INVALID_PARAMS"
    );
}

#[test]
fn an_immediate_win_single_response_or_incomplete_snapshot_needs_no_search() {
    let mut q = request(include_str!("../examples/simulation.jsonl"), "rob");
    q["method"] = json!("ai.evaluate");
    let p = &mut q["params"];
    for key in ["opponents", "samples", "max_steps", "sample_seed"] {
        p.as_object_mut().unwrap().remove(key);
    }
    p["profile"] = json!({"level":4});
    p["bot_seed"] = json!("1");
    let mut e = Engine::play();
    let win = ok(&mut e, q.clone());
    assert_eq!(win["candidates"][0]["probability"], 1.);
    assert!(win.get("search").is_none());
    q["params"]["actions"] = json!([{"type":"pass"}]);
    assert!(ok(&mut e, q).get("search").is_none());

    let mut q = request(include_str!("../examples/simulation.jsonl"), "claim");
    let p = &mut q["params"];
    p["position"].as_object_mut().unwrap().remove("rivers");
    for key in ["samples", "max_steps", "sample_seed", "sample_offset"] {
        p.as_object_mut().unwrap().remove(key);
    }
    p["profile"] = json!({"level":4});
    p["bot_seed"] = json!("1");
    q["method"] = json!("ai.evaluate");
    let fallback = ok(&mut e, q);
    assert_eq!(fallback["search"]["fallback"], "incomplete_position");
    assert_eq!(fallback["search"]["simulations"], 0);
}

#[test]
fn multiple_claims_keep_pass_and_missing_wall_is_not_the_last_turn() {
    let mut q = request(include_str!("../examples/simulation.jsonl"), "claim");
    q["method"] = json!("ai.evaluate");
    let p = &mut q["params"];
    for key in ["samples", "max_steps", "sample_seed", "sample_offset"] {
        p.as_object_mut().unwrap().remove(key);
    }
    p["profile"] = json!({"level":4,"budget":{"samples":2,"candidates":2}});
    p["bot_seed"] = json!("1");
    p["actions"] = json!([
        {"type":"chi","use":["1w","2w"]},
        {"type":"chi","use":["2w","4w"]},
        {"type":"chi","use":["4w","5w"]},
        {"type":"pass"}
    ]);
    let mut e = Engine::play();
    let result = ok(&mut e, q.clone());
    assert_eq!(result["search"]["simulations"], 4);
    assert_eq!(result["search"]["baseline"]["type"], "chi");
    assert!(result["candidates"][3]["estimate"].is_object());
    q["params"]["profile"]["perception"] = json!({"level":0});
    q["params"]["position"]
        .as_object_mut()
        .unwrap()
        .remove("wall_left");
    let result = ok(&mut e, q);
    assert_eq!(result["search"]["fallback"], "incomplete_position");
    assert_eq!(result["search"]["simulations"], 0);
}

#[test]
fn hidden_deals_and_replay_identifiers_cannot_affect_estimates() {
    let (dice, mut wall) = tiles::seeded("42").unwrap();
    let mut results = vec![];
    for name in ["first", "second"] {
        let mut e = Engine::study();
        let mut start = example("start");
        start["params"]["setup"] = json!({"kind":"wall","wall":wall,"dice":dice});
        start["params"]["game_id"] = json!(name);
        ok(&mut e, start);
        let mut q = example("adaptive");
        q["params"]["profile"]["budget"] = json!({"samples":2,"candidates":2});
        q["params"]["game_id"] = json!(name);
        q["id"] = json!(name);
        let initial = ok(&mut e, q.clone());
        let mut act = request(include_str!("../examples/ai.jsonl"), "s3");
        act["params"]["game_id"] = json!(name);
        ok(&mut e, act);
        q["params"]["profile"]["version"] = json!(3);
        q["params"]["seat"] = json!("B");
        q["params"]["expect_rev"] = json!(1);
        let result = ok(&mut e, q);
        assert_eq!(
            result["evaluation"]["search"]["inference"]["A"]["known_discards"],
            1
        );
        for hidden in [
            "trials",
            "hands",
            "wall",
            "initial",
            "sample_seed",
            "responses",
            "events",
        ] {
            assert!(!result.to_string().contains(&format!("\"{hidden}\":")));
        }
        results.push((initial, result));
        // A 和 B 都需要相同的本人手牌。只更换 C 的一张和未摸牌。
        wall.swap(8, 54);
        wall[54..].reverse();
    }
    assert_eq!(results[0], results[1]);
}

#[test]
fn only_observed_attributions_inform_each_opponents_prior() {
    let mut e = Engine::play();
    let mut q = example("inferred");
    let full = ok(&mut e, q.clone());
    let signals = &full["search"]["inference"];
    assert!(signals.get("B").is_none());
    assert_eq!(signals["C"]["qing_suit"], "b");
    assert_eq!(signals["C"]["open_melds"], 2);
    assert_eq!(signals["C"]["peng_peng"], false);
    assert_eq!(signals["A"]["known_discards"], 3); // 含待决牌
    assert_eq!(signals["D"]["known_discards"], 3); // 含已碰的牌
    assert_ne!(signals["A"]["read_weight"], signals["D"]["read_weight"]);

    q["params"]["profile"]["perception"] = json!({"discard_owner_memory":0,"meld_source_memory":0});
    let limited = ok(&mut e, q.clone());
    let signals = &limited["search"]["inference"];
    assert_eq!(signals["A"]["known_discards"], 1);
    assert_eq!(signals["C"]["known_discards"], 0);
    assert_eq!(signals["C"]["qing_suit"], "b");
    assert!(signals.get("D").is_none());
    // 换掉被遗忘的归属和顺序，不应改变信号、假设牌局或最终选牌。
    let p = &mut q["params"]["position"];
    p["rivers"]["A"] = json!(["4z", "1b"]);
    p["rivers"]["D"] = json!(["9w", "1z"]);
    p["melds"]["C"][0]["from"] = json!("A");
    assert_eq!(ok(&mut e, q.clone()), limited);

    q["params"]["profile"]["perception"] = json!({"discard_order_memory":0});
    let unordered = ok(&mut e, q.clone());
    assert_eq!(unordered["search"]["inference"]["C"]["read_weight"], 2);
    q["params"]["position"]["rivers"]["C"] = json!(["7t", "9w", "3z"]);
    assert_eq!(ok(&mut e, q), unordered);
}

#[test]
fn a_dealer_repeat_adds_one_shared_follow_up_deal_only_when_enabled() {
    let mut q = example("adaptive");
    q["params"]["profile"] = json!({"level":4});
    q["params"]["bot_seed"] = json!("2");
    let mut regular = create();
    let fixed = ok(&mut regular, q.clone());
    assert!(
        fixed["evaluation"]["search"]
            .get("repeat_simulations")
            .is_none()
    );
    let mut e = Engine::play();
    let mut start = example("start");
    start["params"]["rules"] = json!({"dealer_continues":true});
    ok(&mut e, start);
    let repeat = ok(&mut e, q.clone());
    assert_eq!(ok(&mut e, q), repeat);
    assert_eq!(fixed["action"]["replace"], true);
    assert_eq!(repeat["action"]["replace"], false);
    assert_eq!(repeat["evaluation"]["search"]["repeat_simulations"], 9);
    for (id, full) in [("rotate", &fixed), ("repeat", &repeat)] {
        let demo = request(include_str!("../examples/l4-repeat.jsonl"), id);
        let subset = ok(&mut Engine::study(), demo);
        assert_eq!(subset["search"], full["evaluation"]["search"]);
        let pick = subset["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["probability"] == 1.0)
            .unwrap();
        assert_eq!(pick["action"], full["action"]);
    }
    for (a, b) in fixed["evaluation"]["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .zip(repeat["evaluation"]["candidates"].as_array().unwrap())
    {
        assert_eq!(a["action"], b["action"]);
        if let Some(est) = b.get("estimate") {
            let more = &est["repeat"];
            assert_eq!(more["mean_current"], a["estimate"]["mean_net"]);
            assert_eq!(more["rate"], est["attack"]["hu"]["rate"]);
            assert_eq!(
                est["mean_net"].as_f64().unwrap(),
                more["mean_current"].as_f64().unwrap() + more["mean_extra"].as_f64().unwrap()
            );
        }
    }
    assert_eq!(
        ok(&mut e, example("adaptive")),
        ok(&mut regular, example("adaptive"))
    );
}
