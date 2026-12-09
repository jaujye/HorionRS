//! JSON-UI documents for the HUD layer and the ClickGui panel.
//!
//! Both are rebuilt as whole documents when their content changes; they are a few
//! kilobytes, far below the surface limits. The panel has two kinds of page: the
//! module list (toggle, keybind and settings buttons per module) and one settings
//! page per module. Keybind captions, toggle states and slider values are host
//! bindings (`#row_<index>_value`), so dragging a slider needs no rebuild.

use crate::{MODULES, Module, P, State, params, schematic::materials};

const NAMESPACE: &str = "horionrs";
const ROW: u32 = 18;
const BUTTON_H: u32 = 16;
const MODULE_W: u32 = 96;
const KEY_W: u32 = 38;
const GEAR_W: u32 = 16;
const GAP: u32 = 2;
const COLUMN_W: u32 = MODULE_W + GAP + KEY_W + GAP + GEAR_W;
const COLUMNS: [&str; 2] = ["視覺", "移動"];
const SETTINGS_W: u32 = 240;

/// Colours are preformatted: formatting floats is the costliest part of a panel build.
const ACCENT: &str = "0.3,0.8,1";
const WHITE: &str = "1,1,1";
const DIM: &str = "0.75,0.75,0.8";
const KEY_TEXT: &str = "0.85,0.85,0.6";
const ON: &str = "0.15,0.55,0.85,1";
const OFF: &str = "0.16,0.16,0.2,1";
const KEY_FILL: &str = "0.1,0.1,0.13,1";

/// Escapes text for a JSON string literal.
/// Scans bytes and copies untouched runs whole: the panel document is tens of kilobytes and
/// a frame has a fuel budget. Multi-byte UTF-8 never contains ASCII bytes, so runs split only
/// at ASCII boundaries.
pub fn escape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len() + text.len() / 8);
    let mut run = 0;
    for (i, &byte) in bytes.iter().enumerate() {
        let replacement = match byte {
            b'"' => "\\\"",
            b'\\' => "\\\\",
            0..=0x1f | 0x7f => " ",
            _ => continue,
        };
        out.push_str(&text[run..i]);
        out.push_str(replacement);
        run = i + 1;
    }
    out.push_str(&text[run..]);
    out
}

/// Wraps a document as the surface record the host expects. The document travels as a JSON
/// string, so every fragment is written already escaped (`\\"`): scanning tens of kilobytes
/// to escape them would cost more fuel than one frame allows.
fn surface(root: &str, document: &str, bindings: &[String]) -> String {
    format!(
        "{{\"screen\":\"{NAMESPACE}.{root}\",\"document\":\"{}\",\"bindings\":{{{}}}}}",
        document,
        bindings.join(",")
    )
}

fn label(
    name: &str,
    text: &str,
    color: &str,
    anchor: &str,
    offset: (i32, i32),
    scale: f32,
) -> String {
    // Most labels use the default scale; skip formatting a float for them.
    let scale = if scale == 1.0 {
        String::new()
    } else {
        format!("\\\"font_scale_factor\\\":{scale},")
    };
    format!(
        "{{\\\"{name}\\\":{{\\\"type\\\":\\\"label\\\",\\\"text\\\":\\\"{}\\\",\\\"color\\\":[{color}],\\\"shadow\\\":true,\
         {scale}\\\"anchor_from\\\":\\\"{anchor}\\\",\\\"anchor_to\\\":\\\"{anchor}\\\",\
         \\\"offset\\\":[{},{}]}}}}",
        escape(&escape(text)),
        offset.0,
        offset.1
    )
}

/// Watermark, position and timings at the top left, enabled modules at the top right and the
/// chunk counter at the bottom left. The refused-call line shows even with the HUD module off.
pub fn hud_json(
    state: &State,
    feet: Option<(f32, f32, f32)>,
    fps: Option<f32>,
    ping: Option<u32>,
) -> String {
    let hud = state.enabled(Module::Hud);
    let mut controls = Vec::new();
    let mut left = Vec::new();
    if hud {
        controls.push(label("watermark", "HorionRS", ACCENT, "top_left", (2, 2), 1.0));
        if let Some((x, y, z)) = feet.filter(|_| state.flag(P::HudCoords)) {
            left.push(format!("座標: {x:.1} {y:.1} {z:.1}"));
        }
        let mut timings = Vec::new();
        if let Some(fps) = fps {
            timings.push(format!("FPS: {fps:.0}"));
        }
        if let Some(ping) = ping {
            timings.push(format!("延遲: {ping}ms"));
        }
        if !timings.is_empty() {
            left.push(timings.join("  "));
        }
    }
    if state.enabled(Module::Schematic) {
        left.extend(state.schematic.hud_lines(state.flag(P::SchemMaterials)));
    }
    let top = if hud { 14 } else { 2 };
    for (row, text) in left.iter().enumerate() {
        controls.push(label(
            &format!("left{row}"),
            text,
            WHITE,
            "top_left",
            (2, top + row as i32 * 10),
            1.0,
        ));
    }
    if let Some(problem) = &state.problem {
        controls.push(label(
            "problem",
            problem,
            "1,0.35,0.35",
            "top_left",
            (2, top + left.len() as i32 * 10),
            1.0,
        ));
    }
    if hud && state.flag(P::HudModules) {
        let mut enabled: Vec<Module> = MODULES
            .into_iter()
            .filter(|m| state.enabled(*m) && *m != Module::Hud)
            .collect();
        enabled.sort_by_key(|m| std::cmp::Reverse(m.label().chars().count()));
        for (row, module) in enabled.iter().enumerate() {
            controls.push(label(
                &format!("module{row}"),
                module.label(),
                ACCENT,
                "top_right",
                (-2, 2 + row as i32 * 10),
                1.0,
            ));
        }
    }
    counter(state, &mut controls);
    if controls.is_empty() {
        return String::new();
    }
    let document = format!(
        "{{\\\"namespace\\\":\\\"{NAMESPACE}\\\",\\\"hud\\\":{{\\\"type\\\":\\\"panel\\\",\\\"size\\\":[\\\"100%\\\",\\\"100%\\\"],\
         \\\"controls\\\":[{}]}}}}",
        controls.join(",")
    );
    surface("hud", &document, &[])
}

/// The block and entity counts of the player's chunk, bottom up from the bottom left corner.
fn counter(state: &State, controls: &mut Vec<String>) {
    if !(state.enabled(Module::ChunkBorders) && state.flag(P::CountOn)) {
        return;
    }
    let Some(counts) = &state.counts else {
        return;
    };
    let mut lines = vec![(
        format!("區塊 {}, {}", counts.chunk.0, counts.chunk.1),
        ACCENT,
    )];
    let white = WHITE;
    for (p, name, count) in [
        (P::CountHoppers, "漏斗", counts.hoppers),
        (P::CountPistons, "活塞", counts.pistons),
        (P::CountSticky, "黏性活塞", counts.sticky),
        (P::CountEntities, "實體", counts.entities),
        (P::CountItems, "掉落物", counts.items),
        (P::CountPlayers, "玩家", counts.players),
    ] {
        if state.flag(p) {
            lines.push((format!("{name}: {count}"), white));
        }
    }
    let scale = state.value(P::CountScale);
    let line = (10.0 * scale).ceil() as i32;
    let rows = lines.len() as i32;
    for (row, (text, color)) in lines.iter().enumerate() {
        controls.push(label(
            &format!("count{row}"),
            text,
            *color,
            "bottom_left",
            (2, -2 - (rows - 1 - row as i32) * line),
            scale,
        ));
    }
}

fn rounded(name: &str, color: &str, radius: u32, visible_binding: Option<&str>) -> String {
    let bindings = visible_binding.map_or_else(String::new, |binding| {
        format!(
            ",\\\"bindings\\\":[{{\\\"binding_type\\\":\\\"global\\\",\\\"binding_name\\\":\\\"{binding}\\\",\
             \\\"binding_name_override\\\":\\\"#visible\\\"}}]"
        )
    });
    format!(
        "{{\\\"{name}\\\":{{\\\"type\\\":\\\"custom\\\",\\\"renderer\\\":\\\"cinnabar_rounded_rectangle\\\",\
         \\\"size\\\":[\\\"100%\\\",\\\"100%\\\"],\\\"color\\\":[{color}],\\\"radius\\\":{radius}{bindings}}}}}"
    )
}

/// A one-line label inside a button. Text starting with `#` is a host binding.
fn caption(name: &str, text: &str, width: u32, x: i32, align: &str, color: &str) -> String {
    let bindings = if text.starts_with('#') {
        format!(",\\\"bindings\\\":[{{\\\"binding_type\\\":\\\"global\\\",\\\"binding_name\\\":\\\"{text}\\\"}}]")
    } else {
        String::new()
    };
    format!(
        "{{\\\"{name}\\\":{{\\\"type\\\":\\\"label\\\",\\\"size\\\":[{width},10],\\\"offset\\\":[{x},4],\
         \\\"text\\\":\\\"{}\\\",\\\"color\\\":[{color},1],\\\"text_alignment\\\":\\\"{align}\\\",\
         \\\"anchor_from\\\":\\\"top_left\\\",\\\"anchor_to\\\":\\\"top_left\\\"{bindings}}}}}",
        escape(&escape(text))
    )
}

/// A button routed to the declared control at `index`; sliders read the press position too.
fn button(index: usize, x: i32, y: i32, width: u32, inner: &[String]) -> String {
    format!(
        "{{\\\"control{index}\\\":{{\\\"type\\\":\\\"button\\\",\\\"size\\\":[{width},{BUTTON_H}],\
         \\\"offset\\\":[{x},{y}],\\\"anchor_from\\\":\\\"top_left\\\",\\\"anchor_to\\\":\\\"top_left\\\",\
         \\\"button_mappings\\\":[{{\\\"from_button_id\\\":\\\"button.menu_select\\\",\
         \\\"to_button_id\\\":\\\"mod.control:{index}\\\",\\\"mapping_type\\\":\\\"pressed\\\"}}],\
         \\\"controls\\\":[{}]}}}}",
        inner.join(",")
    )
}

/// Declared controls and the window's children, built together so indices line up.
struct Builder {
    controls: Vec<String>,
    window: Vec<String>,
    /// Surface bindings, as `"#name":value` JSON members.
    bindings: Vec<String>,
}

impl Builder {
    fn declare(&mut self, control: String) -> usize {
        self.controls.push(control);
        self.controls.len() - 1
    }

    fn plain_button(&mut self, id: &str, text: &str, x: i32, y: i32, width: u32, fill: &str) {
        let index = self.declare(format!(
            "{{\"kind\":\"button\",\"id\":\"{id}\",\"label\":\"{}\"}}",
            escape(text)
        ));
        self.window.push(button(
            index,
            x,
            y,
            width,
            &[
                rounded("fill", fill, 2, None),
                caption("text", text, width, 0, "center", WHITE),
            ],
        ));
    }

    fn keybind(&mut self, id: &str, key: &str, x: i32, y: i32) {
        let index = self.declare(format!(
            "{{\"kind\":\"keybind\",\"id\":\"{id}\",\"label\":\"按鍵\",\"key\":\"{}\",\
             \"capturing\":false}}",
            escape(key)
        ));
        self.window.push(button(
            index,
            x,
            y,
            KEY_W,
            &[
                rounded("fill", KEY_FILL, 2, None),
                caption(
                    "text",
                    &format!("#row_{index}_value"),
                    KEY_W,
                    0,
                    "center",
                    KEY_TEXT,
                ),
            ],
        ));
    }
}

/// The ClickGui: the module list, or the settings page of `state.page`.
pub fn panel_json(state: &State) -> String {
    let mut builder = Builder {
        controls: Vec::new(),
        bindings: Vec::new(),
        window: vec![rounded("background", "0.05,0.05,0.07,0.9", 4, None)],
    };
    let (width, height) = match state.page {
        _ if state.materials => materials_page(state, &mut builder),
        _ if state.browser => browser_page(state, &mut builder),
        None => module_list(state, &mut builder),
        Some(module) => settings_page(state, module, &mut builder),
    };
    let document = format!(
        "{{\\\"namespace\\\":\\\"{NAMESPACE}\\\",\\\"gui\\\":{{\\\"type\\\":\\\"panel\\\",\\\"size\\\":[\\\"100%\\\",\\\"100%\\\"],\
         \\\"controls\\\":[{{\\\"window\\\":{{\\\"type\\\":\\\"panel\\\",\\\"size\\\":[{width},{height}],\
         \\\"controls\\\":[{}]}}}}]}}}}",
        builder.window.join(",")
    );
    format!(
        "{{\"surface\":{},\"controls\":[{}],\"show_gameplay_hud\":true}}",
        surface("gui", &document, &builder.bindings),
        builder.controls.join(",")
    )
}

fn module_list(state: &State, b: &mut Builder) -> (u32, u32) {
    b.window.push(label("title", "HorionRS", ACCENT, "top_middle", (0, 6), 1.0));
    for (column, title) in COLUMNS.iter().enumerate() {
        b.window.push(label(
            &format!("column{column}"),
            title,
            DIM,
            "top_left",
            (column_x(column), 22),
            1.0,
        ));
    }
    let mut rows = [0_u32; COLUMNS.len()];
    for module in MODULES {
        let column = module.column();
        let x = column_x(column);
        let y = 34 + (rows[column] * ROW) as i32;
        rows[column] += 1;
        let fill = if state.enabled(module) { ON } else { OFF };
        b.plain_button(&format!("m.{}", module.id()), module.label(), x, y, MODULE_W, fill);
        b.keybind(
            &format!("k.{}", module.id()),
            &state.keys[module as usize],
            x + (MODULE_W + GAP) as i32,
            y,
        );
        if params::of(module).next().is_some() {
            b.plain_button(
                &format!("s.{}", module.id()),
                ">",
                x + (MODULE_W + GAP + KEY_W + GAP) as i32,
                y,
                GEAR_W,
                KEY_FILL,
            );
        }
    }
    // The menu key sits under the movement modules.
    let x = column_x(1);
    let y = 34 + (rows[1] * ROW) as i32 + 6;
    b.window.push(format!(
        "{{\\\"guikey\\\":{{\\\"type\\\":\\\"label\\\",\\\"size\\\":[{MODULE_W},10],\\\"offset\\\":[{x},{}],\
         \\\"text\\\":\\\"選單按鍵\\\",\\\"color\\\":[0.75,0.75,0.8],\\\"text_alignment\\\":\\\"right\\\",\
         \\\"anchor_from\\\":\\\"top_left\\\",\\\"anchor_to\\\":\\\"top_left\\\"}}}}",
        y + 4
    ));
    b.keybind("k.gui", &state.gui_key, x + (MODULE_W + GAP) as i32, y);
    rows[1] += 1;
    b.window.push(label(
        "hint",
        "按鍵: 點擊後按新鍵, Del 清除, Esc 取消",
        "0.55,0.55,0.6",
        "bottom_middle",
        (0, -4),
        1.0,
    ));
    let height = 34 + rows.into_iter().max().unwrap_or(0) * ROW + 6 + 18;
    (column_x(COLUMNS.len()) as u32, height)
}

fn settings_page(state: &State, module: Module, b: &mut Builder) -> (u32, u32) {
    b.window.push(label(
        "title",
        &format!("{} 設定", module.label()),
        ACCENT,
        "top_middle",
        (0, 6),
        1.0,
    ));
    b.plain_button("back", "< 返回", 10, 4, 44, KEY_FILL);
    let mut y = 26;
    for param in params::of(module) {
        let value = state.values[param.p as usize];
        let id = format!("p.{}", param.key);
        let label_text = escape(param.label);
        let declared = match param.kind {
            params::Kind::Toggle => format!(
                "{{\"kind\":\"toggle\",\"id\":\"{id}\",\"label\":\"{label_text}\",\"value\":{}}}",
                value > 0.5
            ),
            params::Kind::Slider { min, max, step } => format!(
                "{{\"kind\":\"slider\",\"id\":\"{id}\",\"label\":\"{label_text}\",\"value\":{},\
                 \"min\":{min},\"max\":{max},\"step\":{step}}}",
                value.clamp(min, max)
            ),
        };
        let index = b.declare(declared);
        let mut inner = vec![rounded("fill", OFF, 2, None)];
        if param.kind == params::Kind::Toggle {
            inner.push(rounded(
                "on",
                ON,
                2,
                Some(&format!("#row_{index}_toggle_enabled")),
            ));
        } else {
            // A slider row is its own track: press or drag anywhere along it.
            inner.push(rounded("track", "0.3,0.3,0.36,1", 1, None).replace(
                "\\\"size\\\":[\\\"100%\\\",\\\"100%\\\"]",
                "\\\"size\\\":[\\\"100%\\\",2],\\\"offset\\\":[0,13],\\\"anchor_from\\\":\\\"top_left\\\",\
                 \\\"anchor_to\\\":\\\"top_left\\\"",
            ));
        }
        inner.push(caption("name", param.label, 150, 6, "left", WHITE));
        inner.push(caption(
            "value",
            &format!("#row_{index}_value"),
            80,
            (SETTINGS_W - 86) as i32,
            "right",
            KEY_TEXT,
        ));
        b.window.push(button(index, 10, y, SETTINGS_W, &inner));
        y += ROW as i32;
    }
    if module == Module::Schematic {
        y = schematic_controls(state, b, y + 4);
    }
    (SETTINGS_W + 20, y as u32 + 8)
}

/// Placement, turn, mirror and save buttons, then the way into the file browser.
fn schematic_controls(state: &State, b: &mut Builder, mut y: i32) -> i32 {
    let s = &state.schematic;
    let third = (SETTINGS_W - 2 * GAP) / 3;
    let thirds = |i: u32| 10 + (i * (third + GAP)) as i32;
    b.plain_button("sc.refresh", "重新整理清單", thirds(0), y, third, KEY_FILL);
    b.plain_button("sc.here", "放在腳下", thirds(1), y, third, KEY_FILL);
    b.plain_button("sc.unload", "卸載", thirds(2), y, third, KEY_FILL);
    y += ROW as i32;
    let sixth = (SETTINGS_W - 5 * GAP) / 6;
    for (i, (id, text)) in [
        ("sc.x-", "X-"),
        ("sc.x+", "X+"),
        ("sc.y-", "Y-"),
        ("sc.y+", "Y+"),
        ("sc.z-", "Z-"),
        ("sc.z+", "Z+"),
    ]
    .into_iter()
    .enumerate()
    {
        let x = 10 + (i as u32 * (sixth + GAP)) as i32;
        b.plain_button(id, text, x, y, sixth, KEY_FILL);
    }
    y += ROW as i32;
    let transform = s.placement.transform;
    let half = (SETTINGS_W - GAP) / 2;
    b.plain_button(
        "sc.rot",
        &format!("旋轉 {}°", u32::from(transform.turns) * 90),
        10,
        y,
        half,
        KEY_FILL,
    );
    let mirror = if transform.mirror { ON } else { KEY_FILL };
    b.plain_button("sc.mir", "鏡像 X", 10 + (half + GAP) as i32, y, half, mirror);
    y += ROW as i32;
    b.plain_button("sc.c1", "角落 1 (腳下)", thirds(0), y, third, KEY_FILL);
    b.plain_button("sc.c2", "角落 2 (腳下)", thirds(1), y, third, KEY_FILL);
    b.plain_button("sc.save", "儲存選取範圍", thirds(2), y, third, KEY_FILL);
    y += ROW as i32;
    let half = (SETTINGS_W - GAP) / 2;
    b.plain_button("br.open", "開啟投影檔案 (M)", 10, y, half, ON);
    b.plain_button("mat.open", "材料清單 (Ctrl+M)", 10 + (half + GAP) as i32, y, half, ON);
    y + ROW as i32
}

/// The schematic file browser (key M): status, folders, then files of the browsed folder.
fn browser_page(state: &State, b: &mut Builder) -> (u32, u32) {
    /// Entries listed; more would outgrow the window.
    const MAX_ENTRIES: usize = 16;
    let s = &state.schematic;
    b.window.push(label("title", "投影檔案", ACCENT, "top_middle", (0, 6), 1.0));
    b.plain_button("back", "< 設定", 10, 4, 44, KEY_FILL);
    let mut y = 24;
    let place = format!("schematics/{}", s.dir);
    b.window.push(label("dir", &place, DIM, "top_left", (10, y), 1.0));
    y += 12;
    if let Some(message) = &s.message {
        b.window.push(label("status", message, KEY_TEXT, "top_left", (10, y), 1.0));
        y += 12;
    }
    let half = (SETTINGS_W - GAP) / 2;
    b.plain_button("sc.refresh", "重新整理", 10, y, half, KEY_FILL);
    b.plain_button("sc.unload", "卸載投影", 10 + (half + GAP) as i32, y, half, KEY_FILL);
    y += ROW as i32 + 2;
    if !s.dir.is_empty() {
        b.plain_button("br.up", "..  上一層", 10, y, SETTINGS_W, KEY_FILL);
        y += ROW as i32;
    }
    let folders = s.folders.iter().enumerate().map(|(i, f)| (format!("br.d.{i}"), f, true));
    let files = s.files.iter().enumerate().map(|(i, f)| (format!("sc.f.{i}"), f, false));
    let entries: Vec<_> = folders.chain(files).collect();
    for (id, path, folder) in entries.iter().take(MAX_ENTRIES) {
        let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or(path);
        let (text, fill) = if *folder {
            (format!("[{name}]"), KEY_FILL)
        } else if **path == s.placement.file {
            (name.to_owned(), ON)
        } else {
            (name.to_owned(), OFF)
        };
        b.plain_button(id, &text, 10, y, SETTINGS_W, fill);
        y += ROW as i32;
    }
    if entries.len() > MAX_ENTRIES {
        let more = format!("…還有 {} 個", entries.len() - MAX_ENTRIES);
        b.window.push(label("more", &more, DIM, "top_left", (10, y), 1.0));
        y += 12;
    }
    if entries.is_empty() {
        b.window.push(label("empty", "(空的)", DIM, "top_left", (10, y), 1.0));
        y += 12;
    }
    b.window.push(label("hint", "點檔案 = 載入到腳下", DIM, "top_left", (10, y + 2), 1.0));
    (SETTINGS_W + 20, y as u32 + 20)
}

/// Left edge of a column inside the window; the column past the last gives the window width.
fn column_x(column: usize) -> i32 {
    10 + column as i32 * (COLUMN_W as i32 + 10)
}

/// Height of a material list row, room for its item icon.
const MATERIAL_ROW_H: i32 = 15;

/// An item icon drawn by the host from the item identifier (without `minecraft:`).
fn item_icon(b: &mut Builder, n: usize, item: &str, x: i32, y: i32) {
    let binding = format!("#mat_icon_{n}");
    b.window.push(format!(
        "{{\\\"icon{n}\\\":{{\\\"type\\\":\\\"custom\\\",\\\"renderer\\\":\\\"inventory_item_renderer\\\",\
         \\\"size\\\":[13,13],\\\"anchor_from\\\":\\\"top_left\\\",\\\"anchor_to\\\":\\\"top_left\\\",\
         \\\"offset\\\":[{x},{y}],\\\"bindings\\\":[{{\\\"binding_name\\\":\\\"{binding}\\\",\
         \\\"binding_name_override\\\":\\\"#item_renderer_data\\\"}}]}}}}"
    ));
    b.bindings.push(format!(
        "\"{binding}\":{{\"item\":{{\"identifier\":\"minecraft:{}\",\"metadata\":0}}}}",
        escape(item)
    ));
}

/// Rows per material list page.
pub const MATERIAL_ROWS: usize = 16;

/// The material list (Ctrl+M): per item, the total, what is still missing and what you carry.
fn materials_page(state: &State, b: &mut Builder) -> (u32, u32) {
    const ROWS: usize = MATERIAL_ROWS;
    const WIDTH: u32 = 300;
    const GREEN: &str = "0.45,0.95,0.45";
    const RED: &str = "1,0.5,0.45";
    let s = &state.schematic;
    b.window.push(label("title", "材料清單", ACCENT, "top_middle", (0, 6), 1.0));
    b.plain_button("back", "< 設定", 10, 4, 44, KEY_FILL);
    let mut y = 24;
    if !s.loaded() {
        b.window.push(label("none", "還沒有載入投影 (按 M 開啟檔案)", DIM, "top_left", (10, y), 1.0));
        return (WIDTH + 20, y as u32 + 24);
    }
    let all = s.materials();
    let done = all.iter().filter(|m| m.missing == 0).count();
    let summary = format!("{} 種材料，已完成 {done} 種", all.len());
    b.window.push(label("summary", &summary, DIM, "top_left", (10, y), 1.0));
    y += 12;
    let hide = if state.materials_hide_done { ON } else { KEY_FILL };
    b.plain_button("mat.done", "隱藏已完成", 10, y, 90, hide);
    let shown: Vec<_> = all
        .iter()
        .filter(|m| !state.materials_hide_done || m.missing > 0)
        .collect();
    let pages = shown.len().div_ceil(ROWS).max(1);
    let page = state.materials_page.min(pages - 1);
    b.plain_button("mat.prev", "<", (WIDTH - 90) as i32, y, 24, KEY_FILL);
    let pager = format!("{}/{pages}", page + 1);
    b.window.push(label("pager", &pager, WHITE, "top_left", ((WIDTH - 58) as i32, y + 3), 1.0));
    b.plain_button("mat.next", ">", (WIDTH - 14) as i32, y, 24, KEY_FILL);
    y += ROW as i32 + 2;
    let columns = [("物品", 10), ("需要", 150), ("缺少", 205), ("背包", 260)];
    for (i, (text, x)) in columns.into_iter().enumerate() {
        b.window.push(label(&format!("h{i}"), text, ACCENT, "top_left", (x, y), 1.0));
    }
    y += 13;
    for (row, m) in shown.iter().skip(page * ROWS).take(ROWS).enumerate() {
        // Green: nothing left to place, or your inventory covers it. Red: you are short.
        let color = if m.missing == 0 || m.short() == 0 { GREEN } else { RED };
        // A language key label shows the game's own name in the player's language.
        let name = match materials::name_key(&m.item) {
            Some(key) => key.to_owned(),
            None if m.item.chars().count() > 20 => {
                format!("{}…", m.item.chars().take(19).collect::<String>())
            }
            None => m.item.clone(),
        };
        item_icon(b, row, &m.item, 10, y - 2);
        let cells = [
            (name, 26, if m.missing == 0 { DIM } else { WHITE }),
            (m.total.to_string(), 150, DIM),
            (m.missing.to_string(), 205, color),
            (m.have.to_string(), 260, color),
        ];
        for (column, (text, x, tint)) in cells.into_iter().enumerate() {
            b.window.push(label(&format!("r{row}c{column}"), &text, tint, "top_left", (x, y), 1.0));
        }
        y += MATERIAL_ROW_H;
    }
    let short: u32 = all.iter().map(|m| m.short()).sum();
    if short > 0 {
        let line = format!("背包還差 {} 個方塊", short);
        b.window.push(label("short", &line, RED, "top_left", (10, y + 4), 1.0));
        y += 14;
    }
    (WIDTH + 20, y as u32 + 12)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_icons_bind_their_item_in_valid_json() {
        let mut b = Builder { controls: Vec::new(), window: Vec::new(), bindings: Vec::new() };
        item_icon(&mut b, 0, "hopper", 10, 20);
        let document = format!(
            "{{\\\"namespace\\\":\\\"x\\\",\\\"gui\\\":{{\\\"type\\\":\\\"panel\\\",\\\"controls\\\":[{}]}}}}",
            b.window.join(",")
        );
        let outer: serde_json::Value =
            serde_json::from_str(&surface("gui", &document, &b.bindings)).unwrap();
        let inner: serde_json::Value =
            serde_json::from_str(outer["document"].as_str().unwrap()).unwrap();
        let icon = &inner["gui"]["controls"][0]["icon0"];
        assert_eq!(icon["renderer"], "inventory_item_renderer");
        assert_eq!(icon["bindings"][0]["binding_name"], "#mat_icon_0");
        assert_eq!(outer["bindings"]["#mat_icon_0"]["item"]["identifier"], "minecraft:hopper");
    }
}
