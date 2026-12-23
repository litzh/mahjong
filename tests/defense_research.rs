use serde_json::{Value, json};
use wuhan_mahjong::Engine;

fn request(id: &str) -> Value {
    include_str!("../examples/research-defense-branches.jsonl")
        .lines()
        .chain(include_str!("../examples/research-defense.jsonl").lines())
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|r| r["id"] == id)
        .unwrap()
}
fn call(q: Value) -> Value {
    let mut reply = Engine::study().request(q);
    assert!(reply.get("error").is_none(), "{:?}", reply["error"]);
    reply["result"].take()
}

#[test]
fn only_one_complete_view_and_matched_study_profiles() {
    let q = request("rain-case");
    assert_eq!(
        Engine::play().request(q.clone())["error"]["code"],
        "FORBIDDEN"
    );
    let reject = |q: Value| {
        assert_eq!(
            Engine::study().request(q)["error"]["code"],
            "INVALID_PARAMS"
        )
    };
    for (key, value) in [
        ("profile", json!({"level":3})),
        ("probe_samples", json!(7)),
        ("probe_samples", json!(257)),
        ("profile", json!({"level":5,"perception":{"level":2}})),
        ("wall_seed", json!("2")),
        ("rev", json!(u64::MAX)),
    ] {
        let mut bad = q.clone();
        bad["params"][key] = value;
        reject(bad);
    }
    let mut bad = q;
    bad["params"]["position"]["hands"] = json!({"A":[]});
    reject(bad);
    let mut bad = request("defense-small");
    bad["params"]["candidate"]["style"] = json!("defensive");
    reject(bad);
    let mut bad = request("defense-small");
    bad["params"]["defense"]["candidate"] = json!("clairvoyant");
    reject(bad);
}

#[test]
fn weak_hand_screen_and_independent_review_can_disagree() {
    let q = request("check-feed-220");
    let a = call(q.clone());
    assert_eq!(a, call(q));
    let p = &a["plan"];
    assert_eq!(p["review_pairs"], 4);
    assert_eq!(p["review"]["worst_delta"], json!({"num":-100,"den":1}));
    assert_eq!(p["small_raw"]["tile"], "3w");
    assert!(p["small"].is_null());
    assert_eq!(p["feed"]["tile"], "1w");
    assert_eq!(p["standard"]["tile"], "4t");
    assert_eq!(p["fold"]["tile"], "1w");
    assert_eq!(p["attack"]["tile"], "4t");
    let b = call(request("check-small-335"));
    let p = &b["plan"];
    assert_eq!(p["small"], json!({"tile":"7w","target":"D"}));
    let detail = p["detail"].as_array().unwrap();
    let lookup = |t: &str| detail.iter().find(|d| d["tile"] == t).unwrap();
    assert!(lookup("7w")["hits"].as_u64() > lookup("6z")["hits"].as_u64());
    assert!(
        lookup("7w")["by_seat"]["D"]["mean_paid_on_hit"]
            .as_f64()
            .unwrap()
            <= 40.
    );
    for d in detail {
        let mut responses = 0;
        for r in d["by_seat"].as_object().unwrap().values() {
            responses += r["wins"].as_u64().unwrap() + r["claims"].as_u64().unwrap();
        }
        assert!(responses <= p["samples"].as_u64().unwrap());
    }
}

#[test]
fn same_rain_discard_is_free_until_another_liability_applies() {
    let base = call(request("rain-case"));
    let charge = call(request("rain-with-push"));
    let tile = |r: &Value, t: &str| {
        r["plan"]["detail"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["tile"] == t)
            .unwrap()
            .clone()
    };
    let clear = tile(&base, "1t");
    let paid = tile(&charge, "1t");
    assert_eq!(base["plan"]["small"]["target"], "B");
    assert!(charge["plan"]["small"].is_null());
    assert_eq!(tile(&base, "5w")["eligible"], false);
    assert_eq!(clear["hits"], 11);
    assert_eq!(clear["hits"], paid["hits"]);
    assert_eq!(clear["by_seat"]["B"]["free"], 11);
    assert_eq!(clear["expected_paid"], 0.);
    assert_eq!(paid["by_seat"]["B"]["free"], 0);
    assert_eq!(paid["heavy"], 11);
    assert!(paid["by_seat"]["B"]["mean_paid_on_hit"].as_f64().unwrap() > 100.);
}

#[test]
fn branch_distinguishes_first_discard_from_later_payments() {
    let mut q = request("rain-exit");
    q["params"]["samples"] = json!(2);
    q["params"]["max_steps"] = json!(1);
    let r = call(q);
    assert!(r["results"][0]["immediate"].is_null());
    assert_eq!(r["complete_samples"], 0);
    assert!(r["comparisons"][0]["paired"]["ci95"].is_null());
}

#[test]
#[ignore = "完整 L5 牌墙复算和并行对照，使用 release 运行"]
fn real_intervention_is_paired_across_every_seat_and_replay() {
    let mut q = request("defense-small");
    q["params"]["wall_seeds"] = json!(["130001", "130002"]);
    q["params"]["workers"] = json!(2);
    q["params"]["capture_per_tag"] = json!(1);
    q["params"]["records"] = json!(true);
    let a = call(q.clone());
    assert_eq!(a["verified_replays"], 32);
    q["params"]["workers"] = json!(1);
    let b = call(q.clone());
    for k in ["walls", "summary", "quality", "opportunities"] {
        assert_eq!(a[k], b[k]);
    }
    let mut control = q;
    control["params"]["wall_seeds"] = json!(["130001"]);
    control["params"].as_object_mut().unwrap().remove("defense");
    let reference = call(control);
    let tables = &a["walls"][0]["tables"];
    assert_eq!(
        tables[0]["record"],
        reference["walls"][0]["tables"][0]["record"]
    );
    for (mask, t) in tables.as_array().unwrap().iter().enumerate() {
        for e in t["attempts"].as_array().into_iter().flatten() {
            let i = "ABCD".find(e["seat"].as_str().unwrap()).unwrap();
            assert_ne!(mask & (1 << i), 0);
            let step = &t["record"]["steps"][e["rev"].as_u64().unwrap() as usize];
            assert_eq!(step["params"]["action"]["tile"], e["pick"]["tile"]);
        }
    }
    let d = &tables[8];
    let attempt = d["attempts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["rev"] == 111)
        .unwrap();
    assert_eq!(attempt["pick"]["target"], "C");
    assert_eq!(attempt["response"]["seat"], "B");
    assert_eq!(d["results"]["D"]["hu_delta"]["num"], -120);
    let effects = &a["summary"]["effects"][0];
    assert!(
        effects["interventions"]["candidate"]["heavy"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert_eq!(effects["paired"]["pairs"], 8);
    let diag = &a["examples"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["tag"] == "small")
        .unwrap()["diagnose"];
    assert!(diag["params"].get("wall_seed").is_none());
    assert!(call(diag.clone())["plan"]["small"].is_object());
}
