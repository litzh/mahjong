//! 单人牌桌。每次 advance 只推进一个引擎版本，动画与时钟由客户端控制。
use crate::competition::{Deal, Hand, Progress, WIND, standings};
pub use crate::{ai::Strategy as Policy, competition::MatchMode};
use crate::{game::Game, model::*, score, tiles, *};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Player {
    Human {},
    Ai(ai::Profile),
    #[serde(rename = "m13a")]
    M13A {},
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    #[serde(default, skip_serializing_if = "MatchMode::free")]
    pub match_mode: MatchMode,
    #[serde(default, deserialize_with = "Rules::read_object")]
    pub rules: Rules,
    pub human: Seat,
    pub dealer: Seat,
    pub policy: Policy,
    #[serde(default)]
    pub seed: String,
    #[serde(default)]
    pub bot_seed: String,
}
impl Settings {
    fn defaults(&self) -> Seats<Player> {
        per_seat(|s| {
            if s == self.human {
                Player::Human {}
            } else {
                Player::Ai(ai::Profile::new(self.policy))
            }
        })
    }
    fn check_players(&self, players: &Seats<Player>) -> Result<()> {
        if SEATS.iter().any(|s| match players.get(s) {
            Some(Player::Human {}) => *s != self.human,
            Some(Player::Ai(_) | Player::M13A {}) => *s == self.human,
            None => true,
        }) {
            return Err(invalid("请配置四个座位，且只有本人座位可以是真人"));
        }
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Session {
    config: Settings,
    players: Seats<Player>,
    round: u32,
    // 所有结算的分母均整除 6。
    balance: [i64; 4],
    previous: Option<Seat>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    history: Vec<Hand>,
}

impl Session {
    fn progress(&self) -> Result<Progress> {
        let mut progress = Progress::default();
        if self.config.match_mode.free() {
            if !self.history.is_empty() {
                return Err(invalid("自由对局不接受比赛记录"));
            }
            return Ok(progress);
        }
        if self.round as usize != self.history.len() + 1 {
            return Err(invalid("比赛副数与记录不符"));
        }
        for hand in &self.history {
            progress.record(self.config.rules, hand)?;
        }
        if progress.finished()
            || progress.balance != self.balance
            || progress.previous != self.previous
            || progress
                .dealer
                .is_some_and(|seat| seat != self.config.dealer)
        {
            return Err(invalid("比赛进度与本副开局不符"));
        }
        Ok(progress)
    }
    fn deal(&self) -> Deal {
        Deal {
            dealer: self.config.dealer,
            previous_jin_ding: self.previous,
            seed: self.config.seed.clone(),
            bot_seed: self.config.bot_seed.clone(),
        }
    }
}
#[derive(Clone)]
pub struct Table {
    game: Game,
    session: Session,
    // 本副各座首次采纳备选后的版本号。只进存档，不向其他座位公开。
    m13_changes: [Option<u64>; 4],
}

const FORMAT: &str = "wuhan-table-v2";
const LEGACY_FORMAT: &str = "wuhan-table-v1";

impl Table {
    pub fn m13a(id: String, config: Settings) -> Result<Self> {
        let players = per_seat(|s| {
            if s == config.human {
                Player::Human {}
            } else {
                Player::M13A {}
            }
        });
        Self::with_players(id, config, players)
    }
    pub fn uses_m13a(&self) -> bool {
        self.session
            .players
            .values()
            .any(|p| matches!(p, Player::M13A {}))
    }
    pub fn new(id: String, config: Settings) -> Result<Self> {
        let players = config.defaults();
        Self::with_players(id, config, players)
    }
    pub fn with_players(id: String, mut config: Settings, players: Seats<Player>) -> Result<Self> {
        config.check_players(&players)?;
        if config.seed.is_empty() {
            config.seed = (100000000 + OsRng.next_u32() % 900000000).to_string();
        }
        if config.bot_seed.is_empty() {
            config.bot_seed = tiles::derive_seed(&config.seed, u64::MAX)?;
        }
        Self::start(
            id,
            Session {
                config,
                players,
                round: 1,
                balance: [0; 4],
                previous: None,
                history: vec![],
            },
        )
    }
    fn start(id: String, session: Session) -> Result<Self> {
        let cfg = &session.config;
        tiles::validate_seed(&cfg.bot_seed)?;
        let game = Game::create_with_rules(
            &json!({
                "game_id":id,"dealer":cfg.dealer,
                "previous_jin_ding":session.previous,
                "setup":{"kind":"seeded","shuffle":tiles::SHUFFLE,"seed":cfg.seed}
            }),
            cfg.rules,
        )?;
        Ok(Self {
            game,
            session,
            m13_changes: [None; 4],
        })
    }
    pub fn id(&self) -> &str {
        &self.game.id
    }
    pub fn rev(&self) -> u64 {
        self.game.rev
    }
    pub fn ended(&self) -> bool {
        self.game.ended()
    }
    pub fn archive(&self) -> Value {
        let mut session = json!(self.session);
        session["config"]["rules"] = self.game.rules().saved();
        let mut saved = json!({"format":FORMAT,"bot_version":ai::VERSION,"engine":env!("CARGO_PKG_VERSION"),
            "session":session,"record":self.game.export()});
        if self.uses_m13a() {
            saved["m13_changes"] = json!(self.m13_changes);
        }
        saved
    }
    pub fn restore(id: String, archive: &Value, until: Option<u64>) -> Result<Self> {
        let legacy = archive["format"] == LEGACY_FORMAT;
        if (!legacy && archive["format"] != FORMAT) || archive["bot_version"] != ai::VERSION {
            return Err(invalid("需要兼容的武汉麻将 Web 牌谱"));
        }
        let mut data = archive["session"].clone();
        // 旧豁免字段只允许在与对应旧牌谱一致时读入，不能由新对局设置注入。
        let stored = data["config"]
            .as_object_mut()
            .and_then(|cfg| cfg.remove("rules"));
        if legacy {
            let settings: Settings = parse(&data["config"])?;
            if data.get("players").is_some() {
                return Err(invalid("旧版牌谱不支持分座位策略"));
            }
            data["players"] = json!(settings.defaults());
        }
        let mut session: Session = parse(&data)?;
        session.config.check_players(&session.players)?;
        if data["players"] != json!(session.players) {
            return Err(invalid("存档缺少完整的座位策略或版本"));
        }
        if session.round == 0
            || session.round > 1_000_000
            || session
                .balance
                .iter()
                .any(|x| x.unsigned_abs() > 1_000_000_000_000)
            || session.balance.iter().sum::<i64>() != 0
        {
            return Err(invalid("无效的副数或累计分"));
        }
        let record = &archive["record"];
        let initial = &record["initial"];
        if initial["kind"] != "seeded"
            || initial["seed"] != session.config.seed
            || initial["dealer"] != json!(session.config.dealer)
            || initial["previous_jin_ding"] != json!(session.previous)
            || record["steps"].as_array().is_none_or(|s| s.len() > 1024)
        {
            return Err(invalid("牌谱与对局设置不匹配"));
        }
        tiles::validate_seed(&session.config.bot_seed)?;
        let mut args = json!({"game_id":id,"record":record});
        if let Some(n) = until {
            args["until_rev"] = json!(n)
        }
        let game = Game::load(&args)?;
        // 早期存档未写入此字段，或只存了当时的 14 项。完整牌谱是恢复规则的依据。
        if let Some(fields) = stored
            && fields != game.rules().saved()
            && fields != game.rules().replay_fields(game.replay_version())
        {
            return Err(invalid("牌谱与对局规则不匹配"));
        }
        session.config.rules = game.rules();
        session.progress()?;
        let mut m13_changes = [None; 4];
        if session
            .players
            .values()
            .any(|p| matches!(p, Player::M13A {}))
        {
            m13_changes = parse(&archive["m13_changes"])?;
            for s in SEATS {
                let mark = &mut m13_changes[s.index()];
                if let Some(rev) = *mark {
                    if rev == 0
                        || rev > record["steps"].as_array().unwrap().len() as u64
                        || !matches!(session.players[&s], Player::M13A {})
                    {
                        return Err(invalid("M13-A 改打记录不符"));
                    }
                    if rev > game.rev {
                        *mark = None;
                    }
                }
            }
        }
        Ok(Self {
            game,
            session,
            m13_changes,
        })
    }
    pub fn branch(&self, id: String, at: u64) -> Result<Self> {
        Self::restore(id, &self.archive(), Some(at))
    }
    pub fn next(&self, id: String) -> Result<Self> {
        if !self.ended() {
            return Err(invalid("本副尚未结束"));
        }
        let mut next = self.session.clone();
        let out = &self.game.summary()["outcome"];
        let mut hand = Hand::new(
            next.config.dealer,
            &score::Outcome::read(out, next.config.human)?,
        );
        let deal = next.deal().next(next.config.rules, &hand)?;
        if next.config.match_mode == MatchMode::OneWind {
            hand.observe(&self.game.position(None));
            let mut progress = next.progress()?;
            progress.record(next.config.rules, &hand)?;
            if progress.finished() {
                return Err(error("MATCH_ENDED", "一风比赛已结束，请新开对局"));
            }
            next.balance = progress.balance;
            next.history.push(hand);
        } else {
            for s in SEATS {
                next.balance[s.index()] += hand.delta[&s].0;
            }
        }
        next.previous = deal.previous_jin_ding;
        next.config.dealer = deal.dealer;
        next.config.seed = deal.seed;
        next.config.bot_seed = deal.bot_seed;
        next.round += 1;
        Self::start(id, next)
    }
    fn waits_for_player(actions: &[Action]) -> bool {
        !actions.is_empty() && actions != [Action::Pass]
    }
    // 普通对局只发本人视角。全知复盘须由服务端检查原副已结束。
    pub fn snapshot(&self, full: bool) -> Result<Value> {
        let s = self.session.config.human;
        let mut view = self.game.view(Some(s));
        let position = self.game.position(Some(s));
        let actions: Vec<Action> = parse(&view["legal_actions"])?;
        let duty = ai::duties(&position, s);
        view["session"] = json!(self.session);
        view["session"]["config"]["rules"] = self.game.rules().saved();
        view["default_rules"] = json!(Rules::default());
        view["perception_presets"] = json!(ai::perception::Perception::PRESETS);
        view["events"] = json!(self.game.visible_events(Some(s), -1));
        if self.session.config.match_mode == MatchMode::OneWind {
            // 当前副的结算只在视图中计入，next 才将它写入下一副的赛程。
            let mut progress = self.session.progress()?;
            let slot = progress.rotations;
            let repeats = progress.repeats;
            if self.ended() {
                let hand = Hand::new(
                    self.session.config.dealer,
                    &score::Outcome::read(&view["outcome"], s)?,
                );
                progress.record(self.session.config.rules, &hand)?;
            } else {
                progress.balance = self.game.wind_context(progress.context())?.balance;
            }
            view["competition"] = json!({
                "circle":slot/4+1,"dealer_turn":slot%4+1,"repeats":repeats,
                "rotations":progress.rotations,"total_rotations":WIND,
                "finished":progress.finished(),"standings":standings(progress.balance)
            });
        }
        view["needs_input"] = json!(Self::waits_for_player(&actions));
        // 只提示当前可打的普通将牌，对其他和牌者没有豁免。
        let rain_exempt: Vec<_> = s
            .others()
            .into_iter()
            .filter(|&target| {
                actions.iter().any(|a| {
                    matches!(*a, Action::Discard { tile }
                if tile.is_jiang() && score::protected_discard(&position, s, target, tile))
                })
            })
            .collect();
        view["duties"] = json!({"push":duty.push,"rain":duty.rain,
            "rain_exempt":rain_exempt,"withheld":position.tui_jin_pending});
        view["peng_peng_all_wait"] = json!(
            !self.ended()
                && position.openings(s) > 0
                && position.rules.limits_all_wait(position.openings(s))
                && shape::peng_peng_all_wait(
                    &position,
                    position.hand.as_ref().unwrap(),
                    position.groups(s)
                )
        );
        view["fixed"] = json!(per_seat(|x| score::fixed_fan(&position, x)));
        if let Some(shape) = &self.game.winning_shape {
            view["winning_shape"] = shape.clone();
        }
        if full || self.ended() {
            let mut hands = Seats::new();
            for other in SEATS {
                let v = self.game.view(Some(other));
                hands.insert(other, v["position"]["hand"].clone());
                view["position"]["melds"][other.name()] =
                    v["position"]["melds"][other.name()].clone();
            }
            view["hands"] = json!(hands);
        }
        Ok(view)
    }
    fn wind_context(&self) -> Result<Option<ai::WindContext>> {
        if self.session.config.match_mode.free() {
            return Ok(None);
        }
        self.game
            .wind_context(self.session.progress()?.context())
            .map(Some)
    }
    // 只在用户切换到 L4 或 L5 时运行。复盘时即使允许亮手，也重新投影真人视角。
    pub fn advice_l4(&self) -> Result<Value> {
        self.advice_l4_with_version(None)
    }
    pub fn advice_l4_with_version(&self, version: Option<u32>) -> Result<Value> {
        self.advice_search(Policy::MonteCarlo, version)
    }
    pub fn advice_l5(&self) -> Result<Value> {
        self.advice_l5_with_version(None)
    }
    pub fn advice_l5_with_version(&self, version: Option<u32>) -> Result<Value> {
        self.advice_search(Policy::Personalized, version)
    }
    fn advice_search(&self, policy: Policy, version: Option<u32>) -> Result<Value> {
        let mut profile = ai::Profile::new(policy);
        if let Some(v) = version {
            profile.version = v;
        }
        let human = self.session.config.human;
        if self.ended() || !Self::waits_for_player(&self.game.legal(human)) {
            return Ok(Value::Null);
        }
        Ok(json!(self.game.evaluate(
            human,
            profile,
            &self.session.config.bot_seed,
            self.wind_context()?,
        )?))
    }
    pub fn analysis(&self) -> Result<Value> {
        if self.ended() {
            return Ok(Value::Null);
        }
        let human = self.session.config.human;
        let p = self.game.position(Some(human));
        let phase = p.phase.unwrap();
        let args = json!({"position":p});
        let mut result = analysis::run("analysis.counts", &args)?;
        // 提示与真人座位绑定。即使在全知复盘中，也只用该步的本人投影。
        result["progress"] = ai::overview(&p, human)?;
        let legal = self.game.legal(human);
        if Self::waits_for_player(&legal) {
            let input = ai::DecisionInput {
                seat: human,
                rev: self.rev(),
                position: &p,
                legal_actions: &legal,
            };
            for (key, policy) in [
                ("advice", Policy::Heuristic),
                ("advice_l3", Policy::Intermediate),
            ] {
                result[key] = json!(ai::Profile::new(policy).evaluate(&input)?);
            }
        }
        if phase == Phase::Turn && p.actor == Some(human) {
            result["options"] = analysis::run("analysis.discards", &args)?["options"].take();
        } else if phase != Phase::HaiDi && p.pending.is_none_or(|v| v.from != human) {
            result["waits"] = analysis::run("analysis.waits", &args)?["waits"].take();
        }
        if let Some((tile, source)) = Source::current(phase, p.drawn, p.pending)
            && source.from != Some(human)
        {
            result["current"] = analysis::run(
                "analysis.hu",
                &json!({"position":p,"tile":tile,"source":source}),
            )?;
        }
        Ok(result)
    }
    pub fn advance(&mut self, input: Option<Action>) -> Result<()> {
        self.advance_with(input, |_| Err(invalid("本牌谱需要 M13-A 本地服务")))
    }
    pub fn advance_with(
        &mut self,
        input: Option<Action>,
        mut infer: impl FnMut(Value) -> Result<(usize, bool)>,
    ) -> Result<()> {
        if self.ended() {
            return Err(error("ENDED", "本副已结束"));
        }
        let human = self.session.config.human;
        let legal = self.game.legal(human);
        let need = Self::waits_for_player(&legal);
        if need != input.is_some() || input.as_ref().is_some_and(|a| !legal.contains(a)) {
            return Err(error(
                "ILLEGAL_ACTION",
                if need {
                    "请提交当前可用的操作"
                } else {
                    "请等待本家行动"
                },
            ));
        }
        let wind = self.wind_context()?;
        let mut changes = self.m13_changes;
        self.game
            .step_with(|g, seat, _| match self.session.players[&seat] {
                Player::Human {} => Ok(input.clone().unwrap_or(Action::Pass)),
                Player::M13A {} => {
                    let actions = g.legal(seat);
                    if let [only] = actions.as_slice() {
                        return Ok(only.clone());
                    }
                    let used = changes[seat.index()].is_some();
                    let features = training::encode_game(g, seat, &actions, true)?;
                    let hu = if !used && actions.contains(&Action::Hu) {
                        training::continue_hu(&ai::DecisionInput {
                            seat,
                            rev: g.rev,
                            position: &g.position(Some(seat)),
                            legal_actions: &actions,
                        })?
                        .map(|(i, facts, _)| (i, facts))
                    } else {
                        None
                    };
                    let (idx, changed) =
                        infer(json!({"x":features.as_slice(), "used":used, "hu":hu}))?;
                    if changed {
                        if used {
                            return Err(invalid("M13-A 重复改打"));
                        }
                        changes[seat.index()] = Some(g.rev + 1);
                    }
                    actions
                        .get(idx)
                        .cloned()
                        .ok_or_else(|| invalid("M13-A 动作越界"))
                }
                Player::Ai(profile) => g
                    .evaluate(seat, profile, &self.session.config.bot_seed, wind)?
                    .select(&self.session.config.bot_seed)?
                    .ok_or_else(|| invalid("该座位无行动权")),
            })?;
        self.m13_changes = changes;
        Ok(())
    }
}
