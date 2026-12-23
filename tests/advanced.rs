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
    let current = ok(&mut e, q.clone());
    assert_eq!(current["evaluation"]["profile"]["version"], 4);
    q["params"]["profile"]["version"] = json!(4);
    assert_eq!(ok(&mut e, q), current);
    assert!(current["evaluation"]["search"].get("opponents").is_none());
    assert_eq!(current["evaluation"]["search"]["inference"], json!({}));
    assert_eq!(current["evaluation"]["candidates"], b["candidates"]);
    assert_eq!(current["action"], new["action"]);
    assert_eq!(ok(&mut e, example("adaptive")), new);
    assert_eq!(ok(&mut e, example("switch")), old);
}

#[test]
fn budgets_are_bounded_frozen_and_non_recursive() {
    let profile = Profile::new(Strategy::MonteCarlo);
    let v = json!(profile);
    assert_eq!(v["level"], 4);
    assert_eq!(v["version"], 4);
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
        json!({"level":4,"version":10}),
        json!({"level":4,"known_levels":true}),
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
        let mut local = q.clone();
        local["params"]["profile"] = json!({"level":5,"version":3,"budget":{"samples":4}});
        let mut routes = local.clone();
        routes["params"]["profile"]["version"] = json!(4);
        let routes_turn = ok(&mut e, routes);
        assert!(routes_turn["evaluation"]["search"]["v3_baseline"].is_object());
        let wuhan_turn = ok(&mut e, local);
        assert!(wuhan_turn["evaluation"]["search"]["l3_baseline"].is_object());
        let mut act = request(include_str!("../examples/ai.jsonl"), "s3");
        act["params"]["game_id"] = json!(name);
        ok(&mut e, act);
        q["params"]["profile"]["version"] = json!(3);
        q["params"]["seat"] = json!("B");
        q["params"]["expect_rev"] = json!(1);
        let result = ok(&mut e, q.clone());
        q["id"] = json!(format!("wind-{name}"));
        q["params"]["profile"]["version"] = json!(4);
        q["params"]["wind"] = placement("lead")["params"]["wind"].clone();
        let tournament = ok(&mut e, q.clone());
        q["params"]["profile"]["version"] = json!(5);
        let estimated = ok(&mut e, q.clone());
        q["params"]["profile"]["version"] = json!(6);
        let calibrated = ok(&mut e, q.clone());
        q["params"]["profile"] = json!({"level":5,"version":3,"budget":{"samples":4}});
        let wuhan_claim = ok(&mut e, q);
        assert_eq!(estimated["evaluation"]["search"]["wind"]["remaining"], 1);
        assert_eq!(tournament["evaluation"]["search"]["wind"]["remaining"], 1);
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
        results.push((
            initial,
            result,
            tournament,
            estimated,
            calibrated,
            wuhan_turn,
            wuhan_claim,
            routes_turn,
        ));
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
    q["params"]["profile"]["version"] = json!(5);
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
    assert_eq!(limited["search"]["opponents"]["A"]["opening_discards"], 0);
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
    assert_eq!(
        unordered["search"]["opponents"],
        limited["search"]["opponents"]
    );
    q["params"]["position"]["rivers"]["C"] = json!(["7t", "9w", "3z"]);
    assert_eq!(ok(&mut e, q), unordered);
}

#[test]
fn a_dealer_repeat_adds_one_shared_follow_up_deal_only_when_enabled() {
    let mut q = example("adaptive");
    q["params"]["profile"] = json!({"level":4,"version":4});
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

fn placement(id: &str) -> Value {
    request(include_str!("../examples/l4-placement.jsonl"), id)
}

#[test]
fn placement_uses_score_gaps_and_rotations_but_keeps_net_samples_unchanged() {
    let mut e = create();
    let pick = |r: &Value| {
        r["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["probability"] == 1.)
            .unwrap()["action"]
            .clone()
    };
    let mut old = placement("lead");
    old["params"]["profile"]["version"] = json!(3);
    let baseline = ok(&mut e, old.clone());
    old["params"].as_object_mut().unwrap().remove("wind");
    assert_eq!(baseline, ok(&mut e, old.clone()));
    assert!(baseline["search"].get("wind").is_none());
    let north = json!({"type":"discard","tile":"4z"});
    let keep = json!({"type":"dan_gang","tile":"6z","replace":false});
    assert_eq!(pick(&baseline), north);

    for (id, left, rank, changed) in [
        ("early", 13, 1, false),
        ("lead", 1, 1, true),
        ("chase", 1, 4, false),
    ] {
        let q = placement(id);
        let r = ok(&mut e, q.clone());
        let context = &r["search"]["wind"];
        assert_eq!(context["remaining"], left);
        assert_eq!(context["rank"], rank);
        assert_eq!(context["scores"], q["params"]["wind"]["scores"]);
        assert_eq!(context["changed"], changed);
        assert_eq!(context["net_choice"], north);
        assert_eq!(&pick(&r), if changed { &keep } else { &north });
        // 改变积分和赛程只影响名次评价，不得重抽暗手、改变净分估计或写入局面。
        for (c, b) in r["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .zip(baseline["candidates"].as_array().unwrap())
        {
            let mut estimate = c["estimate"].clone();
            let projection = estimate.as_object_mut().unwrap().remove("wind").unwrap();
            assert_eq!(estimate, b["estimate"]);
            assert_eq!(projection["finish_rate"], if left == 1 { 1. } else { 0. });
            if changed && c["action"] == keep {
                assert_eq!(projection["projected_rank"], 1.125);
                assert_eq!(projection["first_rate"], 0.875);
                assert_eq!(context["ci95"], json!([0.125, 0.75]));
            }
        }
    }
    let mut live = example("adaptive");
    live["params"]["bot_seed"] = json!("15");
    live["params"]["profile"] = json!({"level":4,"version":4});
    live["params"]["wind"] = placement("lead")["params"]["wind"].clone();
    let decision = ok(&mut e, live.clone());
    // 新局采用第 5 版全求人规则，与上面的第 4 版旧牌例分别复算。
    let current = ok(&mut e, placement("current-lead"));
    let wind = &decision["evaluation"]["search"]["wind"];
    assert_eq!(wind, &current["search"]["wind"]);
    assert_eq!(wind["leader"], keep);
    assert_eq!(wind["ci95"], json!([-0.25, 0.75]));
    assert_eq!(wind["changed"], false);
    assert_eq!(decision["action"], north);
    live["params"].as_object_mut().unwrap().remove("wind");
    let free = ok(&mut e, live);
    assert_eq!(free["action"], north);
    assert!(free["evaluation"]["search"].get("wind").is_none());
}

#[test]
fn invalid_scorecards_are_rejected_and_a_truncated_search_keeps_l3() {
    let mut e = Engine::study();
    let mut q = placement("lead");
    for wind in [
        Value::Null,
        json!([0, {}]),
        json!({"rotations":0,"scores":{}}),
        json!({"rotations":16,"scores":q["params"]["wind"]["scores"]}),
        json!({"rotations":1,"scores":q["params"]["wind"]["scores"],"wall":[]}),
    ] {
        let mut invalid = q.clone();
        invalid["params"]["wind"] = wind;
        assert_eq!(e.request(invalid)["error"]["code"], "INVALID_PARAMS");
    }
    for score in [
        json!({"num":159,"den":1}),
        json!({"num":640,"den":4}),
        json!({"num":160,"den":1,"hand":[]}),
    ] {
        let mut invalid = q.clone();
        invalid["params"]["wind"]["scores"]["A"] = score;
        assert_eq!(e.request(invalid)["error"]["code"], "INVALID_PARAMS");
    }
    q["params"]["profile"]["budget"] = json!({"max_steps":1});
    let search = ok(&mut e, q)["search"].clone();
    assert_eq!(search["fallback"], "step_limit");
    assert!(search.get("wind").is_none());
}

#[test]
fn last_dealer_repeating_twice_keeps_the_wind_open_in_the_projection() {
    let mut q = placement("lead");
    q["params"]["position"]["rules"]["dealer_continues"] = json!(true);
    let r = ok(&mut Engine::study(), q);
    assert_eq!(r["search"]["wind"]["remaining"], 1);
    let rows = r["candidates"].as_array().unwrap();
    assert_eq!(rows[0]["estimate"]["repeat"]["rate"], 0.5);
    // 八组中四组连庄，其中一组再次连庄，仍有一个庄次待交。
    assert_eq!(rows[0]["estimate"]["wind"]["finish_rate"], 0.875);
    assert_eq!(rows[2]["estimate"]["wind"]["finish_rate"], 1.);
}

#[test]
fn per_seat_models_use_only_opening_discards_and_preserve_the_shortlist_and_inference() {
    let mut e = Engine::play();
    let query = |id| request(include_str!("../examples/l4-opponents.jsonl"), id);
    let old = ok(&mut e, query("unified"));
    let new = ok(&mut e, query("estimated"));
    assert_eq!(new, ok(&mut e, query("estimated")));
    for key in [
        "inference",
        "simulations",
        "baseline",
        "complete_samples",
        "candidates",
    ] {
        assert_eq!(old["search"][key], new["search"][key]);
    }
    assert_eq!(old["search"]["simulations"], 8);
    assert!(old["search"].get("opponents").is_none());
    let mix = &new["search"]["opponents"];
    assert!(mix.get("B").is_none());
    // 待决牌和被认领的牌能影响持牌推断，不能拿来伪造开局顺序。
    assert_eq!(
        mix["A"],
        json!({"opening_discards":2,"basic":63,"shape":337,"adaptive":461})
    );
    assert_eq!(mix["C"]["opening_discards"], 3);
    assert_eq!(mix["D"]["opening_discards"], 2);
    assert_ne!(mix["D"], mix["A"]);
    assert_ne!(
        old["candidates"][0]["estimate"],
        new["candidates"][0]["estimate"]
    );
    let recent = ok(&mut e, query("recent"));
    for s in ["A", "C", "D"] {
        assert_eq!(
            recent["search"]["opponents"][s],
            json!({"opening_discards":0,"basic":1,"shape":1,"adaptive":1})
        );
    }
    let mut q = query("estimated");
    q["params"]["actions"].as_array_mut().unwrap().reverse();
    let reversed = ok(&mut e, q);
    assert_eq!(reversed["search"]["opponents"], *mix);
    for c in new["candidates"].as_array().unwrap() {
        let other = reversed["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["action"] == c["action"])
            .unwrap();
        assert_eq!(c["estimate"], other["estimate"]);
    }
}

#[test]
fn opponent_levels_only_enter_the_study_reference_and_never_choose_the_hidden_hands() {
    let mut e = Engine::study();
    ok(&mut e, example("start"));
    let mut q = example("adaptive");
    q["params"]["profile"]["version"] = json!(4);
    let unified = ok(&mut e, q.clone());
    q["params"]["profile"]["version"] = json!(5);
    let estimated = ok(&mut e, q.clone());
    q["params"]["opponents"] =
        json!([{"level":3},{"level":4},{"level":3,"perception":{"level":0}}]);
    for method in ["ai.evaluate", "ai.decide"] {
        q["method"] = json!(method);
        let mut query = q.clone();
        if method == "ai.evaluate" {
            query["params"].as_object_mut().unwrap().remove("explain");
        }
        assert_eq!(e.request(query)["error"]["code"], "INVALID_PARAMS");
    }
    q["method"] = json!("arena.decide");
    assert_eq!(create().request(q.clone())["error"]["code"], "FORBIDDEN");
    let reference = ok(&mut e, q.clone());
    // L3 和 L4 都使用攻防代理，忽略对手的感知配置，不递归。
    assert_eq!(
        reference["evaluation"]["search"],
        unified["evaluation"]["search"]
    );
    assert_eq!(
        reference["evaluation"]["candidates"],
        unified["evaluation"]["candidates"]
    );
    q["params"]["opponents"] = json!([{"level":0},{"level":1},{"level":2}]);
    let weak = ok(&mut e, q.clone());
    assert_ne!(
        reference["evaluation"]["candidates"],
        weak["evaluation"]["candidates"]
    );
    assert!(weak["evaluation"]["search"].get("opponents").is_none());
    q["params"]["profile"]["version"] = json!(4);
    assert_eq!(e.request(q.clone())["error"]["code"], "INVALID_PARAMS");
    q["params"]["profile"]["version"] = json!(5);
    q["params"].as_object_mut().unwrap().remove("opponents");
    assert_eq!(e.request(q.clone())["error"]["code"], "INVALID_PARAMS");
    q["method"] = json!("ai.decide");
    assert_eq!(ok(&mut e, q), estimated);
}

fn strength(id: &str) -> Value {
    request(include_str!("../examples/l4-strength.jsonl"), id)
}

#[test]
fn calibrated_rollouts_separate_level_estimates_from_the_actual_budget() {
    let mut e = Engine::play();
    let now = ok(&mut e, strength("current"));
    let mut q = strength("history");
    let previous = ok(&mut e, q.clone());
    for field in ["inference", "simulations", "complete_samples", "baseline"] {
        assert_eq!(now["search"][field], previous["search"][field]);
    }
    assert_eq!(now["search"]["simulations"], 16);
    let mixes = &previous["search"]["opponents"];
    assert!(mixes.get("B").is_none());
    for s in ["A", "C", "D"] {
        let m = &mixes[s];
        assert_eq!(m["evidence"]["previous_hands"], 3);
        assert_eq!(
            ["basic", "shape", "adaptive"]
                .map(|k| m[k].as_u64().unwrap())
                .iter()
                .sum::<u64>(),
            8
        );
    }
    let c = &mixes["C"];
    assert_eq!(c["evidence"]["chi"], 1);
    assert_eq!(c["evidence"]["peng"], 1);
    assert_eq!(c["adaptive"], 4);
    assert_eq!(now["search"]["opponents"]["C"]["adaptive"], 1);
    assert_eq!(mixes["A"]["basic"], 7);
    assert_eq!(mixes["D"]["shape"], 6);
    assert!(previous["search"]["wind"].get("form").is_none());
    q["params"]["wind"]["form"]["logits"][1] = json!([-96, 96]); // 本人的旧记录不参与对手预测
    assert_eq!(ok(&mut e, q.clone()), previous);
    q["params"]["actions"].as_array_mut().unwrap().reverse();
    let reversed = ok(&mut e, q);
    for row in previous["candidates"].as_array().unwrap() {
        let other = reversed["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["action"] == row["action"])
            .unwrap();
        assert_eq!(row["estimate"], other["estimate"]);
    }
}

#[test]
fn retrained_opponents_change_the_rollout_without_changing_the_deal_or_candidates() {
    let mut e = Engine::play();
    let data = include_str!("../examples/l4-retrained.jsonl");
    let mut q = request(data, "mixed-v7");
    let old = ok(&mut e, q.clone());
    q["params"]["profile"]["version"] = json!(8);
    let updated = ok(&mut e, q);
    assert_eq!(updated, ok(&mut e, request(data, "mixed-v8")));
    assert_eq!(old["profile"]["budget"], updated["profile"]["budget"]);
    for field in ["inference", "baseline", "candidates"] {
        assert_eq!(old["search"][field], updated["search"][field]);
    }
    for (r, pick, samples) in [(&old, "pass", 8), (&updated, "peng", 4)] {
        assert_eq!(r["search"]["complete_samples"], samples);
        let chosen = r["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["probability"] == 1.)
            .unwrap();
        assert_eq!(chosen["action"]["type"], pick);
    }
}

#[test]
fn v8_uses_its_own_history_and_respects_limited_memory() {
    let mut e = Engine::play();
    let mut q = strength("history");
    q["params"]["profile"]["version"] = json!(7);
    let original = ok(&mut e, q.clone());
    let prior = json!([[0, 0], [0, 0], [-96, 96], [0, 0]]);
    q["params"]["wind"]["form"]["logits_v8"] = prior.clone();
    assert_eq!(ok(&mut e, q.clone()), original);

    q["params"]["profile"]["version"] = json!(8);
    let updated = ok(&mut e, q.clone());
    let c = &updated["search"]["opponents"]["C"]["evidence"];
    assert_eq!(c["previous_hands"], 3);
    assert_eq!(c["likelihood"][1], 10000);
    // 没有 v8 摘要的存档沿用唯一一份已知历史。
    let mut legacy = q.clone();
    legacy["params"]["wind"]["form"]
        .as_object_mut()
        .unwrap()
        .remove("logits_v8");
    legacy["params"]["wind"]["form"]["logits"] = prior;
    assert_eq!(ok(&mut e, legacy), updated);
    q["params"]["profile"]["perception"] = json!({"level":3});
    let limited = ok(&mut e, q.clone());
    q["params"]["wind"].as_object_mut().unwrap().remove("form");
    assert_eq!(ok(&mut e, q), limited);
}

#[test]
fn short_memory_cannot_recover_the_history_or_the_start_of_the_river() {
    let mut e = Engine::play();
    for level in 0..4 {
        let mut q = strength("limited");
        q["params"]["profile"]["perception"] = json!({"level":level});
        let r = ok(&mut e, q.clone());
        let m = &r["search"]["opponents"]["C"];
        assert_eq!(m["evidence"]["previous_hands"], 0);
        assert_eq!(m["opening_discards"], 0);
        assert_eq!(m["evidence"]["chi"], 1);
        q["params"]["wind"].as_object_mut().unwrap().remove("form");
        assert_eq!(ok(&mut e, q), r);
    }
    for version in [4, 5] {
        let mut q = strength("history");
        q["params"]["profile"]["version"] = json!(version);
        let r = ok(&mut e, q.clone());
        q["params"]["wind"].as_object_mut().unwrap().remove("form");
        assert_eq!(ok(&mut e, q), r);
    }
    let mut q = strength("history");
    q["params"]["profile"]["perception"] = json!({"discard_order_memory":0});
    let r = ok(&mut e, q.clone());
    q["params"]["position"]["rivers"]["C"] = json!(["7t", "9w", "3z"]);
    assert_eq!(ok(&mut e, q), r);
}

#[test]
fn invalid_behavior_history_and_actual_profiles_are_not_accepted() {
    let mut e = Engine::play();
    for (field, bad) in [
        ("hands", json!(0)),
        ("hands", json!(1000001)),
        ("hands", json!(-1)),
        ("logits", json!([[0, 97], [0, 0], [0, 0], [0, 0]])),
        ("logits", json!([[0, 0]])),
        ("logits_v8", json!([[0, 0], [0, 0], [-97, 0], [0, 0]])),
        ("actual_levels", json!([3, 1, 2, 3])),
    ] {
        let mut q = strength("history");
        q["params"]["wind"]["form"][field] = bad;
        assert_eq!(e.request(q)["error"]["code"], "INVALID_PARAMS");
    }
    let mut q = strength("history");
    q["params"]["opponents"] = json!([{"level":1},{"level":2},{"level":3}]);
    assert_eq!(e.request(q)["error"]["code"], "INVALID_PARAMS");
}

#[test]
fn revisit_the_strong_table_disagreement_without_the_hidden_deal() {
    let mut e = Engine::play();
    let mut q = strength("strong-v6");
    for (v, interval, choice) in [
        (4, [-20., 350.], "9t"),
        (5, [12.5, 352.5], "4w"),
        (6, [125., 525.], "4w"),
    ] {
        q["params"]["profile"]["version"] = json!(v);
        let r = ok(&mut e, q.clone());
        assert_eq!(r["search"]["ci95"], json!(interval));
        let chosen = r["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["probability"] == 1.)
            .unwrap();
        assert_eq!(chosen["action"]["tile"], choice);
    }
}

#[test]
#[ignore = "对同一公开局面只改变采样种子，检查建议稳定性"]
fn strong_table_seed_sensitivity() {
    use std::collections::BTreeMap;
    let mut e = Engine::play();
    let mut q = strength("strong-v6");
    for samples in [8, 32] {
        for version in [4, 5, 6, 7, 8, 9] {
            q["params"]["profile"] =
                json!({"level":4,"version":version,"budget":{"samples":samples}});
            let mut frequencies = BTreeMap::new();
            for seed in 31001..=31032 {
                q["params"]["bot_seed"] = json!(seed.to_string());
                let r = ok(&mut e, q.clone());
                let chosen = r["candidates"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|c| c["probability"] == 1.)
                    .unwrap();
                *frequencies.entry(chosen["action"].to_string()).or_insert(0) += 1;
            }
            println!("v{version} samples={samples} {frequencies:?}");
        }
    }
}

fn stability(id: &str) -> Value {
    request(include_str!("../examples/l4-stability.jsonl"), id)
}

fn selected(r: &Value) -> &Value {
    let rows = r["candidates"].as_array().unwrap();
    let mut choices = rows.iter().filter(|c| c["probability"] == 1.);
    let selected = &choices.next().unwrap()["action"];
    assert!(choices.next().is_none());
    selected
}

#[test]
fn v7_stops_only_to_keep_l3_and_reports_the_lineups_it_actually_used() {
    let mut e = Engine::study();
    let r = ok(&mut e, stability("early-stop"));
    let s = &r["search"];
    assert_eq!(
        s["stability"],
        json!({"limit":8,"pilot_samples":4,"confirmation_samples":0,"net":null,"placement":null})
    );
    assert_eq!(s["simulations"], 8);
    assert_eq!(s["complete_samples"], 4);
    assert_eq!(selected(&r), &s["baseline"]);
    assert_eq!(s["wind"]["changed"], false);
    for mix in s["opponents"].as_object().unwrap().values() {
        assert_eq!(mix["evidence"]["previous_hands"], 3);
        assert_eq!(
            ["basic", "shape", "adaptive"]
                .map(|k| mix[k].as_u64().unwrap())
                .iter()
                .sum::<u64>(),
            4
        );
    }
    let mut q = strength("limited");
    q["params"]["profile"]["version"] = json!(7);
    let limited = ok(&mut e, q.clone());
    q["params"]["wind"].as_object_mut().unwrap().remove("form");
    assert_eq!(limited, ok(&mut e, q));
}

#[test]
fn full_v7_batches_reuse_v6_estimates_even_when_the_final_choices_differ() {
    let mut e = Engine::study();
    for (id, reason) in [("confirmed", "confirmed"), ("disagree", "pilot_disagrees")] {
        let mut q = stability(id);
        let r = ok(&mut e, q.clone());
        assert_eq!(ok(&mut e, q.clone()), r);
        q["params"]["profile"]["version"] = json!(6);
        let v6 = ok(&mut e, q);
        assert!(v6["search"].get("stability").is_none());
        assert_eq!(v6["search"]["opponents"], r["search"]["opponents"]);
        assert_eq!(v6["search"]["ci95"], r["search"]["ci95"]);
        assert_eq!(v6["search"]["evidence"], "positive_interval");
        for (c, d) in r["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .zip(v6["candidates"].as_array().unwrap())
        {
            assert_eq!(c["estimate"], d["estimate"]);
        }
        let check = &r["search"]["stability"]["net"];
        assert_eq!(check["outcome"], reason);
        assert_eq!(check["strong_threats"], json!(["C"]));
        assert_eq!(selected(&v6), &r["search"]["leader"]);
        assert_eq!(
            selected(&r),
            &r["search"][if id == "confirmed" {
                "leader"
            } else {
                "baseline"
            }]
        );
    }
}

#[test]
fn v7_rechecks_last_dealer_placement_including_repeat_income() {
    let mut e = Engine::study();
    let r = ok(&mut e, stability("last-dealer"));
    let s = &r["search"];
    assert_eq!(s["stability"]["placement"]["outcome"], "single_gain");
    assert_eq!(s["wind"]["changed"], false);
    assert_eq!(selected(&r), &s["wind"]["net_choice"]);
    let mut q = stability("repeat");
    let r = ok(&mut e, q.clone());
    let s = &r["search"];
    assert_eq!(s["stability"]["net"]["outcome"], "single_gain");
    assert_eq!(s["stability"]["placement"]["outcome"], "confirmed");
    assert_eq!(s["wind"]["changed"], true);
    assert_eq!(selected(&r), &s["wind"]["leader"]);
    assert_eq!(s["repeat_simulations"], 8);
    q["params"]["profile"]["version"] = json!(6);
    let v6 = ok(&mut e, q);
    assert_eq!(s["repeat_simulations"], v6["search"]["repeat_simulations"]);
    assert_eq!(s["mean_delta"], v6["search"]["mean_delta"]);
    assert_eq!(s["wind"]["leader"], v6["search"]["wind"]["leader"]);
}

#[test]
fn v7_handles_minimum_and_odd_budgets_and_never_ranks_truncated_groups() {
    let mut e = Engine::study();
    let mut q = stability("confirmed");
    for n in [2, 3, 5, 9] {
        q["params"]["profile"]["budget"] = json!({"samples":n});
        let r = ok(&mut e, q.clone());
        let s = &r["search"];
        let check = &s["stability"];
        assert_eq!(check["pilot_samples"], n / 2);
        let used = s["complete_samples"].as_u64().unwrap();
        assert!(used == n || (n >= 4 && used == n / 2));
        assert_eq!(check["confirmation_samples"], used - n / 2);
        assert_eq!(s["simulations"], 3 * used);
    }
    q["params"]["profile"]["budget"] = json!({"samples":8,"max_steps":1});
    let r = ok(&mut e, q);
    assert_eq!(r["search"]["fallback"], "step_limit");
    assert!(r["search"].get("stability").is_none());
    assert_eq!(selected(&r), &r["search"]["baseline"]);
}

fn defense_example(id: &str) -> Value {
    request(include_str!("../examples/l4-defense.jsonl"), id)
}

#[test]
fn forecast_can_block_a_risky_rollout_or_add_a_safer_discard_without_losing_waits() {
    let mut e = Engine::play();
    for key in ["44020-D", "44011-D", "44043-B", "44008-C"] {
        let previous = ok(&mut e, defense_example(&format!("{key}-v8")));
        let q = defense_example(&format!("{key}-v9"));
        let new = ok(&mut e, q.clone());
        assert_eq!(new, ok(&mut e, q));
        assert!(previous["search"].get("defense").is_none());
        let check = &new["search"]["defense"];
        assert_eq!(check["changed"], true);
        assert_eq!(previous["search"]["baseline"], new["search"]["baseline"]);
        let rows = new["candidates"].as_array().unwrap();
        let by_action = |a: &Value| rows.iter().find(|c| &c["action"] == a).unwrap();
        let old = by_action(&check["before"]);
        let safer = by_action(&check["selected"]);
        assert_eq!(safer["probability"], 1.);
        assert_eq!(old["probability"], 0.);
        assert_eq!(rows.iter().filter(|c| c["probability"] == 1.).count(), 1);
        for metric in ["deal_in", "expected_loss"] {
            assert!(
                safer["estimate"]["forecast"][metric].as_f64().unwrap()
                    < old["estimate"]["forecast"][metric].as_f64().unwrap()
            );
        }
        assert!(
            safer["facts"]["live_waits"].as_u64().unwrap_or(0)
                >= old["facts"]["live_waits"].as_u64().unwrap_or(0)
        );
        assert_eq!(
            new["search"]["simulations"].as_u64().unwrap(),
            8 * new["search"]["candidates"].as_u64().unwrap()
        );
        for c in previous["candidates"].as_array().unwrap() {
            assert!(c["estimate"].get("forecast").is_none());
            let same = by_action(&c["action"]);
            assert_eq!(same["facts"], c["facts"]);
            if c["action"] == safer["action"] && key == "44008-C" {
                assert!(c.get("estimate").is_none());
            }
        }
        if key == "44020-D" {
            assert_eq!(old["action"]["tile"], "5w");
            assert_eq!(old["estimate"]["forecast"]["immediate_hits"], 0);
            assert_eq!(old["estimate"]["mean_net"], 375.);
            assert_eq!(safer["action"]["tile"], "1w");
            assert_eq!(safer["estimate"]["mean_net"], 270.);
            assert_eq!(new["search"]["leader"], old["action"]);
            assert_eq!(new["search"]["stability"]["net"]["outcome"], "confirmed");
        }
    }
}

#[test]
fn forecast_excludes_impossible_single_waits_under_both_full_hand_rules() {
    let mut q = request(include_str!("../examples/l3.jsonl"), "defend");
    let p = &mut q["params"]["position"];
    p["melds"]["B"].as_array_mut().unwrap().extend([
        json!({"type":"chi","tiles":["1t","2t","3t"],"take":"1t","from":"A"}),
        json!({"type":"peng","tiles":["1z","1z","1z"],"take":"1z","from":"D"}),
    ]);
    p["singles"]["B"] = json!(["5z", "5z"]);
    p["wall_left"] = json!(77);
    q["params"]["profile"] = json!({"level":4,"version":9,"budget":{"samples":2}});
    for big in [true, false] {
        q["params"]["position"]["rules"] = json!({"quan_qiu_ren_da_hu":big});
        let r = ok(&mut Engine::play(), q.clone());
        let rows = r["candidates"].as_array().unwrap();
        assert!(rows[0]["estimate"]["forecast"]["deal_in"].as_f64().unwrap() > 0.);
        for c in &rows[1..] {
            assert_eq!(c["facts"]["tactics"]["threats"]["B"]["possible_win"], false);
            assert_eq!(c["estimate"]["forecast"]["deal_in"], 0.);
            assert_eq!(c["estimate"]["forecast"]["expected_loss"], 0.);
        }
    }
}

#[test]
fn defense_obeys_limited_memory_and_incomplete_search_fallback() {
    let mut e = Engine::play();
    let mut q = defense_example("44043-B-v9");
    q["params"]["profile"]["perception"] = json!({"discard_order_memory":0});
    let answer = ok(&mut e, q.clone());
    assert!(answer["search"]["defense"].is_object());
    for river in q["params"]["position"]["rivers"]
        .as_object_mut()
        .unwrap()
        .values_mut()
    {
        river.as_array_mut().unwrap().reverse();
    }
    assert_eq!(ok(&mut e, q.clone()), answer);
    q["params"]["profile"]["budget"] = json!({"samples":2,"candidates":2,"max_steps":1});
    let fallback = ok(&mut e, q);
    assert_eq!(fallback["search"]["fallback"], "step_limit");
    assert!(fallback["search"].get("defense").is_none());
    for c in fallback["candidates"].as_array().unwrap() {
        assert!(c.get("estimate").is_none());
        assert_eq!(
            c["probability"] == 1.,
            c["action"] == fallback["search"]["baseline"]
        );
    }
}

fn personal(id: &str) -> Value {
    request(include_str!("../examples/l5.jsonl"), id)
}

#[test]
fn l5_changes_simulated_choices_but_keeps_v9_inference_and_candidates() {
    let mut e = Engine::play();
    let old = ok(&mut e, personal("personal-strong-v9"));
    let mut q = personal("personal-strong-l5");
    let new = ok(&mut e, q.clone());
    q["params"]["profile"] = json!({"level":5});
    assert_eq!(ok(&mut e, q), new);
    assert_eq!(new["profile"]["strategy"], "personalized");
    assert_eq!(new["profile"]["version"], 1);
    for key in ["baseline", "inference", "opponents"] {
        assert_eq!(old["search"][key], new["search"][key]);
    }
    for (a, b) in old["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .zip(new["candidates"].as_array().unwrap())
    {
        assert_eq!(a["action"], b["action"]);
        assert_eq!(a.get("estimate").is_some(), b.get("estimate").is_some());
    }
    assert!(old["search"].get("personal").is_none());
    let rows = &new["search"]["personal"];
    assert_eq!(rows.as_object().unwrap().len(), 3);
    assert!(rows.get("A").is_none());
    assert_eq!(
        rows["B"]["current"],
        json!({"chi":1,"peng":0,"discards":4,"outer":4,"jiang":0})
    );
    assert_ne!(rows["B"]["weights"], rows["C"]["weights"]);
    assert_eq!(selected(&old)["tile"], "1t");
    assert_eq!(selected(&new)["tile"], "9t");
    let limited = ok(&mut e, personal("personal-strong-m0"));
    let others = &limited["search"]["personal"];
    for h in others.as_object().unwrap().values() {
        assert_eq!(h["current"]["discards"], 0);
    }
    assert_eq!(others["B"]["current"]["chi"], 1);
    assert_eq!(
        others["D"]["weights"],
        json!({"chi":100,"peng":100,"outer":100,"jiang":100})
    );
}

#[test]
fn personal_history_is_seat_specific_and_respects_short_memory_and_random_guard() {
    let mut e = Engine::play();
    let current = ok(&mut e, personal("personal-only-current"));
    let mut q = personal("personal-only-l5");
    let full = ok(&mut e, q.clone());
    assert_eq!(selected(&current)["tile"], "4t");
    assert_eq!(selected(&full)["tile"], "7t");
    let h = &full["search"]["personal"];
    assert_eq!(h["A"]["random_guard"], true);
    assert_eq!(
        h["A"]["weights"],
        json!({"chi":100,"peng":100,"outer":100,"jiang":100})
    );
    for (i, s) in ["A", "B", "C"].iter().enumerate() {
        assert_eq!(h[s]["previous_hands"], 1);
        assert_eq!(
            h[s]["previous"],
            q["params"]["wind"]["form"]["personal"]["seats"][i]
        );
        let old = &current["search"]["personal"][s];
        assert_eq!(old["previous_hands"], 0);
        assert_eq!(old["current"], h[s]["current"]);
        assert_eq!(
            current["search"]["opponents"][s]["evidence"],
            full["search"]["opponents"][s]["evidence"]
        );
    }
    for level in 0..4 {
        q["params"]["profile"]["perception"] = json!({"level":level});
        let mut empty = q.clone();
        empty["params"]["wind"]
            .as_object_mut()
            .unwrap()
            .remove("form");
        let limited = ok(&mut e, q.clone());
        assert_eq!(limited["search"]["personal"]["C"]["previous_hands"], 0);
        assert_eq!(limited, ok(&mut e, empty));
    }
}

#[test]
fn personal_history_rejects_impossible_or_private_evidence() {
    let mut e = Engine::play();
    for (pointer, bad) in [
        ("/hands", json!(0)),
        ("/hands", json!(2)),
        ("/seats/2/chi", json!(5)),
        ("/seats/2/discards", json!(137)),
        ("/seats/2/outer", json!(u32::MAX)),
        ("/seats/2", json!([0, 0, 0, 0, 0])),
        (
            "/seats/2",
            json!({"chi":0, "peng":0, "discards":1, "outer":1, "jiang":1}),
        ),
        (
            "/seats/2",
            json!({"chi":0, "peng":0, "discards":0, "outer":0, "jiang":0, "level":1}),
        ),
    ] {
        let mut q = personal("personal-only-l5");
        *q["params"]["wind"]["form"]["personal"]
            .pointer_mut(pointer)
            .unwrap() = bad;
        assert_eq!(e.request(q)["error"]["code"], "INVALID_PARAMS", "{pointer}");
    }
}

#[test]
fn same_level_styles_change_explained_choices_not_legality() {
    for (name, term, weight) in [
        ("aggressive", "IMPROVEMENTS", 2),
        ("defensive", "DISCARD_RISK", -6),
        ("big_hand", "BIG_HAND", 26),
    ] {
        let fixture = include_str!("../examples/l5-styles.jsonl");
        let mut engine = Engine::play();
        let q = request(fixture, &format!("play-{name}-candidate"));
        let base = ok(
            &mut engine,
            request(fixture, &format!("play-{name}-baseline")),
        );
        let r = ok(&mut engine, q.clone());
        assert_eq!(r["profile"]["style"], name);
        assert_ne!(selected(&base), selected(&r));
        let rows = r["candidates"].as_array().unwrap();
        let actions: Vec<_> = rows.iter().map(|c| &c["action"]).collect();
        assert_eq!(json!(actions), q["params"]["actions"]);
        let winner = rows.iter().find(|c| c["action"] == *selected(&r)).unwrap();
        assert!(
            winner["terms"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["code"] == term && t["weight"] == weight)
        );
        assert_eq!(ok(&mut engine, q), r);
    }
}

#[test]
fn v2_only_infers_style_from_attributed_public_counts() {
    let mut e = Engine::play();
    let mut q = personal("personal-strong-l5");
    let v1 = ok(&mut e, q.clone());
    q["params"]["profile"]["version"] = json!(2);
    let v2 = ok(&mut e, q.clone());
    for field in ["inference", "baseline"] {
        assert_eq!(v1["search"][field], v2["search"][field]);
    }
    assert_eq!(selected(&v1)["tile"], "9t");
    assert_eq!(selected(&v2)["tile"], "1t");
    for s in ["B", "C", "D"] {
        let old = &v1["search"]["personal"][s];
        let now = &v2["search"]["personal"][s];
        assert!(old.get("style").is_none());
        assert_eq!(old["current"], now["current"]);
        assert_eq!(
            now["style"]
                .as_object()
                .unwrap()
                .values()
                .map(|x| x.as_u64().unwrap())
                .sum::<u64>(),
            1000
        );
        assert_ne!(old["weights"], now["weights"]);
    }
    // 本人改变打法不应泄露其他玩家的实际配置，也不改变对手风格的证据。
    q["params"]["profile"]["style"] = json!("defensive");
    let defender = ok(&mut e, q);
    assert_eq!(defender["search"]["personal"], v2["search"]["personal"]);
}

#[test]
fn styles_follow_the_seat_and_are_suppressed_when_random_or_forgotten() {
    let mut e = Engine::play();
    let mut q = personal("personal-only-l5");
    q["params"]["profile"]["version"] = json!(2);
    let full = ok(&mut e, q.clone());
    let h = &full["search"]["personal"];
    assert_eq!(h["A"]["random_guard"], true);
    assert!(h["A"].get("style").is_none());
    assert!(h["B"]["style"].is_object());
    let mut modified = q.clone();
    modified["params"]["wind"]["form"]["personal"]["seats"][1] =
        json!({"chi":0,"peng":4,"outer":0,"jiang":1,"discards":3});
    let changed = ok(&mut e, modified);
    assert_ne!(h["B"]["style"], changed["search"]["personal"]["B"]["style"]);
    assert_eq!(h["C"], changed["search"]["personal"]["C"]);
    for m in 0..4 {
        q["params"]["profile"]["perception"] = json!({"level":m});
        let limited = ok(&mut e, q.clone());
        for s in ["A", "B", "C"] {
            let seat = &limited["search"]["personal"][s];
            assert_eq!(seat["previous_hands"], 0);
            assert!(seat.get("style").is_none());
        }
        let mut base = q.clone();
        base["params"]["profile"]["version"] = json!(1);
        assert_eq!(limited["search"], ok(&mut e, base)["search"]);
    }
}

fn wuhan(id: &str) -> Value {
    request(include_str!("../examples/l5-wuhan.jsonl"), id)
}

#[test]
fn wuhan_reserves_distinct_pi_plans_and_keeps_the_original_fallback() {
    let mut e = Engine::study();
    let v2 = ok(&mut e, wuhan("pi-v2"));
    let mut q = wuhan("pi-v3");
    let v3 = ok(&mut e, q.clone());
    let estimates = |r: &Value| {
        r["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c.get("estimate").is_some())
            .map(|c| c["wuhan"]["route"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(estimates(&v2), vec![Value::Null; 3]);
    assert_eq!(estimates(&v3), vec!["stop_pi", "draw_pi", "hold_pi"]);
    let s = &v3["search"];
    assert_eq!(s["complete_samples"], 8);
    assert_eq!(s["simulations"], 24);
    assert_eq!(s["l3_baseline"], v2["search"]["baseline"]);
    assert_eq!(s["personal"], v2["search"]["personal"]);
    assert_eq!(
        selected(&v3),
        &json!({"type":"dan_gang","tile":"6b","replace":true})
    );
    assert_eq!(ok(&mut e, q.clone()), v3);

    q["params"]["profile"]["budget"] = json!({"candidates":2,"samples":4});
    assert_eq!(
        estimates(&ok(&mut e, q.clone())),
        vec!["draw_pi", "hold_pi"]
    );
    q["params"]["profile"]["budget"]["max_steps"] = json!(1);
    let short = ok(&mut e, q);
    assert_eq!(short["search"]["fallback"], "step_limit");
    assert_eq!(selected(&short), &s["l3_baseline"]);
    assert!(estimates(&short).is_empty());
}

#[test]
fn wuhan_lai_opening_and_kong_projections_preserve_adjudication() {
    let mut e = Engine::study();
    for (id, n) in [("lai-1", 1), ("lai-2", 2)] {
        let r = ok(&mut e, wuhan(id));
        let rows = r["candidates"].as_array().unwrap();
        let draw = rows
            .iter()
            .find(|c| c["wuhan"]["route"] == "draw_lai")
            .unwrap();
        // 杠最后一张会退一向听，不挤掉普通舍牌。双癞时保留杠和留两条路线。
        assert_eq!(draw.get("estimate").is_some(), n == 2);
        if n == 1 {
            let mut q = wuhan(id);
            q["params"]["profile"]["version"] = json!(2);
            let previous = ok(&mut e, q);
            for (c, old) in rows.iter().zip(previous["candidates"].as_array().unwrap()) {
                assert_eq!(c["estimate"], old["estimate"]);
            }
        }
        assert!(
            rows.iter()
                .any(|c| c["wuhan"]["route"] == "hold_lai" && c.get("estimate").is_some())
        );
        assert_eq!(draw["wuhan"]["lai_left"], n - 1);
        assert_eq!(draw["facts"]["fixed_fan"], 2);
        assert_eq!(
            draw["wuhan"]["lai_adjustment"],
            if n == 1 { -12 } else { 14 }
        );
        assert_eq!(
            selected(&r)["type"],
            if n == 1 { "discard" } else { "dan_gang" }
        );
    }
    let r = ok(&mut e, wuhan("open-kong"));
    assert_eq!(r["search"]["complete_samples"], 8);
    let rows = r["candidates"].as_array().unwrap();
    assert_eq!(rows[0]["wuhan"]["route"], "pass");
    assert!(rows[0].get("estimate").is_some());
    for c in &rows[1..] {
        assert_eq!(c["wuhan"]["route"], "open");
        assert_eq!(c["facts"]["follow_up"]["type"], "an_gang");
        assert_eq!(c["facts"]["fixed_fan"], 3);
        assert_eq!(
            c["wuhan"]["thresholds"]["hard_draw"],
            json!({"B":6,"C":6,"D":6})
        );
        assert_eq!(c["wuhan"]["thresholds"]["six_gap"], 0);
        assert_eq!(c["wuhan"]["thresholds"]["gold_gap"], 4);
        assert!(c["wuhan"]["fan_adjustment"].as_i64().unwrap() > 0);
    }
}

#[test]
fn wuhan_respects_zero_pi_fan_red_and_limited_memory() {
    let mut e = Engine::study();
    let mut q = wuhan("pi-v3");
    q["params"]["position"]["rules"]["pi_fan"] = json!(0);
    q["params"]["profile"]["perception"] = json!({"level":0});
    let r = ok(&mut e, q);
    assert!(r["search"]["fallback"].is_null());
    assert!(
        r["search"]["personal"]
            .as_object()
            .unwrap()
            .values()
            .all(|x| x.get("style").is_none())
    );
    for c in r["candidates"].as_array().unwrap() {
        let red = c["action"]["tile"] == "5z";
        assert_eq!(
            c["wuhan"]["thresholds"]["hard_draw"]["B"],
            if red { 4 } else { 3 }
        );
        assert_eq!(
            c["wuhan"]["thresholds"]["soft_draw"]["B"],
            if red { 3 } else { 2 }
        );
    }
}

#[test]
fn wuhan_reports_conditional_exposure_separately_from_actual_rollout_net() {
    let mut e = Engine::study();
    for (id, zero_fan, expected) in [
        ("pi-assist", false, json!({"before":0,"after":10})),
        ("pi-closed", false, json!({"before":80,"after":60})),
        ("pi-closed", true, json!({"before":80,"after":40})),
    ] {
        let mut q = wuhan(id);
        if zero_fan {
            q["params"]["position"]["rules"] = json!({"pi_fan":0});
        }
        let result = ok(&mut e, q);
        let mut compared = 0;
        for c in result["candidates"].as_array().unwrap() {
            let plan = &c["wuhan"];
            let changes = plan["exposure"].as_object().unwrap();
            if c["action"]["type"] == "dan_gang" {
                assert_eq!(changes["B"], expected);
                assert_eq!(changes.len(), 1);
                compared += 1;
            } else {
                assert!(changes.is_empty());
            }
            let adjustments = [
                "fan_adjustment",
                "opening_adjustment",
                "exposure_adjustment",
                "lai_adjustment",
            ]
            .into_iter()
            .map(|k| plan[k].as_i64().unwrap())
            .sum::<i64>();
            assert_eq!(
                plan["priority"],
                c["score"].as_f64().unwrap() as i64 + adjustments
            );
        }
        assert_eq!(compared, 2);
    }
}

#[test]
fn wuhan_can_open_a_closed_dead_wait_but_steps_exhausted_restore_l3() {
    let mut e = Engine::study();
    let old = ok(&mut e, wuhan("open-v2"));
    let mut q = wuhan("open-v3");
    let r = ok(&mut e, q.clone());
    assert_eq!(selected(&old)["type"], "pass");
    assert_eq!(r["search"]["l3_baseline"], old["search"]["baseline"]);
    assert_eq!(r["search"]["baseline"]["type"], "peng");
    assert_eq!(selected(&r)["type"], "peng");
    let rows = r["candidates"].as_array().unwrap();
    let pass = rows.iter().find(|c| c["action"]["type"] == "pass").unwrap();
    assert_eq!(pass["facts"]["shanten"], 0);
    assert_eq!(pass["facts"]["live_waits"], 0);
    let open = rows.iter().find(|c| c["action"]["type"] == "peng").unwrap();
    assert_eq!(open["facts"]["shanten"], 1);
    assert_eq!(open["wuhan"]["thresholds"]["six_gap"], 0);
    assert!(open["wuhan"]["opening_adjustment"].as_i64().unwrap() > 0);
    assert!(
        open["wuhan"]["priority"].as_i64().unwrap() > pass["wuhan"]["priority"].as_i64().unwrap()
    );
    q["params"]["profile"]["budget"]["max_steps"] = json!(1);
    let capped = ok(&mut e, q);
    assert_eq!(capped["search"]["fallback"], "step_limit");
    assert_eq!(selected(&capped), &r["search"]["l3_baseline"]);
}

fn route_example(id: &str) -> Value {
    request(include_str!("../examples/l5-routes.jsonl"), id)
}

#[test]
fn v4_preserves_nearby_big_hands_without_changing_actions_or_v3() {
    let mut e = Engine::study();
    for (case, claim, pattern) in [
        ("peng", "chi", "peng_peng_hu"),
        ("qing", "peng", "qing_wan"),
        ("jiang", "chi", "jiang_yi_se"),
    ] {
        let old = ok(&mut e, route_example(&format!("{case}-v3")));
        let mut q = route_example(&format!("{case}-v4"));
        let new = ok(&mut e, q.clone());
        assert_eq!(selected(&old)["type"], claim);
        assert_eq!(selected(&new)["type"], "pass");
        assert_eq!(new["search"]["v3_baseline"], old["search"]["baseline"]);
        assert_eq!(new["search"]["complete_samples"], 8);
        assert_eq!(new["search"]["simulations"], 16);
        assert_eq!(new["search"]["personal"], old["search"]["personal"]);
        let pair = new["candidates"].as_array().unwrap();
        for (a, b) in pair.iter().zip(old["candidates"].as_array().unwrap()) {
            for key in ["action", "score", "facts", "terms"] {
                assert_eq!(a[key], b[key]);
            }
            assert!(b["wuhan"].get("big_hand").is_none());
            assert!(a["estimate"].is_object());
        }
        let pass = &pair[0]["wuhan"]["big_hand"];
        assert_eq!(pass["paths"][0]["pattern"], pattern);
        assert!(pass["adjustment"].as_i64().unwrap() > 0);
        assert_eq!(pair[1]["wuhan"]["big_hand"]["lost"], json!([pattern]));
        q["params"]["profile"]["budget"] = json!({"max_steps":1});
        let short = ok(&mut e, q);
        assert_eq!(short["search"]["fallback"], "step_limit");
        assert_eq!(selected(&short), &new["search"]["l3_baseline"]);
    }
}

#[test]
fn v4_counts_only_discards_in_the_players_memory() {
    let mut e = Engine::study();
    let mut evaluate = |level: u8, tiles: Value| {
        let mut q = route_example("discard-v4");
        q["params"]["profile"]["perception"] = json!({"level": level});
        q["params"]["position"]["rivers"]["C"] = tiles;
        q["params"]["position"]["wall_left"] = json!(80);
        ok(&mut e, q)
    };
    let unseen = |r: &Value| {
        let c = r["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["action"]["tile"] == "3t")
            .unwrap();
        c["wuhan"]["big_hand"]["paths"][0]["unseen"]
            .as_u64()
            .unwrap()
    };
    let forgotten = evaluate(0, json!(["1w", "4w"]));
    assert_eq!(forgotten, evaluate(0, json!(["2z", "3z"])));
    assert_eq!(unseen(&forgotten), 18);
    assert_eq!(unseen(&evaluate(4, json!(["1w", "4w"]))), 16);
    assert_eq!(unseen(&evaluate(4, json!(["2z", "3z"]))), 18);
}

#[test]
fn v4_counts_distinct_route_outs_and_confirms_real_winning_sources() {
    let mut e = Engine::study();
    let old = ok(&mut e, route_example("discard-v3"));
    let new = ok(&mut e, route_example("discard-v4"));
    assert_eq!(selected(&old)["tile"], "5w");
    assert_eq!(selected(&new)["tile"], "3t");
    let keep = new["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["probability"] == 1.)
        .unwrap();
    let path = &keep["wuhan"]["big_hand"]["paths"][0];
    assert_eq!(path["pattern"], "qing_wan");
    assert_eq!(path["shanten"], 1);
    assert_eq!(path["unseen"], 18);
    assert!(path["live"].is_null());
    let wait = ok(&mut e, route_example("wait-v4"));
    let rows = wait["candidates"].as_array().unwrap();
    let pass = &rows[0]["wuhan"]["big_hand"]["paths"][0];
    assert_eq!(pass["unseen"], 8);
    assert_eq!(pass["live"], 0);
    assert_eq!(pass["value"], 0);
    assert_eq!(rows[0]["wuhan"]["big_hand"]["guard"], "live_wait");
    let path = &rows[1]["wuhan"]["big_hand"]["paths"][0];
    assert_eq!(path["unseen"], 7);
    assert_eq!(path["live"], 7);
    let mut live = 0;
    for wait in rows[1]["facts"]["tactics"]["waits"].as_array().unwrap() {
        if wait["by_source"].as_array().unwrap().iter().any(|s| {
            s["can_hu"] == true
                && s["patterns"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("peng_peng_hu"))
        }) {
            live += wait["unseen"].as_u64().unwrap();
        }
    }
    assert_eq!(path["live"], live);
}

#[test]
fn v4_does_not_double_count_overlapping_patterns_or_the_l3_reward() {
    let mut e = Engine::study();
    let mut q = route_example("discard-v4");
    q["params"]["position"]["hand"] = json!([
        "1w", "1w", "2w", "2w", "3w", "3w", "5w", "5w", "5w", "3t", "4t"
    ]);
    q["params"]["actions"] = Value::Array(
        ["1w", "2w", "3w", "5w", "3t", "4t"]
            .into_iter()
            .map(|tile| json!({"type":"discard","tile":tile}))
            .collect(),
    );
    let r = ok(&mut e, q);
    assert_eq!(r["search"]["v3_baseline"]["tile"], "5w");
    let discard = r["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["action"]["tile"] == "3t")
        .unwrap();
    let big = &discard["wuhan"]["big_hand"];
    assert!(big["guard"].is_null());
    assert_eq!(big["paths"][0]["pattern"], "qing_wan");
    assert_eq!(big["paths"][0]["value"], 36);
    assert_eq!(big["paths"][1]["pattern"], "peng_peng_hu");
    assert_eq!(big["paths"][1]["value"], 34);
    let l3 = discard["terms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["code"] == "BIG_HAND")
        .unwrap();
    assert_eq!(l3["points"], 6);
    assert_eq!(big["adjustment"], 36 - 6);
}

#[test]
fn v4_does_not_reward_risky_discards() {
    let mut e = Engine::study();
    for (id, reason) in [
        ("risk-v4", "liability"),
        ("danger-v4", "danger"),
        ("feng-v4", "liability"),
    ] {
        let r = ok(&mut e, route_example(id));
        let discard = r["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["action"]["tile"] == "3t")
            .unwrap();
        let big = &discard["wuhan"]["big_hand"];
        assert_eq!(big["guard"], reason);
        assert_eq!(big["adjustment"], 0);
        assert!(big["paths"][0]["value"].as_i64().unwrap() > 0);
        if id == "feng-v4" {
            assert_eq!(big["paths"][0]["pattern"], "feng_yi_se");
            assert_eq!(big["paths"][1]["pattern"], "peng_peng_hu");
        }
    }
}

fn efficiency_example(id: &str) -> Value {
    request(include_str!("../examples/l5-efficiency.jsonl"), id)
}

fn discard_row<'a>(r: &'a Value, tile: &str) -> &'a Value {
    r["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["action"]["type"] == "discard" && c["action"]["tile"] == tile)
        .unwrap()
}

#[test]
fn v5_round_five_keeps_the_live_two_sided_link_before_sampling() {
    let mut e = Engine::study();
    let mut q = efficiency_example("round5-34b");
    let new = ok(&mut e, q.clone());
    q["params"]["profile"]["version"] = json!(4);
    let old = ok(&mut e, q);
    assert_eq!(selected(&old)["tile"], "3b");
    assert_eq!(new["search"]["v4_baseline"], old["search"]["baseline"]);
    assert_eq!(new["search"]["baseline"]["tile"], "4t");
    assert_eq!(selected(&new)["tile"], "4t");
    for (t, total) in [("3b", 588), ("4w", 664), ("4t", 702), ("6t", 702)] {
        let row = discard_row(&new, t);
        let before = discard_row(&old, t);
        assert_eq!(row["facts"], before["facts"]);
        assert!(before["wuhan"].get("efficiency").is_none());
        assert_eq!(row["facts"]["shanten"], 2);
        assert_eq!(row["facts"]["unseen_total"], 32);
        let second = &row["wuhan"]["efficiency"]["second"];
        assert_eq!(second["weighted"], total);
        assert_eq!(second["mean"], total as f64 / 32.);
        let steps = second["steps"].as_array().unwrap();
        assert_eq!(steps.len(), 9);
        assert_eq!(
            steps
                .iter()
                .map(|s| s["copies"].as_u64().unwrap())
                .sum::<u64>(),
            32
        );
        if t.ends_with('t') {
            assert!(before["estimate"].is_null());
            assert!(row["estimate"].is_object());
            let link = &row["wuhan"]["efficiency"]["blocks"][1]["links"][0];
            assert_eq!(link["kind"], "open");
            assert_eq!(link["unseen"], 7);
            assert_eq!(link["outs"], json!(["2b", "5b"]));
            assert_eq!(
                steps.iter().find(|s| s["draw"] == "5b").unwrap()["unseen"],
                31
            );
        }
    }
    // 实际已打过 3 饼，下一巡摸 5 饼。再拆条子会退向听。
    let later = ok(&mut e, efficiency_example("round5-45b"));
    assert_eq!(selected(&later)["tile"], "4b");
    assert_eq!(discard_row(&later, "4b")["facts"]["shanten"], 1);
    for t in ["4t", "6t"] {
        let row = discard_row(&later, t);
        assert_eq!(row["facts"]["shanten"], 2);
        assert_eq!(row["wuhan"]["efficiency"]["guard"], "distance");
        assert_eq!(row["wuhan"]["efficiency"]["adjustment"], 0);
    }
}

#[test]
fn v5_uses_only_remembered_tiles_and_can_break_an_exhausted_open_link() {
    let mut e = Engine::study();
    let mut q = efficiency_example("round5-34b");
    let p = &mut q["params"]["position"];
    p["rivers"]["C"] = json!(["2z", "1z", "3z", "2b", "2b", "2b", "5b", "5b"]);
    p["wall_left"] = json!(54);
    let few = ok(&mut e, q.clone());
    assert_eq!(selected(&few)["tile"], "3b");
    let report = &discard_row(&few, "4t")["wuhan"]["efficiency"];
    assert_eq!(report["blocks"][1]["links"][0]["unseen"], 2);
    assert!(
        report["second"]["mean"].as_f64().unwrap()
            < discard_row(&few, "3b")["wuhan"]["efficiency"]["second"]["mean"]
                .as_f64()
                .unwrap()
    );
    q["params"]["profile"]["perception"] = json!({"level":0});
    let forgotten = ok(&mut e, q.clone());
    q["params"]["position"]["rivers"]["C"] =
        json!(["2z", "1z", "3z", "3t", "7w", "9w", "1b", "1b"]);
    assert_eq!(forgotten, ok(&mut e, q));
    assert_eq!(
        discard_row(&forgotten, "4t")["wuhan"]["efficiency"]["blocks"][1]["links"][0]["unseen"],
        8
    );
}

#[test]
fn v5_keeps_risk_guards_and_fallback() {
    let mut e = Engine::study();
    for (id, reason) in [("danger-v4", "danger"), ("feng-v4", "liability")] {
        let mut q = route_example(id);
        q["params"]["profile"]["version"] = json!(5);
        let result = ok(&mut e, q);
        let protected: Vec<_> = result["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["wuhan"]["efficiency"]["guard"] == reason)
            .collect();
        assert!(!protected.is_empty());
        assert!(
            protected
                .iter()
                .all(|r| r["wuhan"]["efficiency"]["adjustment"] == 0)
        );
    }
    let mut q = efficiency_example("round5-34b");
    q["params"]["profile"]["budget"] = json!({"max_steps":1});
    let r = ok(&mut e, q);
    assert_eq!(r["search"]["fallback"], "step_limit");
    assert_eq!(selected(&r), &r["search"]["l3_baseline"]);
}
