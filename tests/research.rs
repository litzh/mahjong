use serde_json::{Value, json};
use wuhan_mahjong::{Engine, RULESET};

fn example(file: &str, id: &str) -> Value {
    file.lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .find(|q| q["id"] == id)
        .unwrap()
}
fn league() -> Value {
    let mut q = example(
        include_str!("../examples/research-self-play.jsonl"),
        "routes",
    );
    q["params"]["wall_seeds"] = json!(["110001"]);
    q["params"]["baseline"]["budget"] = json!({"samples":2,"candidates":2});
    q["params"]["candidate"]["budget"] = json!({"samples":2,"candidates":2});
    q
}
fn branch(id: &str) -> Value {
    let mut q = example(include_str!("../examples/research-branches.jsonl"), id);
    q["params"]["samples"] = json!(2);
    q
}
fn call(q: Value) -> Value {
    let mut r = Engine::study().request(q);
    assert!(r["result"].is_object(), "{:?}", r["error"]);
    r["result"].take()
}

#[test]
fn study_only_and_rejects_mixed_or_unpaired_experiments() {
    for method in ["research.payoffs", "research.self_play", "research.branch"] {
        let q = json!({"v":1,"id":"x","method":method,"params":{}});
        assert_eq!(Engine::play().request(q)["error"]["code"], "FORBIDDEN");
    }
    let reject = |q| {
        assert_eq!(
            Engine::study().request(q)["error"]["code"],
            "INVALID_PARAMS"
        )
    };
    for (field, value) in [
        ("baseline", json!({"level":3})),
        (
            "candidate",
            json!({"level":5,"perception":{"level":3},"budget":{"samples":2,"candidates":2}}),
        ),
        (
            "baseline",
            json!({"level":5,"budget":{"samples":3,"candidates":2}}),
        ),
        ("wall_seeds", json!(["1", "1"])),
        ("wall_seeds", json!([])),
        ("rules", json!({"pi_fan":2})),
        ("workers", json!(0)),
        ("known_levels", json!(true)),
    ] {
        let mut q = league();
        q["params"][field] = value;
        reject(q);
    }
    for (field, value) in [
        ("actions", json!([{"type":"pass"},{"type":"pass"}])),
        ("actions", json!([{"type":"pass"},{"type":"hu"}])),
        ("actions", json!([{"type":"peng"}])),
        ("samples", json!(0)),
        ("sample_offset", json!(u32::MAX)),
        ("max_steps", json!(0)),
        ("wall", json!([])),
        ("bot_seed", json!("7")),
        (
            "players",
            json!([{"level":5},{"level":5},{"level":5},{"level":1}]),
        ),
    ] {
        let mut q = branch("first_open-1");
        q["params"][field] = value;
        reject(q);
    }
    let mut q = branch("first_open-1");
    q["params"]["position"]["hands"] = json!({"C":[]});
    reject(q);
    let mut q = branch("first_open-1");
    q["params"]["position"]["melds"]["A"] =
        json!([{"type":"an_gang","tiles":["5w","5w","5w","5w"]}]);
    reject(q);
    for c in [
        json!({"name":"x","fan":[6,6,6],"closed":["B"],"kong_only":["B"]}),
        json!({"name":"x","fan":[6,6,6],"liable":["A"]}),
        json!({"name":"x","fan":[6,6,-1]}),
    ] {
        reject(
            json!({"v":1,"id":"x","method":"research.payoffs","params":{"ruleset":RULESET,"winner":"A","cases":[c]}}),
        );
    }
}

#[test]
fn exhaustively_checks_fan_thresholds_and_multiplier_caps() {
    let all = include_str!("../examples/research-payoffs.jsonl");
    let r = call(example(all, "payoffs"));
    let g = &r["grid"];
    assert_eq!(g["eligible"], 125);
    assert_eq!(g["gold"], 1);
    let rows = g["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1331);
    let value = |f: [usize; 3]| {
        if f.iter().any(|&n| n < 6) {
            0
        } else if f.iter().all(|&n| n >= 10) {
            300
        } else {
            f.map(|n| [10, 20, 40, 60, 80][n.min(10) - 6])
                .into_iter()
                .sum::<i32>()
        }
    };
    for (index, r) in rows.iter().enumerate() {
        let f = [index / 121, (index / 11) % 11, index % 11];
        assert_eq!(r["fan"], json!(f));
        let old = value(f);
        assert_eq!(r["gain"], old);
        for i in 0..4 {
            let next = std::array::from_fn(|k| f[k] + usize::from(k == i || i == 3));
            assert_eq!(r["increment"][i], value(next) - old);
        }
    }
    let grid = r["multipliers"]["rows"].as_array().unwrap();
    assert_eq!(grid.len(), 540);
    for v in grid {
        assert_eq!(v["interim"], json!([1, 1, 1]));
        for (i, seat) in ["B", "C", "D"].into_iter().enumerate() {
            let chained = v["jin_ding"] == true
                && (v["previous_jin_ding"] == "A" || v["previous_jin_ding"] == seat);
            let bonus = if chained || v["lai_bonus"] == true {
                2
            } else {
                1
            };
            let closed = if v["status"] == json!(["closed", "closed", "closed"]) {
                4
            } else if v["status"][i] == "closed" {
                2
            } else {
                1
            };
            assert_eq!(v["multipliers"][i], bonus * closed)
        }
    }
    let cases = &r["cases"];
    assert_eq!(cases[1]["increment"][0], 170);
    assert_eq!(cases[3]["increment"][0], 80);
    assert_eq!(cases[4]["increment"][0], 380);
    assert_eq!(cases[6]["break_even"], json!({"num":9,"den":17}));
    assert_eq!(cases[6]["delta"]["C"]["num"], -300);
    assert_eq!(cases[7]["gain"], 600);
    assert_eq!(cases[8]["gain"], 400);
    assert_eq!(cases[10]["gain"], 600);
    assert_eq!(cases[11]["delta"]["B"]["num"], -60);
    assert_eq!(cases[11]["delta"]["C"]["num"], -60);
    assert_eq!(cases[12]["gain"], 300);
    for (id, gains) in [
        ("default", [200, 180, 2400]),
        ("variants", [200, 240, 1200]),
    ] {
        let out = call(example(all, id));
        for (c, gain) in out["cases"].as_array().unwrap().iter().zip(gains) {
            assert_eq!(c["gain"], gain);
        }
        assert_eq!(
            out["cases"][2]["interim_payments"][0],
            if id == "variants" { 400 } else { 100 }
        );
    }
}

#[test]
fn paired_branches_are_order_independent_and_incomplete_groups_are_not_wins() {
    let mut q = branch("small_win-1");
    q["params"]["samples"] = json!(3);
    q["params"]["workers"] = json!(1);
    let a = call(q.clone());
    assert_eq!(a["complete_samples"], 3);
    assert_eq!(a["results"][1]["stats"]["mean_net"], 220.);
    assert_eq!(a["results"][1]["stats"]["attack"]["hu"]["count"], 3);
    assert_eq!(a["quality"]["fallbacks"], 0);
    for key in ["hands", "position", "wall", "responses", "initial"] {
        assert!(!a.to_string().contains(&format!("\"{key}\":")));
    }
    q["params"]["workers"] = json!(3);
    assert_eq!(call(q.clone()), a);
    q["params"]["actions"].as_array_mut().unwrap().reverse();
    let b = call(q.clone());
    assert_eq!(a["results"][0], b["results"][1]);
    for i in 0..3 {
        assert_eq!(a["samples"][i]["net"][0], b["samples"][i]["net"][1]);
        assert_eq!(a["samples"][i]["net"][1], b["samples"][i]["net"][0]);
    }
    q["params"]["samples"] = json!(1);
    q["params"]["sample_offset"] = json!(2);
    let c = call(q.clone());
    assert_eq!(c["samples"][0], b["samples"][2]);
    assert!(c["comparisons"][0]["paired"]["ci95"].is_null());
    q["params"]["max_steps"] = json!(1);
    let short = call(q);
    assert_eq!(short["status"], "truncated");
    assert_eq!(short["complete_samples"], 0);
    assert!(short["results"][0]["stats"].is_null());
    assert!(short["samples"][0]["net"].is_null());
    assert!(short["comparisons"][0]["paired"]["mean_delta"].is_null());
}

#[test]
#[ignore = "四家 L5 全部 16 种配桌和分支复算，使用 release 运行"]
fn full_matrix_and_captured_requests_are_replayable() {
    let mut q = league();
    q["params"]["wall_seeds"] = json!(["110001", "110002"]);
    q["params"]["records"] = json!(true);
    q["params"]["workers"] = json!(2);
    let r = call(q);
    assert_eq!(r["games"], 32);
    assert_eq!(r["verified_replays"], 32);
    assert_eq!(r["quality"]["fallbacks"], 0);
    for wall in r["walls"].as_array().unwrap() {
        let tables = wall["tables"].as_array().unwrap();
        assert_eq!(tables.len(), 16);
        let mut labels = std::collections::BTreeSet::new();
        for t in tables {
            assert!(labels.insert(t["lineup"].as_str().unwrap()));
            assert_eq!(t["record"]["initial"], tables[0]["record"]["initial"]);
            let sum = t["results"]
                .as_object()
                .unwrap()
                .values()
                .map(|s| {
                    let q = &s["net"];
                    q["num"].as_i64().unwrap() * 6 / q["den"].as_i64().unwrap()
                })
                .sum::<i64>();
            assert_eq!(sum, 0);
        }
    }
    for (i, n) in [8, 24, 24, 8].into_iter().enumerate() {
        let e = &r["summary"]["effects"][i];
        assert_eq!(e["paired"]["pairs"], n);
        assert_eq!(e["paired"]["groups"], 2);
        assert_eq!(e["baseline"]["count"], n);
        assert_eq!(e["candidate"]["count"], n);
    }
    let picks = r["examples"].as_array().unwrap();
    assert!(!picks.is_empty());
    for ex in picks {
        let mut q = ex["request"].clone();
        let p = &mut q["params"];
        assert!(p.get("wall_seed").is_none() && p.get("record").is_none());
        assert!(p["actions"].as_array().unwrap().contains(&ex["selected"]));
        assert_eq!(p["position"]["viewer"], ex["seat"]);
        p["max_steps"] = json!(1);
        p["samples"] = json!(1);
        call(q);
    }
}

#[test]
fn four_open_example_checks_actual_judge_before_using_conditional_payoffs() {
    let chi = |a: &str, b: &str, c: &str| json!({"type":"chi","from":"D","take":a,"tiles":[a,b,c]});
    let peng = |s: &str, t: &str| json!({"type":"peng","from":s,"take":t,"tiles":[t,t,t]});
    let mut p = json!({"ruleset":RULESET,"viewer":"A","phase":"waiting","dealer":"B",
        "indicator":"6b","previous_jin_ding":null,"hand":["8b"],"melds":{
        "A":[chi("1w","2w","3w"),chi("4w","5w","6w"),chi("1t","2t","3t"),chi("7t","8t","9t")],
        "B":[peng("C","1z"),peng("C","2z")],"C":[peng("A","3z"),peng("D","4z")],
        "D":[peng("B","6z"),peng("B","7z")]},
        "singles":{"A":[],"B":[],"C":[],"D":[]},"rivers":{"A":[],"B":[],"C":[],"D":[]}});
    for (source, enabled, prev, total) in [
        (json!({"type":"zi_mo"}), true, Value::Null, 140),
        (
            json!({"type":"dian_pao","from":"C"}),
            true,
            Value::Null,
            300,
        ),
        (json!({"type":"dian_pao","from":"C"}), true, json!("A"), 600),
        (
            json!({"type":"dian_pao","from":"C"}),
            false,
            Value::Null,
            100,
        ),
    ] {
        p["previous_jin_ding"] = prev.clone();
        p["rules"]["quan_qiu_ren_da_hu"] = json!(enabled);
        let j = call(
            json!({"v":1,"method":"analysis.hu","id":"judge","params":{"position":p,"tile":"8b","source":source}}),
        );
        assert_eq!(j["can_hu"], true);
        let fan = ["B", "C", "D"].map(|s| j["fan_by_seat"][s].clone());
        let price = call(
            json!({"v":1,"method":"research.payoffs","id":"price","params":{"ruleset":RULESET,"winner":"A",
            "cases":[{"name":"four","fan":fan,"previous_jin_ding":prev}]}}),
        );
        assert_eq!(price["cases"][0]["gain"], total);
        if source["type"] == "zi_mo" {
            assert_eq!(j["settlement"]["delta"], price["cases"][0]["delta"]);
        } else {
            // 普通视角不知道点炮者是否满足全将豁免。总收入可算，承担者仍未知。
            assert!(j["settlement"].is_null());
        }
    }
}
