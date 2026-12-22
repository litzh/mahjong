//! 枚举癞子的无序代牌方案，再按普通牌型和特殊牌型分别检查。
use crate::{
    model::{Kind, Meld, Position},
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
    pub peng_peng_all_wait: bool,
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
    legacy: bool,
}
fn assign(
    mapping: Mapping,
    count: usize,
    capacity: &[u8; 34],
    c: [u8; 34],
    chosen: &mut Vec<Tile>,
    visit: &mut impl FnMut([u8; 34], &[Tile]),
) {
    if chosen.len() == count {
        visit(c, chosen);
        return;
    }
    let start = chosen.last().map_or(0, |t| t.0);
    for i in start..34 {
        let t = Tile(i);
        if mapping.pi.contains(&t) || c[t.index()] >= capacity[t.index()] {
            continue;
        }
        let mut next = c;
        next[i as usize] += 1;
        chosen.push(t);
        assign(mapping, count, capacity, next, chosen, visit);
        chosen.pop();
    }
}
fn valid_jiang(pair: Tile, natural: &[u8; 34], mapping: Mapping) -> bool {
    pair.is_jiang() && (natural[pair.index()] != 0 || pair == mapping.lai)
}

// 局部题限定待解释的面子、将牌或单张代牌，不允许借整手其他牌重组。
pub(crate) fn group(p: &crate::Value) -> crate::Result<crate::Value> {
    use crate::{invalid, parse, string};
    use serde_json::json;
    crate::fields(p, &["indicator", "kind", "tiles", "as"])?;
    let mapping = Mapping::new(parse(&p["indicator"])?);
    let tiles: Vec<Tile> = parse(&p["tiles"])?;
    let requested: Option<Vec<Tile>> = p.get("as").map(parse).transpose()?;
    let kind = string(p, "kind")?;
    let size = match kind {
        "tile" => 1,
        "pair" => 2,
        "meld" => 3,
        _ => return Err(invalid("未知牌组")),
    };
    if tiles.len() != size {
        return Err(invalid("局部牌组张数错误"));
    }
    let mut natural = [0; 34];
    let mut count = 0;
    for &t in &tiles {
        if t == mapping.lai {
            count += 1
        } else {
            natural[t.index()] += 1
        }
    }
    let mut options = vec![];
    if !tiles.iter().any(|t| mapping.pi.contains(t)) {
        assign(
            mapping,
            count,
            &[4; 34],
            natural,
            &mut vec![],
            &mut |c, chosen| {
                if requested.as_deref().is_some_and(|q| q != chosen) {
                    return;
                }
                let valid = match kind {
                    "meld" => split(c),
                    "pair" => {
                        Tile::all().any(|t| c[t.index()] == 2 && valid_jiang(t, &natural, mapping))
                    }
                    _ => true,
                };
                if valid {
                    options.push(json!({"as":chosen,"hard":chosen.iter().all(|&x|x==mapping.lai)}))
                }
            },
        );
    }
    Ok(json!({"valid":!options.is_empty(),"options":options}))
}
impl Search<'_> {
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
                if valid_jiang(t, &self.natural, self.mapping) {
                    pair = true
                }
            }
            c[i] += 2;
        }
        // 乱将可单独和牌，叠加清一色仍须能拆成四组一对。
        let qing = qing && (basic || self.legacy);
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
/// 代牌只受本人固定面子影响。牌河、他家明牌和单张杠不占逻辑容量。
pub(crate) fn capacity(melds: &[Meld]) -> [u8; 34] {
    let mut left = [4; 34];
    for t in melds.iter().flat_map(|m| &m.tiles) {
        left[t.index()] -= 1;
    }
    left
}

/// 来牌前能否留出一张癞子单钓，其余牌全部组成刻子或杠。
/// 每种普通牌补成整刻所需的癞子数是固定的，多出的三张癞子可自成一刻。
pub(crate) fn peng_peng_all_wait(p: &Position, hand: &[Tile], melds: &[Meld]) -> bool {
    let mapping = p.mapping().unwrap();
    if hand.len() + 3 * melds.len() != 13
        || !hand.contains(&mapping.lai)
        || melds.iter().any(|m| m.kind == Kind::Chi)
    {
        return false;
    }
    let mut counts = [0usize; 34];
    for &t in hand {
        if mapping.pi.contains(&t) {
            return false;
        }
        counts[t.index()] += 1;
    }
    let lai = std::mem::take(&mut counts[mapping.lai.index()]);
    if !p.rules.lai_allow_over_four {
        let left = capacity(melds);
        if counts
            .iter()
            .zip(left)
            .any(|(&n, cap)| n > 3 || n > 0 && cap < 3)
        {
            return false;
        }
    }
    counts.iter().map(|n| (3 - n % 3) % 3).sum::<usize>() < lai
}

/// 已摸到手里的牌不再传入 incoming。听牌分析、点炮和抢杠传入未入手的来牌。
pub(crate) fn solve(p: &Position, hand: &[Tile], melds: &[Meld], incoming: Option<Tile>) -> Shapes {
    let mapping = p.mapping().expect("判和时已知指示牌");
    let mut result = Shapes::default();
    if hand.len() + usize::from(incoming.is_some()) + 3 * melds.len() != 14 {
        return result;
    }
    let mut natural = [0; 34];
    for &t in hand.iter().chain(incoming.iter()) {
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
    result.peng_peng_all_wait = incoming.is_some() && peng_peng_all_wait(p, hand, melds);
    let mut search = Search {
        mapping,
        melds,
        natural,
        result,
        legacy: p.legacy(),
    };
    let left = if p.rules.lai_allow_over_four {
        [u8::MAX; 34]
    } else {
        capacity(melds)
    };
    assign(
        mapping,
        search.result.lai_count,
        &left,
        natural,
        &mut vec![],
        &mut |c, chosen| search.check(c, chosen),
    );
    search.result
}
