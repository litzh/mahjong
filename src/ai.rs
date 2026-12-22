//! 只在本人视角上评价动作。抽取动作使用独立随机流，不推进真实对局。
mod basic;
mod heuristic;
pub mod perception;
#[cfg(feature = "web")]
pub(crate) use heuristic::overview;
pub use heuristic::{Facts, Term};
use perception::{Memory, Observation, Perception};

use crate::{Result, invalid, model::*, tiles};
use serde::{Deserialize, Serialize};

#[cfg(feature = "web")]
pub(crate) use basic::duties;

pub const VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Strategy {
    Uniform,
    Basic,
    Heuristic,
    Intermediate,
}

impl Strategy {
    // Web 的整桌预设和 Rust 枚举区分难度。协议中的 strategy 表示算法族。
    fn algorithm(self) -> Self {
        match self {
            Self::Intermediate => Self::Heuristic,
            other => other,
        }
    }
}

/// 策略和记忆相互独立，原有配置默认完整感知。
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(try_from = "Preset", into = "Preset")]
pub struct Profile {
    pub strategy: Strategy,
    pub perception: Perception,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Preset {
    level: u8,
    #[serde(default, deserialize_with = "strategy")]
    strategy: Option<Strategy>,
    #[serde(default = "balanced")]
    style: String,
    #[serde(default = "version")]
    version: u32,
    #[serde(
        default,
        deserialize_with = "perception::read",
        skip_serializing_if = "Perception::is_full"
    )]
    perception: Perception,
}
fn strategy<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Strategy>, D::Error> {
    Strategy::deserialize(d).map(Some)
}
fn balanced() -> String {
    "balanced".into()
}
fn version() -> u32 {
    VERSION
}
impl TryFrom<Preset> for Profile {
    type Error = &'static str;
    fn try_from(p: Preset) -> std::result::Result<Self, Self::Error> {
        let strategy = match p.level {
            0 => Strategy::Uniform,
            1 => Strategy::Basic,
            2 => Strategy::Heuristic,
            3 => Strategy::Intermediate,
            _ => return Err("仅支持 L0 至 L3"),
        };
        if p.version != VERSION
            || p.style != "balanced"
            || p.strategy.is_some_and(|s| s != strategy.algorithm())
        {
            return Err("不支持的策略版本、等级或风格组合");
        }
        Ok(Self {
            strategy,
            perception: p.perception,
        })
    }
}
impl From<Profile> for Preset {
    fn from(
        Profile {
            strategy,
            perception,
        }: Profile,
    ) -> Self {
        Self {
            level: match strategy {
                Strategy::Uniform => 0,
                Strategy::Basic => 1,
                Strategy::Heuristic => 2,
                Strategy::Intermediate => 3,
            },
            strategy: Some(strategy.algorithm()),
            style: balanced(),
            version: VERSION,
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
    IsolatedHonor,
    LastTileExcluded,
    FanShortfall,
    WaitValue,
    NoLiveWait,
    DiscardRisk,
    FeedSuit,
    FullHandLiability,
    AssistOpponent,
    ReduceClosedLoss,
    BelowCutoff,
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
}

impl Candidate {
    fn new(action: Action) -> Self {
        Self {
            action,
            probability: 0.,
            weight: 0,
            score: None,
            reasons: vec![],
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
            perception: Perception::FULL,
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
        if self.strategy.algorithm() == Strategy::Heuristic
            && p.wall_left.is_none()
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
        match self.strategy {
            Strategy::Heuristic | Strategy::Intermediate => heuristic::evaluate(
                &observed,
                &mut candidates,
                self.strategy == Strategy::Intermediate,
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
    let stream = rev
        .checked_mul(4)
        .and_then(|n| n.checked_add(1 + seat.index() as u64))
        .ok_or_else(|| invalid("版本超出随机流范围"))?;
    tiles::choose(seed, stream, count)
}
