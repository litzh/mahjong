//! XV08 按各 XT 的输入逐牌重算，不用预先写入的向听数或进张表作判断。
use crate::{
    Result, Value, invalid, json,
    shanten::{Solver, count},
    tiles::Tile,
    validation::{consistent, read_position},
};

pub(super) fn run() -> Result<Value> {
    let mut checked = 0;
    let mut violations = vec![];
    for (id, case) in super::catalog()
        .iter()
        .filter(|(id, _)| id.starts_with("XT"))
    {
        let row = case
            .tests
            .iter()
            .find(|t| t["method"] == "analysis.shanten")
            .ok_or_else(|| invalid("缺少向听数输入"))?;
        let p = read_position(&row["params"]["position"])?;
        consistent(&p)?;
        let seat = p.seat().ok_or_else(|| invalid("缺少本人视角"))?;
        let groups = p.groups(seat);
        let map = p.mapping().ok_or_else(|| invalid("缺少指示牌"))?;
        let hand = p.hand.as_deref().ok_or_else(|| invalid("缺少手牌"))?;
        let mut solver = Solver::new(map, groups);
        let h = count(hand);
        let occupied = count(
            &groups
                .iter()
                .flat_map(|m| m.tiles.iter())
                .chain(p.single(seat))
                .chain([&map.indicator])
                .copied()
                .collect::<Vec<_>>(),
        );
        let limit = 4 - occupied[map.lai.index()];
        let before = solver.solve(h, limit);
        let a = before.ordinary;
        let b = before.special;
        let r = json!(before.routes);
        let big = [
            &r["peng_peng_hu"],
            &r["jiang_yi_se"],
            &r["feng_yi_se"],
            &r["qing_yi_se"]["w"],
            &r["qing_yi_se"]["b"],
            &r["qing_yi_se"]["t"],
        ];
        let minimum = |base: &str| {
            big.into_iter()
                .chain([&r[base]])
                .filter_map(Value::as_i64)
                .min()
        };
        if b.shanten > a.shanten
            || minimum("normal") != Some(a.shanten.into())
            || minimum("special_258") != Some(b.shanten.into())
        {
            violations.push(json!({"id":id,"check":"minimum"}));
        }
        let draw = hand.len() + 3 * groups.len() == 13;
        for t in Tile::all() {
            let i = t.index();
            let mut after = h;
            if draw {
                if occupied[i] + h[i] == 4 {
                    if a.needs(t) || b.needs(t) {
                        violations.push(json!({"id":id,"check":"copies","tile":t}));
                    }
                    continue;
                }
                after[i] += 1;
            } else if h[i] > 0 {
                after[i] -= 1;
            } else {
                continue;
            }
            let next = solver.solve(after, limit - u8::from(!draw && t == map.lai));
            for (kind, d, n) in [("ordinary", a, next.ordinary), ("special", b, next.special)] {
                let valid = if draw {
                    d.shanten - n.shanten == i8::from(d.needs(t))
                } else {
                    (n.shanten == d.shanten) == d.discards().any(|x| x == t)
                        && n.shanten >= d.shanten
                };
                if !valid {
                    violations.push(
                        json!({"id":id,"check":kind,"tile":t,"before":d.shanten,"after":n.shanten}),
                    );
                }
            }
        }
        if !draw
            && [a, b]
                .into_iter()
                .any(|d| d.shanten >= 0 && d.discards().next().is_none())
        {
            violations.push(json!({"id":id,"check":"no_best_discard"}));
        }
        checked += 1;
    }
    Ok(json!({"checked":checked,"violations":violations}))
}
