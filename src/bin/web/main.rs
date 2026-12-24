//! 只在本机提供牌桌接口。所有写入都串行检查版本，落盘成功后才替换内存状态。
mod m13;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::post,
};
use rand_core::{OsRng, RngCore};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    env, fs, io,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tower_http::services::ServeDir;
use wuhan_mahjong::{
    model::{Action, Seats},
    table::{Player, Settings, Table},
};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Call {
    New {
        config: Settings,
        players: Option<Seats<Player>>,
    },
    Import {
        archive: Value,
    },
    Resume {
        id: String,
    },
    Step {
        id: String,
        rev: u64,
        action: Option<Action>,
    },
    Next {
        id: String,
        rev: u64,
    },
    Branch {
        id: String,
        at: u64,
    },
    Review {
        id: String,
        at: u64,
        #[serde(default)]
        full: bool,
    },
    Export {
        id: String,
    },
    Analyze {
        id: String,
        at: u64,
    },
    AdviceL5 {
        id: String,
        at: u64,
        version: Option<u32>,
    },
    AdviceL4 {
        id: String,
        at: u64,
        version: Option<u32>,
    },
}

type Result<T> = std::result::Result<T, Value>;
fn problem(code: &str, message: &str) -> Value {
    json!({"code":code,"message":message})
}
fn storage(e: io::Error) -> Value {
    if e.kind() == io::ErrorKind::NotFound {
        return problem("NOT_FOUND", "没有找到这副牌的本地记录");
    }
    eprintln!("牌谱读写失败 {e}");
    problem("STORAGE", "无法读写本地牌谱")
}
fn new_id() -> String {
    format!("{:016x}{:016x}", OsRng.next_u64(), OsRng.next_u64())
}

struct Store {
    dir: PathBuf,
    live: Option<Table>,
    model: Option<m13::Model>,
}
impl Store {
    fn read(&mut self, id: &str) -> Result<&Table> {
        if id.len() != 32 || !id.bytes().all(|x| x.is_ascii_hexdigit()) {
            return Err(problem("INVALID_ID", "无效的对局编号"));
        }
        if self.live.as_ref().is_none_or(|t| t.id() != id) {
            let file = fs::read(self.dir.join(format!("{id}.json"))).map_err(storage)?;
            let saved = serde_json::from_slice(&file)
                .map_err(|_| problem("INVALID_RECORD", "无法读取牌谱"))?;
            self.live = Some(Table::restore(id.into(), &saved, None)?)
        }
        Ok(self.live.as_ref().unwrap())
    }
    fn current(&mut self, id: &str, rev: u64) -> Result<&Table> {
        let table = self.read(id)?;
        if table.rev() != rev {
            return Err(problem("STALE_REV", "进度已变化，正在同步牌桌"));
        }
        Ok(table)
    }
    fn save(&mut self, t: Table) -> Result<Value> {
        if t.uses_m13a() && self.model.is_none() {
            return Err(problem("MODEL", "请用 M13-A 牌桌打开本副牌谱"));
        }
        let reply = t.snapshot(false)?;
        let file = self.dir.join(format!("{}.json", t.id()));
        let temp = file.with_extension("tmp");
        fs::write(&temp, t.archive().to_string()).map_err(storage)?;
        fs::rename(temp, file).map_err(storage)?;
        self.live = Some(t);
        Ok(reply)
    }
    fn call(&mut self, call: Call) -> Result<Value> {
        let table = match call {
            Call::New { config, .. } if self.model.is_some() => Table::m13a(new_id(), config)?,
            Call::New { config, players } => match players {
                Some(players) => Table::with_players(new_id(), config, players)?,
                None => Table::new(new_id(), config)?,
            },
            Call::Import { archive } => Table::restore(new_id(), &archive, None)?,
            Call::Resume { id } => return self.read(&id)?.snapshot(false),
            Call::Step { id, rev, action } => {
                let mut table = self.current(&id, rev)?.clone();
                table.advance_with(action, |request| {
                    let model = self
                        .model
                        .as_mut()
                        .ok_or_else(|| problem("MODEL", "请用 M13-A 牌桌打开本副牌谱"))?;
                    model.choose(request).map_err(|e| {
                        eprintln!("M13-A 推理失败 {e}");
                        problem("MODEL", "M13-A 暂不可用，进度已保留，请重启牌桌服务")
                    })
                })?;
                table
            }
            Call::Next { id, rev } => self.current(&id, rev)?.next(new_id())?,
            Call::Branch { id, at } => self.read(&id)?.branch(new_id(), at)?,
            Call::Review { id, at, full } => {
                let original = self.read(&id)?;
                if full && !original.ended() {
                    return Err(problem("FORBIDDEN", "终局后才能全知复盘"));
                }
                return original.branch(id, at)?.snapshot(full);
            }
            Call::Export { id } => {
                let table = self.read(&id)?;
                if !table.ended() {
                    return Err(problem("FORBIDDEN", "终局后可导出完整牌谱"));
                }
                return Ok(table.archive());
            }
            Call::AdviceL5 { id, at, version } => {
                let table = self.read(&id)?;
                return if at == table.rev() {
                    table.advice_l5_with_version(version)
                } else {
                    table.branch(id, at)?.advice_l5_with_version(version)
                };
            }
            Call::AdviceL4 { id, at, version } => {
                let table = self.read(&id)?;
                return if at == table.rev() {
                    table.advice_l4_with_version(version)
                } else {
                    table.branch(id, at)?.advice_l4_with_version(version)
                };
            }
            Call::Analyze { id, at } => {
                let table = self.read(&id)?;
                return if at == table.rev() {
                    table.analysis()
                } else {
                    table.branch(id, at)?.analysis()
                };
            }
        };
        self.save(table)
    }
}
type App = Arc<Mutex<Store>>;
async fn api(State(store): State<App>, Json(call): Json<Call>) -> Response {
    let result = tokio::task::spawn_blocking(move || {
        let mut service = store
            .lock()
            .map_err(|_| problem("INTERNAL", "请重新启动服务"))?;
        let mut reply = service.call(call)?;
        if service.model.is_some()
            && reply.get("position").is_some()
            && reply.get("session").is_some()
        {
            reply["m13_mode"] = json!(true);
        }
        Ok(reply)
    })
    .await
    .unwrap_or_else(|_| Err(problem("INTERNAL", "处理对局时发生错误")));
    match result {
        Ok(data) => Json(data).into_response(),
        Err(e) => {
            let status = match e["code"].as_str() {
                Some("NOT_FOUND") => StatusCode::NOT_FOUND,
                Some("FORBIDDEN") => StatusCode::FORBIDDEN,
                Some("STALE_REV") => StatusCode::CONFLICT,
                _ => StatusCode::BAD_REQUEST,
            };
            (status, Json(e)).into_response()
        }
    }
}
async fn local(req: Request, next: Next) -> Response {
    let host = req
        .headers()
        .get("host")
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default();
    if !matches!(host.split(':').next(), Some("localhost" | "127.0.0.1")) {
        return StatusCode::FORBIDDEN.into_response();
    }
    next.run(req).await
}
#[tokio::main]
async fn main() -> io::Result<()> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = env::var_os("MAHJONG_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join(".mahjong"));
    fs::create_dir_all(&dir)?;
    let model = env::var_os("MAHJONG_M13_ROOT")
        .map(|path| m13::Model::start(&PathBuf::from(path)))
        .transpose()?;
    let app = Router::new()
        .route("/api", post(api))
        .fallback_service(ServeDir::new(root.join("web/dist")))
        .layer(DefaultBodyLimit::max(4 * 1024 * 1024))
        .layer(middleware::from_fn(local))
        .with_state(Arc::new(Mutex::new(Store {
            dir,
            live: None,
            model,
        })));
    let port = env::var("MAHJONG_PORT").unwrap_or_else(|_| "8787".into());
    let listener = tokio::net::TcpListener::bind(format!("127.0.0.1:{port}")).await?;
    println!("武汉麻将  http://{}", listener.local_addr()?);
    axum::serve(listener, app).await
}
#[cfg(test)]
mod checks;
