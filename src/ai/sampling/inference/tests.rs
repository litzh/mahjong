use super::*;
use crate::{
    ai::sampling::{Sampler, Sampling, tests::view},
    model::Seat::*,
    parse,
};
use serde_json::json;

#[test]
fn early_discards_change_the_weight_only_for_their_owner() {
    let mut p = view();
    p.rivers.insert(B, vec![Tile(3), Tile(4), Tile(6)]);
    p.rivers.insert(D, vec![Tile(30), Tile(29), Tile(8)]);
    p.wall_left = Some(68);
    let inference = Inference::new(&p, None, A, Perception::FULL);
    assert_eq!(inference.signals[&B].read_weight, 0);
    assert_eq!(inference.signals[&B].open_melds, 0); // 两个暗杠
    assert_eq!(inference.signals[&D].read_weight, 6);
    assert_eq!(inference.signals[&D].known_discards, 5);
    let map = inference.map;
    assert_eq!(inference.priors[0].strength, 0);
    assert_eq!(inference.priors[0].bias[3], 0);
    assert!(inference.priors[0].bias[map.lai.index()] > 0);
    assert!(inference.priors[0].bias[map.pi[0].index()] < 0);
    assert!(inference.priors[2].bias[8] < inference.priors[2].bias[0]);
    assert_eq!(read_weight(&[Tile(29)], true), 3);
    assert_eq!(read_weight(&p.rivers[&D], false), 2);
}

#[test]
fn swaps_preserve_inventory_and_prefer_recent_over_old_discards() {
    let mut p = view();
    p.rivers.insert(
        C,
        parse(&json!(["3z", "4z", "9w", "1w", "5t", "9t"])).unwrap(),
    );
    p.wall_left = Some(68);
    let inference = Inference::new(&p, None, A, Perception::FULL);
    let c = &inference.priors[1];
    assert!(c.bias[26] < c.bias[8]); // 同样是九，最近打的九条降权更多
    assert!(c.bias[25] < c.bias[7]); // 邻张八条、八万
    let mut pool: Vec<_> = Tile::all().flat_map(|t| [t; 4]).collect();
    let expected = pool.clone();
    let mut rng = tiles::stream_rng("190", 0).unwrap();
    for _ in 0..32 {
        inference.refine(&mut pool, [7, 10, 13], &mut rng);
        let mut sorted = pool.clone();
        sorted.sort();
        assert_eq!(sorted, expected);
    }
}

#[test]
fn directions_can_overlap_and_mixed_melds_remove_a_suit_signal() {
    let mut p = view();
    p.melds.insert(
        C,
        parse(&json!([
            {"type":"peng","tiles":["2w","2w","2w"],"from":"B","take":"2w"},
            {"type":"peng","tiles":["8w","8w","8w"],"from":"D","take":"8w"},
            {"type":"an_gang"}
        ]))
        .unwrap(),
    );
    let signal = |p: &Position| Inference::new(p, None, A, Perception::FULL).signals[&C];
    let s = signal(&p);
    assert_eq!(s.qing_suit, Some("w"));
    assert!(s.peng_peng && s.jiang_yi_se && !s.feng_yi_se);
    p.melds.get_mut(&C).unwrap()[1] = parse(&json!(
        {"type":"chi","tiles":["5t","6t","7t"],"from":"B","take":"5t"}
    ))
    .unwrap();
    let s = signal(&p);
    assert_eq!(s.qing_suit, None);
    assert!(!s.peng_peng && !s.jiang_yi_se && !s.feng_yi_se);
    p.melds.insert(
        C,
        parse(&json!([
            {"type":"peng","tiles":["3z","3z","3z"],"from":"D","take":"3z"},
            {"type":"peng","tiles":["4z","4z","4z"],"from":"B","take":"4z"}
        ]))
        .unwrap(),
    );
    let s = signal(&p);
    assert!(s.peng_peng && s.feng_yi_se && !s.jiang_yi_se);
    assert_eq!(s.qing_suit, None);
}

#[test]
fn hand_weight_does_not_depend_on_the_order_of_insertion() {
    let map = view().mapping().unwrap();
    for strength in 0..=6 {
        for pung in [true, false] {
            let prior = Prior {
                bias: [0; 34],
                strength,
                pung,
            };
            let weight = |tiles: &[u8]| {
                let mut hand = [0; 34];
                tiles
                    .iter()
                    .map(|&i| {
                        let v = prior.add(&hand, Tile(i), map);
                        hand[i as usize] += 1;
                        v
                    })
                    .sum::<i16>()
            };
            assert_eq!(
                weight(&[0, 1, 2, 2, 3, 5, 7, 8]),
                weight(&[1, 7, 0, 8, 2, 5, 2, 3])
            );
            assert_eq!(weight(&[8, 9, 10]), weight(&[9, 10]));
            assert_eq!(weight(&[27, 28, 29]), 0);
            assert_eq!(weight(&[10, 11, 12]), 0);
        }
    }
}

#[test]
fn sampling_favors_a_matching_suit_and_downweights_recent_discards_without_banning_them() {
    let mut p = view();
    p.melds.insert(
        C,
        parse(&json!([
            {"type":"peng","tiles":["5t","5t","5t"],"from":"D","take":"5t"},
            {"type":"chi","tiles":["3t","4t","5t"],"from":"B","take":"3t"}
        ]))
        .unwrap(),
    );
    p.rivers
        .insert(C, parse(&json!(["3z", "4z", "9w", "6w"])).unwrap());
    p.wall_left = Some(70);
    let measure = |mode| {
        let sampler = Sampler::study(p.clone(), mode).unwrap();
        let mut same_suit = 0;
        let mut recent = 0;
        for i in 0..512 {
            let g = sampler.draw("722", i).unwrap();
            let hand = g.position(Some(C)).hand.unwrap();
            assert_eq!(hand.len(), 7);
            same_suit += hand.iter().filter(|t| t.suit() == 2).count();
            recent += hand.iter().filter(|&&t| t == Tile(5)).count();
            if i < 4 {
                assert_eq!(g.position(Some(A)).rivers, p.rivers);
                assert_eq!(g.remaining(), 70);
            }
        }
        (same_suit, recent)
    };
    let uniform = measure(Sampling::Uniform);
    let inferred = measure(Sampling::Inferred);
    assert!(
        inferred.0 > uniform.0 && inferred.1 > 0 && inferred.1 < uniform.1,
        "{uniform:?} vs {inferred:?}"
    );
}

// 每副各有一位 L1/L2/L3，轮流多配一位。按座位第一次看到的 1、2、3 张
// 有序牌河分别计数，避免存活时间长的玩家对同一前缀重复贡献样本。
#[test]
#[ignore = "离线校准模拟打法的混合比例"]
fn calibrate_opponent_models() {
    use crate::{
        RULESET,
        ai::{Profile, Strategy},
        game::Game,
    };
    let levels = [Strategy::Basic, Strategy::Heuristic, Strategy::Intermediate];
    let mut counts = [[[0usize; 7]; 3]; 3];
    for i in 0..480 {
        let labels = SEATS.map(|s| (s.index() + i / 4) % 3);
        let mut game = Game::create(&json!({
            "game_id":"calibrate","ruleset":RULESET,"dealer":SEATS[i%4],
            "setup":{"kind":"seeded","shuffle":tiles::SHUFFLE,"seed":(21001+i).to_string()},
        }))
        .unwrap();
        let mut seen = [0; 4];
        while !game.ended() && seen.iter().any(|&n| n < 3) {
            game.step_with(|g, s, _| {
                g.evaluate(s, Profile::new(levels[labels[s.index()]]), "6143", None)?
                    .select("6143")
                    .map(Option::unwrap)
            })
            .unwrap();
            let view = game.position(None);
            for s in SEATS {
                let river = &view.rivers[&s];
                let k = s.index();
                if river.len() > seen[k] && seen[k] < 3 {
                    counts[seen[k]][labels[k]][read_weight(river, true) as usize] += 1;
                    seen[k] += 1;
                }
            }
        }
    }
    assert_eq!(counts, crate::ai::simulation::opponents::CALIBRATION);
}
