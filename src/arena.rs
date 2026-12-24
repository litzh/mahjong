//! 单副或一风配对实验。只共享配置，不读写调用方当前的牌局。
mod runner;
mod series;
mod stats;
use series::Arm;

use crate::{
    ai::{self, Profile},
    model::*,
    tiles, *,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    thread,
};

#[derive(Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Records {
    None,
    #[default]
    Representative,
    All,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    #[cfg(feature = "training")]
    #[serde(skip)]
    student: Option<Student>,
    ruleset: String,
    #[serde(default, skip_serializing_if = "competition::MatchMode::free")]
    match_mode: competition::MatchMode,
    #[serde(default, deserialize_with = "Rules::read_object")]
    rules: Rules,
    candidate: Profile,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    known_levels: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    baseline_current_hand_only: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    baseline_without_personal_history: bool,
    baseline: Profile,
    opponents: [Profile; 3],
    wall_seeds: Vec<String>,
    bot_seed: String,
    #[serde(default = "rotation")]
    rotation: String,
    #[serde(default = "schedule")]
    dealer_schedule: String,
    #[serde(default)]
    previous_jin_ding: (),
    #[serde(default)]
    records: Records,
    #[serde(default)]
    timing: bool,
    #[serde(default = "one")]
    workers: usize,
}

fn rotation() -> String {
    "all_seats".into()
}
fn schedule() -> String {
    "round_robin".into()
}
fn one() -> usize {
    1
}

// 仅离线对照使用。按目标座位的下家、对家、上家传入算法档位，不传记忆配置或真实暗牌。
pub(crate) fn reference_evaluation(
    g: &game::Game,
    seat: Seat,
    profile: Profile,
    bot_seed: &str,
    wind: Option<ai::WindContext>,
    opponents: [Profile; 3],
) -> Result<ai::Evaluation> {
    profile.evaluate_inner(
        &ai::DecisionInput {
            seat,
            rev: g.rev,
            position: &g.position(Some(seat)),
            legal_actions: &g.legal(seat),
        },
        bot_seed,
        wind,
        Some(ai::Study::Known(opponents.map(|p| p.strategy))),
    )
}

impl Config {
    fn description(&self) -> Value {
        let config = json!(self);
        #[cfg(feature = "training")]
        if let Some(model) = &self.student {
            let mut config = config;
            config["candidate"] = json!({"checkpoint":model.checkpoint, "aux":model.aux});
            return config;
        }
        config
    }

    fn read(p: &Value) -> Result<Self> {
        if !p["candidate"].is_object()
            || !p["baseline"].is_object()
            || !p["opponents"]
                .as_array()
                .is_some_and(|o| o.len() == 3 && o.iter().all(Value::is_object))
        {
            return Err(invalid(
                "需要 candidate、baseline 和三名 opponents 的策略配置对象",
            ));
        }
        let cfg: Self = parse(p)?;
        if cfg.known_levels
            && (cfg.candidate.strategy != ai::Strategy::MonteCarlo || cfg.candidate.version != 5)
        {
            return Err(invalid("known_levels 仅支持 L4 v5 候选策略"));
        }
        if cfg.baseline_current_hand_only
            && (cfg.match_mode.free()
                || cfg.baseline != cfg.candidate
                || !(cfg.baseline.strategy == ai::Strategy::Personalized
                    || (cfg.baseline.version == 6
                        && cfg.baseline.strategy == ai::Strategy::MonteCarlo)))
        {
            return Err(invalid(
                "跨副历史对照须使用一风赛及两个相同的 L4 v6 或 L5 策略",
            ));
        }
        if cfg.baseline_without_personal_history
            && (cfg.match_mode.free()
                || cfg.baseline_current_hand_only
                || cfg.baseline != cfg.candidate
                || cfg.baseline.strategy != ai::Strategy::Personalized)
        {
            return Err(invalid(
                "个人打法历史对照须使用一风赛和两个相同的 L5 策略，不能同时移除全部历史",
            ));
        }
        if cfg.ruleset != RULESET || cfg.rotation != rotation() || cfg.dealer_schedule != schedule()
        {
            return Err(invalid("需要当前规则集、all_seats 轮换与 round_robin 轮庄"));
        }
        if cfg.workers == 0 || cfg.wall_seeds.is_empty() {
            return Err(invalid("workers 和牌墙种子数量必须大于零"));
        }
        tiles::validate_seed(&cfg.bot_seed)?;
        let mut seen = BTreeSet::new();
        for seed in &cfg.wall_seeds {
            tiles::validate_seed(seed)?;
            if !seen.insert(seed) {
                return Err(invalid("同一次评测中不能重复使用牌墙种子"));
            }
        }
        Ok(cfg)
    }

    fn history_control(&self) -> bool {
        self.baseline_current_hand_only || self.baseline_without_personal_history
    }

    fn identical_profiles(&self) -> bool {
        #[cfg(feature = "training")]
        if self.student.is_some() {
            return false;
        }
        !self.known_levels && !self.history_control() && self.candidate == self.baseline
    }

    // 实战与首次分歧的复算须传入同一份积分和历史。
    fn baseline_context(&self, ctx: &mut ai::WindContext) {
        if self.baseline_current_hand_only {
            ctx.form = None;
        } else if self.baseline_without_personal_history
            && let Some(f) = &mut ctx.form
        {
            f.personal = None;
        }
    }

    fn players(&self, target: Seat, profile: Profile) -> Seats<Profile> {
        let mut players = Seats::from([(target, profile)]);
        players.extend(target.others().into_iter().zip(self.opponents));
        players
    }

    // 固定 FNV-1a 指纹仅用于索引。并行度、采时和输出多少牌谱不改变实验。
    fn experiment_id(&self, versions: &Value) -> String {
        let mut config = self.description();
        for key in ["workers", "timing", "records"] {
            config.as_object_mut().unwrap().remove(key);
        }
        let text = json!([versions, config]).to_string();
        let id = text.bytes().fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
        });
        format!("arena-{id:016x}")
    }
}

#[derive(Serialize)]
struct Pair {
    target: Seat,
    candidate: Arm,
    baseline: Arm,
    delta: score::Points,
    first_difference: Option<Value>,
}

#[derive(Serialize)]
struct Group {
    wall_seed: String,
    dealer: Seat,
    pairs: Vec<Pair>,
    mean_delta: f64,
}

// 默认只保留典型牌局的一对完整记录，避免批量运行的内存随总步数增长。
#[derive(Default)]
struct Samples {
    records: BTreeMap<String, Value>,
    largest_gap: Option<i64>,
}
impl Samples {
    fn add(&mut self, mode: Records, gap: i64, records: BTreeMap<String, Value>) {
        match mode {
            Records::None => (),
            Records::All => self.records.extend(records),
            Records::Representative if self.largest_gap.is_none_or(|g| gap > g) => {
                self.records = records;
                self.largest_gap = Some(gap);
            }
            _ => (),
        }
    }
}

struct Batch {
    group: Group,
    samples: Samples,
    times: stats::Timings,
}

fn group(config: &Config, index: usize) -> Result<Batch> {
    let wall_seed = &config.wall_seeds[index];
    let dealer = SEATS[index % 4];
    let mut samples = Samples::default();
    let mut times = stats::Timings::default();
    let mut pairs = Vec::with_capacity(4);
    let mut units = 0;
    for target in SEATS {
        let (pair, records) = series::play_pair(config, index, target, &mut times)?;
        units += pair.delta.0;
        samples.add(config.records, pair.delta.0.abs(), records);
        pairs.push(pair);
    }
    let group = Group {
        wall_seed: wall_seed.clone(),
        dealer,
        pairs,
        mean_delta: units as f64 / 24.,
    };
    Ok(Batch {
        group,
        samples,
        times,
    })
}

/// 与 study 模式的 arena.run 共用。只统计完整的八场组，失败时保留现场。
pub fn run(params: &Value) -> Result<Value> {
    let cfg = Config::read(params)?;
    run_config(cfg)
}

#[cfg(feature = "training")]
pub type Predict = dyn Fn(&[u8]) -> Result<usize> + Send + Sync;

#[cfg(feature = "training")]
struct Student {
    checkpoint: String,
    aux: bool,
    predict: Box<Predict>,
}

/// 冻结模型只通过进程内回调接入单副评测。协议不能注入回调或加载文件。
#[cfg(feature = "training")]
pub fn run_student(params: &Value, predict: Box<Predict>) -> Result<Value> {
    let mut args = params.clone();
    let model = &args["candidate"];
    fields(model, &["checkpoint", "aux"])?;
    let checkpoint = string(model, "checkpoint")?.to_owned();
    let aux = parse(&model["aux"])?;
    // Config 仍验证全部轮座、规则和对手参数。候选座决策单独走回调。
    args["candidate"] = json!({"level":2});
    let mut cfg = Config::read(&args)?;
    if !cfg.match_mode.free()
        || cfg.known_levels
        || cfg.history_control()
        || cfg.rules != Rules::default()
    {
        return Err(invalid("学生评测只支持默认规则单副"));
    }
    cfg.student = Some(Student {
        checkpoint,
        aux,
        predict,
    });
    run_config(cfg)
}

fn run_config(cfg: Config) -> Result<Value> {
    let versions = json!({"arena":1,"engine":env!("CARGO_PKG_VERSION"),"bot":ai::VERSION,
        "shuffle":tiles::SHUFFLE,"replay":REPLAY_VERSION});
    let mut groups = vec![];
    let mut failures = vec![];
    let mut times = stats::Timings::default();
    let mut samples = Samples::default();
    let workers = cfg
        .workers
        .min(thread::available_parallelism().map_or(1, usize::from));
    let n = cfg.wall_seeds.len();
    // 每次只在内存中暂存一批，按输入顺序归并，确保典型谱和抽样顺序不受调度影响。
    for start in (0..n).step_by(workers) {
        let results = thread::scope(|scope| {
            let config = &cfg;
            let jobs: Vec<_> = (start + 1..(start + workers).min(n))
                .map(|i| {
                    (
                        i,
                        thread::Builder::new().spawn_scoped(scope, move || group(config, i)),
                    )
                })
                .collect();
            let mut results = vec![group(&cfg, start)];
            for (i, job) in jobs {
                results.push(match job {
                    // 本机可创建的线程不足时仍按同一配置完成这一组。
                    Err(_) => group(config, i),
                    Ok(job) => job.join().unwrap_or_else(|_| {
                        Err(json!({
                            "wall_seed":config.wall_seeds[i],"dealer":SEATS[i%4],
                            "failure":{"code":"WORKER_PANIC"}
                        }))
                    }),
                });
            }
            results
        });
        for result in results {
            match result {
                Ok(batch) => {
                    groups.push(batch.group);
                    times.merge(batch.times);
                    samples.add(
                        cfg.records,
                        batch.samples.largest_gap.unwrap_or(0),
                        batch.samples.records,
                    );
                }
                Err(failure) => failures.push(failure),
            }
        }
    }
    let mut summary = stats::summarize(&groups, &cfg.bot_seed, &failures)?;
    if !cfg.match_mode.free() {
        summary["matches"] = json!(groups.len() * 8);
        summary["paired"]["score_unit"] = json!("one_wind");
    }
    let status = match (failures.is_empty(), groups.is_empty()) {
        (true, _) => "ok",
        (false, true) => "failed",
        (false, false) => "partial",
    };
    let mut out = json!({"experiment_id":cfg.experiment_id(&versions),"versions":versions,"config":cfg.description(),
        "status":status,"summary":summary,"seeds":groups});
    out["failures"] = Value::Array(failures);
    out["records"] = Value::Object(samples.records.into_iter().collect());
    if cfg.timing {
        out["timing"] = times.report()
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_seats_and_failed_decision_preserve_the_replay_prefix() {
        let mut params = json!({
            "ruleset":RULESET,"candidate":{"level":1},"baseline":{"level":0},
            "opponents":[{"level":0},{"level":1},{"level":2}],
            "wall_seeds":["42","43"],"bot_seed":"991","records":"none"
        });
        params["opponents"][1]["perception"] = json!({"level":0});
        let mut config = Config::read(&params).unwrap();
        let players = config.players(Seat::C, config.candidate);
        assert_eq!(players[&Seat::C], config.candidate);
        assert_eq!(players[&Seat::D], config.opponents[0]);
        assert_eq!(players[&Seat::A], config.opponents[1]);
        assert_eq!(players[&Seat::B], config.opponents[2]);

        // 在入口已验证配置后模拟选牌失败。即使关闭成功留谱，也必须保留现场。
        config.bot_seed.clear();
        let Err(failed) = group(&config, 1) else {
            panic!("选牌失败的组不能用于统计")
        };
        assert_eq!(failed["wall_seed"], "43");
        assert_eq!(failed["target"], "A");
        assert_eq!(failed["arm"], "candidate");
        let f = &failed["failure"];
        assert_eq!(f["seat"], "B");
        assert_eq!(f["rev"], 0);
        let game = game::Game::load(&json!({"game_id":"failed","record":f["record"]})).unwrap();
        assert_eq!(game.rev, 0);
        assert!(!game.ended());
    }

    #[test]
    fn first_difference_includes_a_losing_claim() {
        let left = json!({"steps":[{"params":{"action":{"type":"discard","tile":"2w"},"seat":"A"}},
            {"params":{"responses":{"B":{"type":"chi","use":["1w","3w"]},"C":{"type":"peng"},"D":{"type":"pass"}}}}]});
        let mut right = left.clone();
        right["steps"][1]["params"]["responses"]["B"] = json!({"type":"pass"});
        let diff = runner::first_difference(&left, &right, Seat::B).unwrap();
        assert_eq!(diff["rev"], 1);
        assert_eq!(diff["candidate"]["type"], "chi");
        assert_eq!(diff["baseline"]["type"], "pass");
    }
}
