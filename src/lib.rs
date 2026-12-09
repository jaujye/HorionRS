//! HorionRS: Horion-style utility modules as one Cinnabar personal mod.
//!
//! Everything here goes through Cinnabar's granted mod API. A module whose grant
//! the player has not given simply does nothing; denied calls are reported on the
//! HUD instead of trapping. Jetpack and Render publish cues that the HorionRS fork
//! of the client reads; an unmodified client ignores them.

mod draw;
mod params;
mod schematic;
mod ui;

use mod_api::bindings::{
    Guest,
    cinnabar::extension::{
        environment, events, gameplay, hud, input, panel, player_state,
        presentation::{
            self, ActorSelector, Annotation, AnnotationPosition, NametagRule, NametagStyle,
            NametagVisibility, TextSpan,
        },
        render::{self, PassSpec, Rgba},
        settings,
    },
};
pub use params::P;
use std::cell::RefCell;

/// A toggleable module. The discriminant indexes `State::on` and `State::keys`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Module {
    Esp,
    Tracers,
    ChestEsp,
    NameTags,
    Hud,
    ChunkBorders,
    FullBright,
    RainbowSky,
    Render,
    Outline,
    AutoSprint,
    AutoSneak,
    Bhop,
    Jetpack,
    Schematic,
}

pub const MODULES: [Module; 15] = [
    Module::Esp,
    Module::Tracers,
    Module::ChestEsp,
    Module::NameTags,
    Module::Hud,
    Module::ChunkBorders,
    Module::FullBright,
    Module::RainbowSky,
    Module::Render,
    Module::Outline,
    Module::AutoSprint,
    Module::AutoSneak,
    Module::Bhop,
    Module::Jetpack,
    Module::Schematic,
];

impl Module {
    /// Stable identifier used for panel control ids and the settings file.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Esp => "esp",
            Self::Tracers => "tracers",
            Self::ChestEsp => "chestesp",
            Self::NameTags => "nametags",
            Self::Hud => "hud",
            Self::ChunkBorders => "chunkborders",
            Self::FullBright => "fullbright",
            Self::RainbowSky => "rainbowsky",
            Self::Render => "render",
            Self::Outline => "outline",
            Self::AutoSprint => "autosprint",
            Self::AutoSneak => "autosneak",
            Self::Bhop => "bhop",
            Self::Jetpack => "jetpack",
            Self::Schematic => "schematic",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Esp => "玩家透視",
            Self::Tracers => "追蹤線",
            Self::ChestEsp => "箱子透視",
            Self::NameTags => "名牌強化",
            Self::Hud => "資訊顯示",
            Self::ChunkBorders => "區塊邊界",
            Self::FullBright => "全亮",
            Self::RainbowSky => "彩虹天空",
            Self::Render => "渲染控制",
            Self::Outline => "方塊外框",
            Self::AutoSprint => "自動疾跑",
            Self::AutoSneak => "自動潛行",
            Self::Bhop => "連跳",
            Self::Jetpack => "噴射背包",
            Self::Schematic => "投影",
        }
    }

    /// Panel column: 0 is Visual, 1 is Movement.
    pub const fn column(self) -> usize {
        match self {
            Self::AutoSprint | Self::AutoSneak | Self::Bhop | Self::Jetpack => 1,
            _ => 0,
        }
    }

    /// Key bound by default; every other module starts unbound.
    const fn default_key(self) -> &'static str {
        match self {
            Self::Jetpack => "KeyF",
            _ => "",
        }
    }

    fn from_id(id: &str) -> Option<Self> {
        MODULES.into_iter().find(|m| m.id() == id)
    }
}

const DEFAULT_GUI_KEY: &str = "Insert";
/// Seconds between refreshes of HUD text and nametag annotations.
const TEXT_INTERVAL: f32 = 0.2;
/// Settings are written at most this often while a slider is dragged.
const SAVE_DELAY: f32 = 0.5;
const RAINBOW_PASS: &str = "horionrs_rainbow";
/// Cue names the HorionRS client fork reads.
const JETPACK_CUE: &str = "horionrs.jetpack";
const RENDER_CUE: &str = "horionrs.render";
/// Recolours pixels the scene left at a depth clear value, which is where the sky shows.
/// `param(0)` is the hue speed and `param(1)` the tint strength.
const RAINBOW_SOURCE: &str = "fn effect(uv: vec2<f32>) -> vec3<f32> {
    let base = scene(uv);
    let z = depth(uv);
    let sky = z <= 0.0 || z >= 1.0;
    let hue = fract(uv.x * 0.6 + uv.y * 0.4 + seconds() * param(0));
    let k = vec3<f32>(0.0, 2.0 / 3.0, 1.0 / 3.0);
    let rainbow = clamp(abs(fract(vec3<f32>(hue) + k) * 6.0 - vec3<f32>(3.0)) - vec3<f32>(1.0),
        vec3<f32>(0.0), vec3<f32>(1.0));
    let tinted = mix(base, rainbow * (0.35 + luminance(base)), param(1));
    return select(base, tinted, sky);
}";

/// What a keybind capture assigns to.
#[derive(Clone, Copy, PartialEq)]
enum Target {
    Gui,
    Module(Module),
}

impl Target {
    fn control_id(self) -> String {
        match self {
            Self::Gui => "k.gui".to_owned(),
            Self::Module(module) => format!("k.{}", module.id()),
        }
    }
}

pub struct State {
    pub on: [bool; MODULES.len()],
    pub keys: [String; MODULES.len()],
    pub gui_key: String,
    pub values: [f32; params::COUNT],
    /// The open settings page; none is the module list.
    pub page: Option<Module>,
    /// The schematic file browser (key M) replaces the panel page while open.
    pub browser: bool,
    /// The material list replaces the panel page while open.
    pub materials: bool,
    /// Page of the material list, and whether finished materials are hidden.
    pub materials_page: usize,
    pub materials_hide_done: bool,
    /// Seconds until the open material list is rebuilt with fresh counts.
    materials_timer: f32,
    /// Counts the open material list was built with.
    materials_signature: Vec<(u32, u32)>,
    /// The schematic message the panel was last built with, to rebuild when it changes.
    shown_message: Option<String>,
    capture: Option<Target>,
    /// The panel document needs rebuilding.
    dirty_panel: bool,
    /// Retained outputs (passes, overrides, nametag policy) need publishing again.
    dirty_outputs: bool,
    settings_dirty: bool,
    save_timer: f32,
    /// Session and dimension the retained world output belongs to.
    scope: Option<(u64, i32)>,
    pub geometry: Option<draw::Geometry>,
    rainbow_registered: bool,
    text_timer: f32,
    hud_text: String,
    /// Seconds since load, for animated colours.
    pub clock: f32,
    pub counts: Option<draw::ChunkCounts>,
    pub schematic: schematic::Schematic,
    /// The first refused host call, shown on the HUD so a missing grant is visible.
    pub problem: Option<String>,
}

impl State {
    const fn new() -> Self {
        let mut on = [false; MODULES.len()];
        on[Module::Hud as usize] = true;
        Self {
            on,
            keys: [const { String::new() }; MODULES.len()],
            gui_key: String::new(),
            values: params::defaults(),
            page: None,
            browser: false,
            materials: false,
            materials_page: 0,
            materials_hide_done: false,
            materials_timer: 0.0,
            materials_signature: Vec::new(),
            shown_message: None,
            capture: None,
            dirty_panel: true,
            dirty_outputs: true,
            settings_dirty: false,
            save_timer: 0.0,
            scope: None,
            geometry: None,
            rainbow_registered: false,
            text_timer: TEXT_INTERVAL,
            hud_text: String::new(),
            clock: 0.0,
            counts: None,
            schematic: schematic::Schematic::new(),
            problem: None,
        }
    }

    pub fn enabled(&self, module: Module) -> bool {
        self.on[module as usize]
    }

    pub fn value(&self, p: P) -> f32 {
        self.values[p as usize]
    }

    pub fn flag(&self, p: P) -> bool {
        self.value(p) > 0.5
    }

    /// Remembers the first refused call; later ones are usually the same missing grant.
    pub fn note<T, E: std::fmt::Debug>(&mut self, what: &str, result: Result<T, E>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                if self.problem.is_none() {
                    let text: String = format!("錯誤 {what}: {error:?}")
                        .chars()
                        .filter(|c| !c.is_control() && *c != '"' && *c != '\\')
                        .take(96)
                        .collect();
                    self.problem = Some(text);
                }
                None
            }
        }
    }

    fn toggle(&mut self, module: Module) {
        let slot = &mut self.on[module as usize];
        *slot = !*slot;
        self.problem = None;
        self.dirty_panel = true;
        self.dirty_outputs = true;
        self.mark_settings();
    }

    fn mark_settings(&mut self) {
        if !self.settings_dirty {
            self.settings_dirty = true;
            self.save_timer = SAVE_DELAY;
        }
    }
}

thread_local! {
    static STATE: RefCell<State> = const { RefCell::new(State::new()) };
}

struct HorionRs;

impl Guest for HorionRs {
    fn init() {
        STATE.with_borrow_mut(|state| {
            state.gui_key = DEFAULT_GUI_KEY.to_owned();
            for module in MODULES {
                state.keys[module as usize] = module.default_key().to_owned();
            }
            if let Ok(stored) = settings::load() {
                load_settings(state, &stored);
            }
            let spec = PassSpec {
                name: RAINBOW_PASS.into(),
                order: 0,
                source: RAINBOW_SOURCE.into(),
                depth: true,
            };
            state.rainbow_registered = render::register_pass(&spec).is_ok();
            if state.rainbow_registered {
                let _ = render::update_pass(RAINBOW_PASS, false, &[]);
            }
        });
    }

    fn frame() {
        STATE.with_borrow_mut(frame);
    }
}

fn frame(state: &mut State) {
    let controls = input::read_controls().ok();
    let seconds = controls.as_ref().map_or(1.0 / 60.0, |c| c.seconds);
    state.clock += seconds;
    if let Some(controls) = &controls {
        handle_input(state, controls);
    }
    emit_cues(state);

    let world = player_state::read_world().ok().flatten();
    let scope = world.as_ref().map(|w| (w.session, w.dimension));
    if scope != state.scope {
        // A new session or dimension drops world drawing handles and retained world policy.
        state.scope = scope;
        state.geometry = None;
        state.dirty_outputs = true;
        state.schematic.scope_changed();
    }

    if state.settings_dirty {
        state.save_timer -= seconds;
        if state.save_timer <= 0.0 {
            let saved = settings::save(&save_settings(state));
            state.note("settings", saved);
            state.settings_dirty = false;
        }
    }
    if state.materials {
        // Counts change as blocks are placed and items picked up: refresh the open list.
        state.materials_timer -= seconds;
        if state.materials_timer <= 0.0 {
            state.materials_timer = MATERIALS_REFRESH;
            // Rebuild only when a count changed.
            let signature: Vec<(u32, u32)> = state
                .schematic
                .materials()
                .iter()
                .map(|m| (m.missing, m.have))
                .collect();
            if signature != state.materials_signature {
                state.materials_signature = signature;
                state.dirty_panel = true;
            }
        }
    }
    if state.browser && state.shown_message != state.schematic.message {
        // The browser shows load progress and errors; keep it current.
        state.shown_message.clone_from(&state.schematic.message);
        state.dirty_panel = true;
    }
    if state.dirty_panel {
        // Rebuilding the panel is the heaviest work; give it a frame of its own so it never
        // shares a fuel allowance with drawing and HUD text.
        publish_panel(state);
        state.dirty_panel = false;
        state.text_timer = TEXT_INTERVAL;
        // The schematic's draws expire with each callback: keep them on screen this frame.
        if state.enabled(Module::Schematic) {
            schematic::resubmit();
        }
        return;
    }
    if state.dirty_outputs {
        publish_outputs(state);
        state.dirty_outputs = false;
    }

    let gameplay_frame = gameplay::read_frame().ok().flatten();
    let counting_actors = state.enabled(Module::ChunkBorders)
        && state.flag(P::CountOn)
        && (state.flag(P::CountEntities) || state.flag(P::CountItems) || state.flag(P::CountPlayers));
    let wants_actors = state.enabled(Module::Esp)
        || state.enabled(Module::Tracers)
        || state.enabled(Module::NameTags)
        || counting_actors;
    let actors = if wants_actors && world.is_some() {
        let read = player_state::read_actors_limited(64);
        state.note("actors", read).unwrap_or_default()
    } else {
        Vec::new()
    };
    let local = world.as_ref().map_or(0, |w| w.runtime_id);

    let schematic_on = state.enabled(Module::Schematic);
    // Parsing a whole file takes most of a frame's fuel: that frame the schematic goes first
    // and the other world drawing waits a frame (its retained output stays on screen).
    let parse_frame = schematic_on && state.schematic.wants_whole_frame();
    if let Some(world) = world.as_ref().filter(|_| !parse_frame) {
        draw::world(state, world, gameplay_frame.as_ref(), &actors, local);
    }
    if let Some(world) = world.as_ref().filter(|_| schematic_on) {
        let held = controls.as_ref().map_or(&[][..], |c| c.keys_held.as_slice());
        schematic::frame(state, world.dimension, world.position, gameplay_frame.is_some(), held);
    }
    // Runs with the module off too, so the wheel claim is released.
    let held = controls.as_ref().map_or(&[][..], |c| c.keys_held.as_slice());
    if state.schematic.wheel_nudge(schematic_on && gameplay_frame.is_some(), held) {
        state.mark_settings();
    }
    movement(state, gameplay_frame.is_some());

    state.text_timer += seconds;
    if state.text_timer >= TEXT_INTERVAL {
        state.text_timer = 0.0;
        if state.enabled(Module::NameTags) {
            annotate(state, &actors, world.as_ref().map(|w| w.position), local);
        }
        refresh_hud(state, world.as_ref().map(|w| w.position));
    }
}

/// Panel key, keybind capture, module keybinds and panel control events.
fn handle_input(state: &mut State, controls: &input::Controls) {
    if let Some(target) = state.capture {
        if let Some(key) = controls
            .keys_pressed
            .iter()
            .find(|key| !key.starts_with("Mouse"))
        {
            let assigned = match key.as_str() {
                "Escape" => None,
                "Delete" | "Backspace" => Some(String::new()),
                other => Some(other.to_owned()),
            };
            finish_capture(state, target, assigned);
        }
    } else if !input::read_native_editing().unwrap_or(false) {
        if controls.keys_pressed.iter().any(|key| *key == state.gui_key) {
            if state.browser || state.materials {
                // The ClickGui key always opens the module list, not a leftover page.
                state.browser = false;
                state.materials = false;
                state.dirty_panel = true;
            }
            let result = panel::toggle();
            state.note("panel", result);
        }
        if !controls.panel_open && controls.gameplay {
            let ctrl = controls.keys_held.iter().any(|k| k == "ControlLeft");
            if controls.keys_pressed.iter().any(|k| k == BROWSER_KEY) {
                // M opens the file browser, Ctrl+M the material list.
                if ctrl {
                    open_materials(state);
                } else {
                    open_browser(state);
                }
            }
            if ctrl && state.enabled(Module::Schematic) && state.schematic.loaded() {
                // Ctrl+R turns the schematic 90°, Ctrl+G mirrors it (T would open chat).
                for (key, action) in [("KeyR", "rot"), ("KeyG", "mir")] {
                    if controls.keys_pressed.iter().any(|k| k == key) {
                        schematic_action(state, action);
                    }
                }
            }
            for module in MODULES {
                let key = &state.keys[module as usize];
                if !key.is_empty() && controls.keys_pressed.iter().any(|k| k == key) {
                    state.toggle(module);
                }
            }
        }
    }
    for event in &controls.events {
        handle_event(state, &event.id, event.value);
    }
}

fn handle_event(state: &mut State, id: &str, value: f32) {
    if id == "back" && state.materials {
        state.materials = false;
        state.page = Some(Module::Schematic);
        state.dirty_panel = true;
    } else if id == "mat.open" {
        open_materials(state);
    } else if id == "mat.prev" || id == "mat.next" {
        let rows = state
            .schematic
            .materials()
            .iter()
            .filter(|m| !state.materials_hide_done || m.missing > 0)
            .count();
        let last = rows.div_ceil(ui::MATERIAL_ROWS).max(1) - 1;
        let page = state.materials_page.min(last);
        state.materials_page = if id == "mat.next" { (page + 1).min(last) } else { page.saturating_sub(1) };
        state.dirty_panel = true;
    } else if id == "mat.done" {
        state.materials_hide_done = !state.materials_hide_done;
        state.materials_page = 0;
        state.dirty_panel = true;
    } else if id == "back" && state.browser {
        state.browser = false;
        state.page = Some(Module::Schematic);
        state.dirty_panel = true;
    } else if id == "br.open" {
        open_browser(state);
    } else if id == "br.up" {
        state.schematic.open_folder(None);
        state.dirty_panel = true;
    } else if let Some(folder) = id
        .strip_prefix("br.d.")
        .and_then(|i| i.parse::<usize>().ok())
        .and_then(|i| state.schematic.folders.get(i).cloned())
    {
        state.schematic.open_folder(Some(&folder));
        state.dirty_panel = true;
    } else if id == "back" {
        state.page = None;
        state.dirty_panel = true;
    } else if id == "k.gui" {
        start_capture(state, Target::Gui);
    } else if let Some(module) = id.strip_prefix("m.").and_then(Module::from_id) {
        state.toggle(module);
    } else if let Some(module) = id.strip_prefix("k.").and_then(Module::from_id) {
        start_capture(state, Target::Module(module));
    } else if let Some(module) = id.strip_prefix("s.").and_then(Module::from_id) {
        if module == Module::Schematic {
            state.schematic.refresh_files();
        }
        state.page = Some(module);
        state.dirty_panel = true;
    } else if let Some(action) = id.strip_prefix("sc.") {
        schematic_action(state, action);
    } else if let Some(param) = id.strip_prefix("p.").and_then(params::by_key) {
        let value = params::sanitize(param, value);
        state.values[param.p as usize] = value;
        // The host re-applies the last panel the mod sent every frame, so echo the new value
        // back or the row snaps to its old one (toggles could never turn back on).
        let value = match param.kind {
            params::Kind::Toggle => (value > 0.5).to_string(),
            params::Kind::Slider { .. } => value.to_string(),
        };
        let patch = format!("{{\"controls\":[{{\"id\":\"{id}\",\"value\":{value}}}]}}");
        let result = panel::update_content(&patch);
        state.note("panel", result);
        state.dirty_outputs = true;
        state.mark_settings();
    }
}

/// Opens the schematic file browser, like Litematica's load menu.
const BROWSER_KEY: &str = "KeyM";

/// Seconds between material list refreshes while it is open.
const MATERIALS_REFRESH: f32 = 1.0;

/// Shows the material list in the panel.
fn open_materials(state: &mut State) {
    state.browser = false;
    state.materials = true;
    state.materials_timer = MATERIALS_REFRESH;
    state.dirty_panel = true;
    let result = panel::open();
    state.note("panel", result);
}

/// Shows the schematic file browser in the panel, turning the module on so a load is drawn.
fn open_browser(state: &mut State) {
    if !state.enabled(Module::Schematic) {
        state.toggle(Module::Schematic);
    }
    state.materials = false;
    state.browser = true;
    state.shown_message.clone_from(&state.schematic.message);
    state.schematic.refresh_files();
    state.dirty_panel = true;
    let result = panel::open();
    state.note("panel", result);
}

/// The schematic page's buttons: file choice, placement, turn and mirror.
fn schematic_action(state: &mut State, action: &str) {
    let feet = || {
        player_state::read_world().ok().flatten().map(|w| {
            let (x, y, z) = w.position;
            (x.floor() as i32, y.floor() as i32, z.floor() as i32)
        })
    };
    let s = &mut state.schematic;
    let mut transform = s.placement.transform;
    match action {
        "refresh" => s.refresh_files(),
        "c1" | "c2" => {
            if let Some(feet) = feet() {
                s.corners[usize::from(action == "c2")] = Some(feet);
            }
        }
        "save" => s.request_save(),
        "unload" => s.unload(),
        "here" => {
            if let Some(feet) = feet() {
                s.place_at(feet);
            }
        }
        "rot" => s.rotate(),
        "mir" => {
            transform.mirror = !transform.mirror;
            s.set_transform(transform);
        }
        _ => {
            let step = |axis: &str| match axis {
                "x-" => Some((-1, 0, 0)),
                "x+" => Some((1, 0, 0)),
                "y-" => Some((0, -1, 0)),
                "y+" => Some((0, 1, 0)),
                "z-" => Some((0, 0, -1)),
                "z+" => Some((0, 0, 1)),
                _ => None,
            };
            if let Some(delta) = step(action) {
                s.shift(delta);
            } else if let Some(file) = action
                .strip_prefix("f.")
                .and_then(|i| i.parse::<usize>().ok())
                .and_then(|i| s.files.get(i).cloned())
            {
                if let Some(feet) = feet() {
                    s.placement.origin = feet;
                }
                s.load(&file);
            }
        }
    }
    if state.browser && action.starts_with("f.") {
        // Like Litematica: pick a file and see it placed at your feet.
        state.browser = false;
        let result = panel::close();
        state.note("panel", result);
    }
    state.dirty_panel = true;
    state.mark_settings();
}

fn start_capture(state: &mut State, target: Target) {
    if let Some(previous) = state.capture {
        finish_capture(state, previous, None);
    }
    state.capture = Some(target);
    let patch = format!(
        "{{\"controls\":[{{\"id\":\"{}\",\"capturing\":true}}],\"capture_key\":true}}",
        target.control_id()
    );
    let result = panel::update_content(&patch);
    state.note("panel", result);
}

/// Ends a capture; `assigned` none keeps the old key and an empty key unbinds.
fn finish_capture(state: &mut State, target: Target, assigned: Option<String>) {
    state.capture = None;
    if let Some(key) = assigned {
        match target {
            // The menu key can never be unbound, or the menu could not be opened again.
            Target::Gui if key.is_empty() => state.gui_key = DEFAULT_GUI_KEY.to_owned(),
            Target::Gui => state.gui_key = key,
            Target::Module(module) => state.keys[module as usize] = key,
        }
        state.mark_settings();
    }
    let key = match target {
        Target::Gui => &state.gui_key,
        Target::Module(module) => &state.keys[module as usize],
    };
    let patch = format!(
        "{{\"controls\":[{{\"id\":\"{}\",\"key\":\"{}\",\"capturing\":false}}],\"capture_key\":false}}",
        target.control_id(),
        ui::escape(key)
    );
    let result = panel::update_content(&patch);
    state.note("panel", result);
}

/// Jetpack and Render state for the client fork, renewed every frame.
fn emit_cues(state: &State) {
    let jetpack = [
        f32::from(u8::from(state.enabled(Module::Jetpack))),
        state.value(P::JetSpeed),
    ];
    let _ = events::emit(JETPACK_CUE, &jetpack);
    if state.enabled(Module::Render) {
        let render = [
            state.value(P::RenParticles),
            state.value(P::RenEntities),
            state.value(P::RenBlockEntities),
            state.value(P::RenItems),
            state.value(P::RenMarkers),
            state.value(P::RenMarkersAlways),
        ];
        let _ = events::emit(RENDER_CUE, &render);
    }
}

fn publish_panel(state: &mut State) {
    // A rebuilt panel starts with no capture in progress.
    state.capture = None;
    let content = panel::set_content(&ui::panel_json(state));
    // Without the controls grant there is no panel; the modules still run from saved settings.
    let _ = content;
}

/// Publishes every output the host retains until replaced.
fn publish_outputs(state: &mut State) {
    let fullbright = environment::set_fullbright(state.enabled(Module::FullBright));
    if state.enabled(Module::FullBright) {
        state.note("fullbright", fullbright);
    }

    if state.rainbow_registered {
        let params = [state.value(P::SkySpeed), state.value(P::SkyStrength)];
        let pass = render::update_pass(RAINBOW_PASS, state.enabled(Module::RainbowSky), &params);
        state.note("rainbowsky", pass);
    } else if state.enabled(Module::RainbowSky) {
        state.note::<(), _>("rainbowsky", Err("render or render_depth grant missing"));
    }

    if state.enabled(Module::NameTags) {
        let style = presentation::set_nametag_style(Some(NametagStyle {
            opacity: 1.0,
            scale: state.value(P::TagScale),
            shadow: true,
            border_width: 1.0,
            text_color: None,
            own_text_color: None,
            border_color: Some(rgba(0.2, 0.8, 1.0, 0.9)),
            background_color: Some(rgba(0.0, 0.0, 0.0, 0.55)),
        }));
        state.note("nametags", style);
        let rules = presentation::set_nametag_rules(&[
            NametagRule {
                actors: ActorSelector::Players,
                hud_hidden: None,
                visibility: NametagVisibility::Shown,
            },
            NametagRule {
                actors: ActorSelector::LocalPlayer,
                hud_hidden: None,
                visibility: NametagVisibility::Native,
            },
        ]);
        state.note("nametags", rules);
    } else {
        let _ = presentation::set_nametag_style(None);
        let _ = presentation::set_nametag_rules(&[]);
        let _ = presentation::set_annotations(&[]);
    }
}

/// Health and distance under each player's nametag.
fn annotate(
    state: &mut State,
    actors: &[player_state::ObservedActor],
    feet: Option<(f32, f32, f32)>,
    local: u64,
) {
    let (show_health, show_distance) = (state.flag(P::TagHealth), state.flag(P::TagDistance));
    let mut annotations = Vec::new();
    for observed in actors {
        let actor = &observed.actor;
        if !actor.player || actor.runtime_id == 0 || actor.runtime_id == local {
            continue;
        }
        if annotations
            .iter()
            .any(|a: &Annotation| a.runtime_id == actor.runtime_id)
        {
            continue;
        }
        let mut spans = Vec::new();
        if let Some(health) = actor.health.filter(|_| show_health) {
            let ratio = observed
                .max_health
                .filter(|max| *max > 0.0)
                .map_or(health / 20.0, |max| health / max)
                .clamp(0.0, 1.0);
            spans.push(TextSpan {
                text: format!("{health:.1} HP"),
                color: rgba(1.0 - ratio, ratio, 0.15, 1.0),
            });
        }
        if let Some(feet) = feet.filter(|_| show_distance) {
            let distance = draw::distance(feet, actor.position);
            spans.push(TextSpan {
                text: format!("{}{distance:.0}m", if spans.is_empty() { "" } else { "  " }),
                color: rgba(0.8, 0.8, 0.8, 1.0),
            });
        }
        if spans.is_empty() {
            continue;
        }
        annotations.push(Annotation {
            runtime_id: actor.runtime_id,
            nametag: spans,
            nametag_position: AnnotationPosition::Below,
            roster: Vec::new(),
            roster_position: AnnotationPosition::After,
        });
    }
    let result = presentation::set_annotations(&annotations);
    state.note("nametags", result);
}

/// Rebuilds the HUD surface when its text changed.
fn refresh_hud(state: &mut State, feet: Option<(f32, f32, f32)>) {
    let fps = (state.enabled(Module::Hud) && state.flag(P::HudFps))
        .then(|| player_state::read_fps().ok().flatten())
        .flatten();
    let ping = (state.enabled(Module::Hud) && state.flag(P::HudPing))
        .then(|| player_state::read_ping().ok().flatten())
        .flatten();
    let text = ui::hud_json(state, feet, fps, ping);
    if text != state.hud_text {
        if hud::set_surface(&text).is_err() {
            // No hud grant: fall back to the ungated single-line label.
            let _ = hud::set_label(
                state
                    .problem
                    .as_deref()
                    .unwrap_or("HorionRS：請授權 hud 與 controls，按 Insert 開啟選單"),
            );
        }
        state.hud_text = text;
    }
}

/// Sprint and sneak holds, and a jump on every landing while moving.
fn movement(state: &mut State, gameplay_owns_input: bool) {
    let bhop = state.enabled(Module::Bhop);
    let sprint = state.enabled(Module::AutoSprint) || (bhop && state.flag(P::BhopSprint));
    let sneak = state.enabled(Module::AutoSneak);
    if !gameplay_owns_input || !(sprint || sneak || bhop) {
        return;
    }
    if sprint || sneak {
        let intents =
            gameplay::set_movement_intents(Some(gameplay::MovementIntents { sprint, sneak }));
        state.note("movement", intents);
    }
    if !bhop {
        return;
    }
    let grounded = matches!(
        gameplay::read_movement(),
        Ok(Some(snapshot)) if snapshot.on_ground && snapshot.eligible
    );
    let moving = matches!(
        gameplay::read_movement_input(),
        Ok(Some(input)) if input.forward.abs() > 0.1 || input.right.abs() > 0.1
    );
    if grounded && moving {
        let jump = gameplay::pulse_jump();
        state.note("bhop", jump);
    }
}

pub fn rgba(r: f32, g: f32, b: f32, a: f32) -> Rgba {
    Rgba { r, g, b, a }
}

/// Reads `{"v":2,"on":[..],"keys":{id:key},"p":{key:value}}`, or the old `{"v":1,"on":[..]}`.
/// Anything unreadable keeps the defaults.
fn load_settings(state: &mut State, stored: &str) {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(stored) else {
        return;
    };
    if !matches!(json["v"].as_u64(), Some(1 | 2)) {
        return;
    }
    if let Some(on) = json["on"].as_array() {
        for module in MODULES {
            state.on[module as usize] = on.iter().any(|id| id.as_str() == Some(module.id()));
        }
    }
    if let Some(keys) = json["keys"].as_object() {
        for (id, key) in keys {
            let Some(key) = key.as_str().filter(|k| k.len() <= 32 && k.is_ascii()) else {
                continue;
            };
            if id == "gui" {
                if !key.is_empty() {
                    state.gui_key = key.to_owned();
                }
            } else if let Some(module) = Module::from_id(id) {
                state.keys[module as usize] = key.to_owned();
            }
        }
    }
    if let Some(schem) = json["schem"].as_object() {
        let placement = &mut state.schematic.placement;
        let coordinate = |i: usize| {
            schem["o"][i]
                .as_i64()
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(0)
        };
        placement.origin = (coordinate(0), coordinate(1), coordinate(2));
        placement.transform.turns = schem["t"].as_u64().unwrap_or(0) as u8 % 4;
        placement.transform.mirror = schem["m"].as_bool().unwrap_or(false);
        if let Some(file) = schem["file"].as_str().filter(|f| !f.is_empty()) {
            state.schematic.load(file);
        }
    }
    if let Some(values) = json["p"].as_object() {
        for (key, value) in values {
            if let (Some(param), Some(value)) = (params::by_key(key), value.as_f64()) {
                state.values[param.p as usize] = params::sanitize(param, value as f32);
            }
        }
    }
}

fn save_settings(state: &State) -> String {
    let on: Vec<String> = MODULES
        .iter()
        .filter(|m| state.enabled(**m))
        .map(|m| format!("\"{}\"", m.id()))
        .collect();
    let mut keys = vec![format!("\"gui\":\"{}\"", ui::escape(&state.gui_key))];
    keys.extend(MODULES.iter().map(|m| {
        format!("\"{}\":\"{}\"", m.id(), ui::escape(&state.keys[*m as usize]))
    }));
    let values: Vec<String> = params::PARAMS
        .iter()
        .map(|p| format!("\"{}\":{}", p.key, state.values[p.p as usize]))
        .collect();
    let placement = &state.schematic.placement;
    let (x, y, z) = placement.origin;
    let schem = format!(
        "{{\"file\":\"{}\",\"o\":[{x},{y},{z}],\"t\":{},\"m\":{}}}",
        ui::escape(&placement.file),
        placement.transform.turns,
        placement.transform.mirror
    );
    format!(
        "{{\"v\":2,\"on\":[{}],\"keys\":{{{}}},\"p\":{{{}}},\"schem\":{schem}}}",
        on.join(","),
        keys.join(","),
        values.join(",")
    )
}

mod_api::bindings::export!(HorionRs with_types_in mod_api::bindings);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        let mut state = State::new();
        state.gui_key = "KeyG".into();
        state.keys[Module::Esp as usize] = "KeyX".into();
        state.on[Module::Jetpack as usize] = true;
        state.values[P::JetSpeed as usize] = 1.5;
        let saved = save_settings(&state);
        let mut loaded = State::new();
        load_settings(&mut loaded, &saved);
        assert_eq!(loaded.gui_key, "KeyG");
        assert_eq!(loaded.keys[Module::Esp as usize], "KeyX");
        assert!(loaded.enabled(Module::Jetpack));
        assert!(loaded.enabled(Module::Hud));
        assert_eq!(loaded.value(P::JetSpeed), 1.5);
    }

    #[test]
    fn old_settings_keep_their_modules() {
        let mut state = State::new();
        load_settings(&mut state, r#"{"v":1,"on":["esp","bhop"]}"#);
        assert!(state.enabled(Module::Esp) && state.enabled(Module::Bhop));
        assert!(!state.enabled(Module::Hud));
    }
}
