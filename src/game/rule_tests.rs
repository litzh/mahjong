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

    // W18 默认 7、5、5 番不能抢。改用自摸加番后，三家均达起和门槛。
    let draw = round("W18", 3, json!({"qiang_gang_fan":"zi_mo"}));
    let player = &draw["trace"]["1"]["B"];
    assert_eq!(player["can_hu"], true);
    assert_eq!(
        player["judgment"]["fan_by_seat"],
        json!({"A":7,"C":6,"D":6})
    );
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
fn quan_qiu_ren_counts_only_exposed_melds_and_keeps_the_pair_constraint() {
    for (id, pattern) in [
        ("G01", false),
        ("G08", true),
        ("G10", true),
        ("G12", false),
        ("G13", true),
    ] {
        for enabled in [true, false] {
            let mut args = example(id, 0);
            args["position"]["rules"] = json!({"quan_qiu_ren_da_hu":enabled});
            let h = analysis::run("analysis.hu", &args).unwrap();
            assert_eq!(
                h["patterns"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("quan_qiu_ren")),
                enabled && pattern
            );
            assert_eq!(h["size"] == "da_hu", id == "G13" || (enabled && pattern));
        }
    }
    for id in ["G09", "G11"] {
        let h = analysis::run("analysis.hu", &example(id, 0)).unwrap();
        assert_eq!(h["can_hu"], false);
    }
    for kind in ["dian_gang", "jia_gang"] {
        let mut args = example("G10", 0);
        args["position"]["melds"]["A"][2]["type"] = json!(kind);
        args["position"]["melds"]["A"][2]["tiles"] = json!(["1z", "1z", "1z", "1z"]);
        let h = analysis::run("analysis.hu", &args).unwrap();
        assert_eq!(h["patterns"], json!(["quan_qiu_ren"]));
    }
}

#[test]
fn robbing_a_jiang_kong_can_add_a_pattern_and_a_reason_but_never_a_second_share() {
    let mut args = example("G10", 0);
    args["position"]["hand"] = json!(["5b"]); // 8 筒四张都在加杠者处，只能用癞子配将
    args["position"]["melds"]["D"] =
        json!([{"type":"peng","tiles":["8b","8b","8b"],"from":"B","take":"8b"}]);
    args["tile"] = json!("8b");
    args["source"] = json!({"type":"qiang_gang","from":"D"});
    for (mode, enabled, expected, fan) in [
        ("dian_pao", true, json!(["qiang_gang", "quan_qiu_ren"]), 8),
        ("dian_pao", false, json!(["qiang_gang"]), 7),
        ("zi_mo", true, json!(["qiang_gang"]), 8),
        ("zi_mo", false, json!(["qiang_gang"]), 8),
    ] {
        let rules = json!({"qiang_gang_fan":mode,"quan_qiu_ren_da_hu":enabled});
        args["position"]["rules"] = rules.clone();
        let hu = analysis::run("analysis.hu", &args).unwrap();
        assert_eq!(hu["patterns"], expected);
        assert_eq!(hu["self_fan"], fan);
        assert_eq!(hu["hard"], false);
        let r = round("R17", 1, rules);
        let entry = &r["trace"]["2"]["last_entry"];
        let reasons = entry["liability"].as_array().unwrap();
        assert_eq!(reasons.len(), if mode == "zi_mo" { 1 } else { 2 });
        assert!(reasons.iter().all(|l| l["seat"] == "D"));
        assert_eq!(
            entry["delta"]["A"]["num"].as_i64().unwrap(),
            -entry["delta"]["D"]["num"].as_i64().unwrap()
        );
        for line in entry["lines"].as_array().unwrap() {
            let items = line["items"].as_array().unwrap();
            let has = |k: &str| items.iter().any(|item| item["kind"] == k);
            assert_eq!(has("zi_mo"), mode == "zi_mo");
            assert_eq!(has("dian_pao"), mode == "dian_pao" && line["seat"] == "D");
        }
    }
}

#[test]
fn old_positions_preserve_non_jiang_and_concealed_kong_exemptions() {
    let mut args = example("G12", 0);
    args["position"]["replay_version"] = json!(4);
    let old = analysis::run("analysis.hu", &args).unwrap();
    assert_eq!(old["missing"], json!(["quan_qiu_ren_exemption"]));
    let m = tiles::Mapping::new(parse(&json!("3b")).unwrap());
    let hand: Vec<Tile> = parse(&json!(["2b", "5w"])).unwrap();
    for (mode, exempt) in [
        ("remaining", false),
        ("remaining_allow_pi", true),
        ("include_discard_allow_pi", false),
    ] {
        let rules = Rules::from_old_fields(&json!({"quan_qiu_ren_exemption":mode})).unwrap();
        assert_eq!(
            rules.all_jiang(m, &hand, parse(&json!("6b")).unwrap()),
            exempt
        );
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

#[test]
fn wind_scores_include_each_interim_payment_once_at_the_decision() {
    let mut g = Game::create(&json!({
        "game_id":"scores","ruleset":RULESET,"dealer":"C",
        "setup":{"kind":"seeded","seed":"42","shuffle":tiles::SHUFFLE}
    }))
    .unwrap();
    let opening = ai::WindContext {
        rotations: 14,
        form: None,
        balance: [1, -1, 0, 0],
    };
    g.record(score::interim(&g.board, A, "qi_pi"));
    assert_eq!(
        g.wind_context(opening).unwrap().balance,
        [1801, -601, -600, -600]
    );
    g.record(score::interim(&g.board, C, "shi_gang"));
    for _ in 0..2 {
        let at_decision = g.wind_context(opening).unwrap();
        assert_eq!(at_decision.balance, [1201, -1201, 1200, -1200]);
        assert_eq!(at_decision.rotations, 14);
    }
}
