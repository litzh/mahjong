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

#[test]
fn loose_jiang_never_adds_qing_and_old_replays_keep_the_old_shape() {
    let mut args = example("B06", 1);
    args["position"]["indicator"] = json!("5b");
    args["position"]["hand"][8] = json!("6b");
    args["position"]["hand"][9] = json!("6b");
    for allow in [false, true] {
        args["position"]["rules"] = json!({"lai_allow_over_four":allow});
        let hu = analysis::run("analysis.hu", &args).unwrap();
        assert_eq!(hu["patterns"], json!(["jiang_yi_se"]));
        assert!(hu["alternatives"].is_null());
    }
    args["position"]["replay_version"] = json!(2);
    let old = analysis::run("analysis.hu", &args).unwrap();
    assert_eq!(old["patterns"], json!(["qing_yi_se", "jiang_yi_se"]));
}

#[test]
fn fifth_copy_includes_own_melds_but_not_other_players_or_rivers() {
    let mut p = json!({"ruleset":RULESET,"viewer":"A","dealer":"A","indicator":"4b","hand":["2w"],
        "melds":{"A":[{"type":"peng","tiles":["2w","2w","2w"],"from":"B","take":"2w"},
            {"type":"chi","tiles":["1t","2t","3t"],"from":"D","take":"1t"},
            {"type":"chi","tiles":["4t","5t","6t"],"from":"D","take":"4t"},
            {"type":"chi","tiles":["7t","8t","9t"],"from":"D","take":"7t"}],
            "B":[],"C":[],"D":[]},"singles":{"A":["5z"],"B":[],"C":[],"D":[]}});
    let judge = |p: &Value| {
        analysis::run(
            "analysis.hu",
            &json!({"position":p,"tile":"5b","source":{"type":"zi_mo"}}),
        )
        .unwrap()
    };
    let progress = |p: &Value| analysis::run("analysis.shanten", &json!({"position":p})).unwrap();
    assert_eq!(judge(&p)["can_hu"], false);
    assert_eq!(progress(&p)["shanten"], 1);
    p["rules"] = json!({"lai_allow_over_four":true});
    assert_eq!(judge(&p)["can_hu"], true);
    assert_eq!(progress(&p)["shanten"], 0);
    p["rules"] = json!({});
    p["melds"]["A"][0] = json!({"type":"peng","tiles":["1z","1z","1z"],"from":"B","take":"1z"});
    p["melds"]["B"] = json!([{"type":"chi","tiles":["1w","2w","3w"],"from":"A","take":"2w"}]);
    p["rivers"] = json!({"D":["2w","2w"]});
    assert_eq!(judge(&p)["can_hu"], true);
    assert_eq!(progress(&p)["shanten"], 0);
}

#[test]
fn late_push_repairs_liability_independently_of_a_round_long_hu_ban() {
    for repair in [true, false] {
        for stop in [false, true] {
            let r = round(
                "M16",
                14,
                json!({"tui_jin_repair":repair,"tui_jin_stop_hu":stop}),
            );
            let trace = &r["trace"];
            assert_eq!(trace["1"]["withheld"], json!(["C"]));
            assert_eq!(trace["9"]["missed_push"], json!(["C"]));
            assert_eq!(
                trace["9"]["withheld"],
                if repair { json!([]) } else { json!(["C"]) }
            );
            assert_eq!(trace["9"]["C"]["can_hu"], !stop);
            assert_eq!(trace["10"]["ok"], !stop);
            if stop {
                assert_eq!(
                    trace["9"]["C"]["judgment"]["reasons"][0]["code"],
                    "TUI_JIN_STOP_HU"
                );
            } else {
                assert_eq!(trace["10"]["last_entry"]["liability"], json!([]));
            }
        }
    }
    let off = round(
        "M16",
        14,
        json!({"tui_jin_liability":"off","tui_jin_stop_hu":true}),
    );
    assert_eq!(off["trace"]["1"]["missed_push"], json!([]));
    assert_eq!(off["trace"]["10"]["ok"], true);
    let safe = round(
        "M16",
        12,
        json!({"tui_jin_stop_hu":true,"tui_jin_repair":false}),
    );
    assert_eq!(safe["trace"]["1"]["missed_push"], json!([]));
}

#[test]
fn a_player_other_than_the_gold_trigger_can_collect_from_a_retainer() {
    let mut args = example("M16", 14);
    args["start"]["hands"]["B"] = json!(["3b"]);
    let result = scenario::run(&args).unwrap();
    let end = &result["trace"]["10"]["last_entry"];
    assert_eq!(end["seat"], "C");
    assert_eq!(
        end["liability"],
        json!([{"seat":"B","kind":"cheng_bao","reason":"tui_jin"}])
    );
}

#[test]
fn a_late_push_can_leave_the_player_liable_for_another_winner() {
    let mut args = example("M16", 14);
    // C 补完红中后不和。D 过牌，再由 A 摸到 4 条和牌。
    args["start"]["head"]
        .as_array_mut()
        .unwrap()
        .extend([json!("1w"), json!("4t")]);
    let steps = args["steps"].as_array_mut().unwrap();
    steps.pop();
    steps.extend([
        json!({"action":{"type":"discard","tile":"8w"}}),
        json!({"responses":{}}),
        json!({"action":{"type":"discard","tile":"1w"}}),
        json!({"responses":{}}),
        json!({"action":{"type":"hu"}}),
    ]);
    for repair in [false, true] {
        args["start"]["rules"] = json!({"tui_jin_repair":repair});
        let result = scenario::run(&args).unwrap();
        let entry = &result["trace"]["14"]["last_entry"];
        assert_eq!(entry["seat"], "A");
        assert_eq!(
            entry["liability"],
            if repair {
                json!([])
            } else {
                json!([{"seat":"C","kind":"cheng_bao","reason":"tui_jin"}])
            }
        );
    }
}

#[test]
fn stop_hu_is_private_and_applies_to_all_winning_sources() {
    let mut g = Game::create(&json!({
        "game_id":"stop","ruleset":RULESET,"dealer":"A","rules":{"tui_jin_stop_hu":true},
        "setup":{"kind":"seeded","seed":"42","shuffle":tiles::SHUFFLE}
    }))
    .unwrap();
    g.obligations.missed_push.insert(A);
    for seat in [None, Some(B)] {
        assert!(g.view(seat)["position"].get("tui_jin_missed").is_none());
    }
    assert_eq!(g.view(Some(A))["position"]["tui_jin_missed"], true);
    let mut args = example("B11", 1);
    args["position"]["rules"] = json!({"tui_jin_stop_hu":true});
    args["position"]["tui_jin_missed"] = json!(true);
    for src in [
        json!({"type":"zi_mo"}),
        json!({"type":"dian_pao","from":"C"}),
        json!({"type":"qiang_gang","from":"C"}),
        json!({"type":"hai_di"}),
        json!({"type":"gang_shang_hua"}),
    ] {
        args["source"] = src;
        let hu = analysis::run("analysis.hu", &args).unwrap();
        assert_eq!(hu["reasons"][0]["code"], "TUI_JIN_STOP_HU");
    }
}

#[test]
fn fourth_opening_cancels_rain_only_when_it_breaks_the_suit() {
    let mut args = example("R13", 0);
    args["events"].as_array_mut().unwrap().truncate(1);
    for (tile, valid) in [("1t", true), ("7b", false)] {
        let event = json!({"type":"meld","rev":13,"seat":"A","meld":{"type":"peng","tiles":[tile,tile,tile],"take":tile,"from":"D"}});
        args["events"].as_array_mut().unwrap().push(event);
        let check = analysis::run("validate.history", &args).unwrap();
        assert_eq!(check["status"], if valid { "valid" } else { "invalid" });
        args["events"].as_array_mut().unwrap().pop();
    }
}
