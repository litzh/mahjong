//! 武汉麻将口口番。协议入口为 Engine，规则计算与 stdio 无关。
pub mod ai;
mod analysis;
pub mod arena;
mod cases;
mod competition;
mod game;
pub mod model;
mod protocol;
pub mod rules;
pub use rules::Rules;
mod score;
mod shanten;
mod shape;
mod stats;
#[cfg(feature = "web")]
pub mod table;
pub mod tiles;
#[cfg(feature = "training")]
pub mod training;
mod validation;
pub use protocol::Engine;
pub use serde_json::Value;

use serde::de::DeserializeOwned;
use serde_json::json;

pub const REPLAY_VERSION: u8 = 6;
pub const RULESET: &str = "wuhan-2025-v0.4";
type Result<T> = std::result::Result<T, Value>;

fn error(code: &str, msg: &str) -> Value {
    json!({"code":code,"message":msg})
}
fn invalid(msg: &str) -> Value {
    error("INVALID_PARAMS", msg)
}
fn parse<T: DeserializeOwned>(value: &Value) -> Result<T> {
    serde_json::from_value(value.clone()).map_err(|e| invalid(&format!("参数不正确，{e}")))
}
fn fields(value: &Value, allowed: &[&str]) -> Result<()> {
    let obj = value.as_object().ok_or_else(|| invalid("需要对象"))?;
    if let Some(k) = obj.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(invalid(&format!("未定义的字段 {k}")));
    }
    Ok(())
}
fn string<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid(&format!("{key} 需要非空字符串")))
}
