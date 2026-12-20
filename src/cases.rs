use crate::*;
use std::{collections::BTreeMap, sync::OnceLock};

#[derive(Default)]
struct Case {
    title: String,
    tests: Vec<Value>,
}
fn catalog() -> &'static BTreeMap<String, Case> {
    static CASES: OnceLock<BTreeMap<String, Case>> = OnceLock::new();
    CASES.get_or_init(|| {
        let mut cases = BTreeMap::new();
        for line in include_str!("../武汉麻将口口番-规则用例.md").lines() {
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
        for line in include_str!("../cases/regression.jsonl")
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
fn evaluate(id: &str, tests: &[Value]) -> Result<Value> {
    let mut errors = vec![];
    let mut actual = vec![];
    for (i, t) in tests.iter().enumerate() {
        fields(t, &["id", "method", "params", "expect"])?;
        if t.get("expect").is_none() {
            return Err(invalid("缺少 expect"));
        }
        let out = analysis::run(string(t, "method")?, &t["params"])?;
        let path = if tests.len() == 1 {
            "$".to_string()
        } else {
            format!("$[{i}]")
        };
        diff(&t["expect"], &out, &path, &mut errors);
        actual.push(out);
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
        output.push(evaluate(string(x, "id")?, std::slice::from_ref(x))?)
    } else {
        fields(p, &["ids"])?;
        let ids: Vec<String> = parse(&p["ids"])?;
        for id in ids {
            let c = catalog().get(&id).ok_or_else(|| invalid("未知用例编号"))?;
            output.push(evaluate(&id, &c.tests)?)
        }
    }
    Ok(json!({"cases":output}))
}
