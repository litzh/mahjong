//! L4 只在 L3 的短名单上做一次配对搜索，续局使用版本指定的轻量模型，禁止递归。
pub use super::estimate::Ranked as Estimate;
use super::{
    Config, MAX_WORK, Perception, Player, Sampler, Sampling, defense, estimate, play_range,
    stability,
};
use crate::{
    Result,
    ai::{Candidate, Observation, Profile, Reason, sampling::Signal},
    invalid,
    model::*,
    stats, tiles,
};
use serde::{Deserialize, Serialize};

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
            return Err(
                "L4、L5 预算须为 2 至 5 个候选、2 至 64 个样本、1 至 256 步，乘积不超过 32768",
            );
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opponents: Option<Seats<super::opponents::Mix>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub personal: Option<Seats<super::personal::Habits>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) wind: Option<super::placement::Decision>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) stability: Option<stability::Review>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) defense: Option<defense::Decision>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub l3_baseline: Option<Action>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub v3_baseline: Option<Action>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub v4_baseline: Option<Action>,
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
    wind: Option<crate::ai::WindContext>,
    reference: Option<crate::ai::Study>,
) -> Result<Option<Search>> {
    // L5 共用已验证的 L4 v9 搜索流程，独立校准每个对手的模拟选牌。
    let personalized = profile.strategy == crate::ai::Strategy::Personalized;
    let version = if personalized { 9 } else { profile.version };
    let budget = profile.budget;
    budget.validate().map_err(invalid)?;
    if rows.len() < 2 || input.legal_actions.contains(&Action::Hu) {
        return Ok(None);
    }
    let mut shortlist = crate::ai::heuristic::ranked(input, rows);
    if shortlist.len() < 2 {
        return Ok(None);
    }
    shortlist.truncate(budget.candidates);
    // 发生多种吃碰选择时，仍然保留“过”作为对照。
    if let Some(pass) = rows.iter().position(|c| c.action == Action::Pass)
        && !shortlist.contains(&pass)
    {
        *shortlist.last_mut().unwrap() = pass;
    }
    let mut search = Search {
        inference: None,
        opponents: None,
        personal: None,
        wind: None,
        stability: None,
        defense: None,
        l3_baseline: None,
        v3_baseline: None,
        v4_baseline: None,
        baseline: rows[shortlist[0]].action.clone(),
        leader: None,
        compared_to: None,
        candidates: shortlist.len(),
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
    let mut config = Config {
        self_style: (personalized && profile.version >= 3).then_some(profile.style),
        mix: None,
        personal: None,
        lineups: Vec::new(),
        sample_seed,
        sampling: if version >= 3 {
            Sampling::Inferred
        } else {
            Sampling::Uniform
        },
        sample_offset: 0,
        samples: budget.samples,
        max_steps: budget.max_steps,
        profile: Player::for_search(version, profile.perception),
        opponents: [Player::for_search(version, Perception::FULL); 3],
        summary_only: true,
    };
    let peers = matches!(reference, Some(crate::ai::Study::Peers));
    let source = if peers {
        Sampler::peers(input.position.as_ref().clone())
    } else {
        Sampler::observed(input, profile.perception, config.sampling)
    };
    let sampler = match source {
        Ok(s) => s,
        Err(e) if e["code"] == "INCOMPLETE_POSITION" => {
            return Ok(Some(search.fallback(rows, "incomplete_position")));
        }
        Err(e) => return Err(e),
    };
    search.inference = sampler.signals().cloned();
    if peers {
        // 三家一致使用武汉攻防续局。外层双方均为完整 L5，内部不再递归搜索。
        config.opponents = [Player::Modeled {
            model: super::Model::Wuhan,
            perception: Perception::FULL,
        }; 3];
        config.lineups = vec![config.opponents; budget.samples];
        search.opponents = Some(
            input
                .seat
                .others()
                .map(|s| {
                    (
                        s,
                        super::opponents::Mix {
                            opening_discards: 0,
                            basic: 0,
                            shape: 0,
                            adaptive: budget.samples,
                            evidence: None,
                        },
                    )
                })
                .into(),
        );
    } else if version >= 6 {
        search.opponents = Some(config.stratify(
            input,
            profile.perception,
            wind.and_then(|w| w.form),
            version,
        )?);
    } else if version == 5 {
        let known = match reference {
            Some(crate::ai::Study::Known(levels)) => Some(levels),
            _ => None,
        };
        search.opponents =
            config.set_models(input.seat, profile.perception, sampler.signals(), known);
    }
    if personalized && !peers {
        let habits = super::personal::estimate(
            input,
            profile.perception,
            wind.and_then(|w| w.form),
            search.opponents.as_ref().unwrap(),
            profile.version,
        );
        config.personal = Some(
            habits
                .iter()
                .filter(|(_, h)| h.weights != super::personal::Weights::NEUTRAL)
                .map(|(&s, h)| (s, h.weights))
                .collect(),
        );
        search.personal = Some(habits);
    }
    let routes = personalized && profile.version >= 4;
    let priors = if routes
        && rows
            .iter()
            .any(|c| matches!(c.action, Action::Discard { .. }))
        && input
            .seat
            .others()
            .into_iter()
            .any(|s| input.position.openings(s) > 0)
    {
        Some(defense::priors(
            input,
            rows,
            search.opponents.as_ref().unwrap(),
        )?)
    } else {
        None
    };
    if config.self_style.is_some() {
        (shortlist, search.v3_baseline, search.v4_baseline) =
            crate::ai::wuhan::shortlist(input, rows, profile, priors.as_deref())?;
        search.l3_baseline = Some(search.baseline);
        search.baseline = rows[shortlist[0]].action.clone();
        search.candidates = shortlist.len();
        if shortlist.len() == 1 {
            // 下雨、推金等约束只留下一个安全动作，不生成虚假的配对结果。
            for c in rows.iter_mut() {
                c.weight = usize::from(c.action == search.baseline);
                if c.weight > 0 {
                    c.reasons.retain(|r| *r != Reason::BelowCutoff);
                } else if !c.reasons.contains(&Reason::BelowCutoff) {
                    c.reasons.push(Reason::BelowCutoff);
                }
            }
            return Ok(Some(search));
        }
    }
    let defense = if version >= 9 {
        defense::Plan::prepare(
            input,
            rows,
            &mut shortlist,
            search.opponents.as_ref().unwrap(),
            priors,
        )?
    } else {
        None
    };
    let actions: Vec<_> = shortlist.iter().map(|&i| rows[i].action.clone()).collect();
    // 开口、投皮和杠癞的取舍使用完整配对预算，不由首批样本提前终止。
    let strategic = config.self_style.is_some()
        && shortlist.iter().any(|&i| {
            use crate::ai::wuhan::Route::*;
            matches!(
                rows[i].wuhan.as_ref().unwrap().route,
                Open | DrawPi | StopPi | DrawLai | StopLai
            )
        });
    // 纯舍牌比较沿用已校准的续局，避免无关分支的打法变化干扰弃牌排序。
    if !strategic {
        config.self_style = None;
    }
    let review = version >= 7;
    let split = if review {
        budget.samples / 2
    } else {
        budget.samples
    };
    let run = |range| {
        play_range(&config, input.seat, &actions, range, |i| {
            sampler.draw(&config.sample_seed, i)
        })
    };
    let (mut trials, mut failures) = run(0..split);
    let repeat_dealer = input
        .position
        .dealer
        .filter(|_| input.position.rules.dealer_continues);
    if review
        && failures.is_empty()
        && trials.iter().all(|t| t.complete)
        && (strategic
            || search
                .v3_baseline
                .as_ref()
                .is_some_and(|v3| *v3 != search.baseline)
            || defense.as_ref().is_some_and(|p| p.alternative.is_some())
            || stability::expand(&trials, input.seat, wind, repeat_dealer))
    {
        let (more, errors) = run(split..budget.samples);
        trials.extend(more);
        failures.extend(errors);
    }
    if let Some(failure) = failures.first() {
        let mut err = crate::error("SIMULATION_FAILED", "模拟执行失败，无法比较候选");
        err["details"] = failure.clone();
        return Err(err);
    }
    search.simulations = trials.len() * actions.len();
    search.complete_samples = trials.iter().filter(|s| s.complete).count();
    if review && trials.len() < budget.samples {
        stability::recount(
            &config,
            input.seat,
            search.opponents.as_mut().unwrap(),
            trials.len(),
        );
    }
    if search.complete_samples < trials.len() {
        return Ok(Some(search.fallback(rows, "step_limit")));
    }
    if version >= 3 && input.position.rules.dealer_continues {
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
    // 同分沿用初筛优先级。启发式分仅负责初筛，不与结算分相加。
    let mut report =
        estimate::summarize(&actions, &actions, &trials, 0, &config)?.expect("全部样本均已完成");
    let leader = &report.ranking[0].action;
    let lead = if leader == &search.baseline {
        &report.pairs[0]
    } else {
        report
            .pairs
            .iter()
            .find(|pair| pair.right == search.baseline)
            .expect("排名第一的动作已与初筛首选配对")
    };
    search.leader = Some(leader.clone());
    search.compared_to = Some(lead.right.clone());
    search.mean_delta = Some(lead.mean_delta);
    search.ci95 = lead.ci95;
    search.evidence = stats::evidence(lead.ci95);
    // 短预算下罕见的大额结算足以改变均值。只有配对区间下界为正才推翻初筛首选。
    let mut choice = if lead.ci95.is_some_and(|[lo, _]| lo > 0.) {
        leader.clone()
    } else {
        search.baseline.clone()
    };
    let comparison = review.then(|| stability::Comparison {
        seat: input.seat,
        actions: &actions,
        rows,
        opponents: search.opponents.as_ref().unwrap(),
        trials: &trials,
        split,
    });
    if let Some(cmp) = &comparison {
        let net = (choice != search.baseline).then(|| cmp.check(&search.baseline, &choice, None));
        if net.as_ref().is_some_and(|check| !check.accepted()) {
            choice = search.baseline.clone();
        }
        search.stability = Some(stability::Review {
            limit: budget.samples,
            pilot_samples: split,
            confirmation_samples: trials.len() - split,
            net,
            placement: None,
        });
    }
    if let Some(plan) = defense {
        search.defense =
            Some(plan.review(&shortlist, rows, &trials, &mut report.ranking, &mut choice));
    }
    if let Some(mut ctx) = wind {
        // 赛况解释只返回公开积分，无需回显跨副模型输入。
        ctx.form = None;
        let mut decision = super::placement::evaluate(
            ctx,
            input.seat,
            &actions,
            &trials,
            &config.sample_seed,
            &mut report.ranking,
            &choice,
        )?;
        if decision.changed
            && decision.leader != search.baseline
            && let Some(cmp) = comparison
        {
            let check = cmp.check(&choice, &decision.leader, Some(ctx));
            decision.changed = check.accepted();
            search.stability.as_mut().unwrap().placement = Some(check);
        }
        if decision.changed {
            choice = decision.leader.clone();
        }
        search.wind = Some(decision);
    }
    // v3 可能把原来的 L3 首选移出短名单。所有回退出口之后才能清除原权重。
    for c in rows.iter_mut().filter(|c| c.weight > 0) {
        c.weight = 0;
        c.reasons.push(Reason::BelowCutoff);
    }
    for result in report.ranking {
        let c = rows.iter_mut().find(|c| c.action == result.action).unwrap();
        c.weight = usize::from(c.action == choice);
        c.reasons.retain(|r| *r != Reason::BelowCutoff);
        c.reasons.push(Reason::MonteCarlo);
        c.estimate = Some(result);
    }
    Ok(Some(search))
}
