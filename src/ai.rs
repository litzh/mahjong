//! 只在本人视角上评价动作。抽取动作使用独立随机流，不推进真实对局。
mod basic;
mod heuristic;
pub mod perception;
pub(crate) mod research;
pub(crate) mod sampling;
pub(crate) mod simulation;
pub(crate) mod wuhan;
pub use crate::competition::WindContext;
#[cfg(feature = "web")]
pub(crate) use heuristic::overview;
pub use heuristic::{Facts, Term};
use perception::{Memory, Observation, Perception};
pub use sampling::Signal;
pub use simulation::policy::{Budget, Estimate, Search};

use crate::{Result, invalid, model::*, tiles};
use serde::{Deserialize, Serialize};

#[cfg(feature = "web")]
pub(crate) use basic::duties;

pub const VERSION: u32 = 1;

// 研究对照只能从内部指定，不进入普通策略配置和存档。
#[derive(Clone, Copy)]
pub(crate) enum Study {
    Known([Strategy; 3]),
    Peers,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Strategy {
    Uniform,
    Basic,
    Heuristic,
    Intermediate,
    MonteCarlo,
    Personalized,
}

impl Strategy {
    pub(crate) fn searches(self) -> bool {
        matches!(self, Self::MonteCarlo | Self::Personalized)
    }

    fn latest_version(self) -> u32 {
        match self {
            Self::MonteCarlo => 9,
            Self::Personalized => 5,
            _ => 1,
        }
    }

    // 分家模拟在强手桌的收益仍待验证，未显式选用时保留既有策略。
    fn default_version(self) -> u32 {
        match self {
            Self::MonteCarlo => 4,
            Self::Personalized => 1,
            _ => self.latest_version(),
        }
    }

    // Web 的整桌预设和 Rust 枚举区分难度。协议中的 strategy 表示算法族。
    fn algorithm(self) -> Self {
        match self {
            Self::Intermediate => Self::Heuristic,
            other => other,
        }
    }
}

/// L3 及以上的手牌评价风格。与对手模型推测出的打法分开存储。
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    #[default]
    Balanced,
    Aggressive,
    Defensive,
    BigHand,
}

impl Style {
    fn supports(self, strategy: Strategy) -> bool {
        self == Self::Balanced || strategy == Strategy::Intermediate || strategy.searches()
    }
}

/// 策略和记忆相互独立，原有配置默认完整感知。
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(try_from = "Preset", into = "Preset")]
pub struct Profile {
    pub strategy: Strategy,
    pub style: Style,
    pub version: u32,
    pub perception: Perception,
    pub budget: Budget,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Preset {
    level: u8,
    #[serde(
        default,
        deserialize_with = "simulation::policy::read_budget",
        skip_serializing_if = "Option::is_none"
    )]
    budget: Option<Budget>,
    #[serde(default, deserialize_with = "provided")]
    strategy: Option<Strategy>,
    #[serde(default)]
    style: Style,
    #[serde(default, deserialize_with = "provided")]
    version: Option<u32>,
    #[serde(
        default,
        deserialize_with = "perception::read",
        skip_serializing_if = "Perception::is_full"
    )]
    perception: Perception,
}
fn provided<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> std::result::Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}
impl TryFrom<Preset> for Profile {
    type Error = &'static str;
    fn try_from(p: Preset) -> std::result::Result<Self, Self::Error> {
        let strategy = match p.level {
            0 => Strategy::Uniform,
            1 => Strategy::Basic,
            2 => Strategy::Heuristic,
            3 => Strategy::Intermediate,
            4 => Strategy::MonteCarlo,
            5 => Strategy::Personalized,
            _ => return Err("仅支持 L0 至 L5"),
        };
        if let Some(budget) = p.budget {
            if !strategy.searches() {
                return Err("仅 L4 和 L5 支持模拟预算");
            }
            budget.validate()?;
        }
        let version = p.version.unwrap_or_else(|| strategy.default_version());
        if !(1..=strategy.latest_version()).contains(&version)
            || !p.style.supports(strategy)
            || p.strategy.is_some_and(|s| s != strategy.algorithm())
        {
            return Err("不支持的策略版本、等级或风格组合");
        }
        Ok(Self {
            strategy,
            version,
            style: p.style,
            perception: p.perception,
            budget: p.budget.unwrap_or_default(),
        })
    }
}
impl From<Profile> for Preset {
    fn from(
        Profile {
            strategy,
            version,
            style,
            perception,
            budget,
        }: Profile,
    ) -> Self {
        Self {
            level: match strategy {
                Strategy::Uniform => 0,
                Strategy::Basic => 1,
                Strategy::Heuristic => 2,
                Strategy::Intermediate => 3,
                Strategy::MonteCarlo => 4,
                Strategy::Personalized => 5,
            },
            strategy: Some(strategy.algorithm()),
            budget: strategy.searches().then_some(budget),
            style,
            version: Some(version),
            perception,
        }
    }
}

/// 可信上层在同一版本取出本人局面和有序合法动作。策略拿不到牌墙、对手手牌或种子。
pub struct DecisionInput<'a> {
    pub seat: Seat,
    pub rev: u64,
    pub position: &'a Position,
    pub legal_actions: &'a [Action],
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Reason {
    Uniform,
    OnlyAction,
    Win,
    SkipForWin,
    RandomResponse,
    ReplacePi,
    PushPi,
    Rain,
    PlayPi,
    Ordinary,
    KeepLai,
    Shanten,
    Improvements,
    NoUnseen,
    LiveWait,
    FirstOpen,
    FanGain,
    NaturalPair,
    SpendLai,
    Replacement,
    DrawImprovement,
    ReplacementWin,
    MissRain,
    RetainPiRisk,
    RobRisk,
    Interim,
    FollowUp,
    BigHand,
    ClaimPotential,
    ClaimPreference,
    IsolatedHonor,
    LastTileExcluded,
    FanShortfall,
    WaitValue,
    NoLiveWait,
    DiscardRisk,
    FeedSuit,
    FullHandLiability,
    RainExemption,
    AssistOpponent,
    ReduceClosedLoss,
    BelowCutoff,
    MonteCarlo,
    SimulationFallback,
}
impl Reason {
    fn random_priority(self) -> u8 {
        use Reason::*;
        match self {
            SkipForWin | PushPi => 1,
            Rain => 2,
            PlayPi => 3,
            Ordinary => 4,
            KeepLai => 5,
            _ => 0,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Candidate {
    pub action: Action,
    pub probability: f64,
    pub score: Option<f64>,
    pub reasons: Vec<Reason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimate: Option<Estimate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wuhan: Option<wuhan::Plan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub facts: Option<Facts>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub terms: Vec<Term>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub win: Option<crate::Value>,
    #[serde(skip)]
    weight: usize,
}

#[derive(Debug, Serialize)]
pub struct Evaluation {
    pub rev: u64,
    pub seat: Seat,
    pub profile: Profile,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observation: Option<Memory>,
    pub candidates: Vec<Candidate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search: Option<Search>,
}

impl Candidate {
    fn new(action: Action) -> Self {
        Self {
            action,
            probability: 0.,
            weight: 0,
            score: None,
            reasons: vec![],
            estimate: None,
            wuhan: None,
            facts: None,
            terms: vec![],
            win: None,
        }
    }
}

impl Profile {
    pub fn new(strategy: Strategy) -> Self {
        Self {
            strategy,
            version: strategy.default_version(),
            style: Style::Balanced,
            perception: Perception::FULL,
            budget: Budget::default(),
        }
    }

    // 只在局面由外部提供时检查。对局适配器总能提供全部可见信息。
    pub(crate) fn check_evidence(
        self,
        p: &Position,
        s: Seat,
        actions: &[Action],
        missing: &mut Vec<String>,
    ) -> Result<()> {
        if actions.contains(&Action::Hu) {
            return Ok(());
        }
        if matches!(
            self.strategy.algorithm(),
            Strategy::Heuristic | Strategy::MonteCarlo | Strategy::Personalized
        ) && p.wall_left.is_none()
            && heuristic::needs_wall(p, s, actions)?
        {
            missing.push("wall_left".into());
        }
        if self.strategy == Strategy::Basic && p.phase == Some(Phase::Turn) && actions.len() > 1 {
            basic::check_duties(p, s, actions, missing);
        }
        Ok(())
    }

    /// 只评价给定的候选，保持引擎原有顺序。L0、L1 在最高优先级内等概率抽取。
    pub fn evaluate(self, input: &DecisionInput<'_>) -> Result<Evaluation> {
        self.evaluate_seeded(input, "0")
    }

    /// L4、L5 从机器人种子派生独立的采样流。其余策略只在 select 时使用种子。
    pub fn evaluate_seeded(self, input: &DecisionInput<'_>, bot_seed: &str) -> Result<Evaluation> {
        self.evaluate_with_wind(input, bot_seed, None)
    }

    /// 一风赛传入决策时的公开积分，其他对局传 None。旧版策略保持原行为。
    pub fn evaluate_with_wind(
        self,
        input: &DecisionInput<'_>,
        bot_seed: &str,
        wind: Option<WindContext>,
    ) -> Result<Evaluation> {
        self.evaluate_inner(input, bot_seed, wind, None)
    }

    pub(crate) fn evaluate_inner(
        self,
        input: &DecisionInput<'_>,
        bot_seed: &str,
        wind: Option<WindContext>,
        reference: Option<Study>,
    ) -> Result<Evaluation> {
        if matches!(reference, Some(Study::Peers))
            && (self.strategy != Strategy::Personalized || self.perception != Perception::FULL)
        {
            return Err(invalid("内战仅支持完整记忆的 L5"));
        }
        if matches!(reference, Some(Study::Known(_)))
            && (self.strategy != Strategy::MonteCarlo || self.version != 5)
        {
            return Err(invalid("已知对手等级仅用于 L4 v5 离线对照"));
        }
        if !(1..=self.strategy.latest_version()).contains(&self.version)
            || !self.style.supports(self.strategy)
        {
            return Err(invalid("不支持的策略版本或风格"));
        }
        if input.position.seat() != Some(input.seat) {
            return Err(invalid("策略座位与局面视角不符"));
        }
        let observed = Observation::new(input, self.perception)?;
        let mut candidates: Vec<_> = observed
            .legal_actions
            .iter()
            .cloned()
            .map(Candidate::new)
            .collect();
        let mut search = None;
        match self.strategy {
            Strategy::MonteCarlo | Strategy::Personalized => {
                heuristic::evaluate(&observed, &mut candidates, true, self.style)?;
                search = simulation::policy::evaluate(
                    self,
                    &observed,
                    &mut candidates,
                    input.rev,
                    bot_seed,
                    wind.filter(|_| self.strategy == Strategy::Personalized || self.version >= 4),
                    reference,
                )?;
            }
            Strategy::Heuristic | Strategy::Intermediate => heuristic::evaluate(
                &observed,
                &mut candidates,
                self.strategy == Strategy::Intermediate,
                self.style,
            )?,
            Strategy::Uniform | Strategy::Basic => {
                let reasons = if self.strategy == Strategy::Uniform {
                    vec![Reason::Uniform; candidates.len()]
                } else {
                    basic::priorities(&observed)?
                };
                let best = reasons.iter().map(|r| r.random_priority()).min();
                for (c, r) in candidates.iter_mut().zip(reasons) {
                    c.weight = usize::from(Some(r.random_priority()) == best);
                    c.reasons.push(r);
                }
            }
        }
        let total: usize = candidates.iter().map(|c| c.weight).sum();
        if total == 0 && !candidates.is_empty() {
            return Err(invalid("策略未产生可选动作"));
        }
        for c in &mut candidates {
            c.probability = c.weight as f64 / total as f64;
        }
        Ok(Evaluation {
            rev: input.rev,
            seat: input.seat,
            profile: self,
            observation: observed.memory,
            search,
            candidates,
        })
    }
}

impl Evaluation {
    /// 按整数权重取样。旧策略所有入选项权重仍为 1，沿用原顺序和随机流。
    pub fn select(&self, bot_seed: &str) -> Result<Option<Action>> {
        let total = self.candidates.iter().map(|c| c.weight).sum();
        let Some(mut index) = choose(bot_seed, self.rev, self.seat, total)? else {
            return Ok(None);
        };
        for c in &self.candidates {
            if index < c.weight {
                return Ok(Some(c.action.clone()));
            }
            index -= c.weight;
        }
        Err(invalid("策略权重无效"))
    }
}

pub(crate) fn choose(seed: &str, rev: u64, seat: Seat, count: usize) -> Result<Option<usize>> {
    tiles::choose(seed, decision_stream(rev, seat)?, count)
}

fn decision_stream(rev: u64, seat: Seat) -> Result<u64> {
    rev.checked_mul(4)
        .and_then(|n| n.checked_add(1 + seat.index() as u64))
        .ok_or_else(|| invalid("版本超出随机流范围"))
}
