//! 两条分支按实际副序号共用牌墙与选牌种子，各自结算、轮庄并继承金顶。
use super::{
    Config, Pair, Records,
    runner::{self, Round},
    stats::Timings,
};
use crate::{
    Result, Value,
    ai::Profile,
    competition::{Deal, Progress, Standing, standings},
    model::*,
    score::Points,
};
use serde::Serialize;
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum Arm {
    Single(Box<Round>),
    Wind {
        net: Points,
        rank: usize,
        standings: Vec<Standing>,
        rounds: Vec<Round>,
    },
}
impl Arm {
    pub fn rounds(&self) -> &[Round] {
        match self {
            Self::Single(r) => std::slice::from_ref(r),
            Self::Wind { rounds, .. } => rounds,
        }
    }
    fn net(&self) -> Points {
        match self {
            Self::Single(r) => r.result.net,
            Self::Wind { net, .. } => *net,
        }
    }
}

struct Side {
    name: &'static str,
    profile: Profile,
    deal: Deal,
    state: Progress,
    rounds: Vec<Round>,
}
impl Side {
    fn play(
        &mut self,
        cfg: &Config,
        index: usize,
        target: Seat,
        times: &mut Timings,
    ) -> Result<Option<Value>> {
        if self.state.finished() || (cfg.match_mode.free() && !self.rounds.is_empty()) {
            return Ok(None);
        }
        let mut id = format!("{}-{}-{}", index + 1, target.name(), self.name);
        let n = self.rounds.len() + 1;
        if !cfg.match_mode.free() {
            id.push_str(&format!("-{n}"));
        }
        let opening = (!cfg.match_mode.free()).then(|| self.state.context());
        let (round, hand, record) = runner::play(
            cfg,
            id,
            &self.deal,
            (target, self.profile),
            self.name,
            opening,
            times,
        )
        .map_err(|err| {
            json!({"wall_seed":cfg.wall_seeds[index],"dealer":self.deal.dealer,
                "target":target,"arm":self.name,"hand":n,"failure":err})
        })?;
        if !cfg.match_mode.free() {
            self.state.record(cfg.rules, &hand)?;
            self.deal = self.deal.next(cfg.rules, &hand)?;
        }
        self.rounds.push(round);
        Ok(Some(record))
    }
    fn finish(mut self, target: Seat) -> Arm {
        if self.rounds.len() == 1 {
            return Arm::Single(Box::new(self.rounds.pop().unwrap()));
        }
        let standings = standings(self.state.balance);
        let rank = standings
            .iter()
            .find(|row| row.seat == target)
            .unwrap()
            .rank;
        Arm::Wind {
            net: Points(self.state.balance[target.index()]),
            rank,
            standings,
            rounds: self.rounds,
        }
    }
}

pub(super) fn play_pair(
    cfg: &Config,
    index: usize,
    target: Seat,
    times: &mut Timings,
) -> Result<(Pair, BTreeMap<String, Value>)> {
    let dealer = SEATS[index % 4];
    let wall_seed = &cfg.wall_seeds[index];
    let side = |name, profile| Side {
        name,
        profile,
        deal: Deal {
            dealer,
            previous_jin_ding: None,
            seed: wall_seed.clone(),
            bot_seed: cfg.bot_seed.clone(),
        },
        state: Progress::default(),
        rounds: vec![],
    };
    let mut left = side("candidate", cfg.candidate);
    let mut right = side("baseline", cfg.baseline);
    let mut first = None;
    let mut records = BTreeMap::new();
    loop {
        let opening = left.state.context();
        let a = left.play(cfg, index, target, times)?;
        let b = right.play(cfg, index, target, times)?;
        if a.is_none() && b.is_none() {
            break;
        }
        if !cfg.known_levels
            && !cfg.baseline_current_hand_only
            && cfg.candidate == cfg.baseline
            && a != b
        {
            return Err(
                json!({"wall_seed":wall_seed,"dealer":dealer,"target":target,
                "failure":{"code":"SELF_MISMATCH","hand":left.rounds.len(),"candidate":a,"baseline":b}}),
            );
        }
        // 首次分歧前两边仍是相同庄位、相同上副金顶的同一局面。分歧后两边长度可以不同。
        let mut save = records.is_empty();
        if first.is_none()
            && let (Some(l), Some(r)) = (&a, &b)
            && let Some(mut diff) = runner::first_difference(l, r, target)
        {
            if let Some(deal) = &left.rounds.last().unwrap().deal {
                diff["hand"] = json!(left.rounds.len());
                diff["bot_seed"] = json!(deal.bot_seed);
                // 复算首次分歧需使用该步之前的公开积分，不能混入本副后续结算。
                let prefix = crate::game::Game::load(&json!({
                    "game_id":"prefix","record":l,"until_rev":diff["rev"]
                }))?;
                let mut context = prefix.wind_context(opening)?;
                diff["wind"] = json!(context);
                if cfg.baseline_current_hand_only {
                    context.form = None;
                    diff["baseline_wind"] = json!(context);
                }
            }
            first = Some(diff);
            save = true;
        }
        if cfg.records == Records::Representative && save {
            records.clear();
        }
        if cfg.records == Records::All || (cfg.records == Records::Representative && save) {
            for (side, record) in [(&left, a), (&right, b)] {
                if let Some(record) = record {
                    records.insert(side.rounds.last().unwrap().id.clone(), record);
                }
            }
        }
    }
    let candidate = left.finish(target);
    let baseline = right.finish(target);
    let delta = Points(candidate.net().0 - baseline.net().0);
    Ok((
        Pair {
            candidate,
            baseline,
            target,
            delta,
            first_difference: first,
        },
        records,
    ))
}
