//! 跨副的赛程与积分。每次交庄推进一庄，连续坐庄仍属于同一庄次。
use crate::{
    Result, Rules, invalid,
    model::*,
    score::{Outcome, Points},
    tiles,
};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;

pub(crate) const WIND: usize = SEATS.len() * 4;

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
}
impl Hand {
    pub fn new(dealer: Seat, outcome: &Outcome) -> Self {
        Self {
            dealer,
            winner: outcome.winner,
            jin_ding: outcome.target.jin_ding,
            delta: outcome.delta.clone(),
        }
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

pub(crate) fn standings(balance: [i64; 4]) -> Vec<Standing> {
    let mut rows: Vec<_> = SEATS
        .into_iter()
        .map(|seat| {
            let units = balance[seat.index()];
            let rank = 1 + balance.iter().filter(|&&v| v > units).count();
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
    pub repeats: usize,
    pub balance: [i64; 4],
    pub dealer: Option<Seat>,
    pub previous: Option<Seat>,
}

impl Progress {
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
