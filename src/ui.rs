//! JSON-UI documents for the HUD layer and the ClickGui panel.
//!
//! Both are rebuilt as whole documents when their content changes; they are a few
//! kilobytes, far below the surface limits.

use crate::{MODULES, Module};

const NAMESPACE: &str = "horionrs";
const ROW: u32 = 18;
const BUTTON: (u32, u32) = (120, 16);
const COLUMNS: [&str; 2] = ["Visual", "Movement"];

/// Escapes text for a JSON string literal.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// Wraps a document as the surface record the host expects: the document travels as a string.
fn surface(root: &str, document: &str) -> String {
    format!(
        "{{\"screen\":\"{NAMESPACE}.{root}\",\"document\":\"{}\",\"bindings\":{{}}}}",
        escape(document)
    )
}

fn label(name: &str, text: &str, color: [f32; 3], anchor: &str, offset: (i32, i32)) -> String {
    format!(
        "{{\"{name}\":{{\"type\":\"label\",\"text\":\"{}\",\"color\":[{},{},{}],\"shadow\":true,\
         \"anchor_from\":\"{anchor}\",\"anchor_to\":\"{anchor}\",\"offset\":[{},{}]}}}}",
        escape(text),
        color[0],
        color[1],
        color[2],
        offset.0,
        offset.1
    )
}

/// Watermark, position and timings on the left; the enabled modules on the right.
pub fn hud_json(
    on: &[bool; MODULES.len()],
    feet: Option<(f32, f32, f32)>,
    fps: Option<f32>,
    ping: Option<u32>,
    problem: Option<&str>,
) -> String {
    let mut controls = vec![label(
        "watermark",
        "HorionRS",
        [0.3, 0.8, 1.0],
        "top_left",
        (2, 2),
    )];
    let mut left = Vec::new();
    if let Some((x, y, z)) = feet {
        left.push(format!("XYZ: {x:.1} {y:.1} {z:.1}"));
    }
    let mut timings = String::new();
    if let Some(fps) = fps {
        timings.push_str(&format!("FPS: {fps:.0}"));
    }
    if let Some(ping) = ping {
        if !timings.is_empty() {
            timings.push_str("  ");
        }
        timings.push_str(&format!("Ping: {ping}ms"));
    }
    if !timings.is_empty() {
        left.push(timings);
    }
    for (row, text) in left.iter().enumerate() {
        controls.push(label(
            &format!("left{row}"),
            text,
            [1.0, 1.0, 1.0],
            "top_left",
            (2, 14 + row as i32 * 10),
        ));
    }
    if let Some(problem) = problem {
        controls.push(label(
            "problem",
            problem,
            [1.0, 0.35, 0.35],
            "top_left",
            (2, 14 + left.len() as i32 * 10),
        ));
    }
    let mut enabled: Vec<Module> = MODULES
        .into_iter()
        .filter(|m| on[*m as usize] && *m != Module::Hud)
        .collect();
    enabled.sort_by_key(|m| std::cmp::Reverse(m.label().len()));
    for (row, module) in enabled.iter().enumerate() {
        controls.push(label(
            &format!("module{row}"),
            module.label(),
            [0.3, 0.8, 1.0],
            "top_right",
            (-2, 2 + row as i32 * 10),
        ));
    }
    hud_surface(&controls)
}

/// Only the refused-call line, for when the HUD module is off.
pub fn problem_json(problem: &str) -> String {
    hud_surface(&[label(
        "problem",
        problem,
        [1.0, 0.35, 0.35],
        "top_left",
        (2, 2),
    )])
}

fn hud_surface(controls: &[String]) -> String {
    let document = format!(
        "{{\"namespace\":\"{NAMESPACE}\",\"hud\":{{\"type\":\"panel\",\"size\":[\"100%\",\"100%\"],\
         \"controls\":[{}]}}}}",
        controls.join(",")
    );
    surface("hud", &document)
}

fn rounded(name: &str, color: [f32; 4], radius: u32) -> String {
    format!(
        "{{\"{name}\":{{\"type\":\"custom\",\"renderer\":\"cinnabar_rounded_rectangle\",\
         \"size\":[\"100%\",\"100%\"],\"color\":[{},{},{},{}],\"radius\":{radius}}}}}",
        color[0], color[1], color[2], color[3]
    )
}

/// The ClickGui: one button control per module, in `MODULES` order, in two columns.
pub fn panel_json(on: &[bool; MODULES.len()]) -> String {
    let mut rows = [0_u32; COLUMNS.len()];
    let mut window = vec![
        rounded("background", [0.05, 0.05, 0.07, 0.88], 4),
        label("title", "HorionRS", [0.3, 0.8, 1.0], "top_middle", (0, 6)),
    ];
    for (column, title) in COLUMNS.iter().enumerate() {
        window.push(label(
            &format!("column{column}"),
            title,
            [0.75, 0.75, 0.8],
            "top_left",
            (column_x(column), 22),
        ));
    }
    let mut controls = Vec::new();
    for (index, module) in MODULES.into_iter().enumerate() {
        let column = module.column();
        let y = 34 + rows[column] * ROW;
        rows[column] += 1;
        let fill = if on[index] {
            [0.15, 0.55, 0.85, 1.0]
        } else {
            [0.16, 0.16, 0.2, 1.0]
        };
        window.push(format!(
            "{{\"module{index}\":{{\"type\":\"button\",\"size\":[{w},{h}],\"offset\":[{x},{y}],\
             \"anchor_from\":\"top_left\",\"anchor_to\":\"top_left\",\"button_mappings\":[{{\
             \"from_button_id\":\"button.menu_select\",\"to_button_id\":\"mod.control:{index}\",\
             \"mapping_type\":\"pressed\"}}],\"controls\":[{fill},{{\"text\":{{\"type\":\"label\",\
             \"size\":[{w},10],\"offset\":[0,4],\"text\":\"{text}\",\"color\":[1,1,1,1],\
             \"text_alignment\":\"center\",\"anchor_from\":\"top_left\",\"anchor_to\":\"top_left\"\
             }}}}]}}}}",
            w = BUTTON.0,
            h = BUTTON.1,
            x = column_x(column),
            fill = rounded("fill", fill, 2),
            text = module.label(),
        ));
        controls.push(format!(
            "{{\"kind\":\"button\",\"id\":\"{}\",\"label\":\"{}\"}}",
            module.id(),
            module.label()
        ));
    }
    let height = 34 + rows.into_iter().max().unwrap_or(0) * ROW + 8;
    let width = column_x(COLUMNS.len()) as u32;
    let document = format!(
        "{{\"namespace\":\"{NAMESPACE}\",\"gui\":{{\"type\":\"panel\",\"size\":[\"100%\",\"100%\"],\
         \"controls\":[{{\"window\":{{\"type\":\"panel\",\"size\":[{width},{height}],\
         \"controls\":[{}]}}}}]}}}}",
        window.join(",")
    );
    format!(
        "{{\"surface\":{},\"controls\":[{}],\"show_gameplay_hud\":true}}",
        surface("gui", &document),
        controls.join(",")
    )
}

/// Left edge of a column inside the window; the column past the last gives the window width.
fn column_x(column: usize) -> i32 {
    10 + column as i32 * (BUTTON.0 as i32 + 10)
}
