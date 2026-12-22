use crate::*;
use std::{collections::BTreeMap, sync::OnceLock};
mod shanten_checks;

#[derive(Default)]
struct Case {
    title: String,
    tests: Vec<Value>,
}
fn catalog() -> &'static BTreeMap<String, Case> {
    static CASES: OnceLock<BTreeMap<String, Case>> = OnceLock::new();
    CASES.get_or_init(|| {
        let mut cases = BTreeMap::new();
        for line in include_str!("../docs/武汉麻将口口番-规则用例.md").lines() {
            let cells: Vec<_> = line.split('|').map(str::trim).collect();
            if cells.len() < 6
                || cells[1].len() != 3
                || !cells[1].as_bytes()[0].is_ascii_uppercase()
                || !cells[1].as_bytes()[1..].iter().all(u8::is_ascii_digit)
            {
                continue;
            }
            cases.insert(
                cells[1].to_owned(),
                Case {
                    title: format!("{} · {}", cells[3], cells[4]),
                    tests: vec![],
                },
            );
        }
        for line in include_str!("../cases/向听数用例.md").lines() {
            let cells: Vec<_> = line.split('|').map(str::trim).collect();
            let Some(&id) = cells.get(1) else { continue };
            if !matches!(
                id.as_bytes(),
                [b'X', b'T' | b'V' | b'P', b'0'..=b'9', b'0'..=b'9']
            ) {
                continue;
            }
            let title = if id.starts_with("XT") {
                format!("{} · {}", cells[4], cells[8])
            } else {
                cells[2].into()
            };
            cases.insert(
                id.into(),
                Case {
                    title,
                    tests: vec![],
                },
            );
        }
        for line in concat!(
            include_str!("../cases/regression.jsonl"),
            "\n",
            include_str!("../cases/scenarios.jsonl"),
            "\n",
            include_str!("../cases/shanten.jsonl")
        )
        .lines()
        .filter(|s| !s.is_empty())
        {
            let row: Value = serde_json::from_str(line).expect("内置用例必须是 JSON");
            cases
                .get_mut(row["id"].as_str().unwrap())
                .expect("用例必须有原文编号")
                .tests
                .push(row)
        }
        cases
    })
}
fn diff(exp: &Value, actual: &Value, path: &str, errors: &mut Vec<Value>) {
    if let Some(obj) = exp.as_object()
        && actual.is_object()
    {
        for (k, v) in obj {
            let child = format!("{path}.{k}");
            if let Some(x) = actual.get(k) {
                diff(v, x, &child, errors)
            } else {
                errors.push(json!({"path":child,"expected":v,"actual":null,"missing":true}))
            }
        }
    } else if let (Some(xs), Some(ys)) = (exp.as_array(), actual.as_array())
        && xs.len() == ys.len()
    {
        for (i, (x, y)) in xs.iter().zip(ys).enumerate() {
            diff(x, y, &format!("{path}[{i}]"), errors)
        }
    } else if exp != actual {
        errors.push(json!({"path":path,"expected":exp,"actual":actual}))
    }
}
fn evaluate(id: &str, tests: &[Value], builtin: bool) -> Result<Value> {
    let mut errors = vec![];
    let mut actual = vec![];
    for (i, t) in tests.iter().enumerate() {
        fields(t, &["id", "method", "params", "expect"])?;
        if t.get("expect").is_none() {
            return Err(invalid("缺少 expect"));
        }
        let method = string(t, "method")?;
        // 只有随二进制编译的局面可以访问完整牌墙。内联输入只允许只读分析。
        let result = match (builtin, method) {
            (true, "fixture.round") => game::scenario::run(&t["params"]),
            (true, "fixture.group") => shape::group(&t["params"]),
            (true, "fixture.shanten_checks") => shanten_checks::run(),
            _ => analysis::run(method, &t["params"]),
        };
        let path = if tests.len() == 1 {
            "$".to_string()
        } else {
            format!("$[{i}]")
        };
        match result {
            Ok(out) => {
                diff(&t["expect"], &out, &path, &mut errors);
                actual.push(out);
            }
            Err(e) if builtin => {
                let out = json!({"fixture_error":e});
                if t["expect"].get("fixture_error").is_some() {
                    diff(&t["expect"], &out, &path, &mut errors);
                } else {
                    errors.push(json!({"path":path,"expected":t["expect"],"actual":out}));
                }
                actual.push(out);
            }
            Err(e) => return Err(e),
        }
    }
    let status = if tests.is_empty() {
        "uncovered"
    } else if errors.is_empty() {
        "passed"
    } else {
        "failed"
    };
    let value = match actual.len() {
        0 => Value::Null,
        1 => actual.pop().unwrap(),
        _ => Value::Array(actual),
    };
    Ok(json!({"id":id,"status":status,"actual":value,"diff":errors}))
}
pub fn run(method: &str, p: &Value) -> Result<Value> {
    let mut output = vec![];
    if method == "case.list" {
        fields(p, &["prefix"])?;
        let prefix = if p.get("prefix").is_some() {
            string(p, "prefix")?
        } else {
            ""
        };
        for (id, c) in catalog() {
            if id.starts_with(prefix) {
                output.push(json!({"id":id,"title":c.title,"coverage":if c.tests.is_empty(){"uncovered"}else{"executable"}}))
            }
        }
    } else if let Some(x) = p.get("case") {
        fields(p, &["case"])?;
        output.push(evaluate(string(x, "id")?, std::slice::from_ref(x), false)?)
    } else {
        fields(p, &["ids"])?;
        let ids: Vec<String> = parse(&p["ids"])?;
        for id in ids {
            let c = catalog().get(&id).ok_or_else(|| invalid("未知用例编号"))?;
            output.push(evaluate(&id, &c.tests, true)?)
        }
    }
    Ok(json!({"cases":output}))
}
