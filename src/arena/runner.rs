//! 每副的对局、回放验证及目标座位的客观统计。统计不回传给策略。
use super::{Config, stats::Timings};
use crate::{
    ai::Profile,
    competition::{Deal, Hand},
    game::Game,
    model::*,
    score::{Outcome, SeatResult},
    *,
};
use serde::Serialize;
use serde_json::json;
use std::time::Instant;

#[derive(Serialize, Clone, Copy)]
pub(super) struct Moment {
    pub rev: u64,
    pub discards: usize,
}

#[derive(Default, Serialize)]
pub(super) struct Progress {
    pub first_open: Option<Moment>,
    pub first_live_wait: Option<Moment>,
    pub first_enough: Option<Moment>,
    pub hard_hu: bool,
    pub da_hu: bool,
    pub wait_unknown: bool,
    pub discards: usize,
}
impl Progress {
    fn update(&mut self, game: &Game, seat: Seat) -> Result<()> {
        let mut check = false;
        for event in game.last_events() {
            let own = event["seat"] == seat.name();
            match event["type"].as_str() {
                Some("meld") => {
                    if own && event["meld"]["type"] != "an_gang" {
                        self.first_open.get_or_insert(Moment {
                            rev: game.rev,
                            discards: self.discards,
                        });
                    }
                    check = true;
                }
                Some("discard") if own => {
                    self.discards += 1;
                    check = true;
                }
                Some("dan_gang") => {
                    if own && event["replace"] == false {
                        self.discards += 1
                    }
                    check = true;
                }
                _ => (),
            }
        }
        // 自己舍牌或任一家新增公开番数后才可能首次满足门槛。
        if check
            && self.first_open.is_some()
            && (self.first_live_wait.is_none() || self.first_enough.is_none())
            && !game.ended()
        {
            let p = game.position(Some(seat));
            if self.first_enough.is_none() && ai::wuhan::enough(&p, seat) {
                self.first_enough = Some(Moment {
                    rev: game.rev,
                    discards: self.discards,
                });
            }
            if self.first_live_wait.is_none()
                && p.hand.as_ref().unwrap().len() + 3 * p.groups(seat).len() == 13
            {
                match analysis::live_wait(&p, seat)? {
                    Some(true) => {
                        self.first_live_wait = Some(Moment {
                            rev: game.rev,
                            discards: self.discards,
                        })
                    }
                    Some(false) => (),
                    None => self.wait_unknown = true,
                }
            }
        }
        Ok(())
    }
}

#[derive(Default, Serialize)]
pub(super) struct Reviews {
    searches: usize,
    early_stops: usize,
    samples: usize,
    sample_limit: usize,
    proposals: usize,
    blocked: usize,
    risk_checks: usize,
    defense_blocks: usize,
    #[serde(skip_serializing_if = "is_zero")]
    forecast_reviews: usize,
    #[serde(skip_serializing_if = "is_zero")]
    forecast_changes: usize,
    #[serde(skip_serializing_if = "is_zero")]
    personal_reads: usize,
    #[serde(skip_serializing_if = "is_zero")]
    personal_adjusted: usize,
    #[serde(skip_serializing_if = "is_zero")]
    personal_guarded: usize,
    #[serde(skip_serializing_if = "is_zero")]
    personal_history: usize,
    changes: usize,
}

impl Reviews {
    pub fn empty(&self) -> bool {
        self.searches == 0
    }

    pub fn add(&mut self, other: &Self) {
        self.searches += other.searches;
        self.early_stops += other.early_stops;
        self.samples += other.samples;
        self.sample_limit += other.sample_limit;
        self.proposals += other.proposals;
        self.blocked += other.blocked;
        self.risk_checks += other.risk_checks;
        self.defense_blocks += other.defense_blocks;
        self.forecast_reviews += other.forecast_reviews;
        self.forecast_changes += other.forecast_changes;
        self.personal_reads += other.personal_reads;
        self.personal_adjusted += other.personal_adjusted;
        self.personal_guarded += other.personal_guarded;
        self.personal_history += other.personal_history;
        self.changes += other.changes;
    }
}

#[derive(Default, Serialize)]
pub(super) struct Searches {
    #[serde(skip_serializing_if = "Reviews::empty")]
    pub stability: Reviews,
    pub simulations: usize,
    pub fallbacks: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub placement_evaluations: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub placement_changes: usize,
}
fn is_zero(n: &usize) -> bool {
    *n == 0
}
impl Searches {
    fn empty(&self) -> bool {
        self.simulations == 0 && self.fallbacks == 0
    }
}

#[derive(Serialize)]
pub(super) struct Round {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deal: Option<Deal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delta: Option<Seats<score::Points>>,
    pub id: String,
    rev: u64,
    pub decisions: usize,
    pub target_decisions: usize,
    #[serde(flatten)]
    pub result: SeatResult,
    pub progress: Progress,
    #[serde(skip_serializing_if = "Searches::empty")]
    pub search: Searches,
}

pub(super) fn play(
    cfg: &Config,
    id: String,
    deal: &Deal,
    (target, profile): (Seat, Profile),
    arm: &'static str,
    opening: Option<ai::WindContext>,
    times: &mut Timings,
) -> Result<(Round, Hand, Value)> {
    let players = cfg.players(target, profile);
    let mut game = Game::create(
        &json!({"game_id":id,"ruleset":cfg.ruleset,"rules":cfg.rules,
        "dealer":deal.dealer,"previous_jin_ding":deal.previous_jin_ding,
        "setup":{"kind":"seeded","shuffle":tiles::SHUFFLE,"seed":deal.seed}}),
    )?;
    let mut progress = Progress::default();
    let mut search = Searches::default();
    let mut decisions = 0;
    let mut target_decisions = 0;
    while !game.ended() {
        let rev = game.rev;
        if rev >= 1024 {
            return Err(json!({"code":"UNFINISHED","rev":rev,"record":game.export()}));
        }
        let mut seat = None;
        let mut attempted = Seats::new();
        let step = game.step_with(|g, s, phase| {
            seat = Some(s);
            let start = (cfg.timing && s == target).then(Instant::now);
            #[cfg(feature = "training")]
            if arm == "candidate"
                && s == target
                && let Some(model) = &cfg.student
            {
                let legal = g.legal(s);
                let index = if legal.len() == 1 {
                    0
                } else {
                    let bytes = crate::training::encode_game(g, s, &legal, model.aux)?;
                    (model.predict)(&bytes)?
                };
                let action = legal
                    .get(index)
                    .ok_or_else(|| error("ILLEGAL_ACTION", "模型下标越界"))?
                    .clone();
                if let Some(start) = start {
                    times.record(arm, phase, legal.len(), start.elapsed());
                }
                decisions += 1;
                target_decisions += 1;
                attempted.insert(s, action.clone());
                return Ok(action);
            }
            let mut wind = opening.map(|ctx| g.wind_context(ctx)).transpose()?;
            // 单独检验历史对决策的影响。只移除基线目标位的历史，保留积分与其余三家的观察。
            if arm == "baseline"
                && s == target
                && let Some(ctx) = &mut wind
            {
                cfg.baseline_context(ctx);
            }
            let evaluation = if cfg.known_levels && arm == "candidate" && s == target {
                super::reference_evaluation(g, s, profile, &deal.bot_seed, wind, cfg.opponents)?
            } else {
                g.evaluate(s, players[&s], &deal.bot_seed, wind)?
            };
            let action = evaluation
                .select(&deal.bot_seed)?
                .ok_or_else(|| error("ILLEGAL_ACTION", "机器人没有选择动作"))?;
            if let Some(start) = start {
                times.record(arm, phase, evaluation.candidates.len(), start.elapsed());
            }
            if let Some(info) = &evaluation.search {
                search.simulations += info.simulations + info.repeat_simulations.unwrap_or(0);
                search.fallbacks += usize::from(info.fallback.is_some());
                if s == target
                    && let Some(review) = &info.stability
                {
                    let counts = &mut search.stability;
                    counts.searches += 1;
                    if let Some(personal) = &info.personal {
                        for row in personal.values() {
                            counts.personal_reads += 1;
                            counts.personal_adjusted += usize::from(row.adjusted());
                            counts.personal_guarded += usize::from(row.random_guard);
                            counts.personal_history += usize::from(row.has_prior());
                        }
                    }
                    if let Some(d) = &info.defense {
                        counts.forecast_reviews += 1;
                        counts.forecast_changes += usize::from(d.changed);
                    }
                    counts.samples += info.complete_samples;
                    counts.sample_limit += review.limit;
                    counts.early_stops += usize::from(review.confirmation_samples == 0);
                    counts.changes += usize::from(action != info.baseline);
                    for check in review.net.iter().chain(&review.placement) {
                        counts.proposals += 1;
                        counts.blocked += usize::from(!check.accepted());
                        counts.risk_checks += usize::from(!check.strong_threats.is_empty());
                        counts.defense_blocks += usize::from(check.outcome == "defense");
                    }
                }
                if s == target
                    && let Some(decision) = &info.wind
                {
                    search.placement_evaluations += 1;
                    search.placement_changes += usize::from(decision.changed);
                }
            }
            decisions += 1;
            target_decisions += usize::from(s == target);
            attempted.insert(s, action.clone());
            if !evaluation
                .candidates
                .iter()
                .any(|c| c.action == action && c.probability > 0.)
            {
                return Err(error("ILLEGAL_ACTION", "选中了候选分布之外的动作"));
            }
            Ok(action)
        });
        let result = step.map_err(|cause| {
            json!({"code":cause["code"],"cause":cause,
            "rev":rev,"seat":seat,"attempted":attempted,"record":game.export()})
        })?;
        if result["rejected"]
            .as_object()
            .is_some_and(|v| !v.is_empty())
        {
            return Err(
                json!({"code":"ILLEGAL_ACTION","rev":rev,"rejected":result["rejected"],
                "attempted":attempted,"record":game.export()}),
            );
        }
        progress.update(&game, target).map_err(|cause| {
            json!({"code":"PROGRESS","cause":cause,
            "rev":game.rev,"record":game.export()})
        })?;
    }

    let outcome = game.summary()["outcome"].take();
    let result = Outcome::read(&outcome, target).map_err(
        |cause| json!({"code":cause["code"],"cause":cause,"rev":game.rev,"record":game.export()}),
    )?;
    if result.winner == Some(target)
        && let Some(shape) = &game.winning_shape
    {
        progress.da_hu = shape["size"] == "da_hu";
        progress.hard_hu = shape["hard"] == true;
    }
    let mut hand = Hand::new(deal.dealer, &result);
    if opening.is_some() {
        hand.observe(&game.position(None));
    }
    let round = Round {
        deal: (!cfg.match_mode.free()).then(|| deal.clone()),
        delta: (!cfg.match_mode.free()).then_some(result.delta),
        id: game.id.clone(),
        rev: game.rev,
        decisions,
        target_decisions,
        search,
        result: result.target,
        progress,
    };
    let mut args = json!({"game_id":"replay"});
    args["record"] = game.export();
    // load 逐步检查事件，终局再独立比较版本号与逐家结算。
    let replay = Game::load(&args).map_err(|cause| {
        json!({"code":"REPLAY_MISMATCH","cause":cause,
        "rev":cause["details"]["rev"],"record":args["record"]})
    })?;
    if replay.rev != game.rev || replay.summary()["outcome"] != outcome {
        return Err(json!({"code":"REPLAY_MISMATCH","rev":game.rev,"record":args["record"]}));
    }
    Ok((round, hand, args["record"].take()))
}

pub(super) fn first_difference(left: &Value, right: &Value, target: Seat) -> Option<Value> {
    left["steps"]
        .as_array()?
        .iter()
        .zip(right["steps"].as_array()?)
        .enumerate()
        .find(|(_, (a, b))| a["params"] != b["params"])
        .map(|(rev, (a, b))| {
            let selected = |step: &Value| {
                let p = &step["params"];
                p.get("action")
                    .unwrap_or(&p["responses"][target.name()])
                    .clone()
            };
            json!({"rev":rev,"seat":target,"candidate":selected(a),"baseline":selected(b)})
        })
}
