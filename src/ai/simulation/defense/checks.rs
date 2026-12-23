use super::*;
use crate::{
    RULESET,
    ai::{DecisionInput, Perception, Profile, Strategy},
    game::Game,
    tiles,
};
use serde_json::json;

#[derive(Default)]
struct Corpus {
    danger: Vec<([u8; DANGER], Option<i64>)>,
    continuation: Vec<([u8; VALUE], i64)>,
}

fn track_interim(g: &Game, paid: &mut [i64; 4]) {
    for ev in g.last_events().iter().filter(|ev| ev["type"] == "settled") {
        for s in SEATS {
            paid[s.index()] += crate::parse::<score::Points>(&ev["entry"]["delta"][s.name()])
                .unwrap()
                .0;
        }
    }
}

fn play(i: usize, data: &mut Corpus) {
    let mut g = Game::create(
        &json!({"game_id":"train","ruleset":RULESET,"dealer":SEATS[i%4],
        "setup":{"kind":"seeded","shuffle":tiles::SHUFFLE,"seed":(40001+i).to_string()}}),
    )
    .unwrap();
    let mut survived = vec![];
    let mut current = [0; 4];
    while !g.ended() {
        let result = g
            .step_with(|game, seat, phase| {
                let input = DecisionInput {
                    seat,
                    rev: game.rev,
                    position: &game.position(Some(seat)),
                    legal_actions: &game.legal(seat),
                };
                let e = Profile::new(Strategy::Intermediate).evaluate(&input)?;
                let action = e.select("9101")?.unwrap();
                if phase == Phase::Turn && action != Action::Hu {
                    let o = Observation::new(&input, Perception::FULL)?;
                    let table = Table::new(&o)?;
                    for c in &e.candidates {
                        let Action::Discard { tile } = c.action else {
                            continue;
                        };
                        let label = game.discard_label(seat, tile);
                        for s in seat
                            .others()
                            .into_iter()
                            .filter(|&s| input.position.openings(s) > 0)
                        {
                            let cost = label.filter(|&(w, _)| w == s).map(|(_, p)| p.0);
                            data.danger.push((table.danger(tile, s), cost));
                        }
                        if c.action == action && label.is_none() {
                            survived.push((
                                table.continuation(c.facts.as_ref().unwrap()),
                                seat,
                                current[seat.index()],
                            ));
                        }
                    }
                }
                Ok(action)
            })
            .unwrap();
        if result["phase"] != "ended" {
            track_interim(&g, &mut current);
        }
    }
    let end = g.summary();
    for (x, s, paid) in survived {
        data.continuation.push((
            x,
            crate::parse::<score::Points>(&end["outcome"]["delta"][s.name()])
                .unwrap()
                .0
                - paid,
        ));
    }
}

// 每轮按其他变量的拟合残差逐项更新。稀少的类别向全局均值收缩。
fn fit<const N: usize>(rows: &[([u8; N], f64)], log: bool, prior: f64) -> (i32, [[i16; BINS]; N]) {
    let average = rows.iter().map(|r| r.1).sum::<f64>() / rows.len() as f64;
    let mut pred = vec![average; rows.len()];
    let mut coefs = [[if log { 1. } else { 0. }; BINS]; N];
    for _ in 0..8 {
        for (k, coef) in coefs.iter_mut().enumerate() {
            let mut sum = [0.; BINS];
            let mut weight = [0.; BINS];
            for ((x, y), mu) in rows.iter().zip(&mut pred) {
                let j = x[k] as usize;
                if log {
                    *mu /= coef[j];
                    sum[j] += y;
                    weight[j] += *mu;
                } else {
                    *mu -= coef[j];
                    sum[j] += y - *mu;
                    weight[j] += 1.;
                }
            }
            for j in 0..BINS {
                coef[j] = (sum[j] + if log { prior } else { 0. }) / (weight[j] + prior);
            }
            for ((x, _), mu) in rows.iter().zip(&mut pred) {
                let v = coef[x[k] as usize];
                *mu = if log { *mu * v } else { *mu + v };
            }
        }
    }
    let q = |v: f64| {
        if log {
            (v.ln() * 128.).round() as i32
        } else {
            v.round() as i32
        }
    };
    (q(average), coefs.map(|row| row.map(|v| q(v) as i16)))
}

#[test]
#[ignore = "用三千余副 L3 实战拟合即时风险和未放炮时的后续净分"]
fn fit_defense() {
    let mut data = Corpus::default();
    std::thread::scope(|scope| {
        let tasks: Vec<_> = (0..10)
            .map(|k| {
                scope.spawn(move || {
                    let mut batch = Corpus::default();
                    for i in (k..3072).step_by(10) {
                        play(i, &mut batch)
                    }
                    batch
                })
            })
            .collect();
        for t in tasks {
            let batch = t.join().unwrap();
            data.danger.extend(batch.danger);
            data.continuation.extend(batch.continuation);
        }
    });
    let prob: Vec<_> = data
        .danger
        .iter()
        .map(|&(x, y)| (x, f64::from(y.is_some())))
        .collect();
    let hit: Vec<_> = data
        .danger
        .iter()
        .filter_map(|&(x, y)| y.map(|v| (x, v as f64)))
        .collect();
    let value: Vec<_> = data
        .continuation
        .into_iter()
        .map(|(x, y)| (x, y as f64))
        .collect();
    println!(
        "rows={} hits={} survived={}",
        prob.len(),
        hit.len(),
        value.len()
    );
    let p = fit(&prob, true, 15.);
    let l = fit(&hit, false, 48.);
    let v = fit(&value, false, 160.);
    println!("PROB={p:?}\nLOSS={l:?}\nVALUE={v:?}");
    assert_eq!(
        (prob.len(), hit.len(), value.len()),
        (1488574, 27963, 101003)
    );
    assert_eq!((p, l, v), (model::PROB, model::LOSS, model::VALUE));
}

// 每副至多抽一个决策点。继续执行原 L3 的出牌，避免 v9 自己的改选改变预测目标。
struct Prediction {
    raw: [f64; 3],
    forecast: [f64; 3],
    actual: [f64; 3],
    v8_net: f64,
}

fn holdout(i: usize) -> Option<Prediction> {
    let start = if i < 2048 {
        (i % 6) * 12
    } else {
        60 + (i % 4) * 8
    };
    let mut g = Game::create(
        &json!({"game_id":"holdout","ruleset":RULESET,"dealer":SEATS[i%4],
        "setup":{"kind":"seeded","shuffle":tiles::SHUFFLE,"seed":(45001+i).to_string()}}),
    )
    .unwrap();
    let mut sample = None;
    let mut paid = [0; 4];
    while !g.ended() {
        g.step_with(|game, seat, phase| {
            let bot = "9103";
            let action = game
                .evaluate(seat, Profile::new(Strategy::Intermediate), bot, None)?
                .select(bot)?
                .unwrap();
            if sample.is_none()
                && phase == Phase::Turn
                && game.rev >= start as u64
                && matches!(action, Action::Discard { .. })
                && {
                    let position = game.position(Some(seat));
                    seat.others().iter().any(|&s| position.openings(s) > 0)
                }
            {
                let player = Profile {
                    version: 9,
                    ..Profile::new(Strategy::MonteCarlo)
                };
                let e = game.evaluate(seat, player, bot, None)?;
                if let Some(estimate) = e
                    .candidates
                    .iter()
                    .find(|c| c.action == action)
                    .unwrap()
                    .estimate
                    .as_ref()
                    && let Some(f) = &estimate.forecast
                {
                    let raw = [
                        f.immediate_hits as f64
                            / e.search.as_ref().unwrap().complete_samples as f64,
                        f.sampled_loss,
                        estimate.mean_net,
                    ];
                    let forecast = [f.deal_in, f.expected_loss, f.mean_net];
                    let actual = [0., 0., -paid[seat.index()] as f64 / 6.];
                    let old = game.evaluate(
                        seat,
                        Profile {
                            version: 8,
                            ..player
                        },
                        bot,
                        None,
                    )?;
                    let v8_net = old
                        .candidates
                        .iter()
                        .find(|c| c.action == action)
                        .unwrap()
                        .estimate
                        .as_ref()
                        .unwrap()
                        .mean_net;
                    sample = Some((
                        seat,
                        game.rev,
                        Prediction {
                            raw,
                            forecast,
                            actual,
                            v8_net,
                        },
                    ));
                }
            }
            Ok(action)
        })
        .unwrap();
        if sample.is_none() {
            track_interim(&g, &mut paid);
        }
    }
    // 检验目标只取实际牌谱的最终结算，不复用构造训练标签的判和方法。
    let (seat, rev, mut row) = sample?;
    let outcome = score::Outcome::read(&g.summary()["outcome"], seat)
        .unwrap()
        .target;
    if g.rev == rev + 2 && crate::stats::dealt_in(&outcome) {
        row.actual[0] = 1.;
        row.actual[1] = -outcome.hu_delta.0 as f64 / 6.;
    }
    row.actual[2] += outcome.net.0 as f64 / 6.;
    Some(row)
}

#[test]
#[ignore = "在独立的 L3 对局上检验即时点炮、实付损失和本副净分预测"]
fn validate_defense() {
    for start in [0, 2048] {
        let rows: Vec<_> = std::thread::scope(|scope| {
            let tasks: Vec<_> = (0..10)
                .map(|k| {
                    scope.spawn(move || {
                        (start + k..start + 2048)
                            .step_by(10)
                            .filter_map(holdout)
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            tasks.into_iter().flat_map(|t| t.join().unwrap()).collect()
        });
        let n = rows.len() as f64;
        println!("held_out={n}");
        assert!(n > 800.);
        let old = (rows
            .iter()
            .map(|r| (r.v8_net - r.actual[2]).powi(2))
            .sum::<f64>()
            / n)
            .sqrt();
        let hits = rows.iter().map(|r| r.actual[0]).sum::<f64>();
        println!("hits={hits}, v8_net_rmse={old}");
        for (j, name) in ["deal_in", "loss", "net"].iter().enumerate() {
            let mean = [0, 1, 2].map(|m| {
                rows.iter()
                    .map(|r| [r.raw, r.forecast, r.actual][m][j])
                    .sum::<f64>()
                    / n
            });
            let mse = [0, 1].map(|m| {
                rows.iter()
                    .map(|r| ([r.raw, r.forecast][m][j] - r.actual[j]).powi(2))
                    .sum::<f64>()
                    / n
            });
            let mae = [0, 1].map(|m| {
                rows.iter()
                    .map(|r| ([r.raw, r.forecast][m][j] - r.actual[j]).abs())
                    .sum::<f64>()
                    / n
            });
            println!(
                "{name}: mean={mean:?}, mse={mse:?}, rmse={:?}, mae={mae:?}",
                mse.map(f64::sqrt)
            );
            assert!(mse[1] < mse[0]);
            if j == 2 {
                assert!(mse[1].sqrt() < old);
            }
        }
    }
}

#[test]
fn first_discard_loss_is_not_counted_again_in_continuation_or_repeat() {
    use super::super::{Branch, FollowUp};
    let sample = |steps| {
        let delta = json!({"A":score::Points(-600),"B":score::Points(600),"C":score::Points(0),"D":score::Points(0)});
        let result = json!({"kind":"hu","winner":"B","source":{"type":"dian_pao","from":"A"},"delta":delta,
            "entries":[{"kind":"hu","delta":delta,"liability":[]}]});
        Sample::new(
            0,
            vec![Branch {
                steps,
                phase: Phase::Ended,
                wall_left: 30,
                won_claim: None,
                outcome: Some(score::Outcome::read(&result, Seat::A).unwrap()),
                repeat: Some(FollowUp {
                    delta: [6000, -6000, 0, 0],
                    continues: false,
                }),
            }],
        )
    };
    let p = Prior {
        probability: 0.25,
        loss: 25.,
        continuation: 20.,
    };
    let all = p.update(&[sample(2), sample(2)], 0);
    assert_eq!(all.immediate_hits, 2);
    assert_eq!(all.sampled_loss, 100.);
    assert_eq!(all.mean_net, -10.);
    let some = p.update(&[sample(2), sample(6)], 0);
    assert_eq!(some.immediate_hits, 1);
    assert_eq!(some.sampled_loss, 50.);
    assert_eq!(some.mean_net, 0.75 * ((32. * 20. - 100.) / 33.) - 25.);
}
