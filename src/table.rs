//! 单人牌桌。每次 advance 只推进一个引擎版本，动画与时钟由客户端控制。
mod bot;
use crate::{game::Game, model::*, score, tiles, *};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Policy {
    Basic,
    Uniform,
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
#[derive(Clone, Serialize, Deserialize)]
struct Session {
    config: Settings,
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

const FORMAT: &str = "wuhan-table-v1";
const POLICY_VERSION: u32 = 1;

impl Table {
    pub fn new(id: String, mut config: Settings) -> Result<Self> {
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
                round: 1,
                balance: [0; 4],
                previous: None,
            },
        )
    }
    fn start(id: String, session: Session) -> Result<Self> {
        let cfg = &session.config;
        tiles::choose(&cfg.bot_seed, 1, 1)?;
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
        json!({"format":FORMAT,"bot_version":POLICY_VERSION,"engine":env!("CARGO_PKG_VERSION"),
            "session":self.session,"record":self.game.export()})
    }
    pub fn restore(id: String, archive: &Value, until: Option<u64>) -> Result<Self> {
        if archive["format"] != FORMAT || archive["bot_version"] != POLICY_VERSION {
            return Err(invalid("需要兼容的武汉麻将 Web 牌谱"));
        }
        let mut session: Session = parse(&archive["session"])?;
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
        tiles::choose(&session.config.bot_seed, 1, 1)?;
        let mut args = json!({"game_id":id,"record":record});
        if let Some(n) = until {
            args["until_rev"] = json!(n)
        }
        let game = Game::load(&args)?;
        if archive["session"]["config"].get("rules").is_none() {
            // 旧存档未写入此字段。完整牌谱始终是恢复规则的依据。
            session.config.rules = game.rules();
        } else if session.config.rules != game.rules() {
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
        let duty = bot::duties(&position, s);
        view["session"] = json!(self.session);
        view["default_rules"] = json!(Rules::default());
        view["events"] = json!(self.game.visible_events(Some(s), -1));
        view["needs_input"] = json!(Self::waits_for_player(&actions));
        view["duties"] = json!({"push":duty.push,"rain":duty.rain});
        view["peng_peng_all_wait"] = json!(
            !self.ended()
                && position.openings(s) > 0
                && position.rules.limits_all_wait(position.openings(s))
                && shape::peng_peng_all_wait(
                    position.mapping().unwrap(),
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
        let view = self.game.view(Some(self.session.config.human));
        let p = &view["position"];
        if self.ended() {
            return Ok(Value::Null);
        }
        let args = json!({"position":p});
        let mut result = analysis::run("analysis.counts", &args)?;
        if p["phase"] == "turn" && p["actor"] == p["viewer"] {
            result["options"] = analysis::run("analysis.discards", &args)?["options"].take();
        } else if p["phase"] != "hai_di" && p["pending"]["from"] != p["viewer"] {
            result["waits"] = analysis::run("analysis.waits", &args)?["waits"].take();
        }
        let src = if matches!(p["phase"].as_str(), Some("claim" | "rob"))
            && p["pending"]["from"] != p["viewer"]
        {
            Some((
                p["pending"]["tile"].clone(),
                json!({"type":if p["phase"]=="rob"{"qiang_gang"}else{"dian_pao"},"from":p["pending"]["from"]}),
            ))
        } else if !p["drawn"].is_null() {
            Some((
                p["drawn"]["tile"].clone(),
                json!({"type":match p["drawn"]["source"].as_str(){Some("replacement")=>"gang_shang_hua",Some("hai_di")=>"hai_di",_=>"zi_mo"}}),
            ))
        } else {
            None
        };
        if let Some((tile, source)) = src {
            result["current"] = analysis::run(
                "analysis.hu",
                &json!({"position":p,"tile":tile,"source":source}),
            )?;
        }
        Ok(result)
    }
    fn bot(&self, s: Seat) -> Result<Action> {
        let view = self.game.view(Some(s));
        let p: Position = parse(&view["position"])?;
        let actions: Vec<Action> = parse(&view["legal_actions"])?;
        let cfg = &self.session.config;
        bot::decide(&p, s, &actions, cfg.policy, &cfg.bot_seed, self.rev())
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
        let summary = self.game.summary();
        let mut args = json!({"game_id":self.id(),"expect_rev":self.rev()});
        if summary["phase"] == "claim" || summary["phase"] == "rob" {
            let from: Seat = parse(&summary["pending"]["from"])?;
            let mut responses = Seats::new();
            for s in from.others() {
                responses.insert(
                    s,
                    if s == human {
                        input.clone().unwrap_or(Action::Pass)
                    } else {
                        self.bot(s)?
                    },
                );
            }
            args["responses"] = json!(responses);
            self.game.write("game.resolve", &args)?;
        } else {
            let s: Seat = parse(&summary["actor"])?;
            let a = if s == human {
                input.unwrap_or(Action::Pass)
            } else {
                self.bot(s)?
            };
            args["seat"] = json!(s);
            args["action"] = json!(a);
            self.game.write("game.act", &args)?;
        }
        Ok(())
    }
}
