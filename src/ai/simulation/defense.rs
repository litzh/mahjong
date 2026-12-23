//! 以出牌者实际可见的牌为输入。逐家估计本张点炮及本人的实付损失，
//! 没有立即放炮时按牌形和局势估计本副剩余净分。离线标签绝不进入对局。
mod model;
use super::{Sample, estimate::Ranked, opponents::Mix};
use crate::ai::{Candidate, Reason};
use crate::{
    ai::{Facts, Observation, heuristic::suit_signal},
    model::*,
    score,
    shanten::Counts,
    tiles::Tile,
};
use serde::Serialize;

#[cfg(test)]
mod checks;

const BINS: usize = 12;
const DANGER: usize = 14;
const VALUE: usize = 11;

struct Table<'a> {
    input: &'a Observation<'a>,
    known: Counts,
    fan: [u32; 4],
    stage: u8,
}

impl<'a> Table<'a> {
    fn new(input: &'a Observation<'a>) -> crate::Result<Self> {
        let p = &input.position;
        let left = match input.memory.as_ref().map(|m| &m.wall) {
            Some(crate::ai::perception::WallView::Bucket { min, max }) => (min + max) / 2,
            _ => p.wall_left.unwrap_or(if input.late() { 24 } else { 52 }),
        };
        Ok(Self {
            input,
            known: input.counts()?,
            fan: SEATS.map(|s| score::fixed_fan(p, s)),
            stage: (left.saturating_sub(13) / 8).min(8) as u8,
        })
    }

    fn danger(&self, t: Tile, s: Seat) -> [u8; DANGER] {
        let me = self.input.seat;
        let p = &self.input.position;
        let map = p.mapping().unwrap();
        let sets = p.groups(s);
        let open = p.openings(s) as u8;
        let chi = sets.iter().any(|m| m.kind == Kind::Chi);
        let own = self.fan[me.index()];
        let other = self.fan[s.index()];
        let minimum = s
            .others()
            .map(|k| {
                self.fan[k.index()]
                    + u32::from(k == me)
                    + u32::from(p.dealer == Some(s) || p.dealer == Some(k))
            })
            .into_iter()
            .min()
            .unwrap();
        // 可见库存下自然顺子的搭配数。皮子、癞子不作普通顺子材料。
        let stock = |d: i8| {
            if t.suit() == 3 || !(1..=9).contains(&(t.rank() as i8 + d)) {
                return 0;
            }
            let u = t.offset(d);
            if map.special(u) {
                0
            } else {
                4 - self.known[u.index()]
            }
        };
        let ways = stock(-2) * stock(-1) + stock(-1) * stock(1) + stock(1) * stock(2);
        let (seen, recent) = self.input.discarded(s, t);
        let across = me
            .others()
            .iter()
            .filter(|&&a| a != s && self.input.discarded(a, t).1)
            .count();
        let suit = match suit_signal(p, s) {
            Some(j) if j == t.suit() => 1,
            Some(_) => 2,
            None => 0,
        };
        let class = if t.suit() == 3 {
            0
        } else if t.is_jiang() {
            1
        } else if matches!(t.rank(), 1 | 9) {
            2
        } else {
            3
        };
        let all_jiang = map.all_ordinary_jiang(p.hand.as_ref().unwrap().iter().copied());
        let protected = open == 4 && score::protected_discard(p, me, s, t);
        [
            self.stage,
            (sets.len() as u8 - 1) * 2 + u8::from(chi),
            (minimum + other).min(8) as u8,
            (own + other).min(10) as u8,
            class + 4 * u8::from(open == 4),
            (4 - self.known[t.index()]) + 4 * u8::from(t.is_jiang()),
            ways.div_ceil(5),
            self.known[map.lai.index()],
            u8::from(seen) + u8::from(recent) + 3 * u8::from(across > 0),
            suit + 3 * u8::from(open >= 3),
            u8::from(p.dealer == Some(s)) + 2 * u8::from(score::closed_for_multiplier(p, me)),
            u8::from(map.lai.is_jiang() || map.lai.suit() == 3),
            u8::from(open == 4 && t.is_jiang() && !all_jiang && !protected)
                + 2 * u8::from(score::rain(p, s).is_some_and(|(a, j)| a == me && j == t.suit())),
            u8::from(sets.len() == 4) * 4
                + u8::from(ways == 0) * 2
                + u8::from(self.known[t.index()] >= 3),
        ]
    }

    fn continuation(&self, f: &Facts) -> [u8; VALUE] {
        let p = &self.input.position;
        let me = self.input.seat;
        let walls = self.stage;
        let waits = f.live_waits.unwrap_or(0);
        let others = me.others();
        let fan = self.fan[me.index()];
        let max_open = others.map(|s| p.openings(s)).into_iter().max().unwrap();
        let lai = p.mapping().unwrap().lai;
        let level = if waits > 0 {
            0
        } else if f.shanten <= 1 {
            1
        } else {
            2
        };
        [
            walls,
            if waits > 0 {
                0
            } else {
                1 + f.shanten.clamp(0, 6) as u8
            },
            waits.min(11) as u8,
            (f.unseen_total / 4).min(11) as u8,
            fan.min(10) as u8,
            f.openings as u8 + 5 * u8::from(score::closed_for_multiplier(p, me)),
            others
                .map(|s| self.fan[s.index()])
                .iter()
                .sum::<u32>()
                .min(11) as u8,
            max_open as u8 + 5 * u8::from(p.dealer == Some(me)),
            p.hand
                .as_ref()
                .unwrap()
                .iter()
                .filter(|&&t| t == lai)
                .count() as u8,
            level * 3 + walls / 3,
            level + 3 * u8::from(lai.suit() == 3 || lai.is_jiang()),
        ]
    }
}

type Model<const N: usize> = (i32, [[i16; BINS]; N]);

fn score_row<const N: usize>((base, coefs): &Model<N>, x: [u8; N]) -> f64 {
    f64::from(
        base + coefs
            .iter()
            .zip(x)
            .map(|(row, j)| i32::from(row[j as usize]))
            .sum::<i32>(),
    )
}

#[derive(Debug, Serialize)]
pub(super) struct Forecast {
    immediate_hits: usize,
    sampled_loss: f64,
    deal_in: f64,
    expected_loss: f64,
    mean_net: f64,
}

#[derive(Clone, Copy)]
pub(in crate::ai) struct Prior {
    pub(in crate::ai) probability: f64,
    pub(in crate::ai) loss: f64,
    continuation: f64,
}

impl Table<'_> {
    fn predict(&self, c: &Candidate, mixes: &Seats<Mix>) -> Option<Prior> {
        let Action::Discard { tile } = c.action else {
            return None;
        };
        let f = c.facts.as_ref()?;
        let mut probability = 0.;
        let mut loss = 0.;
        for s in self.input.seat.others() {
            if self.input.position.openings(s) == 0 || f.tactics.as_ref()?.excluded(s) {
                continue;
            }
            let x = self.danger(tile, s);
            let mut p = ((score_row(&model::PROB, x) / 128.).exp() * 100000.).round() / 100000.;
            // 标签按响应优先级只记赢家。明显偏向 L1 时减弱强手桌先验。
            if let Some(e) = mixes[&s].evidence {
                let [weak, medium, strong] = e.likelihood;
                if weak > medium + strong {
                    p *= 0.65
                }
            }
            probability += p;
            // 仍可能点炮。第三口供牌人承担清一色，只有本人另有责任时才估计实付。
            let pos = &self.input.position;
            let missed = pos.xia_yu_missed.contains(&s)
                && pos.rules.xia_yu_duration != crate::rules::RainDuration::EveryTurnRepair;
            if !score::protected_discard(pos, self.input.seat, s, tile)
                || missed
                || pos.tui_jin_pending
                || c.reasons.contains(&Reason::RetainPiRisk)
            {
                loss += p * score_row(&model::LOSS, x).max(0.) / 6.;
            }
        }
        // 逐家估计在极少见的特征组合上可能相加超过一，同步缩放损失。
        let scale = 0.95 / probability.max(0.95);
        Some(Prior {
            probability: probability * scale,
            loss: loss * scale,
            continuation: score_row(&model::VALUE, self.continuation(f)) / 6.,
        })
    }
}

impl Prior {
    fn update(self, trials: &[Sample], column: usize) -> Forecast {
        let mut hits = 0;
        let mut loss = 0;
        let mut survived = 0;
        for t in trials {
            let branch = &t.branches[column];
            let result = &branch.outcome.as_ref().unwrap().target;
            if branch.steps == 2 && crate::stats::dealt_in(result) {
                hits += 1;
                loss -= result.hu_delta.0;
            } else {
                survived += result.net.0;
            }
        }
        // 首张已按逐家风险计价，只融合未立即点炮的分支。本副预测不计连庄续副。
        const PRIOR: f64 = 32.;
        let future = (self.continuation * PRIOR + survived as f64 / 6.)
            / (PRIOR + (trials.len() - hits) as f64);
        Forecast {
            immediate_hits: hits,
            sampled_loss: loss as f64 / 6. / trials.len() as f64,
            deal_in: self.probability,
            expected_loss: self.loss,
            mean_net: (1. - self.probability) * future - self.loss,
        }
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct Decision {
    before: Action,
    selected: Action,
    pub(crate) changed: bool,
}

pub(super) struct Plan {
    priors: Vec<Option<Prior>>,
    pub(super) alternative: Option<usize>,
}

// v4 初筛与攻防复核共用一次预测。其他版本仍在需要复核时才计算。
pub(super) fn priors(
    input: &Observation<'_>,
    rows: &[Candidate],
    mixes: &Seats<Mix>,
) -> crate::Result<Vec<Option<Prior>>> {
    let table = Table::new(input)?;
    Ok(rows.iter().map(|c| table.predict(c, mixes)).collect())
}

impl Plan {
    pub(super) fn prepare(
        input: &Observation<'_>,
        rows: &[Candidate],
        shortlist: &mut [usize],
        mixes: &Seats<Mix>,
        existing: Option<Vec<Option<Prior>>>,
    ) -> crate::Result<Option<Self>> {
        let first = shortlist[0];
        if !matches!(rows[first].action, Action::Discard { .. })
            || input
                .seat
                .others()
                .iter()
                .all(|&s| input.position.openings(s) == 0)
        {
            return Ok(None);
        }
        let priors = match existing {
            Some(priors) => priors,
            None => priors(input, rows, mixes)?,
        };
        let base = priors[first].unwrap();
        let reference = &rows[first];
        let attack = reference.facts.as_ref().unwrap();
        let mut best = 1.5;
        let mut alternative = None;
        for (i, c) in rows.iter().enumerate() {
            let Some(p) = priors[i] else { continue };
            let f = c.facts.as_ref().unwrap();
            let gap = reference.score.unwrap() - c.score.unwrap();
            // v4 可能为保留大和路线改选。不能把原 L3 分差当成负的防守成本。
            let gap = if reference
                .wuhan
                .as_ref()
                .is_some_and(|p| p.big_hand.is_some())
            {
                gap.max(0.)
            } else {
                gap
            };
            // 不退向听，不拆活听，不引入新的漏推、漏雨、喂清或全求人责任。
            if f.shanten > attack.shanten
                || f.live_waits.unwrap_or(0) < attack.live_waits.unwrap_or(0)
                || gap > 32.
                || f.tactics.as_ref().unwrap().feeds_or_liable()
                || [Reason::MissRain, Reason::RetainPiRisk]
                    .iter()
                    .any(|r| c.reasons.contains(r))
            {
                continue;
            }
            let saved = base.probability - p.probability;
            if saved < 0.008 || base.loss <= p.loss {
                continue;
            }
            // 放炮意味着失去后续进攻的机会。攻势相近时优先降低即时损失。
            let value = base.loss - p.loss
                + saved * (60. + base.continuation.clamp(-40., 80.))
                + 0.4 * (p.continuation - base.continuation).clamp(-20., 10.)
                - 0.35 * gap;
            if value > best {
                best = value;
                alternative = Some(i);
            }
        }
        if let Some(i) = alternative
            && !shortlist.contains(&i)
        {
            // 有杠或补牌选择时，只占用舍牌名额，始终保留原首选。
            if let Some(slot) = shortlist[1..]
                .iter_mut()
                .rev()
                .find(|k| priors[**k].is_some())
            {
                *slot = i;
            } else {
                alternative = None;
            }
        }
        Ok(Some(Self {
            priors,
            alternative,
        }))
    }

    pub(super) fn review(
        &self,
        shortlist: &[usize],
        rows: &[Candidate],
        trials: &[Sample],
        ranking: &mut [Ranked],
        choice: &mut Action,
    ) -> Decision {
        let before = choice.clone();
        for (column, &i) in shortlist.iter().enumerate() {
            if let Some(p) = self.priors[i] {
                let r = ranking
                    .iter_mut()
                    .find(|r| r.action == rows[i].action)
                    .unwrap();
                r.forecast = Some(p.update(trials, column));
            }
        }
        let get = |action: &Action| {
            ranking
                .iter()
                .find(|r| &r.action == action)
                .unwrap()
                .forecast
                .as_ref()
        };
        let base = &rows[shortlist[0]].action;
        let current = get(base).unwrap();
        if let Some(raw) = get(choice) {
            // 先防止小样本的进攻改选显著增加风险，再检查主动防守的进攻代价。
            if raw.deal_in > current.deal_in + 0.02
                && raw.expected_loss > current.expected_loss + 2.
                && raw.mean_net < current.mean_net + 5.
            {
                *choice = base.clone();
            }
            if choice == base
                && let Some(i) = self.alternative
            {
                let safe = &rows[i].action;
                let next = get(safe).unwrap();
                if next.mean_net + 5. >= current.mean_net {
                    *choice = safe.clone();
                }
            }
        }
        Decision {
            changed: *choice != before,
            selected: choice.clone(),
            before,
        }
    }
}
