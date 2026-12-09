//! Schematic contents and placement transforms.
//!
//! A [`Structure`] keeps the file bytes and decodes block indices on demand. Positions use
//! Bedrock's `.mcstructure` order: index `(x * size_y + y) * size_z + z`.

use super::nbt::{self, Order, Source, Tag};
use serde_json::{Map, Value, json};

/// Cells in one schematic, bounded by the client's block-grid allowance and guest memory.
pub const MAX_VOLUME: usize = 512 * 1024;
/// Largest side the client's block grid accepts.
pub const MAX_SIDE: i32 = 384;
/// Palette index of a structure-void cell, which leaves the world as it is.
pub const VOID: u16 = u16::MAX;

/// One palette entry: identifier plus state JSON in the client's canonical form,
/// `{"name":{"type":"int","value":3}}` with sorted keys.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Block {
    pub name: String,
    pub states: String,
}

impl Block {
    /// Air and structure air place nothing, so they never show or count as needed.
    pub fn is_air(&self) -> bool {
        matches!(
            self.name.as_str(),
            "minecraft:air" | "minecraft:structure_void" | "minecraft:cave_air" | "minecraft:void_air"
        )
    }
}

pub struct Structure {
    bytes: Vec<u8>,
    order: Order,
    cells: Cells,
    pub size: (i32, i32, i32),
    pub palette: Vec<Block>,
    /// Java palette entries still to convert, in region palette order.
    raw: Vec<(String, Vec<(String, String)>)>,
    /// Raw entry index to structure palette index, for the entries converted so far.
    remap: Vec<u16>,
    lookup: std::collections::HashMap<Block, u16>,
}

/// Where the block indices live in `bytes`.
enum Cells {
    /// `.mcstructure`: one integer per cell, in this structure's own order.
    Indices(Tag),
    /// `.litematic`: bit-packed regions inside the overall bounds; later regions win.
    Regions(Vec<Region>),
}

/// One Litematica region, already placed inside the overall bounds.
struct Region {
    min: (i32, i32, i32),
    size: (i32, i32, i32),
    bits: u32,
    states: Tag,
    /// Region palette index to raw entry index, then to structure palette index once
    /// conversion finishes.
    palette: Vec<u16>,
}

impl Structure {
    /// Converts one more Java palette entry; true once every entry is converted and the
    /// regions point at the finished palette. Always true for `.mcstructure` files.
    pub fn convert_step(&mut self) -> Result<bool, String> {
        if let Some((name, properties)) = self.raw.get(self.remap.len()) {
            let block = super::convert::java_to_bedrock(name, properties);
            let index = match self.lookup.get(&block) {
                Some(&index) => index,
                None => {
                    let index = u16::try_from(self.palette.len())
                        .ok()
                        .filter(|i| *i < VOID)
                        .ok_or("調色盤太大")?;
                    self.lookup.insert(block.clone(), index);
                    self.palette.push(block);
                    index
                }
            };
            self.remap.push(index);
            return Ok(false);
        }
        if !self.raw.is_empty() {
            if let Cells::Regions(regions) = &mut self.cells {
                for region in regions {
                    for entry in &mut region.palette {
                        *entry = self.remap[usize::from(*entry)];
                    }
                }
            }
            self.raw = Vec::new();
            self.remap = Vec::new();
            self.lookup = std::collections::HashMap::new();
        }
        Ok(true)
    }

    pub fn volume(&self) -> usize {
        let (x, y, z) = self.size;
        (x * y * z) as usize
    }

    /// Palette index of source cell `index`, or [`VOID`].
    pub fn cell(&self, index: usize) -> u16 {
        let source = Source {
            bytes: &self.bytes,
            order: self.order,
        };
        match &self.cells {
            Cells::Indices(indices) => match source.int(indices, index) {
                Some(value) if (0..self.palette.len() as i32).contains(&value) => value as u16,
                _ => VOID,
            },
            Cells::Regions(regions) => {
                let (sy, sz) = (self.size.1, self.size.2);
                let i = index as i32;
                let (x, y, z) = (i / (sy * sz), (i / sz) % sy, i % sz);
                regions
                    .iter()
                    .rev()
                    .find_map(|region| region_cell(&source, region, (x, y, z)))
                    .unwrap_or(VOID)
            }
        }
    }
}

/// The structure palette index a region holds at an overall position, if it covers it.
fn region_cell(source: &Source, region: &Region, (x, y, z): (i32, i32, i32)) -> Option<u16> {
    let (lx, ly, lz) = (x - region.min.0, y - region.min.1, z - region.min.2);
    let (sx, sy, sz) = region.size;
    if !(0..sx).contains(&lx) || !(0..sy).contains(&ly) || !(0..sz).contains(&lz) {
        return None;
    }
    // Litematica order: y, then z, then x fastest; entries may straddle two longs.
    let index = ((ly * sz + lz) * sx + lx) as u64;
    let bits = u64::from(region.bits);
    let start = index * bits;
    let word = (start / 64) as usize;
    let offset = start % 64;
    let low = source.long(&region.states, word)? as u64 >> offset;
    let value = if offset + bits > 64 {
        let high = source.long(&region.states, word + 1)? as u64;
        low | (high << (64 - offset))
    } else {
        low
    };
    let entry = (value & ((1 << bits) - 1)) as usize;
    Some(region.palette.get(entry).copied().unwrap_or(VOID))
}

/// Parses a Java `.litematic` file (gzip, big-endian NBT), converting blocks to Bedrock.
#[cfg(test)]
pub fn parse_litematic(compressed: &[u8]) -> Result<Structure, String> {
    let mut structure = parse_litematic_nbt(gunzip(compressed)?)?;
    while !structure.convert_step()? {}
    Ok(structure)
}

/// Parses the inflated NBT of a `.litematic` file, converting blocks to Bedrock.
pub fn parse_litematic_nbt(bytes: Vec<u8>) -> Result<Structure, String> {
    let root = nbt::parse(&bytes, Order::Big)?;
    let Some(Tag::Compound(regions)) = root.get("Regions") else {
        return Err("缺少 Regions".into());
    };
    let vector = |tag: Option<&Tag>| -> Result<(i32, i32, i32), String> {
        let tag = tag.ok_or("缺少座標")?;
        let axis = |name| tag.get(name).and_then(Tag::as_i64).map(|v| v as i32);
        Ok((axis("x").ok_or("座標錯誤")?, axis("y").ok_or("座標錯誤")?, axis("z").ok_or("座標錯誤")?))
    };
    let mut raw = Vec::new();
    let mut placed = Vec::new();
    for (_, region) in regions {
        let position = vector(region.get("Position"))?;
        let size = vector(region.get("Size"))?;
        // A negative size extends the region backwards from its position.
        let corner = |p: i32, s: i32| if s < 0 { p + s + 1 } else { p };
        let min = (corner(position.0, size.0), corner(position.1, size.1), corner(position.2, size.2));
        let size = (size.0.abs(), size.1.abs(), size.2.abs());
        if size.0 == 0 || size.1 == 0 || size.2 == 0 {
            continue;
        }
        let entries = region
            .get("BlockStatePalette")
            .and_then(Tag::as_list)
            .ok_or("缺少 BlockStatePalette")?;
        let mut map = Vec::with_capacity(entries.len());
        for entry in entries {
            let name = entry.get("Name").and_then(Tag::as_str).ok_or("方塊缺少名稱")?;
            let properties: Vec<(String, String)> = match entry.get("Properties") {
                Some(Tag::Compound(items)) => items
                    .iter()
                    .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                    .collect(),
                _ => Vec::new(),
            };
            // Converting is the costly part; `convert_step` does it a block at a time.
            if raw.len() >= VOID as usize {
                return Err("調色盤太大".into());
            }
            map.push(raw.len() as u16);
            raw.push((name.to_owned(), properties));
        }
        let bits = (usize::BITS - entries.len().saturating_sub(1).leading_zeros()).max(2);
        let states = region.get("BlockStates").cloned().ok_or("缺少 BlockStates")?;
        let cells = (size.0 as u64) * (size.1 as u64) * (size.2 as u64);
        if (nbt::len(&states) as u64) * 64 < cells * u64::from(bits) {
            return Err("BlockStates 長度不足".into());
        }
        placed.push(Region {
            min,
            size,
            bits,
            states,
            palette: map,
        });
    }
    if placed.is_empty() {
        return Err("沒有任何區域".into());
    }
    let low = |f: fn(&Region) -> i32| placed.iter().map(f).min().unwrap_or(0);
    let high = |f: fn(&Region) -> i32| placed.iter().map(f).max().unwrap_or(0);
    let origin = (low(|r| r.min.0), low(|r| r.min.1), low(|r| r.min.2));
    let end = (
        high(|r| r.min.0 + r.size.0),
        high(|r| r.min.1 + r.size.1),
        high(|r| r.min.2 + r.size.2),
    );
    let size = (end.0 - origin.0, end.1 - origin.1, end.2 - origin.2);
    check_size(size)?;
    for region in &mut placed {
        region.min = (region.min.0 - origin.0, region.min.1 - origin.1, region.min.2 - origin.2);
    }
    Ok(Structure {
        bytes,
        order: Order::Big,
        cells: Cells::Regions(placed),
        size,
        palette: Vec::new(),
        raw,
        remap: Vec::new(),
        lookup: std::collections::HashMap::new(),
    })
}

/// Largest decompressed file accepted, so a hostile archive cannot exhaust guest memory.
const MAX_INFLATED: usize = 8 * 1024 * 1024;

/// Strips a gzip header and inflates the deflate stream in one go.
#[cfg(test)]
fn gunzip(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut inflater = Inflater::new(data)?;
    loop {
        if let Some(done) = inflater.step(data) {
            return done;
        }
    }
}

/// Byte range of the deflate stream inside a gzip file.
fn gzip_body(data: &[u8]) -> Result<std::ops::Range<usize>, String> {
    if data.len() < 18 || data[0] != 0x1f || data[1] != 0x8b || data[2] != 8 {
        return Err("不是 gzip 檔案".into());
    }
    let flags = data[3];
    let mut at = 10;
    if flags & 4 != 0 {
        let extra = data.get(at..at + 2).ok_or("gzip 標頭錯誤")?;
        at += 2 + usize::from(u16::from_le_bytes([extra[0], extra[1]]));
    }
    for flag in [8, 16] {
        if flags & flag != 0 {
            at += data.get(at..).ok_or("gzip 標頭錯誤")?.iter().position(|b| *b == 0).ok_or("gzip 標頭錯誤")? + 1;
        }
    }
    if flags & 2 != 0 {
        at += 2;
    }
    let end = data.len() - 8;
    if at > end {
        return Err("gzip 標頭錯誤".into());
    }
    Ok(at..end)
}

/// A gzip stream inflated a slice at a time, so a large file spreads over many frames.
pub struct Inflater {
    state: Box<miniz_oxide::inflate::stream::InflateState>,
    body: std::ops::Range<usize>,
    out: Vec<u8>,
}

impl Inflater {
    /// Output bytes produced per step.
    const STEP: usize = 8 * 1024;

    pub fn new(data: &[u8]) -> Result<Self, String> {
        Ok(Self {
            state: miniz_oxide::inflate::stream::InflateState::new_boxed(miniz_oxide::DataFormat::Raw),
            body: gzip_body(data)?,
            out: Vec::new(),
        })
    }

    /// Inflates up to [`Self::STEP`] more bytes of `data` (the same file as [`Self::new`]);
    /// the whole output once the stream ends.
    pub fn step(&mut self, data: &[u8]) -> Option<Result<Vec<u8>, String>> {
        use miniz_oxide::{MZFlush, MZStatus};
        let input = data.get(self.body.clone()).unwrap_or_default();
        let at = self.out.len();
        if at + Self::STEP > MAX_INFLATED {
            return Some(Err("解壓後檔案太大".into()));
        }
        self.out.resize(at + Self::STEP, 0);
        let result = miniz_oxide::inflate::stream::inflate(
            &mut self.state,
            input,
            &mut self.out[at..],
            MZFlush::None,
        );
        self.body.start += result.bytes_consumed;
        self.out.truncate(at + result.bytes_written);
        match result.status {
            Ok(MZStatus::StreamEnd) => Some(Ok(std::mem::take(&mut self.out))),
            Ok(_) if result.bytes_consumed == 0 && result.bytes_written == 0 => {
                Some(Err("壓縮資料不完整".into()))
            }
            Ok(_) => None,
            Err(_) => Some(Err("解壓縮失敗".into())),
        }
    }
}

fn check_size((x, y, z): (i32, i32, i32)) -> Result<(), String> {
    for side in [x, y, z] {
        if !(1..=MAX_SIDE).contains(&side) {
            return Err(format!("尺寸 {side} 超出 1..{MAX_SIDE}"));
        }
    }
    let volume = (x * y * z) as usize;
    if volume > MAX_VOLUME {
        return Err(format!("體積 {volume} 超過上限 {MAX_VOLUME}"));
    }
    Ok(())
}

/// Parses a Bedrock `.mcstructure` file; block indices stay undecoded.
pub fn parse_mcstructure(bytes: Vec<u8>) -> Result<Structure, String> {
    let root = nbt::parse(&bytes, Order::Little)?;
    let size = root.get("size").and_then(Tag::as_list).ok_or("缺少 size")?;
    let side = |i: usize| -> Result<i32, String> {
        let value = size.get(i).and_then(Tag::as_i64).ok_or("size 格式錯誤")?;
        if (1..=i64::from(MAX_SIDE)).contains(&value) {
            Ok(value as i32)
        } else {
            Err(format!("尺寸 {value} 超出 1..{MAX_SIDE}"))
        }
    };
    let size = (side(0)?, side(1)?, side(2)?);
    let volume = (size.0 * size.1 * size.2) as usize;
    if volume > MAX_VOLUME {
        return Err(format!("體積 {volume} 超過上限 {MAX_VOLUME}"));
    }
    let structure = root.get("structure").ok_or("缺少 structure")?;
    let layers = structure
        .get("block_indices")
        .and_then(Tag::as_list)
        .ok_or("缺少 block_indices")?;
    let indices = layers.first().cloned().ok_or("block_indices 是空的")?;
    if nbt::len(&indices) != volume {
        return Err("block_indices 長度與尺寸不符".into());
    }
    let palette = structure
        .get("palette")
        .and_then(|p| p.get("default"))
        .and_then(|d| d.get("block_palette"))
        .and_then(Tag::as_list)
        .ok_or("缺少 block_palette")?;
    if palette.len() >= VOID as usize {
        return Err("調色盤太大".into());
    }
    let palette = palette
        .iter()
        .map(|entry| {
            let name = entry.get("name").and_then(Tag::as_str).ok_or("方塊缺少名稱")?;
            Ok(Block {
                name: name.to_owned(),
                states: states_json(entry.get("states")),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Structure {
        bytes,
        order: Order::Little,
        cells: Cells::Indices(indices),
        size,
        palette,
        raw: Vec::new(),
        remap: Vec::new(),
        lookup: std::collections::HashMap::new(),
    })
}

/// Canonical state JSON from an NBT `states` compound; unsupported value types are dropped.
fn states_json(states: Option<&Tag>) -> String {
    let mut map = Map::new();
    if let Some(Tag::Compound(entries)) = states {
        for (key, value) in entries {
            let typed = match value {
                Tag::Byte(v) => json!({"type": "byte", "value": v}),
                Tag::Int(v) => json!({"type": "int", "value": v}),
                Tag::String(v) => json!({"type": "string", "value": v}),
                _ => continue,
            };
            map.insert(key.clone(), typed);
        }
    }
    Value::Object(map).to_string()
}

/// State values as text by key, so descriptions compare by content.
pub type States = std::collections::BTreeMap<String, String>;

/// Flattens a state object. Accepts both `{"k":{"type":..,"value":v}}` and bare `{"k":v}`.
pub fn normalize_states(states: &str) -> States {
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(states) else {
        return States::new();
    };
    map.into_iter()
        .map(|(key, value)| {
            let value = value.get("value").cloned().unwrap_or(value);
            let text = match value {
                Value::Bool(b) => u8::from(b).to_string(),
                Value::String(s) => s,
                other => other.to_string(),
            };
            (key, text)
        })
        .collect()
}

/// Whether a placed block agrees with what a schematic asks for: every expected key the block
/// has matches. Keys the block lacks are skipped, as the client skips them when drawing.
pub fn agrees(expected: &States, actual: &States) -> bool {
    expected
        .iter()
        .all(|(key, value)| actual.get(key).is_none_or(|have| have == value))
}

/// Rotation (quarter turns clockwise seen from above) and an X mirror applied first.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Transform {
    pub turns: u8,
    pub mirror: bool,
}

impl Transform {
    /// Placed size for a source size.
    pub fn size(self, (x, y, z): (i32, i32, i32)) -> (i32, i32, i32) {
        if self.turns % 2 == 1 { (z, y, x) } else { (x, y, z) }
    }

    /// Placed position of a source position.
    pub fn apply(self, size: (i32, i32, i32), (mut x, y, mut z): (i32, i32, i32)) -> (i32, i32, i32) {
        let (mut sx, mut sz) = (size.0, size.2);
        if self.mirror {
            x = sx - 1 - x;
        }
        for _ in 0..self.turns % 4 {
            // A clockwise quarter turn with +X east and +Z south.
            (x, z) = (sz - 1 - z, x);
            (sx, sz) = (sz, sx);
        }
        (x, y, z)
    }

    /// The same block, facing where the transform turns it.
    pub fn block(self, block: &Block) -> Block {
        if self.turns % 4 == 0 && !self.mirror {
            return block.clone();
        }
        let Ok(Value::Object(mut map)) = serde_json::from_str::<Value>(&block.states) else {
            return block.clone();
        };
        for (key, entry) in map.iter_mut() {
            let Some(value) = entry.get_mut("value") else {
                continue;
            };
            turn_state(key, value, self);
        }
        Block {
            name: block.name.clone(),
            states: Value::Object(map).to_string(),
        }
    }
}

/// Horizontal directions in clockwise order.
const COMPASS: [&str; 4] = ["north", "east", "south", "west"];

/// Turns one state value. Unknown keys are left alone: their blocks keep the file's facing.
fn turn_state(key: &str, value: &mut Value, transform: Transform) {
    let turns = usize::from(transform.turns % 4);
    match key {
        "minecraft:cardinal_direction" | "minecraft:facing_direction" => {
            if let Some(text) = value.as_str()
                && let Some(mut i) = COMPASS.iter().position(|d| *d == text)
            {
                if transform.mirror && i % 2 == 1 {
                    i = 4 - i;
                }
                *value = Value::from(COMPASS[(i + turns) % 4]);
            }
        }
        "pillar_axis" => {
            if turns % 2 == 1
                && let Some(axis) = value.as_str()
            {
                let swapped = match axis {
                    "x" => "z",
                    "z" => "x",
                    other => other,
                };
                *value = Value::from(swapped);
            }
        }
        // 0 down, 1 up, 2 north, 3 south, 4 west, 5 east.
        "facing_direction" => turn_indexed(value, &[2, 5, 3, 4], transform),
        // Stairs: 0 east, 1 west, 2 south, 3 north.
        "weirdo_direction" => turn_indexed(value, &[3, 0, 2, 1], transform),
        // Beds, gates, repeaters and most others: 0 south, 1 west, 2 north, 3 east.
        "direction" => turn_indexed(value, &[2, 3, 0, 1], transform),
        _ => {}
    }
}

/// `compass` lists the state values for north, east, south and west.
fn turn_indexed(value: &mut Value, compass: &[i64; 4], transform: Transform) {
    let Some(current) = value.as_i64() else {
        return;
    };
    let Some(mut i) = compass.iter().position(|v| *v == current) else {
        return;
    };
    if transform.mirror && i % 2 == 1 {
        i = 4 - i;
    }
    *value = Value::from(compass[(i + usize::from(transform.turns % 4)) % 4]);
}

#[cfg(test)]
mod tests {
    use super::super::nbt::tests::Writer;
    use super::*;

    /// A 2x1x1 structure: stone at x=0, oak stairs facing east at x=1.
    fn sample() -> Vec<u8> {
        let mut w = Writer::default();
        w.name(10, "");
        w.name(3, "format_version");
        w.int(1);
        w.int_list("size", &[2, 1, 1]);
        w.name(10, "structure");
        w.name(9, "block_indices");
        w.0.push(9);
        w.int(2);
        w.0.push(3);
        w.int(2);
        w.int(0);
        w.int(1);
        w.0.push(3);
        w.int(2);
        w.int(-1);
        w.int(-1);
        w.name(10, "palette");
        w.name(10, "default");
        w.name(9, "block_palette");
        w.0.push(10);
        w.int(2);
        w.name(8, "name");
        w.str("minecraft:stone");
        w.name(10, "states");
        w.end();
        w.end();
        w.name(8, "name");
        w.str("minecraft:oak_stairs");
        w.name(10, "states");
        w.name(3, "weirdo_direction");
        w.int(0);
        w.name(1, "upside_down_bit");
        w.0.push(0);
        w.end();
        w.end();
        w.end(); // default
        w.end(); // palette
        w.end(); // structure
        w.end(); // root
        w.0
    }

    #[test]
    fn parses_a_structure() {
        let structure = parse_mcstructure(sample()).unwrap();
        assert_eq!(structure.size, (2, 1, 1));
        assert_eq!(structure.cell(0), 0);
        assert_eq!(structure.cell(1), 1);
        assert_eq!(structure.cell(2), VOID);
        assert_eq!(structure.palette[0].states, "{}");
        assert_eq!(
            structure.palette[1].states,
            r#"{"upside_down_bit":{"type":"byte","value":0},"weirdo_direction":{"type":"int","value":0}}"#
        );
    }

    /// Big-endian NBT pieces for a `.litematic` fixture.
    #[derive(Default)]
    struct Big(Vec<u8>);

    impl Big {
        fn name(&mut self, kind: u8, name: &str) {
            self.0.push(kind);
            self.str(name);
        }
        fn str(&mut self, text: &str) {
            self.0.extend((text.len() as u16).to_be_bytes());
            self.0.extend(text.as_bytes());
        }
        fn int(&mut self, name: &str, value: i32) {
            self.name(3, name);
            self.0.extend(value.to_be_bytes());
        }
        fn vector(&mut self, name: &str, (x, y, z): (i32, i32, i32)) {
            self.name(10, name);
            self.int("x", x);
            self.int("y", y);
            self.int("z", z);
            self.0.push(0);
        }
        /// A region whose cells, in Litematica order, take `values` from `palette`.
        fn region(&mut self, name: &str, position: (i32, i32, i32), size: (i32, i32, i32), palette: &[(&str, &[(&str, &str)])], values: &[u64]) {
            self.name(10, name);
            self.vector("Position", position);
            self.vector("Size", size);
            self.name(9, "BlockStatePalette");
            self.0.push(10);
            self.0.extend((palette.len() as i32).to_be_bytes());
            for (block, properties) in palette {
                self.name(8, "Name");
                self.str(block);
                if !properties.is_empty() {
                    self.name(10, "Properties");
                    for (k, v) in *properties {
                        self.name(8, k);
                        self.str(v);
                    }
                    self.0.push(0);
                }
                self.0.push(0);
            }
            let bits = (u64::BITS - (palette.len() as u64 - 1).leading_zeros()).max(2) as u64;
            let mut longs = vec![0u64; (values.len() as u64 * bits).div_ceil(64) as usize];
            for (i, value) in values.iter().enumerate() {
                let start = i as u64 * bits;
                let (word, offset) = ((start / 64) as usize, start % 64);
                longs[word] |= value << offset;
                if offset + bits > 64 {
                    longs[word + 1] |= value >> (64 - offset);
                }
            }
            self.name(12, "BlockStates");
            self.0.extend((longs.len() as i32).to_be_bytes());
            for long in longs {
                self.0.extend(long.to_be_bytes());
            }
            self.0.push(0);
        }
    }

    fn gzip(data: &[u8]) -> Vec<u8> {
        let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255];
        out.extend(miniz_oxide::deflate::compress_to_vec(data, 6));
        out.extend([0; 8]);
        out
    }

    #[test]
    fn inflates_a_large_file_over_many_steps() {
        let data: Vec<u8> = (0..200_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let file = gzip(&data);
        let mut inflater = Inflater::new(&file).unwrap();
        let mut steps = 0;
        let out = loop {
            steps += 1;
            if let Some(done) = inflater.step(&file) {
                break done.unwrap();
            }
        };
        assert_eq!(out, data);
        assert!(steps > 10);
        assert!(Inflater::new(&file[..12]).is_err());
        let mut cut = Inflater::new(&file[..file.len() / 2]).unwrap();
        let result = loop {
            if let Some(done) = cut.step(&file[..file.len() / 2]) {
                break done;
            }
        };
        assert!(result.is_err());
    }

    #[test]
    fn parses_a_litematic_with_two_regions() {
        let mut b = Big::default();
        b.name(10, "");
        b.name(10, "Regions");
        // 3x1x1 along X: air, stone, stairs facing south.
        let stairs: &[(&str, &str)] = &[("facing", "south"), ("half", "bottom")];
        b.region(
            "a",
            (0, 0, 0),
            (3, 1, 1),
            &[("minecraft:air", &[]), ("minecraft:stone", &[]), ("minecraft:oak_stairs", stairs)],
            &[0, 1, 2],
        );
        // A negative size: one cell at z = -1 .. 0 => covers z -1 and 0 at x = 0, y = 1.
        // Five palette entries make 3-bit entries; 30 cells make entries straddle a long.
        let palette: Vec<(&str, &[(&str, &str)])> = vec![
            ("minecraft:air", &[]),
            ("minecraft:cobweb", &[]),
            ("minecraft:dirt", &[]),
            ("minecraft:oak_log", &[("axis", "z")]),
            ("minecraft:glass", &[]),
        ];
        b.region("b", (0, 1, 0), (1, 1, -2), &palette, &[3, 1]);
        b.0.push(0); // Regions
        b.0.push(0); // root
        let structure = parse_litematic(&gzip(&b.0)).unwrap();
        // Bounds: x 0..3, y 0..2, z -1..1.
        assert_eq!(structure.size, (3, 2, 2));
        let at = |x: i32, y: i32, z: i32| {
            let p = structure.cell(((x * 2 + y) * 2 + z) as usize);
            (p != VOID).then(|| structure.palette[p as usize].clone())
        };
        assert_eq!(at(1, 0, 1).unwrap().name, "minecraft:stone");
        let stairs = at(2, 0, 1).unwrap();
        assert_eq!(stairs.name, "minecraft:oak_stairs");
        assert!(stairs.states.contains(r#""weirdo_direction":{"type":"int","value":2}"#));
        assert!(at(0, 0, 1).unwrap().is_air());
        assert_eq!(at(0, 1, 0).unwrap().name, "minecraft:oak_log");
        assert_eq!(at(0, 1, 1).unwrap().name, "minecraft:web");
        assert!(at(2, 1, 0).is_none());

        // Bit packing across long boundaries.
        let values: Vec<u64> = (0..30).map(|i| i % 5).collect();
        let mut b = Big::default();
        b.name(10, "");
        b.name(10, "Regions");
        b.region("c", (0, 0, 0), (30, 1, 1), &palette, &values);
        b.0.push(0);
        b.0.push(0);
        let structure = parse_litematic(&gzip(&b.0)).unwrap();
        for x in 0..30 {
            let block = &structure.palette[structure.cell(x * 1 * 1) as usize];
            assert_eq!(block, &super::super::convert::java_to_bedrock(palette[x % 5].0, &palette[x % 5].1.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>()));
        }
    }

    #[test]
    fn states_agree_on_shared_keys_only() {
        let expected = normalize_states(r#"{"a":{"type":"int","value":1},"gone":{"type":"int","value":3}}"#);
        assert!(agrees(&expected, &normalize_states(r#"{"a":{"type":"int","value":1},"b":"x"}"#)));
        assert!(!agrees(&expected, &normalize_states(r#"{"a":{"type":"int","value":2}}"#)));
    }

    #[test]
    fn states_compare_across_spellings() {
        assert_eq!(
            normalize_states(r#"{"b":{"type":"byte","value":1},"a":{"type":"string","value":"x"}}"#),
            normalize_states(r#"{"a":"x","b":true}"#)
        );
    }

    #[test]
    fn quarter_turns_move_and_face_blocks() {
        let size = (3, 1, 2);
        let turn = Transform { turns: 1, mirror: false };
        assert_eq!(turn.size(size), (2, 1, 3));
        // The north-west corner goes to the north-east corner.
        assert_eq!(turn.apply(size, (0, 0, 0)), (1, 0, 0));
        assert_eq!(turn.apply(size, (2, 0, 1)), (0, 0, 2));
        for turns in 0..4 {
            let t = Transform { turns, mirror: true };
            let mut seen = std::collections::BTreeSet::new();
            for x in 0..3 {
                for z in 0..2 {
                    let (px, _, pz) = t.apply(size, (x, 0, z));
                    let placed = t.size(size);
                    assert!((0..placed.0).contains(&px) && (0..placed.2).contains(&pz));
                    seen.insert((px, pz));
                }
            }
            assert_eq!(seen.len(), 6);
        }

        let stairs = Block {
            name: "minecraft:oak_stairs".into(),
            states: r#"{"weirdo_direction":{"type":"int","value":0}}"#.into(),
        };
        // East turns to south.
        assert!(turn.block(&stairs).states.contains("\"value\":2"));
        let mirrored = Transform { turns: 0, mirror: true };
        // East mirrors to west.
        assert!(mirrored.block(&stairs).states.contains("\"value\":1"));
        let log = Block {
            name: "minecraft:oak_log".into(),
            states: r#"{"pillar_axis":{"type":"string","value":"x"}}"#.into(),
        };
        assert!(turn.block(&log).states.contains("\"z\""));
    }
}
