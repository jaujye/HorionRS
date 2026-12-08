//! Java Edition block states to Bedrock names and states, for `.litematic` files.
//!
//! This is an approximation that covers renamed blocks and the common orientation and shape
//! properties. Every Bedrock key a Java property could mean is emitted, and the HorionRS
//! client resolves a description to the first permutation that agrees with the keys the block
//! actually has, so an extra key costs nothing. Unmapped properties keep the block's default.

use super::model::Block;
use serde_json::{Map, Value, json};

/// Java names whose Bedrock name differs. Colour and wood variants that share a name are
/// left out: modern Bedrock uses the Java names for them.
const RENAMES: &[(&str, &str)] = &[
    ("dirt_path", "grass_path"),
    ("snow", "snow_layer"),
    ("snow_block", "snow"),
    ("cobweb", "web"),
    ("magma_block", "magma"),
    ("nether_bricks", "nether_brick"),
    ("red_nether_bricks", "red_nether_brick"),
    ("terracotta", "hardened_clay"),
    ("spawner", "mob_spawner"),
    ("note_block", "noteblock"),
    ("slime_block", "slime"),
    ("sugar_cane", "reeds"),
    ("jack_o_lantern", "lit_pumpkin"),
    ("end_stone_bricks", "end_bricks"),
    ("bricks", "brick_block"),
    ("piston_head", "piston_arm_collision"),
    ("moving_piston", "moving_block"),
    ("oak_sign", "standing_sign"),
    ("oak_wall_sign", "wall_sign"),
    ("wall_torch", "torch"),
    ("redstone_wall_torch", "redstone_torch"),
    ("soul_wall_torch", "soul_torch"),
    ("oak_door", "wooden_door"),
    ("oak_trapdoor", "trapdoor"),
    ("oak_fence_gate", "fence_gate"),
    ("oak_button", "wooden_button"),
    ("oak_pressure_plate", "wooden_pressure_plate"),
    ("repeater", "unpowered_repeater"),
    ("comparator", "unpowered_comparator"),
    ("melon", "melon_block"),
    ("nether_portal", "portal"),
    ("lily_pad", "waterlily"),
    ("powered_rail", "golden_rail"),
    ("cave_air", "air"),
    ("void_air", "air"),
];

/// Blocks with a separate Bedrock name while lit.
const LIT_NAMES: &[&str] = &["furnace", "smoker", "blast_furnace", "redstone_lamp", "redstone_ore", "deepslate_redstone_ore"];

const RAIL_SHAPES: [&str; 10] = [
    "north_south",
    "east_west",
    "ascending_east",
    "ascending_west",
    "ascending_north",
    "ascending_south",
    "south_east",
    "south_west",
    "north_west",
    "north_east",
];

fn int(value: i64) -> Value {
    json!({"type": "int", "value": value})
}

fn byte(on: bool) -> Value {
    json!({"type": "byte", "value": u8::from(on)})
}

fn string(value: &str) -> Value {
    json!({"type": "string", "value": value})
}

/// `facing_direction`: 0 down, 1 up, 2 north, 3 south, 4 west, 5 east.
fn six_way(direction: &str) -> Option<i64> {
    ["down", "up", "north", "south", "west", "east"]
        .iter()
        .position(|d| *d == direction)
        .map(|i| i as i64)
}

/// Index of a horizontal direction in a block family's own order.
fn horizontal(direction: &str, order: [&str; 4]) -> Option<i64> {
    order.iter().position(|d| *d == direction).map(|i| i as i64)
}

/// Converts `minecraft:name` with Java properties to a Bedrock block description.
pub fn java_to_bedrock(name: &str, properties: &[(String, String)]) -> Block {
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    let prop = |key: &str| {
        properties
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    };
    let truthy = |key: &str| prop(key) == Some("true");

    let mut bedrock = RENAMES
        .iter()
        .find(|(java, _)| *java == short)
        .map_or(short, |(_, bedrock)| bedrock)
        .to_owned();
    if truthy("lit") && LIT_NAMES.contains(&short) {
        bedrock = format!("lit_{short}");
    }
    if truthy("powered") {
        bedrock = match bedrock.as_str() {
            "unpowered_repeater" => "powered_repeater".into(),
            "unpowered_comparator" => "powered_comparator".into(),
            _ => bedrock,
        };
    }
    if short == "daylight_detector" && truthy("inverted") {
        bedrock = "daylight_detector_inverted".into();
    }
    if prop("type") == Some("double") && bedrock.ends_with("_slab") {
        bedrock = bedrock.replace("_slab", "_double_slab");
    }

    let mut states = Map::new();
    let mut put = |key: &str, value: Value| {
        states.insert(key.to_owned(), value);
    };
    let stairs = short.ends_with("_stairs");
    let trapdoor = short.ends_with("_trapdoor");
    for (key, value) in properties {
        let value = value.as_str();
        match key.as_str() {
            "axis" => put("pillar_axis", string(value)),
            "facing" => {
                if stairs {
                    if let Some(i) = horizontal(value, ["east", "west", "south", "north"]) {
                        put("weirdo_direction", int(i));
                    }
                    continue;
                }
                if trapdoor && let Some(i) = horizontal(value, ["east", "west", "south", "north"]) {
                    put("direction", int(i));
                }
                if let Some(i) = six_way(value) {
                    put("facing_direction", int(i));
                }
                put("minecraft:facing_direction", string(value));
                if !matches!(value, "up" | "down") {
                    put("minecraft:cardinal_direction", string(value));
                    if !trapdoor && let Some(i) = horizontal(value, ["south", "west", "north", "east"]) {
                        put("direction", int(i));
                    }
                    if short.contains("torch") {
                        put("torch_facing_direction", string(value));
                    }
                }
            }
            "face" => match value {
                "floor" => put("facing_direction", int(1)),
                "ceiling" => put("facing_direction", int(0)),
                _ => {}
            },
            "half" => match value {
                "top" => put("upside_down_bit", byte(true)),
                "bottom" => put("upside_down_bit", byte(false)),
                "upper" => put("upper_block_bit", byte(true)),
                "lower" => put("upper_block_bit", byte(false)),
                _ => {}
            },
            "type" if bedrock.ends_with("_slab") => {
                put("minecraft:vertical_half", string(if value == "top" { "top" } else { "bottom" }));
            }
            "hinge" => put("door_hinge_bit", byte(value == "right")),
            "open" => put("open_bit", byte(value == "true")),
            "powered" if short.ends_with("_button") => put("button_pressed_bit", byte(value == "true")),
            "powered" if short.ends_with("rail") => put("rail_data_bit", byte(value == "true")),
            "lit" if short.contains("candle") => put("lit", byte(value == "true")),
            "persistent" => put("persistent_bit", byte(value == "true")),
            "age" => {
                if let Ok(age) = value.parse::<i64>() {
                    put("age", int(age));
                    put("growth", int(age));
                }
            }
            "stage" => put("age_bit", byte(value == "1")),
            "layers" => {
                if let Ok(layers) = value.parse::<i64>() {
                    put("height", int(layers - 1));
                }
            }
            "rotation" => {
                if let Ok(rotation) = value.parse::<i64>() {
                    put("ground_sign_direction", int(rotation));
                }
            }
            "level" => {
                if let Ok(level) = value.parse::<i64>() {
                    put("liquid_depth", int(level));
                    put("fill_level", int(level * 2));
                }
            }
            "delay" => {
                if let Ok(delay) = value.parse::<i64>() {
                    put("repeater_delay", int(delay - 1));
                }
            }
            "mode" if short == "comparator" => put("output_subtract_bit", byte(value == "subtract")),
            "shape" if short.ends_with("rail") => {
                if let Some(i) = RAIL_SHAPES.iter().position(|s| *s == value) {
                    put("rail_direction", int(i as i64));
                }
            }
            "power" => {
                if let Ok(power) = value.parse::<i64>() {
                    put("redstone_signal", int(power));
                }
            }
            "part" => put("head_piece_bit", byte(value == "head")),
            "occupied" => put("occupied_bit", byte(value == "true")),
            "moisture" => {
                if let Ok(moisture) = value.parse::<i64>() {
                    put("moisturized_amount", int(moisture));
                }
            }
            "bites" => {
                if let Ok(bites) = value.parse::<i64>() {
                    put("bite_counter", int(bites));
                }
            }
            "candles" => {
                if let Ok(candles) = value.parse::<i64>() {
                    put("candles", int(candles - 1));
                }
            }
            "hanging" => put("hanging", byte(value == "true")),
            _ => {}
        }
    }
    if short == "torch" || short == "redstone_torch" || short == "soul_torch" {
        put("torch_facing_direction", string("top"));
    }
    Block {
        name: format!("minecraft:{bedrock}"),
        states: Value::Object(states).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn renames_and_lit_variants() {
        assert_eq!(java_to_bedrock("minecraft:cobweb", &[]).name, "minecraft:web");
        assert_eq!(
            java_to_bedrock("minecraft:furnace", &props(&[("lit", "true")])).name,
            "minecraft:lit_furnace"
        );
        assert_eq!(java_to_bedrock("minecraft:stone", &[]).name, "minecraft:stone");
        assert_eq!(java_to_bedrock("minecraft:stone", &[]).states, "{}");
    }

    #[test]
    fn stairs_logs_and_slabs() {
        let stairs = java_to_bedrock(
            "minecraft:oak_stairs",
            &props(&[("facing", "south"), ("half", "top"), ("shape", "straight")]),
        );
        assert_eq!(
            stairs.states,
            r#"{"upside_down_bit":{"type":"byte","value":1},"weirdo_direction":{"type":"int","value":2}}"#
        );
        let log = java_to_bedrock("minecraft:oak_log", &props(&[("axis", "x")]));
        assert!(log.states.contains(r#""pillar_axis":{"type":"string","value":"x"}"#));
        let double = java_to_bedrock("minecraft:oak_slab", &props(&[("type", "double")]));
        assert_eq!(double.name, "minecraft:oak_double_slab");
        let top = java_to_bedrock("minecraft:oak_slab", &props(&[("type", "top")]));
        assert!(top.states.contains(r#""minecraft:vertical_half":{"type":"string","value":"top"}"#));
    }

    #[test]
    fn facing_emits_every_bedrock_spelling() {
        let block = java_to_bedrock("minecraft:observer", &props(&[("facing", "east")]));
        assert!(block.states.contains(r#""facing_direction":{"type":"int","value":5}"#));
        assert!(block.states.contains(r#""minecraft:facing_direction":{"type":"string","value":"east"}"#));
        assert!(block.states.contains(r#""minecraft:cardinal_direction":{"type":"string","value":"east"}"#));
    }
}
