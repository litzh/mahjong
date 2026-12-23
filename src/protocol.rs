use crate::{game::Game, model::Seat, *};
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::json;
use std::collections::HashMap;
mod advice;

// serde_json 的 Value 默认保留最后一个同名字段。协议层在所有深度拒绝重复键。
struct Unique(Value);
impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct Read;
        impl<'de> Visitor<'de> for Read {
            type Value = Unique;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("JSON")
            }
            fn visit_unit<E: de::Error>(self) -> std::result::Result<Unique, E> {
                Ok(Unique(Value::Null))
            }
            fn visit_bool<E: de::Error>(self, v: bool) -> std::result::Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> std::result::Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> std::result::Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> std::result::Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> std::result::Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_seq<A: SeqAccess<'de>>(
                self,
                mut a: A,
            ) -> std::result::Result<Unique, A::Error> {
                let mut v = vec![];
                while let Some(Unique(x)) = a.next_element()? {
                    v.push(x)
                }
                Ok(Unique(v.into()))
            }
            fn visit_map<A: MapAccess<'de>>(
                self,
                mut a: A,
            ) -> std::result::Result<Unique, A::Error> {
                let mut m = serde_json::Map::new();
                while let Some((k, Unique(v))) = a.next_entry::<String, Unique>()? {
                    if m.insert(k, v).is_some() {
                        return Err(de::Error::custom("重复键"));
                    }
                }
                Ok(Unique(Value::Object(m)))
            }
        }
        d.deserialize_any(Read)
    }
}

fn viewer(p: &Value) -> Result<Option<Seat>> {
    if p["viewer"] == "public" {
        Ok(None)
    } else {
        parse(&p["viewer"]).map(Some)
    }
}
#[derive(Default)]
pub struct Engine {
    study: bool,
    game: Option<Game>,
    cache: HashMap<String, (Value, Value)>,
}
impl Engine {
    pub fn play() -> Self {
        Self::default()
    }
    pub fn study() -> Self {
        Self {
            study: true,
            ..Default::default()
        }
    }
    pub fn line(&mut self, input: &[u8]) -> Value {
        match serde_json::from_slice::<Unique>(input) {
            Ok(Unique(q)) => self.request(q),
            Err(_) => {
                json!({"v":1,"id":null,"error":error("INVALID_JSON","需要一行有效的 JSON，不能有重复键")})
            }
        }
    }
    pub fn request(&mut self, q: Value) -> Value {
        let id = q["id"].as_str().filter(|s| !s.is_empty());
        let mut reply = json!({"v":1,"id":id});
        if let Some((old, r)) = id.and_then(|s| self.cache.get(s)) {
            if old == &q {
                return r.clone();
            }
            reply["error"] = error("ID_CONFLICT", "写请求编号已使用");
            return reply;
        }
        let result = (|| {
            fields(&q, &["v", "id", "method", "params"])?;
            if q["v"] != 1 {
                return Err(error("UNSUPPORTED_VERSION", "需要协议版本 1"));
            }
            string(&q, "id")?;
            if !q["params"].is_object() {
                return Err(invalid("params 必须是对象"));
            }
            self.call(string(&q, "method")?, &q["params"])
        })();
        match result {
            Ok(v) => reply["result"] = v,
            Err(e) => reply["error"] = e,
        }
        if let Some(id) = id
            && matches!(
                q["method"].as_str(),
                Some("game.create" | "game.act" | "game.resolve" | "replay.load")
            )
        {
            self.cache.insert(id.into(), (q, reply.clone()));
        }
        reply
    }
    fn call(&mut self, method: &str, p: &Value) -> Result<Value> {
        let denied = || error("FORBIDDEN", "当前模式不允许该操作");
        if !self.study
            && matches!(
                method,
                "replay.load"
                    | "case.list"
                    | "case.run"
                    | "research.payoffs"
                    | "research.self_play"
                    | "research.branch"
                    | "research.defense"
                    | "arena.run"
                    | "arena.decide"
                    | "ai.simulate"
            )
        {
            return Err(denied());
        }
        match method {
            "engine.info" => {
                fields(p, &[])?;
                Ok(
                    json!({"mode":if self.study{"study"}else{"play"},"protocol":1,"rulesets":[RULESET],"shuffle":[tiles::SHUFFLE],"replay_version":REPLAY_VERSION}),
                )
            }
            "game.create" | "replay.load" => {
                if self.game.is_some() {
                    return Err(error("GAME_EXISTS", "本进程已有一副牌"));
                }
                let g = if method == "game.create" {
                    Game::create(p)?
                } else {
                    Game::load(p)?
                };
                let summary = g.summary();
                self.game = Some(g);
                Ok(summary)
            }
            "ai.decide" | "ai.evaluate" | "arena.decide" => {
                advice::request(self.game.as_ref(), method, p)
            }
            "ai.simulate" => advice::simulate(self.game.as_ref(), p),
            "arena.run" => arena::run(p),
            "research.payoffs" => ai::research::payoffs(p),
            "research.self_play" => ai::research::self_play(p),
            "research.branch" => ai::research::branch(p),
            "research.defense" => ai::research::diagnose(p),
            "game.view" | "game.events" | "game.act" | "game.resolve" | "game.random_action"
            | "replay.export" => {
                let game = self
                    .game
                    .as_mut()
                    .filter(|g| p["game_id"] == g.id)
                    .ok_or_else(|| error("GAME_NOT_FOUND", "未找到该副牌"))?;
                match method {
                    "game.act" | "game.resolve" => game.write(method, p),
                    "game.view" => {
                        fields(p, &["game_id", "viewer"])?;
                        Ok(game.view(viewer(p)?))
                    }
                    "game.events" => {
                        fields(p, &["game_id", "viewer", "after_rev"])?;
                        let cursor = p["after_rev"]
                            .as_i64()
                            .filter(|&n| n >= -1 && n <= game.rev as i64)
                            .ok_or_else(|| invalid("无效游标"))?;
                        Ok(
                            json!({"game_id":game.id,"rev":game.rev,"events":game.visible_events(viewer(p)?,cursor)}),
                        )
                    }
                    "game.random_action" => {
                        fields(p, &["game_id", "seat", "expect_rev", "bot_seed"])?;
                        game.check_rev(p)?;
                        let s: Seat = parse(&p["seat"])?;
                        let list = game.legal(s);
                        let i = ai::choose(string(p, "bot_seed")?, game.rev, s, list.len())?;
                        Ok(json!({"rev":game.rev,"action":i.map(|i|&list[i])}))
                    }
                    _ => {
                        fields(p, &["game_id", "viewer"])?;
                        let r = if p["viewer"] == "full" {
                            if !self.study && !game.ended() {
                                return Err(denied());
                            }
                            game.export()
                        } else {
                            json!({"viewer":p["viewer"],"ruleset":RULESET,"rules":game.rules().saved(),"replay_version":game.replay_version(),"events":game.visible_events(viewer(p)?,-1)})
                        };
                        Ok(json!({"record":r}))
                    }
                }
            }
            "case.list" | "case.run" => cases::run(method, p),
            _ => analysis::run(method, p),
        }
    }
}
