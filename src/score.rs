use crate::{
    model::*,
    rules::*,
    shape::Shapes,
    tiles::{RED, Tile},
};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Deserialize)]
struct Rational {
    num: i64,
    den: i64,
}

/// 单位为六分之一分。
#[derive(Copy, Clone, Deserialize, Debug, PartialEq, Eq)]
#[serde(try_from = "Rational")]
pub(crate) struct Points(pub i64);

impl TryFrom<Rational> for Points {
    type Error = &'static str;
    fn try_from(q: Rational) -> std::result::Result<Self, Self::Error> {
        if q.den <= 0 || 6 % q.den != 0 {
            return Err("结算分母须整除 6");
        }
        q.num.checked_mul(6 / q.den).map(Self).ok_or("结算越界")
    }
}
impl Serialize for Points {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        let factor = [6, 3, 2, 1].into_iter().find(|v| self.0 % v == 0).unwrap();
        json!({"num":self.0/factor,"den":6/factor}).serialize(s)
    }
}

#[derive(Serialize)]
pub(crate) struct Outcome {
    pub kind: &'static str,
    pub winner: Option<Seat>,
    pub source: Option<Source>,
    pub delta: Seats<Points>,
    // 评测和模拟共用同一座位的结算口径。模拟明细仍只输出四家最终净分。
    #[serde(skip)]
    pub target: SeatResult,
}

#[derive(Serialize)]
pub(crate) struct SeatResult {
    #[serde(skip)]
    pub seat: Seat,
    pub winner: Option<Seat>,
    pub source: Option<Source>,
    pub jin_ding: bool,
    pub net: Points,
    pub hu_delta: Points,
    pub liability: Vec<Value>,
}

impl Outcome {
    // 评测与模拟只计一次终局净额。保留结算摘要，排除明细及终局亮手。
    pub(crate) fn read(result: &Value, seat: Seat) -> crate::Result<Self> {
        let delta: Seats<Points> = crate::parse(&result["delta"])?;
        if delta.len() != 4 || delta.values().map(|p| p.0).sum::<i64>() != 0 {
            return Err(crate::error("UNBALANCED", "四家结算不守恒"));
        }
        let winner: Option<Seat> = crate::parse(&result["winner"])?;
        let source: Option<Source> = crate::parse(&result["source"])?;
        let kind = if winner.is_some() {
            "hu"
        } else {
            "huang_zhuang"
        };
        let hu = result["entries"]
            .as_array()
            .and_then(|entries| entries.iter().find(|e| e["kind"] == "hu"));
        if result["kind"] != kind
            || winner.is_some() != source.is_some()
            || winner.is_some() != hu.is_some()
        {
            return Err(crate::error("INVALID_OUTCOME", "和牌记录与结算不一致"));
        }
        let mut target = SeatResult {
            seat,
            winner,
            source,
            net: delta[&seat],
            hu_delta: Points(0),
            jin_ding: false,
            liability: vec![],
        };
        if let Some(entry) = hu {
            target.hu_delta = crate::parse(&entry["delta"][seat.name()])?;
            target.jin_ding = entry["jin_ding"] == true;
            target.liability = entry["liability"]
                .as_array()
                .ok_or_else(|| crate::error("INVALID_OUTCOME", "缺少承包记录"))?
                .iter()
                .filter(|l| l["seat"] == seat.name())
                .cloned()
                .collect();
        }
        Ok(Self {
            kind,
            winner,
            source,
            delta,
            target,
        })
    }
}

pub(crate) fn base(fan: u32) -> i32 {
    match fan {
        0..=5 => 0,
        6 => 10,
        7 => 20,
        8 => 40,
        9 => 60,
        _ => 80,
    }
}
pub(crate) fn fraction(n: i32, d: i32) -> Value {
    let (mut a, mut b) = (n.abs(), d);
    while b != 0 {
        (a, b) = (b, a % b)
    }
    json!({"num":n/a,"den":d/a})
}

#[derive(Default, Clone)]
pub(crate) struct Obligations {
    // 键为潜在清一色和牌者，值为未履行下雨义务的选手。
    pub missed: Seats<BTreeSet<Seat>>,
    pub rain_done: BTreeSet<(Seat, Seat)>,
    // 本张刚好履行并结束的一次性下雨义务，仅本次舍牌响应窗口有效。
    pub rain_met: BTreeSet<Seat>,
    // 留皮责任可以补救，本副曾经漏推的事实始终保留。
    pub tui_jin: BTreeSet<Seat>,
    pub missed_push: BTreeSet<Seat>,
}
pub(crate) struct Evidence<'a> {
    pub hands: &'a Seats<Vec<Tile>>,
    pub obligations: &'a Obligations,
}
pub(crate) fn rain(p: &Position, target: Seat) -> Option<(Seat, u8)> {
    let m = p
        .groups(target)
        .iter()
        .filter(|m| m.open())
        .take(if p.legacy() { 3 } else { 4 })
        .collect::<Vec<_>>();
    if m.len() < 3 {
        return None;
    }
    let suit = m[0].tiles.first()?.suit();
    (suit < 3 && m.iter().all(|g| g.tiles.iter().all(|t| t.suit() == suit)))
        .then_some((m[2].from?, suit))
}

// 只从出牌者可见的明牌和本人时限记录判断，不借用其他玩家的履约历史。
pub(crate) fn rain_duty(p: &Position, from: Seat, target: Seat) -> Option<u8> {
    let (supplier, suit) = rain(p, target)?;
    (supplier != from && !p.xia_yu_done.contains(&target)).then_some(suit)
}

// 四组同色明牌，普通同色舍牌被单钓时一定是清一色。加杠不是向牌河舍牌。
pub(crate) fn protected_discard(p: &Position, from: Seat, target: Seat, tile: Tile) -> bool {
    !p.rules.legacy_rain
        && p.openings(target) == 4
        && rain_duty(p, from, target) == Some(tile.suit())
        && p.mapping().is_some_and(|m| !m.special(tile))
}

#[derive(Clone, Default)]
struct Fan {
    total: u32,
    items: Vec<Value>,
}
impl Fan {
    fn add(&mut self, k: &str, n: u32) {
        if n != 0 {
            self.items.push(json!({"kind":k,"fan":n}));
            self.total += n
        }
    }
    fn fixed(&mut self, p: &Position, s: Seat, small: bool) {
        if small && p.dealer == Some(s) {
            self.add("dealer", 1)
        }
        self.add("open_meld", p.openings(s) as u32);
        for m in p.groups(s) {
            match m.kind {
                Kind::AnGang => self.add("an_gang", 2),
                Kind::DianGang => self.add("dian_gang", 1),
                Kind::JiaGang => self.add("jia_gang", 1),
                _ => (),
            }
        }
        for &t in p.single(s) {
            if p.lai == Some(t) {
                self.add("lai", 2)
            } else {
                self.add("pi", if t == RED { 1 } else { p.rules.pi_fan.into() })
            }
        }
    }
}
pub(crate) fn fixed_fan(p: &Position, s: Seat) -> u32 {
    let mut fan = Fan::default();
    fan.fixed(p, s, false);
    fan.total
}
// M16 行牌中按配置决定是否计庄家 1 番，不推测硬和、来牌来源或和牌番种。
// 和牌结算时仍由 Fan::fixed 按大小和另行决定是否计庄家番。
pub(crate) fn push_fan(p: &Position, s: Seat) -> u32 {
    fixed_fan(p, s) + u32::from(p.rules.tui_jin_dealer && p.dealer == Some(s))
}

pub(crate) fn push_obligation(p: &Position, s: Seat, held_pi: usize) -> bool {
    if held_pi == 0 {
        return false;
    }
    let fixed = SEATS.map(|x| push_fan(p, x));
    s.others().into_iter().any(|a| {
        (p.legacy() || p.openings(a) > 0)
            && a.others()
                .into_iter()
                .all(|b| fixed[a.index()] + fixed[b.index()] >= 10)
    }) && has_shortfall(fixed)
}

pub(crate) fn known_push(p: &Position, s: Seat, held: usize) -> bool {
    held > 0
        && (!p.rules.tui_jin_dealer || p.dealer.is_some())
        && SEATS
            .iter()
            .all(|&x| p.complete("melds", x) && p.complete("singles", x))
        && push_obligation(p, s, held)
}

// 六对都达标，等价于最低两家合计已达 6 番。
fn has_shortfall(mut fixed: [u32; 4]) -> bool {
    fixed.sort_unstable();
    fixed[0] + fixed[1] < 6
}

pub(crate) fn push_shortfall(p: &Position) -> bool {
    has_shortfall(SEATS.map(|s| push_fan(p, s)))
}

// 版本 1、2 只追究参与缺番组合的留皮者。
pub(crate) fn legacy_push_liability(p: &Position, s: Seat) -> bool {
    let own = push_fan(p, s);
    s.others()
        .into_iter()
        .any(|other| own + push_fan(p, other) < 6)
}

pub(crate) struct Judgment {
    pub summary: Value,
    pub full: Value,
}
impl Judgment {
    pub fn can_hu(&self) -> bool {
        self.summary["can_hu"] == true
    }
    pub fn rejected(src: Source, code: &str) -> Self {
        let r = json!({"source":src,"can_hu":false,"reasons":[{"code":code}]});
        Self {
            summary: r.clone(),
            full: r,
        }
    }
    fn rank(&self, w: Seat) -> (u8, i64, bool, bool, i64) {
        (
            match self.summary["can_hu"].as_bool() {
                Some(true) => 2,
                None => 1,
                _ => 0,
            },
            self.full["settlement"]["delta"][w.name()]["num"]
                .as_i64()
                .unwrap_or(0),
            self.summary["jin_ding"] == true,
            self.full["hard"] == true,
            self.full["self_fan"].as_i64().unwrap_or(0),
        )
    }
}

pub(crate) fn judge(
    p: &Position,
    w: Seat,
    tile: Tile,
    src: Source,
    shapes: &Shapes,
    guo_shui: Option<GuoShui>,
    evidence: Option<&Evidence>,
) -> Judgment {
    let no = |code| Judgment::rejected(src, code);
    if p.rules.tui_jin_stop_hu && p.tui_jin_missed && p.seat() == Some(w) {
        return no("TUI_JIN_STOP_HU");
    }
    if src.from.is_some() && p.lai == Some(tile) {
        return no("LAI_NOT_CLAIMABLE");
    }
    if shapes.pi {
        return no("PI_IN_HAND");
    }
    if !shapes.formed {
        return no("INVALID_SHAPE");
    }
    if p.openings(w) == 0 {
        return no("NOT_OPENED");
    }
    if shapes.legal.is_empty() {
        return no("INVALID_PAIR");
    }
    // 抢杠始终豁免过水、见字和，计番方式只影响加番与全求人资格。
    let zi_mo = p.rules.adds_zi_mo(src.kind)
        || (src.kind == Origin::QiangGang && p.replay_version == Some(1));
    let discard = src.kind == Origin::DianPao;
    if discard && shapes.peng_peng_all_wait && p.rules.limits_all_wait(p.openings(w)) {
        return no("PENG_PENG_HU_SELF_DRAW_ONLY");
    }
    if discard && guo_shui == Some(GuoShui::Blocked) {
        return no("GUO_SHUI_BLOCKED");
    }
    let require_gold = discard && guo_shui == Some(GuoShui::JinDingOnly);
    let mut best = None;
    let mut alternatives = vec![];
    for shape in &shapes.legal {
        let mut patterns = shape.patterns.clone();
        match src.kind {
            Origin::QiangGang => patterns.push("qiang_gang"),
            Origin::GangShangHua => patterns.push("gang_shang_hua"),
            Origin::HaiDi => patterns.push("hai_di"),
            _ => (),
        }
        if p.rules.quan_qiu_ren_da_hu && p.quan_qiu_ren(w, src.kind) {
            patterns.push("quan_qiu_ren");
        }
        let small = patterns.is_empty();
        if small && shapes.lai_count > 1 {
            continue;
        }
        let wind = patterns.contains(&"feng_yi_se");
        let mut own = Fan::default();
        if !wind {
            for (i, name) in patterns.iter().enumerate() {
                own.add(name, if i == 0 { 3 } else { 1 })
            }
        }
        if zi_mo {
            own.add("zi_mo", 1)
        }
        if shape.hard {
            own.add("hard", 1)
        }
        own.fixed(p, w, small);
        let mut missing = vec![];
        for key in ["melds", "singles"] {
            for s in SEATS {
                if !p.complete(key, s) {
                    missing.push(format!("{key}.{s:?}"))
                }
            }
        }
        if small && p.dealer.is_none() {
            missing.push("dealer".to_owned())
        }
        let mut fan_by_seat = json!({});
        let mut reasons = vec![];
        let mut amounts = Seats::new();
        let mut uncertain = false;
        let mut all_ten = true;
        let mut known_below_ten = false;
        let mut all_known = true;
        for s in w.others() {
            let mut f = own.clone();
            f.fixed(p, s, small);
            if src.from == Some(s) && !zi_mo {
                f.add("dian_pao", 1)
            }
            let known = p.complete("singles", w)
                && p.complete("singles", s)
                && p.complete("melds", s)
                && (!small || p.dealer.is_some());
            all_known &= known;
            fan_by_seat[s.name()] = if known && !wind {
                json!(f.total)
            } else {
                Value::Null
            };
            if !wind && f.total < 6 {
                if known {
                    reasons.push(
                        json!({"code":"INSUFFICIENT_FAN","seat":s,"fan":f.total,"required":6}),
                    )
                } else {
                    uncertain = true
                }
            }
            all_ten &= f.total >= 10;
            known_below_ten |= known && f.total < 10;
            amounts.insert(s, f);
        }
        let gold = wind || all_ten;
        if require_gold && !gold && reasons.is_empty() {
            if known_below_ten {
                reasons.push(json!({"code":"GUO_SHUI_JIN_DING_ONLY"}));
            } else {
                uncertain = true;
            }
        }
        let ok = if !reasons.is_empty() {
            Some(false)
        } else if uncertain {
            None
        } else {
            Some(true)
        };
        let mut summary = json!({"source":src,"can_hu":ok,"fan_by_seat":fan_by_seat});
        if !reasons.is_empty() {
            summary["reasons"] = json!(reasons)
        }
        if uncertain {
            summary["missing"] = json!(missing)
        }
        if gold {
            summary["jin_ding"] = json!(true)
        }
        let mut full = summary.clone();
        full["size"] = json!(if small { "xiao_hu" } else { "da_hu" });
        full["patterns"] = json!(patterns);
        full["hard"] = json!(shape.hard);
        if !shape.replacements.is_empty() {
            full["replacements"] = json!(
                shape
                    .replacements
                    .iter()
                    .map(|t| json!({"tile":p.lai,"as":t}))
                    .collect::<Vec<_>>()
            )
        }
        full["opened"] = json!(true);
        full["open_meld_count"] = json!(p.openings(w));
        full["items"] = json!(own.items);
        full["self_fan"] = if wind || !p.complete("singles", w) || (small && p.dealer.is_none()) {
            Value::Null
        } else {
            json!(own.total)
        };
        if (gold || !all_known) && p.previous_jin_ding.is_none() {
            missing.push("previous_jin_ding".to_owned())
        }
        full["settlement"] = Value::Null;
        if ok == Some(true) && missing.is_empty() {
            let mut liabilities = vec![];
            let mut rain_exempt = None;
            let mut charge = |s: Seat, k: &str, why: &str| {
                liabilities.push((s, json!({"seat":s,"kind":k,"reason":why})))
            };
            if let Some(s) = src.from {
                if src.kind == Origin::QiangGang {
                    charge(s, "cheng_bao", "qiang_gang")
                }
                if p.check_quan_qiu_ren_liability(w, src.kind, tile) {
                    // 逐轮下雨可直接从明牌判定。一次性时限须有本张仍在履约的证据。
                    if discard
                        && patterns.contains(&"qing_yi_se")
                        && protected_discard(p, s, w, tile)
                        && (!p.rules.xia_yu_duration.finished(RainAction::Met)
                            || evidence.is_some_and(|ev| ev.obligations.rain_met.contains(&w)))
                    {
                        rain_exempt = Some(s);
                    } else if let Some(ev) = evidence {
                        if !p.rules.all_jiang(p.mapping().unwrap(), &ev.hands[&s], tile) {
                            charge(s, "cheng_bao", "quan_qiu_ren")
                        }
                    } else {
                        missing.push("quan_qiu_ren_exemption".into())
                    }
                }
            }
            if patterns.contains(&"qing_yi_se") && p.openings(w) >= 3 {
                if let Some((from, _)) = rain(p, w) {
                    charge(from, "cheng_bao", "qing_yi_se");
                    if let Some(ev) = evidence {
                        if let Some(missed) = ev.obligations.missed.get(&w) {
                            for &s in missed {
                                charge(s, "pei_bao", "xia_yu")
                            }
                        }
                    } else {
                        missing.push("xia_yu_history".into())
                    }
                } else {
                    missing.push("third_opening_from".into())
                }
            }
            if let Some(ev) = evidence {
                for &s in &ev.obligations.tui_jin {
                    if s != w {
                        charge(s, "cheng_bao", "tui_jin")
                    }
                }
            }
            if missing.is_empty() {
                full["settlement"] = settle(p, w, &amounts, wind, gold, liabilities);
                if let Some(s) = rain_exempt {
                    full["settlement"]["rain_exempt"] = json!(s);
                }
            }
        }
        if !missing.is_empty() {
            full["missing"] = json!(missing)
        }
        let current = Judgment { summary, full };
        if best
            .as_ref()
            .is_none_or(|b: &Judgment| current.rank(w) > b.rank(w))
        {
            if let Some(old) = best.replace(current) {
                alternatives.push(old.full);
            }
        } else {
            alternatives.push(current.full);
        }
    }
    let mut selected = best.unwrap_or_else(|| no("TOO_MANY_LAI"));
    if !alternatives.is_empty() {
        selected.full["alternatives"] = Value::Array(alternatives)
    }
    selected
}

// 途中结算只按所选的癞子和未开口倍数计算，不产生跨副的和牌金顶。
pub(crate) fn closed_for_multiplier(p: &Position, seat: Seat) -> bool {
    if p.rules.closed_by_openings_only {
        p.openings(seat) == 0
    } else {
        p.groups(seat).is_empty() && p.single(seat).is_empty()
    }
}

pub(crate) fn multiplier(p: &Position, w: Seat, s: Seat, gold: bool, interim: bool) -> i32 {
    let prev = p.previous_jin_ding.flatten();
    factor(
        p.rules,
        p.lai.is_some_and(|t| t.suit() == 3 || t.is_jiang()),
        gold && (prev == Some(w) || prev == Some(s)),
        interim,
        closed_for_multiplier(p, s),
        w.others().into_iter().all(|x| closed_for_multiplier(p, x)),
    )
}

// 牌理枚举和真实结算共用同一套倍数。连金、反金与将癞或风癞只翻一次。
pub(crate) fn factor(
    rules: Rules,
    lai_bonus: bool,
    repeat_or_reverse: bool,
    interim: bool,
    closed: bool,
    all_closed: bool,
) -> i32 {
    let mode = rules.interim_multiplier;
    if interim && mode == InterimMultiplier::None {
        return 1;
    }
    let extra = lai_bonus || (!interim && repeat_or_reverse);
    let bonus = if extra { 2 } else { 1 };
    if interim && mode == InterimMultiplier::Lai {
        return bonus;
    }
    let penalty = if all_closed {
        4
    } else if closed {
        2
    } else {
        1
    };
    if rules.stack_multipliers {
        bonus * penalty
    } else {
        bonus.max(penalty)
    }
}

pub(crate) fn interim(p: &Position, w: Seat, kind: &str) -> Value {
    let mut payments = per_seat(|_| 0);
    let mut lines = vec![];
    for s in w.others() {
        let factor = multiplier(p, w, s, true, true);
        let amount = 100 * factor;
        payments.insert(s, amount);
        lines.push(json!({"seat":s,"base":fraction(100,1),"fan":null,"items":[],"amount":fraction(amount,1),"multiplier":factor}));
    }
    let delta = distribute(w, &payments, &BTreeSet::new());
    json!({"kind":kind,"seat":w,"jin_ding":true,"lines":lines,"liability":[],"delta":delta})
}

fn settle(
    p: &Position,
    w: Seat,
    amounts: &Seats<Fan>,
    wind: bool,
    gold: bool,
    liabilities: Vec<(Seat, Value)>,
) -> Value {
    let mut lines = Vec::new();
    let mut payments = per_seat(|_| 0);
    for (&s, f) in amounts {
        let base = if gold { 100 } else { base(f.total) };
        let multiplier = multiplier(p, w, s, gold, false);
        let amount = base * multiplier;
        payments.insert(s, amount);
        lines.push(json!({"seat":s,"items":f.items,"fan":if wind{None}else{Some(f.total)},"base":fraction(base,1),"multiplier":multiplier,"amount":fraction(amount,1)}))
    }
    let payers = liabilities.iter().map(|(s, _)| *s).collect();
    let delta = distribute(w, &payments, &payers);
    json!({"kind":"hu","seat":w,"jin_ding":gold,"lines":lines,"liability":liabilities.into_iter().map(|(_,x)|x).collect::<Vec<_>>(),"delta":delta})
}

pub(crate) fn distribute(w: Seat, payments: &Seats<i32>, payers: &BTreeSet<Seat>) -> Seats<Value> {
    let total = payments.values().sum();
    per_seat(|s| {
        if s == w {
            fraction(total, 1)
        } else if payers.is_empty() {
            fraction(-payments[&s], 1)
        } else if payers.contains(&s) {
            fraction(-total, payers.len() as i32)
        } else {
            fraction(0, 1)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Seat::*;
    use crate::tiles::RED;
    #[test]
    fn fractional_points_stay_exact() {
        let cases = [
            (0, 1, 0),
            (1, 6, 1),
            (-2, 3, -4),
            (5, 2, 15),
            (-50, 1, -300),
        ];
        for (num, den, units) in cases {
            let q = json!({"num":num,"den":den});
            let points: Points = crate::parse(&q).unwrap();
            assert_eq!(points, Points(units));
            assert_eq!(json!(points), q);
        }
        for den in [0, 4, -2] {
            assert!(crate::parse::<Points>(&json!({"num":1,"den":den})).is_err());
        }
    }

    #[test]
    fn r14_r18_exact_payments() {
        let delta = distribute(
            A,
            &Seats::from([(B, 40), (C, 60), (D, 60)]),
            &BTreeSet::from([B, C, D]),
        );
        assert_eq!(delta[&A], fraction(160, 1));
        for s in [B, C, D] {
            assert_eq!(delta[&s], json!({"num":-160,"den":3}))
        }
        let single = distribute(
            A,
            &Seats::from([(B, 60), (C, 60), (D, 60)]),
            &BTreeSet::from([D]),
        );
        assert_eq!(single[&D], fraction(-180, 1));
    }
    #[test]
    fn m16_red_counts_for_push_and_all_pairs_must_reach_six() {
        let mut p = Position {
            lai: Some(Tile(13)),
            singles: Seats::from([
                (A, vec![Tile(13); 4]),
                (B, vec![Tile(11); 3]),
                (C, vec![RED; 2]),
                (D, vec![Tile(12); 3]),
            ]),
            ..Default::default()
        };
        assert!(!push_obligation(&p, C, 1));
        p.melds.insert(
            A,
            vec![Meld {
                kind: Kind::Peng,
                tiles: vec![Tile(0); 3],
                from: Some(D),
                take: Some(Tile(0)),
            }],
        );
        assert!(push_obligation(&p, C, 1));
        assert!(!push_obligation(&p, C, 0));
        p.singles.get_mut(&C).unwrap().push(RED);
        assert!(!push_obligation(&p, C, 1));
    }
    #[test]
    fn closed_and_interim_multiplier_rules() {
        let mut p = Position {
            lai: Some(Tile(13)),
            singles: Seats::from([(B, vec![RED])]),
            ..Default::default()
        };
        let amount = |p: &Position| interim(p, A, "shi_gang")["delta"]["A"].clone();
        assert_eq!(amount(&p), fraction(300, 1));
        p.rules.interim_multiplier = InterimMultiplier::Lai;
        assert_eq!(amount(&p), fraction(600, 1));
        p.rules.interim_multiplier = InterimMultiplier::LaiAndClosed;
        assert_eq!(amount(&p), fraction(1000, 1));
        assert_eq!(multiplier(&p, A, C, false, false), 4);
        p.rules.closed_by_openings_only = true;
        assert_eq!(multiplier(&p, A, C, false, false), 8);
        assert_eq!(amount(&p), fraction(2400, 1));
        p.rules.stack_multipliers = false;
        assert_eq!(multiplier(&p, A, C, false, false), 4);
        assert_eq!(amount(&p), fraction(1200, 1));
    }

    #[test]
    fn m13_m14_m17_multipliers() {
        let mut p = Position {
            lai: Some(Tile(14)),
            previous_jin_ding: Some(Some(B)),
            singles: per_seat(|_| vec![RED]),
            ..Default::default()
        };
        let fan = Seats::from([
            (B, Fan::default()),
            (C, Fan::default()),
            (D, Fan::default()),
        ]);
        let delta = |p: &Position| settle(p, A, &fan, true, true, vec![])["delta"].clone();
        assert_eq!(delta(&p)["A"], fraction(400, 1));
        p.previous_jin_ding = Some(Some(A));
        assert_eq!(delta(&p)["A"], fraction(600, 1));
        p.lai = Some(Tile(13));
        assert_eq!(delta(&p)["A"], fraction(600, 1));
        p.singles.clear();
        p.lai = Some(Tile(14));
        p.previous_jin_ding = Some(None);
        assert_eq!(delta(&p)["A"], fraction(1200, 1));
    }
}
