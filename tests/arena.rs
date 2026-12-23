use serde_json::{Value, json};
use wuhan_mahjong::{Engine, RULESET, arena};

fn control() -> Value {
    json!({
        "ruleset":RULESET,"rules":{"guo_shui":"same_tile","pi_fan":0},
        "candidate":{"level":0,"perception":{"level":1}},
        "baseline":{"level":0,"perception":{"level":1}},
        "opponents":[{"level":1},{"level":0,"perception":{"level":0}},{"level":1,"perception":{"level":2}}],
        "wall_seeds":["42","43"],"bot_seed":"17","records":"all"
    })
}

fn call(e: &mut Engine, method: &str, params: Value) -> Value {
    let mut r = e.request(json!({"v":1,"id":method,"method":method,"params":params}));
    assert!(r["result"].is_object(), "{method} {:?}", r["error"]);
    r["result"].take()
}

#[test]
fn study_only_and_invalid_experiments_fail_before_play() {
    let request = json!({"v":1,"id":"bench","method":"arena.run","params":control()});
    assert_eq!(
        Engine::play().request(request)["error"]["code"],
        "FORBIDDEN"
    );
    for (field, value) in [
        ("ruleset", json!("unknown")),
        ("rules", json!({"pi_fan":3})),
        ("rules", Value::Null),
        ("candidate", json!({"level":6})),
        ("baseline", json!({"level":2,"perception":{"level":5}})),
        ("opponents", json!([{"level":0},{"level":1}])),
        ("opponents", json!([{"level":1},{"level":1},[1]])),
        ("wall_seeds", json!([])),
        ("wall_seeds", json!(["42", "42"])),
        ("wall_seeds", json!(["042"])),
        ("wall_seeds", json!([42])),
        ("bot_seed", json!("-1")),
        ("rotation", json!("fixed")),
        ("match_mode", json!("unknown")),
        ("dealer_schedule", json!("random")),
        ("previous_jin_ding", json!("A")),
        ("workers", json!(0)),
        ("known_levels", json!(true)),
        ("known_levels", json!(1)),
        ("baseline_current_hand_only", json!(true)),
        ("baseline_without_personal_history", json!(true)),
        ("timing", json!(1)),
        ("records", json!("some")),
        ("game_id", json!("current")),
    ] {
        let mut p = control();
        p[field] = value;
        assert_eq!(
            arena::run(&p).unwrap_err()["code"],
            "INVALID_PARAMS",
            "{field}"
        );
    }
}

#[test]
fn wind_pairs_carry_scores_dealer_and_gold_until_sixteen_transfers() {
    let report = arena::run(&json!({
        "ruleset":RULESET, "match_mode":"one_wind", "rules":{"dealer_continues":true},
        "candidate":{"level":1}, "baseline":{"level":1},
        "opponents":[{"level":1},{"level":1},{"level":1}],
        "wall_seeds":["4","6"], "bot_seed":"6111", "records":"representative", "workers":2
    }))
    .unwrap();
    let s = &report["summary"];
    assert_eq!(s["candidate"], s["baseline"]);
    assert_eq!(s["pairs"], 8);
    assert_eq!(s["matches"], 16);
    assert_eq!(s["paired"]["score_unit"], "one_wind");
    assert_eq!(s["paired"]["mean_rank_gain"], 0.);
    assert_eq!(s["paired"]["rank_ci95"], json!([0., 0.]));
    assert_eq!(s["paired"]["ci95"], json!([0., 0.]));
    assert_eq!(s["games"], s["quality"]["verified_replays"]);
    assert_eq!(report["records"].as_object().unwrap().len(), 2);
    let seats = ["A", "B", "C", "D"];
    let sixths = |p: &Value| p["num"].as_i64().unwrap() * (6 / p["den"].as_i64().unwrap());
    let mut repeats = 0;
    let mut gold_seen = false;
    let (mut enough, mut hard, mut big) = (0, 0, 0);
    for (first, group) in report["seeds"].as_array().unwrap().iter().enumerate() {
        for pair in group["pairs"].as_array().unwrap() {
            let side = &pair["candidate"];
            assert_eq!(side["standings"], pair["baseline"]["standings"]);
            assert!(pair["first_difference"].is_null());
            let mut balance = [0; 4];
            let mut turns = 0;
            let mut previous = Value::Null;
            for r in side["rounds"].as_array().unwrap() {
                let progress = &r["progress"];
                if let Some(rev) = progress["first_enough"]["rev"].as_u64() {
                    assert!(rev >= progress["first_open"]["rev"].as_u64().unwrap());
                    enough += 1;
                }
                hard += usize::from(progress["hard_hu"] == true);
                big += usize::from(progress["da_hu"] == true);
                if r["winner"] != pair["target"] {
                    assert_eq!(progress["hard_hu"], false);
                    assert_eq!(progress["da_hu"], false);
                }
                let dealer = seats[(first + turns) % 4];
                assert!(turns < 16);
                assert_eq!(r["deal"]["dealer"], dealer);
                assert_eq!(r["deal"]["previous_jin_ding"], previous);
                gold_seen |= !previous.is_null();
                previous = if r["jin_ding"] == true {
                    r["winner"].clone()
                } else {
                    Value::Null
                };
                if r["winner"] == dealer {
                    repeats += 1;
                } else {
                    turns += 1;
                }
                for (i, seat) in seats.iter().enumerate() {
                    balance[i] += sixths(&r["delta"][seat]);
                }
            }
            assert_eq!(turns, 16);
            assert_eq!(balance.iter().sum::<i64>(), 0);
            for row in side["standings"].as_array().unwrap() {
                let i = seats.iter().position(|&seat| row["seat"] == seat).unwrap();
                assert_eq!(sixths(&row["net"]), balance[i]);
                assert_eq!(
                    row["rank"],
                    1 + balance.iter().filter(|&&v| v > balance[i]).count()
                );
                if row["seat"] == pair["target"] {
                    assert_eq!(row["rank"], side["rank"]);
                    assert_eq!(row["net"], side["net"]);
                }
            }
        }
    }
    assert!(gold_seen && repeats > 0 && enough > 0);
    assert_eq!(s["candidate"]["attack"]["da_hu"]["count"], big);
    assert_eq!(s["candidate"]["attack"]["hard_hu"]["count"], hard);
    assert_eq!(
        s["candidate"]["progress"]["first_enough"]["reached"]["count"],
        enough
    );
    assert_eq!(s["candidate"]["wind"]["repeats"], repeats);
    assert_eq!(s["games"], 16 * 16 + 2 * repeats);
}

#[test]
fn self_play_rotates_all_seats_and_reproduces_across_workers() {
    let report = arena::run(&control()).unwrap();
    assert_eq!(report["status"], "ok");
    assert_eq!(report["failures"], json!([]));
    assert!(report.get("timing").is_none());
    let s = &report["summary"];
    assert_eq!(s["games"], 16);
    assert_eq!(s["pairs"], 8);
    assert_eq!(s["candidate"], s["baseline"]);
    assert_eq!(s["candidate"]["dealer"]["games"], 2);
    assert_eq!(s["candidate"]["non_dealer"]["games"], 6);
    assert_eq!(s["paired"]["samples"], 2);
    assert_eq!(s["paired"]["ci95"], json!([0., 0.]));
    for key in ["dian_pao_reduction", "dian_pao_saved"] {
        assert_eq!(s["paired"][key]["samples"], 2);
        assert_eq!(s["paired"][key]["mean_delta"], 0.);
        assert_eq!(s["paired"][key]["ci95"], json!([0., 0.]));
    }
    assert_eq!(s["quality"]["diverging_pairs"], 0);
    assert_eq!(s["quality"]["verified_replays"], 16);
    let records = report["records"].as_object().unwrap();
    assert_eq!(records.len(), 16);
    for (i, dealer) in ["A", "B"].into_iter().enumerate() {
        let g = &report["seeds"][i];
        assert_eq!(g["dealer"], dealer);
        let initial = &records[&format!("{}-A-candidate", i + 1)]["initial"];
        assert_eq!(initial["seed"], g["wall_seed"]);
        assert_eq!(initial["dealer"], dealer);
        assert_eq!(initial["rules"], report["config"]["rules"]);
        assert_eq!(initial["rules"]["pi_fan"], 0);
        assert_eq!(initial["rules"]["guo_shui"], "same_tile");
        for (k, seat) in ["A", "B", "C", "D"].into_iter().enumerate() {
            let p = &g["pairs"][k];
            assert_eq!(p["target"], seat);
            assert!(p["first_difference"].is_null());
            assert_eq!(p["delta"], json!({"num":0,"den":1}));
            let a = &records[p["candidate"]["id"].as_str().unwrap()];
            let b = &records[p["baseline"]["id"].as_str().unwrap()];
            assert!(a == b && &a["initial"] == initial);
            let steps = a["steps"].as_array().unwrap();
            let end = steps.last().unwrap()["events"]
                .as_array()
                .unwrap()
                .last()
                .unwrap();
            assert_eq!(end["outcome"]["delta"][seat], p["candidate"]["net"]);
            let decisions: usize = steps
                .iter()
                .map(|step| match step["params"]["responses"].as_object() {
                    Some(m) => {
                        assert_eq!(m.len(), 3);
                        3
                    }
                    None => 1,
                })
                .sum();
            assert_eq!(p["candidate"]["decisions"], decisions);
        }
    }

    let mut rerun = report["config"].clone();
    rerun["workers"] = json!(2);
    rerun["timing"] = json!(true);
    rerun["records"] = json!("none");
    let again = arena::run(&rerun).unwrap();
    for field in ["experiment_id", "seeds", "summary", "versions"] {
        assert_eq!(report[field], again[field], "{field}");
    }
    assert_eq!(again["records"], json!({}));
    for arm in ["candidate", "baseline"] {
        let n: u64 = again["timing"][arm]
            .as_object()
            .unwrap()
            .values()
            .map(|v| v["count"].as_u64().unwrap())
            .sum();
        assert_eq!(s[arm]["decisions"], n);
    }
}

fn points(q: &Value) -> f64 {
    q["num"].as_f64().unwrap() / q["den"].as_f64().unwrap()
}

#[test]
fn example_is_isolated_and_its_largest_gap_can_be_replayed_and_recomputed() {
    let mut e = Engine::study();
    let start = include_str!("../examples/play.jsonl")
        .lines()
        .next()
        .unwrap();
    let game = e.line(start.as_bytes())["result"]["game_id"].clone();
    let view = json!({"game_id":game,"viewer":"A"});
    let before = call(&mut e, "game.view", view.clone());
    let report = e.line(include_bytes!("../examples/arena.jsonl"))["result"].take();
    assert_eq!(report["status"], "ok");
    assert_eq!(call(&mut e, "game.view", view), before);
    let s = &report["summary"];
    assert_eq!(s["quality"]["illegal_actions"], 0);
    assert_eq!(s["quality"]["verified_replays"], 16);
    let mut differences = vec![];
    let mut pairs = vec![];
    for g in report["seeds"].as_array().unwrap() {
        let mut sum = 0.;
        for pair in g["pairs"].as_array().unwrap() {
            let diff = points(&pair["candidate"]["net"]) - points(&pair["baseline"]["net"]);
            assert!((points(&pair["delta"]) - diff).abs() < 1e-9);
            sum += diff;
            pairs.push(pair);
        }
        assert!((sum / 4. - g["mean_delta"].as_f64().unwrap()).abs() < 1e-9);
        differences.push(sum / 4.);
    }
    let avg = differences.iter().sum::<f64>() / differences.len() as f64;
    assert!((avg - s["paired"]["mean_delta"].as_f64().unwrap()).abs() < 1e-9);
    assert!(
        (avg - s["candidate"]["mean_net"].as_f64().unwrap()
            + s["baseline"]["mean_net"].as_f64().unwrap())
        .abs()
            < 1e-9
    );
    let max = pairs
        .iter()
        .map(|p| points(&p["delta"]).abs())
        .fold(0., f64::max);
    let pair = pairs
        .iter()
        .find(|p| points(&p["delta"]).abs() == max)
        .unwrap();
    let records = report["records"].as_object().unwrap();
    assert_eq!(records.len(), 2);
    let diff = &pair["first_difference"];
    assert_ne!(diff["candidate"], diff["baseline"]);
    let mut prefix = None;
    for arm in ["candidate", "baseline"] {
        let record = &records[pair[arm]["id"].as_str().unwrap()];
        let mut fork = Engine::study();
        call(
            &mut fork,
            "replay.load",
            json!({"game_id":"fork","record":record,"until_rev":diff["rev"]}),
        );
        let view = call(
            &mut fork,
            "game.view",
            json!({"game_id":"fork","viewer":pair["target"]}),
        );
        if let Some(other) = prefix {
            assert_eq!(view, other);
        }
        prefix = Some(view);
        let choice = call(
            &mut fork,
            "ai.decide",
            json!({"game_id":"fork","seat":pair["target"],"expect_rev":diff["rev"],
            "profile":report["config"][arm],"bot_seed":report["config"]["bot_seed"]}),
        );
        assert_eq!(choice["action"], diff[arm]);
    }

    let round = &pair["candidate"];
    check_progress(
        round,
        &pair["target"],
        &records[round["id"].as_str().unwrap()],
    );
}

// 用完整座位视角的独立分来源分析复核进度，零向听本身不算有效听牌。
fn check_progress(round: &Value, target: &Value, record: &Value) {
    let progress = &round["progress"];
    let rev = progress["first_live_wait"]["rev"].as_u64().unwrap();
    let events = record["steps"]
        .as_array()
        .unwrap()
        .iter()
        .take(rev as usize)
        .flat_map(|step| step["events"].as_array().unwrap())
        .filter(|event| event["seat"] == *target);
    let open = events
        .clone()
        .find(|event| event["type"] == "meld" && event["meld"]["type"] != "an_gang")
        .unwrap();
    assert_eq!(progress["first_open"]["rev"], open["rev"]);
    let discards = events
        .filter(|event| {
            event["type"] == "discard" || (event["type"] == "dan_gang" && event["replace"] == false)
        })
        .count();
    assert_eq!(progress["first_live_wait"]["discards"], discards);
    let mut at_wait = Engine::study();
    call(
        &mut at_wait,
        "replay.load",
        json!({"game_id":"wait","record":record,"until_rev":rev}),
    );
    let v = call(
        &mut at_wait,
        "game.view",
        json!({"game_id":"wait","viewer":target}),
    );
    let waits = call(
        &mut at_wait,
        "analysis.waits",
        json!({"position":v["position"]}),
    );
    assert!(waits["waits"].as_array().unwrap().iter().any(|w| {
        w["unseen"].as_u64().unwrap() > 0
            && w["by_source"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["can_hu"] == true)
    }));
}

#[test]
fn intermediate_control_preserves_the_level_in_a_mixed_arena() {
    let requests: Vec<Value> = include_str!("../examples/arena-l3.jsonl")
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    let mut control = requests[0]["params"].clone();
    control["wall_seeds"] = json!(["7001"]);
    control["timing"] = json!(false);
    let report = arena::run(&control).unwrap();
    assert_eq!(report["status"], "ok");
    assert_eq!(report["config"]["candidate"]["level"], 3);
    assert_eq!(report["config"]["candidate"]["strategy"], "heuristic");
    assert_eq!(report["config"]["opponents"][1]["level"], 2);
    assert_eq!(report["config"]["opponents"][2]["level"], 3);
    assert_eq!(report["summary"]["quality"]["verified_replays"], 8);
    assert_eq!(report["summary"]["quality"]["diverging_pairs"], 0);
    assert_eq!(report["summary"]["paired"]["mean_delta"], 0.);
}

#[test]
fn a_short_l4_budget_reports_the_simulations_and_replays_the_l3_fallback() {
    let mut params = control();
    params["wall_seeds"] = json!(["9001"]);
    params["candidate"] = json!({"level":4,"budget":{"samples":2,"candidates":2,"max_steps":1}});
    params["baseline"] = json!({"level":3});
    params["opponents"] = json!([{"level":1},{"level":1},{"level":1}]);
    params["records"] = json!("none");
    let result = arena::run(&params).unwrap();
    assert_eq!(result["status"], "ok");
    let quality = &result["summary"]["quality"];
    assert_eq!(quality["verified_replays"], 8);
    assert_eq!(quality["replay_mismatches"], 0);
    assert!(quality["simulations"].as_u64().unwrap() > 0);
    assert!(quality["fallbacks"].as_u64().unwrap() > 0);
    assert_eq!(quality["diverging_pairs"], 0);
    assert_eq!(result["summary"]["paired"]["mean_delta"], 0.);
}

#[test]
fn known_opponents_only_change_the_candidate_and_allow_first_divergence_replay() {
    let mut cfg: Value = include_str!("../examples/arena-opponents.jsonl")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|q| q["id"] == "known-vs-estimated-mixed")
        .unwrap()["params"]
        .take();
    cfg["wall_seeds"] = json!(["22001"]);
    cfg["timing"] = json!(false);
    cfg["records"] = json!("all");
    for arm in ["candidate", "baseline"] {
        cfg[arm]["budget"] = json!({"candidates":2,"samples":2});
    }
    let r = arena::run(&cfg).unwrap();
    assert_eq!(r["status"], "ok");
    assert_eq!(r["config"]["known_levels"], true);
    assert_eq!(r["config"]["candidate"], r["config"]["baseline"]);
    assert_eq!(r["summary"]["quality"]["verified_replays"], 8);
    let pair = r["seeds"][0]["pairs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| !p["first_difference"].is_null())
        .unwrap();
    let diff = &pair["first_difference"];
    let mut e = Engine::study();
    let record = &r["records"][pair["candidate"]["id"].as_str().unwrap()];
    call(
        &mut e,
        "replay.load",
        json!({"game_id":"fork","record":record,"until_rev":diff["rev"]}),
    );
    let mut args = json!({"game_id":"fork","seat":pair["target"],"expect_rev":diff["rev"],
        "profile":cfg["candidate"],"bot_seed":cfg["bot_seed"]});
    assert_eq!(
        call(&mut e, "ai.decide", args.clone())["action"],
        diff["baseline"]
    );
    args["opponents"] = cfg["opponents"].clone();
    assert_eq!(
        call(&mut e, "arena.decide", args)["action"],
        diff["candidate"]
    );
}

#[test]
#[ignore = "全风历史对照，含连庄与首次行为分歧复算"]
fn wind_history_only_affects_later_hands_and_first_difference_replays() {
    let mut q: Value =
        serde_json::from_str(include_str!("../examples/arena-history.jsonl")).unwrap();
    q["params"]["wall_seeds"] = json!(["30301"]);
    verify_history(&mut q["params"], false);
}

#[test]
#[ignore = "一风 L5 对照，单独移除基线目标座位的个人历史"]
fn personal_history_control_keeps_strength_and_can_replay_the_first_difference() {
    let mut q: Value = include_str!("../examples/arena-personal.jsonl")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|request| request["id"] == "personal-only")
        .unwrap();
    q["params"]["wall_seeds"] = json!(["68001"]);
    verify_history(&mut q["params"], true);
}

fn verify_history(cfg: &mut Value, personal_only: bool) {
    cfg["timing"] = json!(false);
    let result = arena::run(cfg).unwrap();
    assert_eq!(result["status"], "ok");
    let mut checked = 0;
    for pair in result["seeds"][0]["pairs"].as_array().unwrap() {
        let diff = &pair["first_difference"];
        let hand = diff["hand"].as_u64().unwrap();
        assert!(hand >= 2);
        assert_eq!(diff["wind"]["form"]["hands"], hand - 1);
        assert_eq!(diff["wind"]["scores"], diff["baseline_wind"]["scores"]);
        assert_eq!(
            diff["wind"]["rotations"],
            diff["baseline_wind"]["rotations"]
        );
        if personal_only {
            let mut wind = diff["wind"].clone();
            let removed = wind["form"]
                .as_object_mut()
                .unwrap()
                .remove("personal")
                .unwrap();
            assert_eq!(removed["hands"], hand - 1);
            assert_eq!(wind, diff["baseline_wind"]);
        } else {
            assert!(diff["baseline_wind"].get("form").is_none());
        }
        let id = pair["candidate"]["rounds"][hand as usize - 1]["id"]
            .as_str()
            .unwrap();
        if let Some(record) = result["records"].get(id) {
            let mut e = Engine::study();
            call(
                &mut e,
                "replay.load",
                json!({"game_id":"check","record":record,"until_rev":diff["rev"]}),
            );
            for (arm, context) in [("candidate", "wind"), ("baseline", "baseline_wind")] {
                let choice = call(
                    &mut e,
                    "ai.decide",
                    json!({"game_id":"check","profile":cfg[arm],
                    "expect_rev":diff["rev"],"seat":pair["target"],"bot_seed":diff["bot_seed"],"wind":diff[context]}),
                );
                assert_eq!(choice["action"], diff[arm]);
            }
            checked += 1;
        }
    }
    assert!(checked > 0);
}

#[test]
fn v7_counts_only_target_reviews_and_reconciles_the_simulation_budget() {
    let run = arena::run(&json!({
        "ruleset":RULESET, "wall_seeds":["33001"], "bot_seed":"7371",
        "candidate":{"level":4,"version":7,"budget":{"samples":4,"candidates":2}},
        "baseline":{"level":3}, "opponents":[{"level":1},{"level":2},{"level":3}]
    }))
    .unwrap();
    assert_eq!(run["status"], "ok");
    let s = &run["summary"];
    assert!(s["baseline"].get("stability").is_none());
    let totals = &s["candidate"]["stability"];
    for (field, value) in totals.as_object().unwrap() {
        let count = run["seeds"][0]["pairs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                p["candidate"]["search"]["stability"][field]
                    .as_u64()
                    .unwrap_or_default()
            })
            .sum::<u64>();
        assert_eq!(value.as_u64(), Some(count), "{field}");
    }
    let n = |k: &str| totals[k].as_u64().unwrap();
    assert!(n("searches") > 0);
    assert_eq!(n("sample_limit"), 4 * n("searches"));
    assert_eq!(n("samples"), n("sample_limit") - 2 * n("early_stops"));
    assert_eq!(n("proposals"), n("blocked") + n("changes"));
    assert_eq!(s["quality"]["simulations"], 2 * n("samples"));
}

#[test]
fn l5_self_play_is_reproducible_and_does_not_learn_between_free_games() {
    let profile = json!({"level":5,"budget":{"samples":2,"candidates":2}});
    let mut q = json!({
        "ruleset":RULESET, "candidate":profile, "baseline":profile,
        "opponents":[profile,profile,profile], "wall_seeds":["63001"],
        "bot_seed":"63901", "records":"none"
    });
    let report = arena::run(&q).unwrap();
    assert_eq!(report["status"], "ok");
    let s = &report["summary"];
    assert_eq!(s["quality"]["verified_replays"], 8);
    assert_eq!(s["quality"]["diverging_pairs"], 0);
    assert_eq!(s["candidate"], s["baseline"]);
    let stats = &s["candidate"]["stability"];
    assert_eq!(
        stats["personal_reads"],
        3 * stats["searches"].as_u64().unwrap()
    );
    assert!(stats["personal_adjusted"].as_u64().unwrap() > 0);
    assert!(stats.get("personal_history").is_none());
    q["baseline_without_personal_history"] = json!(true);
    assert_eq!(arena::run(&q).unwrap_err()["code"], "INVALID_PARAMS");
    q["match_mode"] = json!("one_wind");
    q["baseline_current_hand_only"] = json!(true);
    assert_eq!(arena::run(&q).unwrap_err()["code"], "INVALID_PARAMS");
}
