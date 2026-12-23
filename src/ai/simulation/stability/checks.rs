use super::*;
use crate::{
    RULESET,
    ai::{Profile, Strategy},
    game::Game,
    stats, tiles,
};
use serde_json::json;

#[test]
fn both_batches_must_favor_the_proposal_without_a_single_windfall() {
    let check = |p, c: &[i64], same| assess(&[p, 0], c, same, vec![], 6.).outcome;
    assert_eq!(check(30, &[20, 10], false), "pilot_disagrees");
    assert_eq!(check(0, &[30, 30], true), "pilot_disagrees");
    assert_eq!(check(6, &[30, -30], true), "not_confirmed");
    assert_eq!(check(6, &[600, 0, 0], true), "single_gain");
    assert_eq!(check(6, &[600, 60, -50], true), "confirmed");
    assert_eq!(check(6, &[6], true), "confirmed");
}

#[test]
fn an_added_threat_requires_margin_after_the_worst_loss_repeats() {
    let check = |threats| assess(&[10, -9], &[100, 5], true, threats, placement::SCALE);
    assert!(check(vec![]).accepted());
    assert_eq!(check(vec![Seat::B]).outcome, "defense");
    assert!(assess(&[10, -9], &[100, 15], true, vec![Seat::B], 6.).accepted());
}

// 每副预先指定截取时点。只拿 L3 实战中的第一个非必和多选局面，
// 采样种子不影响后续的测试局面。按局面计分，避免多选局面被反复加权。
#[test]
#[ignore = "独立牌墙取样，重复改变模拟种子，请使用 release"]
fn decision_seed_sensitivity() {
    const SEEDS: usize = 16;
    const POSITIONS: usize = 48;
    let mut unanimous = [0; 3];
    let mut disagreements = [0; 3];
    let mut switches = [0; 3];
    let mut samples = [0; 3];
    let mut lower = [0; 3];
    let mut higher = [0; 3];
    let mut paired = Vec::new();
    let mut found = 0;
    let mut turns = 0;
    for i in 0..2 * POSITIONS {
        if found == POSITIONS {
            break;
        }
        let mut game = Game::create(&json!({
            "game_id":"sensitivity","ruleset":RULESET,"dealer":SEATS[i%4],
            "setup":{"kind":"seeded","shuffle":tiles::SHUFFLE,"seed":(34001+i).to_string()}
        }))
        .unwrap();
        let mut picked = false;
        while !game.ended() && !picked {
            game.step_with(|g, seat, phase| {
                let actions = g.legal(seat);
                if !picked
                    && g.rev >= (i % 4 * 12) as u64
                    && actions.len() > 1
                    && !actions.contains(&Action::Hu)
                {
                    picked = true;
                    turns += usize::from(phase == Phase::Turn);
                    found += 1;
                    // 用未参与选牌的 40 组 v6 模拟比较改选和 L3 的净分。
                    // 此结果依然依赖模拟模型，不能当作真实牌局的正误标签。
                    let mut reference = Profile::new(Strategy::MonteCarlo);
                    reference.version = 6;
                    reference.budget.samples = 40;
                    let extra = g.evaluate(seat, reference, &(36001 + i).to_string(), None)?;
                    let mean = |a: &Action| {
                        extra
                            .candidates
                            .iter()
                            .find(|c| c.action == *a)
                            .unwrap()
                            .estimate
                            .as_ref()
                            .unwrap()
                            .mean_net
                    };
                    let mut differences = [0; 3];
                    for (k, version) in [4, 6, 7].into_iter().enumerate() {
                        let mut counts = vec![0usize; actions.len()];
                        let profile = Profile {
                            version,
                            ..Profile::new(Strategy::MonteCarlo)
                        };
                        for seed in 35001..35001 + SEEDS {
                            let seed = seed.to_string();
                            let r = g.evaluate(seat, profile, &seed, None)?;
                            let chosen = r.select(&seed)?.unwrap();
                            let search = r.search.unwrap();
                            assert!(search.fallback.is_none());
                            samples[k] += search.complete_samples;
                            if search.baseline != chosen {
                                switches[k] += 1;
                                let gain = mean(&chosen) - mean(&search.baseline);
                                lower[k] += usize::from(gain < 0.);
                                higher[k] += usize::from(gain > 0.);
                            }
                            counts[actions.iter().position(|a| a == &chosen).unwrap()] += 1;
                        }
                        unanimous[k] += usize::from(counts.contains(&SEEDS));
                        differences[k] = counts.iter().map(|&n| n * (SEEDS - n)).sum::<usize>() / 2;
                        disagreements[k] += differences[k];
                    }
                    paired.push(differences);
                }
                Ok(
                    g.evaluate(seat, Profile::new(Strategy::Intermediate), "7371", None)?
                        .select("7371")?
                        .unwrap(),
                )
            })
            .unwrap();
        }
    }
    assert_eq!(found, POSITIONS);
    println!(
        "positions={found} turns={turns} decisions={} pairs={}",
        found * SEEDS,
        found * SEEDS * (SEEDS - 1) / 2
    );
    for (k, v) in [4, 6, 7].into_iter().enumerate() {
        println!(
            "v{v} unanimous={} disagreements={} switches={} samples={} lower={} higher={}",
            unanimous[k], disagreements[k], switches[k], samples[k], lower[k], higher[k]
        );
        if v != 7 {
            // 同一局面上的种子对相互依赖，按整个局面重采样。
            let mut sums = vec![];
            stats::bootstrap(found, "7371", 73, |indices| {
                sums.push(
                    indices
                        .iter()
                        .map(|&i| paired[i][2] as i64 - paired[i][k] as i64)
                        .sum(),
                );
            })
            .unwrap();
            let ci = stats::scaled_ci95(sums, found, (SEEDS * (SEEDS - 1) / 2) as f64);
            println!("v7 minus v{v} disagreement ci95={ci:?}");
        }
    }
}
