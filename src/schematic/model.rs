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
#[derive(Clone, Debug, PartialEq)]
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
    indices: Tag,
    pub size: (i32, i32, i32),
    pub palette: Vec<Block>,
}

impl Structure {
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
        match source.int(&self.indices, index) {
            Some(value) if (0..self.palette.len() as i32).contains(&value) => value as u16,
            _ => VOID,
        }
    }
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
        indices,
        size,
        palette,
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

/// Re-serialises a state object so two descriptions compare equal when their contents do.
/// Accepts both `{"k":{"type":..,"value":v}}` and bare `{"k":v}`; values compare as text.
pub fn normalize_states(states: &str) -> String {
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(states) else {
        return states.to_owned();
    };
    let flat: Map<String, Value> = map
        .into_iter()
        .map(|(key, value)| {
            let value = value.get("value").cloned().unwrap_or(value);
            let text = match value {
                Value::Bool(b) => u8::from(b).to_string(),
                Value::String(s) => s,
                other => other.to_string(),
            };
            (key, Value::String(text))
        })
        .collect();
    Value::Object(flat).to_string()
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
