use super::*;
use wuhan_mahjong::model::Seat;
use wuhan_mahjong::table::Policy;

fn setup(policy: Policy) -> Table {
    Table::new(
        new_id(),
        Settings {
            rules: Default::default(),
            seed: "42".into(),
            bot_seed: "".into(),
            human: Seat::A,
            dealer: Seat::A,
            policy,
        },
    )
    .unwrap()
}
fn action(v: &Value) -> Option<Action> {
    if v["needs_input"] == false {
        return None;
    }
    let list = v["legal_actions"].as_array().unwrap();
    let choice = ["hu", "pass", "discard", "dan_gang"]
        .into_iter()
        .find_map(|kind| list.iter().find(|a| a["type"] == kind))
        .unwrap();
    Some(serde_json::from_value(choice.clone()).unwrap())
}
#[test]
fn deterministic_resume_and_replay() {
    for policy in [Policy::Basic, Policy::Uniform] {
        let mut t = setup(policy);
        let mut second = setup(policy);
        let mut mid = None;
        while !t.ended() {
            let snap = t.snapshot(false).unwrap();
            assert!(snap.get("hands").is_none());
            assert!(t.rev() < 400);
            if t.rev() == 4 {
                mid = Some(snap["position"].clone());
                t = Table::restore(new_id(), &t.archive(), None).unwrap();
            }
            let _ = t.analysis().unwrap();
            let a = action(&snap);
            t.advance(a.clone()).unwrap();
            second.advance(a).unwrap();
        }
        assert_eq!(t.archive(), second.archive());
        let orig = t.archive();
        let restored = Table::restore(new_id(), &orig, None).unwrap();
        assert_eq!(t.archive(), restored.archive());
        let review = restored.branch(new_id(), 4).unwrap();
        assert_eq!(review.snapshot(false).unwrap()["position"], mid.unwrap());
        let last = restored.snapshot(false).unwrap();
        let next = t.next(new_id()).unwrap().snapshot(false).unwrap();
        assert_eq!(next["session"]["round"], 2);
        assert_eq!(next["position"]["dealer"], "B");
        assert_eq!(
            next["session"]["previous"],
            last["outcome"]["previous_jin_ding"]
        );
        for (i, s) in ["A", "B", "C", "D"].into_iter().enumerate() {
            let q = &last["outcome"]["delta"][s];
            assert_eq!(
                next["session"]["balance"][i],
                q["num"].as_i64().unwrap() * 6 / q["den"].as_i64().unwrap()
            );
        }
    }
}
#[test]
fn server_checks_identity_version_and_private_views() {
    let dir = std::env::temp_dir().join(new_id());
    fs::create_dir_all(&dir).unwrap();
    let mut store = Store {
        dir: dir.clone(),
        live: None,
    };
    let t = setup(Policy::Basic);
    let id = t.id().to_owned();
    let s = store.save(t).unwrap();
    assert_eq!(s["position"]["indicator"], "7z");
    assert!(s["events"][0].get("private").is_none());
    assert!(
        store
            .call(Call::Step {
                id: id.clone(),
                rev: 0,
                action: None
            })
            .is_err()
    );
    let play = || Call::Step {
        id: id.clone(),
        rev: 0,
        action: action(&s),
    };
    let v = store.call(play()).unwrap();
    assert_eq!(v["rev"], 1);
    store.live = None;
    assert_eq!(store.call(Call::Resume { id: id.clone() }).unwrap(), v);
    assert_eq!(store.call(play()).unwrap_err()["code"], "STALE_REV");
    assert_eq!(
        store.call(Call::Export { id: id.clone() }).unwrap_err()["code"],
        "FORBIDDEN"
    );
    assert_eq!(
        store
            .call(Call::Review {
                id: id.clone(),
                at: 0,
                full: true
            })
            .unwrap_err()["code"],
        "FORBIDDEN"
    );
    assert!(store.read("../file").is_err());
    fs::remove_file(dir.join(format!("{id}.json"))).unwrap();
    fs::remove_dir(dir).unwrap();
}
#[test]
fn first_turn_exposes_mapping_and_allows_both_single_kong_choices() {
    let mut t = setup(Policy::Basic);
    let card = serde_json::from_value(json!("6z")).unwrap();
    assert!(t.advance(Some(Action::Discard { tile: card })).is_err());
    let v = t.snapshot(false).unwrap();
    assert_eq!(v["rev"], 0);
    assert_eq!(v["position"]["phase"], "turn");
    assert_eq!(v["position"]["pi"], json!(["5z", "6z", "7z"]));
    assert!(v["position"].get("pending").is_none());
    assert_eq!(v["needs_input"], true);
    let analysis = t.analysis().unwrap();
    assert_eq!(analysis["counts"]["7z"]["known"], 1);
    assert!(
        analysis["options"]
            .as_array()
            .is_some_and(|a| !a.is_empty())
    );
    for replace in [false, true] {
        let mut copy = t.branch(new_id(), 0).unwrap();
        copy.advance(Some(Action::DanGang {
            tile: card,
            replace,
        }))
        .unwrap();
        let v = copy.snapshot(false).unwrap();
        assert_eq!(v["rev"], 1);
        assert_eq!(v["position"]["wall_left"], 81);
        assert_eq!(v["position"]["singles"]["A"], json!(["6z"]));
        assert_eq!(v["position"]["actor"], if replace { "A" } else { "B" });
        assert_eq!(v["position"]["open_meld_count"]["A"], 0);
        assert_eq!(v["fixed"]["A"], 1);
    }
}

#[test]
fn basic_bot_uses_public_pi_on_first_turn() {
    let mut t = Table::new(
        new_id(),
        Settings {
            rules: Default::default(),
            seed: "42".into(),
            bot_seed: "".into(),
            human: Seat::B,
            dealer: Seat::A,
            policy: Policy::Basic,
        },
    )
    .unwrap();
    t.advance(None).unwrap();
    let v = t.snapshot(false).unwrap();
    assert_eq!(v["position"]["singles"]["A"], json!(["6z"]));
    assert_eq!(v["position"]["actor"], "A");
    assert_eq!(v["events"][2]["replace"], true);
    assert!(v["events"][3].get("tile").is_none());
}

#[test]
fn winning_replay_and_balances_match() {
    // 固定真人首打。即使起手有皮子，庄家也可以先打普通牌。
    for (seed, first, source) in [
        ("3", "1w", "hai_di"),
        ("6", "2w", "gang_shang_hua"),
        ("20", "6w", "dian_pao"),
    ] {
        let mut t = Table::new(
            new_id(),
            Settings {
                rules: Default::default(),
                seed: seed.to_string(),
                bot_seed: "".into(),
                human: Seat::A,
                dealer: Seat::A,
                policy: Policy::Basic,
            },
        )
        .unwrap();
        t.advance(Some(Action::Discard {
            tile: serde_json::from_value(json!(first)).unwrap(),
        }))
        .unwrap();
        while !t.ended() {
            let v = t.snapshot(false).unwrap();
            let legal = v["legal_actions"].as_array().unwrap();
            let p = &v["position"];
            let a = if v["needs_input"] == true {
                let a = legal
                    .iter()
                    .min_by_key(|a| match a["type"].as_str().unwrap() {
                        "hu" => 0,
                        "dian_gang" | "an_gang" | "jia_gang" => 1,
                        "peng" => 2,
                        "chi" => 3,
                        "dan_gang" if a["replace"] == true && a["tile"] != p["lai"] => 4,
                        "discard" => 5,
                        "dan_gang" if a["replace"] == true => 6,
                        _ => 7,
                    })
                    .unwrap();
                if a["type"] == "hu" {
                    assert_eq!(t.analysis().unwrap()["current"]["can_hu"], true);
                }
                Some(serde_json::from_value(a.clone()).unwrap())
            } else {
                None
            };
            t.advance(a).unwrap();
        }
        let v = t.snapshot(false).unwrap();
        assert_eq!(v["outcome"]["winner"], "A");
        let out = &v["outcome"];
        assert_eq!(out["source"]["type"], source);
        let after = t.next(new_id()).unwrap().snapshot(false).unwrap();
        assert!(after["session"]["balance"][0].as_i64().unwrap() > 0);
        assert_eq!(
            v,
            Table::restore(t.id().into(), &t.archive(), None)
                .unwrap()
                .snapshot(false)
                .unwrap()
        );
    }
}

#[test]
fn configured_round_keeps_rules_on_replay_branch_and_next_deal() {
    let settings: Settings = serde_json::from_value(
        json!({"human":"A","dealer":"A","policy":"basic","seed":"42",
            "rules":{"gang_shang_hua_zi_mo":false,"hai_di_zi_mo":false,"guo_shui":"same_tile",
                "peng_peng_all_wait":"four_open","pi_fan":0,"qi_pi_red":false,
                "quan_qiu_ren_exemption":"include_discard_allow_pi","xia_yu_tiles":"all_suited",
                "xia_yu_duration":"first_chance","tui_jin_dealer":false,
                "tui_jin_liability":"end_with_pi_exempt","closed_by_openings_only":true,
                "stack_multipliers":false,"interim_multiplier":"lai_and_closed"}
        }),
    )
    .unwrap();
    let rules = json!(settings.rules);
    let mut t = Table::new(new_id(), settings).unwrap();
    let initial = t.snapshot(false).unwrap();
    assert_eq!(initial["position"]["rules"], rules);
    assert_eq!(
        initial["default_rules"],
        json!(wuhan_mahjong::Rules::default())
    );
    while !t.ended() {
        assert!(t.rev() < 400);
        t.advance(action(&t.snapshot(false).unwrap())).unwrap();
    }
    let mut saved = t.archive();
    assert_eq!(saved["record"]["initial"]["rules"], rules);
    assert_eq!(
        Table::restore(new_id(), &saved, None).unwrap().archive(),
        saved
    );
    assert_eq!(
        t.branch(new_id(), 0).unwrap().snapshot(false).unwrap()["position"],
        initial["position"]
    );
    assert_eq!(
        t.next(new_id()).unwrap().archive()["record"]["initial"]["rules"],
        rules
    );
    saved["session"]["config"]["rules"]["pi_fan"] = json!(1);
    assert!(Table::restore(new_id(), &saved, None).is_err());
}
