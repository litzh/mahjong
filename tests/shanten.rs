use serde_json::{Value, json};
use std::collections::BTreeMap;
use wuhan_mahjong::Engine;

fn analyze(method: &str, params: Value) -> Value {
    let mut reply =
        Engine::play().request(json!({"v":1,"id":"progress","method":method,"params":params}));
    assert!(reply["result"].is_object(), "{reply}");
    reply["result"].take()
}

fn numeric_cases() -> BTreeMap<String, Value> {
    include_str!("../cases/shanten.jsonl")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|v| {
            v["method"] == "analysis.shanten" && v["id"].as_str().unwrap().starts_with("XT")
        })
        .map(|row| (row["id"].as_str().unwrap().into(), row))
        .collect()
}

fn tiles(label: &str) -> Vec<String> {
    let mut result = vec![];
    for token in label.split_whitespace() {
        let mut chars = token.chars();
        match chars.next_back().unwrap() {
            suit @ ('万' | '筒' | '条') => {
                let code = match suit {
                    '万' => 'w',
                    '筒' => 'b',
                    _ => 't',
                };
                result.extend(chars.map(|n| format!("{n}{code}")));
            }
            _ => result.extend(token.chars().map(|c| {
                let rank = "东南西北中发白".chars().position(|x| x == c).unwrap() + 1;
                format!("{rank}z")
            })),
        }
    }
    result
}

#[test]
fn documented_positions_and_distances_match_fixtures() {
    let mut cases = numeric_cases();
    assert_eq!(cases.len(), 80);
    for line in include_str!("../cases/向听数用例.md")
        .lines()
        .filter(|s| s.starts_with("| XT"))
    {
        let c: Vec<_> = line.split('|').map(str::trim).collect();
        let id = c[1];
        let row = cases.remove(id).unwrap();
        let p = &row["params"]["position"];
        assert_eq!(p["indicator"], tiles(c[2])[0], "{id}");
        assert_eq!(p["hand"], json!(tiles(c[4])), "{id}");
        let groups = p["melds"]["A"].as_array().unwrap();
        let mut printed = Vec::new();
        for m in groups {
            let name = match m["type"].as_str().unwrap() {
                "chi" => "吃",
                "peng" => "碰",
                "an_gang" => "暗杠",
                "dian_gang" => "点杠",
                "jia_gang" => "加杠",
                other => panic!("{other}"),
            };
            printed.push((name, m["tiles"].clone()));
        }
        for t in p["singles"]["A"].as_array().unwrap() {
            printed.push(("单", json!([t])));
        }
        let mut expected = Vec::new();
        for token in c[3].split_whitespace().filter(|&t| t != "—") {
            let name = ["吃", "碰", "暗杠", "点杠", "加杠", "单"]
                .into_iter()
                .find(|k| token.starts_with(k))
                .unwrap();
            let mut v = tiles(token.strip_prefix(name).unwrap());
            if v.len() == 1 && name != "单" {
                v.resize(if name == "碰" { 3 } else { 4 }, v[0].clone());
            }
            expected.push((name, json!(v)));
        }
        assert_eq!(printed, expected, "{id}");
        assert_eq!(
            c[5].parse::<usize>().unwrap(),
            p["hand"].as_array().unwrap().len() + 3 * groups.len(),
            "{id}"
        );
        assert_eq!(
            row["expect"]["shanten"],
            c[6].parse::<i8>().unwrap(),
            "{id}"
        );
        assert_eq!(
            row["expect"]["special_shanten"],
            c[7].parse::<i8>().unwrap(),
            "{id}"
        );
    }
    assert!(cases.is_empty());
}

#[test]
fn sources_match_waits_and_do_not_change_distances() {
    let cases = numeric_cases();
    for id in ["XT05", "XT36", "XT61", "XT66", "XT68", "XT69"] {
        let p = &cases[id]["params"]["position"];
        let base = analyze("analysis.shanten", json!({"position":p}));
        let src = json!([{"type":"zi_mo"},{"type":"dian_pao","from":"B"},{"type":"dian_pao","from":"D"},
            {"type":"gang_shang_hua"},{"type":"qiang_gang","from":"C"},{"type":"hai_di"}]);
        let params = json!({"position":p,"sources":src});
        let result = analyze("analysis.shanten", params.clone());
        let waits = analyze("analysis.waits", params);
        for k in [
            "shanten",
            "special_shanten",
            "routes",
            "unseen_total",
            "special_unseen_total",
        ] {
            assert_eq!(result[k], base[k], "{id} {k}");
        }
        for (k, range) in [("improvements", 0..3), ("special_improvements", 3..6)] {
            for item in result[k].as_array().unwrap() {
                let wait = waits["waits"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|w| w["tile"] == item["tile"])
                    .unwrap();
                assert_eq!(item["unseen"], wait["unseen"]);
                assert_eq!(
                    item["by_source"],
                    json!(&wait["by_source"].as_array().unwrap()[range.clone()]),
                    "{id} {k}"
                );
            }
        }
    }
}

#[test]
fn improvements_only_include_compatible_followup_discards() {
    let cases = numeric_cases();
    for (id, tile) in [
        ("XT71", "2w"),
        ("XT71", "5t"),
        ("XT33", "4t"),
        ("XT80", "2t"),
    ] {
        let mut p = cases[id]["params"]["position"].clone();
        let before = analyze("analysis.shanten", json!({"position":p}));
        let item = before["improvements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["tile"] == tile)
            .unwrap();
        p["phase"] = json!("turn");
        p["actor"] = json!("A");
        p["hand"].as_array_mut().unwrap().push(json!(tile));
        let drawn = analyze("analysis.shanten", json!({"position":p}));
        assert_eq!(drawn["shanten"], item["shanten"]);
        let actions: Vec<_> = drawn["options"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|o| o["shanten"] == item["shanten"])
            .map(|o| &o["action"])
            .collect();
        assert!(!actions.is_empty());
        assert_eq!(item["discards"], json!(actions), "{id} {tile}");
        if tile == "2w" {
            assert_eq!(item["discards"], json!([{"type":"discard","tile":"8t"}]));
        }
    }
}

#[test]
fn discard_keeps_known_copies_and_moves_special_tiles_to_singles() {
    let cases = numeric_cases();
    let mut p = cases["XT14"]["params"]["position"].clone();
    p["wall_left"] = json!(13);
    let drawn = analyze("analysis.shanten", json!({"position":p}));
    let options = drawn["options"].as_array().unwrap();
    let red = options
        .iter()
        .find(|o| o["action"]["tile"] == "5z")
        .unwrap();
    assert_eq!(
        red["action"],
        json!({"type":"dan_gang","tile":"5z","replace":false})
    );
    let mut waiting = cases["XT01"]["params"]["position"].clone();
    waiting["singles"]["A"] = json!(["5z"]);
    let after = analyze("analysis.shanten", json!({"position":waiting}));
    for (k, v) in after.as_object().unwrap() {
        assert_eq!(&red[k], v, "{k}");
    }
    let two = options
        .iter()
        .find(|o| o["action"]["tile"] == "2t")
        .unwrap();
    let redraw = two["improvements"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["tile"] == "2t")
        .unwrap();
    assert_eq!(redraw["unseen"], 3);
    assert_eq!(
        redraw["discards"],
        json!([{"type":"dan_gang","tile":"5z","replace":false}])
    );
    p["phase"] = json!("hai_di");
    let sea = analyze("analysis.shanten", json!({"position":p}));
    assert_eq!(sea["shanten"], 0);
    assert!(sea.get("options").is_none());
}
