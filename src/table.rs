//! 单人牌桌。每次 advance 只推进一个引擎版本，动画与时钟由客户端控制。
pub use crate::ai::Strategy as Policy;
use crate::{game::Game, model::*, score, tiles, *};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Player {
    Human {},
    Ai(ai::Profile),
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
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
            Some(Player::Ai(_)) => *s == self.human,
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
}
#[derive(Clone)]
pub struct Table {
    game: Game,
    session: Session,
}

const FORMAT: &str = "wuhan-table-v2";
const LEGACY_FORMAT: &str = "wuhan-table-v1";

impl Table {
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
            },
        )
    }
    fn start(id: String, session: Session) -> Result<Self> {
        let cfg = &session.config;
        tiles::validate_seed(&cfg.bot_seed)?;
        let game = Game::create(&json!({
            "game_id":id,"ruleset":RULESET,"rules":cfg.rules,"dealer":cfg.dealer,
            "previous_jin_ding":session.previous,
            "setup":{"kind":"seeded","shuffle":tiles::SHUFFLE,"seed":cfg.seed}
        }))?;
        Ok(Self { game, session })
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
        json!({"format":FORMAT,"bot_version":ai::VERSION,"engine":env!("CARGO_PKG_VERSION"),
            "session":self.session,"record":self.game.export()})
    }
    pub fn restore(id: String, archive: &Value, until: Option<u64>) -> Result<Self> {
        let legacy = archive["format"] == LEGACY_FORMAT;
        if (!legacy && archive["format"] != FORMAT) || archive["bot_version"] != ai::VERSION {
            return Err(invalid("需要兼容的武汉麻将 Web 牌谱"));
        }
        let mut data = archive["session"].clone();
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
        if data["config"].get("rules").is_none()
            || (game.replay_version() <= 2 && data["config"]["rules"] == game.rules().v2_fields())
        {
            session.config.rules = game.rules();
        }
        if session.config.rules != game.rules() {
            return Err(invalid("牌谱与对局规则不匹配"));
        }
        Ok(Self { game, session })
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
        for s in SEATS {
            let q = &out["delta"][s.name()];
            next.balance[s.index()] += q["num"].as_i64().unwrap() * 6 / q["den"].as_i64().unwrap();
        }
        next.previous = parse(&out["previous_jin_ding"])?;
        next.config.dealer = parse(&out["next_dealer"])?;
        next.config.seed = tiles::derive_seed(&next.config.seed, u64::MAX - 1)?;
        next.config.bot_seed = tiles::derive_seed(&next.config.bot_seed, u64::MAX - 2)?;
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
        let position: Position = parse(&view["position"])?;
        let actions: Vec<Action> = parse(&view["legal_actions"])?;
        let duty = ai::duties(&position, s);
        view["session"] = json!(self.session);
        view["default_rules"] = json!(Rules::default());
        view["perception_presets"] = json!(ai::perception::Perception::PRESETS);
        view["events"] = json!(self.game.visible_events(Some(s), -1));
        view["needs_input"] = json!(Self::waits_for_player(&actions));
        view["duties"] =
            json!({"push":duty.push,"rain":duty.rain,"withheld":self.game.push_pending(s)});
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
        self.game
            .step_with(|g, seat, _| match self.session.players[&seat] {
                Player::Human {} => Ok(input.clone().unwrap_or(Action::Pass)),
                Player::Ai(profile) => g
                    .evaluate(seat, profile)?
                    .select(&self.session.config.bot_seed)?
                    .ok_or_else(|| invalid("该座位无行动权")),
            })?;
        Ok(())
    }
}
