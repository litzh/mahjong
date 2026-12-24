use crate::{
    model::*,
    score::{Evidence, Obligations},
    tiles::{Mapping, Tile},
    *,
};
use serde_json::json;
use std::{
    cmp::Reverse,
    collections::{BTreeSet, VecDeque},
};
#[cfg(test)]
mod rule_tests;
pub(crate) mod scenario;

#[derive(Clone)]
pub(crate) struct Game {
    pub id: String,
    pub rev: u64,
    initial: Value,
    wall: VecDeque<Tile>,
    map: Mapping,
    board: Position,
    hands: Seats<Vec<Tile>>,
    guo_shui: Seats<GuoShuiState>,
    drawn: Option<Drawn>,
    phase: Phase,
    actor: Option<Seat>,
    sea: u8,
    steps: Vec<Value>,
    events: Vec<Value>,
    entries: Vec<Value>,
    outcome: Option<Value>,
    // 缓存引擎最终选中的和法，供牌桌和评测统计使用，不改变牌谱事件。
    pub(crate) winning_shape: Option<Value>,
    obligations: Obligations,
    interim_paid: BTreeSet<Seat>,
}
fn take(h: &mut Vec<Tile>, t: Tile) {
    h.remove(h.iter().position(|&x| x == t).expect("已核对持牌"));
}
pub(crate) fn action(v: &Value) -> Result<Action> {
    let a: Action = parse(v)?;
    if matches!(
        a,
        Action::Hu | Action::Pass | Action::Peng | Action::DianGang
    ) {
        fields(v, &["type"])?
    }
    Ok(a)
}
impl Game {
    pub fn create(p: &Value) -> Result<Self> {
        fields(
            p,
            &[
                "game_id",
                "setup",
                "ruleset",
                "dealer",
                "previous_jin_ding",
                "rules",
            ],
        )?;
        if p["ruleset"] != RULESET {
            return Err(invalid("规则版本不匹配"));
        }
        let rules = p
            .get("rules")
            .map(Rules::read_object)
            .transpose()
            .map_err(|e| invalid(&format!("规则配置错误，{e}")))?
            .unwrap_or_default();
        Self::create_with_rules(p, rules)
    }

    // 旧 Web 对局的下一副和连庄模拟继续采用旧版全求人规则。
    pub(crate) fn create_with_rules(p: &Value, rules: Rules) -> Result<Self> {
        let mut initial = tiles::setup(&p["setup"])?;
        initial["rules"] = rules.saved();
        initial["dealer"] = p["dealer"].clone();
        initial["previous_jin_ding"] = p["previous_jin_ding"].clone();
        let version = if rules.legacy_exemption.is_some() {
            4
        } else if rules.legacy_rain {
            5
        } else {
            REPLAY_VERSION
        };
        Self::start(string(p, "game_id")?.to_owned(), initial, version)
    }
    fn start(id: String, initial: Value, version: u8) -> Result<Self> {
        let dealer: Seat = parse(&initial["dealer"])?;
        let prev: Option<Seat> = parse(&initial["previous_jin_ding"])?;
        let wall: Vec<Tile> = parse(&initial["wall"])?;
        let mut hands = per_seat(|_| Vec::new());
        for (i, &t) in wall[..53].iter().enumerate() {
            let idx = if i < 48 { i / 4 } else { i };
            hands
                .get_mut(&SEATS[(dealer.index() + idx) % 4])
                .unwrap()
                .push(t)
        }
        for h in hands.values_mut() {
            h.sort()
        }
        // 四家拿齐 53 张后，下一张立即亮出。庄家按正常行牌规则行动。
        let map = Mapping::new(wall[53]);
        let mut rules = match version {
            1 => Rules::V1,
            2 => Rules::from_old_fields(&initial["rules"])?.legacy(),
            3 | 4 => Rules::from_old_fields(&initial["rules"])?,
            _ => parse(&initial["rules"])?,
        };
        if version == 5 {
            rules.legacy_rain = true;
        }
        let board = Position {
            ruleset: RULESET.into(),
            replay_version: (version != REPLAY_VERSION).then_some(version),
            rules,
            viewer: "public".into(),
            dealer: Some(dealer),
            previous_jin_ding: Some(prev),
            indicator: Some(map.indicator),
            pi: Some(map.pi.to_vec()),
            lai: Some(map.lai),
            melds: per_seat(|_| vec![]),
            singles: per_seat(|_| vec![]),
            rivers: per_seat(|_| vec![]),
            ..Default::default()
        };
        let mut g = Self::from_board(id, initial, board, hands, wall[54..].to_vec().into());
        g.actor = Some(dealer);
        g.emit(json!({"type":"started","dealer":dealer,"dice":g.initial["dice"],"wall_left":g.wall.len(),"private":g.hands}));
        g.emit(json!({"type":"indicator","indicator":map.indicator,"pi":map.pi,"lai":map.lai}));
        Ok(g)
    }

    fn from_board(
        id: String,
        initial: Value,
        board: Position,
        hands: Seats<Vec<Tile>>,
        wall: VecDeque<Tile>,
    ) -> Self {
        Self {
            id,
            rev: 0,
            initial,
            wall,
            map: board.mapping().expect("已亮指示牌"),
            board,
            hands,
            guo_shui: Seats::new(),
            drawn: None,
            phase: Phase::Turn,
            actor: None,
            sea: 0,
            steps: vec![],
            events: vec![],
            entries: vec![],
            outcome: None,
            winning_shape: None,
            obligations: Obligations::default(),
            interim_paid: BTreeSet::new(),
        }
    }

    // 仅从已采样的数据构造新状态机。不能携带真实对局的历史、种子、牌墙或待响应意图。
    pub(crate) fn from_sample(
        p: Position,
        hands: Seats<Vec<Tile>>,
        wall: VecDeque<Tile>,
        sea: u8,
    ) -> Result<Self> {
        let seat = p.seat().ok_or_else(|| invalid("采样局面缺少座位"))?;
        let board = Position {
            viewer: "public".into(),
            ruleset: p.ruleset,
            rules: p.rules,
            replay_version: p.replay_version,
            dealer: p.dealer,
            previous_jin_ding: p.previous_jin_ding,
            indicator: p.indicator,
            pi: p.pi,
            lai: p.lai,
            pending: p.pending,
            melds: p.melds,
            singles: p.singles,
            rivers: p.rivers,
            ..Default::default()
        };
        let mut g = Self::from_board("simulation".into(), Value::Null, board, hands, wall);
        g.actor = p.actor;
        g.phase = p.phase.ok_or_else(|| invalid("采样局面缺少阶段"))?;
        g.drawn = p.drawn;
        g.sea = sea;
        if let Some(limit) = p.guo_shui {
            g.guo_shui.insert(seat, limit);
        }
        g.obligations
            .rain_done
            .extend(p.xia_yu_done.into_iter().map(|s| (seat, s)));
        for target in p.xia_yu_missed {
            g.obligations.missed.entry(target).or_default().insert(seat);
        }
        if p.tui_jin_missed {
            g.obligations.missed_push.insert(seat);
            if p.tui_jin_pending || !p.rules.tui_jin_repair {
                g.obligations.tui_jin.insert(seat);
            }
        }
        // 已经结过的七皮、十杠只占名额，模拟净分从本次决策开始。
        for s in SEATS {
            let (pi, gangs) = g.board.gang_counts(s);
            if pi >= 7 || gangs >= 10 {
                g.interim_paid.insert(s);
            }
        }
        if !g.conserved() {
            return Err(error("SAMPLE_CONFLICT", "采样后牌张不守恒"));
        }
        Ok(g)
    }
    fn emit(&mut self, mut e: Value) {
        e["rev"] = json!(self.rev);
        self.events.push(e)
    }
    pub(crate) fn remaining(&self) -> usize {
        self.wall.len()
    }
    pub fn ended(&self) -> bool {
        self.phase == Phase::Ended
    }
    pub fn summary(&self) -> Value {
        let mut r = json!({"game_id":self.id,"rev":self.rev,"phase":self.phase});
        if let Some(a) = self.actor {
            r["actor"] = json!(a)
        }
        if let Some(x) = self.board.pending {
            r["pending"] = json!(x)
        }
        if let Some(x) = &self.outcome {
            r["outcome"] = x.clone()
        }
        if self.rev == 0 {
            r["wall_left"] = json!(self.wall.len());
            r["indicator"] = json!(self.map.indicator);
            r["pi"] = json!(self.map.pi);
            r["lai"] = json!(self.map.lai);
        }
        r
    }
    pub(crate) fn position(&self, who: Option<Seat>) -> Position {
        let mut p = self.board.clone();
        p.phase = Some(self.phase);
        p.actor = self.actor;
        p.wall_left = Some(self.wall.len());
        p.open_meld_count = per_seat(|s| p.openings(s));
        p.opened = per_seat(|s| p.openings(s) > 0);
        p.hand_sizes = per_seat(|s| self.hands[&s].len());
        for (&s, ms) in &mut p.melds {
            for m in ms {
                *m = m.visible(who == Some(s))
            }
        }
        if let Some(s) = who {
            p.viewer = s.name().into();
            p.hand = Some(self.hands[&s].clone());
            p.guo_shui = self.guo_shui.get(&s).cloned();
            p.tui_jin_missed = self.obligations.missed_push.contains(&s);
            p.tui_jin_pending = p.tui_jin_missed && self.obligations.tui_jin.contains(&s);
            p.xia_yu_missed = self
                .obligations
                .missed
                .iter()
                .filter_map(|(&target, missed)| missed.contains(&s).then_some(target))
                .collect();
            p.xia_yu_done = self
                .obligations
                .rain_done
                .iter()
                .filter_map(|&(player, target)| (player == s).then_some(target))
                .collect();
            if self.actor == who {
                p.drawn = self.drawn
            }
        }
        p
    }
    // 从本副开始时的积分推到当前步。模拟从当前局面启动，不会重结这些账。
    pub fn wind_context(&self, mut opening: ai::WindContext) -> Result<ai::WindContext> {
        for entry in &self.entries {
            let delta: Seats<score::Points> = parse(&entry["delta"])?;
            for seat in SEATS {
                opening.balance[seat.index()] += delta[&seat].0;
            }
        }
        Ok(opening)
    }
    pub fn evaluate(
        &self,
        seat: Seat,
        profile: ai::Profile,
        bot_seed: &str,
        wind: Option<ai::WindContext>,
    ) -> Result<ai::Evaluation> {
        profile.evaluate_with_wind(
            &ai::DecisionInput {
                seat,
                rev: self.rev,
                position: &self.position(Some(seat)),
                legal_actions: &self.legal(seat),
            },
            bot_seed,
            wind,
        )
    }
    pub fn view(&self, who: Option<Seat>) -> Value {
        let p = self.position(who);
        let mut result = json!({"game_id":self.id,"rev":self.rev,"position":p});
        if let Some(s) = who {
            result["legal_actions"] = json!(self.legal(s))
        }
        if let Some(out) = &self.outcome {
            result["outcome"] = out.clone();
            result["hands"] = json!(self.hands)
        }
        result
    }
    pub fn visible_events(&self, who: Option<Seat>, after: i64) -> Vec<Value> {
        self.events
            .iter()
            .filter(|e| e["rev"].as_i64().unwrap() > after)
            .cloned()
            .map(|mut e| {
                if e["type"] == "started" {
                    if let Some(s) = who {
                        e["hand"] = e["private"][s.name()].clone()
                    }
                    e.as_object_mut().unwrap().remove("private");
                }
                if who.is_none_or(|s| e["seat"] != s.name()) {
                    if e["type"] == "draw" {
                        e.as_object_mut().unwrap().remove("tile");
                    }
                    if e["type"] == "meld" && e["meld"]["type"] == "an_gang" {
                        e["meld"] = json!({"type":"an_gang"})
                    }
                }
                e
            })
            .collect()
    }
    fn source(&self) -> Option<(Tile, Source)> {
        Source::current(self.phase, self.drawn, self.board.pending)
    }
    fn hu(&self, s: Seat, settle: bool) -> Option<score::Judgment> {
        if self.board.openings(s) == 0 {
            return None;
        }
        let (t, src) = self.source()?;
        let result = self.judgment(s, t, src, settle);
        result.can_hu().then_some(result)
    }
    // 仅离线标注。按截和顺序找出会和这张牌的首家，再用实际出牌后的责任结算。
    #[cfg(test)]
    pub(crate) fn discard_label(&self, from: Seat, tile: Tile) -> Option<(Seat, score::Points)> {
        let src = Source {
            kind: Origin::DianPao,
            from: Some(from),
        };
        let winner = from
            .others()
            .into_iter()
            .find(|&s| self.board.openings(s) > 0 && self.judgment(s, tile, src, false).can_hu())?;
        let mut copy = self.clone();
        copy.act(from, Action::Discard { tile });
        let j = copy.hu(winner, true).unwrap();
        let cost: score::Points = parse(&j.full["settlement"]["delta"][from.name()]).unwrap();
        Some((winner, score::Points(-cost.0)))
    }
    fn judgment(&self, s: Seat, t: Tile, src: Source, settle: bool) -> score::Judgment {
        if self.board.rules.tui_jin_stop_hu && self.obligations.missed_push.contains(&s) {
            return score::Judgment::rejected(src, "TUI_JIN_STOP_HU");
        }
        let shapes = shape::solve(
            &self.board,
            &self.hands[&s],
            self.board.groups(s),
            src.from.map(|_| t),
        );
        let evidence = Evidence {
            hands: &self.hands,
            obligations: &self.obligations,
        };
        score::judge(
            &self.board,
            s,
            t,
            src,
            &shapes,
            self.guo_shui.get(&s).and_then(|state| state.at(t)),
            settle.then_some(&evidence),
        )
    }
    pub fn legal(&self, s: Seat) -> Vec<Action> {
        if !can_act(self.phase, self.actor, self.board.pending, s) {
            return vec![];
        }
        legal_actions(
            &self.board,
            s,
            &self.hands[&s],
            self.phase,
            self.wall.len() > 13,
            self.hu(s, false).is_some(),
        )
    }
    fn draw(&mut self, s: Seat, replacement: bool) {
        let sea = !replacement && self.wall.len() <= 14;
        let source = if sea {
            DrawKind::HaiDi
        } else if replacement {
            DrawKind::Replacement
        } else {
            DrawKind::Normal
        };
        if sea {
            self.sea += 1
        }
        let t = if replacement {
            self.wall.pop_back()
        } else {
            self.wall.pop_front()
        }
        .expect("牌墙已保留海底");
        self.guo_shui.remove(&s);
        let h = self.hands.get_mut(&s).unwrap();
        h.push(t);
        h.sort();
        self.drawn = Some(Drawn { tile: t, source });
        self.phase = if sea { Phase::HaiDi } else { Phase::Turn };
        self.actor = Some(s);
        self.emit(
            json!({"type":"draw","seat":s,"tile":t,"source":source,"wall_left":self.wall.len()}),
        )
    }
    // 手牌已扣除所打的牌，补摸尚未进行。零张时补摸的新皮不算前一次留皮。
    fn check_push(&mut self, s: Seat, tile: Tile, replace: bool) {
        if self.board.rules.tui_jin_liability == rules::TuiJinLiability::Off {
            return;
        }
        let hand = &self.hands[&s];
        let held = hand.iter().filter(|t| self.map.pi.contains(t)).count();
        let played_pi = self.map.pi.contains(&tile);
        if held == 0 {
            if self.board.rules.tui_jin_repair {
                self.obligations.tui_jin.remove(&s);
            }
            return;
        }
        // 补牌后仍可继续推。余 13 张打出一张皮子后不能再补，已尽本回合义务。
        // 牌墙允许补牌时，主动不补且仍留皮，终局需要复核承包。
        if replace
            || !self
                .board
                .rules
                .review_retained_pi(played_pi, self.wall.len() > 13)
        {
            return;
        }
        if score::push_obligation(&self.board, s, held) {
            self.obligations.tui_jin.insert(s);
            if !self.board.legacy() {
                self.obligations.missed_push.insert(s);
            }
        }
    }
    fn check_rain(&mut self, s: Seat, t: Tile) {
        use rules::{RainAction, RainDuration};
        let rules = self.board.rules;
        self.obligations.rain_met.clear();
        for target in s.others() {
            if let Some((from, suit)) = score::rain(&self.board, target)
                && s != from
                && !self.obligations.rain_done.contains(&(s, target))
            {
                let action = rules.rain_action(self.map, suit, t, Some(&self.hands[&s]));
                if rules.xia_yu_duration.finished(action) {
                    // 先记下本张履约，再关闭时限。普通舍牌还要等其他玩家响应。
                    if action == RainAction::Met && self.board.pending.is_some() {
                        self.obligations.rain_met.insert(target);
                    }
                    self.obligations.rain_done.insert((s, target));
                }
                if action == RainAction::Missed {
                    self.obligations.missed.entry(target).or_default().insert(s);
                } else if action == RainAction::Met
                    && rules.xia_yu_duration == RainDuration::EveryTurnRepair
                    && let Some(missed) = self.obligations.missed.get_mut(&target)
                {
                    missed.remove(&s);
                    if missed.is_empty() {
                        self.obligations.missed.remove(&target);
                    }
                }
            }
        }
    }
    fn record(&mut self, entry: Value) {
        self.emit(json!({"type":"settled","entry":entry}));
        self.entries.push(entry)
    }
    // 每次开口或杠牌都会改变公开番，及时解除已经补足的全桌缺口。
    fn after_exposure(&mut self, s: Seat) {
        if !self.board.legacy()
            && self.board.rules.tui_jin_repair
            && !self.obligations.tui_jin.is_empty()
            && !score::push_shortfall(&self.board)
        {
            self.obligations.tui_jin.clear();
        }
        let (pi, total) = self.board.gang_counts(s);
        if (pi < 7 && total < 10)
            || (self.board.legacy() && !self.interim_paid.is_empty())
            || !self.interim_paid.insert(s)
        {
            return;
        }
        self.record(score::interim(
            &self.board,
            s,
            if pi >= 7 { "qi_pi" } else { "shi_gang" },
        ))
    }
    fn meld(&mut self, s: Seat, m: Meld) {
        self.board.melds.get_mut(&s).unwrap().push(m.clone());
        self.emit(json!({"type":"meld","seat":s,"meld":m}));
        if !self.board.legacy()
            && self.board.openings(s) == 4
            && score::rain(&self.board, s).is_none()
        {
            self.obligations.missed.remove(&s);
            self.obligations
                .rain_done
                .retain(|&(_, target)| target != s);
        }
        self.after_exposure(s)
    }
    fn finish(&mut self, winner: Option<Seat>) {
        let mut source = None;
        let mut prev = None;
        if let Some(w) = winner {
            if self.board.legacy() {
                self.obligations
                    .tui_jin
                    .retain(|&s| score::legacy_push_liability(&self.board, s));
            }
            let (t, src) = self.source().unwrap();
            source = Some(src);
            let j = self.hu(w, true).expect("已通过和牌检查");
            self.winning_shape = Some(json!({
                "tile":t, "size":j.full["size"], "hard":j.full["hard"],
                "patterns":j.full["patterns"], "replacements":j.full["replacements"],
            }));
            let entry = j.full["settlement"].clone();
            debug_assert!(entry.is_object());
            if entry["jin_ding"] == true {
                prev = Some(w)
            }
            self.record(entry);
            if src.from.is_some() {
                self.hands.get_mut(&w).unwrap().push(t)
            }
        }
        let delta = per_seat(|s| {
            let units = self
                .entries
                .iter()
                .map(|e| {
                    let q = &e["delta"][s.name()];
                    (q["num"].as_i64().unwrap() * 6 / q["den"].as_i64().unwrap()) as i32
                })
                .sum();
            score::fraction(units, 6)
        });
        let result = json!({"kind":if winner.is_some(){"hu"}else{"huang_zhuang"},"winner":winner,"source":source,
            "entries":self.entries,"delta":delta,"next_dealer":self.board.rules.next_dealer(self.board.dealer.unwrap(), winner),"previous_jin_ding":prev});
        self.phase = Phase::Ended;
        self.guo_shui.clear();
        self.actor = None;
        self.board.pending = None;
        self.obligations.rain_met.clear();
        self.drawn = None;
        self.emit(json!({"type":"ended","hands":self.hands,"outcome":result}));
        self.outcome = Some(result)
    }
    fn act(&mut self, s: Seat, a: Action) {
        use Action::*;
        if a == Hu {
            self.finish(Some(s));
            return;
        }
        self.drawn = None;
        match a {
            Discard { tile } => {
                take(self.hands.get_mut(&s).unwrap(), tile);
                self.check_push(s, tile, false);
                self.board.pending = Some(Pending { from: s, tile });
                self.check_rain(s, tile);
                self.emit(json!({"type":"discard","seat":s,"tile":tile}));
                self.phase = Phase::Claim;
                self.actor = None
            }
            DanGang { tile, replace } => {
                take(self.hands.get_mut(&s).unwrap(), tile);
                if self.board.legacy() {
                    self.check_push(s, tile, replace);
                }
                self.board.singles.get_mut(&s).unwrap().push(tile);
                if !self.board.legacy() {
                    self.check_push(s, tile, replace);
                }
                self.emit(json!({"type":"dan_gang","seat":s,"tile":tile,"replace":replace}));
                self.after_exposure(s);
                if !replace {
                    self.check_rain(s, tile)
                }
                self.draw(if replace { s } else { s.next() }, replace)
            }
            AnGang { tile } => {
                self.hands.get_mut(&s).unwrap().retain(|&x| x != tile);
                self.meld(
                    s,
                    Meld {
                        kind: Kind::AnGang,
                        tiles: vec![tile; 4],
                        from: None,
                        take: None,
                    },
                );
                self.draw(s, true)
            }
            JiaGang { tile } => {
                take(self.hands.get_mut(&s).unwrap(), tile);
                self.board.pending = Some(Pending { from: s, tile });
                self.emit(json!({"type":"jia_gang_pending","seat":s,"tile":tile}));
                self.phase = Phase::Rob;
                self.actor = None
            }
            Pass => {
                if self.sea == 4 {
                    self.finish(None)
                } else {
                    self.draw(s.next(), false)
                }
            }
            _ => unreachable!(),
        }
    }
    fn resolve(&mut self, params: &Value) -> Result<(Value, Value)> {
        use Action::*;
        let Pending { tile, from } = self.board.pending.unwrap();
        let raw: Seats<Value> = parse(&params["responses"])?;
        if raw.len() != 3 || raw.contains_key(&from) {
            return Err(invalid("须一次提交其他三家的响应"));
        }
        let timeouts: Vec<Seat> = params
            .get("timed_out")
            .map(parse)
            .transpose()?
            .unwrap_or_default();
        if timeouts.contains(&from)
            || timeouts.iter().collect::<BTreeSet<_>>().len() != timeouts.len()
        {
            return Err(invalid("超时名单错误"));
        }
        let mut rejected = json!({});
        let mut valid = vec![];
        for s in from.others() {
            let a = action(&raw[&s])?;
            if timeouts.contains(&s) && a != Pass {
                return Err(invalid("超时玩家只能过"));
            }
            if a == Pass {
                continue;
            }
            if !self.legal(s).contains(&a) {
                rejected[s.name()] = error("ILLEGAL_ACTION", "不具备响应资格");
                continue;
            }
            let rank = match a {
                Hu => 3,
                Peng | DianGang => 2,
                Chi { .. } => 1,
                _ => unreachable!(),
            };
            valid.push((rank, s, a))
        }
        // 稳定排序保留从下家起的逆时针顺序。
        valid.sort_by_key(|(r, ..)| Reverse(*r));
        let first = valid.first();
        let chosen = first
            .map(|(_, s, a)| json!({"seat":s,"action":a}))
            .unwrap_or(Value::Null);
        self.emit(json!({"type":"window_closed","chosen":chosen}));
        if let Some((_, s, Hu)) = first {
            self.finish(Some(*s));
            return Ok((chosen, rejected));
        }
        // 此时整批响应已经校验，且无人报和成功。按打出时的局面判断放弃的机会，
        // 吃碰意向落选仍算放过，只有实际吃碰或摸到牌才解除。
        if self.phase == Phase::Claim && self.board.rules.guo_shui != rules::GuoShuiMode::Off {
            for s in from.others() {
                if let Some(j) = self.hu(s, false) {
                    let limit = if j.summary["jin_ding"] == true {
                        GuoShui::Blocked
                    } else {
                        GuoShui::JinDingOnly
                    };
                    GuoShuiState::record(
                        &mut self.guo_shui,
                        self.board.rules.guo_shui,
                        s,
                        tile,
                        limit,
                    );
                }
            }
        }
        self.board.pending = None;
        self.obligations.rain_met.clear();
        if let Some((_, s, a)) = first {
            let (kind, mut tiles) = match a {
                Chi { r#use: pair } => (Kind::Chi, pair.to_vec()),
                Peng => (Kind::Peng, vec![tile; 2]),
                DianGang => (Kind::DianGang, vec![tile; 3]),
                _ => unreachable!(),
            };
            for &x in &tiles {
                take(self.hands.get_mut(s).unwrap(), x)
            }
            tiles.push(tile);
            tiles.sort();
            self.guo_shui.remove(s);
            self.meld(
                *s,
                Meld {
                    kind,
                    tiles,
                    from: Some(from),
                    take: Some(tile),
                },
            );
            self.phase = Phase::Turn;
            self.actor = Some(*s);
            if kind == Kind::DianGang {
                self.draw(*s, true)
            }
        } else if self.phase == Phase::Rob {
            let g = self
                .board
                .melds
                .get_mut(&from)
                .unwrap()
                .iter_mut()
                .find(|m| m.kind == Kind::Peng && m.tiles[0] == tile)
                .unwrap();
            g.tiles.push(tile);
            g.kind = Kind::JiaGang;
            let msg = json!({"type":"meld","seat":from,"meld":g});
            self.emit(msg);
            self.after_exposure(from);
            self.draw(from, true)
        } else {
            self.board.rivers.get_mut(&from).unwrap().push(tile);
            self.draw(from.next(), false)
        }
        Ok((chosen, rejected))
    }
    pub fn check_rev(&self, params: &Value) -> Result<()> {
        let rev = params["expect_rev"]
            .as_u64()
            .ok_or_else(|| invalid("需要 expect_rev"))?;
        if rev != self.rev {
            return Err(
                json!({"code":"STALE_REV","message":"局面已更新，请重新读取。","details":{"current_rev":self.rev}}),
            );
        }
        Ok(())
    }
    /// 牌桌和评测共用的单步驱动。响应全部取自同一个只读版本，最后只写一次。
    pub(crate) fn step_with(
        &mut self,
        mut choose: impl FnMut(&Game, Seat, Phase) -> Result<Action>,
    ) -> Result<Value> {
        let mut args = json!({"game_id":self.id,"expect_rev":self.rev});
        if let Some(s) = self.actor {
            args["seat"] = json!(s);
            args["action"] = json!(choose(self, s, self.phase)?);
            self.write("game.act", &args)
        } else if let Some(pending) = self.board.pending {
            let mut responses = Seats::new();
            for s in pending.from.others() {
                responses.insert(s, choose(self, s, self.phase)?);
            }
            args["responses"] = json!(responses);
            self.write("game.resolve", &args)
        } else {
            Err(error("ENDED", "本副已结束"))
        }
    }

    pub(crate) fn last_events(&self) -> &[Value] {
        self.steps
            .last()
            .and_then(|step| step["events"].as_array())
            .map_or(&[], Vec::as_slice)
    }
    pub fn write(&mut self, method: &str, p: &Value) -> Result<Value> {
        self.check_rev(p)?;
        let window = matches!(self.phase, Phase::Claim | Phase::Rob);
        if self.ended() || window != (method == "game.resolve") {
            return Err(error("WRONG_PHASE", "当前阶段不能执行此操作"));
        }
        let mut args = p.clone();
        let obj = args.as_object_mut().unwrap();
        obj.remove("game_id");
        obj.remove("expect_rev");
        let before = self.events.len();
        let resolved = if window {
            fields(&args, &["responses", "timed_out"])?;
            self.rev += 1;
            // resolve 在收齐并校验三个响应之前不会改变牌局。
            match self.resolve(&args) {
                Ok(r) => Some(r),
                Err(e) => {
                    self.rev -= 1;
                    return Err(e);
                }
            }
        } else {
            fields(&args, &["action", "seat"])?;
            let s: Seat = parse(&p["seat"])?;
            if self.actor != Some(s) {
                return Err(error("NOT_YOUR_TURN", "还未轮到该座位"));
            }
            let a = action(&p["action"])?;
            if !self.legal(s).contains(&a) {
                return Err(error("ILLEGAL_ACTION", "当前无法执行这个动作"));
            }
            self.rev += 1;
            self.act(s, a);
            None
        };
        self.steps.push(
            json!({"rev":self.rev,"method":method,"params":args,"events":&self.events[before..]}),
        );
        let mut result = self.summary();
        if let Some((chosen, rejected)) = resolved {
            result["chosen"] = chosen;
            result["rejected"] = rejected
        }
        debug_assert!(self.conserved());
        Ok(result)
    }
    fn conserved(&self) -> bool {
        let mut n = [0; 34];
        for t in self
            .wall
            .iter()
            .chain(self.hands.values().flatten())
            .chain(self.board.rivers.values().flatten())
            .chain(self.board.singles.values().flatten())
            .chain(self.board.melds.values().flatten().flat_map(|m| &m.tiles))
        {
            n[t.index()] += 1
        }
        n[self.map.indicator.index()] += 1;
        if let Some(x) = self.board.pending {
            n[x.tile.index()] += 1
        }
        n == [4; 34]
    }
    pub(crate) fn replay_version(&self) -> u8 {
        self.board.replay_version.unwrap_or(REPLAY_VERSION)
    }
    pub fn export(&self) -> Value {
        json!({"replay_version":self.replay_version(),"ruleset":RULESET,"viewer":"full","initial":self.initial,"steps":self.steps})
    }
    /// 训练专用。只重排从未出现在对局中的剩余墙，保留双方已消耗的头尾和历史。
    #[cfg(feature = "training")]
    pub(crate) fn shuffle_remaining(&mut self, seed: &str, stream: u64) -> Result<()> {
        let draws = self.events.iter().filter(|e| e["type"] == "draw");
        let back = draws
            .clone()
            .filter(|e| e["source"] == "replacement")
            .count();
        let start = 54 + draws.count() - back;
        let end = 136 - back;
        let mut original: Vec<Tile> = parse(&self.initial["wall"])?;
        if self.ended()
            || original.len() != 136
            || start > end
            || !self.wall.iter().eq(original[start..end].iter())
        {
            return Err(invalid("剩余墙与摸牌历史不符"));
        }
        tiles::shuffle(
            &mut tiles::stream_rng(seed, stream)?,
            &mut original[start..end],
        );
        self.wall = original[start..end].to_vec().into();
        self.initial["wall"] = json!(original);
        self.initial["kind"] = json!("wall");
        let obj = self.initial.as_object_mut().unwrap();
        obj.remove("seed");
        obj.remove("shuffle");
        Ok(())
    }
    pub(crate) fn rules(&self) -> Rules {
        self.board.rules
    }
    pub fn load(p: &Value) -> Result<Self> {
        fields(p, &["game_id", "record", "until_rev"])?;
        let r = &p["record"];
        let bad = || error("INCOMPATIBLE_REPLAY", "需要兼容的完整牌谱");
        if r["viewer"] != "full" || r["ruleset"] != RULESET {
            return Err(bad());
        }
        let initial = r["initial"].clone();
        if !initial.is_object() {
            return Err(bad());
        }
        let version: u8 = parse(&r["replay_version"]).map_err(|_| bad())?;
        // 存档必须自包含，按版本严格比对字段，不能用本机默认值补缺项。
        match version {
            1 if initial.get("rules").is_none() => (),
            2..=REPLAY_VERSION => {
                let rules: Rules = if version <= 4 {
                    Rules::from_old_fields(&initial["rules"])
                } else {
                    parse(&initial["rules"])
                }
                .map_err(|_| bad())?;
                if initial["rules"] != rules.replay_fields(version) {
                    return Err(bad());
                }
            }
            _ => return Err(bad()),
        }
        let steps = r["steps"].as_array().ok_or_else(bad)?;
        let until = if p.get("until_rev").is_some() {
            parse(&p["until_rev"])?
        } else {
            steps.len()
        };
        if until > steps.len() {
            return Err(bad());
        }
        tiles::setup(&json!({"kind":"wall","wall":initial["wall"],"dice":initial["dice"]}))?;
        match initial["kind"].as_str() {
            Some("wall") => (),
            Some("random" | "seeded") => {
                if initial["shuffle"] != tiles::SHUFFLE {
                    return Err(bad());
                }
                let (dice, wall) = tiles::seeded(string(&initial, "seed")?)?;
                if json!(wall) != initial["wall"] || json!(dice) != initial["dice"] {
                    return Err(error("REPLAY_MISMATCH", "种子与牌墙不一致"));
                }
            }
            _ => return Err(bad()),
        }
        let mut g = Self::start(string(p, "game_id")?.into(), initial, version)?;
        for (i, step) in steps.iter().take(until).enumerate() {
            let mismatch = || json!({"code":"REPLAY_MISMATCH","message":"重放结果与记录不一致","details":{"rev":i+1}});
            let method = string(step, "method")?;
            let mut args = step["params"].clone();
            if !matches!(method, "game.act" | "game.resolve")
                || step["rev"] != i + 1
                || !args.is_object()
            {
                return Err(mismatch());
            }
            args["expect_rev"] = json!(i);
            args["game_id"] = json!(g.id);
            g.write(method, &args).map_err(|_| mismatch())?;
            if step.get("events").is_some() && g.steps[i]["events"] != step["events"] {
                return Err(mismatch());
            }
        }
        Ok(g)
    }
}

pub(crate) fn can_act(
    phase: Phase,
    actor: Option<Seat>,
    pending: Option<Pending>,
    s: Seat,
) -> bool {
    match phase {
        Phase::Claim | Phase::Rob => pending.is_some_and(|p| p.from != s),
        Phase::Turn | Phase::HaiDi => actor == Some(s),
        _ => false,
    }
}

// 只计算手牌可组成的顺子。上家限制由调用者判断。
pub(crate) fn chi_choices(
    map: tiles::Mapping,
    hand: &[Tile],
    tile: Tile,
) -> impl Iterator<Item = [Tile; 2]> + '_ {
    let starts = tile.rank().saturating_sub(2).max(1)..=tile.rank().min(7);
    starts.filter_map(move |start| {
        if tile.suit() == 3 || map.special(tile) {
            return None;
        }
        let first = tile.offset(start as i8 - tile.rank() as i8);
        let mut rest = [first, first.offset(1), first.offset(2)]
            .into_iter()
            .filter(|&x| x != tile);
        let pair = [rest.next()?, rest.next()?];
        pair.iter()
            .all(|t| hand.contains(t) && !map.special(*t))
            .then_some(pair)
    })
}

// 已确认有行动权的座位。手工评估也用这份枚举检查动作，不需要构造他家暗牌。
pub(crate) fn legal_actions(
    board: &Position,
    s: Seat,
    hand: &[Tile],
    phase: Phase,
    can_replace: bool,
    can_hu: bool,
) -> Vec<Action> {
    use Action::*;
    let map = board.mapping().expect("已公开指示牌");
    let mut moves = vec![];
    let count = |t| hand.iter().filter(|&&x| x == t).count();
    if matches!(phase, Phase::Claim | Phase::Rob) {
        let Pending { tile, from } = board.pending.unwrap();
        moves.push(Pass);
        if can_hu {
            moves.push(Hu)
        }
        if phase == Phase::Claim {
            if count(tile) >= 2 {
                moves.push(Peng)
            }
            if count(tile) == 3 && can_replace {
                moves.push(DianGang)
            }
            if s == from.next() {
                moves.extend(chi_choices(map, hand, tile).map(|pair| Chi { r#use: pair }));
            }
        }
        return moves;
    }
    if can_hu {
        moves.push(Hu)
    }
    if phase == Phase::HaiDi {
        moves.push(Pass);
        return moves;
    }
    for tile in hand.iter().copied().collect::<BTreeSet<_>>() {
        if map.special(tile) {
            // 出牌时始终可打特殊牌不补。推金和下雨责任在行动后单独结算。
            moves.push(DanGang {
                tile,
                replace: false,
            });
            if can_replace {
                moves.push(DanGang {
                    tile,
                    replace: true,
                })
            }
        } else {
            moves.push(Discard { tile });
            if can_replace {
                if count(tile) == 4 {
                    moves.push(AnGang { tile })
                }
                if board
                    .groups(s)
                    .iter()
                    .any(|m| m.kind == Kind::Peng && m.tiles[0] == tile)
                {
                    moves.push(JiaGang { tile })
                }
            }
        }
    }
    moves
}
