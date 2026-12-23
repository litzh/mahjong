//! 只使用过滤后的观察推断遗忘的公开牌。从未见实牌中先留出暗杠，再补齐牌河。
use super::*;
use crate::ai::{
    Observation,
    perception::{DiscardCount, Perception, WallView},
};
use rand_chacha::ChaCha20Rng;

pub(super) struct Gaps {
    sources: Vec<(Seat, usize, Vec<Seat>)>,
    owners: Vec<Seat>,
    anonymous: Vec<Tile>,
    unordered: Seats<usize>,
    count: DiscardCount,
    min: usize,
    max: usize,
}

impl Sampler {
    pub(super) fn from_memory(input: &Observation<'_>, perception: Perception) -> Result<Self> {
        let mut p = input.position.as_ref().clone();
        let Some(memory) = &input.memory else {
            return Self::new(p);
        };
        let mut sources = vec![];
        for (&s, groups) in &mut p.melds {
            let mut open = 0;
            for (i, m) in groups.iter_mut().enumerate().filter(|(_, m)| m.open()) {
                open += 1;
                if m.from.is_some() {
                    continue;
                }
                // 吃只能来自上家。本人已有下雨记录时，第三口必定由别人供牌。
                let rain =
                    open == 3 && (p.xia_yu_done.contains(&s) || p.xia_yu_missed.contains(&s));
                let possible: Vec<_> = s
                    .others()
                    .into_iter()
                    .filter(|&other| {
                        (m.kind != Kind::Chi || other.next() == s) && (!rain || other != input.seat)
                    })
                    .collect();
                m.from = possible.first().copied();
                sources.push((s, i, possible));
            }
        }
        let mut unordered = Seats::new();
        for (&s, r) in &memory.rivers {
            let river = p.rivers.get_mut(&s).unwrap();
            river.extend(&r.unordered);
            river.extend(&r.recent);
            unordered.insert(s, r.unordered.len());
        }
        // 例如记得每家最近一张时，记忆里空的牌河不能多出早先的弃牌。
        let window = match perception.discard_count {
            DiscardCount::None => 0,
            DiscardCount::Recent => 1,
            DiscardCount::Approximate => 3,
            DiscardCount::Exact => usize::MAX,
        }
        .min(
            perception
                .discard_owner_memory
                .map_or(usize::MAX, usize::from),
        );
        let owners: Vec<_> = p
            .rivers
            .iter()
            .filter_map(|(&s, r)| (r.len() >= window).then_some(s))
            .collect();
        // 临时计入库存，抽样时重新分配归属。完整牌张可由守恒推出墙余。
        if let Some(river) = p.rivers.get_mut(&Seat::A) {
            river.extend(&memory.anonymous);
        }
        let used = p.singles.values().map(Vec::len).sum::<usize>()
            + p.rivers.values().map(Vec::len).sum::<usize>()
            + p.melds
                .values()
                .flatten()
                .filter(|m| m.len_real() == 4)
                .count();
        let upper = 82usize
            .checked_sub(used)
            .ok_or_else(|| invalid("已知公开牌过多"))?;
        let (mut min, mut max) = match memory.wall {
            WallView::Exact { left } => (left, left),
            WallView::Bucket { min, max } => (min, max),
            WallView::Stage { stage: "early" } => (59, 82),
            WallView::Stage { stage: "middle" } => (35, 58),
            WallView::Stage { stage: "late" } => (14, 34),
            WallView::Stage { .. } => (13, 13),
            WallView::Unknown => (13, 82),
        };
        match input.can_replace {
            Some(true) => min = min.max(14),
            Some(false) => {
                min = min.max(13);
                max = max.min(13);
            }
            None => return Err(error("INCOMPLETE_POSITION", "缺少补牌边界所需的墙余")),
        }
        if perception.discard_count == DiscardCount::Exact || owners.is_empty() {
            min = min.max(upper);
        }
        max = max.min(upper);
        // 非海底的行牌和响应阶段始终共占 53 个组合位置（含待决牌）。
        p.wall_left = Some(upper);
        let mut sampler = Self::new(p)?;
        if min > max || owners.is_empty() && !memory.anonymous.is_empty() {
            return Err(invalid("记忆中的墙余与已知牌张不符"));
        }
        sampler.gaps = Some(Gaps {
            sources,
            owners,
            anonymous: memory.anonymous.clone(),
            unordered,
            count: perception.discard_count,
            min,
            max,
        });
        Ok(sampler)
    }
}

impl Gaps {
    pub(super) fn fill(
        &self,
        p: &mut Position,
        pool: &mut Vec<Tile>,
        rng: &mut ChaCha20Rng,
    ) -> Result<()> {
        for (s, i, possible) in &self.sources {
            p.melds.get_mut(s).unwrap()[*i].from =
                Some(possible[tiles::uniform(rng, possible.len())]);
        }
        let a = p.rivers.get_mut(&Seat::A).unwrap();
        a.truncate(a.len() - self.anonymous.len());
        for (&s, r) in &mut p.rivers {
            tiles::shuffle(rng, &mut r[..self.unordered[&s]]);
        }
        let map = p.mapping().unwrap();
        let mut eligible: Vec<_> = pool
            .iter()
            .copied()
            .filter(|&t| {
                !map.special(t)
                    && match self.count {
                        DiscardCount::Exact => false,
                        DiscardCount::Approximate => self.anonymous.contains(&t),
                        _ => true,
                    }
            })
            .collect();
        let upper = p.wall_left.unwrap();
        let min = self.min.max(upper.saturating_sub(eligible.len()));
        if min > self.max {
            return Err(invalid("未见普通牌不足以补齐牌河"));
        }
        let left = min + tiles::uniform(rng, self.max - min + 1);
        let mut past = self.anonymous.clone();
        for _ in left..upper {
            let t = eligible.swap_remove(tiles::uniform(rng, eligible.len()));
            pool.swap_remove(pool.iter().position(|&x| x == t).unwrap());
            past.push(t);
        }
        tiles::shuffle(rng, &mut past);
        for tile in past {
            let s = self.owners[tiles::uniform(rng, self.owners.len())];
            p.rivers.get_mut(&s).unwrap().insert(0, tile);
        }
        p.wall_left = Some(left);
        Ok(())
    }
}
