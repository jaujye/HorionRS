//! HorionRS: Horion-style utility modules as one Cinnabar personal mod.
//!
//! Everything here goes through Cinnabar's granted mod API. A module whose grant
//! the player has not given simply does nothing; denied calls are reported on the
//! HUD instead of trapping.

mod draw;
mod ui;

use mod_api::bindings::{
    Guest,
    cinnabar::extension::{
        environment, gameplay, hud, input, panel, player_state,
        presentation::{
            self, ActorSelector, Annotation, AnnotationPosition, NametagRule, NametagStyle,
            NametagVisibility, TextSpan,
        },
        render::{self, PassSpec, Rgba},
        settings,
    },
};
use std::cell::RefCell;

/// A toggleable module. The discriminant indexes `State::on` and the panel's controls.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Module {
    Esp,
    Tracers,
    ChestEsp,
    NameTags,
    Hud,
    ChunkBorders,
    FullBright,
    RainbowSky,
    AutoSprint,
    AutoSneak,
    Bhop,
}

pub const MODULES: [Module; 11] = [
    Module::Esp,
    Module::Tracers,
    Module::ChestEsp,
    Module::NameTags,
    Module::Hud,
    Module::ChunkBorders,
    Module::FullBright,
    Module::RainbowSky,
    Module::AutoSprint,
    Module::AutoSneak,
    Module::Bhop,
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
            Self::AutoSprint => "autosprint",
            Self::AutoSneak => "autosneak",
            Self::Bhop => "bhop",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Esp => "ESP",
            Self::Tracers => "Tracers",
            Self::ChestEsp => "ChestESP",
            Self::NameTags => "NameTags",
            Self::Hud => "HUD",
            Self::ChunkBorders => "ChunkBorders",
            Self::FullBright => "FullBright",
            Self::RainbowSky => "RainbowSky",
            Self::AutoSprint => "AutoSprint",
            Self::AutoSneak => "AutoSneak",
            Self::Bhop => "Bhop",
        }
    }

    /// Panel column: 0 is Visual, 1 is Movement.
    pub const fn column(self) -> usize {
        match self {
            Self::AutoSprint | Self::AutoSneak | Self::Bhop => 1,
            _ => 0,
        }
    }
}

/// Keys that open and close the ClickGui.
const PANEL_KEYS: [&str; 2] = ["Insert", "ShiftRight"];
/// Seconds between refreshes of HUD text and nametag annotations.
const TEXT_INTERVAL: f32 = 0.2;
const RAINBOW_PASS: &str = "horionrs_rainbow";
/// Recolours pixels the scene left at a depth clear value, which is where the sky shows.
const RAINBOW_SOURCE: &str = "fn effect(uv: vec2<f32>) -> vec3<f32> {
    let base = scene(uv);
    let z = depth(uv);
    let sky = z <= 0.0 || z >= 1.0;
    let hue = fract(uv.x * 0.6 + uv.y * 0.4 + seconds() * 0.08);
    let k = vec3<f32>(0.0, 2.0 / 3.0, 1.0 / 3.0);
    let rainbow = clamp(abs(fract(vec3<f32>(hue) + k) * 6.0 - vec3<f32>(3.0)) - vec3<f32>(1.0),
        vec3<f32>(0.0), vec3<f32>(1.0));
    let tinted = mix(base, rainbow * (0.35 + luminance(base)), 0.65);
    return select(base, tinted, sky);
}";

pub struct State {
    pub on: [bool; MODULES.len()],
    /// Retained outputs (panel, passes, overrides, nametag policy) need publishing again.
    dirty: bool,
    /// Session and dimension the retained world output belongs to.
    scope: Option<(u64, i32)>,
    pub geometry: Option<draw::Geometry>,
    rainbow_registered: bool,
    text_timer: f32,
    hud_text: String,
    /// The first refused host call, shown on the HUD so a missing grant is visible.
    pub problem: Option<String>,
}

impl State {
    const fn new() -> Self {
        let mut on = [false; MODULES.len()];
        on[Module::Hud as usize] = true;
        Self {
            on,
            dirty: true,
            scope: None,
            geometry: None,
            rainbow_registered: false,
            text_timer: TEXT_INTERVAL,
            hud_text: String::new(),
            problem: None,
        }
    }

    pub fn enabled(&self, module: Module) -> bool {
        self.on[module as usize]
    }

    /// Remembers the first refused call; later ones are usually the same missing grant.
    pub fn note<T, E: std::fmt::Debug>(&mut self, what: &str, result: Result<T, E>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                if self.problem.is_none() {
                    let text: String = format!("{what}: {error:?}")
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
}

thread_local! {
    static STATE: RefCell<State> = const { RefCell::new(State::new()) };
}

struct HorionRs;

impl Guest for HorionRs {
    fn init() {
        STATE.with_borrow_mut(|state| {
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
    let mut changed = false;
    if let Some(controls) = &controls {
        if controls
            .keys_pressed
            .iter()
            .any(|key| PANEL_KEYS.contains(&key.as_str()))
        {
            let result = panel::toggle();
            state.note("panel", result);
        }
        for event in &controls.events {
            if let Some(module) = MODULES.iter().find(|m| m.id() == event.id) {
                let slot = &mut state.on[*module as usize];
                *slot = !*slot;
                changed = true;
            }
        }
    }

    let world = player_state::read_world().ok().flatten();
    let scope = world.as_ref().map(|w| (w.session, w.dimension));
    if scope != state.scope {
        // A new session or dimension drops world drawing handles and retained world policy.
        state.scope = scope;
        state.geometry = None;
        state.dirty = true;
    }

    if changed {
        let saved = settings::save(&save_settings(state));
        state.note("settings", saved);
        state.problem = None;
        state.dirty = true;
    }
    if state.dirty {
        // Rebuilding the panel is the heaviest work; give it a frame of its own so it never
        // shares a fuel allowance with drawing and HUD text.
        publish_retained(state);
        state.dirty = false;
        state.text_timer = TEXT_INTERVAL;
        return;
    }

    let gameplay_frame = gameplay::read_frame().ok().flatten();
    let wants_actors = state.enabled(Module::Esp)
        || state.enabled(Module::Tracers)
        || state.enabled(Module::NameTags);
    let actors = if wants_actors && world.is_some() {
        let read = player_state::read_actors_limited(64);
        state.note("actors", read).unwrap_or_default()
    } else {
        Vec::new()
    };
    let local = world.as_ref().map_or(0, |w| w.runtime_id);

    if let Some(world) = &world {
        draw::world(state, world, gameplay_frame.as_ref(), &actors, local);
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

/// Publishes every output the host retains until replaced.
fn publish_retained(state: &mut State) {
    let content = panel::set_content(&ui::panel_json(&state.on));
    // Without the controls grant there is no panel; the modules still run from saved settings.
    let _ = content;

    let fullbright = environment::set_fullbright(state.enabled(Module::FullBright));
    if state.enabled(Module::FullBright) {
        state.note("fullbright", fullbright);
    }

    if state.rainbow_registered {
        let pass = render::update_pass(RAINBOW_PASS, state.enabled(Module::RainbowSky), &[]);
        state.note("rainbowsky", pass);
    } else if state.enabled(Module::RainbowSky) {
        state.note::<(), _>("rainbowsky", Err("render or render_depth grant missing"));
    }

    if state.enabled(Module::NameTags) {
        let style = presentation::set_nametag_style(Some(NametagStyle {
            opacity: 1.0,
            scale: 1.6,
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
        if let Some(health) = actor.health {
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
        if let Some(feet) = feet {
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
    let text = if state.enabled(Module::Hud) {
        let fps = player_state::read_fps().ok().flatten();
        let ping = player_state::read_ping().ok().flatten();
        ui::hud_json(&state.on, feet, fps, ping, state.problem.as_deref())
    } else if let Some(problem) = &state.problem {
        // A refused call stays visible even with the HUD module off.
        ui::problem_json(problem)
    } else {
        String::new()
    };
    if text != state.hud_text {
        if hud::set_surface(&text).is_err() {
            // No hud grant: fall back to the ungated single-line label.
            let _ = hud::set_label(
                state
                    .problem
                    .as_deref()
                    .unwrap_or("HorionRS: grant HUD and Controls to use the ClickGui (Insert)"),
            );
        }
        state.hud_text = text;
    }
}

/// Sprint and sneak holds, and a jump on every landing while moving.
fn movement(state: &mut State, gameplay_owns_input: bool) {
    let sprint = state.enabled(Module::AutoSprint) || state.enabled(Module::Bhop);
    let sneak = state.enabled(Module::AutoSneak);
    if !gameplay_owns_input || !(sprint || sneak) {
        return;
    }
    let intents = gameplay::set_movement_intents(Some(gameplay::MovementIntents { sprint, sneak }));
    state.note("movement", intents);
    if !state.enabled(Module::Bhop) {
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

fn rgba(r: f32, g: f32, b: f32, a: f32) -> Rgba {
    Rgba { r, g, b, a }
}

/// The settings file is `{"v":1,"on":["esp",...]}`; anything else keeps the defaults.
fn load_settings(state: &mut State, stored: &str) {
    if !stored.contains("\"v\":1") {
        return;
    }
    for module in MODULES {
        state.on[module as usize] = stored.contains(&format!("\"{}\"", module.id()));
    }
}

fn save_settings(state: &State) -> String {
    let on: Vec<String> = MODULES
        .iter()
        .filter(|m| state.enabled(**m))
        .map(|m| format!("\"{}\"", m.id()))
        .collect();
    format!("{{\"v\":1,\"on\":[{}]}}", on.join(","))
}

mod_api::bindings::export!(HorionRs with_types_in mod_api::bindings);
