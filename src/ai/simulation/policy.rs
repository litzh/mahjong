//! L4 只在 L3 的短名单上做一次配对搜索，续局使用版本指定的轻量模型，禁止递归。
pub use super::estimate::Ranked as Estimate;
use super::{Config, MAX_WORK, Perception, Player, Sampler, Sampling, estimate, play};
use crate::{
    Result,
    ai::{Candidate, Observation, Profile, Reason, sampling::Signal},
    invalid,
    model::*,
    stats, tiles,
};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Budget {
    pub candidates: usize,
    pub samples: usize,
    pub max_steps: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            candidates: 3,
            samples: 8,
            max_steps: 256,
        }
    }
}

impl Budget {
    pub(crate) fn validate(self) -> std::result::Result<(), &'static str> {
        if !(2..=5).contains(&self.candidates)
            || !(2..=64).contains(&self.samples)
            || !(1..=256).contains(&self.max_steps)
            || self.samples * self.max_steps * self.candidates > MAX_WORK
        {
            return Err("L4 预算须为 2 至 5 个候选、2 至 64 个样本、1 至 256 步，乘积不超过 32768");
        }
        Ok(())
    }
}

pub(crate) fn read_budget<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Budget>, D::Error> {
    let map = serde_json::Map::deserialize(d)?;
    Budget::deserialize(serde_json::Value::Object(map))
        .map(Some)
        .map_err(serde::de::Error::custom)
}

#[derive(Debug, Serialize)]
pub struct Search {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inference: Option<Seats<Signal>>,
    pub baseline: Action,
    pub leader: Option<Action>,
    pub compared_to: Option<Action>,
    pub candidates: usize,
    pub simulations: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat_simulations: Option<usize>,
    pub complete_samples: usize,
    pub fallback: Option<&'static str>,
    pub mean_delta: Option<f64>,
    pub ci95: Option<[f64; 2]>,
    pub evidence: &'static str,
}

impl Search {
    fn fallback(mut self, rows: &mut [Candidate], why: &'static str) -> Self {
        self.fallback = Some(why);
        for c in rows.iter_mut().filter(|c| c.weight > 0) {
            c.reasons.push(Reason::SimulationFallback);
        }
        self
    }
}

pub(in crate::ai) fn evaluate(
    profile: Profile,
    input: &Observation<'_>,
    rows: &mut [Candidate],
    rev: u64,
    bot_seed: &str,
) -> Result<Option<Search>> {
    let budget = profile.budget;
    budget.validate().map_err(invalid)?;
    if rows.len() < 2 || input.legal_actions.contains(&Action::Hu) {
        return Ok(None);
    }
    let mut shortlist: Vec<_> = (0..rows.len()).collect();
    shortlist.sort_by_key(|&i| Reverse(rows[i].score.expect("L3 已评分") as i32));
    shortlist.truncate(budget.candidates);
    // 发生多种吃碰选择时，仍然保留“过”作为对照。
    if let Some(pass) = rows.iter().position(|c| c.action == Action::Pass)
        && !shortlist.contains(&pass)
    {
        *shortlist.last_mut().unwrap() = pass;
    }
    let actions: Vec<_> = shortlist.iter().map(|&i| rows[i].action.clone()).collect();
    let mut search = Search {
        inference: None,
        baseline: actions[0].clone(),
        leader: None,
        compared_to: None,
        candidates: actions.len(),
        simulations: 0,
        repeat_simulations: None,
        complete_samples: 0,
        fallback: None,
        mean_delta: None,
        ci95: None,
        evidence: "insufficient",
    };
    let stream = rev
        .checked_mul(4)
        .and_then(|x| x.checked_add(input.seat.index() as u64))
        .ok_or_else(|| invalid("版本超出随机流范围"))?;
    let sample_seed = tiles::derive_seed(&tiles::derive_seed(bot_seed, u64::MAX - 4)?, stream)?;
    let config = Config {
        sample_seed,
        sampling: if profile.version >= 3 {
            Sampling::Inferred
        } else {
            Sampling::Uniform
        },
        sample_offset: 0,
        samples: budget.samples,
        max_steps: budget.max_steps,
        profile: Player::for_search(profile.version, profile.perception),
        opponents: [Player::for_search(profile.version, Perception::FULL); 3],
        summary_only: true,
    };
    let sampler = match Sampler::observed(input, profile.perception, config.sampling) {
        Ok(s) => s,
        Err(e) if e["code"] == "INCOMPLETE_POSITION" => {
            return Ok(Some(search.fallback(rows, "incomplete_position")));
        }
        Err(e) => return Err(e),
    };
    search.inference = sampler.signals().cloned();
    let (mut trials, failures) = play(&config, input.seat, &actions, |i| {
        sampler.draw(&config.sample_seed, i)
    });
    if let Some(failure) = failures.first() {
        let mut err = crate::error("SIMULATION_FAILED", "L4 模拟执行失败，无法比较候选");
        err["details"] = failure.clone();
        return Err(err);
    }
    search.simulations = trials.len() * actions.len();
    search.complete_samples = trials.iter().filter(|s| s.complete).count();
    if search.complete_samples < budget.samples {
        return Ok(Some(search.fallback(rows, "step_limit")));
    }
    if profile.version >= 3 && input.position.rules.dealer_continues {
        let dealer = input.position.dealer.expect("采样已检查庄家");
        let (count, complete) = super::repeat_deals(
            &mut trials,
            &config,
            input.seat,
            dealer,
            input.position.rules,
        )?;
        search.repeat_simulations = Some(count);
        if !complete {
            return Ok(Some(search.fallback(rows, "step_limit")));
        }
    }
    // 同分沿用 L3 优先级。启发式分仅负责初筛，不与结算分相加。
    let report =
        estimate::summarize(&actions, &actions, &trials, 0, &config)?.expect("全部样本均已完成");
    let leader = &report.ranking[0].action;
    let lead = if leader == &search.baseline {
        &report.pairs[0]
    } else {
        report
            .pairs
            .iter()
            .find(|pair| pair.right == search.baseline)
            .expect("排名第一的动作已与 L3 首选配对")
    };
    search.leader = Some(leader.clone());
    search.compared_to = Some(lead.right.clone());
    search.mean_delta = Some(lead.mean_delta);
    search.ci95 = lead.ci95;
    search.evidence = stats::evidence(lead.ci95);
    // 短预算下罕见的大额结算足以改变均值。只有配对区间下界为正才推翻 L3 首选。
    let choice = if lead.ci95.is_some_and(|[lo, _]| lo > 0.) {
        leader.clone()
    } else {
        search.baseline.clone()
    };
    for result in report.ranking {
        let c = rows.iter_mut().find(|c| c.action == result.action).unwrap();
        c.weight = usize::from(c.action == choice);
        c.reasons.retain(|r| *r != Reason::BelowCutoff);
        c.reasons.push(Reason::MonteCarlo);
        c.estimate = Some(result);
    }
    Ok(Some(search))
}
