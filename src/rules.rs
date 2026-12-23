//! 一副牌共用一份规则。创建局面允许部分覆盖，新版牌谱始终写入完整值。
use crate::{
    model::{Origin, Seat},
    tiles::{Mapping, Tile},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QiangGangFan {
    DianPao,
    ZiMo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuoShuiMode {
    All,
    SameTile,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AllWait {
    Shape,
    FourOpen,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LegacyExemption {
    Remaining,
    IncludeDiscard,
    RemainingAllowPi,
    IncludeDiscardAllowPi,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RainTiles {
    Ordinary,
    IncludePi,
    IncludeLai,
    AllSuited,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RainDuration {
    EveryTurn,
    NextTurn,
    FirstChance,
    EveryTurnRepair,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RainAction {
    Met,
    Missed,
    NoTile,
    Unknown,
}

impl RainDuration {
    pub(crate) fn finished(self, action: RainAction) -> bool {
        self == Self::NextTurn
            || (self == Self::FirstChance && matches!(action, RainAction::Met | RainAction::Missed))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TuiJinLiability {
    AnyRetained,
    EndWithPiExempt,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterimMultiplier {
    None,
    Lai,
    LaiAndClosed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rules {
    pub dealer_continues: bool,
    pub gang_shang_hua_zi_mo: bool,
    pub hai_di_zi_mo: bool,
    pub guo_shui: GuoShuiMode,
    pub peng_peng_all_wait: AllWait,
    pub lai_allow_over_four: bool,
    #[serde(deserialize_with = "pi_fan")]
    pub pi_fan: u8,
    pub qi_pi_red: bool,
    pub qiang_gang_fan: QiangGangFan,
    pub quan_qiu_ren_da_hu: bool,
    // 只由旧版牌谱恢复。新局配置不能传入已撤销的豁免口径。
    #[serde(skip)]
    pub(crate) legacy_exemption: Option<LegacyExemption>,
    // 第五版与第六版使用相同的公开选项。恢复旧局、分支及续副时保留旧判责。
    #[serde(skip)]
    pub(crate) legacy_rain: bool,
    pub xia_yu_tiles: RainTiles,
    pub xia_yu_duration: RainDuration,
    pub tui_jin_dealer: bool,
    pub tui_jin_liability: TuiJinLiability,
    pub tui_jin_repair: bool,
    pub tui_jin_stop_hu: bool,
    pub closed_by_openings_only: bool,
    pub stack_multipliers: bool,
    pub interim_multiplier: InterimMultiplier,
}

fn pi_fan<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    match u8::deserialize(d)? {
        n @ 0..=1 => Ok(n),
        _ => Err(serde::de::Error::custom("pi_fan 只允许 0 或 1")),
    }
}

impl Default for Rules {
    fn default() -> Self {
        Self::CURRENT
    }
}
impl Rules {
    // 版本 1 的固定值。将来调整开局默认值时，只改 Default，旧谱继续使用本表。
    // 第 1 版抢杠按自摸，由原谱版本决定。
    pub(crate) const V1: Self = Self {
        dealer_continues: false,
        gang_shang_hua_zi_mo: true,
        hai_di_zi_mo: true,
        guo_shui: GuoShuiMode::All,
        peng_peng_all_wait: AllWait::Shape,
        lai_allow_over_four: true,
        pi_fan: 1,
        qi_pi_red: true,
        quan_qiu_ren_da_hu: false,
        qiang_gang_fan: QiangGangFan::DianPao,
        legacy_exemption: Some(LegacyExemption::Remaining),
        legacy_rain: true,
        xia_yu_tiles: RainTiles::Ordinary,
        xia_yu_duration: RainDuration::EveryTurn,
        tui_jin_dealer: true,
        tui_jin_liability: TuiJinLiability::AnyRetained,
        tui_jin_repair: true,
        tui_jin_stop_hu: false,
        closed_by_openings_only: false,
        stack_multipliers: true,
        interim_multiplier: InterimMultiplier::None,
    };

    // 旧版对手模型按第 4 版默认规则校准，重建训练集时固定其规则和牌墙。
    #[cfg(test)]
    pub(crate) const V4: Self = Self {
        lai_allow_over_four: false,
        ..Self::V1
    };

    const CURRENT: Self = Self {
        quan_qiu_ren_da_hu: true,
        legacy_exemption: None,
        legacy_rain: false,
        lai_allow_over_four: false,
        ..Self::V1
    };

    // 旧谱没有代牌上限和漏推处罚开关，不能套用新局默认值。
    pub(crate) fn legacy(mut self) -> Self {
        self.lai_allow_over_four = true;
        self.tui_jin_repair = true;
        self.tui_jin_stop_hu = false;
        self
    }

    pub(crate) fn next_dealer(self, dealer: Seat, winner: Option<Seat>) -> Seat {
        if self.dealer_continues && winner == Some(dealer) {
            dealer
        } else {
            dealer.next()
        }
    }

    pub(crate) fn from_old_fields(value: &crate::Value) -> crate::Result<Self> {
        let mut fields = value.clone();
        let object = fields
            .as_object_mut()
            .ok_or_else(|| crate::invalid("旧版规则应为对象"))?;
        if object.contains_key("quan_qiu_ren_da_hu") || object.contains_key("qiang_gang_fan") {
            return Err(crate::invalid("旧谱不能覆盖全求人或抢杠计番"));
        }
        let mode = object
            .remove("quan_qiu_ren_exemption")
            .map(|v| crate::parse(&v))
            .transpose()?
            .unwrap_or(LegacyExemption::Remaining);
        Ok(Self {
            quan_qiu_ren_da_hu: false,
            legacy_exemption: Some(mode),
            legacy_rain: true,
            ..crate::parse(&fields)?
        })
    }

    // 位置和旧谱导出都保留原字段，独立分析可以原样复算。
    pub(crate) fn saved(self) -> crate::Value {
        let mut fields = serde_json::json!(self);
        if let Some(mode) = self.legacy_exemption {
            fields.as_object_mut().unwrap().remove("quan_qiu_ren_da_hu");
            fields.as_object_mut().unwrap().remove("qiang_gang_fan");
            fields["quan_qiu_ren_exemption"] = serde_json::json!(mode);
        }
        fields
    }

    pub(crate) fn replay_fields(self, version: u8) -> crate::Value {
        let mut fields = self.saved();
        if version <= 3 {
            fields.as_object_mut().unwrap().remove("dealer_continues");
        }
        if version <= 2 {
            for k in ["lai_allow_over_four", "tui_jin_repair", "tui_jin_stop_hu"] {
                fields.as_object_mut().unwrap().remove(k);
            }
        }
        fields
    }

    pub(crate) fn write_position<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if self.legacy_exemption.is_some() {
            self.saved().serialize(s)
        } else {
            self.serialize(s)
        }
    }

    pub(crate) fn read_position<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let fields = serde_json::Value::Object(serde_json::Map::deserialize(d)?);
        if fields.get("quan_qiu_ren_exemption").is_some() {
            Self::from_old_fields(&fields).map_err(serde::de::Error::custom)
        } else {
            Self::deserialize(fields).map_err(serde::de::Error::custom)
        }
    }

    // serde 默认也接受按字段顺序排列的数组。协议只接受具名覆盖项。
    pub(crate) fn read_object<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let object = serde_json::Map::deserialize(d)?;
        Self::deserialize(serde_json::Value::Object(object)).map_err(serde::de::Error::custom)
    }

    pub(crate) fn adds_zi_mo(self, origin: Origin) -> bool {
        match origin {
            Origin::ZiMo => true,
            Origin::QiangGang => self.qiang_gang_fan == QiangGangFan::ZiMo,
            Origin::DianPao => false,
            Origin::GangShangHua => self.gang_shang_hua_zi_mo,
            Origin::HaiDi => self.hai_di_zi_mo,
        }
    }
    pub(crate) fn limits_all_wait(self, openings: usize) -> bool {
        match self.peng_peng_all_wait {
            AllWait::Shape => true,
            AllWait::FourOpen => openings == 4,
            AllWait::Off => false,
        }
    }
    // 结束本轮时手里仍有皮子，是否需复核本次推金责任。
    pub(crate) fn review_retained_pi(self, played_pi: bool, can_replace: bool) -> bool {
        self.tui_jin_liability != TuiJinLiability::Off
            && !(played_pi
                && (!can_replace || self.tui_jin_liability == TuiJinLiability::EndWithPiExempt))
    }
    pub(crate) fn rain_tile(self, m: Mapping, suit: u8, t: Tile) -> bool {
        t.suit() == suit
            && (!m.special(t)
                || match self.xia_yu_tiles {
                    RainTiles::Ordinary => false,
                    RainTiles::IncludePi => m.pi.contains(&t),
                    RainTiles::IncludeLai => t == m.lai,
                    RainTiles::AllSuited => true,
                })
    }
    pub(crate) fn rain_action(
        self,
        m: Mapping,
        suit: u8,
        t: Tile,
        hand: Option<&[Tile]>,
    ) -> RainAction {
        if self.rain_tile(m, suit, t) {
            return RainAction::Met;
        }
        match hand {
            None => RainAction::Unknown,
            Some(h) if h.iter().any(|&x| self.rain_tile(m, suit, x)) => RainAction::Missed,
            _ => RainAction::NoTile,
        }
    }
    // 只在点炮张符合承包条件时调用。此时各杠已处理完，手牌里已移除刚打出的牌。
    pub(crate) fn all_jiang(self, m: Mapping, hand: &[Tile], discard: Tile) -> bool {
        use LegacyExemption::*;
        let Some(mode) = self.legacy_exemption else {
            return m.all_ordinary_jiang(hand.iter().copied().chain([discard]));
        };
        let allow_pi = matches!(mode, RemainingAllowPi | IncludeDiscardAllowPi);
        let include = matches!(mode, IncludeDiscard | IncludeDiscardAllowPi);
        hand.iter()
            .copied()
            .chain(include.then_some(discard))
            .all(|t| t.is_jiang() && t != m.lai && (allow_pi || !m.pi.contains(&t)))
    }
}
