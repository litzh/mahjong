use super::*;
use wuhan_mahjong::model::Seat;
use wuhan_mahjong::table::Policy;

fn setup(policy: Policy) -> Table {
    Table::new(
        new_id(),
        Settings {
            match_mode: Default::default(),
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
        let expected = match policy {
            Policy::Heuristic
            | Policy::Intermediate
            | Policy::MonteCarlo
            | Policy::Personalized => {
                unreachable!("旧版只有两种随机策略")
            }
            Policy::Basic => {
                "A3w - B7z+ B5z+ B1w CG C6z+ C7z+ C7b - D5z+ D5z+ D5w - A4w - B9b - C1b - \
                D6w - A9w - B2z - C3t - D4z - A5b - B6t - C7t - D3t - A6b B7b8b \
                B9w - C7w - D3z - A3b - B3z - C5b - D4t - A8w - B4t - C9w - \
                D4z - A3w - B2t - C9t - D1b - A6b - B7t - C6w - D6b - A7b - \
                B5w - C3t D1t2t D9t - A7b - B1t - C5b - D6w - A8b - B1t - C2w - \
                D5w - A3b - B5w - C3t - D9w - A3b - B3w - C9b - D5z+ D2t - A8w \
                - B3z - C6z+ C7w - D8b - A2w CP C8b - D9t CH"
            }
            Policy::Uniform => {
                "A3w - B5z+ B6t - C8w - D6b - A4w B3w5w B2z - C6z+ C9t DP D1t - A9w - \
                B5w C6w7w C1b - D5z- A9w - B3z - C2t - D4z - A5b - B1z+ B7t - C2w - \
                D8w - A9w - B7z- C4t - D7z- A2b - B8b - C1w - D2w - A6w - B4z - \
                C8t - D9t - A1b - B5t - C7t - D5z+ D1t CP C1z+ C7w - D4w - A5b - \
                B3b - C1z- D5w - A2b - B8w - C1w - D7z+ D4b - A6b B5b7b B8b C7b9b C9w - \
                D3z - A2b - B3t - C3z - D6z+ D7t - A6b - B6w - C2b - D4t - A7b \
                - B9b - C5b - D6z- A7b - B8w - C1w - D1z+ D2t - A1b - - - - \
                -"
            }
        };
        assert_eq!(trace(&orig["record"]), expected);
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
        model: None,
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
            match_mode: Default::default(),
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

fn play_winning_hand(t: &mut Table, first: &str) {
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
                match_mode: Default::default(),
                rules: Default::default(),
                seed: seed.to_string(),
                bot_seed: "".into(),
                human: Seat::A,
                dealer: Seat::A,
                policy: Policy::Basic,
            },
        )
        .unwrap();
        play_winning_hand(&mut t, first);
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
                "lai_allow_over_four":true,"tui_jin_repair":false,"tui_jin_stop_hu":true,
                "peng_peng_all_wait":"four_open","pi_fan":0,"qi_pi_red":false,
                "quan_qiu_ren_da_hu":false,"qiang_gang_fan":"zi_mo","xia_yu_tiles":"all_suited",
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
    let mut v2 = saved.clone();
    v2["record"]["replay_version"] = json!(2);
    v2["record"]["steps"] = json!([]);
    {
        let fields = &mut v2["record"]["initial"]["rules"];
        fields.as_object_mut().unwrap().remove("qiang_gang_fan");
        fields.as_object_mut().unwrap().remove("quan_qiu_ren_da_hu");
        fields["quan_qiu_ren_exemption"] = json!("include_discard_allow_pi");
    }
    v2["session"]["config"]["rules"] = v2["record"]["initial"]["rules"].clone();
    for key in [
        "dealer_continues",
        "lai_allow_over_four",
        "tui_jin_repair",
        "tui_jin_stop_hu",
    ] {
        v2["record"]["initial"]["rules"]
            .as_object_mut()
            .unwrap()
            .remove(key);
        v2["session"]["config"]["rules"]
            .as_object_mut()
            .unwrap()
            .remove(key);
    }
    let old = Table::restore(new_id(), &v2, None).unwrap();
    assert_eq!(old.archive()["record"], v2["record"]);
    assert_eq!(
        old.snapshot(false).unwrap()["position"]["rules"]["lai_allow_over_four"],
        true
    );
    assert_eq!(
        old.branch(new_id(), 0).unwrap().archive()["record"],
        v2["record"]
    );
    saved["session"]["config"]["rules"]["pi_fan"] = json!(1);
    assert!(Table::restore(new_id(), &saved, None).is_err());
}

// b57e46b 同种对局的完整动作序列。每步一个标记，响应窗包含落选意向，- 表示全过。
fn trace(record: &Value) -> String {
    fn token(seat: &str, value: &Value) -> String {
        let a: Action = serde_json::from_value(value.clone()).unwrap();
        let code = match a {
            Action::Pass => return String::new(),
            Action::Discard { tile } => tile.code(),
            Action::DanGang { tile, replace } => {
                format!("{}{}", tile.code(), if replace { "+" } else { "-" })
            }
            Action::Chi { r#use: [a, b] } => format!("{}{}", a.code(), b.code()),
            Action::AnGang { tile } => format!("A{}", tile.code()),
            Action::JiaGang { tile } => format!("J{}", tile.code()),
            Action::DianGang => "G".into(),
            Action::Hu => "H".into(),
            Action::Peng => "P".into(),
        };
        format!("{seat}{code}")
    }
    record["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| {
            let p = &step["params"];
            let code = if let Some(s) = p["seat"].as_str() {
                token(s, &p["action"])
            } else {
                p["responses"]
                    .as_object()
                    .unwrap()
                    .iter()
                    .map(|(s, a)| token(s, a))
                    .collect()
            };
            if code.is_empty() {
                "-".to_owned()
            } else {
                code
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn legacy_table_migrates_without_changing_a_single_choice() {
    for policy in [Policy::Basic, Policy::Uniform] {
        let mut original = setup(policy);
        for _ in 0..9 {
            original
                .advance(action(&original.snapshot(false).unwrap()))
                .unwrap();
        }
        let mut legacy = original.archive();
        legacy["format"] = json!("wuhan-table-v1");
        legacy["session"].as_object_mut().unwrap().remove("players");
        legacy["session"]["config"]
            .as_object_mut()
            .unwrap()
            .remove("rules");
        let mut resumed = Table::restore(new_id(), &legacy, None).unwrap();
        assert_eq!(original.archive(), resumed.archive());
        while !original.ended() {
            let input = action(&original.snapshot(false).unwrap());
            original.advance(input.clone()).unwrap();
            resumed.advance(input).unwrap();
        }
        assert_eq!(original.archive(), resumed.archive());
        assert_eq!(original.archive()["record"]["initial"].get("players"), None);
    }
}

#[test]
fn mixed_table_freezes_validated_profiles_and_uses_each_players_policy() {
    let config = json!({"human":"A","dealer":"A","policy":"basic","seed":"42"});
    let players = json!({"A":{"type":"human"},"B":{"type":"ai","level":0},
        "C":{"type":"ai","level":1},"D":{"type":"ai","level":1,"style":"balanced"}});
    let mut table = Table::with_players(
        new_id(),
        serde_json::from_value(config.clone()).unwrap(),
        serde_json::from_value(players.clone()).unwrap(),
    )
    .unwrap();
    let frozen = table.archive()["session"]["players"].clone();
    assert_eq!(
        frozen["B"],
        json!({"type":"ai","level":0,"strategy":"uniform","style":"balanced","version":1})
    );
    assert_eq!(frozen["D"]["strategy"], "basic");
    while !table.ended() {
        assert!(table.rev() < 400);
        table
            .advance(action(&table.snapshot(false).unwrap()))
            .unwrap();
    }
    // B 的前两步与全桌完全随机相同，C 在其首轮按基础随机优先补皮。
    let archive = table.archive();
    assert!(trace(&archive["record"]).starts_with("A3w - B5z+ B6t - C6z+"));
    assert_eq!(
        Table::restore(new_id(), &archive, None).unwrap().archive(),
        archive
    );
    for t in [
        table.branch(new_id(), 3).unwrap(),
        table.next(new_id()).unwrap(),
    ] {
        assert_eq!(t.snapshot(false).unwrap()["session"]["players"], frozen);
    }
    for field in ["version", "strategy", "style", "level"] {
        let mut broken = archive.clone();
        broken["session"]["players"]["C"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert!(Table::restore(new_id(), &broken, None).is_err());
    }
    let mut bots = serde_json::from_value::<Seats<Player>>(players).unwrap();
    bots.insert(Seat::C, Player::Human {});
    assert!(
        Table::with_players(
            new_id(),
            serde_json::from_value(config.clone()).unwrap(),
            bots.clone()
        )
        .is_err()
    );
    bots.remove(&Seat::C);
    assert!(Table::with_players(new_id(), serde_json::from_value(config).unwrap(), bots).is_err());
}

#[test]
fn heuristic_advice_and_resume_preserve_the_whole_round() {
    let mut live = setup(Policy::Heuristic);
    let mut control = setup(Policy::Heuristic);
    let players = live.archive()["session"]["players"].clone();
    assert_eq!(players["B"]["level"], 2);
    while !live.ended() {
        assert!(live.rev() < 400);
        let snap = live.snapshot(false).unwrap();
        let input = action(&snap);
        if input.is_some() {
            let hints = live.analysis().unwrap();
            let advice = &hints["advice"];
            assert_eq!(advice["seat"], "A");
            assert_eq!(advice["rev"], live.rev());
            let actions: Vec<_> = advice["candidates"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| &c["action"])
                .collect();
            assert_eq!(json!(actions), snap["legal_actions"]);
        }
        live.advance(input.clone()).unwrap();
        control.advance(input).unwrap();
        if live.rev() == 4 {
            live = Table::restore(new_id(), &live.archive(), None).unwrap();
        }
    }
    assert_eq!(live.archive(), control.archive());
    let fork = live.branch(new_id(), 3).unwrap();
    assert_eq!(fork.archive()["session"]["players"], players);
    assert_eq!(
        live.next(new_id()).unwrap().archive()["session"]["players"],
        players
    );
}

#[test]
fn mixed_memory_replays_from_moves_and_keeps_human_analysis_intact() {
    let mut observed = Table::with_players(
        new_id(),
        serde_json::from_value(json!({"human":"A","dealer":"A","policy":"heuristic","seed":"42"})).unwrap(),
        serde_json::from_value(json!({
            "A":{"type":"human"},
            "B":{"type":"ai","level":2,"perception":{"level":0}},
            "C":{"type":"ai","level":2,"perception":{"level":2}},
            "D":{"type":"ai","level":2,"perception":{"discard_owner_memory":0,"wall":{"mode":"bucket","size":7}}}
        })).unwrap(),
    ).unwrap();
    let frozen = observed.archive()["session"]["players"].clone();
    assert_eq!(frozen["B"]["perception"]["discard_count"], "none");
    assert_eq!(frozen["C"]["perception"]["discard_owner_memory"], 3);
    assert_eq!(frozen["D"]["perception"]["wall"]["size"], 7);
    assert_eq!(
        observed.analysis().unwrap(),
        setup(Policy::Heuristic).analysis().unwrap()
    );
    let initial = observed.archive();
    let mut control = Table::restore(new_id(), &initial, None).unwrap();
    while !observed.ended() {
        assert!(observed.rev() < 400);
        let input = action(&observed.snapshot(false).unwrap());
        observed.advance(input.clone()).unwrap();
        control.advance(input).unwrap();
        if observed.rev() == 12 {
            observed = Table::restore(new_id(), &observed.archive(), None).unwrap();
        }
    }
    let archive = observed.archive();
    assert_eq!(archive, control.archive());
    assert!(!archive["record"].to_string().contains("perception"));
    let mut branch = observed.branch(new_id(), 10).unwrap();
    while !branch.ended() {
        branch
            .advance(action(&branch.snapshot(false).unwrap()))
            .unwrap();
    }
    assert_eq!(branch.archive(), archive);
    assert_eq!(
        observed.next(new_id()).unwrap().archive()["session"]["players"],
        frozen
    );
    let mut broken = initial;
    broken["session"]["players"]["D"]["perception"]
        .as_object_mut()
        .unwrap()
        .remove("discard_count");
    assert!(Table::restore(new_id(), &broken, None).is_err());
}

#[test]
fn intermediate_archive_keeps_level_distinct_from_the_shared_heuristic_algorithm() {
    let mut table = setup(Policy::Intermediate);
    let archive = table.archive();
    let bots = &archive["session"]["players"];
    assert_eq!(archive["session"]["config"]["policy"], "intermediate");
    assert_eq!(bots["B"]["level"], 3);
    assert_eq!(bots["B"]["strategy"], "heuristic");
    let hints = table.analysis().unwrap();
    assert_eq!(hints["advice"]["profile"]["level"], 2);
    assert_eq!(hints["advice_l3"]["profile"]["level"], 3);
    assert_eq!(hints["advice_l3"]["seat"], "A");
    assert_eq!(table.archive(), archive);
    for _ in 0..10 {
        if table.ended() {
            break;
        }
        table
            .advance(action(&table.snapshot(false).unwrap()))
            .unwrap();
    }
    let mut replay = Table::restore(new_id(), &table.archive(), Some(0)).unwrap();
    while replay.rev() < table.rev() {
        replay
            .advance(action(&replay.snapshot(false).unwrap()))
            .unwrap();
    }
    assert_eq!(table.archive(), replay.archive());
    assert_eq!(table.archive()["session"]["players"], *bots);
}

#[test]
fn advanced_advice_and_replay_use_only_the_human_view_and_frozen_budget() {
    let config: Settings = serde_json::from_value(json!({
        "human":"A","dealer":"A","policy":"monte_carlo","seed":"42","bot_seed":"9"
    }))
    .unwrap();
    let players = serde_json::from_value(json!({
        "A":{"type":"human"},
        "B":{"type":"ai","level":4,"perception":{"level":1},"budget":{"samples":2,"candidates":2}},
        "C":{"type":"ai","level":1},"D":{"type":"ai","level":1}
    }))
    .unwrap();
    let mut t = Table::with_players(new_id(), config, players).unwrap();
    let before = t.archive();
    let player = &before["session"]["players"]["B"];
    assert_eq!(player["budget"]["samples"], 2);
    assert_eq!(player["budget"]["max_steps"], 256);
    assert_eq!(player["strategy"], "monte_carlo");
    assert_eq!(player["version"], 4);
    for version in [1, 2, 3, 5, 6, 7, 8, 9] {
        let mut legacy = before.clone();
        legacy["session"]["players"]["B"]["version"] = json!(version);
        let old = Table::restore(new_id(), &legacy, None).unwrap();
        assert_eq!(old.archive(), legacy);
    }
    assert!(t.analysis().unwrap().get("advice_l4").is_none());
    let hint = t.advice_l4().unwrap();
    assert_eq!(hint["profile"]["level"], 4);
    assert_eq!(hint["profile"]["version"], 4);
    let estimated = t.advice_l4_with_version(Some(5)).unwrap();
    assert_eq!(estimated["profile"]["version"], 5);
    assert_eq!(estimated["search"]["opponents"]["B"]["opening_discards"], 0);
    assert_eq!(
        estimated,
        t.branch(new_id(), 0)
            .unwrap()
            .advice_l4_with_version(Some(5))
            .unwrap()
    );
    assert_eq!(hint["seat"], "A");
    assert_eq!(hint["search"]["complete_samples"], 8);
    assert_eq!(t.archive(), before);
    let mut restored = Table::restore(new_id(), &before, None).unwrap();
    for step in [
        Some(Action::DanGang {
            tile: serde_json::from_value(json!("6z")).unwrap(),
            replace: false,
        }),
        None,
    ] {
        t.advance(step.clone()).unwrap();
        restored.advance(step).unwrap();
    }
    assert_eq!(restored.archive(), t.archive());
    assert_eq!(t.branch(new_id(), 0).unwrap().advice_l4().unwrap(), hint);
    let mut bad = before;
    bad["session"]["players"]["B"]
        .as_object_mut()
        .unwrap()
        .remove("budget");
    assert!(Table::restore(new_id(), &bad, None).is_err());
}

#[test]
fn a_wind_finishes_on_the_sixteenth_rotation_and_preserves_the_scorecard() {
    for repeat in [false, true] {
        let cfg = serde_json::from_value(json!({
            "human":"A","dealer":"A","policy":"basic","seed":"6","match_mode":"one_wind",
            "rules":{"dealer_continues":repeat}
        }))
        .unwrap();
        let mut t = Table::new(new_id(), cfg).unwrap();
        let mut balance = [0i64; 4];
        let mut turns = 0;
        let mut previous = Value::Null;
        let mut hand = 0;
        loop {
            hand += 1;
            let start = t.snapshot(false).unwrap();
            let dealer = ["A", "B", "C", "D"][turns % 4];
            assert_eq!(start["position"]["dealer"], dealer);
            assert_eq!(start["position"]["previous_jin_ding"], previous);
            assert_eq!(start["session"]["balance"], json!(balance));
            assert_eq!(start["session"]["round"], hand);
            assert_eq!(start["competition"]["circle"], turns / 4 + 1);
            assert_eq!(start["competition"]["dealer_turn"], turns % 4 + 1);
            assert_eq!(start["competition"]["finished"], false);
            assert!(t.next(new_id()).is_err());
            if repeat && hand == 2 {
                let hint = t.advice_l4().unwrap();
                let wind = &hint["search"]["wind"];
                assert_eq!(wind["remaining"], 16);
                assert_eq!(wind["rank"], 1);
                for row in start["competition"]["standings"].as_array().unwrap() {
                    assert_eq!(wind["scores"][row["seat"].as_str().unwrap()], row["net"]);
                }
                assert_eq!(t.branch(new_id(), 0).unwrap().advice_l4().unwrap(), hint);
                let calibrated = t.advice_l4_with_version(Some(6)).unwrap();
                assert_eq!(
                    calibrated["search"]["opponents"]["B"]["evidence"]["previous_hands"],
                    1
                );
                assert_eq!(
                    t.branch(new_id(), 0)
                        .unwrap()
                        .advice_l4_with_version(Some(6))
                        .unwrap(),
                    calibrated
                );
                let mut saved = t.archive();
                for v in [8, 9] {
                    let updated = t.advice_l4_with_version(Some(v)).unwrap();
                    assert_eq!(
                        Table::restore(new_id(), &saved, None)
                            .unwrap()
                            .advice_l4_with_version(Some(v))
                            .unwrap(),
                        updated
                    );
                }
                let mut bad = saved.clone();
                bad["session"]["history"][0]["reading"][0][1] = json!(65);
                assert!(Table::restore(new_id(), &bad, None).is_err());
                let mut bad = saved.clone();
                bad["session"]["history"][0]["reading_v8"] =
                    json!([[65, 0], [0, 0], [0, 0], [0, 0]]);
                assert!(Table::restore(new_id(), &bad, None).is_err());
                // 只改变后续三家机器人的实际风格，不能改变当前真人视角的推测。
                let mut other = saved.clone();
                for (s, style) in [("B", "aggressive"), ("C", "defensive"), ("D", "big_hand")] {
                    let player: wuhan_mahjong::table::Player = serde_json::from_value(
                        json!({"type":"ai","level":5,"version":2,"style":style}),
                    )
                    .unwrap();
                    other["session"]["players"][s] = json!(player);
                }
                let restored = Table::restore(new_id(), &other, None).unwrap();
                let styled = t.advice_l5_with_version(Some(2)).unwrap();
                assert_eq!(styled["profile"]["version"], 2);
                assert_eq!(restored.advice_l5_with_version(Some(2)).unwrap(), styled);
                assert_eq!(
                    restored.archive()["session"]["players"]["C"]["style"],
                    "defensive"
                );
                let local = t.advice_l5_with_version(Some(3)).unwrap();
                assert_eq!(local["profile"]["version"], 3);
                assert_eq!(restored.advice_l5_with_version(Some(3)).unwrap(), local);
                assert_eq!(
                    t.branch(new_id(), 0)
                        .unwrap()
                        .advice_l5_with_version(Some(3))
                        .unwrap(),
                    local
                );
                let routes = t.advice_l5_with_version(Some(4)).unwrap();
                assert_eq!(routes["profile"]["version"], 4);
                assert_eq!(restored.advice_l5_with_version(Some(4)).unwrap(), routes);
                assert_eq!(
                    t.branch(new_id(), 0)
                        .unwrap()
                        .advice_l5_with_version(Some(4))
                        .unwrap(),
                    routes
                );
                let efficiency = t.advice_l5_with_version(Some(5)).unwrap();
                assert_eq!(efficiency["profile"]["version"], 5);
                assert_eq!(
                    restored.advice_l5_with_version(Some(5)).unwrap(),
                    efficiency
                );
                assert_eq!(
                    t.branch(new_id(), 0)
                        .unwrap()
                        .advice_l5_with_version(Some(5))
                        .unwrap(),
                    efficiency
                );
                assert!(t.advice_l5_with_version(Some(6)).is_err());
                let personal = t.advice_l5().unwrap();
                assert_eq!(personal["profile"]["level"], 5);
                assert_eq!(personal["search"]["personal"]["B"]["previous_hands"], 1);
                assert_eq!(
                    personal["search"]["personal"]["B"]["previous"],
                    saved["session"]["history"][0]["personal"][1]
                );
                assert_eq!(
                    t.branch(new_id(), 0).unwrap().advice_l5().unwrap(),
                    personal
                );
                let mut bad = saved.clone();
                bad["session"]["history"][0]["personal"][1]["chi"] = json!(5);
                assert!(Table::restore(new_id(), &bad, None).is_err());
                saved["session"]["history"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("personal");
                let pre_l5 = Table::restore(new_id(), &saved, None)
                    .unwrap()
                    .advice_l5()
                    .unwrap();
                assert_eq!(pre_l5["search"]["personal"]["B"]["previous_hands"], 0);
                assert_eq!(
                    pre_l5["search"]["opponents"]["B"]["evidence"]["previous_hands"],
                    1
                );
                // 旧档没有公开观察摘要，不能从上副赢家或输赢分倒推出对手水平。
                let round = saved["session"]["history"][0].as_object_mut().unwrap();
                round.remove("reading");
                round.remove("reading_v8");
                let legacy = Table::restore(new_id(), &saved, None).unwrap();
                let old = legacy.advice_l4_with_version(Some(6)).unwrap();
                assert_eq!(
                    old["search"]["opponents"]["B"]["evidence"]["previous_hands"],
                    0
                );
                assert_eq!(legacy.advice_l4().unwrap(), hint);
            }
            if hand == 1 {
                play_winning_hand(&mut t, "2w");
            }
            while !t.ended() {
                let v = t.snapshot(false).unwrap();
                t.advance(action(&v)).unwrap();
            }
            let end = t.snapshot(false).unwrap();
            let out = &end["outcome"];
            let keep = repeat && out["winner"] == dealer;
            assert_eq!(out["next_dealer"] == dealer, keep);
            turns += usize::from(!keep);
            previous = out["previous_jin_ding"].clone();
            assert_eq!(end["competition"]["rotations"], turns);
            assert_eq!(end["competition"]["finished"], turns == 16);
            for (i, s) in ["A", "B", "C", "D"].into_iter().enumerate() {
                let q = &out["delta"][s];
                balance[i] += q["num"].as_i64().unwrap() * (6 / q["den"].as_i64().unwrap());
                let row = end["competition"]["standings"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|r| r["seat"] == s)
                    .unwrap();
                let net = &row["net"];
                assert_eq!(
                    net["num"].as_i64().unwrap() * (6 / net["den"].as_i64().unwrap()),
                    balance[i]
                );
            }
            let saved = t.archive();
            t = Table::restore(new_id(), &saved, None).unwrap();
            let restored = t.snapshot(false).unwrap();
            assert_eq!(restored["competition"], end["competition"]);
            if turns == 16 {
                assert_eq!(t.next(new_id()).err().unwrap()["code"], "MATCH_ENDED");
                assert_eq!(hand > 16, repeat);
                let before = t.branch(new_id(), 0).unwrap().snapshot(false).unwrap();
                assert_eq!(before["competition"], start["competition"]);
                assert_eq!(before["session"], start["session"]);
                let mut corrupt = saved.clone();
                corrupt["session"]["history"][0]["dealer"] = json!("C");
                assert!(Table::restore(new_id(), &corrupt, None).is_err());
                let mut missing = saved;
                missing["session"]["history"].as_array_mut().unwrap().pop();
                assert!(Table::restore(new_id(), &missing, None).is_err());
                break;
            }
            t = t.next(new_id()).unwrap();
            let next = t.snapshot(false).unwrap();
            let recorded = &next["session"]["history"][hand - 1];
            assert_eq!(recorded["dealer"], dealer);
            assert_eq!(recorded["winner"], out["winner"]);
            assert_eq!(recorded["delta"], out["delta"]);
        }
    }
}
