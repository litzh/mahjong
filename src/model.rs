use crate::{
    rules::{GuoShuiMode, Rules},
    tiles::{Mapping, Tile},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Copy, Clone, Debug, Serialize, Deserialize, Eq, PartialEq, Ord, PartialOrd)]
pub enum Seat {
    A,
    B,
    C,
    D,
}
pub const SEATS: [Seat; 4] = [Seat::A, Seat::B, Seat::C, Seat::D];
impl Seat {
    pub fn index(self) -> usize {
        self as usize
    }
    pub fn next(self) -> Self {
        SEATS[(self.index() + 1) % 4]
    }
    pub fn others(self) -> [Self; 3] {
        [self.next(), self.next().next(), self.next().next().next()]
    }
    pub fn name(self) -> &'static str {
        ["A", "B", "C", "D"][self.index()]
    }
}
pub type Seats<T> = BTreeMap<Seat, T>;
pub fn per_seat<T>(f: impl Fn(Seat) -> T) -> Seats<T> {
    SEATS.map(|s| (s, f(s))).into()
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Chi,
    Peng,
    DianGang,
    JiaGang,
    AnGang,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Meld {
    #[serde(rename = "type")]
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tiles: Vec<Tile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<Seat>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub take: Option<Tile>,
}
impl Meld {
    pub fn open(&self) -> bool {
        self.kind != Kind::AnGang
    }
    pub fn len_real(&self) -> usize {
        if matches!(self.kind, Kind::Chi | Kind::Peng) {
            3
        } else {
            4
        }
    }
    pub fn visible(&self, own: bool) -> Self {
        let mut m = self.clone();
        if !own && !m.open() {
            m.tiles.clear()
        }
        m
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    ZiMo,
    DianPao,
    QiangGang,
    GangShangHua,
    HaiDi,
}
/// 仅限制普通点炮。未过水时不在本人局面中输出此字段。
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GuoShui {
    JinDingOnly,
    Blocked,
}
/// 全牌过水沿用原有字符串，同牌过水分别记录每个牌面的限制。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum GuoShuiState {
    All(GuoShui),
    Tiles(BTreeMap<Tile, GuoShui>),
}
impl GuoShuiState {
    pub fn at(&self, tile: Tile) -> Option<GuoShui> {
        match self {
            Self::All(limit) => Some(*limit),
            Self::Tiles(tiles) => tiles.get(&tile).copied(),
        }
    }
    pub(crate) fn record(
        states: &mut Seats<Self>,
        mode: GuoShuiMode,
        seat: Seat,
        tile: Tile,
        limit: GuoShui,
    ) {
        match mode {
            GuoShuiMode::Off => (),
            GuoShuiMode::All => {
                states.insert(seat, Self::All(limit));
            }
            GuoShuiMode::SameTile => {
                if let Self::Tiles(tiles) = states
                    .entry(seat)
                    .or_insert_with(|| Self::Tiles(BTreeMap::new()))
                {
                    tiles.insert(tile, limit);
                }
            }
        }
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    #[serde(rename = "type")]
    pub kind: Origin,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<Seat>,
}
impl Source {
    pub(crate) fn current(
        phase: Phase,
        drawn: Option<Drawn>,
        pending: Option<Pending>,
    ) -> Option<(Tile, Self)> {
        if let Some(d) = drawn {
            return Some((
                d.tile,
                Source {
                    kind: d.source.origin(),
                    from: None,
                },
            ));
        }
        pending.map(|v| {
            (
                v.tile,
                Source {
                    kind: if phase == Phase::Rob {
                        Origin::QiangGang
                    } else {
                        Origin::DianPao
                    },
                    from: Some(v.from),
                },
            )
        })
    }

    pub fn valid(self, seat: Seat) -> bool {
        self.from != Some(seat)
            && self.from.is_some() == matches!(self.kind, Origin::DianPao | Origin::QiangGang)
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Turn,
    Claim,
    Rob,
    HaiDi,
    Ended,
    Waiting,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pending {
    pub from: Seat,
    pub tile: Tile,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrawKind {
    Normal,
    Replacement,
    HaiDi,
}
impl DrawKind {
    pub fn origin(self) -> Origin {
        match self {
            Self::Normal => Origin::ZiMo,
            Self::Replacement => Origin::GangShangHua,
            Self::HaiDi => Origin::HaiDi,
        }
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Drawn {
    pub tile: Tile,
    pub source: DrawKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Discard { tile: Tile },
    DanGang { tile: Tile, replace: bool },
    AnGang { tile: Tile },
    JiaGang { tile: Tile },
    Chi { r#use: [Tile; 2] },
    Peng,
    DianGang,
    Hu,
    Pass,
}

impl Action {
    pub(crate) fn requires_replacement(&self) -> bool {
        matches!(
            self,
            Self::DanGang { replace: true, .. }
                | Self::AnGang { .. }
                | Self::JiaGang { .. }
                | Self::DianGang
        )
    }
}

// 缺席位与显式 [] 分开存储。全知手牌和牌墙不属于 Position。
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Position {
    pub ruleset: String,
    // 旧谱的局面交给独立分析时仍须按原版计番。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replay_version: Option<u8>,
    #[serde(
        default,
        deserialize_with = "Rules::read_position",
        serialize_with = "Rules::write_position"
    )]
    pub rules: Rules,
    pub viewer: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dealer: Option<Seat>,
    #[serde(
        default,
        deserialize_with = "previous",
        skip_serializing_if = "Option::is_none"
    )]
    pub previous_jin_ding: Option<Option<Seat>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<Phase>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actor: Option<Seat>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub indicator: Option<Tile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pi: Option<Vec<Tile>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lai: Option<Tile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wall_left: Option<usize>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub hand_sizes: Seats<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hand: Option<Vec<Tile>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guo_shui: Option<GuoShuiState>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub xia_yu_done: Vec<Seat>,
    // 本人的漏推事实。即使允许补救承包，停和仍可独立生效。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tui_jin_missed: bool,
    // 只记录本人尚未解除的责任。模拟续局不需要读取其他玩家的真实历史。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tui_jin_pending: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub xia_yu_missed: Vec<Seat>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drawn: Option<Drawn>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub melds: Seats<Vec<Meld>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub singles: Seats<Vec<Tile>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rivers: Seats<Vec<Tile>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending: Option<Pending>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub opened: Seats<bool>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub open_meld_count: Seats<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub partial: Vec<String>,
}
fn previous<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Option<Seat>>, D::Error> {
    Option::<Seat>::deserialize(d).map(Some)
}
impl Position {
    pub(crate) fn legacy(&self) -> bool {
        matches!(self.replay_version, Some(1 | 2))
    }
    pub fn seat(&self) -> Option<Seat> {
        SEATS.into_iter().find(|s| s.name() == self.viewer)
    }
    pub fn mapping(&self) -> Option<Mapping> {
        self.indicator.map(Mapping::new)
    }
    pub fn groups(&self, s: Seat) -> &[Meld] {
        self.melds.get(&s).map_or(&[], Vec::as_slice)
    }
    pub fn single(&self, s: Seat) -> &[Tile] {
        self.singles.get(&s).map_or(&[], Vec::as_slice)
    }
    pub fn complete(&self, k: &str, s: Seat) -> bool {
        let exists = match k {
            "melds" => self.melds.contains_key(&s),
            "singles" => self.singles.contains_key(&s),
            "rivers" => self.rivers.contains_key(&s),
            _ => false,
        };
        exists && !self.partial.contains(&format!("{k}.{s:?}"))
    }
    pub(crate) fn gang_counts(&self, s: Seat) -> (usize, usize) {
        let map = self.mapping().expect("已公开指示牌");
        let singles = self.single(s);
        let pi = singles
            .iter()
            .filter(|&&t| map.pi.contains(&t) && (t != crate::tiles::RED || self.rules.qi_pi_red))
            .count();
        // 红中即使不计七皮，仍只在十杠中计一个杠。
        let mut total = singles.len() + singles.iter().filter(|&&t| t == map.lai).count();
        for m in self.groups(s) {
            total += match m.kind {
                Kind::AnGang => 2,
                Kind::JiaGang | Kind::DianGang => 1,
                _ => 0,
            }
        }
        (pi, total)
    }
    // 已成牌时四组明开必定为单钓。暗杠占面子，不计开口。
    pub(crate) fn quan_qiu_ren(&self, winner: Seat, origin: Origin) -> bool {
        if self.rules.legacy_exemption.is_some() {
            return origin == Origin::DianPao && self.groups(winner).len() == 4;
        }
        (origin == Origin::DianPao
            || (origin == Origin::QiangGang && !self.rules.adds_zi_mo(origin)))
            && self.openings(winner) == 4
    }

    pub(crate) fn check_quan_qiu_ren_liability(
        &self,
        winner: Seat,
        origin: Origin,
        discard: Tile,
    ) -> bool {
        (self.rules.legacy_exemption.is_some() || discard.is_jiang())
            && self.quan_qiu_ren(winner, origin)
    }

    pub fn openings(&self, s: Seat) -> usize {
        self.groups(s).iter().filter(|m| m.open()).count()
    }
}
