use super::*;
use crate::{
    RULESET,
    ai::{Profile, Strategy},
    game::Game,
    model::*,
    tiles,
};
use serde_json::json;

// 桌上各有一名 L1/L2/L3，再轮流多配一名。洗座位的随机流与真实摸牌、动作无关。
fn collect(i: usize, rules: crate::Rules) -> Vec<(Features, usize)> {
    let mut tier = [0, 1, 2, i % 3];
    let mut rng = tiles::stream_rng("7261", i as u64).unwrap();
    for k in (1..4).rev() {
        tier.swap(k, tiles::uniform(&mut rng, k + 1));
    }
    let levels = [Strategy::Basic, Strategy::Heuristic, Strategy::Intermediate];
    let mut game = Game::create_with_rules(
        &json!({
            "game_id":"train","ruleset":RULESET,"dealer":SEATS[i%4],
            "setup":{"kind":"seeded","shuffle":tiles::SHUFFLE,"seed":(25001+i).to_string()}
        }),
        rules,
    )
    .unwrap();
    let mut data = vec![];
    let mut last = [Features::default(); 4];
    while !game.ended() {
        game.step_with(|g, s, _| {
            g.evaluate(s, Profile::new(levels[tier[s.index()]]), "7231", None)?
                .select("7231")
                .map(Option::unwrap)
        })
        .unwrap();
        let p = game.position(None);
        for s in SEATS {
            let j = s.index();
            let f = Features::observe(&p.rivers[&s], p.groups(s));
            if last[j] != f {
                data.push((f, tier[j]));
                last[j] = f;
            }
        }
    }
    data
}

// 带 L2 惩罚的三分类 softmax 回归。固定批次和迭代次数，量化为 1/16 自然对数单位。
#[test]
#[ignore = "按训练时的规则分别复现 v6 和 v8 的等级识别系数，使用 release"]
fn calibrate_strength() {
    for (rules, expected, model) in [
        (crate::Rules::V4, 23511, V6),
        (crate::Rules::default(), 23508, V8),
    ] {
        let (n, fitted) = train(rules);
        println!("training: n={n} coefficients={fitted:?}");
        assert_eq!(n, expected);
        assert_eq!(fitted, model.coefficients);
    }
}

fn train(rules: crate::Rules) -> (usize, [[i16; N]; 2]) {
    let data: Vec<_> = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..8)
            .map(|start| {
                scope.spawn(move || {
                    (start..768)
                        .step_by(8)
                        .flat_map(|i| collect(i, rules))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        jobs.into_iter()
            .flat_map(|job| job.join().unwrap())
            .collect()
    });
    let mut w = [[0f64; N]; 3];
    for _ in 0..300 {
        let mut grad = [[0.; N]; 3];
        for &(Features(x), label) in &data {
            let scores = w.map(|row| {
                row.iter()
                    .zip(x)
                    .map(|(a, b)| a * f64::from(b))
                    .sum::<f64>()
                    .exp()
            });
            let total = scores.iter().sum::<f64>();
            for (i, row) in grad.iter_mut().enumerate() {
                let err = f64::from(i == label) - scores[i] / total;
                for (v, n) in row.iter_mut().zip(x) {
                    *v += err * f64::from(n);
                }
            }
        }
        for (row, d) in w.iter_mut().zip(grad) {
            for (x, g) in row.iter_mut().zip(d) {
                *x += 0.6 * (g - 20.0 * *x) / data.len() as f64;
            }
        }
    }
    let quantized = [0, 1]
        .map(|l| std::array::from_fn::<_, N, _>(|i| ((w[l][i] - w[2][i]) * 16.).round() as i16));
    (data.len(), quantized)
}

#[test]
fn exposed_choices_and_possible_links_are_public_but_hidden_kongs_are_not() {
    let groups: Vec<Meld> = serde_json::from_value(json!([
        {"type":"chi","tiles":["1w","2w","3w"],"take":"2w","from":"A"},
        {"type":"peng","tiles":["6w","6w","6w"],"take":"6w","from":"D"},
        {"type":"an_gang","tiles":["7t","7t","7t","7t"]}
    ]))
    .unwrap();
    let mut river: Vec<Tile> =
        serde_json::from_value(json!(["1w", "2w", "4w", "7b", "7b", "1z", "2z"])).unwrap();
    let full = V6.estimate(&river, &groups, [0; 2], 0, 8);
    let e = full.evidence.unwrap();
    assert_eq!((e.chi, e.peng, e.kong, e.links), (1, 1, 0, 3));
    let bare = V6.estimate(&river, &[], [0; 2], 0, 8);
    assert_ne!(e.likelihood, bare.evidence.unwrap().likelihood);
    river.push(Tile(28));
    assert_eq!(full, V6.estimate(&river, &groups[..2], [0; 2], 0, 8));
    let mut outside = groups.clone();
    outside[0].take = Some(Tile(0));
    assert_ne!(
        e.likelihood,
        V6.estimate(&river, &outside, [0; 2], 0, 8)
            .evidence
            .unwrap()
            .likelihood
    );
}

#[test]
fn every_quota_is_filled_and_reused_when_the_same_sample_is_revisited() {
    use crate::ai::{
        DecisionInput,
        simulation::{Model, Player},
    };
    let p: Position = serde_json::from_value(json!({
        "ruleset":RULESET,"viewer":"D","dealer":"A","indicator":"4b","hand":["1w"],
        "rivers":{"A":["4w","5w","7b"],"B":["1z","5z","9t"],"C":[],"D":[]}
    }))
    .unwrap();
    let input = DecisionInput {
        seat: Seat::D,
        rev: 15,
        position: &p,
        legal_actions: &[],
    };
    let o = Observation::new(&input, Perception::FULL).unwrap();
    for n in [2, 3, 4, 7, 8, 16, 32, 64] {
        let mut cfg: Config =
            serde_json::from_value(json!({"sample_seed":"912","sample_offset":10,"samples":n}))
                .unwrap();
        let mixes = cfg.stratify(&o, Perception::FULL, None, 6).unwrap();
        let rows = (10..10 + n)
            .map(|i| cfg.players(input.seat, i).unwrap())
            .collect::<Vec<_>>();
        for (s, m) in mixes {
            let mut totals = [0; 3];
            for (i, row) in rows.iter().enumerate().rev() {
                assert_eq!(
                    json!(cfg.players(input.seat, i as u32 + 10).unwrap()),
                    json!(row)
                );
                let class = match row[&s] {
                    Player::Policy(p) if p.strategy == Strategy::Basic => 0,
                    Player::Modeled {
                        model: Model::Shape,
                        ..
                    } => 1,
                    Player::Modeled {
                        model: Model::Adaptive,
                        ..
                    } => 2,
                    _ => unreachable!(),
                };
                totals[class] += 1;
            }
            assert_eq!(totals, [m.basic, m.shape, m.adaptive]);
        }
    }
}

#[test]
fn the_same_visible_links_are_scored_and_decayed_separately_by_model() {
    let p: Position = serde_json::from_value(json!({
        "ruleset":RULESET,"viewer":"public","dealer":"A","indicator":"4b",
        "rivers":{"A":["1w","2w","3w","4w"],"B":[],"C":[],"D":[]}
    }))
    .unwrap();
    let (before, after) = completed(&p);
    assert_eq!(before[0][0] - after[0][0], 3);
    assert_eq!(before[0][1], after[0][1]);
    let mut form = Form::default();
    form.observe((before, after));
    let v8 = form.logits_v8.unwrap();
    assert_ne!(form.logits[0], v8[0]);
    form.observe(([[0; 2]; 4], [[0; 2]; 4]));
    assert_eq!(
        form.logits_v8.unwrap()[0][0],
        (3 * i16::from(v8[0][0]) / 4) as i8
    );
    assert_eq!(form.hands, 2);
}

#[test]
fn history_uses_fixed_seats_decays_and_can_change_direction() {
    let mut form = Form::default();
    let first = [[64, 0], [-64, -64], [0, 0], [0, 0]];
    form.observe((first, first));
    assert_eq!(form.logits, [[48, 0], [-48, -48], [0, 0], [0, 0]]);
    form.observe(([[0; 2]; 4], [[0; 2]; 4]));
    assert_eq!(form.logits[0], [36, 0]);
    for _ in 0..12 {
        let next = [[-64, 0], [0, 64], [0, 0], [0, 0]];
        form.observe((next, next));
    }
    assert_eq!(form.logits, [[-96, 0], [0, 96], [0, 0], [0, 0]]);
    assert_eq!(form.hands, 14);
}
