//! 从本座位可见的局面重建认知。纯函数，不读取事件、版本号、真实牌墙或随机流。
use super::DecisionInput;
use crate::{Result, invalid, model::*, shanten::Counts, tiles::Tile, validation};
use serde::{Deserialize, Deserializer, Serialize, de::Error};
use serde_json::{Map, Value};
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscardCount {
    None,
    Recent,
    Approximate,
    #[default]
    Exact,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum Wall {
    Exact {},
    Bucket { size: u8 },
    Stage {},
    Unknown {},
}
impl Default for Wall {
    fn default() -> Self {
        Self::Exact {}
    }
}

/// 张数都按每家单独计算。None 为无限，Some(0) 为完全遗忘。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Perception {
    pub discard_owner_memory: Option<u8>,
    pub discard_order_memory: Option<u8>,
    pub discard_count: DiscardCount,
    pub meld_source_memory: Option<u8>,
    pub wall: Wall,
}

impl Perception {
    pub(super) fn remembers_opening(self) -> bool {
        self.discard_count == DiscardCount::Exact
            && self.discard_owner_memory.is_none()
            && self.discard_order_memory.is_none()
    }

    const fn preset(history: u8, sources: u8, count: DiscardCount, wall: Wall) -> Self {
        Self {
            discard_owner_memory: Some(history),
            discard_order_memory: Some(history),
            discard_count: count,
            meld_source_memory: Some(sources),
            wall,
        }
    }

    pub const FULL: Self = Self {
        discard_owner_memory: None,
        discard_order_memory: None,
        discard_count: DiscardCount::Exact,
        meld_source_memory: None,
        wall: Wall::Exact {},
    };

    pub const PRESETS: [Self; 5] = [
        Self::preset(0, 0, DiscardCount::None, Wall::Unknown {}),
        Self::preset(1, 1, DiscardCount::Recent, Wall::Stage {}),
        Self::preset(3, 2, DiscardCount::Approximate, Wall::Bucket { size: 10 }),
        Self::preset(6, 4, DiscardCount::Exact, Wall::Bucket { size: 5 }),
        Self::FULL,
    ];

    pub(super) fn is_full(&self) -> bool {
        *self == Self::FULL
    }

    fn validate(self) -> std::result::Result<(), &'static str> {
        if let Wall::Bucket { size } = self.wall
            && !(2..=82).contains(&size)
        {
            return Err("牌墙分档宽度应为 2 至 82 张");
        }
        Ok(())
    }
}

// 支持预设简写或独立维度配置。输出和存档只保留展开后的参数。
pub(super) fn read<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Perception, D::Error> {
    let obj = Map::deserialize(d)?;
    if let Some(level) = obj.get("level") {
        if obj.len() != 1 {
            return Err(D::Error::custom("感知等级和自定义参数不能混用"));
        }
        return level
            .as_u64()
            .filter(|&v| v <= 4)
            .map(|v| Perception::PRESETS[v as usize])
            .ok_or_else(|| D::Error::custom("感知等级应为 0 至 4"));
    }
    let config = Perception::deserialize(Value::Object(obj)).map_err(D::Error::custom)?;
    config.validate().map_err(D::Error::custom)?;
    Ok(config)
}

#[derive(Debug, Serialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum WallView {
    Exact { left: usize },
    Bucket { min: usize, max: usize },
    Stage { stage: &'static str },
    Unknown,
}
impl Wall {
    fn view(self, left: Option<usize>) -> WallView {
        let Some(left) = left else {
            return WallView::Unknown;
        };
        match self {
            Self::Unknown {} => WallView::Unknown,
            Self::Exact {} => WallView::Exact { left },
            Self::Bucket { size } => {
                let width = usize::from(size);
                let min = left / width * width;
                WallView::Bucket {
                    min,
                    max: (min + width - 1).min(82),
                }
            }
            Self::Stage {} => WallView::Stage {
                stage: match left {
                    0..=13 => "last",
                    14..=34 => "late",
                    35..=58 => "middle",
                    _ => "early",
                },
            },
        }
    }
}

#[derive(Debug, Serialize)]
pub struct River {
    /// 仅知归属。按牌码排序，避免残留原顺序。
    pub unordered: Vec<Tile>,
    /// 最近仍记得先后次序的牌，按从早到晚排列。
    pub recent: Vec<Tile>,
}

#[derive(Debug, Serialize)]
pub struct Memory {
    pub rivers: Seats<River>,
    pub anonymous: Vec<Tile>,
    pub meld_sources: Seats<Vec<Option<Seat>>>,
    pub wall: WallView,
}

fn keep_last(len: usize, n: Option<u8>) -> usize {
    n.map_or(0, |k| len.saturating_sub(usize::from(k)))
}

impl Perception {
    fn filter(self, p: &mut Position) -> Memory {
        let wall = self.wall.view(p.wall_left);
        if !matches!(self.wall, Wall::Exact {}) {
            p.wall_left = None;
            p.hand_sizes.clear();
        }
        let mut anonymous = Vec::new();
        let mut approximate = [false; 34];
        let mut rivers = Seats::new();
        // 牌河仅含无人认领的舍牌。待决牌与吃碰杠已经各自计数。
        for (&s, tiles) in &mut p.rivers {
            let noticed = match self.discard_count {
                DiscardCount::None => tiles.len(),
                DiscardCount::Recent => tiles.len().saturating_sub(1),
                DiscardCount::Approximate => {
                    let split = tiles.len().saturating_sub(3);
                    for t in &tiles[..split] {
                        approximate[t.index()] = true;
                    }
                    split
                }
                DiscardCount::Exact => 0,
            };
            let attributed = noticed.max(keep_last(tiles.len(), self.discard_owner_memory));
            let ordered = attributed.max(keep_last(tiles.len(), self.discard_order_memory));
            anonymous.extend_from_slice(&tiles[noticed..attributed]);
            let mut unordered = tiles[attributed..ordered].to_vec();
            unordered.sort_unstable();
            rivers.insert(
                s,
                River {
                    unordered,
                    recent: tiles[ordered..].to_vec(),
                },
            );
            // 清除原始序列，保留键以区分手工录入时缺少的牌河。计数统一走 Observation。
            tiles.clear();
        }
        anonymous.extend(Tile::all().filter(|t| approximate[t.index()]));
        anonymous.sort_unstable();

        let mut meld_sources = Seats::new();
        for (&s, groups) in &mut p.melds {
            let mut open: Vec<_> = groups.iter_mut().filter(|m| m.open()).collect();
            let forgotten = keep_last(open.len(), self.meld_source_memory);
            for m in &mut open[..forgotten] {
                m.from = None;
            }
            meld_sources.insert(s, open.iter().map(|m| m.from).collect());
        }
        Memory {
            rivers,
            anonymous,
            meld_sources,
            wall,
        }
    }
}

/// 策略唯一的输入。只有完整感知可以借用原视角，其余使用过滤后的副本。
pub(super) struct Observation<'a> {
    pub seat: Seat,
    pub position: Cow<'a, Position>,
    pub legal_actions: &'a [Action],
    // 是否仍可补牌是展开吃碰后合法操作、判断推金豁免所需的规则边界。
    // None 表示独立录入的局面缺少依据，不能由此推断余 13 张。
    pub can_replace: Option<bool>,
    pub memory: Option<Memory>,
}

impl<'a> Observation<'a> {
    pub fn new(input: &DecisionInput<'a>, config: Perception) -> Result<Self> {
        config.validate().map_err(invalid)?;
        let mut position = Cow::Borrowed(input.position);
        let memory = (!config.is_full()).then(|| config.filter(position.to_mut()));
        Ok(Self {
            seat: input.seat,
            position,
            legal_actions: input.legal_actions,
            can_replace: input.position.wall_left.map(|n| n > 13),
            memory,
        })
    }

    pub fn late(&self) -> bool {
        match self.memory.as_ref().map(|m| &m.wall) {
            Some(WallView::Bucket { max, .. }) => *max <= 34,
            Some(WallView::Stage { stage }) => matches!(*stage, "late" | "last"),
            Some(WallView::Unknown) => false,
            _ => self.position.wall_left.is_some_and(|n| n <= 34),
        }
    }

    // 是否记得该家打过、是否在最近两张中。无归属的牌不能推断为某家的安全牌。
    pub fn discarded(&self, s: Seat, t: Tile) -> (bool, bool) {
        let (unordered, ordered): (&[Tile], &[Tile]) = match &self.memory {
            Some(m) => m
                .rivers
                .get(&s)
                .map_or((&[], &[]), |r| (&r.unordered, &r.recent)),
            None => (&[], self.position.rivers.get(&s).map_or(&[], Vec::as_slice)),
        };
        (
            unordered.contains(&t) || ordered.contains(&t),
            ordered.iter().rev().take(2).any(|&x| x == t),
        )
    }

    pub fn counts(&self) -> Result<Counts> {
        let mut counts = validation::counts(&self.position)?;
        if let Some(m) = &self.memory {
            let attributed = m
                .rivers
                .values()
                .flat_map(|r| r.unordered.iter().chain(&r.recent));
            for tile in attributed.chain(&m.anonymous) {
                let n = &mut counts[tile.index()];
                if *n >= 4 {
                    return Err(invalid("已知同种牌超过四张"));
                }
                *n += 1;
            }
        }
        Ok(counts)
    }
}
