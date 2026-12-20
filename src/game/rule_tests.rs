//! 在现有用例的同一局面上切换配置，比较正式裁决、算牌和公开校验。
use super::*;
use Seat::*;
use rules::*;

fn example(id: &str, index: usize) -> Value {
    include_str!("../../cases/scenarios.jsonl")
        .lines()
        .chain(include_str!("../../cases/regression.jsonl").lines())
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|v| v["id"] == id)
        .nth(index)
        .unwrap()["params"]
        .take()
}
fn round(id: &str, index: usize, rules: Value) -> Value {
    let mut args = example(id, index);
    args["start"]["rules"] = rules;
    scenario::run(&args).unwrap()
}

#[test]
fn self_draw_options_are_independent_and_can_change_eligibility() {
    for (i, key, other) in [
        (0, "gang_shang_hua_zi_mo", "hai_di_zi_mo"),
        (1, "hai_di_zi_mo", "gang_shang_hua_zi_mo"),
    ] {
        let mut args = example("M07", i);
        args["position"]["rules"] = json!({other:false});
        let got = analysis::run("analysis.hu", &args).unwrap();
        assert_eq!(got["self_fan"], 6);
        args["position"]["rules"] = json!({key:false});
        let got = analysis::run("analysis.hu", &args).unwrap();
        assert_eq!(got["self_fan"], 5);
        assert_eq!(got["can_hu"], false);
        assert_eq!(got["size"], "da_hu");
    }
}

#[test]
fn qiang_gang_requires_three_payments_before_liability() {
    let mut args = example("B15", 0);
    args["position"]["melds"]["B"] = json!([]);
    let got = analysis::run("analysis.hu", &args).unwrap();
    assert_eq!(got["fan_by_seat"], json!({"B":5,"C":11,"D":7}));
    assert_eq!(got["can_hu"], false);
    assert!(got["settlement"].is_null());
    args["position"]["replay_version"] = json!(1);
    let legacy = analysis::run("analysis.hu", &args).unwrap();
    assert_eq!(legacy["fan_by_seat"], json!({"B":6,"C":12,"D":7}));
    assert_eq!(legacy["can_hu"], true);
    assert_eq!(legacy["settlement"]["liability"][0]["seat"], "D");
}

#[test]
fn guard_modes_apply_only_to_the_eligible_tiles_and_shapes() {
    let same = round("W13", 1, json!({"guo_shui":"same_tile"}));
    let trace = &same["trace"];
    assert_eq!(trace["2"]["D"]["guo_shui"], json!({"6t":"jin_ding_only"}));
    assert_eq!(trace["3"]["D"]["can_hu"], true);
    assert_eq!(
        trace["4"]["D"]["guo_shui"],
        json!({"6t":"jin_ding_only","3t":"jin_ding_only"})
    );
    assert_eq!(trace["5"]["D"]["can_hu"], false);
    let off = round("W13", 0, json!({"guo_shui":"off"}));
    assert!(off["trace"]["2"]["D"]["guo_shui"].is_null());
    assert_eq!(off["trace"]["4"]["outcome"]["winner"], "D");
    for (i, mode, ok) in [
        (0, "four_open", true),
        (1, "four_open", false),
        (1, "off", true),
    ] {
        let r = round("W17", i, json!({"peng_peng_all_wait":mode}));
        assert_eq!(r["trace"]["1"]["A"]["can_hu"], ok);
    }
}

#[test]
fn pi_fan_and_qi_pi_are_independent() {
    let r = round("M15", 1, json!({"pi_fan":0,"qi_pi_red":false}));
    let t = &r["trace"]["1"];
    assert_eq!(t["A"]["fan"], 1);
    assert_eq!(t["A"]["pi_count"], 6);
    assert_eq!(t["A"]["gang_count"], 7);
    assert_eq!(t["entries"], 0);
    let r = round("M15", 0, json!({"pi_fan":0,"qi_pi_red":false}));
    assert_eq!(r["trace"]["1"]["last_entry"]["kind"], "qi_pi");
    assert_eq!(r["trace"]["1"]["A"]["fan"], 0);
}

#[test]
fn push_can_exclude_dealer_or_waive_only_the_pi_discard() {
    let r = round("M16", 4, json!({"tui_jin_dealer":false}));
    assert_eq!(r["start"]["A"]["push_fan"], 8);
    assert_eq!(r["start"]["B"]["push"], false);
    for mode in ["off", "end_with_pi_exempt"] {
        let r = round("M16", 9, json!({"tui_jin_liability":mode}));
        assert_eq!(r["trace"]["1"]["withheld"], json!([]));
        assert_eq!(r["trace"]["6"]["last_entry"]["liability"], json!([]));
        let r = round("M16", 4, json!({"tui_jin_liability":mode}));
        let expected = if mode == "off" {
            json!([])
        } else {
            json!(["B"])
        };
        assert_eq!(r["trace"]["1"]["withheld"], expected);
    }
}

#[test]
fn quan_qiu_ren_checks_discard_and_jiang_pi_separately() {
    let mut args = example("R20", 0);
    // 四碰成大和，点炮张可用非将的 6 筒。剩余手牌含 2 筒（皮子），癞子 4 筒。
    for meld in args["start"]["melds"]["A"].as_array_mut().unwrap() {
        let t = meld["take"].clone();
        meld["type"] = json!("peng");
        meld["tiles"] = json!([t, t, t]);
    }
    args["start"]["indicator"] = json!("3b");
    args["start"]["hands"]["A"][0] = json!("6b");
    args["start"]["hands"]["D"][0] = json!("6b");
    args["start"]["hands"]["D"][1] = json!("2b");
    args["steps"][0]["action"]["tile"] = json!("6b");
    for (mode, liable) in [
        ("remaining", true),
        ("remaining_allow_pi", false),
        ("include_discard_allow_pi", true),
    ] {
        args["start"]["rules"] = json!({"quan_qiu_ren_exemption":mode});
        let r = scenario::run(&args).unwrap();
        let entry = &r["trace"]["2"]["last_entry"];
        assert_eq!(entry["seat"], "A");
        assert_eq!(!entry["liability"].as_array().unwrap().is_empty(), liable);
    }
}

#[test]
fn rain_suits_and_repair_apply_in_history_and_play() {
    let mut args = example("R13", 0);
    args["position"]["rules"] = json!({"xia_yu_duration":"every_turn_repair"});
    let validate = |args: &Value| analysis::run("validate.history", args).unwrap()["status"].take();
    assert_eq!(validate(&args), "valid");
    args["events"].as_array_mut().unwrap().truncate(1);
    assert_eq!(validate(&args), "invalid");
    for (tile, mode) in [("3b", "include_pi"), ("5b", "include_lai")] {
        args["events"][0]["tile"] = json!(tile);
        args["position"]["hand"][1] = json!(tile);
        for (setting, expected) in [
            (mode, "valid"),
            ("ordinary", "invalid"),
            ("all_suited", "valid"),
        ] {
            args["position"]["rules"] = json!({"xia_yu_tiles":setting});
            assert_eq!(validate(&args), expected);
        }
    }
    // 第一轮无牌，第二轮有牌漏打，第三轮补打。
    for (mode, initial, miss, after) in [
        (RainDuration::EveryTurn, false, true, true),
        (RainDuration::NextTurn, true, false, false),
        (RainDuration::FirstChance, false, true, true),
        (RainDuration::EveryTurnRepair, false, true, false),
    ] {
        let mut g=Game::create(&json!({"game_id":"r","ruleset":RULESET,"dealer":"C","rules":{"xia_yu_duration":mode},"setup":{"kind":"seeded","seed":"23","shuffle":tiles::SHUFFLE}})).unwrap();
        g.map = Mapping::new(parse(&args["position"]["indicator"]).unwrap());
        g.board
            .melds
            .insert(A, parse(&args["position"]["melds"]["A"]).unwrap());
        g.hands.insert(C, vec![]);
        g.check_rain(C, Tile(0));
        assert_eq!(g.obligations.rain_done.contains(&(C, A)), initial);
        g.hands.insert(C, vec![Tile(14)]);
        g.check_rain(C, Tile(0));
        assert_eq!(g.obligations.missed.contains_key(&A), miss);
        g.check_rain(C, Tile(14));
        assert_eq!(g.obligations.missed.contains_key(&A), after);
        assert!(g.view(None)["position"].get("xia_yu_done").is_none());
        assert!(g.view(Some(B))["position"].get("xia_yu_done").is_none());
    }
}
