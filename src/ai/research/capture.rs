//! 在动作生效前，从本家视角识别研究机会。抽样不读取本副结果。
use super::*;
use crate::{
    ai::{Reason, wuhan::Table},
    score,
};
use rand_core::RngCore;
use std::collections::BTreeMap;

fn tags(input: &DecisionInput<'_>, eval: &Evaluation) -> Vec<&'static str> {
    use Action::*;
    let p = input.position;
    let s = input.seat;
    let moves = input.legal_actions;
    let map = p.mapping().unwrap();
    let mut tags = Vec::new();
    let mut tag = |yes, key| {
        if yes {
            tags.push(key)
        }
    };
    let claim = moves
        .iter()
        .any(|a| matches!(a, Chi { .. } | Peng | DianGang));
    let pi = moves
        .iter()
        .any(|a| matches!(a,DanGang{tile,..} if map.pi.contains(tile)));
    let lai = moves
        .iter()
        .any(|a| matches!(a,DanGang{tile,..} if *tile==map.lai));
    tag(claim && p.openings(s) == 0, "first_open");
    tag(pi, "pi");
    tag(
        lai && p
            .hand
            .as_ref()
            .unwrap()
            .iter()
            .filter(|t| **t == map.lai)
            .count()
            == 1,
        "last_lai",
    );
    tag(claim && p.openings(s) == 3, "fourth_open");
    tag(
        claim
            && p.openings(s) == 2
            && p.pending.is_some_and(|x| {
                x.tile.suit() < 3
                    && p.groups(s)
                        .iter()
                        .all(|m| m.tiles.iter().all(|t| t.suit() == x.tile.suit()))
            }),
        "third_suit",
    );
    tag(moves.contains(&Hu), "win_or_pass");
    tag(
        eval.candidates
            .iter()
            .any(|c| c.win.as_ref().is_some_and(|w| w["size"] == "xiao_hu")),
        "small_win",
    );
    tag(
        eval.candidates
            .iter()
            .any(|c| c.reasons.contains(&Reason::MissRain)),
        "rain",
    );
    tag(pi && score::push_obligation(p, s, 1), "push");
    tag(
        moves.iter().any(|a| matches!(a, JiaGang { .. })),
        "add_kong",
    );
    // 只标可能改变本人公开番数的选择。普通硬自摸小和为统一比较口径。
    let floor = Table::new(p).minimum(s);
    let fixed = score::fixed_fan(p, s);
    let crosses = |line| {
        floor + 1 == line
            && eval
                .candidates
                .iter()
                .any(|c| c.facts.as_ref().is_some_and(|f| f.fixed_fan > fixed))
    };
    tag(crosses(6), "six_gap");
    tag(crosses(10), "gold_gap");
    tags
}

#[derive(Default)]
pub(super) struct Capture {
    pub counts: BTreeMap<&'static str, usize>,
    pub examples: BTreeMap<&'static str, (u64, Value)>,
}

impl Capture {
    pub fn observe(
        &mut self,
        input: &DecisionInput<'_>,
        context: (&Evaluation, &[&'static str]),
        action: &Action,
        mask: usize,
        rng: &mut impl RngCore,
        keep: bool,
    ) {
        let (eval, extra) = context;
        for key in tags(input, eval).into_iter().chain(extra.iter().copied()) {
            *self.counts.entry(key).or_default() += 1;
            if !keep {
                continue;
            }
            // 每个牌墙每类至多保留一个例子，跨线程合并后仍可按随机排序截取。
            let priority = rng.next_u64();
            if self.examples.get(key).is_some_and(|(k, _)| *k <= priority) {
                continue;
            }
            self.examples.insert(
                key,
                (
                    priority,
                    json!({
                        "seat":input.seat,"rev":input.rev,"selected":action,"mask":mask,
                        "position":input.position,"actions":input.legal_actions
                    }),
                ),
            );
        }
    }
}
