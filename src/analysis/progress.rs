use super::{after_discard, by_source, discard_action, sources};
use crate::{
    Result, Value, invalid,
    model::{Origin, Phase, Position, Seat, Source},
    parse,
    shanten::{Counts, Distance, Progress, Solver, count},
    shape,
    tiles::{Mapping, Tile},
};
use serde_json::json;

struct Analysis<'a> {
    seat: Seat,
    map: Mapping,
    known: &'a Counts,
    ordinary: Vec<Source>,
    special: Vec<Source>,
    solver: Solver,
}

fn summary(progress: &Progress) -> Value {
    json!({
        "shanten":progress.ordinary.shanten,
        "special_shanten":progress.special.shanten,
        "routes":progress.routes,
    })
}

impl Analysis<'_> {
    fn limit(&self, p: &Position) -> u8 {
        4 - p
            .single(self.seat)
            .iter()
            .filter(|&&t| t == self.map.lai)
            .count() as u8
    }

    // 一个目标的缺牌只有在该目标已是最优解时，才会令距离严格下降。
    // 先取并列最优解的缺牌并集。要列出后续舍牌时再带上来牌求解，
    // 避免把不同拆法的进张和舍牌错误地交叉组合。
    fn waiting(&mut self, p: &Position, hand: Counts, current: Progress) -> Value {
        let mut out = summary(&current);
        let limit = self.limit(p);
        let mut ordinary = vec![];
        let mut special = vec![];
        let mut total = 0u16;
        let mut special_total = 0u16;
        let a = current.ordinary;
        let b = current.special;
        for tile in Tile::all() {
            if !a.needs(tile) && !b.needs(tile) {
                continue;
            }
            let left = 4 - self.known[tile.index()];
            let after = ((a.needs(tile) && a.shanten > 0) || (b.needs(tile) && b.shanten > 0))
                .then(|| {
                    let mut drawn = hand;
                    drawn[tile.index()] += 1;
                    self.solver.solve(drawn, limit)
                });
            let mut shapes = None;
            let mut improvement = |d: Distance, next: Option<Distance>, srcs: &[Source]| {
                let mut item = json!({"tile":tile,"unseen":left,"shanten":d.shanten-1});
                if d.shanten == 0 {
                    if !srcs.is_empty() {
                        let solved = shapes.get_or_insert_with(|| {
                            shape::solve(
                                self.map,
                                p.hand.as_ref().unwrap(),
                                p.groups(self.seat),
                                Some(tile),
                            )
                        });
                        item["by_source"] =
                            json!(by_source(p, self.seat, tile, left, solved, srcs));
                    }
                } else {
                    let next = next.unwrap();
                    debug_assert_eq!(next.shanten, d.shanten - 1);
                    let actions: Vec<_> = next
                        .discards()
                        .map(|t| discard_action(self.map, t))
                        .collect();
                    debug_assert!(!actions.is_empty());
                    item["discards"] = json!(actions);
                }
                item
            };
            if a.needs(tile) {
                total += u16::from(left);
                ordinary.push(improvement(
                    a,
                    after.as_ref().map(|d| d.ordinary),
                    &self.ordinary,
                ));
            }
            if b.needs(tile) {
                special_total += u16::from(left);
                special.push(improvement(
                    b,
                    after.as_ref().map(|d| d.special),
                    &self.special,
                ));
            }
        }
        out["improvements"] = Value::Array(ordinary);
        out["unseen_total"] = json!(total);
        out["special_improvements"] = Value::Array(special);
        out["special_unseen_total"] = json!(special_total);
        out
    }
}

pub(super) fn run(
    p: &Position,
    seat: Seat,
    known: &Counts,
    args: &Value,
    total: usize,
) -> Result<Value> {
    if !matches!(total, 13 | 14) {
        return Err(invalid("向听分析需要 13 或 14 个组合位置"));
    }
    let distance_only: bool = args
        .get("distance_only")
        .map(parse)
        .transpose()?
        .unwrap_or(false);
    let (ordinary, special) = sources(args, seat)?
        .into_iter()
        .partition(|s| matches!(s.kind, Origin::ZiMo | Origin::DianPao));
    let map = p.mapping().unwrap();
    let mut analysis = Analysis {
        seat,
        map,
        known,
        ordinary,
        special,
        solver: Solver::new(map, p.groups(seat)),
    };
    let hand = count(p.hand.as_ref().unwrap());
    let current = analysis.solver.solve(hand, analysis.limit(p));
    let mut out = summary(&current);
    if !distance_only {
        if total == 13 {
            out = analysis.waiting(p, hand, current);
        } else if p.phase.is_none_or(|phase| phase == Phase::Turn)
            && p.actor.is_none_or(|s| s == seat)
        {
            let mut options = vec![];
            for t in Tile::all().filter(|t| hand[t.index()] > 0) {
                let action = discard_action(map, t);
                let after = after_discard(p, seat, &action);
                let mut rest = hand;
                rest[t.index()] -= 1;
                let next = analysis.solver.solve(rest, analysis.limit(&after));
                let mut option = analysis.waiting(&after, rest, next);
                option["action"] = json!(action);
                options.push(option);
            }
            out["options"] = Value::Array(options);
        }
    }
    if !p.complete("singles", seat) {
        out["missing"] = json!([format!("singles.{seat:?}")]);
    }
    Ok(out)
}
