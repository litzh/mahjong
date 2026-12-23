//! 跨副的赛程与积分。每次交庄推进一庄，连续坐庄仍属于同一庄次。
use crate::{
    Result, Rules,
    ai::simulation::personal::{Counts, History},
    invalid,
    model::*,
    score::{Outcome, Points},
    tiles,
};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;

pub(crate) const WIND: usize = SEATS.len() * 4;

pub(crate) type Reading = [[i8; 2]; 4];

/// 按 A、B、C、D 记录此前已结束各副的公开行为倾向。与座位绑定，不随庄位轮转。
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Form {
    pub hands: u32,
    pub logits: Reading,
    // 旧历史只保存了一组权重。相同的两组也只写一份。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logits_v8: Option<Reading>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personal: Option<History>,
}

impl Form {
    pub(crate) fn observe(&mut self, (original, updated): (Reading, Reading)) {
        // 两版分别衰减。先截断再补系数差会丢失临界值的信息。
        let mut next = self.logits_v8.unwrap_or(self.logits);
        Self::update(&mut next, updated);
        Self::update(&mut self.logits, original);
        self.logits_v8 = (next != self.logits).then_some(next);
        self.hands += 1;
    }

    fn update(logits: &mut Reading, reading: Reading) {
        for (past, row) in logits.iter_mut().zip(reading) {
            for (total, x) in past.iter_mut().zip(row) {
                *total = ((3 * (i16::from(*total) + i16::from(x))) / 4).clamp(-96, 96) as i8;
            }
        }
    }
}

/// 决策时公开的积分榜。包含本副已结算的七皮、十杠，不含未来结算。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(try_from = "Scoreboard", into = "Scoreboard")]
pub struct WindContext {
    pub(crate) rotations: usize,
    pub(crate) balance: [i64; 4],
    pub(crate) form: Option<Form>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Scoreboard {
    rotations: usize,
    scores: Seats<Points>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    form: Option<Form>,
}
impl TryFrom<Scoreboard> for WindContext {
    type Error = &'static str;
    fn try_from(data: Scoreboard) -> std::result::Result<Self, Self::Error> {
        if data.rotations >= WIND || data.scores.len() != SEATS.len() {
            return Err("一风须有四家积分，已交庄次数须在 0 至 15 之间");
        }
        if data.form.is_some_and(|f| {
            !(1..=1_000_000).contains(&f.hands)
                || f.personal.is_some_and(|h| !h.valid(f.hands))
                || f.logits
                    .iter()
                    .chain(f.logits_v8.iter().flatten())
                    .flatten()
                    .any(|v| v.unsigned_abs() > 96)
        }) {
            return Err("跨副行为记录的副数或权重越界");
        }
        let balance = SEATS.map(|s| data.scores[&s].0);
        if balance.iter().any(|x| x.unsigned_abs() > 1_000_000_000_000)
            || balance.iter().sum::<i64>() != 0
        {
            return Err("一风积分越界或不守恒");
        }
        Ok(Self {
            rotations: data.rotations,
            form: data.form,
            balance,
        })
    }
}
impl From<WindContext> for Scoreboard {
    fn from(ctx: WindContext) -> Self {
        Self {
            rotations: ctx.rotations,
            form: ctx.form,
            scores: per_seat(|s| Points(ctx.balance[s.index()])),
        }
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchMode {
    #[default]
    Free,
    OneWind,
}

impl MatchMode {
    pub(crate) fn free(&self) -> bool {
        *self == Self::Free
    }
}

#[derive(Clone, Serialize)]
pub(crate) struct Deal {
    pub dealer: Seat,
    pub previous_jin_ding: Option<Seat>,
    pub seed: String,
    pub bot_seed: String,
}

impl Deal {
    pub fn next(&self, rules: Rules, hand: &Hand) -> Result<Self> {
        Ok(Self {
            dealer: rules.next_dealer(self.dealer, hand.winner),
            previous_jin_ding: hand.gold(),
            seed: tiles::derive_seed(&self.seed, u64::MAX - 1)?,
            bot_seed: tiles::derive_seed(&self.bot_seed, u64::MAX - 2)?,
        })
    }
}

// 已完成一副的公开摘要。七皮十杠已在 delta 内，不能再加一次或当作和牌金顶。
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Hand {
    pub dealer: Seat,
    pub winner: Option<Seat>,
    pub jin_ding: bool,
    pub delta: Seats<Points>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading: Option<Reading>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading_v8: Option<Reading>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personal: Option<[Counts; 4]>,
}
impl Hand {
    pub fn new(dealer: Seat, outcome: &Outcome) -> Self {
        Self {
            dealer,
            winner: outcome.winner,
            jin_ding: outcome.target.jin_ding,
            delta: outcome.delta.clone(),
            reading: None,
            reading_v8: None,
            personal: None,
        }
    }
    pub fn observe(&mut self, p: &Position) {
        let (original, updated) = crate::ai::simulation::strength::completed(p);
        self.personal =
            Some(SEATS.map(|s| Counts::observe(p.groups(s), p.rivers[&s].iter().copied())));
        self.reading = Some(original);
        self.reading_v8 = (updated != original).then_some(updated);
    }
    fn gold(&self) -> Option<Seat> {
        self.winner.filter(|_| self.jin_ding)
    }
}

#[derive(Serialize)]
pub(crate) struct Standing {
    pub seat: Seat,
    pub rank: usize,
    pub net: Points,
}

pub(crate) fn rank(scores: [i64; 4], seat: Seat) -> usize {
    1 + scores
        .iter()
        .filter(|&&score| score > scores[seat.index()])
        .count()
}

pub(crate) fn standings(balance: [i64; 4]) -> Vec<Standing> {
    let mut rows: Vec<_> = SEATS
        .into_iter()
        .map(|seat| {
            let units = balance[seat.index()];
            let rank = rank(balance, seat);
            Standing {
                seat,
                rank,
                net: Points(units),
            }
        })
        .collect();
    rows.sort_by_key(|r| Reverse(r.net.0));
    rows
}

#[derive(Default)]
pub(crate) struct Progress {
    pub rotations: usize,
    form: Form,
    pub repeats: usize,
    pub balance: [i64; 4],
    pub dealer: Option<Seat>,
    pub previous: Option<Seat>,
}

impl Progress {
    pub fn context(&self) -> WindContext {
        WindContext {
            rotations: self.rotations,
            form: (self.form.hands > 0).then_some(self.form),
            balance: self.balance,
        }
    }

    pub fn finished(&self) -> bool {
        self.rotations == WIND
    }

    pub fn record(&mut self, rules: Rules, h: &Hand) -> Result<()> {
        if self.finished()
            || self.dealer.is_some_and(|s| s != h.dealer)
            || h.delta.len() != 4
            || h.delta.values().any(|v| v.0.unsigned_abs() > 1_000_000_000)
            || h.delta.values().map(|p| p.0).sum::<i64>() != 0
            || (h.winner.is_none() && h.jin_ding)
        {
            return Err(invalid("一风比赛的庄位或结算记录不正确"));
        }
        if let Some(r) = h.reading {
            let updated = h.reading_v8.unwrap_or(r);
            if r.iter()
                .chain(&updated)
                .flatten()
                .any(|x| x.unsigned_abs() > 64)
            {
                return Err(invalid("跨副行为记录超出范围"));
            }
            if let Some(rows) = h.personal {
                if rows.iter().any(|c| !c.valid(1)) {
                    return Err(invalid("个人打法统计超过单副上限"));
                }
                self.form.personal.get_or_insert_default().add(rows);
            }
            self.form.observe((r, updated));
        } else if h.reading_v8.is_some() || h.personal.is_some() {
            return Err(invalid("缺少原始跨副行为记录"));
        }
        for s in SEATS {
            self.balance[s.index()] += h.delta[&s].0;
        }
        let next = rules.next_dealer(h.dealer, h.winner);
        if next == h.dealer {
            self.repeats += 1;
        } else {
            self.rotations += 1;
            self.repeats = 0;
        }
        self.dealer = Some(next);
        self.previous = h.gold();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Seat::*;

    #[test]
    fn last_dealer_can_repeat_even_after_sixteen_hands() {
        let rules = Rules {
            dealer_continues: true,
            ..Rules::default()
        };
        let mut p = Progress::default();
        let mut h = Hand {
            dealer: B,
            winner: None,
            reading: None,
            reading_v8: None,
            personal: None,
            jin_ding: false,
            delta: per_seat(|_| Points(0)),
        };
        for _ in 0..15 {
            p.record(rules, &h).unwrap();
            h.dealer = p.dealer.unwrap();
        }
        assert_eq!(h.dealer, A);
        h.winner = Some(A);
        h.jin_ding = true;
        h.delta = Seats::from([
            (A, Points(60)),
            (B, Points(-20)),
            (C, Points(-20)),
            (D, Points(-20)),
        ]);
        for n in 1..=3 {
            p.record(rules, &h).unwrap();
            assert_eq!((p.rotations, p.repeats, p.previous), (15, n, Some(A)));
            assert!(!p.finished());
        }
        h.winner = None;
        h.jin_ding = false;
        h.delta = per_seat(|_| Points(0));
        p.record(rules, &h).unwrap();
        assert!(p.finished());
        assert_eq!(p.previous, None);
        assert_eq!(p.balance, [180, -60, -60, -60]);
        assert!(p.record(rules, &h).is_err());
        let ranks = standings([-1, 2, -3, 2]);
        assert_eq!(
            ranks.iter().map(|r| (r.seat, r.rank)).collect::<Vec<_>>(),
            [(B, 1), (D, 1), (A, 3), (C, 4)]
        );
    }
}
