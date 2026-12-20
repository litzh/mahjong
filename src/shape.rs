//! 枚举癞子的无序代牌方案，再按普通牌型和特殊牌型分别检查。
use crate::{
    model::{Kind, Meld},
    tiles::{Mapping, Tile},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Shape {
    pub patterns: Vec<&'static str>,
    pub hard: bool,
    pub replacements: Vec<Tile>,
}
#[derive(Default)]
pub(crate) struct Shapes {
    pub legal: Vec<Shape>,
    pub formed: bool,
    pub bad_pair: bool,
    pub pi: bool,
    pub lai_count: usize,
}

fn split(mut c: [u8; 34]) -> bool {
    let Some(i) = c.iter().position(|&n| n > 0) else {
        return true;
    };
    if c[i] >= 3 {
        c[i] -= 3;
        if split(c) {
            return true;
        }
        c[i] += 3;
    }
    if i < 27 && i % 9 < 7 && c[i + 1] > 0 && c[i + 2] > 0 {
        for n in &mut c[i..=i + 2] {
            *n -= 1
        }
        return split(c);
    }
    false
}
struct Search<'a> {
    mapping: Mapping,
    melds: &'a [Meld],
    natural: [u8; 34],
    result: Shapes,
}
impl Search<'_> {
    fn assign(&mut self, c: [u8; 34], chosen: &mut Vec<Tile>, start: u8) {
        if chosen.len() == self.result.lai_count {
            self.check(c, chosen);
            return;
        }
        for i in start..34 {
            let t = Tile(i);
            if self.mapping.pi.contains(&t) {
                continue;
            }
            let mut next = c;
            next[i as usize] += 1;
            chosen.push(t);
            self.assign(next, chosen, i);
            chosen.pop();
        }
    }
    fn check(&mut self, mut c: [u8; 34], chosen: &[Tile]) {
        let all = Tile::all()
            .filter(|t| c[t.index()] > 0)
            .chain(self.melds.iter().flat_map(|m| m.tiles.iter().copied()));
        let Some(first) = all.clone().next() else {
            return;
        };
        let feng = all.clone().all(|t| t.suit() == 3);
        let jiang = all.clone().all(Tile::is_jiang);
        let qing = first.suit() < 3 && all.clone().all(|t| t.suit() == first.suit());
        let mut basic = false;
        let mut peng = false;
        let mut pair = false;
        for t in Tile::all() {
            let i = t.index();
            if c[i] < 2 {
                continue;
            }
            c[i] -= 2;
            if split(c) {
                basic = true;
                if c.iter().all(|n| n % 3 == 0) && self.melds.iter().all(|m| m.kind != Kind::Chi) {
                    peng = true
                }
                // 两张非将癞子不能凭空组成 258 将。
                if t.is_jiang() && (self.natural[i] != 0 || t == self.mapping.lai) {
                    pair = true
                }
            }
            c[i] += 2;
        }
        if !(basic || feng || jiang) {
            return;
        }
        self.result.formed = true;
        if !(pair || peng || qing || feng || jiang) {
            self.result.bad_pair = true;
            return;
        }
        let mut patterns = Vec::new();
        for (yes, name) in [
            (peng, "peng_peng_hu"),
            (qing, "qing_yi_se"),
            (feng, "feng_yi_se"),
            (jiang, "jiang_yi_se"),
        ] {
            if yes {
                patterns.push(name)
            }
        }
        let hard = chosen.iter().all(|t| *t == self.mapping.lai);
        if self
            .result
            .legal
            .iter()
            .any(|s| s.patterns == patterns && s.hard == hard)
        {
            return;
        }
        self.result.legal.push(Shape {
            patterns,
            hard,
            replacements: chosen
                .iter()
                .copied()
                .filter(|t| *t != self.mapping.lai)
                .collect(),
        })
    }
}
pub(crate) fn solve(mapping: Mapping, hand: &[Tile], melds: &[Meld]) -> Shapes {
    let mut result = Shapes::default();
    if hand.len() + 3 * melds.len() != 14 {
        return result;
    }
    let mut natural = [0; 34];
    for &t in hand {
        if mapping.pi.contains(&t) {
            result.pi = true;
            return result;
        }
        if t == mapping.lai {
            result.lai_count += 1
        } else {
            natural[t.index()] += 1
        }
    }
    if result.lai_count > 4 {
        return result;
    }
    let mut search = Search {
        mapping,
        melds,
        natural,
        result,
    };
    search.assign(natural, &mut vec![], 0);
    search.result
}
