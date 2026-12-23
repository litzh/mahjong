//! L5 v5 普通舍牌。局部拆搭不占用癞子，整手二阶进张交给原向听求解器。
use crate::{
    Result,
    ai::{Candidate, Facts, Observation, Reason, simulation::defense::Prior},
    model::Action,
    shanten::{self, Counts, Distance, Solver},
    tiles::{Mapping, Tile},
};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Open,
    Gap,
    Edge,
    Pair,
    Jiang,
}

#[derive(Debug, Serialize)]
struct Link {
    tiles: [Tile; 2],
    kind: Kind,
    outs: Vec<Tile>,
    unseen: u8,
    // 最佳拆法实际采用的搭子，其余为互斥的改拆选择。
    used: bool,
}

#[derive(Debug, Serialize)]
struct Block {
    tiles: Vec<Tile>,
    melds: u8,
    links: Vec<Link>,
    value: i32,
}

#[derive(Debug, Serialize)]
struct Step {
    draw: Tile,
    copies: u8,
    discard: Option<Tile>,
    unseen: u16,
}

#[derive(Debug, Serialize)]
struct Second {
    steps: Vec<Step>,
    weighted: u32,
    mean: f64,
}

#[derive(Debug, Serialize)]
pub struct Review {
    blocks: Vec<Block>,
    structure: i32,
    second: Option<Second>,
    guard: Option<&'static str>,
    adjustment: i32,
}

struct Stock {
    map: Mapping,
    left: Counts,
}

impl Stock {
    fn available(&self, t: Tile) -> bool {
        !self.map.special(t) && self.left[t.index()] > 0
    }

    // 每种实牌只在本门出现。边界不能把九和一连起来。
    fn link(&self, a: Tile, b: Tile) -> Option<Link> {
        let (kind, mut outs) = if a == b {
            (
                if a.is_jiang() {
                    Kind::Jiang
                } else {
                    Kind::Pair
                },
                vec![a],
            )
        } else if a.suit() == 3 || a.suit() != b.suit() {
            return None;
        } else if b.rank() == a.rank() + 2 {
            (Kind::Gap, vec![a.offset(1)])
        } else if b.rank() == a.rank() + 1 {
            if a.rank() == 1 {
                (Kind::Edge, vec![b.offset(1)])
            } else if b.rank() == 9 {
                (Kind::Edge, vec![a.offset(-1)])
            } else {
                (Kind::Open, vec![a.offset(-1), b.offset(1)])
            }
        } else {
            return None;
        };
        outs.retain(|&t| self.available(t));
        let unseen = outs.iter().map(|t| self.left[t.index()]).sum();
        Some(Link {
            tiles: [a, b],
            kind,
            outs,
            unseen,
            used: false,
        })
    }

    // 坎搭摸到外侧邻张，可拆成仍有两边进张的搭子。
    fn flexible(&self, [a, b]: [Tile; 2]) -> bool {
        let side = |t: Tile, d: i8| self.available(t.offset(d)) && self.available(t.offset(2 * d));
        (a.rank() >= 3 && side(a, -1)) || (b.rank() <= 7 && side(b, 1))
    }

    fn blocks(&self, hand: Counts) -> Vec<Block> {
        let mut blocks = Vec::new();
        let mut tiles = Vec::new();
        for t in Tile::all().filter(|&t| hand[t.index()] > 0 && !self.map.special(t)) {
            if let Some(&last) = tiles.last()
                && self.link(last, t).is_none()
            {
                if tiles.len() > 1 {
                    blocks.push(self.block(&tiles));
                }
                tiles.clear();
            }
            tiles.extend(std::iter::repeat_n(t, hand[t.index()] as usize));
        }
        if tiles.len() > 1 {
            blocks.push(self.block(&tiles));
        }
        blocks
    }

    fn block(&self, tiles: &[Tile]) -> Block {
        let mut counts = shanten::count(tiles);
        let mut links = Vec::new();
        for (i, &a) in tiles.iter().enumerate() {
            if i > 0 && tiles[i - 1] == a {
                continue;
            }
            for (j, &b) in tiles.iter().enumerate().skip(i + 1) {
                if j > i + 1 && tiles[j - 1] == b {
                    continue;
                }
                if let Some(link) = self.link(a, b) {
                    links.push(link);
                }
            }
        }
        let mut best = Split::default();
        self.split(
            &mut counts,
            tiles[0].index(),
            &links,
            Split::default(),
            &mut best,
        );
        for (i, link) in links.iter_mut().enumerate() {
            link.used = best.used & (1 << i) != 0;
        }
        Block {
            tiles: tiles.to_vec(),
            links,
            melds: best.melds,
            value: best.value,
        }
    }

    // 枚举最左一张作孤张、刻子、顺子或搭子。相同进张在同一拆法只计一次。
    fn split(
        &self,
        counts: &mut Counts,
        mut i: usize,
        links: &[Link],
        cur: Split,
        best: &mut Split,
    ) {
        while i < counts.len() && counts[i] == 0 {
            i += 1;
        }
        if i == counts.len() {
            if cur.value > best.value {
                *best = cur;
            }
            return;
        }
        counts[i] -= 1;
        self.split(counts, i, links, cur, best);
        let meld = Split {
            value: cur.value + 24,
            melds: cur.melds + 1,
            ..cur
        };
        if counts[i] >= 2 {
            counts[i] -= 2;
            self.split(counts, i, links, meld, best);
            counts[i] += 2;
        }
        if i < 27 && i % 9 < 7 && counts[i + 1] > 0 && counts[i + 2] > 0 {
            counts[i + 1] -= 1;
            counts[i + 2] -= 1;
            self.split(counts, i, links, meld, best);
            counts[i + 1] += 1;
            counts[i + 2] += 1;
        }
        for (n, link) in links.iter().enumerate() {
            let [a, b] = link.tiles;
            if a.index() != i || counts[b.index()] == 0 {
                continue;
            }
            let mut next = cur;
            for &t in &link.outs {
                let bit = 1u64 << t.index();
                if next.outs & bit == 0 {
                    next.outs |= bit;
                    next.value += i32::from(self.left[t.index()]);
                }
            }
            if next.outs != cur.outs {
                next.value += 4 + i32::from(link.kind == Kind::Gap && self.flexible(link.tiles));
            }
            if link.kind == Kind::Jiang && !cur.eye {
                next.value += 4;
                next.eye = true;
            }
            if next.value == cur.value {
                continue;
            }
            next.used |= 1 << n;
            counts[b.index()] -= 1;
            self.split(counts, i, links, next, best);
            counts[b.index()] += 1;
        }
        counts[i] += 1;
    }
}

#[derive(Default, Clone, Copy)]
struct Split {
    value: i32,
    melds: u8,
    eye: bool,
    used: u32,
    outs: u64,
}

// 同一决策各候选共享花色 DP 和整手距离。后续舍牌只移动已知牌，不能加回库存。
struct Lookahead {
    solver: Solver,
    cache: HashMap<(Counts, u8), Distance>,
    limit: u8,
}

impl Lookahead {
    fn distance(&mut self, hand: Counts, limit: u8) -> Distance {
        *self
            .cache
            .entry((hand, limit))
            .or_insert_with(|| self.solver.solve(hand, limit).ordinary)
    }

    fn second(&mut self, hand: Counts, f: &Facts, stock: &Stock) -> Second {
        let mut steps = Vec::new();
        let mut weighted = 0;
        for imp in &f.improvements {
            let draw = imp.tile;
            let mut next = hand;
            next[draw.index()] += 1;
            let mut step = Step {
                draw,
                copies: imp.unseen,
                discard: None,
                unseen: 0,
            };
            // spare 是所有最短成牌路线可舍牌的并集。保留减向听的舍法，取下一层最大进张。
            for t in self.distance(next, self.limit).discards() {
                let mut rest = next;
                rest[t.index()] -= 1;
                let d = self.distance(rest, self.limit - u8::from(t == stock.map.lai));
                if d.shanten != f.shanten - 1 {
                    continue;
                }
                let unseen = Tile::all()
                    .filter(|&x| d.needs(x))
                    .map(|x| u16::from(stock.left[x.index()] - u8::from(x == draw)))
                    .sum();
                if step.discard.is_none() || unseen > step.unseen {
                    step.discard = Some(t);
                    step.unseen = unseen;
                }
            }
            weighted += u32::from(imp.unseen) * u32::from(step.unseen);
            steps.push(step);
        }
        Second {
            steps,
            weighted,
            mean: f64::from(weighted) / f64::from(f.unseen_total),
        }
    }
}

pub(super) fn rank(
    input: &Observation<'_>,
    rows: &mut [Candidate],
    ranked: &mut [usize],
    priors: Option<&[Option<Prior>]>,
) -> Result<()> {
    let first = ranked[0];
    if !matches!(rows[first].action, Action::Discard { .. }) {
        return Ok(());
    }
    let p = input.position.as_ref();
    let map = p.mapping().unwrap();
    let stock = Stock {
        map,
        left: input.counts()?.map(|n| 4 - n),
    };
    let hand = shanten::count(p.hand.as_ref().unwrap());
    let depth = rows[first].facts.as_ref().unwrap().shanten;
    let mut look = Lookahead {
        solver: Solver::new(p, input.seat),
        cache: HashMap::new(),
        limit: 4 - p
            .single(input.seat)
            .iter()
            .filter(|&&t| t == map.lai)
            .count() as u8,
    };
    for &i in ranked.iter() {
        let row = &mut rows[i];
        let Action::Discard { tile } = row.action else {
            continue;
        };
        let f = row.facts.as_ref().unwrap();
        let mut rest = hand;
        rest[tile.index()] -= 1;
        let blocks = stock.blocks(rest);
        let structure = blocks.iter().map(|b| b.value).sum();
        let second = (f.shanten == depth && (1..=2).contains(&depth) && f.unseen_total > 0)
            .then(|| look.second(rest, f, &stock));
        let guard = if f.shanten != depth || depth <= 0 {
            Some("distance")
        } else if f.unseen_total == 0 {
            Some("exhausted")
        } else if row
            .reasons
            .iter()
            .any(|r| matches!(r, Reason::RetainPiRisk | Reason::MissRain))
            || f.tactics.as_ref().unwrap().feeds_or_liable()
        {
            Some("liability")
        } else if let Some(risks) = priors
            && let (Some(r), Some(base)) = (risks[i], risks[first])
            && (r.probability > base.probability + 0.008 || r.loss > base.loss + 2.)
        {
            Some("danger")
        } else {
            None
        };
        row.wuhan.as_mut().unwrap().efficiency = Some(Review {
            blocks,
            structure,
            second,
            guard,
            adjustment: 0,
        });
    }
    let base = rows[first]
        .wuhan
        .as_ref()
        .unwrap()
        .efficiency
        .as_ref()
        .unwrap();
    let old = base.structure;
    let mean = base.second.as_ref().map(|s| s.mean);
    for &i in ranked.iter() {
        let plan = rows[i].wuhan.as_mut().unwrap();
        let Some(r) = &mut plan.efficiency else {
            continue;
        };
        if r.guard.is_some() {
            continue;
        }
        let shape = (r.structure - old).clamp(-2, 2);
        let future = r
            .second
            .as_ref()
            .zip(mean)
            .map_or(0, |(s, v)| ((s.mean - v) * 2.).round() as i32);
        // 只奖励同向听的改良，不减原首选分，不改变和牌、责任或活听判断。
        r.adjustment = (shape + future).clamp(0, 12);
        if input.late() {
            r.adjustment /= 2;
        }
        plan.priority += r.adjustment;
    }
    ranked.sort_by_key(|&i| std::cmp::Reverse(rows[i].wuhan.as_ref().unwrap().priority));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(ranks: &[u8], missing: &[(usize, u8)]) -> Block {
        let mut left = [4u8; 34];
        let tiles: Vec<_> = ranks.iter().map(|&r| Tile(r - 1)).collect();
        for t in &tiles {
            left[t.index()] -= 1;
        }
        for &(r, n) in missing {
            left[r - 1] -= n;
        }
        Stock {
            map: Mapping::new(Tile(18)),
            left,
        }
        .block(&tiles)
    }

    #[test]
    fn ranks_live_links_and_discounts_exhausted_ends() {
        let open = block(&[3, 4], &[]);
        let gap = block(&[4, 6], &[]);
        let edge = block(&[1, 2], &[]);
        assert_eq!(
            (
                open.links[0].unseen,
                gap.links[0].unseen,
                edge.links[0].unseen
            ),
            (8, 4, 4)
        );
        assert!(open.value > gap.value && gap.value > edge.value);
        assert_eq!(edge.value, block(&[8, 9], &[]).value);
        assert!(gap.value > block(&[3, 4], &[(2, 4), (5, 2)]).value);
        assert_eq!(block(&[4, 6], &[(5, 4)]).value, 0);
        assert_eq!(block(&[4, 6], &[(3, 4), (7, 4)]).value, edge.value);
        assert!(block(&[5, 5], &[]).value > block(&[6, 6], &[]).value);
    }

    #[test]
    fn compounds_consume_each_copy_and_each_out_once() {
        for hand in [[3, 4, 5, 6], [3, 4, 4, 5]] {
            let b = block(&hand, &[]);
            assert_eq!(b.melds, 1);
            assert!(b.links.len() > 2);
            assert!(!b.links.iter().any(|l| l.used));
        }
        let b = block(&[2, 4, 6, 8], &[]);
        assert_eq!(b.links.len(), 3);
        assert_eq!(
            b.links
                .iter()
                .filter(|l| l.used)
                .map(|l| l.tiles)
                .collect::<Vec<_>>(),
            [[Tile(1), Tile(3)], [Tile(5), Tile(7)]]
        );
        // 13 和 34 共用进张 2。两张 3 允许同时留搭，四张 2 只能加一次。
        let b = block(&[1, 3, 3, 4], &[]);
        assert_eq!(b.links.iter().filter(|l| l.used).count(), 2);
        assert_eq!(b.value, 4 + 1 + 4 + 4 + 4);
    }

    #[test]
    fn no_wrap_no_honor_run_and_specials_are_not_natural_outs() {
        let stock = Stock {
            map: Mapping::new(Tile(0)),
            left: [4; 34],
        };
        assert!(stock.link(Tile(8), Tile(9)).is_none());
        assert!(stock.link(Tile(27), Tile(28)).is_none());
        assert_eq!(stock.link(Tile(2), Tile(3)).unwrap().outs, [Tile(4)]);
        assert_eq!(stock.link(Tile(6), Tile(7)).unwrap().outs, [Tile(5)]);
        let blocks = stock.blocks(shanten::count(&[
            Tile(0),
            Tile(1),
            Tile(2),
            Tile(3),
            Tile(8),
            Tile(27),
            Tile(28),
            Tile(29),
        ]));
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].tiles, [Tile(2), Tile(3)]);
    }
}
