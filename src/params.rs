//! Tunable module parameters shown on each module's settings page.
//!
//! `P` indexes `PARAMS` and `State::values`; a test keeps the two in the same order.

use crate::Module;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Toggle,
    Slider { min: f32, max: f32, step: f32 },
}

pub struct Param {
    pub p: P,
    pub module: Module,
    /// Stable key in the settings file and in the panel control id (`p.<key>`).
    pub key: &'static str,
    pub label: &'static str,
    pub kind: Kind,
    pub default: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum P {
    EspPlayers,
    EspMobs,
    EspWidth,
    EspWalls,
    TrPlayers,
    TrMobs,
    TrItems,
    TrContainers,
    TrWidth,
    ChestRange,
    ChestWidth,
    TagScale,
    TagHealth,
    TagDistance,
    HudCoords,
    HudFps,
    HudPing,
    HudModules,
    ChunkGrid,
    ChunkHeight,
    CountOn,
    CountHoppers,
    CountPistons,
    CountSticky,
    CountEntities,
    CountItems,
    CountPlayers,
    CountScale,
    SkySpeed,
    SkyStrength,
    RenParticles,
    RenEntities,
    RenBlockEntities,
    RenItems,
    RenMarkers,
    RenMarkersAlways,
    OutWidth,
    OutRainbow,
    OutRainbowSpeed,
    OutRed,
    OutGreen,
    OutBlue,
    OutWalls,
    BhopSprint,
    JetSpeed,
    SchemVerify,
    SchemWrong,
    SchemWalls,
    SchemLayer,
    SchemLayerY,
    SchemMaterials,
    SchemEasyPlace,
    SchemPrinter,
    SchemHolo,
    SchemHoloAlpha,
}

pub const COUNT: usize = P::SchemHoloAlpha as usize + 1;

const T: Kind = Kind::Toggle;
const fn s(min: f32, max: f32, step: f32) -> Kind {
    Kind::Slider { min, max, step }
}
const WIDTH: Kind = s(1.0, 8.0, 0.5);

macro_rules! params {
    ($($p:ident, $module:ident, $key:literal, $label:literal, $kind:expr, $default:expr;)*) => {
        pub const PARAMS: [Param; COUNT] = [
            $(Param { p: P::$p, module: Module::$module, key: $key, label: $label, kind: $kind, default: $default },)*
        ];
    };
}

params! {
    EspPlayers, Esp, "esp.players", "玩家", T, 1.0;
    EspMobs, Esp, "esp.mobs", "生物", T, 1.0;
    EspWidth, Esp, "esp.width", "線寬", WIDTH, 2.0;
    EspWalls, Esp, "esp.walls", "穿牆顯示", T, 1.0;
    TrPlayers, Tracers, "tracers.players", "玩家", T, 1.0;
    TrMobs, Tracers, "tracers.mobs", "實體", T, 1.0;
    TrItems, Tracers, "tracers.items", "掉落物", T, 0.0;
    TrContainers, Tracers, "tracers.containers", "容器", T, 0.0;
    TrWidth, Tracers, "tracers.width", "線寬", WIDTH, 2.0;
    ChestRange, ChestEsp, "chestesp.range", "範圍", s(16.0, 128.0, 16.0), 64.0;
    ChestWidth, ChestEsp, "chestesp.width", "線寬", WIDTH, 2.0;
    TagScale, NameTags, "nametags.scale", "縮放", s(0.5, 3.0, 0.1), 1.6;
    TagHealth, NameTags, "nametags.health", "顯示血量", T, 1.0;
    TagDistance, NameTags, "nametags.distance", "顯示距離", T, 1.0;
    HudCoords, Hud, "hud.coords", "座標", T, 1.0;
    HudFps, Hud, "hud.fps", "FPS", T, 1.0;
    HudPing, Hud, "hud.ping", "延遲", T, 1.0;
    HudModules, Hud, "hud.modules", "模組列表", T, 1.0;
    ChunkGrid, ChunkBorders, "chunk.grid", "每格格線", T, 1.0;
    ChunkHeight, ChunkBorders, "chunk.height", "邊界高度", s(16.0, 120.0, 4.0), 60.0;
    CountOn, ChunkBorders, "chunk.count", "區塊計數(左下)", T, 1.0;
    CountHoppers, ChunkBorders, "chunk.hoppers", "計數:漏斗", T, 1.0;
    CountPistons, ChunkBorders, "chunk.pistons", "計數:活塞", T, 1.0;
    CountSticky, ChunkBorders, "chunk.sticky", "計數:黏性活塞", T, 1.0;
    CountEntities, ChunkBorders, "chunk.entities", "計數:實體", T, 1.0;
    CountItems, ChunkBorders, "chunk.items", "計數:掉落物", T, 1.0;
    CountPlayers, ChunkBorders, "chunk.players", "計數:玩家", T, 0.0;
    CountScale, ChunkBorders, "chunk.scale", "計數字體大小", s(0.5, 2.0, 0.1), 1.0;
    SkySpeed, RainbowSky, "sky.speed", "速度", s(0.0, 0.5, 0.01), 0.08;
    SkyStrength, RainbowSky, "sky.strength", "強度", s(0.0, 1.0, 0.05), 0.65;
    RenParticles, Render, "render.particles", "粒子", T, 1.0;
    RenEntities, Render, "render.entities", "實體", T, 1.0;
    RenBlockEntities, Render, "render.blockentities", "方塊實體", T, 1.0;
    RenItems, Render, "render.items", "掉落物", T, 1.0;
    RenMarkers, Render, "render.markers", "屏障/光源", T, 1.0;
    RenMarkersAlways, Render, "render.markersalways", "總是顯示屏障/光源", T, 0.0;
    OutWidth, Outline, "outline.width", "線寬", WIDTH, 2.0;
    OutRainbow, Outline, "outline.rainbow", "RGB 彩虹", T, 1.0;
    OutRainbowSpeed, Outline, "outline.speed", "彩虹速度", s(0.05, 2.0, 0.05), 0.3;
    OutRed, Outline, "outline.red", "紅", s(0.0, 1.0, 0.05), 1.0;
    OutGreen, Outline, "outline.green", "綠", s(0.0, 1.0, 0.05), 1.0;
    OutBlue, Outline, "outline.blue", "藍", s(0.0, 1.0, 0.05), 1.0;
    OutWalls, Outline, "outline.walls", "穿牆顯示", T, 0.0;
    BhopSprint, Bhop, "bhop.sprint", "保持疾跑", T, 1.0;
    JetSpeed, Jetpack, "jetpack.speed", "速度(格/tick)", s(0.1, 2.0, 0.1), 1.0;
    SchemVerify, Schematic, "schematic.verify", "比對世界方塊", T, 1.0;
    SchemWrong, Schematic, "schematic.wrong", "標示錯誤方塊", T, 1.0;
    SchemWalls, Schematic, "schematic.walls", "錯誤標示穿牆", T, 0.0;
    SchemLayer, Schematic, "schematic.layer", "只顯示單層", T, 0.0;
    SchemLayerY, Schematic, "schematic.layery", "顯示層(相對高度)", s(0.0, 383.0, 1.0), 0.0;
    SchemMaterials, Schematic, "schematic.materials", "HUD 材料清單", T, 1.0;
    SchemEasyPlace, Schematic, "schematic.easyplace", "Easy Place(準心對準投影時放置)", T, 0.0;
    SchemPrinter, Schematic, "schematic.printer", "Printer(按住右鍵自動放置)", T, 0.0;
    SchemHolo, Schematic, "schematic.holo", "藍色全息層", T, 1.0;
    SchemHoloAlpha, Schematic, "schematic.holoalpha", "全息層不透明度", s(0.05, 1.0, 0.05), 0.35;
}

/// Defaults in `P` order, for the const state initializer.
pub const fn defaults() -> [f32; COUNT] {
    let mut values = [0.0; COUNT];
    let mut i = 0;
    while i < COUNT {
        values[i] = PARAMS[i].default;
        i += 1;
    }
    values
}

/// Clamps and snaps a value to the parameter's kind.
pub fn sanitize(param: &Param, value: f32) -> f32 {
    match param.kind {
        Kind::Toggle => f32::from(u8::from(value > 0.5)),
        Kind::Slider { min, max, step } => {
            if !value.is_finite() {
                return param.default;
            }
            let snapped = min + ((value - min) / step).round() * step;
            // Round away float noise so the panel shows 0.3, not 0.30000001.
            ((snapped * 1000.0).round() / 1000.0).clamp(min, max)
        }
    }
}

pub fn of(module: Module) -> impl Iterator<Item = &'static Param> {
    PARAMS.iter().filter(move |p| p.module == module)
}

pub fn by_key(key: &str) -> Option<&'static Param> {
    PARAMS.iter().find(|p| p.key == key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_follows_enum_order_and_defaults_are_valid() {
        for (index, param) in PARAMS.iter().enumerate() {
            assert_eq!(param.p as usize, index, "{}", param.key);
            assert_eq!(sanitize(param, param.default), param.default, "{}", param.key);
            assert!(param.key.bytes().all(|b| b.is_ascii_lowercase() || b == b'.'));
        }
    }
}
