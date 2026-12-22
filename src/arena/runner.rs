//! 每副的对局、回放验证及目标座位的客观统计。统计不回传给策略。
use super::{
    Config,
    stats::{Points, Timings},
};
use crate::{ai::Profile, game::Game, model::*, *};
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
        if check && self.first_open.is_some() && self.first_live_wait.is_none() && !game.ended() {
            let p = game.position(Some(seat));
            if p.hand.as_ref().unwrap().len() + 3 * p.groups(seat).len() == 13 {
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

#[derive(Serialize)]
pub(super) struct Round {
    pub id: String,
    rev: u64,
    pub decisions: usize,
    pub target_decisions: usize,
    pub winner: Option<Seat>,
    pub source: Option<Source>,
    pub jin_ding: bool,
    pub net: Points,
    pub hu_delta: Points,
    pub liability: Vec<Value>,
    pub progress: Progress,
}

impl Round {
    fn finish(
        game: &Game,
        seat: Seat,
        result: &Value,
        decisions: usize,
        target_decisions: usize,
        progress: Progress,
    ) -> Result<Self> {
        let delta: Seats<Points> = parse(&result["delta"])?;
        if delta.len() != 4 || delta.values().map(|p| p.0).sum::<i64>() != 0 {
            return Err(error("UNBALANCED", "四家结算不守恒"));
        }
        let winner: Option<Seat> = parse(&result["winner"])?;
        let source: Option<Source> = parse(&result["source"])?;
        let hu = result["entries"]
            .as_array()
            .and_then(|entries| entries.iter().find(|e| e["kind"] == "hu"));
        if winner.is_some() != hu.is_some() || winner.is_some() != source.is_some() {
            return Err(error("INVALID_OUTCOME", "和牌记录与结算不一致"));
        }
        let mut liability = vec![];
        let mut hu_delta = Points(0);
        if let Some(entry) = hu {
            hu_delta = parse(&entry["delta"][seat.name()])?;
            liability = entry["liability"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|l| l["seat"] == seat.name())
                .cloned()
                .collect();
        }
        Ok(Self {
            id: game.id.clone(),
            rev: game.rev,
            decisions,
            target_decisions,
            winner,
            source,
            jin_ding: hu.is_some_and(|e| e["jin_ding"] == true),
            net: delta[&seat],
            hu_delta,
            liability,
            progress,
        })
    }
}

pub(super) fn play(
    cfg: &Config,
    index: usize,
    target: Seat,
    arm: &'static str,
    profile: Profile,
    times: &mut Timings,
) -> Result<(Round, Value)> {
    let players = cfg.players(target, profile);
    let id = format!("{}-{}-{arm}", index + 1, target.name());
    let mut game = Game::create(
        &json!({"game_id":id,"ruleset":cfg.ruleset,"rules":cfg.rules,
        "dealer":SEATS[index%4],"previous_jin_ding":null,
        "setup":{"kind":"seeded","shuffle":tiles::SHUFFLE,"seed":cfg.wall_seeds[index]}}),
    )?;
    let mut progress = Progress::default();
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
            let evaluation = g.evaluate(s, players[&s])?;
            let action = evaluation
                .select(&cfg.bot_seed)?
                .ok_or_else(|| error("ILLEGAL_ACTION", "机器人没有选择动作"))?;
            if let Some(start) = start {
                times.record(arm, phase, evaluation.candidates.len(), start.elapsed());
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
    let round = Round::finish(
        &game,
        target,
        &outcome,
        decisions,
        target_decisions,
        progress,
    )
    .map_err(
        |cause| json!({"code":cause["code"],"cause":cause,"rev":game.rev,"record":game.export()}),
    )?;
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
    Ok((round, args["record"].take()))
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
