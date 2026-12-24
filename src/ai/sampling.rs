//! 从单个座位的完整可见局面，抽取满足牌张约束的假设世界。
//! 权重只取自本人可见的信号，不读取实际策略或牌谱历史。
mod inference;
mod memory;

use crate::{
    Result,
    ai::{Observation, perception::Perception},
    error,
    game::Game,
    invalid,
    model::*,
    tiles::{self, Tile},
    validation,
};
use inference::Inference;
pub use inference::Signal;
#[cfg(test)]
pub(in crate::ai) use inference::read_weight;
use serde::{Deserialize, Serialize};
use serde_json::json;

// 使用与真实洗牌、选动作不同的流。低 32 位是绝对样本序号。
const DEAL_STREAM: u64 = 0x5341_4d50_0000_0000;
const MEMORY_STREAM: u64 = 0x4d45_4d4f_0000_0000;
const INFERENCE_STREAM: u64 = 0x494e_4645_0000_0000;

#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Sampling {
    #[default]
    Uniform,
    Inferred,
}

impl Sampling {
    pub fn uniform(&self) -> bool {
        *self == Self::Uniform
    }
}

pub(crate) struct Sampler {
    inference: Option<Inference>,
    view: Position,
    seat: Seat,
    unseen: [u8; 34],
    quads: Vec<Tile>,
    sea: u8,
    gaps: Option<memory::Gaps>,
}

fn check_view(p: &Position, seat: Seat) -> Result<()> {
    let mut keys = vec![];
    for (key, absent) in [
        ("dealer", p.dealer.is_none()),
        ("previous_jin_ding", p.previous_jin_ding.is_none()),
        ("indicator", p.indicator.is_none()),
        ("wall_left", p.wall_left.is_none()),
        ("phase", p.phase.is_none()),
        (
            "hand",
            p.hand.is_none() || p.partial.iter().any(|k| k == "hand"),
        ),
    ] {
        if absent {
            keys.push(key.to_string());
        }
    }
    if p.phase == Some(Phase::HaiDi) && p.drawn.is_none() {
        keys.push("drawn".into());
    }
    for s in SEATS {
        for k in ["melds", "singles", "rivers"] {
            if !p.complete(k, s) {
                keys.push(format!("{k}.{s:?}"));
            }
        }
        for (i, m) in p.groups(s).iter().enumerate() {
            let key = format!("melds.{s:?}[{i}]");
            if m.open() {
                if m.from.is_none() {
                    keys.push(format!("{key}.from"));
                }
                if m.take.is_none() {
                    keys.push(format!("{key}.take"));
                }
            } else if s == seat && m.tiles.is_empty() {
                keys.push(format!("{key}.tiles"));
            }
        }
        if p.phase == Some(Phase::HaiDi) && s != seat && !p.hand_sizes.contains_key(&s) {
            keys.push(format!("hand_sizes.{s:?}"));
        }
    }
    match p.phase {
        Some(Phase::Turn | Phase::HaiDi) if p.actor.is_none() => keys.push("actor".into()),
        Some(Phase::Claim | Phase::Rob) if p.pending.is_none() => keys.push("pending".into()),
        Some(_) => {
            validation::decision_phase(p, seat, &mut keys)?;
        }
        None => (),
    }
    if !keys.is_empty() {
        return Err(
            json!({"code":"INCOMPLETE_POSITION","missing":keys,"message":"采样所需的可见信息不完整"}),
        );
    }
    Ok(())
}

// 海底选择过后保留所摸的牌。从当前行动人往回连续持有 14 张的座位数，
// 就是已摸海底牌的张数。仅看墙余无法区分从 13 张还是 14 张开始。
fn sea_count(p: &Position, seat: Seat, left: usize) -> Result<u8> {
    let mut sea = 0;
    for i in 0..4 {
        let s = SEATS[(seat.index() + 4 - i) % 4];
        match p.hand_sizes[&s] + 3 * p.groups(s).len() {
            14 if sea == i => sea += 1,
            13 => (),
            _ => return Err(invalid("海底摸牌顺序与各家手牌张数不符")),
        }
    }
    if sea == 0 || !matches!(left + sea, 13 | 14) {
        return Err(invalid("海底摸牌张数与墙余不符"));
    }
    Ok(sea as u8)
}

impl Sampler {
    pub(crate) fn new(mut view: Position) -> Result<Self> {
        let seat = view.seat().ok_or_else(|| invalid("模拟需要本人座位视角"))?;
        if seat.others().iter().any(|&s| {
            view.groups(s)
                .iter()
                .any(|m| !m.open() && !m.tiles.is_empty())
        }) {
            return Err(invalid("不能指定其他玩家的暗杠牌面"));
        }
        // 先排除矛盾，再报告缺项。不能将没有记录的牌河当成空牌河。
        validation::consistent(&view)?;
        check_view(&view, seat)?;
        let phase = view.phase.unwrap();
        let left = view.wall_left.unwrap();
        let map = view.mapping().unwrap();
        for &target in view.xia_yu_done.iter().chain(&view.xia_yu_missed) {
            if !crate::score::rain(&view, target).is_some_and(|(from, _)| from != seat) {
                return Err(invalid("下雨记录与公开牌组或第三口供牌者不符"));
            }
        }
        let sea = if phase == Phase::HaiDi {
            view.hand_sizes
                .insert(seat, view.hand.as_ref().unwrap().len());
            sea_count(&view, seat, left)?
        } else {
            for s in SEATS {
                let size = 13 + usize::from(view.actor == Some(s)) - 3 * view.groups(s).len();
                view.hand_sizes.entry(s).or_insert(size);
            }
            0
        };
        // 补齐能唯一推导的手牌张数以后再次核对总数。暗杠虽不知牌面，但占四张实牌。
        let unseen = validation::consistent(&view)?.map(|n| 4 - n);
        let quads: Vec<_> = Tile::all()
            .filter(|&t| unseen[t.index()] == 4 && !map.special(t))
            .collect();
        let hidden = view
            .melds
            .values()
            .flatten()
            .filter(|m| !m.open() && m.tiles.is_empty())
            .count();
        if hidden > quads.len() {
            return Err(error(
                "POSITION_CONFLICT",
                "未见的完整普通牌组不足以组成所有暗杠",
            ));
        }
        Ok(Self {
            inference: None,
            view,
            seat,
            unseen,
            quads,
            sea,
            gaps: None,
        })
    }

    // 同级内战保留弃牌、副露等持牌线索，固定读牌权重，不按开局三张牌判断水平。
    pub(super) fn peers(view: Position) -> Result<Self> {
        let mut sampler = Self::new(view)?;
        sampler.inference = Some(Inference::with_weights(
            &sampler.view,
            None,
            sampler.seat,
            |_| 6,
        ));
        Ok(sampler)
    }

    pub(super) fn study(view: Position, sampling: Sampling) -> Result<Self> {
        let mut sampler = Self::new(view)?;
        if sampling == Sampling::Inferred {
            sampler.inference = Some(Inference::new(
                &sampler.view,
                None,
                sampler.seat,
                Perception::FULL,
            ));
        }
        Ok(sampler)
    }

    pub(super) fn observed(
        input: &Observation<'_>,
        perception: Perception,
        sampling: Sampling,
    ) -> Result<Self> {
        let mut sampler = Self::from_memory(input, perception)?;
        if sampling == Sampling::Inferred {
            sampler.inference = Some(Inference::new(
                &input.position,
                input.memory.as_ref(),
                input.seat,
                perception,
            ));
        }
        Ok(sampler)
    }

    pub(super) fn signals(&self) -> Option<&Seats<Signal>> {
        self.inference.as_ref().map(|i| &i.signals)
    }

    pub(crate) fn draw(&self, seed: &str, index: u32) -> Result<Game> {
        let mut rng = tiles::stream_rng(seed, DEAL_STREAM | u64::from(index))?;
        let mut view = self.view.clone();
        let mut remaining = self.unseen;
        let mut quads = self.quads.clone();
        // 按座位和成组顺序逐一分配。只从尚有四张的普通牌面中等概率无放回选择。
        for meld in view
            .melds
            .values_mut()
            .flatten()
            .filter(|m| !m.open() && m.tiles.is_empty())
        {
            let i = tiles::uniform(&mut rng, quads.len());
            let tile = quads.swap_remove(i);
            remaining[tile.index()] = 0;
            meld.tiles = vec![tile; 4];
        }
        let mut pool: Vec<_> = Tile::all()
            .flat_map(|t| std::iter::repeat_n(t, usize::from(remaining[t.index()])))
            .collect();
        if let Some(gaps) = &self.gaps {
            let mut memory_rng = tiles::stream_rng(seed, MEMORY_STREAM | u64::from(index))?;
            gaps.fill(&mut view, &mut pool, &mut memory_rng)?;
        }
        tiles::shuffle(&mut rng, &mut pool);
        if let Some(inference) = &self.inference {
            let sizes = self.seat.others().map(|s| view.hand_sizes[&s]);
            if sizes.iter().sum::<usize>() > pool.len() {
                return Err(error("SAMPLE_CONFLICT", "未见牌不足以分配手牌"));
            }
            inference.refine(
                &mut pool,
                sizes,
                &mut tiles::stream_rng(seed, INFERENCE_STREAM | u64::from(index))?,
            );
        }
        let mut hands = Seats::from([(self.seat, view.hand.take().unwrap())]);
        for s in self.seat.others() {
            let offset = pool
                .len()
                .checked_sub(view.hand_sizes[&s])
                .ok_or_else(|| error("SAMPLE_CONFLICT", "未见牌不足以分配手牌"))?;
            let mut hand = pool.split_off(offset);
            hand.sort_unstable();
            hands.insert(s, hand);
        }
        if Some(pool.len()) != view.wall_left {
            return Err(error("SAMPLE_CONFLICT", "分配后墙余不符"));
        }
        Game::from_sample(view, hands, pool.into(), self.sea)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RULESET, model::Seat::*};

    pub(super) fn view() -> Position {
        validation::read_position(&json!({
            "ruleset":RULESET,"viewer":"A","dealer":"B","previous_jin_ding":"D",
            "phase":"turn","actor":"A","wall_left":73,"indicator":"4b",
            "hand":["4w","5w","6w","7t","8t","9t","2b","2b"],
            "drawn":{"tile":"2b","source":"normal"},
            "melds":{
                "A":[{"type":"an_gang","tiles":["1z","1z","1z","1z"]},
                    {"type":"chi","tiles":["1w","2w","3w"],"take":"3w","from":"D"}],
                "B":[{"type":"an_gang"},{"type":"an_gang"}],
                "C":[{"type":"peng","tiles":["2z","2z","2z"],"take":"2z","from":"D"}],"D":[]},
            "rivers":{"A":["1t"],"B":[],"C":["2t"],"D":["2t"]},
            "singles":{"A":["3b"],"B":["5z"],"C":["5b"],"D":[]}
        }))
        .unwrap()
    }

    #[test]
    fn forgotten_tiles_sources_and_wall_do_not_change_the_sample() {
        use crate::ai::{DecisionInput, Observation, perception::Perception};
        let original = view();
        let mut changed = original.clone();
        changed.rivers.get_mut(&B).unwrap().push(Tile(23));
        changed.wall_left = Some(72);
        changed.melds.get_mut(&C).unwrap()[0].from = Some(B);
        validation::consistent(&changed).unwrap();
        let sampler = |p: &Position| {
            let input = DecisionInput {
                position: p,
                legal_actions: &[],
                rev: 0,
                seat: A,
            };
            let memory = Perception::PRESETS[0];
            Sampler::observed(
                &Observation::new(&input, memory).unwrap(),
                memory,
                Sampling::Inferred,
            )
            .unwrap()
        };
        let (left, right) = (sampler(&original), sampler(&changed));
        for i in 0..8 {
            let a = left.draw("9", i).unwrap();
            let b = right.draw("9", i).unwrap();
            for s in SEATS {
                assert_eq!(json!(a.position(Some(s))), json!(b.position(Some(s))));
            }
        }
    }

    #[test]
    fn reconstructed_views_preserve_all_five_memory_presets() {
        use crate::ai::{DecisionInput, Observation, perception::Perception};
        let mut p = view();
        p.rivers.get_mut(&D).unwrap().extend([
            Tile(3),
            Tile(3),
            Tile(4),
            Tile(5),
            Tile(6),
            Tile(7),
            Tile(8),
        ]);
        p.wall_left = Some(66);
        validation::consistent(&p).unwrap();
        let observe = |p: &Position, memory: Perception| {
            let input = DecisionInput {
                position: p,
                legal_actions: &[],
                rev: 42,
                seat: A,
            };
            let observed = Observation::new(&input, memory).unwrap();
            (
                Sampler::observed(&observed, memory, Sampling::Inferred).unwrap(),
                json!(observed.memory),
            )
        };
        for memory in Perception::PRESETS {
            let (sampler, before) = observe(&p, memory);
            for i in 0..8 {
                let sampled = sampler.draw("992", i).unwrap().position(Some(A));
                validation::consistent(&sampled).unwrap();
                assert_eq!(observe(&sampled, memory).1, before);
                if memory == Perception::FULL {
                    assert_eq!(sampled.rivers, p.rivers);
                    assert_eq!(sampled.wall_left, p.wall_left);
                }
            }
        }
    }

    #[test]
    fn complete_quads_are_disjoint_and_only_exposed_to_their_owner() {
        let p = view();
        let sampler = Sampler::new(p.clone()).unwrap();
        let mut distinct = std::collections::BTreeSet::new();
        for index in 0..64 {
            let g = sampler.draw("731", index).unwrap();
            let own = g.position(Some(A));
            assert_eq!(own.hand, p.hand);
            assert_eq!(own.wall_left, Some(73));
            assert_eq!(
                own.hand_sizes,
                Seats::from([(A, 8), (B, 7), (C, 10), (D, 13)])
            );
            assert_eq!(json!(own.melds), json!(p.melds));
            assert_eq!(own.rivers, p.rivers);
            assert_eq!(own.singles, p.singles);
            assert_eq!(json!(own.drawn), json!(p.drawn));
            let b = g.position(Some(B));
            assert!(b.groups(A)[0].tiles.is_empty());
            assert!(b.drawn.is_none());
            for m in b.groups(B) {
                let t = m.tiles[0];
                assert_eq!(m.tiles, vec![t; 4]);
                assert_eq!(sampler.unseen[t.index()], 4);
                assert!(!p.mapping().unwrap().special(t));
            }
            assert_ne!(b.groups(B)[0].tiles, b.groups(B)[1].tiles);
            distinct.insert(b.hand);
            for s in SEATS {
                let next = g.position(Some(s));
                validation::consistent(&next).unwrap();
                assert_eq!(next.hand.as_ref().unwrap().len(), next.hand_sizes[&s]);
            }
        }
        assert!(distinct.len() > 1);
    }

    #[test]
    fn reject_revealed_or_impossible_opponent_kongs() {
        let mut p = view();
        p.melds.get_mut(&B).unwrap()[0].tiles = vec![Tile(32); 4];
        assert!(Sampler::new(p).is_err());
        let mut p = view();
        let counts = validation::counts(&p).unwrap();
        for t in Tile::all() {
            if counts[t.index()] == 0 && !p.mapping().unwrap().special(t) {
                p.rivers.get_mut(&B).unwrap().push(t);
                *p.wall_left.as_mut().unwrap() -= 1;
            }
        }
        validation::consistent(&p).unwrap();
        assert_eq!(Sampler::new(p).err().unwrap()["code"], "POSITION_CONFLICT");
    }

    #[test]
    fn hidden_history_is_not_transferred_to_a_different_player() {
        let mut p = view();
        p.melds.insert(
            C,
            crate::parse(&json!([
                {"type":"peng","tiles":["1b","1b","1b"],"take":"1b","from":"D"},
                {"type":"peng","tiles":["7b","7b","7b"],"take":"7b","from":"B"},
                {"type":"peng","tiles":["9b","9b","9b"],"take":"9b","from":"D"}
            ]))
            .unwrap(),
        );
        p.rules.tui_jin_stop_hu = true;
        p.rules.xia_yu_duration = crate::rules::RainDuration::FirstChance;
        p.tui_jin_missed = true;
        p.tui_jin_pending = true;
        p.guo_shui = Some(GuoShuiState::All(GuoShui::Blocked));
        p.xia_yu_done = vec![C];
        p.xia_yu_missed = vec![C];
        let g = Sampler::new(p).unwrap().draw("7", 0).unwrap();
        let me = g.position(Some(A));
        assert!(me.tui_jin_missed && me.tui_jin_pending && me.guo_shui.is_some());
        assert_eq!(me.xia_yu_done, vec![C]);
        assert_eq!(me.xia_yu_missed, vec![C]);
        for other in [Some(B), Some(C), Some(D), None] {
            let v = g.position(other);
            assert!(!v.tui_jin_missed && !v.tui_jin_pending && v.guo_shui.is_none());
            assert!(v.xia_yu_done.is_empty() && v.xia_yu_missed.is_empty());
        }
    }

    #[test]
    fn only_new_interim_payments_count_after_resuming() {
        // A 已有一组暗杠。打出红中后首次达到七皮或十杠才结算。
        for (singles, expected) in [
            (vec!["3b", "3b", "3b", "3b", "4b", "4b"], Some("qi_pi")),
            (vec!["3b", "3b", "3b", "3b", "4b", "4b", "4b"], None),
            (vec!["3b", "3b", "3b", "3b", "4b", "5b"], Some("shi_gang")),
            (vec!["3b", "3b", "3b", "3b", "4b", "4b", "5b"], None),
        ] {
            let mut p = view();
            p.wall_left = Some(p.wall_left.unwrap() + p.single(A).len() - singles.len());
            p.singles.insert(A, crate::parse(&json!(singles)).unwrap());
            p.hand.as_mut().unwrap()[0] = tiles::RED;
            let mut g = Sampler::new(p).unwrap().draw("12", 0).unwrap();
            g.step_with(|_, _, _| {
                Ok(Action::DanGang {
                    tile: tiles::RED,
                    replace: false,
                })
            })
            .unwrap();
            let settled = g.last_events().iter().find(|e| e["type"] == "settled");
            assert_eq!(settled.and_then(|e| e["entry"]["kind"].as_str()), expected);
        }
    }

    #[test]
    fn round_trip_all_draws_and_the_four_sea_passes() {
        let mut original = Game::create(&json!({"ruleset":RULESET,"game_id":"sea","dealer":"B",
            "setup":{"kind":"seeded","seed":"53","shuffle":tiles::SHUFFLE}}))
        .unwrap();
        let mut sea = 0;
        while !original.ended() {
            let public = original.position(None);
            let seat = public
                .actor
                .unwrap_or_else(|| public.pending.unwrap().from.next());
            let p = original.position(Some(seat));
            let sampler = Sampler::new(p.clone()).unwrap();
            let mut sampled = sampler.draw("61", 0).unwrap();
            assert_eq!(json!(sampled.position(Some(seat))), json!(p));
            assert_eq!(sampled.legal(seat), original.legal(seat));
            if p.phase == Some(Phase::HaiDi) {
                sea += 1;
                assert_eq!(sampler.sea, sea);
                for _ in sea..=4 {
                    sampled.step_with(|_, _, _| Ok(Action::Pass)).unwrap();
                }
                assert!(sampled.ended());
            }
            original
                .step_with(|g, s, ph| {
                    if ph != Phase::Turn {
                        return Ok(Action::Pass);
                    }
                    Ok(g.legal(s)
                        .into_iter()
                        .find(|a| {
                            matches!(
                                a,
                                Action::Discard { .. } | Action::DanGang { replace: false, .. }
                            )
                        })
                        .unwrap())
                })
                .unwrap();
        }
        assert_eq!(sea, 4);
    }
}

#[cfg(test)]
mod accuracy;
