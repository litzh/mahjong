//! 离线检验。只在模拟完成后取真实手牌作标签，预测不会回传到实际对局。
use super::*;
use crate::{
    RULESET,
    ai::{Profile, Strategy},
    shanten::Counts,
};
use serde_json::json;

#[derive(Default)]
struct Error {
    n: usize,
    brier: [f64; 3],
    count: [f64; 3],
}

impl Error {
    fn record(&mut self, actual: u8, estimates: [[f64; 2]; 3]) {
        self.n += 1;
        for (i, [p, mean]) in estimates.into_iter().enumerate() {
            self.brier[i] += (p - f64::from(actual > 0)).powi(2);
            self.count[i] += (mean - f64::from(actual)).powi(2);
        }
    }

    fn report(&self, kind: &str) {
        let n = self.n as f64;
        println!(
            "{kind} n={} Brier={:?} RMSE={:?}",
            self.n,
            self.brier.map(|x| x / n),
            self.count.map(|x| (x / n).sqrt())
        );
    }
}

fn counts(g: &Game, s: Seat) -> Counts {
    let mut row = [0; 34];
    for t in g.position(Some(s)).hand.unwrap() {
        row[t.index()] += 1;
    }
    row
}

const N: u32 = 96;
fn predict(sampler: &Sampler, seed: &str) -> [[[f64; 2]; 34]; 3] {
    let mut estimates = [[[0.; 2]; 34]; 3];
    for i in 0..N {
        let draw = sampler.draw(seed, i).unwrap();
        for (row, s) in estimates.iter_mut().zip(sampler.seat.others()) {
            for (entry, number) in row.iter_mut().zip(counts(&draw, s)) {
                entry[0] += f64::from(number > 0);
                entry[1] += f64::from(number);
            }
        }
    }
    estimates.map(|row| row.map(|pair| pair.map(|x| x / f64::from(N))))
}

#[test]
#[ignore = "持牌推断离线评测，使用 release 运行"]
fn compare_sampled_hands() {
    println!("误差依次为均匀采样、固定最强推断、分家推断");
    for strategy in [Strategy::Basic, Strategy::Heuristic, Strategy::Intermediate] {
        let mut all = Error::default();
        let mut ordinary = Error::default();
        let mut positions = 0;
        let mut weights = [0usize; 7];
        for i in 0..128 {
            let mut game = Game::create(&json!({
                "game_id":"check","ruleset":RULESET,"dealer":SEATS[i%4],"previous_jin_ding":null,
                "setup":{"kind":"seeded","shuffle":tiles::SHUFFLE,"seed":(17101+i).to_string()}
            }))
            .unwrap();
            let mut threshold = 70;
            while !game.ended() && threshold > 10 {
                game.step_with(|g, s, phase| {
                    if phase == Phase::Turn && g.remaining() <= threshold {
                        let view = g.position(Some(s));
                        let map = view.mapping().unwrap();
                        let seed = tiles::derive_seed("77301", (i * 100 + threshold) as u64)?;
                        let sampler = Sampler::study(view.clone(), Sampling::Inferred)?;
                        for signal in sampler.signals().unwrap().values() {
                            weights[signal.read_weight as usize] += 1;
                        }
                        // 对照组按最强权重解读所有对手，其他环节和随机流不变。
                        let mut control = Sampler::new(view.clone())?;
                        let baseline = predict(&control, &seed);
                        control.inference = Some(Inference::with_weights(&view, None, s, |_| 6));
                        let strong = predict(&control, &seed);
                        let enhanced = predict(&sampler, &seed);
                        for (j, other) in s.others().into_iter().enumerate() {
                            let truth = counts(g, other);
                            for t in Tile::all() {
                                let k = t.index();
                                let estimates = [baseline[j][k], strong[j][k], enhanced[j][k]];
                                all.record(truth[k], estimates);
                                if !map.special(t) {
                                    ordinary.record(truth[k], estimates);
                                }
                            }
                        }
                        positions += 1;
                        threshold -= 20;
                    }
                    g.evaluate(s, Profile::new(strategy), "4017", None)?
                        .select("4017")
                        .map(Option::unwrap)
                })
                .unwrap();
            }
        }
        println!("{strategy:?} positions={positions} weights={weights:?}");
        all.report("all");
        ordinary.report("ordinary");
    }
}
