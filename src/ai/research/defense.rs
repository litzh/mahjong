//! 8.3 只从出牌者视角研究止损。第一批样本探测响应，另一批配对续打复核。
//! 不向选牌函数传入真实对局、牌墙种子或其他玩家的私有状态。
use super::*;
use crate::ai::{Candidate, Reason, sampling::Sampler, simulation, wuhan};
use crate::{invalid, parse, score, tiles::Tile, validation};
use serde::Deserialize;

pub(super) const SMALL: i64 = 40 * 6;
pub(super) const LARGE: i64 = 100 * 6;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Policy {
    #[default]
    Standard,
    Attack,
    Fold,
    SmallRaw,
    Small,
    Feed,
}

pub(super) fn samples() -> usize {
    48
}

pub(super) fn check(n: usize) -> Result<()> {
    if !(8..=256).contains(&n) {
        return Err(invalid("防守响应采样须为 8 至 256 组"));
    }
    Ok(())
}

#[derive(Default)]
struct Risk {
    wins: usize,
    cheap: usize,
    free: usize,
    heavy: usize,
    claims: usize,
    gold: usize,
    // 风一色无数字番数，保留分母。
    fan_count: usize,
    fan_total: u64,
    paid: i64,
}

impl Risk {
    fn report(&self, n: usize) -> Value {
        json!({"wins":self.wins,"win_rate": self.wins as f64/n as f64,
            "cheap":self.cheap,"free":self.free,"heavy":self.heavy,"jin_ding":self.gold,
            "claims":self.claims,"fan_count":self.fan_count,
            "mean_fan":(self.fan_count>0).then(||self.fan_total as f64/self.fan_count as f64),
            "mean_paid_on_hit":stats::mean(self.paid,self.wins),"expected_paid":stats::mean(self.paid,n)})
    }
}

struct Row<'a> {
    tile: Tile,
    candidate: &'a Candidate,
    risk: Seats<Risk>,
    safe: bool,
}

impl Row<'_> {
    fn sum(&self, get: impl Fn(&Risk) -> usize) -> usize {
        self.risk.values().map(get).sum()
    }
    fn paid(&self) -> i64 {
        self.risk.values().map(|r| r.paid).sum()
    }
    fn facts(&self) -> &crate::ai::Facts {
        self.candidate.facts.as_ref().unwrap()
    }
    fn report(&self, n: usize) -> Value {
        let by_seat: Seats<_> = self.risk.iter().map(|(&s, r)| (s, r.report(n))).collect();
        json!({"tile":self.tile,"eligible":self.safe,"shanten":self.facts().shanten,
            "unseen":self.facts().unseen_total,"by_seat":by_seat,
            "expected_paid":stats::mean(self.paid(),n),"hits":self.sum(|r|r.wins),
            "cheap":self.sum(|r|r.cheap),"heavy":self.sum(|r|r.heavy)})
    }

    fn probe(&mut self, mut g: Game, seat: Seat, seed: &str) -> Result<()> {
        g.step_with(|_, _, _| Ok(self.candidate.action.clone()))?;
        let response = g.step_with(|game, s, _| simulation::peer_response(game, s, seed))?;
        if response["rejected"]
            .as_object()
            .is_some_and(|m| !m.is_empty())
        {
            return Err(error("REJECTED_RESPONSE", "防守采样中有无效响应"));
        }
        if response["chosen"].is_null() {
            return Ok(());
        }
        let w: Seat = parse(&response["chosen"]["seat"])?;
        let r = self.risk.get_mut(&w).unwrap();
        if !g.ended() {
            r.claims += 1;
            return Ok(());
        }
        let result = Outcome::read(&response["outcome"], seat)?.target;
        let cost = -result.hu_delta.0;
        r.wins += 1;
        r.gold += usize::from(result.jin_ding);
        r.cheap += usize::from(cost <= SMALL);
        r.free += usize::from(cost == 0);
        r.heavy += usize::from(cost >= LARGE);
        r.paid += cost;
        if let Some(fan) = response["outcome"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["kind"] == "hu")
            .and_then(|e| e["lines"].as_array())
            .and_then(|lines| lines.iter().find(|l| l["seat"] == seat.name()))
            .and_then(|line| line["fan"].as_u64())
        {
            r.fan_count += 1;
            r.fan_total += fan;
        }
        Ok(())
    }
}

#[derive(Clone, Serialize)]
pub(super) struct Pick {
    pub tile: Tile,
    pub target: Option<Seat>,
}

impl Pick {
    pub fn action(&self) -> Action {
        Action::Discard { tile: self.tile }
    }
}

#[derive(Serialize)]
pub(super) struct Plan {
    pub standard: Pick,
    attack: Pick,
    fold: Pick,
    pub small_raw: Option<Pick>,
    pub small: Option<Pick>,
    pub feed: Option<Pick>,
    pub response_trials: usize,
    pub samples: usize,
    pub review_pairs: usize,
    pub truncated: bool,
    review: Option<Value>,
    pub shanten: i8,
    detail: Value,
}

impl Plan {
    pub fn pick(&self, policy: Policy) -> &Pick {
        match policy {
            Policy::Standard => &self.standard,
            Policy::Attack => &self.attack,
            Policy::Fold => &self.fold,
            Policy::SmallRaw => self.small_raw.as_ref().unwrap_or(&self.standard),
            Policy::Small => self.small.as_ref().unwrap_or(&self.standard),
            Policy::Feed => self.feed.as_ref().unwrap_or(&self.standard),
        }
    }
}

// 只选择能比原舍牌更容易点给指定一家、且本人预期实付较小的牌。
// 估计出的其他家截和、误放大炮均进入支出，不能只数命中目标的次数。
fn cheap(rows: &[Row<'_>], base: &Row<'_>, n: usize) -> Option<Pick> {
    let mut best = 0;
    let mut pick = None;
    for r in rows.iter().filter(|r| r.safe && r.tile != base.tile) {
        if r.sum(|x| x.wins) <= base.sum(|x| x.wins)
            || r.sum(|x| x.heavy) > base.sum(|x| x.heavy)
            || r.sum(|x| x.cheap) <= base.sum(|x| x.cheap)
        {
            continue;
        }
        for (&s, t) in &r.risk {
            if t.cheap < n.div_ceil(48)
                || t.cheap <= base.risk[&s].cheap
                || t.paid > SMALL * t.wins as i64
            {
                continue;
            }
            // 把一次及早结束按避免 60 分支出初筛，最后由另一批续局估计净收益。
            let saved = 60 * 6 * (r.sum(|x| x.cheap) - base.sum(|x| x.cheap)) as i64 + base.paid()
                - r.paid();
            let value = saved.min(
                60 * 6 * (t.cheap - base.risk[&s].cheap) as i64 - (t.paid - base.risk[&s].paid),
            );
            if value > best {
                best = value;
                pick = Some(Pick {
                    tile: r.tile,
                    target: Some(s),
                });
            }
        }
    }
    pick
}

fn feed(rows: &[Row<'_>], base: &Row<'_>, p: &Position, seat: Seat, n: usize) -> Option<Pick> {
    let table = wuhan::Table::new(p);
    let mut low = vec![];
    let mut high = vec![];
    // 假设吃碰后增加一口，再以普通硬自摸比较我的支付额。未够番不当作零成本和牌。
    for s in seat.others() {
        let before = table.payment(p, s, seat);
        if p.openings(s) >= 3 || before >= 100 || score::rain(p, s).is_some() {
            high.push(s);
            continue;
        }
        let fixed = score::fixed_fan(p, s) + 1;
        let fan = |x| {
            fixed
                + score::fixed_fan(p, x)
                + 2
                + u32::from(p.dealer == Some(x) || p.dealer == Some(s))
        };
        let min = s.others().map(fan).into_iter().min().unwrap();
        let amount = score::base(fan(seat)) * score::multiplier(p, s, seat, false, false);
        if (6..10).contains(&min) && amount <= 60 {
            low.push(s)
        } else if min >= 10 || amount >= 100 {
            high.push(s)
        }
    }
    if high.is_empty() {
        return None;
    }
    let mut best = 0;
    let mut choice = None;
    for r in rows.iter().filter(|r| r.safe && r.tile != base.tile) {
        if r.paid() > base.paid() || r.sum(|t| t.heavy) > base.sum(|t| t.heavy) {
            continue;
        }
        let danger = |row: &Row<'_>| {
            high.iter()
                .map(|s| row.risk[s].claims + row.risk[s].wins)
                .sum::<usize>()
        };
        if danger(r) > danger(base) {
            continue;
        }
        for &s in &low {
            let gain = r.risk[&s].claims.saturating_sub(base.risk[&s].claims);
            if gain >= 2.max(n.div_ceil(10)) && gain > best {
                best = gain;
                choice = Some(Pick {
                    tile: r.tile,
                    target: Some(s),
                });
            }
        }
    }
    choice
}

pub(super) fn analyze(
    input: &DecisionInput<'_>,
    eval: &Evaluation,
    selected: &Action,
    bot_seed: &str,
    n: usize,
    details: bool,
) -> Result<Option<Plan>> {
    let Action::Discard { tile: original } = *selected else {
        return Ok(None);
    };
    let p = input.position;
    let me = input.seat;
    let left = p.wall_left.unwrap();
    if p.phase != Some(Phase::Turn)
        || input.legal_actions.contains(&Action::Hu)
        || eval.search.as_ref().is_some_and(|s| s.fallback.is_some())
        || !me.others().iter().any(|&s| p.openings(s) > 0)
    {
        return Ok(None);
    }
    let mut rows = vec![];
    for c in &eval.candidates {
        let Action::Discard { tile } = c.action else {
            continue;
        };
        let Some(f) = &c.facts else { return Ok(None) };
        if f.live_waits.unwrap_or(0) > 0 {
            return Ok(None);
        }
        let safe = !c
            .reasons
            .iter()
            .any(|r| matches!(r, Reason::MissRain | Reason::RetainPiRisk))
            && f.tactics.as_ref().is_some_and(|t| !t.feeds_or_liable());
        rows.push(Row {
            tile,
            candidate: c,
            safe,
            risk: me.others().map(|s| (s, Risk::default())).into(),
        });
    }
    let Some(shanten) = rows.iter().map(|r| r.facts().shanten).min() else {
        return Ok(None);
    };
    let rain = me.others().iter().any(|&s| score::rain(p, s).is_some());
    if rows.len() < 2
        || !rows.iter().any(|r| r.safe && r.tile != original)
        || (!rain && (left > 58 || (shanten < 2 && left > 42)))
    {
        return Ok(None);
    }
    let sampler = Sampler::peers(p.clone())?;
    let seq = crate::ai::decision_stream(input.rev, me)?;
    let seed = tiles::derive_seed(&tiles::derive_seed(bot_seed, 0x5354_4f50_4c4f_5353)?, seq)?;
    for i in 0..n {
        let root = sampler.draw(&seed, i as u32)?;
        let play = tiles::derive_seed(&seed, 0x4143_544e_0000_0000 | i as u64)?;
        for row in &mut rows {
            row.probe(root.clone(), me, &play)?;
        }
    }
    let base = rows.iter().find(|r| r.tile == original).unwrap();
    let plain = |r: &Row<'_>| Pick {
        tile: r.tile,
        target: None,
    };
    let eligible = || rows.iter().filter(|r| r.safe || r.tile == original);
    let attack = eligible()
        .min_by_key(|r| {
            (
                r.facts().shanten,
                std::cmp::Reverse(r.facts().unseen_total),
                r.tile != original,
            )
        })
        .unwrap();
    let fold = eligible()
        .min_by_key(|r| {
            (
                r.paid(),
                r.sum(|t| t.heavy),
                r.sum(|t| t.wins),
                r.tile != original,
                r.facts().shanten,
            )
        })
        .unwrap();
    let proposal = cheap(&rows, base, n);
    let mut plan = Plan {
        standard: plain(base),
        attack: plain(attack),
        fold: plain(fold),
        small_raw: proposal.clone(),
        small: None,
        feed: feed(&rows, base, p, me, n),
        response_trials: rows.len() * n,
        samples: n,
        review_pairs: 0,
        truncated: false,
        review: None,
        shanten,
        detail: if details {
            json!(rows.iter().map(|r| r.report(n)).collect::<Vec<_>>())
        } else {
            Value::Null
        },
    };
    if let Some(pick) = proposal {
        let mut nets = [0i64; 2];
        let mut worst = 0;
        let count = eval.profile.budget.samples;
        for i in 0..count {
            let root = sampler.draw(&seed, (n + i) as u32)?;
            let play = tiles::derive_seed(&seed, 0x4348_4543_0000_0000 | i as u64)?;
            let mut pair = [0; 2];
            for (k, a) in [selected, &pick.action()].iter().enumerate() {
                let Some(net) = simulation::peer_net(
                    root.clone(),
                    me,
                    a,
                    &play,
                    eval.profile.budget.max_steps,
                )?
                else {
                    plan.truncated = true;
                    return Ok(Some(plan));
                };
                pair[k] = net;
                nets[k] += net;
            }
            worst = worst.min(pair[1] - pair[0]);
            plan.review_pairs += 1;
        }
        let mean = |x| stats::mean(x, count).unwrap();
        let cost = &rows.iter().find(|r| r.tile == pick.tile).unwrap().risk[&pick.target.unwrap()];
        let price = stats::mean(cost.paid, cost.wins).unwrap();
        // 原路线均亏要超过目标命中成本，改打均分不下降，且没有一组额外少得 100 分或更多。
        if mean(nets[0]) < -price && nets[1] >= nets[0] && worst > -LARGE {
            plan.small = Some(pick)
        }
        plan.review = Some(
            json!({"standard_net":mean(nets[0]),"proposed_net":mean(nets[1]),
            "hit_cost":price,"worst_delta":Points(worst)}),
        );
    }
    Ok(Some(plan))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Query {
    position: Value,
    profile: Profile,
    bot_seed: String,
    rev: u64,
    #[serde(default = "samples")]
    probe_samples: usize,
}

pub(crate) fn diagnose(p: &Value) -> Result<Value> {
    let q: Query = parse(p)?;
    check(q.probe_samples)?;
    validate(&[q.profile; 4])?;
    tiles::validate_seed(&q.bot_seed)?;
    let view = validation::read_position(&q.position)?;
    if !p["profile"].is_object()
        || view
            .replay_version
            .is_some_and(|v| v != crate::REPLAY_VERSION)
        || view.phase != Some(Phase::Turn)
        || view.actor != view.seat()
    {
        return Err(invalid("须提供当前规则的本人出牌视角和 L5 配置"));
    }
    let seat = view.seat().ok_or_else(|| invalid("需要出牌座位"))?;
    let actions = Sampler::peers(view.clone())?
        .draw(&q.bot_seed, 0)?
        .legal(seat);
    let input = DecisionInput {
        position: &view,
        seat,
        rev: q.rev,
        legal_actions: &actions,
    };
    let eval = q
        .profile
        .evaluate_inner(&input, &q.bot_seed, None, Some(Study::Peers))?;
    let selected = eval
        .select(&q.bot_seed)?
        .ok_or_else(|| invalid("无出牌选择"))?;
    let plan = analyze(&input, &eval, &selected, &q.bot_seed, q.probe_samples, true)?;
    Ok(json!({"version":VERSION,"seat":seat,"selected":selected,"plan":plan,"mode":"l5_peers"}))
}
