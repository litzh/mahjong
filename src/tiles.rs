use crate::{Result, error, fields, invalid, parse, string};
use rand_chacha::ChaCha20Rng;
use rand_core::{OsRng, RngCore, SeedableRng};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const SHUFFLE: &str = "chacha20-fy-v1";
#[derive(Copy, Clone, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize, Hash)]
#[serde(try_from = "String", into = "String")]
pub struct Tile(pub(crate) u8);
pub const RED: Tile = Tile(31);

impl Tile {
    pub fn all() -> impl Iterator<Item = Tile> + Clone {
        (0..34).map(Tile)
    }
    pub fn suit(self) -> u8 {
        self.0 / 9
    }
    pub fn rank(self) -> u8 {
        self.0 % 9 + 1
    }
    pub fn is_jiang(self) -> bool {
        self.suit() < 3 && matches!(self.rank(), 2 | 5 | 8)
    }
    pub fn index(self) -> usize {
        self.0 as usize
    }
    pub fn offset(self, n: i8) -> Self {
        Self(self.suit() * 9 + (self.0 as i8 % 9 + n).rem_euclid(9) as u8)
    }
    pub fn code(self) -> String {
        format!("{}{}", self.rank(), b"wbtz"[self.suit() as usize] as char)
    }
}
impl From<Tile> for String {
    fn from(t: Tile) -> Self {
        t.code()
    }
}
impl TryFrom<String> for Tile {
    type Error = &'static str;
    fn try_from(s: String) -> std::result::Result<Self, Self::Error> {
        match s.as_bytes() {
            [n @ b'1'..=b'9', suit @ (b'w' | b'b' | b't' | b'z')]
                if *suit != b'z' || *n <= b'7' =>
            {
                let start = match suit {
                    b'w' => 0,
                    b'b' => 9,
                    b't' => 18,
                    _ => 27,
                };
                Ok(Self(start + n - b'1'))
            }
            _ => Err("牌码应为 1w–9w、1b–9b、1t–9t 或 1z–7z"),
        }
    }
}
#[derive(Clone, Copy, Serialize, Debug)]
pub struct Mapping {
    pub indicator: Tile,
    pub pi: [Tile; 3],
    pub lai: Tile,
}
impl Mapping {
    pub fn new(indicator: Tile) -> Self {
        let (prev, cur, lai) = if indicator.suit() != 3 {
            (indicator.offset(-1), indicator, indicator.offset(1))
        } else {
            let ring = [27, 28, 29, 30, 32, 33];
            let i = ring.iter().position(|&v| v == indicator.0).unwrap_or(3);
            (
                Tile(ring[(i + 5) % 6]),
                Tile(ring[i]),
                Tile(ring[(i + 1) % 6]),
            )
        };
        let mut pi = [prev, cur, RED];
        pi.sort();
        Self { indicator, pi, lai }
    }
    pub(crate) fn all_ordinary_jiang(self, mut tiles: impl Iterator<Item = Tile>) -> bool {
        tiles.all(|t| t.is_jiang() && !self.special(t))
    }
    pub fn special(self, t: Tile) -> bool {
        self.pi.contains(&t) || t == self.lai
    }
}

// 协议使用十进制字符串，避免把大整数交给 JSON 浮点类型。
fn key(s: &str) -> Result<[u8; 32]> {
    let mut key = [0u8; 32];
    if s.is_empty()
        || s.len() > 78
        || (s.starts_with('0') && s.len() > 1)
        || !s.bytes().all(|x| x.is_ascii_digit())
    {
        return Err(invalid("种子应为 256 位无符号十进制字符串"));
    }
    for d in s.bytes() {
        let mut carry = (d - b'0') as u16;
        for b in &mut key {
            let tmp = *b as u16 * 10 + carry;
            *b = tmp as u8;
            carry = tmp >> 8;
        }
        if carry != 0 {
            return Err(invalid("种子超出 256 位"));
        }
    }
    Ok(key)
}
pub(crate) fn validate_seed(seed: &str) -> Result<()> {
    key(seed).map(|_| ())
}
fn random_seed() -> Result<String> {
    let mut bytes = [0u8; 32];
    OsRng
        .try_fill_bytes(&mut bytes)
        .map_err(|_| error("RNG_FAILED", "系统随机源不可用"))?;
    let mut digits = vec![0u8];
    for b in bytes {
        let mut carry = b as u16;
        for d in &mut digits {
            let tmp = *d as u16 * 256 + carry;
            *d = (tmp % 10) as u8;
            carry = tmp / 10;
        }
        while carry > 0 {
            digits.push((carry % 10) as u8);
            carry /= 10;
        }
    }
    Ok(digits.iter().rev().map(|x| (b'0' + x) as char).collect())
}
pub(crate) fn uniform(rng: &mut ChaCha20Rng, n: usize) -> usize {
    let limit = (1u64 << 32) / n as u64 * n as u64;
    loop {
        let v = rng.next_u32() as u64;
        if v < limit {
            return v as usize % n;
        }
    }
}
pub(crate) fn choose(seed: &str, stream: u64, len: usize) -> Result<Option<usize>> {
    let mut rng = stream_rng(seed, stream)?;
    Ok((len != 0).then(|| uniform(&mut rng, len)))
}
pub(crate) fn stream_rng(seed: &str, stream: u64) -> Result<ChaCha20Rng> {
    let mut rng = ChaCha20Rng::from_seed(key(seed)?);
    rng.set_stream(stream);
    Ok(rng)
}
pub(crate) fn derive_seed(seed: &str, stream: u64) -> Result<String> {
    Ok(stream_rng(seed, stream)?.next_u64().to_string())
}
pub(crate) fn shuffle<T>(rng: &mut ChaCha20Rng, items: &mut [T]) {
    for i in (1..items.len()).rev() {
        let j = uniform(rng, i + 1);
        items.swap(i, j);
    }
}
pub fn seeded(seed: &str) -> Result<([u8; 2], Vec<Tile>)> {
    let mut rng = ChaCha20Rng::from_seed(key(seed)?);
    let dice = std::array::from_fn(|_| uniform(&mut rng, 6) as u8 + 1);
    let mut wall: Vec<_> = Tile::all().flat_map(|t| [t; 4]).collect();
    shuffle(&mut rng, &mut wall);
    Ok((dice, wall))
}
pub(crate) fn setup(s: &Value) -> Result<Value> {
    let kind = string(s, "kind")?;
    if kind == "wall" {
        fields(s, &["kind", "dice", "wall"])?;
        let dice: [u8; 2] = parse(&s["dice"])?;
        let wall: Vec<Tile> = parse(&s["wall"])?;
        if !dice.iter().all(|d| (1..=6).contains(d))
            || wall.len() != 136
            || !Tile::all().all(|t| wall.iter().filter(|&&x| x == t).count() == 4)
        {
            return Err(invalid("需要两枚有效骰子和每种牌各四张的完整牌墙"));
        }
        return Ok(s.clone());
    }
    let seed = match kind {
        "random" => {
            fields(s, &["kind"])?;
            random_seed()?
        }
        "seeded" => {
            fields(s, &["kind", "seed", "shuffle"])?;
            if s["shuffle"] != SHUFFLE {
                return Err(invalid("洗牌版本不匹配"));
            }
            string(s, "seed")?.to_owned()
        }
        _ => return Err(invalid("未知开局方式")),
    };
    let (dice, wall) = seeded(&seed)?;
    Ok(json!({"kind":kind,"seed":seed,"shuffle":SHUFFLE,"wall":wall,"dice":dice}))
}
