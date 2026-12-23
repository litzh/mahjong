use super::*;
use crate::{
    RULESET,
    ai::{Profile, Strategy},
    game::Game,
    tiles,
};
use serde_json::json;

#[derive(Default)]
struct Accuracy {
    decisions: usize,
    mass: [f64; 2],
    brier: [f64; 2],
}

impl Accuracy {
    fn record(&mut self, chosen: usize, basic: &[f64], adaptive: &[usize]) {
        let sum = adaptive.iter().sum::<usize>() as f64;
        self.decisions += 1;
        for (i, (&baseline, &w)) in basic.iter().zip(adaptive).enumerate() {
            for (j, prob) in [baseline, w as f64 / sum].into_iter().enumerate() {
                let hit = i == chosen;
                if hit {
                    self.mass[j] += prob;
                }
                self.brier[j] += (prob - f64::from(hit)).powi(2);
            }
        }
    }
}

// 同一时刻、同一视角预测实际动作，不让预测模型改变对局。去掉 L1 必选项，
// 否则大量单选过牌、必和或唯一补皮会虚增一致率。分母按决策计，不做显著性推断。
#[test]
#[ignore = "离线评测 128 副，使用 release 运行"]
fn compare_behavior_to_played_actions() {
    for strategy in [Strategy::Heuristic, Strategy::Intermediate] {
        let mut metrics = [Accuracy::default(), Accuracy::default()];
        for i in 0..64 {
            let mut game = Game::create(&json!({
                "game_id":"evaluation","ruleset":RULESET,"dealer":SEATS[i%4],"previous_jin_ding":null,
                "setup":{"kind":"seeded","shuffle":tiles::SHUFFLE,"seed":(12001+i).to_string()},
            })).unwrap();
            while !game.ended() {
                game.step_with(|game, seat, phase| {
                    let input = DecisionInput {
                        seat,
                        rev: game.rev,
                        position: &game.position(Some(seat)),
                        legal_actions: &game.legal(seat),
                    };
                    let actual = Profile::new(strategy)
                        .evaluate(&input)?
                        .select("3023")?
                        .unwrap();
                    if input.legal_actions.len() > 1 {
                        let baseline = Profile::new(Strategy::Basic).evaluate(&input)?;
                        let probabilities: Vec<_> =
                            baseline.candidates.iter().map(|c| c.probability).collect();
                        if !probabilities.contains(&1.) {
                            let adaptive =
                                weights(&Observation::new(&input, Perception::FULL)?, true)?;
                            let chosen = input
                                .legal_actions
                                .iter()
                                .position(|a| a == &actual)
                                .unwrap();
                            metrics[usize::from(phase != Phase::Turn)].record(
                                chosen,
                                &probabilities,
                                &adaptive,
                            );
                        }
                    }
                    Ok(actual)
                })
                .unwrap();
            }
        }
        for (phase, scores) in ["turn", "claim"].into_iter().zip(metrics) {
            let n = scores.decisions as f64;
            println!(
                "{strategy:?} {phase} n={n}  mean_match={:?}  brier={:?}",
                scores.mass.map(|s| s / n),
                scores.brier.map(|s| s / n)
            );
        }
    }
}

fn weigh(p: &Position, actions: &[Action], perception: Perception) -> Vec<usize> {
    let input = DecisionInput {
        seat: Seat::A,
        rev: 5,
        position: p,
        legal_actions: actions,
    };
    weights(&Observation::new(&input, perception).unwrap(), true).unwrap()
}

fn turn() -> Position {
    serde_json::from_value(json!({
        "ruleset": RULESET, "viewer":"A","dealer":"A","phase":"turn","actor":"A",
        "wall_left": 28, "indicator":"4b",
        "hand":["1w","2w","3w","5w","5w","7w","8w","9w","2t","3t","4t","8t","8t","1z"],
        "rivers":{"A":[],"B":[],"C":[],"D":[]}
    }))
    .unwrap()
}

#[test]
fn preserves_runs_and_jiang_and_obeys_hu_and_replacement() {
    use Action::*;
    let mut p = turn();
    let discard = |t| Discard { tile: Tile(t) };
    let full = Perception::FULL;
    assert_eq!(
        weigh(&p, &[discard(0), discard(4), discard(27)], full),
        [0, 0, 6]
    );
    p.hand.as_mut().unwrap()[13] = Tile(31);
    let pi = DanGang {
        tile: Tile(31),
        replace: true,
    };
    assert_eq!(weigh(&p, &[discard(0), pi.clone()], full), [0, 1]);
    assert_eq!(weigh(&p, &[pi, Hu], full), [0, 1]);
}

#[test]
fn same_suit_threat_and_remembered_discards_influence_the_model() {
    use Action::Discard;
    let mut p = turn();
    p.hand = Some(
        serde_json::from_value(json!([
            "4w", "4t", "1b", "1b", "1b", "2b", "2b", "6b", "7b", "8b", "1z", "1z", "1z", "2z"
        ]))
        .unwrap(),
    );
    p.melds.insert(
        Seat::B,
        serde_json::from_value(json!([
            {"type":"peng","tiles":["6w","6w","6w"],"from":"C","take":"6w"},
            {"type":"chi","tiles":["7w","8w","9w"],"from":"A","take":"9w"}
        ]))
        .unwrap(),
    );
    let t = Tile(3);
    let actions = [Discard { tile: t }, Discard { tile: Tile(21) }];
    assert_eq!(weigh(&p, &actions, Perception::FULL)[0], 0);
    let shape_input = DecisionInput {
        seat: Seat::A,
        rev: 3,
        position: &p,
        legal_actions: &actions,
    };
    let observed = Observation::new(&shape_input, Perception::FULL).unwrap();
    // 两张孤张等价，牌形档不因对手露出的万子改变取舍。
    assert_eq!(weights(&observed, false).unwrap(), [6, 6]);
    p.melds.get_mut(&Seat::B).unwrap().pop();
    p.rivers.get_mut(&Seat::B).unwrap().push(t);
    let risk = |perception| {
        let input = DecisionInput {
            seat: Seat::A,
            rev: 3,
            position: &p,
            legal_actions: &actions,
        };
        let o = Observation::new(&input, perception).unwrap();
        let model = Model::new(&o, true).unwrap();
        (model.danger(t, false), model.danger(Tile(21), false))
    };
    assert_eq!(risk(Perception::FULL), (0, 3));
    assert_eq!(
        risk(Perception {
            discard_owner_memory: Some(0),
            ..Perception::FULL
        }),
        (3, 3)
    );
    assert_eq!(risk(Perception::PRESETS[0]), (1, 1));
}

#[test]
fn exposed_jiang_liability_only_adds_risk_for_non_exempt_discards() {
    let mut p = turn();
    p.melds.insert(
        Seat::B,
        serde_json::from_value(json!([
            {"type":"peng","tiles":["6w","6w","6w"],"from":"C","take":"6w"},
            {"type":"chi","tiles":["7w","8w","9w"],"from":"A","take":"9w"},
            {"type":"chi","tiles":["1t","2t","3t"],"from":"A","take":"1t"},
            {"type":"peng","tiles":["2z","2z","2z"],"from":"D","take":"2z"}
        ]))
        .unwrap(),
    );
    let extra_risk = |p: &Position, tile: Tile| {
        let input = DecisionInput {
            seat: Seat::A,
            rev: 7,
            position: p,
            legal_actions: &[],
        };
        let observed = Observation::new(&input, Perception::FULL).unwrap();
        let model = Model::new(&observed, true).unwrap();
        model.danger(tile, false) - model.danger(tile, true)
    };
    let five = Tile(4);
    assert_eq!(extra_risk(&p, five), 7);
    assert_eq!(extra_risk(&p, Tile(0)), 0);
    p.rules.quan_qiu_ren_da_hu = false;
    assert_eq!(extra_risk(&p, five), 7);
    p.hand = Some(
        serde_json::from_value(json!([
            "2w", "2w", "5w", "5w", "8w", "8w", "2t", "2t", "5t", "5t", "8t", "8t", "2b", "8b"
        ]))
        .unwrap(),
    );
    assert_eq!(extra_risk(&p, five), 0);
}

#[test]
fn claims_complete_a_shape_but_do_not_break_two_melds() {
    use Action::*;
    let mut p = turn();
    p.actor = None;
    p.phase = Some(Phase::Claim);
    p.pending = Some(Pending {
        from: Seat::D,
        tile: Tile(1),
    });
    let actions = [
        Pass,
        Chi {
            r#use: [Tile(2), Tile(3)],
        },
    ];
    p.hand = Some(
        serde_json::from_value(json!([
            "3w", "4w", "6w", "8w", "1t", "2t", "3t", "5t", "5t", "7t", "8t", "9t", "1z"
        ]))
        .unwrap(),
    );
    assert_eq!(weigh(&p, &actions, Perception::FULL), [0, 6]);
    p.hand = Some(
        serde_json::from_value(json!([
            "3w", "3w", "3w", "4w", "4w", "4w", "1t", "2t", "3t", "5t", "5t", "8t", "9t"
        ]))
        .unwrap(),
    );
    assert_eq!(weigh(&p, &actions, Perception::FULL), [6, 0]);
}

// 在未用于校准或实战的混合桌上，固定实际出牌者的观察与合法动作，
// 比较各打法给真实动作分配的概率。跨副仅使用前面已经结束的公开记录。
#[test]
#[ignore = "离线检验 96 副混合桌的模拟动作分布"]
fn compare_opponent_predictions() {
    predictions(24001, 96, 4, "7141", crate::Rules::default());
}

#[test]
#[ignore = "在独立牌墙上对比 v4 至 v8 的单副和跨副预测误差"]
fn validate_strength_predictions() {
    predictions(37001, 384, 16, "7482", crate::Rules::default());
}

#[test]
#[ignore = "只在独立校准集拟合模拟打法，按 5% 间隔检索三种打法的混合权重"]
fn calibrate_rollout_actions() {
    use crate::ai::simulation::strength::{V6, V8};
    for (rules, model) in [(crate::Rules::V4, V6), (crate::Rules::default(), V8)] {
        let residuals = predictions(26001, 192, 16, "7262", rules);
        let fit = residuals.each_ref().map(|rows| fit_policy(rows));
        println!("training: policy_mix={fit:?}");
        assert_eq!(fit, model.policy_mix);
    }
}

fn predictions(
    first: usize,
    count: usize,
    block: usize,
    seed: &str,
    rules: crate::Rules,
) -> [Vec<[f64; 3]>; 3] {
    use crate::{
        ai::{
            sampling::read_weight,
            simulation::{opponents::Mix, strength},
        },
        competition::Form,
    };
    let levels = [Strategy::Basic, Strategy::Heuristic, Strategy::Intermediate];
    let mut residuals: [Vec<[f64; 3]>; 3] = Default::default();
    let mut decisions = [0; 3];
    // 动作误差依次为 v4、v5、已知等级、v6/v7 本副与跨副、v8 本副与跨副。
    let mut brier = [[0.; 7]; 3];
    let mut adaptive_share = [[0.; 5]; 3];
    let mut level_errors = [[0.; 5]; 3];
    let mut form = Form::default();
    for i in 0..count {
        if i % block == 0 {
            form = Form::default();
        }
        let mut g = Game::create_with_rules(
            &json!({
                "game_id":"predict","ruleset":RULESET,"dealer":SEATS[i%4],
                "setup":{"kind":"seeded","shuffle":tiles::SHUFFLE,"seed":(first+i).to_string()}
            }),
            rules,
        )
        .unwrap();
        while !g.ended() {
            g.step_with(|game, seat, _| {
                let tier = (seat.index() + i / block) % 3;
                let input = DecisionInput {
                    seat,
                    rev: game.rev,
                    position: &game.position(Some(seat)),
                    legal_actions: &game.legal(seat),
                };
                let action = Profile::new(levels[tier])
                    .evaluate(&input)?
                    .select(seed)?
                    .unwrap();
                if input.legal_actions.len() <= 1 {
                    return Ok(action);
                }
                let basic = Profile::new(Strategy::Basic).evaluate(&input)?;
                if basic.candidates.iter().any(|c| c.probability == 1.) {
                    return Ok(action);
                }
                let o = Observation::new(&input, Perception::FULL)?;
                let normalize = |w: Vec<usize>| {
                    let total = w.iter().sum::<usize>() as f64;
                    w.into_iter().map(|n| n as f64 / total).collect::<Vec<_>>()
                };
                let shape = normalize(weights(&o, false)?);
                let adaptive = normalize(weights(&o, true)?);
                let river = &o.position.rivers[&seat];
                let m = Mix::estimate(river.len().min(3), read_weight(river, true));
                let groups = o.position.groups(seat);
                let now = strength::V6.estimate(river, groups, [0; 2], 0, 8);
                let rolling =
                    strength::V6.estimate(river, groups, form.logits[seat.index()], form.hands, 8);
                let updated = strength::V8.estimate(river, groups, [0; 2], 0, 8);
                let history = form.logits_v8.unwrap_or(form.logits);
                let updated_rolling =
                    strength::V8.estimate(river, groups, history[seat.index()], form.hands, 8);
                for (i, mix) in [m, now, rolling, updated, updated_rolling]
                    .iter()
                    .enumerate()
                {
                    let w = mix
                        .evidence
                        .map_or([mix.basic, mix.shape, mix.adaptive], |e| e.likelihood);
                    let sum = w.iter().sum::<usize>() as f64;
                    for (l, count) in w.into_iter().enumerate() {
                        level_errors[tier][i] +=
                            (count as f64 / sum - f64::from(l == tier)).powi(2);
                    }
                    adaptive_share[tier][i] +=
                        mix.adaptive as f64 / (mix.basic + mix.shape + mix.adaptive) as f64;
                }
                decisions[tier] += 1;
                for (j, c) in basic.candidates.iter().enumerate() {
                    let p = [c.probability, shape[j], adaptive[j]];
                    residuals[tier].push(p.map(|prob| prob - f64::from(c.action == action)));
                    let mix = |m: Mix| {
                        (m.basic as f64 * p[0] + m.shape as f64 * p[1] + m.adaptive as f64 * p[2])
                            / (m.basic + m.shape + m.adaptive) as f64
                    };
                    for (error, prob) in brier[tier].iter_mut().zip([
                        p[2],
                        mix(m),
                        p[tier],
                        mix(now),
                        mix(rolling),
                        mix(updated),
                        mix(updated_rolling),
                    ]) {
                        *error += (prob - f64::from(c.action == action)).powi(2);
                    }
                }
                Ok(action)
            })
            .unwrap();
        }
        form.observe(strength::completed(&g.position(None)));
    }
    for t in 0..3 {
        let n = decisions[t];
        println!(
            "L{} level Brier={:?}, adaptive share={:?}",
            t + 1,
            level_errors[t].map(|x| x / n as f64),
            adaptive_share[t].map(|x| x / n as f64)
        );
        println!(
            "L{} n={n} Brier={:?}",
            t + 1,
            brier[t].map(|s| s / n as f64)
        );
    }
    let n = decisions.iter().sum::<usize>();
    println!(
        "total n={n} level Brier={:?}, action Brier={:?}",
        mean_errors(level_errors, n),
        mean_errors(brier, n)
    );
    residuals
}

fn mean_errors<const N: usize>(errors: [[f64; N]; 3], n: usize) -> [f64; N] {
    std::array::from_fn(|i| errors.iter().map(|row| row[i]).sum::<f64>() / n as f64)
}

// 每一档动作的残差来自同一决策。仅校准集调用，验证集不搜索配比。
fn fit_policy(rows: &[[f64; 3]]) -> [usize; 3] {
    let mut best = (f64::INFINITY, [0; 3]);
    for basic in 0..=20 {
        for shape in 0..=20 - basic {
            let w = [basic, shape, 20 - basic - shape];
            let loss = rows
                .iter()
                .map(|r| {
                    r.iter()
                        .zip(w)
                        .map(|(e, z)| e * z as f64)
                        .sum::<f64>()
                        .powi(2)
                })
                .sum::<f64>();
            if loss < best.0 {
                best = (loss, w);
            }
        }
    }
    best.1
}

#[test]
fn wuhan_rollouts_treat_a_second_lai_differently_and_keep_forced_wins() {
    let mut p = turn();
    let tile = p.mapping().unwrap().lai;
    let hand = p.hand.as_mut().unwrap();
    hand[0] = tile;
    let actions = [
        Action::Discard { tile: Tile(27) },
        Action::DanGang {
            tile,
            replace: true,
        },
    ];
    let own = |p: &Position, legal_actions: &[Action]| {
        let input = DecisionInput {
            seat: Seat::A,
            rev: 2,
            position: p,
            legal_actions,
        };
        own_weights(
            &Observation::new(&input, Perception::FULL).unwrap(),
            ai::Style::Balanced,
        )
        .unwrap()
    };
    assert_eq!(own(&p, &actions), [6, 0]);
    p.hand.as_mut().unwrap()[1] = tile;
    assert_eq!(own(&p, &actions), [0, 6]);
    assert_eq!(weigh(&p, &actions, Perception::FULL), [1, 0]);
    assert_eq!(own(&p, &[Action::Hu, actions[1].clone()]), [1, 0]);
}
