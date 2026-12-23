//! 条件结算。输入已计完庄家、番种和来源后的三笔番数，不从番数猜测牌型或出牌概率。
use super::*;
use crate::{RULESET, Rules, parse, score};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    ruleset: String,
    winner: Seat,
    #[serde(default, deserialize_with = "Rules::read_object")]
    rules: Rules,
    #[serde(default)]
    cases: Vec<Case>,
    #[serde(default)]
    enumerate: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Case {
    name: String,
    fan: [u16; 3],
    #[serde(default)]
    wind_hand: bool,
    #[serde(default)]
    previous_jin_ding: Option<Seat>,
    #[serde(default)]
    lai_bonus: bool,
    #[serde(default)]
    closed: Vec<Seat>,
    #[serde(default)]
    kong_only: Vec<Seat>,
    #[serde(default)]
    liable: Vec<Seat>,
    #[serde(default)]
    sure_gain: u16,
    #[serde(default)]
    miss_loss: u16,
}

fn base(fan: [u32; 3], wind: bool) -> [i32; 3] {
    if wind || fan.iter().all(|&n| n >= 10) {
        [100; 3]
    } else if fan.iter().any(|&n| n < 6) {
        [0; 3]
    } else {
        fan.map(score::base)
    }
}

fn gains(fan: [u32; 3], factor: [i32; 3], gold_factor: [i32; 3], wind: bool) -> (i32, [i32; 4]) {
    let total = |f| {
        let b = base(f, wind);
        let m = if b[0] == 100 { gold_factor } else { factor };
        (0..3).map(|i| b[i] * m[i]).sum::<i32>()
    };
    let now = total(fan);
    // 分别增加三笔中的一笔，第四列同时增加三笔。
    let marginal = std::array::from_fn(|i| {
        let next = std::array::from_fn(|j| fan[j] + u32::from(i == 3 || i == j));
        total(next) - now
    });
    (now, marginal)
}

struct Context {
    winner: Seat,
    rules: Rules,
    previous: Option<Seat>,
    lai_bonus: bool,
    closed: [bool; 3],
}

impl Context {
    fn factors(&self, gold: bool, interim: bool) -> [i32; 3] {
        let all = self.closed.into_iter().all(|v| v);
        std::array::from_fn(|i| {
            let s = self.winner.others()[i];
            score::factor(
                self.rules,
                self.lai_bonus,
                gold && (self.previous == Some(self.winner) || self.previous == Some(s)),
                interim,
                self.closed[i],
                all,
            )
        })
    }
}

// 三家各有已开口、未开口未开杠、仅开杠三态。倍率按付款家记录，承包在此后分摊。
fn multipliers(cfg: &Config) -> Value {
    let mut rows = vec![];
    let mut histogram = BTreeMap::<i32, usize>::new();
    let mut interim_histogram = BTreeMap::<i32, usize>::new();
    for mask in 0..27 {
        let states: [usize; 3] = std::array::from_fn(|i| mask / 3usize.pow(i as u32) % 3);
        let closed = states.map(|n| n == 1 || (n == 2 && cfg.rules.closed_by_openings_only));
        for previous in std::iter::once(None).chain(SEATS.map(Some)) {
            for lai_bonus in [false, true] {
                let ctx = Context {
                    winner: cfg.winner,
                    rules: cfg.rules,
                    previous,
                    lai_bonus,
                    closed,
                };
                let interim = ctx.factors(false, true);
                for gold in [false, true] {
                    let factors = ctx.factors(gold, false);
                    for factor in factors {
                        *histogram.entry(factor).or_default() += 1;
                    }
                    for factor in interim {
                        *interim_histogram.entry(factor).or_default() += 1;
                    }
                    if cfg.enumerate {
                        rows.push(
                            json!({"status":states.map(|n|["open","closed","kong_only"][n]),
                            "previous_jin_ding":previous,"lai_bonus":lai_bonus,"jin_ding":gold,
                            "multipliers":factors,"interim":interim}),
                        );
                    }
                }
            }
        }
    }
    let mut out =
        json!({"states":540,"by_payment":histogram,"interim_by_payment":interim_histogram});
    if cfg.enumerate {
        out["rows"] = Value::Array(rows);
    }
    out
}

fn evaluate(c: &Case, cfg: &Config) -> Result<Value> {
    let w = cfg.winner;
    let others = w.others();
    let mut closed = BTreeSet::new();
    if c.name.is_empty()
        || c.closed
            .iter()
            .chain(&c.kong_only)
            .any(|&s| s == w || !closed.insert(s))
        || c.liable.contains(&w)
    {
        return Err(invalid(
            "情景名称不能为空，和牌者不能是付款家，闭口与仅开杠名单不可重复",
        ));
    }
    let liable: BTreeSet<_> = c.liable.iter().copied().collect();
    let is_closed = |s| {
        c.closed.contains(&s) || (cfg.rules.closed_by_openings_only && c.kong_only.contains(&s))
    };
    let ctx = Context {
        winner: w,
        rules: cfg.rules,
        previous: c.previous_jin_ding,
        lai_bonus: c.lai_bonus,
        closed: others.map(is_closed),
    };
    let factors = |gold, interim| ctx.factors(gold, interim);
    let fan = c.fan.map(u32::from);
    let b = base(fan, c.wind_hand);
    let gold = b[0] == 100;
    let m = factors(gold, false);
    let mut payments = per_seat(|_| 0);
    for (i, s) in others.into_iter().enumerate() {
        payments.insert(s, b[i] * m[i]);
    }
    let (gain, increment) = gains(
        fan,
        factors(false, false),
        factors(true, false),
        c.wind_hand,
    );
    let loss = i32::from(c.miss_loss);
    let threshold = (gain > 0).then(|| score::fraction(i32::from(c.sure_gain) + loss, gain + loss));
    let interim = factors(false, true).map(|v| v * 100);
    Ok(
        json!({"case":c,"passes_fan":gain>0,"jin_ding":gold,"base":b,"multipliers":m,
        "payments_before_liability":payments,"delta":score::distribute(w,&payments,&liable),
        "gain":gain,"increment":increment,"break_even":threshold,"interim_payments":interim}),
    )
}

pub(crate) fn payoffs(p: &Value) -> Result<Value> {
    let cfg: Config = parse(p)?;
    if cfg.ruleset != RULESET
        || p.get("cases").is_some_and(|v| {
            v.as_array()
                .is_none_or(|a| a.iter().any(|r| !r.is_object()))
        })
    {
        return Err(invalid("需要当前规则集及具名情景对象"));
    }
    let mut names = BTreeSet::new();
    let cases = cfg
        .cases
        .iter()
        .map(|c| {
            if !names.insert(&c.name) {
                return Err(invalid("情景名称不能重复"));
            }
            evaluate(c, &cfg)
        })
        .collect::<Result<Vec<_>>>()?;
    let mut single = BTreeMap::new();
    let mut common = BTreeMap::new();
    let mut rows = vec![];
    let (mut eligible, mut gold) = (0, 0);
    // 10 代表 10 及以上。这里的组合数不按出现概率加权。
    for a in 0..=10 {
        for b in 0..=10 {
            for c in 0..=10 {
                let fan = [a, b, c];
                let (gain, d) = gains(fan, [1; 3], [1; 3], false);
                eligible += usize::from(gain > 0);
                gold += usize::from(gain == 300);
                *single.entry(d[0]).or_insert(0usize) += 1;
                *common.entry(d[3]).or_insert(0usize) += 1;
                if cfg.enumerate {
                    rows.push(json!({"fan":fan,"base":base(fan,false),"gain":gain,"increment":d}));
                }
            }
        }
    }
    let mut grid = json!({"states":1331,"eligible":eligible,"gold":gold,"single_increment":single,"common_increment":common});
    if cfg.enumerate {
        grid["rows"] = Value::Array(rows);
    }
    Ok(
        json!({"version":VERSION,"ruleset":RULESET,"rules":cfg.rules,"winner":cfg.winner,
        "payers":cfg.winner.others(),"grid":grid,"multipliers":multipliers(&cfg),"cases":cases}),
    )
}
