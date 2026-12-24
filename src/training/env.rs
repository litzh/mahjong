//! 每张桌子在同一 rev 收齐选择，再一次提交所有响应。强制动作在 Rust 内推进。
use super::{INPUT, create, encode_game, verify};
use crate::{
    Result,
    ai::{Profile, Strategy, Style},
    error,
    game::Game,
    invalid,
    model::*,
    score::Outcome,
    tiles,
};
use std::thread;

#[derive(Clone)]
struct Request {
    seat: Seat,
    legal: Vec<Action>,
    input: [u8; INPUT],
    pick: usize,
}

#[derive(Clone)]
struct Table {
    game: Game,
    robots: [Option<Profile>; 4],
    seed: String,
    robot_actions: [usize; 4],
    pending: Vec<Request>,
    scores: Option<[i64; 4]>,
}

impl Table {
    fn result(&self) -> Result<([i64; 4], i8, bool)> {
        let scores = self.scores.ok_or_else(|| invalid("未到终局"))?;
        let out = Outcome::read(&self.game.summary()["outcome"], Seat::A)?;
        Ok((
            scores,
            out.winner.map_or(-1, |s| s.index() as i8),
            out.target.jin_ding,
        ))
    }

    fn advance(&mut self, aux: bool) -> Result<()> {
        if self.scores.is_some() {
            return Ok(());
        }
        let mut submit = !self.pending.is_empty();
        loop {
            if submit {
                let step = self.game.step_with(|g, s, _| {
                    if let Some(r) = self.pending.iter().find(|r| r.seat == s) {
                        return Ok(r.legal[r.pick].clone());
                    }
                    if let [a] = &*g.legal(s) {
                        return Ok(a.clone());
                    }
                    // 与外部模型同一 rev 上的选择。机器人只使用自己的座位视角。
                    let profile =
                        self.robots[s.index()].ok_or_else(|| invalid("尚未收到本座选择"))?;
                    self.robot_actions[s.index()] += 1;
                    g.evaluate(s, profile, &self.seed, None)?
                        .select(&self.seed)?
                        .ok_or_else(|| invalid("规则对手缺少动作"))
                })?;
                if step["rejected"].as_object().is_some_and(|m| !m.is_empty()) {
                    return Err(invalid("批量响应遭拒绝"));
                }
                self.pending.clear();
            }
            if self.game.ended() {
                verify(&self.game)?;
                let out = Outcome::read(&self.game.summary()["outcome"], Seat::A)?;
                self.scores = Some(SEATS.map(|s| out.delta[&s].0));
                return Ok(());
            }
            if self.game.rev >= 1024 {
                return Err(invalid("批量牌局超长"));
            }
            for s in SEATS {
                if self.robots[s.index()].is_some() {
                    continue;
                }
                let legal = self.game.legal(s);
                if legal.len() > 1 {
                    let input = encode_game(&self.game, s, &legal, aux)?;
                    self.pending.push(Request {
                        seat: s,
                        legal,
                        input,
                        pick: 0,
                    });
                }
            }
            if !self.pending.is_empty() {
                return Ok(());
            }
            submit = true;
        }
    }
}

pub type Frame = (Vec<u8>, Vec<(usize, usize, usize)>, Vec<Option<[i64; 4]>>);
pub type LaiResult = ([i64; 4], i8, bool, bool, bool, i8);
pub struct Batch {
    tables: Vec<Table>,
    saved: Vec<(Table, usize)>,
    workers: usize,
    aux: bool,
}
impl Batch {
    /// M9 从指定的原墙和目标座位起步，便于只重跑到过多癞机会的对局。
    pub fn focal(walls: &[(u64, usize)], workers: usize, bot: u64) -> Result<Self> {
        if !(1..=128).contains(&walls.len()) || !(1..=64).contains(&workers) {
            return Err(invalid("M9 起始批次越界"));
        }
        let mut tables = Vec::with_capacity(walls.len());
        for &(wall, s) in walls {
            if wall == 0 || s >= 4 {
                return Err(invalid("M9 墙号或座位错误"));
            }
            let mut robots = [Some(Profile::new(Strategy::Heuristic)); 4];
            robots[s] = None;
            tables.push(Table {
                game: create(wall)?,
                robots,
                seed: tiles::derive_seed(&bot.to_string(), wall)?,
                robot_actions: [0; 4],
                pending: vec![],
                scores: None,
            });
        }
        let mut batch = Self {
            tables,
            saved: vec![],
            workers,
            aux: true,
        };
        batch.advance()?;
        Ok(batch)
    }

    /// 第一对使用原始墙，每个新增重复先重排未来墙，再从同一状态复制两支。
    pub fn repeat_lai(
        &mut self,
        index: usize,
        keep: usize,
        gang: usize,
        seed: u64,
        reps: usize,
    ) -> Result<(usize, u64, Vec<i64>)> {
        if !(1..=32).contains(&reps) || self.tables.len() + 2 * reps - 1 > 1024 {
            return Err(invalid("配对续打次数越界"));
        }
        let (rev, facts) = self.lai_option(index, keep, gang)?;
        let (first, _) = self.repeat_pair(index, keep, gang, seed, reps)?;
        Ok((first, rev, facts))
    }

    /// 保留原桌。追加顺序为原墙备选、重排墙的首选与备选交替。
    pub fn repeat_pair(
        &mut self,
        index: usize,
        a: usize,
        b: usize,
        seed: u64,
        reps: usize,
    ) -> Result<(usize, u64)> {
        if !(1..=32).contains(&reps) || self.tables.len() + 2 * reps - 1 > 2048 {
            return Err(invalid("通用配对规模越界"));
        }
        let root = self
            .tables
            .get(index)
            .ok_or_else(|| invalid("通用配对桌号错误"))?;
        let [r] = &root.pending[..] else {
            return Err(invalid("配对需要一个待决座位"));
        };
        if root.robots.iter().filter(|p| p.is_none()).count() != 1
            || a == b
            || a >= r.legal.len()
            || b >= r.legal.len()
        {
            return Err(invalid("配对需要单个模型及两个不同合法动作"));
        }
        let rev = root.game.rev;
        let first = self.tables.len();
        if reps == 1 {
            self.tables.push(root.clone());
            return Ok((first, rev));
        }
        let wall_seed = root.game.export()["initial"]["seed"]
            .as_str()
            .ok_or_else(|| invalid("M9 需要原始种子牌墙"))?
            .to_owned();
        let seat = root.pending[0].seat.index() as u64;
        let key = tiles::derive_seed(
            &seed.to_string(),
            wall_seed.parse().map_err(|_| invalid("非数字墙号"))?,
        )?;
        let mut copies = vec![root.clone()];
        for j in 1..reps {
            let mut next = root.clone();
            next.game
                .shuffle_remaining(&key, (rev << 16) | (seat << 8) | j as u64)?;
            copies.push(next.clone());
            copies.push(next);
        }
        self.tables.extend(copies);
        Ok((first, rev))
    }
    /// M8 只在一名学生持多癞、可舍普通牌也可杠癞补牌时比较。
    pub fn lai_option(&self, index: usize, keep: usize, gang: usize) -> Result<(u64, Vec<i64>)> {
        let table = self
            .tables
            .get(index)
            .ok_or_else(|| invalid("牌桌下标越界"))?;
        let [r] = &table.pending[..] else {
            return Err(invalid("需要一个待决座位"));
        };
        let p = table.game.position(Some(r.seat));
        let lai = p.mapping().unwrap().lai;
        if table.robots.iter().filter(|v| v.is_none()).count() != 1
            || self.tables.len() >= 1024
            || p.phase != Some(Phase::Turn)
            || p.hand.iter().flatten().filter(|&&t| t == lai).count() < 2
            || r.legal.contains(&Action::Hu)
            || !matches!(r.legal.get(keep), Some(Action::Discard { .. }))
            || r.legal.get(gang)
                != Some(&Action::DanGang {
                    tile: lai,
                    replace: true,
                })
        {
            return Err(invalid("非合法留癞与杠癞配对"));
        }
        let extra = super::lai::features(&p, r.seat, &r.legal[keep], &r.legal[gang])?;
        Ok((table.game.rev, extra))
    }

    /// 原桌与复制桌保持同一请求次序，复制桌的请求追加在 frame 尾部。
    pub fn fork_lai(
        &mut self,
        index: usize,
        keep: usize,
        gang: usize,
    ) -> Result<(usize, u64, Vec<i64>)> {
        let (rev, extra) = self.lai_option(index, keep, gang)?;
        self.tables.push(self.tables[index].clone());
        Ok((self.tables.len() - 1, rev, extra))
    }

    pub fn lai_results(&self) -> Result<Vec<LaiResult>> {
        self.tables
            .iter()
            .map(|t| {
                let (scores, winner, gold) = t.result()?;
                let big = t
                    .game
                    .winning_shape
                    .as_ref()
                    .is_some_and(|s| s["size"] == "da_hu");
                let out = Outcome::read(&t.game.summary()["outcome"], Seat::A)?;
                let flower = out.source.is_some_and(|s| s.kind == Origin::GangShangHua);
                let from = out
                    .source
                    .filter(|s| s.kind == Origin::DianPao)
                    .and_then(|s| s.from);
                Ok((
                    scores,
                    winner,
                    gold,
                    big,
                    flower,
                    from.map_or(-1, |s| s.index() as i8),
                ))
            })
            .collect()
    }
    // M7 的输入和结算分开获取。只允许一个模型座位，避免遗漏同时响应的意图。
    fn single(&self, index: usize) -> Result<(&Table, &Request)> {
        let t = self
            .tables
            .get(index)
            .ok_or_else(|| invalid("牌桌下标越界"))?;
        if let [r] = &t.pending[..]
            && t.robots.iter().filter(|p| p.is_none()).count() == 1
            && r.legal.contains(&Action::Hu)
        {
            return Ok((t, r));
        }
        Err(invalid("过小和需要恰好一个模型座位且可和"))
    }

    pub fn small_option(&self, index: usize) -> Result<Option<(u64, usize, Vec<i64>)>> {
        let (t, r) = self.single(index)?;
        let input = crate::ai::DecisionInput {
            seat: r.seat,
            rev: t.game.rev,
            position: &t.game.position(Some(r.seat)),
            legal_actions: &r.legal,
        };
        super::small::option(&input)
    }
    pub fn general_hu(&self, index: usize) -> Result<Option<(usize, Vec<i64>, bool)>> {
        let (_, r) = self.single(index)?;
        self.focal_hu(index, r.seat.index())
    }

    fn focal_request(&self, index: usize, seat: usize) -> Result<(&Table, &Request)> {
        let t = self
            .tables
            .get(index)
            .ok_or_else(|| invalid("采样桌号越界"))?;
        let r = t
            .pending
            .iter()
            .find(|r| r.seat.index() == seat)
            .ok_or_else(|| invalid("本座没有待决动作"))?;
        Ok((t, r))
    }

    /// M13 的冻结模型对手也可由调用方选牌。特征只传本座视角。
    pub fn focal_hu(&self, index: usize, seat: usize) -> Result<Option<(usize, Vec<i64>, bool)>> {
        let (t, r) = self.focal_request(index, seat)?;
        if !r.legal.contains(&Action::Hu) {
            return Err(invalid("没有和牌机会"));
        }
        super::small::general(&crate::ai::DecisionInput {
            seat: r.seat,
            rev: t.game.rev,
            position: &t.game.position(Some(r.seat)),
            legal_actions: &r.legal,
        })
    }

    /// 保留提交前的完整瞬间，包括同一响应窗口其他模型的待决请求。
    pub fn remember(&mut self, index: usize, seat: usize) -> Result<(usize, u64)> {
        if self.saved.len() >= 2048 {
            return Err(invalid("缓存过多"));
        }
        let (t, _) = self.focal_request(index, seat)?;
        let id = self.saved.len();
        let rev = t.game.rev;
        self.saved.push((t.clone(), seat));
        Ok((id, rev))
    }

    /// 各起点连续存放原墙一对及重排余墙若干对，所有待决座均重新提交动作。
    pub fn recall(&self, ids: &[usize], seed: u64, reps: usize) -> Result<Self> {
        if ids.is_empty() || !(1..=32).contains(&reps) || ids.len() > 1024 / reps {
            return Err(invalid("重放批次越界"));
        }
        let mut tables = Vec::with_capacity(ids.len() * reps * 2);
        for &id in ids {
            let (root, seat) = self.saved.get(id).ok_or_else(|| invalid("缓存序号错误"))?;
            let wall = root.game.export()["initial"]["seed"]
                .as_str()
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| invalid("重放需要原始种子"))?;
            let key = tiles::derive_seed(&seed.to_string(), wall)?;
            for j in 0..reps {
                let mut t = root.clone();
                if j != 0 {
                    t.game.shuffle_remaining(
                        &key,
                        (root.game.rev << 16) | ((*seat as u64) << 8) | (j as u64),
                    )?;
                }
                tables.push(t.clone());
                tables.push(t);
            }
        }
        Ok(Self {
            tables,
            saved: vec![],
            workers: self.workers,
            aux: self.aux,
        })
    }

    pub fn immediate(&self, index: usize) -> Result<([i64; 4], i8, bool)> {
        let (t, r) = self.single(index)?;
        let mut fork = t.clone();
        fork.pending[0].pick = r.legal.iter().position(|a| *a == Action::Hu).unwrap();
        fork.advance(self.aux)?;
        fork.result()
    }

    pub fn results(&self) -> Result<Vec<([i64; 4], i8, bool)>> {
        self.tables.iter().map(Table::result).collect()
    }
    pub fn new(start: u64, count: usize, workers: usize, aux: bool) -> Result<Self> {
        Self::mixed(start, count, workers, aux, None)
    }
    /// 每座 0 表示模型，1、2 表示 L1、L2，3～6 依次为四种风格的 L3。
    pub fn mixed(
        start: u64,
        count: usize,
        workers: usize,
        aux: bool,
        pool: Option<(&[[u8; 4]], u64)>,
    ) -> Result<Self> {
        if start == 0
            || !(1..=512).contains(&count)
            || !(1..=64).contains(&workers)
            || start.checked_add(count as u64).is_none()
            || pool.is_some_and(|(roles, _)| roles.len() != count)
        {
            return Err(invalid("批量牌桌参数越界"));
        }
        let mut tables = vec![];
        for i in 0..count {
            let mut robots = [None; 4];
            let mut seed = String::new();
            if let Some((roles, bot)) = pool {
                seed = tiles::derive_seed(&bot.to_string(), start + i as u64)?;
                for (slot, role) in robots.iter_mut().zip(roles[i]) {
                    *slot = Some(match role {
                        0 => continue,
                        1 => Profile::new(Strategy::Basic),
                        2 => Profile::new(Strategy::Heuristic),
                        3..=6 => Profile {
                            style: [
                                Style::Balanced,
                                Style::Aggressive,
                                Style::Defensive,
                                Style::BigHand,
                            ][usize::from(role - 3)],
                            ..Profile::new(Strategy::Intermediate)
                        },
                        _ => return Err(invalid("未知训练对手")),
                    });
                }
            }
            tables.push(Table {
                game: create(start + i as u64)?,
                robots,
                seed,
                robot_actions: [0; 4],
                pending: vec![],
                scores: None,
            });
        }
        let mut batch = Self {
            tables,
            saved: vec![],
            workers,
            aux,
        };
        batch.advance()?;
        Ok(batch)
    }
    pub fn robot_counts(&self) -> Vec<[usize; 4]> {
        self.tables.iter().map(|t| t.robot_actions).collect()
    }
    fn advance(&mut self) -> Result<()> {
        let aux = self.aux;
        let width = self.tables.len().div_ceil(self.workers);
        thread::scope(|scope| {
            let jobs = self
                .tables
                .chunks_mut(width)
                .map(|tables| {
                    scope.spawn(move || tables.iter_mut().try_for_each(|t| t.advance(aux)))
                })
                .collect::<Vec<_>>();
            for job in jobs {
                job.join()
                    .map_err(|_| error("WORKER_FAILED", "训练线程异常"))??;
            }
            Ok(())
        })
    }
    pub fn step(&mut self, picks: &[usize]) -> Result<()> {
        let pending = || self.tables.iter().flat_map(|t| &t.pending);
        if pending().count() != picks.len()
            || picks.is_empty()
            || pending().zip(picks).any(|(r, i)| *i >= r.legal.len())
        {
            return Err(invalid("选择数量或下标错误，尚未推进任何牌桌"));
        }
        for (r, &pick) in self
            .tables
            .iter_mut()
            .flat_map(|t| &mut t.pending)
            .zip(picks)
        {
            r.pick = pick
        }
        self.advance()
    }
    pub fn frame(&self) -> Frame {
        let mut data = vec![];
        let mut actors = vec![];
        let mut scores = vec![];
        for (i, t) in self.tables.iter().enumerate() {
            for r in &t.pending {
                data.extend_from_slice(&r.input);
                actors.push((i, r.seat.index(), r.legal.len()));
            }
            scores.push(t.scores);
        }
        (data, actors, scores)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::sampling::Sampler;

    #[test]
    fn cached_replay_preserves_simultaneous_requests() {
        let mut batch = Batch::new(210090001, 24, 2, true).unwrap();
        assert!(batch.recall(&[], 131, 1).is_err());
        assert!(batch.remember(0, 7).is_err());
        for _ in 0..40 {
            if let Some(i) = batch.tables.iter().position(|t| t.pending.len() > 1) {
                let seat = batch.tables[i].pending[1].seat.index();
                let (id, rev) = batch.remember(i, seat).unwrap();
                let saved = batch.tables[i].clone();
                let picks = vec![0; batch.frame().1.len()];
                batch.step(&picks).unwrap();
                assert!(batch.recall(&[id], 131, 0).is_err());
                let view = batch.recall(&[id], 131, 4).unwrap();
                assert_eq!(view.tables.len(), 8);
                for pair in view.tables.as_chunks::<2>().0 {
                    assert_eq!(pair[0].game.export(), pair[1].game.export());
                    assert_eq!(pair[0].game.rev, rev);
                    assert_eq!(pair[0].pending.len(), saved.pending.len());
                    for (a, b) in pair[0].pending.iter().zip(saved.pending.iter()) {
                        assert_eq!(a.seat, b.seat);
                        assert_eq!(a.input, b.input);
                        assert_eq!(a.legal, b.legal);
                    }
                }
                assert_eq!(view.tables[0].game.export(), saved.game.export());
                assert_ne!(view.tables[2].game.export(), saved.game.export());
                return;
            }
            let picks = vec![0; batch.frame().1.len()];
            batch.step(&picks).unwrap();
        }
        panic!("未覆盖多个待决模型");
    }

    #[test]
    fn general_pair_copies_before_submission_and_rejects_bad_indices() {
        let mut batch = Batch::focal(&[(190080001, 0)], 1, 187000001).unwrap();
        let n = batch.tables[0].pending[0].legal.len();
        assert!(n >= 2);
        assert!(batch.repeat_pair(0, 0, n, 981, 4).is_err());
        assert!(batch.repeat_pair(0, 1, 1, 981, 4).is_err());
        assert!(batch.repeat_pair(0, 0, 1, 981, 0).is_err());
        let (first, rev) = batch.repeat_pair(0, 0, 1, 981, 4).unwrap();
        assert_eq!(first, 1);
        assert_eq!(batch.tables.len(), 8);
        for pair in batch.tables.as_chunks::<2>().0 {
            assert_eq!(pair[0].game.export(), pair[1].game.export());
            assert_eq!(pair[0].game.rev, rev);
            assert_eq!(pair[0].pending[0].input, batch.tables[0].pending[0].input);
            assert_eq!(pair[1].seed, batch.tables[0].seed);
        }
        assert_ne!(batch.tables[0].game.export(), batch.tables[2].game.export());
        batch.step(&[0, 1, 0, 1, 0, 1, 0, 1]).unwrap();
        let mut multi = Batch::new(190080001, 1, 1, true).unwrap();
        assert!(multi.repeat_pair(0, 0, 1, 981, 1).is_err());
    }

    #[test]
    fn rare_screen_agrees_with_deal_and_fork_order() {
        let roots = crate::training::rare_roots(101000001, 4096, 2, 3).unwrap();
        assert!(!roots.is_empty());
        assert_eq!(
            roots,
            crate::training::rare_roots(101000001, 4096, 1, 3).unwrap()
        );
        for &(w, s) in &roots {
            let p = create(w).unwrap().position(Some(SEATS[s]));
            assert!(
                p.hand
                    .as_ref()
                    .unwrap()
                    .iter()
                    .filter(|&&t| t == p.mapping().unwrap().lai)
                    .count()
                    >= 3
            );
        }
        let mut batch = Batch::focal(&roots, 2, 94000001).unwrap();
        for i in 0..roots.len() {
            let Some(r) = batch.tables[i].pending.first() else {
                continue;
            };
            let lai = batch.tables[i]
                .game
                .position(Some(r.seat))
                .mapping()
                .unwrap()
                .lai;
            let Some(k) = r
                .legal
                .iter()
                .position(|a| matches!(a, Action::Discard { .. }))
            else {
                continue;
            };
            let Some(g) = r.legal.iter().position(|a| {
                *a == Action::DanGang {
                    tile: lai,
                    replace: true,
                }
            }) else {
                continue;
            };
            if r.legal.contains(&Action::Hu) {
                continue;
            }
            assert!(batch.repeat_lai(i, k, g, 23, 0).is_err());
            assert!(batch.repeat_lai(i, k, g, 23, 33).is_err());
            let (first, _, _) = batch.repeat_lai(i, k, g, 23, 4).unwrap();
            assert_eq!(batch.tables.len(), first + 7);
            let pair = |j: usize| batch.tables[j].game.export();
            assert_eq!(pair(i), pair(first));
            for j in [first + 1, first + 3, first + 5] {
                assert_ne!(pair(i), pair(j));
                assert_eq!(pair(j), pair(j + 1));
                assert_eq!(
                    batch.tables[i].pending[0].input,
                    batch.tables[j].pending[0].input
                );
                assert_eq!(batch.tables[i].seed, batch.tables[j].seed);
            }
            return;
        }
        panic!("未覆盖多癞分叉");
    }

    #[test]
    fn lai_fork_preserves_state_and_input_is_public() {
        // 在起手牌寻找多癞，未开始摸打，其他三家不会有提前操作。
        for wall in 1..=512 {
            let s = SEATS[((wall - 1) % 4) as usize];
            let p = create(wall).unwrap().position(Some(s));
            let lai = p.mapping().unwrap().lai;
            if p.hand.iter().flatten().filter(|&&t| t == lai).count() < 2 {
                continue;
            }
            let mut roles = [2; 4];
            roles[s.index()] = 0;
            let mut batch = Batch::mixed(wall, 1, 1, true, Some((&[roles], 123))).unwrap();
            let legal = batch.tables[0].pending[0].legal.clone();
            let Some(k) = legal
                .iter()
                .position(|a| matches!(a, Action::Discard { .. }))
            else {
                continue;
            };
            let g = legal
                .iter()
                .position(|a| {
                    *a == Action::DanGang {
                        tile: lai,
                        replace: true,
                    }
                })
                .unwrap();
            let no_draw = legal
                .iter()
                .position(|a| {
                    *a == Action::DanGang {
                        tile: lai,
                        replace: false,
                    }
                })
                .unwrap();
            assert!(batch.fork_lai(0, k, no_draw).is_err());
            assert_eq!(batch.tables.len(), 1);
            let (j, rev, features) = batch.fork_lai(0, k, g).unwrap();
            assert_eq!(j, 1);
            assert_eq!(batch.lai_option(j, k, g).unwrap(), (rev, features.clone()));
            assert_eq!(batch.tables[0].game.export(), batch.tables[j].game.export());
            assert_eq!(batch.tables[0].seed, batch.tables[j].seed);
            let sampler = Sampler::new(p).unwrap();
            for i in 0..2 {
                let view = sampler.draw("124", i).unwrap().position(Some(s));
                let f = crate::training::lai::features(&view, s, &legal[k], &legal[g]).unwrap();
                assert_eq!(features, f);
            }
            batch.step(&[g, k]).unwrap();
            let remaining = |i: usize| {
                batch.tables[i]
                    .game
                    .position(Some(s))
                    .single(s)
                    .iter()
                    .filter(|&&t| t == lai)
                    .count()
            };
            assert_eq!(remaining(0), 1);
            assert_eq!(remaining(1), 0);
            return;
        }
        panic!("未找到多癞初局");
    }
}
