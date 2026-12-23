use super::*;
use crate::{
    RULESET,
    ai::{
        DecisionInput, Profile, Strategy,
        simulation::{behavior, strength},
    },
    game::Game,
    model::{Phase, SEATS},
    tiles,
};
use serde_json::json;

#[test]
fn only_open_groups_and_remaining_river_tiles_count() {
    let groups = [Kind::Chi, Kind::Peng, Kind::JiaGang, Kind::AnGang].map(|kind| Meld {
        kind,
        tiles: vec![],
        from: None,
        take: None,
    });
    let river = [Tile(0), Tile(8), Tile(27), Tile(4), Tile(6)];
    let c = Counts::observe(&groups, river.into_iter());
    assert_eq!(
        (c.chi, c.peng, c.discards, c.outer, c.jiang),
        (1, 2, 5, 3, 1)
    );
    assert_ne!(c.features(true)[0], 0);
    assert_eq!(c.features(false)[0], 0);
    assert_eq!(
        Weights::predict(Counts::default(), Counts::default(), true),
        Weights::NEUTRAL
    );
    assert!(!random_guard([10, 10, 10]));
    assert!(random_guard([11, 10, 10]));
}

#[test]
fn reweighting_preserves_priority_and_identical_choices() {
    let model = Weights {
        chi: 80,
        peng: 150,
        outer: 75,
        jiang: 120,
    };
    let actions = [Action::Peng, Action::DianGang, Action::Pass, Action::Hu];
    let mut weights = [0, 0, 0, 1];
    model.adjust(&actions, &mut weights);
    assert_eq!(weights, [0, 0, 0, 1]);
    let mut weights = [3, 1, 0, 0];
    model.adjust(&actions, &mut weights);
    assert_eq!(weights, [3, 1, 0, 0]);
    let mut weights = [3, 0, 6, 0];
    model.adjust(&actions, &mut weights);
    assert_eq!(weights, [450, 0, 600, 0]);
    let discards = [0, 4, 6].map(|t| Action::Discard { tile: Tile(t) });
    let mut weights = [1; 3];
    model.adjust(&discards, &mut weights);
    assert_eq!(weights, [75, 120, 100]);
}

// 只有离线标注能看真实行动者的合法动作。输入特征截至其选择前，不能用动作结果更新自己。
struct Row {
    // 混合等级桌用等级下标，同级风格桌用 STYLES 下标。此标签只供离线拟合和分组。
    tier: usize,
    evidence: styles::Evidence,
    prior: bool,
    response: bool,
    guard: bool,
    current: [i32; 8],
    rolling: [i32; 8],
    mix: [usize; 3],
    actions: Vec<(usize, [usize; 3])>,
    chosen: usize,
}

impl Row {
    fn error(&self, m: &Coefficients, history: bool) -> f64 {
        let scale = factors(m, if history { self.rolling } else { self.current });
        self.loss(scale)
    }

    fn loss(&self, scale: [u16; 4]) -> f64 {
        let weight = |k: usize| if k == 4 { 100 } else { usize::from(scale[k]) };
        let mut totals = [0; 3];
        for &(k, w) in &self.actions {
            for i in 0..3 {
                totals[i] += w[i] * weight(k);
            }
        }
        let shares: [f64; 3] = std::array::from_fn(|i| self.mix[i] as f64 / (8 * totals[i]) as f64);
        self.actions
            .iter()
            .enumerate()
            .map(|(j, &(k, w))| {
                let p =
                    (w[0] as f64 * shares[0] + w[1] as f64 * shares[1] + w[2] as f64 * shares[2])
                        * weight(k) as f64;
                (p - f64::from(j == self.chosen)).powi(2)
            })
            .sum()
    }
}

#[derive(Default)]
struct Corpus {
    rows: Vec<Row>,
    totals: [styles::Evidence; 4],
}

const STYLES: [crate::ai::Style; 4] = {
    use crate::ai::Style::*;
    [Balanced, Aggressive, Defensive, BigHand]
};

fn block(start: usize, block: usize, seed: &str, strategy: Option<Strategy>) -> Corpus {
    use crate::{
        competition::{Hand, Progress},
        score::Outcome,
    };
    let mut progress = Progress::default();
    let mut form = Form::default();
    let mut history = History::default();
    let mut data = vec![];
    let mut levels = [0, 1, 2, if strategy.is_some() { 3 } else { block % 3 }];
    tiles::shuffle(
        &mut tiles::stream_rng(seed, block as u64).unwrap(),
        &mut levels,
    );
    for i in 0..16 {
        let mut g = Game::create(&json!({
            "game_id": "fit", "ruleset": RULESET, "dealer": SEATS[i % 4],
            "previous_jin_ding":progress.previous,
            "setup": {
                "kind": "seeded", "shuffle": tiles::SHUFFLE,
                "seed": (start + 16 * block + i).to_string()
            }
        }))
        .unwrap();
        while !g.ended() {
            g.step_with(|game, s, phase| {
                let tier = levels[s.index()];
                let bot = if let Some(strategy) = strategy {
                    let mut p = Profile::new(strategy);
                    p.style = STYLES[tier];
                    if strategy == Strategy::Personalized {
                        p.version = 1;
                        p.budget.candidates = 2;
                        p.budget.samples = 4;
                    }
                    p
                } else {
                    Profile::new(
                        [Strategy::Basic, Strategy::Heuristic, Strategy::Intermediate][tier],
                    )
                };
                let input = DecisionInput {
                    seat: s,
                    rev: game.rev,
                    position: &game.position(Some(s)),
                    legal_actions: &game.legal(s),
                };
                let wind = strategy
                    .map(|_| game.wind_context(progress.context()))
                    .transpose()?;
                let action = bot
                    .evaluate_with_wind(&input, seed, wind)?
                    .select(seed)?
                    .unwrap();
                if input.legal_actions.len() <= 1 {
                    return Ok(action);
                }
                let o = Observation::new(&input, Perception::FULL)?;
                let basic = behavior::basic_weights(&o)?;
                if basic.iter().sum::<usize>() <= 1 {
                    return Ok(action);
                }
                let shape = behavior::weights(&o, false)?;
                let adaptive = behavior::weights(&o, true)?;
                let river = &o.position.rivers[&s];
                let groups = o.position.groups(s);
                let now = Counts::observe(groups, river.iter().copied());
                let past = form.logits_v8.unwrap_or(form.logits);
                let mix = strength::V8.estimate(river, groups, past[s.index()], form.hands, 8);
                data.push(Row {
                    tier,
                    evidence: styles::combine(now, history.seats[s.index()]),
                    prior: history.hands > 0,
                    response: phase != Phase::Turn,
                    guard: random_guard(mix.evidence.unwrap().likelihood),
                    current: features(now, Counts::default(), true),
                    rolling: features(now, history.seats[s.index()], true),
                    mix: [mix.basic, mix.shape, mix.adaptive],
                    actions: input
                        .legal_actions
                        .iter()
                        .enumerate()
                        .map(|(j, a)| (category(a), [basic[j], shape[j], adaptive[j]]))
                        .collect(),
                    chosen: input
                        .legal_actions
                        .iter()
                        .position(|a| *a == action)
                        .unwrap(),
                });
                Ok(action)
            })
            .unwrap();
        }
        let public = g.position(None);
        if strategy.is_some() {
            let outcome = Outcome::read(&g.summary()["outcome"], SEATS[0]).unwrap();
            let mut hand = Hand::new(SEATS[i % 4], &outcome);
            hand.observe(&public);
            progress.record(public.rules, &hand).unwrap();
            form = progress.context().form.unwrap();
            history = form.personal.unwrap();
        } else {
            form.observe(strength::completed(&public));
            history.add(
                SEATS.map(|s| Counts::observe(public.groups(s), public.rivers[&s].iter().copied())),
            );
        }
    }
    let mut totals = [[0; 5]; 4];
    for (i, seat) in history.seats.iter().enumerate() {
        totals[levels[i]] = seat.evidence();
    }
    Corpus { rows: data, totals }
}

fn corpus(start: usize, blocks: usize, seed: &str) -> Vec<Row> {
    play(start, blocks, seed, None).rows
}

fn play(start: usize, blocks: usize, seed: &str, strategy: Option<Strategy>) -> Corpus {
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..10)
            .map(|j| {
                scope.spawn(move || {
                    (j..blocks)
                        .step_by(10)
                        .map(|i| block(start, i, seed, strategy))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut out = Corpus::default();
        for c in workers.into_iter().flat_map(|t| t.join().unwrap()) {
            out.extend(c);
        }
        out
    })
}

impl Corpus {
    fn extend(&mut self, other: Corpus) {
        self.rows.extend(other.rows);
        for (a, b) in self
            .totals
            .iter_mut()
            .flatten()
            .zip(other.totals.into_iter().flatten())
        {
            *a += b;
        }
    }
}

mod calibration;

// 针对两种观察长度共同最小化多分类 Brier 误差，固定顺序、步长与正则项。
#[test]
#[ignore = "用 960 副混合桌重新拟合个人打法"]
fn fit_personal() {
    let data = corpus(60001, 60, "9510");
    let mut m = [[0i16; 8]; 4];
    for response in [true, false] {
        let rows: Vec<_> = data.iter().filter(|r| r.response == response).collect();
        let loss = |model: &Coefficients| {
            let error = rows
                .iter()
                .map(|r| r.error(model, true) + r.error(model, false))
                .sum::<f64>();
            error
                + model
                    .iter()
                    .flatten()
                    .map(|&x| f64::from(x).powi(2))
                    .sum::<f64>()
                    * 0.00002
        };
        let mut best = loss(&m);
        for step in [160, 80, 40, 20, 10] {
            for k in if response { 0..2 } else { 2..4 } {
                for j in 0..8 {
                    let original = m[k][j];
                    for d in [step, -step] {
                        let mut next = m;
                        next[k][j] = original + d;
                        let score = loss(&next);
                        if score < best {
                            best = score;
                            m = next;
                        }
                    }
                }
            }
        }
        eprintln!("response={response} rows={} coefficients={m:?}", rows.len());
    }
    assert_eq!(m, MODEL);
}

#[test]
#[ignore = "用独立的 480 副检验个人打法预测"]
fn validate_personal() {
    let rows = corpus(62001, 30, "9512");
    for group in 0..6 {
        let mut sums = [0.; 4];
        let mut n = 0;
        for r in rows.iter().filter(|r| match group {
            0..=2 => r.tier == group,
            3 => r.response,
            4 => !r.response,
            _ => true,
        }) {
            n += 1;
            let old = r.error(&[[0; 8]; 4], true);
            sums[0] += old;
            sums[1] += if r.guard { old } else { r.error(&MODEL, false) };
            sums[2] += if r.guard { old } else { r.error(&MODEL, true) };
            sums[3] += r.error(&MODEL, true);
        }
        eprintln!(
            "group={group} n={n} v9/current/rolling/unguarded={:?}",
            sums.map(|x| x / n as f64)
        );
        assert!(n > 0);
        if group == 5 {
            assert!(sums[2] < sums[0]);
        }
    }
}

#[test]
fn styles_use_no_hidden_identity_and_bound_extreme_counts() {
    let empty = Counts::default();
    assert!(styles::estimate(empty, empty).is_none());
    for x in [[0; 5], [1, 0, 0, 1, 0], [0, 4_000_000, 0, 0, 136_000_000]] {
        let parts = styles::probabilities(styles::RATES, styles::DIVISOR, x);
        assert_eq!(parts.iter().sum::<u16>(), 1000);
        let adjusted = styles::adjusted([50, 100, 180, 200], parts, styles::CORRECTIONS);
        assert!(adjusted.iter().all(|n| (50..=200).contains(n)));
    }
    let counts = Counts {
        chi: 8,
        peng: 6,
        discards: 45,
        outer: 15,
        jiang: 8,
    };
    assert_eq!(
        styles::estimate(counts, empty),
        styles::estimate(empty, counts)
    );
}
