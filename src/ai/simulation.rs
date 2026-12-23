//! 同一个样本的各候选共享起点和选牌随机流。排序只取所有候选共同完成的样本。
mod behavior;
pub(in crate::ai) mod defense;
mod estimate;
pub(in crate::ai) mod opponents;
pub(crate) mod personal;
mod placement;
pub(crate) mod policy;
mod stability;
pub(crate) mod strength;

use super::{
    Profile, Strategy,
    perception::{self, Perception},
    sampling::{Sampler, Sampling},
};
use crate::{Result, Value, error, game::Game, invalid, model::*, score::Outcome, tiles};
use serde::{Deserialize, Serialize};
use serde_json::json;

const PLAY_STREAM: u64 = 0x504c_4159_0000_0000;
const MAX_WORK: usize = 32_768;
// 模拟模型只能在假设局面中行动，不作为正式策略等级，也不能再次启动 L4 或 L5。
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Model {
    Shape,
    Adaptive,
    // 内战中的搜索叶节点，不能通过 ai.simulate 注入。
    #[serde(skip)]
    Wuhan,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Player {
    Policy(Profile),
    Modeled {
        model: Model,
        #[serde(
            default,
            deserialize_with = "perception::read",
            skip_serializing_if = "Perception::is_full"
        )]
        perception: Perception,
    },
}

impl Player {
    fn for_search(version: u32, perception: Perception) -> Self {
        if version == 1 {
            Self::Policy(Profile {
                perception,
                ..Profile::new(Strategy::Basic)
            })
        } else {
            Self::Modeled {
                model: Model::Adaptive,
                perception,
            }
        }
    }

    fn choose(
        self,
        game: &Game,
        seat: Seat,
        seed: &str,
        personal: Option<personal::Weights>,
        self_style: Option<super::Style>,
    ) -> Result<Action> {
        let (model, perception) = match self {
            Self::Policy(p) if personal.is_some() && p.strategy == Strategy::Basic => {
                (None, p.perception)
            }
            Self::Modeled { model, perception } => (Some(model), perception),
            Self::Policy(profile) => {
                return game
                    .evaluate(seat, profile, seed, None)?
                    .select(seed)?
                    .ok_or_else(|| error("NO_ACTION", "模拟玩家无可选动作"));
            }
        };
        let actions = game.legal(seat);
        if let [only] = actions.as_slice() {
            return Ok(only.clone());
        }
        behavior::choose(
            &super::DecisionInput {
                position: &game.position(Some(seat)),
                seat,
                rev: game.rev,
                legal_actions: &actions,
            },
            perception,
            seed,
            model,
            personal,
            self_style,
        )
    }
}

// 牌理研究的响应与短名单外候选复核复用相同的武汉续局。只接收采样生成的对局。
pub(in crate::ai) fn peer_response(game: &Game, seat: Seat, seed: &str) -> Result<Action> {
    peer().choose(game, seat, seed, None, None)
}

fn peer() -> Player {
    Player::Modeled {
        model: Model::Wuhan,
        perception: Perception::FULL,
    }
}

pub(in crate::ai) fn peer_net(
    game: Game,
    seat: Seat,
    action: &Action,
    seed: &str,
    limit: usize,
) -> Result<Option<i64>> {
    let players = per_seat(|_| peer());
    let trial = Trial {
        self_style: None,
        seat,
        players: &players,
        personal: None,
        max_steps: limit,
        bot_seed: seed.to_owned(),
    };
    Ok(trial
        .branch(game, Some(action))?
        .outcome
        .map(|o| o.target.net.0))
}

fn basic() -> Player {
    Player::Policy(Profile::new(Strategy::Basic))
}
fn opponents() -> [Player; 3] {
    [basic(); 3]
}
fn one() -> usize {
    1
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    sample_seed: String,
    #[serde(default, skip_serializing_if = "Sampling::uniform")]
    sampling: Sampling,
    #[serde(default)]
    sample_offset: u32,
    samples: usize,
    #[serde(default = "one")]
    max_steps: usize,
    #[serde(default = "basic")]
    profile: Player,
    #[serde(default = "opponents")]
    opponents: [Player; 3],
    #[serde(skip)]
    self_style: Option<super::Style>,
    #[serde(skip)]
    mix: Option<[opponents::Mix; 3]>,
    #[serde(skip)]
    personal: Option<Seats<personal::Weights>>,
    #[serde(skip)]
    lineups: Vec<[Player; 3]>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    summary_only: bool,
}

impl Config {
    fn validate(&self) -> Result<()> {
        tiles::validate_seed(&self.sample_seed)?;
        if std::iter::once(&self.profile)
            .chain(&self.opponents)
            .any(|p| matches!(p, Player::Policy(profile) if profile.strategy.searches()))
        {
            return Err(invalid("模拟续局只支持 L0 至 L3，不能嵌套 L4 或 L5 搜索"));
        }
        if !(1..=256).contains(&self.samples) || !(1..=256).contains(&self.max_steps) {
            return Err(invalid("samples 和 max_steps 均须为 1 至 256"));
        }
        if self
            .sample_offset
            .checked_add(self.samples as u32 - 1)
            .is_none()
        {
            return Err(invalid("样本序号超出范围"));
        }
        Ok(())
    }
}

// 只保留终局收付。截断时不能将当前的途中收入误作最终净分。
#[derive(Serialize)]
struct Branch {
    steps: u64,
    phase: Phase,
    wall_left: usize,
    won_claim: Option<bool>,
    outcome: Option<Outcome>,
    #[serde(skip)]
    repeat: Option<FollowUp>,
}

impl Branch {
    fn net(&self) -> i64 {
        let r = &self.outcome.as_ref().expect("仅比较完整样本").target;
        r.net.0 + self.repeat.map_or(0, |p| p.delta[r.seat.index()])
    }
}

// 保留四家净分，比较连庄后的相对名次。下一副又连庄时，当前庄次仍未结束。
#[derive(Clone, Copy)]
struct FollowUp {
    delta: [i64; 4],
    continues: bool,
}

#[derive(Serialize)]
struct Sample {
    index: u32,
    complete: bool,
    branches: Vec<Branch>,
}

impl Sample {
    fn new(index: u32, branches: Vec<Branch>) -> Self {
        let complete = branches.iter().all(|b| b.outcome.is_some());
        Self {
            index,
            complete,
            branches,
        }
    }
}

struct Trial<'a> {
    self_style: Option<super::Style>,
    seat: Seat,
    players: &'a Seats<Player>,
    personal: Option<&'a Seats<personal::Weights>>,
    max_steps: usize,
    bot_seed: String,
}

impl Trial<'_> {
    fn branch(&self, mut game: Game, action: Option<&Action>) -> Result<Branch> {
        let mut won_claim = None;
        for step in 0..self.max_steps {
            let result = game.step_with(|g, s, _| {
                if step == 0
                    && s == self.seat
                    && let Some(action) = action
                {
                    return Ok(action.clone());
                }
                // 只向该模拟玩家交付自己的视角。其余两家的响应不因提交顺序而变化。
                self.players[&s].choose(
                    g,
                    s,
                    &self.bot_seed,
                    self.personal.and_then(|h| h.get(&s)).copied(),
                    self.self_style.filter(|_| s == self.seat),
                )
            })?;
            if result["rejected"]
                .as_object()
                .is_some_and(|r| !r.is_empty())
            {
                return Err(error("REJECTED_RESPONSE", "模拟响应未通过引擎校验"));
            }
            if step == 0
                && result.get("chosen").is_some()
                && action.is_some_and(|a| *a != Action::Pass)
            {
                won_claim = Some(result["chosen"]["seat"] == self.seat.name());
            }
            if game.ended() || step + 1 == self.max_steps {
                return Ok(Branch {
                    steps: game.rev,
                    repeat: None,
                    phase: crate::parse(&result["phase"])?,
                    wall_left: game.remaining(),
                    won_claim,
                    outcome: game
                        .ended()
                        .then(|| Outcome::read(&result["outcome"], self.seat))
                        .transpose()?,
                });
            }
        }
        unreachable!("步数预算至少为一")
    }
}

/// 输入仅有一个座位可见的状态。不能接受真实 Game，即使是在 study 模式。
pub(crate) fn run(view: Position, actions: Option<Vec<Action>>, config: Config) -> Result<Value> {
    config.validate()?;
    let seat = view.seat().ok_or_else(|| invalid("模拟需要本人座位视角"))?;
    let sampler = match Sampler::study(view, config.sampling) {
        Err(e) if e["code"] == "INCOMPLETE_POSITION" => {
            let mut report =
                json!({"status":"unknown","seat":seat,"missing":e["missing"],"estimate":null});
            if !config.summary_only {
                report["trials"] = json!([]);
            }
            return Ok(report);
        }
        other => other?,
    };
    let first = sampler.draw(&config.sample_seed, config.sample_offset)?;
    let legal = first.legal(seat);
    let actions = match actions {
        Some(actions) => {
            if actions.is_empty() || actions.iter().any(|a| !legal.contains(a)) {
                return Err(invalid("模拟候选须为当前局面的合法动作"));
            }
            actions
        }
        None => legal.clone(),
    };
    if actions.is_empty() || actions.len() * config.samples * config.max_steps > MAX_WORK {
        return Err(invalid(
            "须有可用动作，候选数 × 样本数 × 步数不得超过 32768",
        ));
    }
    let mut initial = Some(first);
    let (trials, failures) = play(&config, seat, &actions, |index| {
        initial
            .take()
            .map_or_else(|| sampler.draw(&config.sample_seed, index), Ok)
    });
    let status = if failures.is_empty() {
        "ok"
    } else if trials.is_empty() {
        "failed"
    } else {
        "partial"
    };
    let estimate = estimate::summarize(&actions, &legal, &trials, failures.len(), &config)?;
    let complete = estimate.as_ref().map_or(0, |e| e.samples);
    let mut report = json!({
        "status":status, "seat":seat, "version":1, "config":config, "actions":actions,
        "assumptions":{"allocation":"uniform_without_replacement","concealed_kongs":"uniform_complete_quads",
            "other_private_history":"empty","scoring":"from_decision"},
        "valid_samples":trials.len(), "complete_samples":complete, "failures":failures, "estimate":estimate,
    });
    if let Some(signals) = sampler.signals() {
        report["assumptions"]["allocation"] = json!("inferred_without_replacement");
        report["assumptions"]["inference"] = json!(signals);
    }
    if !config.summary_only {
        report["trials"] = json!(trials);
    }
    Ok(report)
}

// 每个样本使用同一副新生成的牌墙，不派生自实战种子。连庄时只多看一副，
// 同一组中相同上副金顶状态共享结果。实际序列即使再连庄，也不递归向后搜索。
fn repeat_deals(
    trials: &mut [Sample],
    config: &Config,
    seat: Seat,
    dealer: Seat,
    rules: crate::Rules,
) -> Result<(usize, bool)> {
    const WALL: u64 = 0x5749_4e44_0000_0000;
    const BOT: u64 = 0x5245_504c_0000_0000;
    let steps = trials
        .iter()
        .flat_map(|t| &t.branches)
        .map(|b| b.steps as usize)
        .sum::<usize>();
    let mut remaining = MAX_WORK.saturating_sub(steps);
    let mut count = 0;
    for sample in trials {
        let players = config.players(seat, sample.index)?;
        let mut cache = [None; 2];
        for branch in &mut sample.branches {
            let Some(win) = branch.outcome.as_ref().filter(|o| o.winner == Some(dealer)) else {
                continue;
            };
            let gold = win.target.jin_ding;
            let cached = &mut cache[usize::from(gold)];
            if cached.is_none() {
                if remaining == 0 {
                    return Ok((count, false));
                }
                let index = u64::from(sample.index);
                let seed = tiles::derive_seed(&config.sample_seed, WALL | index)?;
                let game = Game::create_with_rules(
                    &json!({
                        "game_id":"repeat","dealer":dealer,
                        "previous_jin_ding":gold.then_some(dealer),
                        "setup":{"kind":"seeded","shuffle":tiles::SHUFFLE,"seed":seed}
                    }),
                    rules,
                )?;
                let trial = Trial {
                    seat,
                    players: &players,
                    personal: config.personal.as_ref(),
                    self_style: config.self_style,
                    max_steps: remaining.min(config.max_steps),
                    bot_seed: tiles::derive_seed(&config.sample_seed, BOT | index)?,
                };
                let next = trial.branch(game, None)?;
                count += 1;
                let Some(end) = next.outcome else {
                    return Ok((count, false));
                };
                remaining -= next.steps as usize;
                *cached = Some(FollowUp {
                    delta: SEATS.map(|s| end.delta[&s].0),
                    continues: end.winner == Some(dealer),
                });
            }
            branch.repeat = *cached;
        }
    }
    Ok((count, true))
}

fn play(
    config: &Config,
    seat: Seat,
    actions: &[Action],
    draw: impl FnMut(u32) -> Result<Game>,
) -> (Vec<Sample>, Vec<Value>) {
    play_range(config, seat, actions, 0..config.samples, draw)
}

fn play_range(
    config: &Config,
    seat: Seat,
    actions: &[Action],
    range: std::ops::Range<usize>,
    mut draw: impl FnMut(u32) -> Result<Game>,
) -> (Vec<Sample>, Vec<Value>) {
    let mut trials = Vec::with_capacity(range.len());
    let mut failures = vec![];
    for i in range {
        let index = config.sample_offset + i as u32;
        let sample = draw(index);
        let branches = sample.and_then(|root| {
            let players = config.players(seat, index)?;
            let trial = Trial {
                seat,
                players: &players,
                personal: config.personal.as_ref(),
                self_style: config.self_style,
                max_steps: config.max_steps,
                bot_seed: tiles::derive_seed(&config.sample_seed, PLAY_STREAM | u64::from(index))?,
            };
            actions
                .iter()
                .map(|action| trial.branch(root.clone(), Some(action)))
                .collect::<Result<Vec<_>>>()
        });
        match branches {
            Ok(branches) => trials.push(Sample::new(index, branches)),
            // 一条分支失败则丢弃整组。不得把失败样本当作 0 分或泄漏模拟手牌。
            Err(e) => failures.push(json!({"index":index,"code":e["code"]})),
        }
    }
    (trials, failures)
}
