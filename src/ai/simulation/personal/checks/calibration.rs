//! 在独立的一风自我对战上估计公开行为频率和各风格的动作权重。
//! 每桌四家策略等级相同，打乱座次。行动者的风格仅作训练和事后分组的标签。
use super::{styles::*, *};

fn rates(totals: [Evidence; 4]) -> Rates {
    // 每一类加一个伪计数。取相对均衡打法的对数几率，放大 256 倍。
    let proportions =
        totals.map(|x| x.map(|n| f64::from(n + 1) / f64::from(x.iter().sum::<u32>() + 5)));
    proportions
        .map(|p| std::array::from_fn(|j| (256. * (p[j] / proportions[0][j]).ln()).round() as i16))
}

fn brier(p: [u16; 4], actual: usize) -> f64 {
    p.into_iter()
        .enumerate()
        .map(|(i, v)| (f64::from(v) / 1000. - f64::from(i == actual)).powi(2))
        .sum()
}

fn active(r: &Row) -> bool {
    !r.guard && r.evidence != [0; 5]
}

fn fit_actions(rows: &[Row], tier: usize) -> Correction {
    let mut offsets = [0; 4];
    for response in [true, false] {
        let subset: Vec<_> = rows
            .iter()
            .filter(|r| r.tier == tier && r.response == response && active(r))
            .map(|r| (r, factors(&MODEL, r.rolling)))
            .collect();
        let objective = |d: Correction| {
            let loss = subset
                .iter()
                .map(|(r, base)| r.loss(adjusted(*base, [1000, 0, 0, 0], [d; 4])))
                .sum::<f64>();
            loss + d.into_iter().map(|v| f64::from(v).powi(2)).sum::<f64>() * 0.0002
        };
        let mut best = objective(offsets);
        for step in [64, 32, 16, 8, 4, 2, 1] {
            for i in if response { 0..2 } else { 2..4 } {
                let old = offsets[i];
                for k in [-step, step] {
                    let mut trial = offsets;
                    trial[i] = old + k;
                    let error = objective(trial);
                    if error < best {
                        best = error;
                        offsets = trial;
                    }
                }
            }
        }
    }
    offsets
}

#[test]
#[ignore = "一百场混合风格的同级自我对战，重算 L5 v2 系数"]
fn fit_styles() {
    let mut data = play(70001, 80, "9701", Some(Strategy::Intermediate));
    data.extend(play(72001, 20, "9702", Some(Strategy::Personalized)));
    let rates = rates(data.totals);
    let loss = |d| {
        data.rows
            .iter()
            .filter(|r| active(r))
            .map(|r| brier(probabilities(rates, d, r.evidence), r.tier))
            .sum::<f64>()
    };
    let (divisor, _) = [8, 12, 16, 20, 24, 32, 48, 64, 96]
        .map(|d| (d, loss(d)))
        .into_iter()
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap();
    let corrections = std::array::from_fn(|k| fit_actions(&data.rows, k));
    eprintln!(
        "fit rows={} public={:?} rates={rates:?} divisor={divisor} corrections={corrections:?}",
        data.rows.len(),
        data.totals
    );
    assert_eq!((rates, divisor, corrections), (RATES, DIVISOR, CORRECTIONS));
}

// 同步报告动作预测、风格识别，另用固定均匀混合分离通用校准和个体识别的效果。
fn validate(name: &str, data: Corpus) {
    for group in 0..7 {
        let mut n = 0;
        let mut inferred = 0;
        let mut hits = 0;
        let mut style_error = 0.;
        let mut actions = [0.; 3];
        for r in data.rows.iter().filter(|r| match group {
            0..=3 => r.tier == group,
            4 => !r.prior,
            5 => r.prior,
            _ => true,
        }) {
            n += 1;
            let base = if r.guard {
                [100; 4]
            } else {
                factors(&MODEL, r.rolling)
            };
            let loss = r.loss(base);
            actions[0] += loss;
            if !active(r) {
                actions[1] += loss;
                actions[2] += loss;
                continue;
            }
            let mix = probabilities(RATES, DIVISOR, r.evidence);
            inferred += 1;
            hits += usize::from(
                mix[r.tier] == *mix.iter().max().unwrap()
                    && mix.iter().filter(|&&p| p == mix[r.tier]).count() == 1,
            );
            style_error += brier(mix, r.tier);
            actions[1] += r.loss(adjusted(base, [250; 4], CORRECTIONS));
            actions[2] += r.loss(adjusted(base, mix, CORRECTIONS));
        }
        if n > 0 {
            eprintln!(
                "{name} group={group} n={n} inferred={inferred} hits={hits} style_brier={:.6} actions={:?}",
                style_error / inferred as f64,
                actions.map(|v| v / n as f64)
            );
        }
        if group == 6 {
            assert!(inferred > 0);
            assert!(style_error / (inferred as f64) < 0.75);
            assert!(actions[2] < actions[0]);
        }
    }
}

#[test]
#[ignore = "独立同级风格桌检验动作预测和风格识别"]
fn validate_styles() {
    validate("L3", play(73001, 30, "9703", Some(Strategy::Intermediate)));
    validate("L5", play(74001, 10, "9704", Some(Strategy::Personalized)));
}

#[test]
#[ignore = "混合等级桌检查新模型在非训练等级上的误差"]
fn validate_style_transfer() {
    let data = corpus(83001, 30, "9705");
    for level in 0..3 {
        let mut count = 0;
        let mut used = 0;
        let mut guarded = 0;
        let mut cold = 0;
        let mut delta = [0.; 2];
        let mut sums = [0.; 2];
        for r in data.iter().filter(|r| r.tier == level) {
            guarded += usize::from(r.guard);
            cold += usize::from(!r.guard && r.evidence == [0; 5]);
            let base = if r.guard {
                [100; 4]
            } else {
                factors(&MODEL, r.rolling)
            };
            let new = if active(r) {
                used += 1;
                adjusted(base, probabilities(RATES, DIVISOR, r.evidence), CORRECTIONS)
            } else {
                base
            };
            let before = r.loss(base);
            let after = r.loss(new);
            delta[usize::from(r.prior)] += after - before;
            sums[0] += before;
            sums[1] += after;
            count += 1;
        }
        assert!(count > 0);
        assert_eq!(count, used + guarded + cold);
        eprintln!(
            "transfer L{} n={count} used={used} guarded={guarded} cold={cold} delta(first/later)={delta:?} errors={:?}",
            level + 1,
            sums.map(|n| n / count as f64)
        );
    }
}
