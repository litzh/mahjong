use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Write;
use std::process::{Command, Stdio};
use wuhan_mahjong::{Engine, RULESET, tiles::Tile};

fn query(engine: &mut Engine, id: &str, method: &str, params: Value) -> Value {
    engine.request(json!({"v":1,"id":id,"method":method,"params":params}))
}
fn call(engine: &mut Engine, id: &str, method: &str, params: Value) -> Value {
    let reply = query(engine, id, method, params);
    assert!(reply.get("result").is_some(), "{id} {reply}");
    reply["result"].clone()
}
fn samples() -> Vec<(Value, Value)> {
    let mut result = vec![];
    for block in include_str!("../docs/JSON-Lines-协议.md")
        .split("```jsonl\n")
        .skip(1)
    {
        let lines: Vec<Value> = block
            .split("```")
            .next()
            .unwrap()
            .lines()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect();
        assert_eq!(lines.len() % 2, 0);
        result.extend(
            lines
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| (pair[0].clone(), pair[1].clone())),
        );
    }
    result
}
fn wall(fixed: &[(usize, &str)]) -> Value {
    let mut slots = vec!["".to_string(); 136];
    for &(i, t) in fixed {
        assert!(slots[i].is_empty());
        slots[i] = t.into()
    }
    for t in Tile::all() {
        let x = t.code();
        let n = slots.iter().filter(|k| **k == x).count();
        assert!(n <= 4);
        for _ in n..4 {
            *slots.iter_mut().find(|slot| slot.is_empty()).unwrap() = x.clone()
        }
    }
    json!({"kind":"wall","wall":slots,"dice":[2,3]})
}
fn create(setup: Value, dealer: &str) -> Value {
    json!({"game_id":"g","dealer":dealer,"ruleset":RULESET,"setup":setup})
}
fn seed(n: u64) -> Value {
    json!({"kind":"seeded","seed":n.to_string(),"shuffle":"chacha20-fy-v1"})
}
fn view(g: &mut Engine, viewer: &str) -> Value {
    call(
        g,
        "read",
        "game.view",
        json!({"game_id":"g","viewer":viewer}),
    )
}
fn act(g: &mut Engine, r: usize, seat: &str, a: Value) -> Value {
    call(
        g,
        &format!("act{r}"),
        "game.act",
        json!({"game_id":"g","expect_rev":r,"seat":seat,"action":a}),
    )
}
fn respond(g: &mut Engine, r: usize, from: &str, who: &str, a: Value) -> Value {
    let mut moves = json!({});
    for s in ["A", "B", "C", "D"] {
        if s != from {
            moves[s] = if who == s {
                a.clone()
            } else {
                json!({"type":"pass"})
            }
        }
    }
    call(
        g,
        &format!("resolve{r}"),
        "game.resolve",
        json!({"game_id":"g","expect_rev":r,"responses":moves}),
    )
}
#[test]
fn protocol_examples_are_executable() {
    let examples = samples();
    assert_eq!(examples.len(), 19);
    let mut study = Engine::study();
    let mut table = Engine::play();
    for (mut q, expected) in examples {
        if q["id"] == "g1" {
            q["params"]["setup"] = wall(&[
                (0, "4t"),
                (4, "2t"),
                (5, "3t"),
                (8, "4t"),
                (9, "4t"),
                (53, "4b"),
            ]);
        }
        let engine = if q["id"].as_str().unwrap().starts_with('g') {
            &mut table
        } else {
            &mut study
        };
        assert_eq!(engine.request(q.clone()), expected, "{q}");
        if q["id"] == "g3" {
            assert_eq!(engine.request(q.clone()), expected);
            q["params"]["responses"]["C"]["type"] = json!("pass");
            assert_eq!(engine.request(q)["error"]["code"], "ID_CONFLICT");
        }
    }
}
#[test]
fn bad_lines_are_isolated() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_wuhan-mahjong"))
        .arg("study")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    writeln!(input, "not json").unwrap();
    input
        .write_all(
            br#"{"v":1,"id":"x","method":"engine.info","params":{"k":1,"k":2}}
"#,
        )
        .unwrap();
    writeln!(input, "{}", samples()[0].0).unwrap();
    drop(input);
    let r = child.wait_with_output().unwrap();
    assert!(r.status.success());
    let lines: Vec<Value> = r
        .stdout
        .split(|v| *v == b'\n')
        .filter(|s| !s.is_empty())
        .map(|x| serde_json::from_slice(x).unwrap())
        .collect();
    assert_eq!(lines.len(), 3);
    for r in &lines[..2] {
        assert_eq!(r["error"]["code"], "INVALID_JSON")
    }
    assert_eq!(lines[2], samples()[0].1)
}
#[test]
fn built_in_cases() {
    let counts = |data: &str| {
        let mut counts = BTreeMap::<String, usize>::new();
        for line in data.lines() {
            let row: Value = serde_json::from_str(line).unwrap();
            assert!(
                row["expect"].as_object().is_some_and(|m| !m.is_empty()),
                "{line}"
            );
            *counts
                .entry(row["id"].as_str().unwrap().into())
                .or_default() += 1;
        }
        counts
    };
    let mut initial = counts(include_str!("../cases/regression.jsonl"));
    let added = counts(include_str!("../cases/scenarios.jsonl"));
    assert_eq!((initial.len(), added.len()), (128, 102));
    assert!(added.keys().all(|id| !initial.contains_key(id)));
    initial.extend(added);
    assert_eq!(initial.values().sum::<usize>(), 348);
    let shanten = counts(include_str!("../cases/shanten.jsonl"));
    assert_eq!(shanten.len(), 96);
    assert_eq!(shanten.values().sum::<usize>(), 140);
    assert!(shanten.keys().all(|id| !initial.contains_key(id)));
    initial.extend(shanten);
    let mut e = Engine::study();
    let catalog = call(&mut e, "list", "case.list", json!({}));
    let list = catalog["cases"].as_array().unwrap();
    assert_eq!(list.len(), 326);
    let ids: Vec<_> = list.iter().map(|r| &r["id"]).collect();
    let report = call(&mut e, "run", "case.run", json!({"ids":ids}));
    let results = report["cases"].as_array().unwrap();
    assert_eq!(results.len(), ids.len());
    for (item, r) in list.iter().zip(results) {
        assert_eq!(item["id"], r["id"]);
        assert_eq!(item["coverage"], "executable", "{item}");
        assert_eq!(r["status"], "passed", "{} {}", r["id"], r["diff"]);
        let n = r["actual"].as_array().map_or(1, Vec::len);
        assert_eq!(n, initial[r["id"].as_str().unwrap()], "{}", r["id"]);
        assert_eq!(r["diff"], json!([]));
    }
}
#[test]
fn scenarios_run_in_isolation_and_inline_cases_stay_read_only() {
    let mut e = Engine::study();
    call(&mut e, "start", "game.create", create(seed(42), "A"));
    let before = view(&mut e, "A");
    let r = call(
        &mut e,
        "run",
        "case.run",
        json!({"ids":["M16","K22","M16"]}),
    );
    assert_eq!(r["cases"][0], r["cases"][2]);
    assert!(r["cases"][0]["actual"].as_array().unwrap().len() >= 4);
    assert_eq!(
        r["cases"][1]["actual"][1]["checks"][0]["code"],
        "EMPTY_GANG"
    );
    for method in ["fixture.round", "fixture.group", "game.act"] {
        let bad = query(
            &mut e,
            "inline",
            "case.run",
            json!({"case":{
                "id":"M16","method":method,"params":{},"expect":{"ok":true}
            }}),
        );
        assert_eq!(bad["error"]["code"], "UNKNOWN_METHOD");
    }
    let r = call(
        &mut e,
        "diff",
        "case.run",
        json!({"case":{
            "id":"wrong","method":"rules.tiles","params":{"indicator":"4b"},"expect":{"lai":"4b"}
        }}),
    );
    assert_eq!(r["cases"][0]["status"], "failed");
    assert_eq!(
        r["cases"][0]["diff"],
        json!([{"path":"$.lai","expected":"4b","actual":"5b"}])
    );
    assert_eq!(view(&mut e, "A"), before);
}
#[test]
fn e02_discard_analysis_respects_last_replacement() {
    let mut game = Engine::study();
    let mut position = json!({
        "ruleset":RULESET, "viewer":"A", "actor":"A", "phase":"turn",
        "indicator":"4b","wall_left":14,"melds":{"A":[]},
        "hand":["3b","5z","5b","1w","2w","3w","4w","5w","6w","7t","8t","9t","8w","8w"]
    });
    let options = |g: &mut Engine, p: &Value| {
        let result = call(g, "options", "analysis.discards", json!({"position":p}));
        result["options"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|o| o["action"]["type"] == "dan_gang")
            .count()
    };
    assert_eq!(options(&mut game, &position), 3);
    position["wall_left"] = json!(13);
    assert_eq!(options(&mut game, &position), 3);
    let candidates = json!([
        {"type":"discard","tile":"1w"},
        {"type":"dan_gang","tile":"3b","replace":false},
        {"type":"dan_gang","tile":"5b","replace":false},
        {"type":"dan_gang","tile":"5z","replace":false}
    ]);
    let result = call(
        &mut game,
        "mixed",
        "analysis.discards",
        json!({"position":position,"actions":candidates}),
    );
    let actions: Vec<_> = result["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| &o["action"])
        .collect();
    assert_eq!(json!(actions), candidates);
    let bad = query(
        &mut game,
        "candidate",
        "analysis.discards",
        json!({
            "position":position,"actions":[{"type":"dan_gang","tile":"3b","replace":true}]
        }),
    );
    assert_eq!(bad["error"]["code"], "INVALID_PARAMS");

    // E02 补后只剩特殊牌，舍牌分析与行牌端都只给出不补的单张杠。
    position["melds"]["A"] =
        json!(["1z", "2z", "3z", "4z"].map(|tile| {
            json!({"type":"peng","tiles":[tile,tile,tile],"from":"B","take":tile})
        }));
    position["hand"] = json!(["3b", "5z"]);
    position["drawn"] = json!({"tile":"3b","source":"replacement"});
    let result = call(
        &mut game,
        "forced",
        "analysis.discards",
        json!({"position":position}),
    );
    let actions: Vec<_> = result["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| &o["action"])
        .collect();
    assert_eq!(
        json!(actions),
        json!([
            {"type":"dan_gang","tile":"3b","replace":false},
            {"type":"dan_gang","tile":"5z","replace":false}
        ])
    );
}
#[test]
fn partial_info_and_discard_counts() {
    let mut g = Engine::play();
    let mut p = samples()
        .into_iter()
        .find(|(q, _)| q["id"] == "a2")
        .unwrap()
        .0["params"]
        .clone();
    p["position"]["singles"]
        .as_object_mut()
        .unwrap()
        .remove("D");
    let v = call(&mut g, "q", "analysis.waits", p.clone());
    assert!(v["waits"][0]["by_source"][1]["can_hu"].is_null());
    assert_eq!(
        v["waits"][0]["by_source"][1]["missing"],
        json!(["singles.D"])
    );
    let mut position = p["position"].clone();
    position["hand"].as_array_mut().unwrap().push(json!("4t"));
    position["phase"] = json!("turn");
    let v = call(
        &mut g,
        "a",
        "analysis.discards",
        json!({"position":position,"actions":[{"type":"discard","tile":"4t"}]}),
    );
    let waits = v["options"][0]["waits"].as_array().unwrap();
    assert_eq!(
        waits.iter().find(|w| w["tile"] == "4t").unwrap()["unseen"],
        3
    );
    position["singles"]["B"] = json!(["5z", "5z"]);
    assert_eq!(
        query(&mut g, "b", "analysis.counts", json!({"position":position}))["error"]["code"],
        "POSITION_CONFLICT"
    );
}
#[test]
fn privacy_and_replay() {
    let mut g = Engine::play();
    let created = call(&mut g, "new", "game.create", create(seed(42), "A"));
    assert_eq!(created["rev"], 0);
    assert_eq!(created["phase"], "turn");
    assert_eq!(created["indicator"], "7z");
    assert_eq!(created["pi"], json!(["5z", "6z", "7z"]));
    assert_eq!(created["lai"], "1z");
    for who in ["public", "A", "B", "C", "D"] {
        let v = view(&mut g, who);
        for key in ["indicator", "pi", "lai", "phase", "actor", "wall_left"] {
            assert_eq!(v["position"][key], created[key]);
        }
        assert!(v["position"].get("pending").is_none());
        assert!(v["position"].get("drawn").is_none());
        let log = call(
            &mut g,
            "initial",
            "game.events",
            json!({"game_id":"g","viewer":who,"after_rev":-1}),
        );
        assert_eq!(log["events"].as_array().unwrap().len(), 2);
        assert_eq!(log["events"][0]["type"], "started");
        assert_eq!(
            log["events"][1],
            json!({"type":"indicator","rev":0,"indicator":"7z","pi":["5z","6z","7z"],"lai":"1z"})
        );
    }
    assert_eq!(
        query(
            &mut g,
            "export",
            "replay.export",
            json!({"game_id":"g","viewer":"full"})
        )["error"]["code"],
        "FORBIDDEN"
    );
    let public = view(&mut g, "public");
    assert!(public["position"].get("hand").is_none());
    assert!(public.get("legal_actions").is_none());
    let a = view(&mut g, "A");
    assert_eq!(a["position"]["hand"].as_array().unwrap().len(), 14);
    assert_eq!(
        view(&mut g, "B")["position"]["hand"]
            .as_array()
            .unwrap()
            .len(),
        13
    );
    act(&mut g, 0, "A", json!({"type":"discard","tile":"4w"}));
    respond(&mut g, 1, "A", "", Value::Null);
    for viewer in ["public", "A", "B"] {
        let data = call(
            &mut g,
            "events",
            "game.events",
            json!({"game_id":"g","viewer":viewer,"after_rev":-1}),
        );
        let events = data["events"].as_array().unwrap();
        assert_eq!(
            events.iter().filter(|e| e["type"] == "indicator").count(),
            1
        );
        assert_eq!(events[0].get("hand").is_some(), viewer != "public");
        assert_eq!(events.last().unwrap().get("tile").is_some(), viewer == "B");
        assert!(!data.to_string().contains("private"));
        assert!(!data.to_string().contains("seed"));
    }
    assert_eq!(view(&mut g, "B")["position"]["drawn"]["tile"], "3z")
}

fn chi_start(rob: bool) -> Engine {
    let mut fixed = vec![(0, "1w"), (53, "4b"), (135, "4t")];
    let a = [4, 5, 6, 7, 20, 21, 22, 23, 36, 37, 38, 39, 49];
    let cards = [
        "2w",
        "3w",
        "4w",
        "5w",
        "6w",
        "8w",
        "8w",
        "2t",
        "3t",
        "7t",
        "8t",
        "9t",
        if rob { "5z" } else { "3b" },
    ];
    fixed.extend(a.into_iter().zip(cards));
    if rob {
        fixed.extend([(12, "4t"), (13, "4t"), (14, "4t")])
    }
    let mut g = Engine::study();
    call(&mut g, "create", "game.create", create(wall(&fixed), "D"));
    act(&mut g, 0, "D", json!({"type":"discard","tile":"1w"}));
    respond(&mut g, 1, "D", "A", json!({"type":"chi","use":["2w","3w"]}));
    act(
        &mut g,
        2,
        "A",
        json!({"type":"dan_gang","tile":cards[12],"replace":true}),
    );
    g
}
#[test]
fn b12_real_win_and_fork() {
    let mut g = chi_start(false);
    let before = view(&mut g, "A");
    assert_eq!(before["position"]["drawn"]["tile"], "4t");
    let out = act(&mut g, 3, "A", json!({"type":"hu"}));
    assert_eq!(out["phase"], "ended");
    assert_eq!(out["outcome"]["winner"], "A");
    assert_eq!(out["outcome"]["entries"][0]["lines"][0]["fan"], 7);
    assert_eq!(out["outcome"]["source"]["type"], "gang_shang_hua");
    let mut r = call(
        &mut g,
        "r",
        "replay.export",
        json!({"game_id":"g","viewer":"full"}),
    )["record"]
        .clone();
    let mut fork = Engine::study();
    call(
        &mut fork,
        "load",
        "replay.load",
        json!({"game_id":"g","record":r,"until_rev":3}),
    );
    assert_eq!(view(&mut fork, "A"), before);
    assert_eq!(
        act(&mut fork, 3, "A", json!({"type":"discard","tile":"4t"}))["phase"],
        "claim"
    );
    assert_eq!(view(&mut g, "public")["outcome"], out["outcome"]);
    r["steps"][1]["events"][0]["type"] = json!("wrong");
    let mut damaged = Engine::study();
    let bad = query(
        &mut damaged,
        "bad",
        "replay.load",
        json!({"game_id":"g","record":r}),
    );
    assert_eq!(bad["error"]["details"]["rev"], 2);
    assert_eq!(
        call(&mut damaged, "new", "game.create", create(seed(0), "A"))["rev"],
        0
    )
}
#[test]
fn w10_rob_or_upgrade() {
    for rob in [false, true] {
        let mut g = chi_start(true);
        act(&mut g, 3, "A", json!({"type":"discard","tile":"4t"}));
        respond(&mut g, 4, "A", "C", json!({"type":"peng"}));
        let before = view(&mut g, "public");
        act(&mut g, 5, "C", json!({"type":"jia_gang","tile":"4t"}));
        let mid = view(&mut g, "public");
        assert_eq!(mid["position"]["melds"]["C"][0]["type"], "peng");
        assert_eq!(
            mid["position"]["wall_left"],
            before["position"]["wall_left"]
        );
        let out = respond(
            &mut g,
            6,
            "C",
            "A",
            json!({"type":if rob{"hu"}else{"pass"}}),
        );
        let after = view(&mut g, "public");
        let m = &after["position"]["melds"]["C"][0];
        assert_eq!(m["from"], "A");
        assert_eq!(after["position"]["open_meld_count"]["C"], 1);
        if rob {
            assert_eq!(m["type"], "peng");
            assert_eq!(out["outcome"]["winner"], "A");
            assert_eq!(out["outcome"]["delta"]["B"]["num"], 0);
            assert_eq!(after["position"]["wall_left"], 81)
        } else {
            assert_eq!(m["type"], "jia_gang");
            assert_eq!(after["position"]["wall_left"], 80)
        }
    }
}
#[test]
fn random_games_preserve_tiles_scores_and_replay() {
    for n in 0..16 {
        let mut g = Engine::study();
        let mut summary = call(&mut g, "new", "game.create", create(seed(n), "A"));
        for rev in 0..300 {
            assert_eq!(summary["rev"], rev);
            if summary["phase"] == "ended" {
                break;
            }
            let mut sample = |s: &str| {
                call(
                    &mut g,
                    "sample",
                    "game.random_action",
                    json!({"game_id":"g","expect_rev":rev,"seat":s,"bot_seed":"800"}),
                )["action"]
                    .clone()
            };
            if let Some(actor) = summary["actor"].as_str() {
                let a = sample(actor);
                summary = act(&mut g, rev, actor, a);
            } else {
                let mut responses = json!({});
                for s in ["A", "B", "C", "D"] {
                    if summary["pending"]["from"] != s {
                        responses[s] = sample(s)
                    }
                }
                summary = call(
                    &mut g,
                    &format!("resolve{rev}"),
                    "game.resolve",
                    json!({"game_id":"g","expect_rev":rev,"responses":responses}),
                );
            }
        }
        assert_eq!(summary["phase"], "ended");
        let delta = &summary["outcome"]["delta"];
        assert_eq!(
            delta
                .as_object()
                .unwrap()
                .values()
                .map(|x| x["num"].as_i64().unwrap() * 6 / x["den"].as_i64().unwrap())
                .sum::<i64>(),
            0
        );
        let end = view(&mut g, "public");
        if summary["outcome"]["kind"] == "huang_zhuang" {
            assert!([9, 10].contains(&end["position"]["wall_left"].as_u64().unwrap()))
        }
        for viewer in ["public", "A"] {
            let events = call(
                &mut g,
                "history",
                "game.events",
                json!({"game_id":"g","viewer":viewer,"after_rev":-1}),
            );
            let validation = call(
                &mut g,
                "check",
                "validate.history",
                json!({"checks":["order","claims","counts"],"events":events["events"],"position":{"ruleset":RULESET,"viewer":viewer}}),
            );
            assert_ne!(
                validation["status"], "invalid",
                "seed {n} {viewer} {validation}"
            );
        }
        let record = call(
            &mut g,
            "record",
            "replay.export",
            json!({"game_id":"g","viewer":"full"}),
        );
        let mut replay = Engine::study();
        let result = call(
            &mut replay,
            "load",
            "replay.load",
            json!({"game_id":"g","record":record["record"]}),
        );
        // 点炮或抢杠结束时，最后一次 resolve 的裁决只随该次写入返回。
        if let Some(chosen) = summary.get("chosen") {
            assert_eq!(chosen["action"]["type"], "hu");
            assert_eq!(chosen["seat"], summary["outcome"]["winner"]);
            assert_eq!(summary["rejected"], json!({}));
            summary.as_object_mut().unwrap().remove("chosen");
            summary.as_object_mut().unwrap().remove("rejected");
        }
        assert_eq!(result, summary);
        assert_eq!(view(&mut replay, "public"), end);
    }
}

#[test]
fn an_gang_is_concealed_and_does_not_open() {
    let mut g = Engine::play();
    let setup = wall(&[
        (0, "1t"),
        (4, "6w"),
        (5, "6w"),
        (6, "6w"),
        (7, "6w"),
        (53, "4b"),
    ]);
    call(&mut g, "new", "game.create", create(setup, "A"));
    act(&mut g, 0, "A", json!({"type":"discard","tile":"1t"}));
    respond(&mut g, 1, "A", "", Value::Null);
    act(&mut g, 2, "B", json!({"type":"an_gang","tile":"6w"}));
    for viewer in ["public", "A", "B"] {
        let v = view(&mut g, viewer);
        let p = &v["position"];
        assert_eq!(p["opened"]["B"], false);
        assert_eq!(p["open_meld_count"]["B"], 0);
        assert_eq!(p["melds"]["B"][0].get("tiles").is_some(), viewer == "B");
        let log = call(
            &mut g,
            "history",
            "game.events",
            json!({"game_id":"g","viewer":viewer,"after_rev":2}),
        );
        assert_eq!(
            log["events"][0]["meld"].get("tiles").is_some(),
            viewer == "B"
        );
    }
}

#[test]
fn dealer_can_conceal_a_kong_immediately_after_the_deal() {
    let mut g = Engine::play();
    let fixed = wall(&[
        (0, "6w"),
        (1, "6w"),
        (2, "6w"),
        (3, "6w"),
        (53, "4b"),
        (135, "3t"),
    ]);
    call(&mut g, "new", "game.create", create(fixed, "C"));
    act(&mut g, 0, "C", json!({"type":"an_gang","tile":"6w"}));
    let v = view(&mut g, "C");
    assert_eq!(
        v["position"]["drawn"],
        json!({"tile":"3t","source":"replacement"})
    );
    assert_eq!(v["position"]["wall_left"], 81);
    assert_eq!(v["position"]["indicator"], "4b");
    assert_eq!(v["position"]["actor"], "C");
    assert!(
        view(&mut g, "public")["position"]["melds"]["C"][0]
            .get("tiles")
            .is_none()
    );
}

#[test]
fn special_first_discard_and_seven_pi() {
    let mut g = Engine::play();
    let mut fixed = vec![
        (0, "5z"),
        (1, "3b"),
        (2, "3b"),
        (3, "3b"),
        (16, "3b"),
        (17, "4b"),
        (18, "4b"),
        (53, "4b"),
    ];
    fixed.push((19, "4b"));
    call(&mut g, "new", "game.create", create(wall(&fixed), "A"));
    let invalid = query(
        &mut g,
        "wrong",
        "game.act",
        json!({"game_id":"g","expect_rev":0,"seat":"A","action":{"type":"discard","tile":"5z"}}),
    );
    assert_eq!(invalid["error"]["code"], "ILLEGAL_ACTION");
    for (i, t) in ["5z", "3b", "3b", "3b", "3b", "4b", "4b", "4b"]
        .into_iter()
        .enumerate()
    {
        act(
            &mut g,
            i,
            "A",
            json!({"type":"dan_gang","tile":t,"replace":i<7}),
        );
    }
    let events = call(
        &mut g,
        "events",
        "game.events",
        json!({"game_id":"g","viewer":"public","after_rev":-1}),
    );
    let entries = events["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x["type"] == "settled")
        .collect::<Vec<_>>();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["entry"]["kind"], "qi_pi");
    assert_eq!(entries[0]["entry"]["delta"]["A"]["num"], 300);
    let p = &view(&mut g, "public")["position"];
    assert_eq!(p["actor"], "B");
    assert_eq!(p["wall_left"], 74);
    assert_eq!(p["opened"]["A"], false)
}

// 两家清一色听同一张四万。C 无开口却报和，不能影响 B、D 的截和。
#[test]
fn w01_w04_choose_nearest_qualified_seat() {
    let mut fixed = vec![
        (0, "2w"),
        (53, "5b"),
        (54, "1w"),
        (55, "9t"),
        (56, "1t"),
        (57, "4w"),
    ];
    fixed.extend(
        [4, 5, 6, 7, 20, 21, 22, 23, 36, 37, 38, 39, 49]
            .into_iter()
            .zip([
                "1w", "3w", "4w", "5w", "6w", "7w", "8w", "9w", "2w", "3w", "8w", "8w", "5z",
            ]),
    );
    fixed.extend(
        [12, 13, 14, 15, 28, 29, 30, 31, 44, 45, 46, 47, 51]
            .into_iter()
            .zip([
                "2w", "3w", "9w", "9w", "9w", "5w", "6w", "7w", "5w", "6w", "7w", "7w", "5z",
            ]),
    );
    let mut g = Engine::study();
    call(&mut g, "new", "game.create", create(wall(&fixed), "C"));
    for (i, from, caller, tile, pair) in [
        (0, "C", "D", "2w", ["1w", "3w"]),
        (3, "A", "B", "1w", ["2w", "3w"]),
    ] {
        act(&mut g, i, from, json!({"type":"discard","tile":tile}));
        respond(
            &mut g,
            i + 1,
            from,
            caller,
            json!({"type":"chi","use":pair}),
        );
        act(
            &mut g,
            i + 2,
            caller,
            json!({"type":"dan_gang","tile":"5z","replace":false}),
        );
    }
    for (i, from, tile) in [(6, "C", "9t"), (8, "D", "1t")] {
        act(&mut g, i, from, json!({"type":"discard","tile":tile}));
        respond(&mut g, i + 1, from, "", Value::Null);
    }
    act(&mut g, 10, "A", json!({"type":"discard","tile":"4w"}));
    for s in ["D", "B"] {
        assert!(
            view(&mut g, s)["legal_actions"]
                .as_array()
                .unwrap()
                .contains(&json!({"type":"hu"}))
        );
    }
    let r = call(
        &mut g,
        "resolve",
        "game.resolve",
        json!({"game_id":"g","expect_rev":11,
        "responses":{"D":{"type":"hu"},"C":{"type":"hu"},"B":{"type":"hu"}}}),
    );
    assert_eq!(r["rejected"]["C"]["code"], "ILLEGAL_ACTION");
    assert_eq!(r["outcome"]["winner"], "B");
    assert_eq!(r["outcome"]["entries"].as_array().unwrap().len(), 1)
}
#[test]
fn numeric_limits_and_errors() {
    let mut g = Engine::study();
    for (i, seed) in [
        "",
        "01",
        "-2",
        "115792089237316195423570985008687907853269984665640564039457584007913129639936",
    ]
    .iter()
    .enumerate()
    {
        let a = query(
            &mut g,
            &i.to_string(),
            "game.create",
            create(
                json!({"kind":"seeded","shuffle":"chacha20-fy-v1","seed":seed}),
                "A",
            ),
        );
        assert_eq!(a["error"]["code"], "INVALID_PARAMS");
    }
    let v = call(&mut g, "new", "game.create", create(seed(42), "A"));
    assert_eq!(v["rev"], 0);
    for t in ["0b", "8z", "11w", "9B", "lai", "pi", "?", "一万"] {
        let res = query(&mut g, t, "rules.tiles", json!({"indicator":t}));
        assert_eq!(res["error"]["code"], "INVALID_PARAMS");
    }
    let r = query(
        &mut g,
        "bad",
        "game.act",
        json!({"game_id":"g","seat":"A","expect_rev":0,"action":{"type":"hu","tile":"3t"}}),
    );
    assert_eq!(r["error"]["code"], "INVALID_PARAMS");
    assert_eq!(view(&mut g, "public")["rev"], 0)
}

#[test]
fn shuffle_reference_vectors() {
    // 由独立的 ChaCha20 字节流实现核对。每两个字符是一张牌。
    for (seed, dice, codes) in [
        (
            "0",
            [1, 1],
            "5t8w5w7w6b1z7w5b4t5b1t2z5w1t5b3w6z3b9t7z9b1z7z3b4w3z5z8b1b4z7t5z1b2z7z4b2z1w6w7b4w9t5z4z9b4t7b4z3b6z1z8b6z1t6t8b1b6z2t8t7z4t9w5z9w4w8w8w5t1b4b5w4b3t1w8t8t3z3b7b6t2b8t9w9t6w4w7t2z6b9b9b3z5t2w1t7w2t4t9t6w2b5b2w6w8b8w4b4z2w1w2w7b6b7w1z1w3t2t5t6b7t2b6t3w9w3t3z7t2t3w3t2b6t3w5w",
        ),
        (
            "42",
            [6, 2],
            "4z4w7b6z3w1z2z8b1w7b1b9w5z4w2t5z9b9w5b9b5w2t7b5w6w1w1w1z4z6b9t4t3w8t6b8t6t8t5z7z2w1z3z7w8b5w9t3z6b9b6z1t4t7z3z8w7z9w9t3t8b1t7t3w2t8w5b4z7t4b9w3b4t2w2b8w1t3t6w3w8t9t1b5t1t4b2t7b6w9b6z2b5b5w7t3z1z2b3b2b3t6t3b5t8b5z8w5b6z4t2w5t5t1b2z2z6t1b4b2z3b4w4b7w4w6b7w2w6t6w4z7w7z3t1w7t",
        ),
    ] {
        let (actual, wall) = wuhan_mahjong::tiles::seeded(seed).unwrap();
        assert_eq!(actual, dice);
        assert_eq!(wall.into_iter().map(Tile::code).collect::<String>(), codes);
    }
}
#[test]
fn runnable_examples() {
    for (mut e, lines) in [
        (Engine::play(), include_str!("../examples/play.jsonl")),
        (Engine::play(), include_str!("../examples/ai.jsonl")),
        (Engine::play(), include_str!("../examples/l3.jsonl")),
        (Engine::play(), include_str!("../examples/perception.jsonl")),
        (Engine::study(), include_str!("../examples/study.jsonl")),
    ] {
        for line in lines.lines() {
            let r = e.line(line.as_bytes());
            assert!(r.get("result").is_some(), "{r}")
        }
    }
}

fn record(g: &mut Engine, viewer: &str) -> Value {
    call(
        g,
        "export",
        "replay.export",
        json!({"game_id":"g","viewer":viewer}),
    )["record"]
        .take()
}

#[test]
fn w19_losing_claim_is_visible_only_in_full_record() {
    let run = |choice: Value| {
        let mut g = Engine::study();
        let fixed = [
            (0, "4t"),
            (4, "2t"),
            (5, "3t"),
            (8, "4t"),
            (9, "4t"),
            (53, "4b"),
        ];
        call(&mut g, "new", "game.create", create(wall(&fixed), "A"));
        act(&mut g, 0, "A", json!({"type":"discard","tile":"4t"}));
        let r = call(
            &mut g,
            "window",
            "game.resolve",
            json!({"game_id":"g","expect_rev":1,
            "responses":{"C":{"type":"peng"},"B":choice,"D":{"type":"pass"}}}),
        );
        assert_eq!(r["chosen"], json!({"seat":"C","action":{"type":"peng"}}));
        assert_eq!(r["rejected"], json!({}));
        g
    };
    let mut chi = run(json!({"type":"chi","use":["2t","3t"]}));
    let mut pass = run(json!({"type":"pass"}));
    for who in ["public", "A", "B", "C", "D"] {
        assert_eq!(view(&mut chi, who), view(&mut pass, who));
        assert_eq!(record(&mut chi, who), record(&mut pass, who));
        let params = json!({"game_id":"g","viewer":who,"after_rev":0});
        let log = call(&mut chi, "log", "game.events", params.clone());
        assert_eq!(log, call(&mut pass, "log", "game.events", params));
        assert!(!log.to_string().contains("responses"));
    }
    for (g, kind) in [(&mut chi, "chi"), (&mut pass, "pass")] {
        let full = record(g, "full");
        let responses = &full["steps"][1]["params"]["responses"];
        assert_eq!(responses["B"]["type"], kind);
        assert_eq!(responses["C"]["type"], "peng");
        assert_eq!(responses["D"]["type"], "pass");
    }
}

#[test]
fn guo_shui_survives_replay_but_is_private_and_clears_on_draw() {
    // D 碰一万、杠皮子后，三暗刻单钓六条。A、B 先后打六条。
    let mut fixed = vec![
        (0, "1w"),
        (53, "4b"),
        (54, "6t"),
        (55, "6t"),
        (56, "9b"),
        (57, "6t"),
        (135, "1b"),
    ];
    fixed.extend(
        [12, 13, 14, 15, 28, 29, 30, 31, 44, 45, 46, 47, 51]
            .into_iter()
            .zip([
                "1w", "1w", "2t", "2t", "2t", "7b", "7b", "7b", "9w", "9w", "9w", "6t", "3b",
            ]),
    );
    let mut g = Engine::study();
    call(&mut g, "new", "game.create", create(wall(&fixed), "A"));
    act(&mut g, 0, "A", json!({"type":"discard","tile":"1w"}));
    respond(&mut g, 1, "A", "D", json!({"type":"peng"}));
    act(
        &mut g,
        2,
        "D",
        json!({"type":"dan_gang","tile":"3b","replace":true}),
    );
    act(&mut g, 3, "D", json!({"type":"discard","tile":"1b"}));
    respond(&mut g, 4, "D", "", Value::Null);
    act(&mut g, 5, "A", json!({"type":"discard","tile":"6t"}));
    let before = view(&mut g, "D");
    assert!(
        before["legal_actions"]
            .as_array()
            .unwrap()
            .contains(&json!({"type":"hu"}))
    );
    let mut args = json!({"game_id":"g","expect_rev":6,"timed_out":["D"],
        "responses":{"B":{"type":"pass"},"C":{"type":"pass"},"D":{"type":"hu"}}});
    assert_eq!(
        query(&mut g, "bad", "game.resolve", args.clone())["error"]["code"],
        "INVALID_PARAMS"
    );
    assert_eq!(view(&mut g, "D"), before);
    args["responses"]["D"]["type"] = json!("pass");
    call(&mut g, "timeout", "game.resolve", args);
    act(&mut g, 7, "B", json!({"type":"discard","tile":"6t"}));
    let mid = view(&mut g, "D");
    assert_eq!(mid["position"]["guo_shui"], "jin_ding_only");
    assert_eq!(mid["legal_actions"], json!([{"type":"pass"}]));
    for s in ["public", "A", "B", "C"] {
        assert!(view(&mut g, s)["position"].get("guo_shui").is_none());
        let mut public = record(&mut g, s);
        assert_eq!(
            public["rules"].take(),
            json!(wuhan_mahjong::Rules::default())
        );
        let events = public.to_string();
        assert!(!events.contains("guo_shui") && !events.contains("timed_out"));
    }
    let check = call(
        &mut g,
        "check",
        "analysis.hu",
        json!({"position":mid["position"],
        "tile":"6t","source":{"type":"dian_pao","from":"B"}}),
    );
    assert_eq!(check["reasons"][0]["code"], "GUO_SHUI_JIN_DING_ONLY");
    respond(&mut g, 8, "B", "", Value::Null);
    act(&mut g, 9, "C", json!({"type":"discard","tile":"9b"}));
    respond(&mut g, 10, "C", "", Value::Null);
    assert!(view(&mut g, "D")["position"].get("guo_shui").is_none());
    assert_eq!(
        act(&mut g, 11, "D", json!({"type":"hu"}))["outcome"]["winner"],
        "D"
    );
    let full = record(&mut g, "full");
    assert_eq!(full["steps"][6]["params"]["timed_out"], json!(["D"]));
    let mut fork = Engine::study();
    call(
        &mut fork,
        "branch",
        "replay.load",
        json!({"game_id":"g","record":full,"until_rev":8}),
    );
    assert_eq!(view(&mut fork, "D"), mid);
}

#[test]
fn discard_limits_apply_to_analysis_by_source_and_respect_missing_fan() {
    let mut g = Engine::study();
    let mut p = json!({"ruleset":RULESET,"viewer":"A","indicator":"4b","phase":"waiting",
        "guo_shui":"jin_ding_only","hand":["2t","2t","2t","7b","7b","7b","9w","9w","9w","6t"],
        "melds":{"A":[{"type":"peng","tiles":["1w","1w","1w"],"take":"1w","from":"D"}],"B":[],"C":[],"D":[]},
        "singles":{"A":["5z"],"B":["5b","5b"],"C":["3b","3b","3b","4b"]}});
    let check = |g: &mut Engine, p: &Value| {
        call(g,"wait","analysis.waits",json!({"position":p,"tiles":["6t"],
            "sources":[{"type":"dian_pao","from":"B"},{"type":"zi_mo"},{"type":"qiang_gang","from":"C"}]}))["waits"][0]["by_source"].take()
    };
    let partial = check(&mut g, &p);
    assert!(partial[0]["can_hu"].is_null());
    assert_eq!(partial[0]["missing"], json!(["singles.D"]));
    p["singles"]["D"] = json!([]);
    assert_eq!(check(&mut g, &p)[0]["can_hu"], false);
    p["singles"]["D"] = json!(["5b", "5b"]);
    assert_eq!(check(&mut g, &p)[0]["can_hu"], true);
    p["guo_shui"] = json!("blocked");
    let locked = check(&mut g, &p);
    assert_eq!(locked[0]["reasons"][0]["code"], "GUO_SHUI_BLOCKED");
    assert_eq!(locked[1]["can_hu"], true);
    assert_eq!(locked[2]["can_hu"], true);
    p.as_object_mut().unwrap().remove("guo_shui");
    p["hand"][9] = json!("5b");
    p["singles"]["D"] = json!([]);
    let all = check(&mut g, &p);
    assert_eq!(all[0]["reasons"][0]["code"], "PENG_PENG_HU_SELF_DRAW_ONLY");
    assert_eq!(all[1]["can_hu"], true);
    assert_eq!(all[2]["can_hu"], true);
    p["phase"] = json!("turn");
    p["hand"].as_array_mut().unwrap().push(json!("8w"));
    let choices = call(
        &mut g,
        "discards",
        "analysis.discards",
        json!({"position":p,
        "actions":[{"type":"discard","tile":"8w"}]}),
    );
    let waits = choices["options"][0]["waits"].as_array().unwrap();
    let six = waits.iter().find(|w| w["tile"] == "6t").unwrap();
    assert_eq!(six["by_source"][0]["can_hu"], true);
    assert!(
        six["by_source"].as_array().unwrap()[1..]
            .iter()
            .all(|j| j["reasons"][0]["code"] == "PENG_PENG_HU_SELF_DRAW_ONLY")
    );
    let public = json!({"ruleset":RULESET,"viewer":"public","guo_shui":"blocked"});
    assert_eq!(
        query(
            &mut g,
            "bad",
            "validate.position",
            json!({"position":public})
        )["error"]["code"],
        "INVALID_PARAMS"
    );
}

#[test]
fn rules_are_resolved_once_and_replayed_without_fallback() {
    let mut g = Engine::study();
    let defaults = call(&mut g, "rules", "rules.defaults", json!({}))["rules"].take();
    assert_eq!(defaults.as_object().unwrap().len(), 19);
    assert_eq!(defaults["gang_shang_hua_zi_mo"], true);
    assert_eq!(defaults["hai_di_zi_mo"], true);
    assert_eq!(defaults["qiang_gang_fan"], "dian_pao");
    assert_eq!(defaults["quan_qiu_ren_da_hu"], true);
    assert!(defaults.get("quan_qiu_ren_exemption").is_none());
    let mut args = create(seed(42), "A");
    for rules in [
        json!([]),
        json!(null),
        json!({"pi_fan":2}),
        json!({"qiang_gang_fan":"off"}),
        json!({"quan_qiu_ren_exemption":"remaining"}),
        json!({"quan_qiu_ren_da_hu":1}),
        json!({"legacy_rain":true}),
        json!({"guo_shui":"yes"}),
        json!({"hai_di_zi_mo":1}),
    ] {
        args["rules"] = rules.clone();
        assert_eq!(
            query(&mut Engine::study(), "bad", "game.create", args.clone())["error"]["code"],
            "INVALID_PARAMS",
            "{rules}"
        );
        assert_eq!(
            query(
                &mut g,
                "bad",
                "analysis.counts",
                json!({"position":{"ruleset":RULESET,"viewer":"public","rules":rules}})
            )["error"]["code"],
            "INVALID_PARAMS"
        );
    }
    let mut expected = defaults.clone();
    expected["guo_shui"] = json!("same_tile");
    expected["pi_fan"] = json!(0);
    args["rules"] = json!({"guo_shui":"same_tile","pi_fan":0});
    call(&mut g, "new", "game.create", args);
    let start = view(&mut g, "A");
    assert_eq!(start["position"]["rules"], expected);
    assert_eq!(view(&mut g, "public")["position"]["rules"], expected);
    let discard = start["legal_actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["type"] == "discard")
        .unwrap();
    act(&mut g, 0, "A", discard.clone());
    let full = record(&mut g, "full");
    assert_eq!(full["replay_version"], 6);
    assert_eq!(full["initial"]["rules"], expected);
    assert_eq!(record(&mut g, "public")["rules"], expected);
    let mut loaded = Engine::study();
    call(
        &mut loaded,
        "load",
        "replay.load",
        json!({"game_id":"g","record":full}),
    );
    assert_eq!(view(&mut loaded, "A"), view(&mut g, "A"));
    assert_eq!(record(&mut loaded, "full"), full);
    let mut branch = Engine::study();
    call(
        &mut branch,
        "load",
        "replay.load",
        json!({"game_id":"g","record":full,"until_rev":0}),
    );
    assert_eq!(view(&mut branch, "A"), start);
    let mut bad = full.clone();
    bad["initial"]["rules"]
        .as_object_mut()
        .unwrap()
        .remove("guo_shui");
    for damaged in [bad, {
        let mut r = full.clone();
        r["replay_version"] = json!(1);
        r
    }] {
        assert_eq!(
            query(
                &mut Engine::study(),
                "reject",
                "replay.load",
                json!({"game_id":"g","record":damaged})
            )["error"]["code"],
            "INCOMPATIBLE_REPLAY"
        );
    }
    let mut v5 = full.clone();
    v5["replay_version"] = json!(5);
    let mut previous = Engine::study();
    call(
        &mut previous,
        "load",
        "replay.load",
        json!({"game_id":"g","record":v5}),
    );
    assert_eq!(record(&mut previous, "full"), v5);
    assert_eq!(view(&mut previous, "A")["position"]["replay_version"], 5);
    let mut v4 = full.clone();
    v4["replay_version"] = json!(4);
    v4["initial"]["rules"]
        .as_object_mut()
        .unwrap()
        .remove("quan_qiu_ren_da_hu");
    v4["initial"]["rules"]
        .as_object_mut()
        .unwrap()
        .remove("qiang_gang_fan");
    v4["initial"]["rules"]["quan_qiu_ren_exemption"] = json!("include_discard_allow_pi");
    let mut historic = Engine::study();
    call(
        &mut historic,
        "load",
        "replay.load",
        json!({"game_id":"g","record":v4}),
    );
    assert_eq!(record(&mut historic, "full"), v4);
    assert_eq!(
        view(&mut historic, "A")["position"]["rules"],
        v4["initial"]["rules"]
    );
    let mut v3 = v4.clone();
    v3["replay_version"] = json!(3);
    v3["initial"]["rules"]
        .as_object_mut()
        .unwrap()
        .remove("dealer_continues");
    let mut historic = Engine::study();
    call(
        &mut historic,
        "load",
        "replay.load",
        json!({"game_id":"g","record":v3}),
    );
    assert_eq!(record(&mut historic, "full"), v3);
    assert_eq!(
        view(&mut historic, "A")["position"]["rules"]["dealer_continues"],
        false
    );
    let mut v2 = v3.clone();
    v2["replay_version"] = json!(2);
    for key in ["lai_allow_over_four", "tui_jin_repair", "tui_jin_stop_hu"] {
        v2["initial"]["rules"].as_object_mut().unwrap().remove(key);
    }
    let mut legacy = Engine::study();
    call(
        &mut legacy,
        "load",
        "replay.load",
        json!({"game_id":"g","record":v2}),
    );
    let old = view(&mut legacy, "A");
    assert_eq!(old["position"]["rules"]["lai_allow_over_four"], true);
    assert_eq!(old["position"]["rules"]["pi_fan"], 0);
    assert_eq!(old["position"]["replay_version"], 2);
    assert_eq!(record(&mut legacy, "full"), v2);
    let mut v1 = full;
    v1["initial"].as_object_mut().unwrap().remove("rules");
    v1["replay_version"] = json!(1);
    let mut legacy = Engine::study();
    call(
        &mut legacy,
        "load",
        "replay.load",
        json!({"game_id":"g","record":v1}),
    );
    let mut legacy_defaults = defaults;
    legacy_defaults["lai_allow_over_four"] = json!(true);
    legacy_defaults
        .as_object_mut()
        .unwrap()
        .remove("quan_qiu_ren_da_hu");
    legacy_defaults
        .as_object_mut()
        .unwrap()
        .remove("qiang_gang_fan");
    legacy_defaults["quan_qiu_ren_exemption"] = json!("remaining");
    assert_eq!(view(&mut legacy, "A")["position"]["rules"], legacy_defaults);
    assert_eq!(view(&mut legacy, "A")["position"]["replay_version"], 1);
    assert_eq!(record(&mut legacy, "full"), v1);
}

#[test]
fn tile_specific_guo_shui_is_private_in_positions() {
    let mut g = Engine::study();
    let mut p = json!({"ruleset":RULESET,"viewer":"A","indicator":"4b","phase":"waiting",
        "rules":{"guo_shui":"same_tile"},"guo_shui":{"6t":"blocked"},
        "hand":["4w","5w","6w","7t","8t","9t","4t","5t","8w","8w"],
        "melds":{"A":[{"type":"chi","tiles":["1w","2w","3w"],"take":"1w","from":"D"}],"B":[],"C":[],"D":[]},
        "singles":{"A":["5b","5b"],"B":[],"C":[],"D":[]}});
    let r = call(
        &mut g,
        "tile",
        "analysis.waits",
        json!({"position":p,"tiles":["3t","6t"],"sources":[{"type":"dian_pao","from":"B"}]}),
    );
    assert_eq!(r["waits"][0]["by_source"][0]["can_hu"], true);
    assert_eq!(
        r["waits"][1]["by_source"][0]["reasons"][0]["code"],
        "GUO_SHUI_BLOCKED"
    );
    p["rules"]["guo_shui"] = json!("off");
    assert_eq!(
        query(&mut g, "bad", "analysis.counts", json!({"position":p}))["error"]["code"],
        "INVALID_PARAMS"
    );
}

#[test]
fn rain_replay_respects_the_third_supplier_and_the_discards_own_deadline() {
    // A 供 B 吃第三口，C 随后供 B 碰第四口，再打五条。限一次时已用在第四口。
    let demo: Value = serde_json::from_str(include_str!("../examples/rain-replay.json")).unwrap();
    for (version, duration, exempt) in [
        (6, "every_turn", true),
        (6, "every_turn_repair", true),
        (6, "next_turn", false),
        (6, "first_chance", false),
        (5, "every_turn", false),
    ] {
        let mut record = demo["record"].clone();
        record["replay_version"] = json!(version);
        record["initial"]["rules"]["xia_yu_duration"] = json!(duration);
        let mut game = Engine::study();
        let result = call(
            &mut game,
            "load",
            "replay.load",
            json!({"game_id":"g","record":record}),
        );
        let outcome = &result["outcome"];
        assert_eq!(outcome["winner"], "B");
        assert_eq!(outcome["source"], json!({"type":"dian_pao","from":"C"}));
        let e = &outcome["entries"][0];
        assert_eq!(e["rain_exempt"] == "C", exempt);
        assert_eq!(e["delta"]["A"]["num"], if exempt { -800 } else { -400 });
        assert_eq!(e["delta"]["B"]["num"], 800);
        assert_eq!(e["delta"]["C"]["num"], if exempt { 0 } else { -400 });
        assert_eq!(e["delta"]["D"]["num"], 0);
        // 重新导出的牌谱含逐步事件，载回时须逐条相符。
        let saved = call(
            &mut game,
            "save",
            "replay.export",
            json!({"game_id":"g","viewer":"full"}),
        );
        let loaded = call(
            &mut Engine::study(),
            "restore",
            "replay.load",
            json!({"game_id":"g","record":saved["record"]}),
        );
        assert_eq!(loaded["outcome"], *outcome);
    }
}
