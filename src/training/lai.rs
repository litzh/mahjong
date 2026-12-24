//! M8 在决策时枚举未见和张，计算静态杠补与留癞机会。仅使用本座可见局面。
use crate::{Result, analysis, model::*, score, shape, tiles::Tile, validation};

pub(super) fn features(p: &Position, s: Seat, keep: &Action, gang: &Action) -> Result<Vec<i64>> {
    let counts = validation::counts(p)?;
    let mut values = vec![
        p.wall_left.unwrap() as i64,
        s.others()
            .iter()
            .map(|&o| score::multiplier(p, s, o, true, false) as i64 * 100)
            .sum(),
    ];
    for (action, kind) in [(keep, Origin::ZiMo), (gang, Origin::GangShangHua)] {
        let after = analysis::after_discard(p, s, action);
        let mut waits = [0i64; 3];
        for t in Tile::all().filter(|t| counts[t.index()] < 4) {
            let solved = shape::solve(
                &after,
                after.hand.as_ref().unwrap(),
                after.groups(s),
                Some(t),
            );
            if !solved.formed {
                continue;
            }
            let judge = score::judge(
                &after,
                s,
                t,
                Source { kind, from: None },
                &solved,
                None,
                None,
            );
            if judge.can_hu() {
                let n = i64::from(4 - counts[t.index()]);
                waits[0] += n;
                waits[1] += n * i64::from(judge.full["jin_ding"] == true);
                waits[2] += n * i64::from(judge.full["size"] == "da_hu");
            }
        }
        values.extend(waits);
    }
    Ok(values)
}
