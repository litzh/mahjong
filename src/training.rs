//! 训练与本地牌桌共用的特征，常规协议不开放模型或文件加载。
mod branches;
mod lai;
mod small;
pub use branches::{diagnose, replay_lai, replay_small};
#[cfg(feature = "web")]
pub(crate) use small::general as continue_hu;

mod features;
use crate::{
    Result,
    ai::{self, DecisionInput, Profile, Strategy},
    game::Game,
    invalid,
    model::*,
    score::Outcome,
    tiles,
};
pub use features::{ACTION, INPUT, MAX_ACTIONS, ROW, SCHEMA, STATE};
use serde_json::json;

fn create(wall: u64) -> Result<Game> {
    Game::create(
        &json!({"game_id":"train","ruleset":crate::RULESET,"dealer":SEATS[((wall-1)%4) as usize],
        "setup":{"kind":"seeded","shuffle":tiles::SHUFFLE,"seed":wall.to_string()}}),
    )
}

pub(crate) fn encode_game(g: &Game, s: Seat, legal: &[Action], aux: bool) -> Result<[u8; INPUT]> {
    let input = DecisionInput {
        seat: s,
        rev: g.rev,
        position: &g.position(Some(s)),
        legal_actions: legal,
    };
    let facts = aux
        .then(|| Profile::new(Strategy::Heuristic).evaluate(&input))
        .transpose()?;
    features::encode(&input, &g.visible_events(Some(s), -1), facts.as_ref())
}

fn verify(g: &Game) -> Result<()> {
    let replay = Game::load(&json!({"record":g.export(),"game_id":"verify"}))?;
    if replay.rev != g.rev || replay.summary()["outcome"] != g.summary()["outcome"] {
        return Err(invalid("训练牌谱回放不一致"));
    }
    Ok(())
}

fn demonstration(wall: u64, bot_seed: &str) -> Result<Vec<u8>> {
    let mut game = create(wall)?;
    let teacher = Profile::new(Strategy::Heuristic);
    let mut rows = Vec::with_capacity(ROW * 64);
    let seed = tiles::derive_seed(bot_seed, wall)?;
    while !game.ended() {
        if game.rev >= 1024 {
            return Err(invalid("示范牌局超长"));
        }
        let step = game.step_with(|g, s, _| {
            let legal = g.legal(s);
            if let [a] = &legal[..] {
                return Ok(a.clone());
            }
            let input = DecisionInput {
                seat: s,
                rev: g.rev,
                position: &g.position(Some(s)),
                legal_actions: &legal,
            };
            let ev = teacher.evaluate(&input)?;
            let a = ev.select(&seed)?.ok_or_else(|| invalid("教师未选动作"))?;
            let selected = legal
                .iter()
                .position(|c| *c == a)
                .ok_or_else(|| invalid("教师动作非法"))?;
            let mut row = [0u8; ROW];
            row[..INPUT].copy_from_slice(&features::encode(
                &input,
                &g.visible_events(Some(s), -1),
                Some(&ev),
            )?);
            for (i, c) in ev.candidates.iter().enumerate() {
                row[INPUT + i] = (255. * c.probability).round() as u8;
            }
            row[ROW - 8..ROW - 4].copy_from_slice(&[
                s.index() as u8,
                legal.len() as u8,
                selected as u8,
                input.position.phase.unwrap() as u8,
            ]);
            rows.extend_from_slice(&row);
            Ok(a)
        })?;
        if step["rejected"].as_object().is_some_and(|m| !m.is_empty()) {
            return Err(invalid("示范响应被拒绝"));
        }
    }
    verify(&game)?;
    let result = Outcome::read(&game.summary()["outcome"], Seat::A)?;
    for row in rows.as_chunks_mut::<ROW>().0 {
        let seat = SEATS[row[ROW - 8] as usize];
        let net = i32::try_from(result.delta[&seat].0).map_err(|_| invalid("净分溢出"))?;
        row[ROW - 4..].copy_from_slice(&net.to_le_bytes());
    }
    Ok(rows)
}

/// 每面墙生成一次，四家意图均在裁决前记录，乱序完成的线程按种子顺序合并。
pub fn collect(
    start: u64,
    count: usize,
    bot_seed: u64,
    workers: usize,
) -> Result<(Vec<u8>, Vec<usize>)> {
    if start == 0
        || !(1..=1024).contains(&count)
        || start.checked_add(count as u64).is_none()
        || !(1..=64).contains(&workers)
    {
        return Err(invalid("采样参数越界"));
    }
    let seed = bot_seed.to_string();
    let tables =
        ai::research::parallel(count, workers, |i| demonstration(start + i as u64, &seed))?;
    let counts = tables.iter().map(|t| t.len() / ROW).collect();
    Ok((tables.concat(), counts))
}

mod env;
pub use env::{Batch, Frame, LaiResult};

/// 仅恢复目标座位自己的起手癞子数，庄家含第十四张。
pub fn opening_lai(wall: u64, seat: usize) -> Result<usize> {
    if wall == 0 || seat >= 4 {
        return Err(invalid("无效的起手墙号或座位"));
    }
    let dealer = ((wall - 1) % 4) as usize;
    let (_, tiles) = tiles::seeded(&wall.to_string())?;
    let lai = tiles::Mapping::new(tiles[53]).lai;
    Ok(tiles[..53]
        .iter()
        .enumerate()
        .filter(|&(i, &tile)| {
            let offset = if i < 48 { i / 4 } else { i };
            (dealer + offset) % 4 == seat && tile == lai
        })
        .count())
}

/// 仅用于分层采集。固定轮换座位，只根据亮出指示牌及本家起手牌筛选。
pub fn rare_roots(
    start: u64,
    n: usize,
    workers: usize,
    minimum: usize,
) -> Result<Vec<(u64, usize)>> {
    if start == 0
        || start.checked_add(n as u64).is_none()
        || !(1..=1_000_000).contains(&n)
        || !(1..=64).contains(&workers)
        || !(3..=4).contains(&minimum)
    {
        return Err(invalid("稀有局面筛选范围错误"));
    }
    let groups = ai::research::parallel(n.div_ceil(1024), workers, |batch| {
        let mut hits = vec![];
        for i in batch * 1024..n.min((batch + 1) * 1024) {
            let wall = start + i as u64;
            let seat = ((wall - 1) / 4 % 4) as usize;
            if opening_lai(wall, seat)? >= minimum {
                hits.push((wall, seat))
            }
        }
        Ok(hits)
    })?;
    Ok(groups.into_iter().flatten().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_lai_matches_real_deal_all_seats() {
        for wall in 1..=64 {
            let game = create(wall).unwrap();
            for (i, s) in SEATS.iter().enumerate() {
                let p = game.position(Some(*s));
                let lai = p.mapping().unwrap().lai;
                let n = p.hand.iter().flatten().filter(|&&t| t == lai).count();
                assert_eq!(opening_lai(wall, i).unwrap(), n);
            }
        }
    }

    #[test]
    fn hidden_hands_and_unseen_wall_do_not_change_features() {
        let game = create(1).unwrap();
        let (dice, mut wall) = tiles::seeded("1").unwrap();
        let other = (54..136).find(|&i| wall[4] != wall[i]).unwrap();
        wall.swap(4, other);
        let changed = Game::create(
            &json!({"game_id":"other","ruleset":crate::RULESET,"dealer":"A",
            "setup":{"kind":"wall","wall":wall.as_slice(),"dice":dice}}),
        )
        .unwrap();
        assert_ne!(
            game.position(Some(Seat::B)).hand,
            changed.position(Some(Seat::B)).hand
        );
        let me = Seat::A;
        assert_eq!(game.legal(me), changed.legal(me));
        for aux in [false, true] {
            assert_eq!(
                encode_game(&game, me, &game.legal(me), aux).unwrap(),
                encode_game(&changed, me, &changed.legal(me), aux).unwrap()
            );
        }
    }

    #[test]
    fn batch_and_teacher_agree_including_simultaneous_intents_and_scores() {
        let (data, counts) = collect(41, 4, 17, 2).unwrap();
        assert_eq!(collect(41, 4, 17, 1).unwrap().0, data);
        let mut offset = 0;
        let groups: Vec<_> = counts
            .iter()
            .map(|n| {
                let start = offset;
                offset += n * ROW;
                data[start..offset]
                    .as_chunks::<ROW>()
                    .0
                    .iter()
                    .collect::<Vec<_>>()
            })
            .collect();
        let mut cursors = [0; 4];
        let mut batch = Batch::new(41, 4, 3, true).unwrap();
        let initial = batch.frame();
        assert!(batch.step(&[MAX_ACTIONS; 4]).is_err());
        assert_eq!(initial, batch.frame());
        let mut simultaneous = false;
        loop {
            let (x, actors, scores) = batch.frame();
            if actors.is_empty() {
                for (i, s) in scores.into_iter().enumerate() {
                    let score = s.unwrap();
                    assert_eq!(score.iter().sum::<i64>(), 0);
                    assert_eq!(cursors[i], counts[i]);
                    for row in &groups[i] {
                        assert_eq!(
                            score[row[ROW - 8] as usize],
                            i32::from_le_bytes(row[ROW - 4..].try_into().unwrap()) as i64
                        );
                    }
                }
                break;
            }
            simultaneous |= actors.windows(2).any(|w| w[0].0 == w[1].0);
            let mut picks = vec![];
            // step_with 的响应顺序从点牌者下家起，环境对外按绝对座次列出。
            for (j, &(i, seat, n)) in actors.iter().enumerate() {
                let count = actors.iter().filter(|a| a.0 == i).count();
                let k = cursors[i];
                let row = groups[i][k..k + count]
                    .iter()
                    .find(|row| row[ROW - 8] as usize == seat)
                    .unwrap();
                assert_eq!(&row[..INPUT], &x[j * INPUT..(j + 1) * INPUT]);
                assert_eq!(n, row[ROW - 7] as usize);
                assert!(n >= 2 && row[INPUT + row[ROW - 6] as usize] > 0);
                picks.push(row[ROW - 6] as usize);
            }
            for (i, _, _) in actors {
                cursors[i] += 1;
            }
            batch.step(&picks).unwrap();
        }
        assert!(simultaneous)
    }

    #[test]
    fn mixed_bot_matches_four_l2_demonstration_and_only_exposes_learner() {
        let learner = 1;
        let mut batch = Batch::mixed(41, 4, 2, true, Some((&[[2, 0, 2, 2]; 4], 17))).unwrap();
        let (data, counts) = collect(41, 4, 17, 2).unwrap();
        let mut rows = data.as_chunks::<ROW>().0.iter();
        let groups: Vec<_> = counts
            .iter()
            .map(|n| rows.by_ref().take(*n).collect::<Vec<_>>())
            .collect();
        let mut pending: Vec<_> = groups
            .iter()
            .map(|group| group.iter().filter(|r| usize::from(r[ROW - 8]) == learner))
            .collect();
        loop {
            let (buf, actors, results) = batch.frame();
            if actors.is_empty() {
                for (i, result) in results.iter().enumerate() {
                    assert!(pending[i].next().is_none());
                    let scores = result.unwrap();
                    let mut bots = [0; 4];
                    for row in &groups[i] {
                        let s = row[ROW - 8] as usize;
                        if s != learner {
                            bots[s] += 1;
                        }
                        assert_eq!(
                            scores[s],
                            i32::from_le_bytes(row[ROW - 4..].try_into().unwrap()) as i64
                        );
                    }
                    assert_eq!(batch.robot_counts()[i], bots);
                }
                break;
            }
            let picks: Vec<_> = actors
                .iter()
                .enumerate()
                .map(|(j, &(i, s, _))| {
                    assert_eq!(s, learner);
                    let row = pending[i].next().unwrap();
                    assert_eq!(&buf[j * INPUT..(j + 1) * INPUT], &row[..INPUT]);
                    row[ROW - 6] as usize
                })
                .collect();
            batch.step(&picks).unwrap();
        }
        assert!(Batch::mixed(1, 1, 1, true, Some((&[[0, 1, 6, 7]], 17))).is_err());
        assert!(Batch::mixed(1, 1, 1, true, Some((&[], 17))).is_err());
    }

    #[test]
    fn student_callback_is_bounded_and_separate_from_protocol() {
        let q = json!({"ruleset":crate::RULESET,"candidate":{"checkpoint":"unit","aux":false},
            "baseline":{"level":1},"opponents":[{"level":1},{"level":1},{"level":1}],
            "wall_seeds":["81"],"bot_seed":"82","records":"none"});
        assert!(crate::arena::run(&q).is_err());
        let failed = crate::arena::run_student(&q, Box::new(|_| Ok(MAX_ACTIONS))).unwrap();
        assert_eq!(failed["status"], "failed");
        let ok = crate::arena::run_student(
            &q,
            Box::new(|x| {
                assert_eq!(x.len(), INPUT);
                assert!(
                    x[STATE..]
                        .as_chunks::<ACTION>()
                        .0
                        .iter()
                        .all(|a| a[36..].iter().all(|&v| v == 0))
                );
                Ok(0)
            }),
        )
        .unwrap();
        assert_eq!(ok["config"]["candidate"], q["candidate"]);
        assert_eq!(ok["summary"]["quality"]["verified_replays"], 8);
    }
}
