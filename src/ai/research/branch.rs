//! 从公开局面重新分配未知牌。先固定每个样本，再在各副本上强制第一次选择。
use super::*;
use crate::{ai::sampling::Sampler, game, parse, validation};
use serde::Deserialize;

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Allocation {
    #[default]
    Peers,
    Uniform,
}

fn limit() -> u64 {
    256
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    position: Value,
    players: Players,
    actions: Vec<Value>,
    sample_seed: String,
    #[serde(default)]
    sample_offset: u32,
    samples: usize,
    #[serde(default = "limit")]
    max_steps: u64,
    #[serde(default = "one")]
    workers: usize,
    #[serde(default)]
    sampling: Allocation,
}

struct Trial {
    rows: Option<Vec<ResultRow>>,
    quality: Quality,
}

// 从采样状态开始 rev=0。舍牌与响应窗口各推进一次，之后本人的点炮不能算成本张命中。
fn immediate(rows: &[&ResultRow], seat: Seat) -> Value {
    if rows.is_empty() {
        return Value::Null;
    }
    let mut by_seat = Seats::new();
    for s in seat.others() {
        let hits: Vec<_> = rows
            .iter()
            .filter(|row| row.end_rev == 2)
            .map(|row| &row.result)
            .filter(|r| r.winner == Some(s) && stats::dealt_in(r))
            .map(|r| -r.hu_delta.0)
            .collect();
        by_seat.insert(
            s,
            json!({"hits":hits.len(),"rate":hits.len() as f64/rows.len() as f64,
            "cheap":hits.iter().filter(|&&v|v<=defense::SMALL).count(),
            "free":hits.iter().filter(|&&v|v==0).count(),
            "heavy":hits.iter().filter(|&&v|v>=defense::LARGE).count(),
            "mean_paid_on_hit":stats::mean(hits.iter().sum(),hits.len())}),
        );
    }
    json!(by_seat)
}

pub(crate) fn branch(p: &Value) -> Result<Value> {
    let cfg: Config = parse(p)?;
    validate(&cfg.players)?;
    if !p["players"]
        .as_array()
        .is_some_and(|a| a.iter().all(Value::is_object))
        || !p["position"].is_object()
        || !(1..=256).contains(&cfg.samples)
        || !(1..=512).contains(&cfg.max_steps)
        || cfg
            .sample_offset
            .checked_add((cfg.samples - 1) as u32)
            .is_none()
    {
        return Err(invalid(
            "需要完整局面、四家策略、1 至 256 个样本和 1 至 512 步的预算，样本编号不能溢出",
        ));
    }
    tiles::validate_seed(&cfg.sample_seed)?;
    let view = validation::read_position(&cfg.position)?;
    if view
        .replay_version
        .is_some_and(|v| v != crate::REPLAY_VERSION)
    {
        return Err(invalid("牌理分支只使用当前牌谱规则"));
    }
    let seat = view.seat().ok_or_else(|| invalid("须提供一家的决策视角"))?;
    let sampler = match cfg.sampling {
        Allocation::Peers => Sampler::peers(view)?,
        Allocation::Uniform => Sampler::new(view)?,
    };
    let legal = sampler
        .draw(&cfg.sample_seed, cfg.sample_offset)?
        .legal(seat);
    let mut actions = vec![];
    for item in &cfg.actions {
        let a = game::action(item)?;
        if !legal.contains(&a) || actions.contains(&a) {
            return Err(invalid("分支动作必须合法且无重复"));
        }
        actions.push(a);
    }
    if actions.len() < 2 {
        return Err(invalid("至少需要两个不同动作进行配对"));
    }
    let trials = parallel(cfg.samples, cfg.workers, |i| {
        let index = cfg.sample_offset + i as u32;
        let seed = tiles::derive_seed(&cfg.sample_seed, 0x4252_414e_0000_0000 | u64::from(index))?;
        let root = sampler.draw(&cfg.sample_seed, index)?;
        let driver = Driver {
            players: cfg.players,
            seed: &seed,
            limit: cfg.max_steps,
        };
        let mut rows = vec![];
        let mut quality = Quality::default();
        for a in &actions {
            let mut game = root.clone();
            let q = driver.play(&mut game, Some((seat, a)), &mut |_, _, _, a| Ok(a.clone()))?;
            quality.add(&q);
            if game.ended() {
                rows.push(ResultRow::read(&game, &game.summary()["outcome"], seat)?);
            }
        }
        Ok(Trial {
            rows: (rows.len() == actions.len()).then_some(rows),
            quality,
        })
    })?;
    let mut quality = Quality::default();
    let mut samples = vec![];
    let mut complete = vec![];
    for (i, t) in trials.iter().enumerate() {
        quality.add(&t.quality);
        let points = t.rows.as_ref().map(|rows| {
            complete.push(rows);
            rows.iter().map(|r| r.result.net).collect::<Vec<_>>()
        });
        samples.push(json!({"index":cfg.sample_offset+i as u32,"net":points}));
    }
    let full = complete.len() == cfg.samples;
    let mut comparisons = vec![];
    let mut results = vec![];
    for (i, a) in actions.iter().enumerate() {
        let column: Vec<_> = complete.iter().map(|rows| &rows[i]).collect();
        let mut result = json!({"action":a,"stats":outcomes(&column)});
        if matches!(a, Action::Discard { .. }) {
            result["immediate"] = immediate(&column, seat);
        }
        results.push(result);
        for (j, b) in actions.iter().enumerate().skip(i + 1) {
            let deltas: Vec<_> = complete
                .iter()
                .map(|r| r[i].result.net.0 - r[j].result.net.0)
                .collect();
            let effect = paired(
                &deltas,
                1,
                &cfg.sample_seed,
                0x5041_4952_0000_0000 | u64::from(cfg.sample_offset),
                full && quality.fallbacks == 0,
            )?;
            comparisons.push(json!({"left":a,"right":b,"paired":effect,
                "left_only_wins":complete.iter().filter(|r|r[i].result.winner==Some(seat)&&r[j].result.winner!=Some(seat)).count(),
                "right_only_wins":complete.iter().filter(|r|r[j].result.winner==Some(seat)&&r[i].result.winner!=Some(seat)).count(),
                "better":deltas.iter().filter(|&&n|n>0).count(),"worse":deltas.iter().filter(|&&n|n<0).count(),
                "equal":deltas.iter().filter(|&&n|n==0).count()}));
        }
    }
    Ok(
        json!({"status":if full {"ok"}else{"truncated"},"version":VERSION,"seat":seat,"mode":"l5_peers",
        "players":cfg.players,"sampling":cfg.sampling,"max_steps":cfg.max_steps,"quality":quality,
        "complete_samples":complete.len(),"truncated_samples":cfg.samples-complete.len(),
        "assumptions":{"unit":"sample","other_private_history":"empty","scoring":"from_decision","horizon":"current_hand"},
        "results":results,"comparisons":comparisons,"samples":samples}),
    )
}
