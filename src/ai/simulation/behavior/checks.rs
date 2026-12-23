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
                            let adaptive = weights(&Observation::new(&input, Perception::FULL)?)?;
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
    weights(&Observation::new(&input, perception).unwrap()).unwrap()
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
        let model = Model::new(&o).unwrap();
        (model.danger(t), model.danger(Tile(21)))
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
