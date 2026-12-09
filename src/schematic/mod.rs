//! Schematic (投影): a Litematica-style placement preview for Bedrock `.mcstructure` files.
//!
//! Files come from the `schematics` folder beside the mod, which the HorionRS client fork
//! serves through `assets` paths under `schematics/`. Missing blocks render as real,
//! host-meshed blocks; placed-correctly cells are cleared from the grid as terrain reads
//! confirm them; wrong blocks get outlines. Every heavy step runs as a resumable job that
//! stops when the frame's fuel runs low.

pub mod model;
mod build;
mod convert;
mod holo;
pub mod materials;
mod name_keys;
mod nbt;

use crate::{P, State};
use model::{Block, Structure, Transform, VOID};
use mod_api::{
    bindings::cinnabar::{
        extension::{budget, events, gameplay, input, player_state, terrain},
        world_draw::assets,
    },
    drawing::{api, instance},
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Asset path the client fork maps to the schematic folder; alone it lists the folder.
const FOLDER: &str = "schematics/";
/// Bytes read per frame; reads share the frame's 1 MiB drawing mutation budget.
const READ_CHUNK: u32 = 512 * 1024;
/// Fuel left for the rest of the frame when a job pauses.
const RESERVE: u64 = 250_000;
/// Fuel a frame must still have to parse a whole file at once.
const PARSE_FUEL: u64 = 600_000;
/// Fuel a frame must still have to rebuild one hologram section.
const HOLO_FUEL: u64 = 400_000;
/// Frames a parse waits for [`PARSE_FUEL`] before trying anyway.
const PARSE_PATIENCE: u32 = 30;
/// Iterations between fuel checks, which are host calls themselves.
const CHECK_EVERY: usize = 512;
/// Block edits per `update-blocks` call.
const EDIT_BATCH: usize = 8192;
/// Terrain query side, `MAX_TERRAIN_EXTENT`.
const SECTION: i32 = mod_api::MAX_TERRAIN_EXTENT as i32;
/// A section is read only while all of it lies this close to the feet on every axis.
const READ_RANGE: i32 = mod_api::MAX_TERRAIN_DISTANCE as i32;
/// Wrong blocks outlined per frame, nearest first.
const MAX_OUTLINES: usize = 256;
/// Wrong cells considered when choosing the nearest outlines.
const OUTLINE_SCAN: usize = 4096;
/// Sky light baked into ghost blocks so they read clearly even underground.
const GHOST_SKY: u32 = 15;

const RED: (f32, f32, f32, f32) = (1.0, 0.1, 0.1, 1.0);
const ORANGE: (f32, f32, f32, f32) = (1.0, 0.6, 0.0, 1.0);
const FRAME: (f32, f32, f32, f32) = (0.6, 0.8, 1.0, 0.8);
/// The client fork saves the area this cue names; see `horion_save.rs` there.
const SAVE_CUE: &str = "horionrs.save";

/// What verification learned about one placed cell.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
enum Status {
    /// Not read yet, or not loaded: shown as missing.
    Unknown,
    Missing,
    Correct,
    Wrong,
    /// The right block in another state, such as facing.
    WrongState,
    /// Air or structure void: nothing to place.
    Skip,
}

impl Status {
    /// The cell still needs its block placed.
    fn needs_block(self) -> bool {
        matches!(self, Self::Unknown | Self::Missing | Self::Wrong)
    }

    fn ghost(self) -> bool {
        matches!(self, Self::Unknown | Self::Missing)
    }
}

/// Saved placement: which file, where its minimum corner sits, and how it is turned.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Placement {
    pub file: String,
    pub origin: (i32, i32, i32),
    pub transform: Transform,
}

enum Job {
    Idle,
    Read { offset: u64, length: u64, bytes: Vec<u8> },
    /// Inflates a `.litematic` a slice at a time.
    Inflate { compressed: Vec<u8>, inflater: Box<model::Inflater> },
    /// Parses the file once a frame has fuel to spare; `litematic` bytes are already inflated.
    Parse { bytes: Vec<u8>, litematic: bool, waited: u32 },
    /// Converts Java palette entries a few at a time.
    Convert,
    /// Turns and normalizes palette entries for the placement, a few at a time.
    Prepare { palette: Vec<Block>, normalized: Vec<model::States> },
    /// Decodes source cells into placed order.
    Place { index: usize },
    /// Builds and uploads the block grid from the current statuses.
    Words { index: usize, words: Vec<u32> },
}

impl Job {
    fn prepare() -> Self {
        Self::Prepare { palette: Vec::new(), normalized: Vec::new() }
    }
}

/// The placed schematic, in block-grid order `(x * size_z + z) * size_y + y`.
struct Placed {
    size: (i32, i32, i32),
    palette: Vec<Block>,
    normalized: Vec<model::States>,
    cells: Vec<u16>,
    status: Vec<Status>,
    shown: Vec<bool>,
    needed: Vec<u32>,
    /// Cells per palette entry that place a block, whatever their status.
    totals: Vec<u32>,
    wrong: BTreeSet<u32>,
    /// Cells per status, indexed by `Status as usize`.
    counts: [u32; 6],
    geometry: Option<api::Handle>,
    /// The geometry finished meshing at least once, so it can be drawn.
    drawable: bool,
    /// An edit batch is meshing; the next waits for readiness.
    editing: bool,
    edits: Vec<api::BlockEdit>,
    verify: Verify,
    /// The blue hologram over shown cells.
    holo: holo::Holo,
}

#[derive(Default)]
struct Verify {
    stamps: Vec<Option<terrain::Stamp>>,
    cursor: usize,
    /// Section being read until its result arrives.
    active: Option<usize>,
    /// A changed region being compared, with the next cell to compare.
    region: Option<(usize, terrain::Region, usize)>,
    /// Every other pick reads the section the player stands in, so nearby building shows soon.
    near_turn: bool,
}

impl Placed {
    fn index(&self, (x, y, z): (i32, i32, i32)) -> usize {
        ((x * self.size.2 + z) * self.size.1 + y) as usize
    }

    fn position(&self, index: usize) -> (i32, i32, i32) {
        let i = index as i32;
        let y = i % self.size.1;
        let xz = i / self.size.1;
        (xz / self.size.2, y, xz % self.size.2)
    }

    fn sections(&self) -> (i32, i32, i32) {
        let up = |side: i32| (side + SECTION - 1) / SECTION;
        (up(self.size.0), up(self.size.1), up(self.size.2))
    }
}

pub struct Schematic {
    /// Schematic files in [`Self::dir`], as paths relative to the folder.
    pub files: Vec<String>,
    /// Sub-folders of [`Self::dir`], as relative paths ending in `/`.
    pub folders: Vec<String>,
    /// The browsed sub-folder, empty or ending in `/`.
    pub dir: String,
    pub placement: Placement,
    structure: Option<Structure>,
    placed: Option<Placed>,
    job: Job,
    /// The single-layer filter the uploaded grid was built with.
    built_layer: Option<i32>,
    cube: Option<api::Handle>,
    builder: build::Builder,
    /// Progress or the last error, for the HUD.
    pub message: Option<String>,
    /// Corners of the area to save, inclusive.
    pub corners: [Option<(i32, i32, i32)>; 2],
    /// A save cue to send on the next frame.
    save: Option<[f32; 8]>,
    /// Clock time at which the file list is read again after a save.
    refresh_at: Option<f32>,
    /// Wheel notches not yet turned into a move.
    wheel: f32,
    /// The gameplay wheel is claimed while the move key is held.
    scroll_claimed: bool,
}

impl Schematic {
    pub const fn new() -> Self {
        Self {
            files: Vec::new(),
            folders: Vec::new(),
            dir: String::new(),
            placement: Placement {
                file: String::new(),
                origin: (0, 0, 0),
                transform: Transform { turns: 0, mirror: false },
            },
            structure: None,
            placed: None,
            job: Job::Idle,
            built_layer: None,
            cube: None,
            builder: build::Builder::new(),
            message: None,
            corners: [None, None],
            save: None,
            refresh_at: None,
            wheel: 0.0,
            scroll_claimed: false,
        }
    }

    /// Re-reads the folder listing; a stock client refuses the path.
    pub fn refresh_files(&mut self) {
        match assets::read(&format!("{FOLDER}{}", self.dir)) {
            Ok(bytes) => {
                let listing = String::from_utf8_lossy(&bytes);
                let (folders, files) = split_listing(&listing);
                self.folders = folders.into_iter().map(|f| format!("{}{f}", self.dir)).collect();
                self.files = files.into_iter().map(|f| format!("{}{f}", self.dir)).collect();
                if self.files.is_empty() && self.folders.is_empty() {
                    self.message = Some("這個資料夾裡沒有 .mcstructure 或 .litematic".into());
                }
            }
            Err(_) if !self.dir.is_empty() => {
                // The folder went away: go back to the top.
                self.dir.clear();
                self.refresh_files();
            }
            Err(_) => {
                self.files.clear();
                self.folders.clear();
                self.message = Some("讀不到 schematics 資料夾 (需要 HorionRS 分支客戶端)".into());
            }
        }
    }

    /// A whole-file parse is next, which needs most of a frame's fuel.
    pub fn wants_whole_frame(&self) -> bool {
        matches!(self.job, Job::Parse { .. })
    }

    /// Browses into `folder` (a relative path ending in `/`), or up one level for `None`.
    pub fn open_folder(&mut self, folder: Option<&str>) {
        match folder {
            Some(folder) => self.dir = folder.to_owned(),
            None => {
                let trimmed = self.dir.trim_end_matches('/');
                self.dir = trimmed.rfind('/').map_or_else(String::new, |i| trimmed[..=i].to_owned());
            }
        }
        self.refresh_files();
    }

    /// Starts loading `file`; the placement keeps its origin and turn.
    pub fn load(&mut self, file: &str) {
        self.placement.file = file.to_owned();
        self.unload_geometry();
        self.structure = None;
        self.placed = None;
        let path = format!("{FOLDER}{file}");
        match assets::length(&path) {
            Ok(length) => {
                self.job = Job::Read {
                    offset: 0,
                    length,
                    bytes: Vec::with_capacity(length as usize),
                };
                self.message = Some(format!("讀取 {file}…"));
            }
            Err(error) => {
                self.job = Job::Idle;
                self.message = Some(format!("無法開啟 {file}: {}", error.detail));
            }
        }
    }

    pub fn unload(&mut self) {
        self.unload_geometry();
        self.structure = None;
        self.placed = None;
        self.job = Job::Idle;
        self.placement.file.clear();
        self.message = None;
    }

    pub fn loaded(&self) -> bool {
        self.structure.is_some()
    }

    /// Moves the placement; statuses restart because every cell now covers other terrain.
    pub fn shift(&mut self, delta: (i32, i32, i32)) {
        let o = &mut self.placement.origin;
        *o = (o.0 + delta.0, o.1 + delta.1, o.2 + delta.2);
        self.restart_statuses();
    }

    /// Ctrl + wheel moves a loaded schematic one block per notch along the axis you look along;
    /// wheel up moves it away from you. True when it moved.
    pub fn wheel_nudge(&mut self, enabled: bool, keys_held: &[String]) -> bool {
        let want = enabled && self.placed.is_some();
        if want != self.scroll_claimed {
            let keys = if want { vec![NUDGE_KEY.to_owned()] } else { Vec::new() };
            if input::reserve_scroll(&keys).is_ok() {
                self.scroll_claimed = want;
            }
        }
        if !want || !keys_held.iter().any(|k| k == NUDGE_KEY) {
            self.wheel = 0.0;
            return false;
        }
        let Ok(scroll) = input::read_scroll() else {
            return false;
        };
        self.wheel += scroll.line_y + scroll.pixel_y / PIXELS_PER_NOTCH;
        let steps = self.wheel.trunc() as i32;
        if steps == 0 {
            return false;
        }
        self.wheel -= steps as f32;
        let Some(camera) = gameplay::read_camera().ok().flatten() else {
            return false;
        };
        let delta = axis_step(build::look((camera.yaw, camera.pitch)), steps);
        self.shift(delta);
        true
    }

    pub fn place_at(&mut self, origin: (i32, i32, i32)) {
        self.placement.origin = origin;
        self.restart_statuses();
    }

    /// Turns the placement 90° about its centre, so it spins in place.
    pub fn rotate(&mut self) {
        let mut transform = self.placement.transform;
        transform.turns = (transform.turns + 1) % 4;
        if let Some(structure) = &self.structure {
            let before = self.placement.transform.size(structure.size);
            let o = &mut self.placement.origin;
            *o = pivot(*o, before);
        }
        self.set_transform(transform);
    }

    pub fn set_transform(&mut self, transform: Transform) {
        self.placement.transform = transform;
        if self.structure.is_some() {
            self.unload_geometry();
            self.placed = None;
            self.job = Job::prepare();
        }
    }

    /// A new session or dimension invalidates every drawing handle.
    pub fn scope_changed(&mut self) {
        self.cube = None;
        if let Some(placed) = &mut self.placed {
            placed.geometry = None;
        }
        self.reset_statuses();
    }

    /// Forgets verification and rebuilds the grid with every block shown.
    fn reset_statuses(&mut self) {
        if let Some(placed) = &mut self.placed {
            placed.geometry = None;
            placed.drawable = false;
            placed.editing = false;
            placed.edits.clear();
            placed.verify = Verify::default();
            for status in &mut placed.status {
                if *status != Status::Skip {
                    *status = Status::Unknown;
                }
            }
            recount(placed);
            self.job = Job::Words { index: 0, words: Vec::new() };
        }
    }

    fn restart_statuses(&mut self) {
        if matches!(self.job, Job::Idle | Job::Words { .. }) {
            self.unload_geometry();
            self.reset_statuses();
        }
    }

    fn unload_geometry(&mut self) {
        if let Some(placed) = self.placed.as_mut() {
            placed.holo.clear();
        }
        if let Some(handle) = self.placed.as_mut().and_then(|p| p.geometry.take()) {
            retire(handle);
        }
    }

    /// HUD lines: progress or error, then counts and the materials still needed.
    pub fn hud_lines(&self, materials: bool) -> Vec<String> {
        let mut lines = Vec::new();
        if let Some(message) = &self.message {
            lines.push(format!("投影: {message}"));
        }
        if let Some(hint) = &self.builder.hint {
            lines.push(format!("放置: {hint}"));
        }
        if let Some(((x, y, z), (sx, sy, sz))) = self.selection() {
            lines.push(format!("選取 @{x},{y},{z}  {sx}×{sy}×{sz}"));
        }
        let Some(placed) = &self.placed else {
            return lines;
        };
        let count = |status: Status| placed.counts[status as usize];
        let missing = count(Status::Unknown) + count(Status::Missing);
        let wrong = count(Status::Wrong);
        let state = count(Status::WrongState);
        let (x, y, z) = self.placement.origin;
        lines.push(format!(
            "投影 {} @{x},{y},{z}  缺 {missing}  錯 {wrong}  方向錯 {state}",
            self.placement.file
        ));
        if materials {
            let missing: Vec<_> = self.materials().into_iter().filter(|m| m.missing > 0).collect();
            for m in missing.iter().take(8) {
                lines.push(format!("  {} ×{}  背包 {}", m.item, materials::stacks(m.missing), m.have));
            }
            if missing.len() > 8 {
                lines.push(format!("  …還有 {} 種 (Ctrl+M 完整清單)", missing.len() - 8));
            }
        }
        lines
    }

    /// The loaded schematic's materials against the player's inventory; empty when none is.
    pub fn materials(&self) -> Vec<materials::Material> {
        let Some(placed) = &self.placed else {
            return Vec::new();
        };
        materials::list(&placed.palette, &placed.totals, &placed.needed, &inventory())
    }
}

/// Item counts across the inventory, hotbar and offhand, by identifier.
fn inventory() -> BTreeMap<String, u32> {
    let mut counts = BTreeMap::new();
    if let Some(equipment) = player_state::read_equipment().ok().flatten() {
        for slot in equipment.inventory.iter().chain(std::iter::once(&equipment.offhand)) {
            if let Some(item) = &slot.item
                && let Some(id) = &item.identifier
            {
                *counts.entry(id.clone()).or_default() += u32::from(item.count);
            }
        }
    }
    counts
}

thread_local! {
    /// Geometry waiting to be released: the host refuses while last frame's draws still use it.
    static RETIRED: std::cell::RefCell<Vec<api::Handle>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Releases `handle` now, or later once nothing draws it.
fn retire(handle: api::Handle) {
    if api::remove(handle).is_err() {
        RETIRED.with_borrow_mut(|retired| retired.push(handle));
    }
}

thread_local! {
    /// The draws last sent for each frame group, to send again on frames that skip drawing.
    static LAST_DRAWS: std::cell::RefCell<Vec<(&'static str, Vec<api::Instance>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Replaces a frame group and remembers it for [`resubmit`].
fn submit(group: &'static str, draws: Vec<api::Instance>) {
    let _ = api::replace_frame_group(group, &draws);
    LAST_DRAWS.with_borrow_mut(|last| match last.iter_mut().find(|(name, _)| *name == group) {
        Some(entry) => entry.1 = draws,
        None => last.push((group, draws)),
    });
}

/// Sends last frame's draws again. Frame groups expire after every callback, so a frame that
/// skips the schematic (one rebuilding the panel) would otherwise blank it for a frame.
pub fn resubmit() {
    LAST_DRAWS.with_borrow(|last| {
        for (group, draws) in last {
            let _ = api::replace_frame_group(group, draws);
        }
    });
}

/// Retries releasing retired geometry; anything still refused waits for the next frame.
fn sweep() {
    RETIRED.with_borrow_mut(|retired| retired.retain(|&handle| api::remove(handle).is_err()));
}

/// Held with the wheel to move the schematic; the wheel then leaves the hotbar alone.
const NUDGE_KEY: &str = "ControlLeft";
/// Pixel wheel distance counted as one notch, for touchpads.
const PIXELS_PER_NOTCH: f32 = 40.0;

/// The origin that keeps a footprint of `size` centred after a quarter turn swaps X and Z.
/// Truncating division rounds both ways alike, so four turns return to the start.
fn pivot(origin: (i32, i32, i32), size: (i32, i32, i32)) -> (i32, i32, i32) {
    (origin.0 + (size.0 - size.2) / 2, origin.1, origin.2 + (size.2 - size.0) / 2)
}

/// `steps` blocks along the world axis closest to `direction`.
fn axis_step((x, y, z): (f32, f32, f32), steps: i32) -> (i32, i32, i32) {
    let sign = |v: f32| if v < 0.0 { -steps } else { steps };
    if x.abs() >= y.abs() && x.abs() >= z.abs() {
        (sign(x), 0, 0)
    } else if y.abs() >= z.abs() {
        (0, sign(y), 0)
    } else {
        (0, 0, sign(z))
    }
}

fn fuel_low() -> bool {
    budget::remaining_fuel() < RESERVE
}

/// Runs the schematic's jobs, verification and drawing for one frame.
pub fn frame(
    state: &mut State,
    dimension: i32,
    feet: (f32, f32, f32),
    gameplay: bool,
    keys_held: &[String],
) {
    let layer = state.flag(P::SchemLayer).then(|| state.value(P::SchemLayerY) as i32);
    let verify = state.flag(P::SchemVerify);
    let outlines = state.flag(P::SchemWrong);
    let easy_place = state.flag(P::SchemEasyPlace);
    let printer = state.flag(P::SchemPrinter);
    let holo = state.flag(P::SchemHolo);
    let holo_alpha = state.value(P::SchemHoloAlpha);
    let clock = state.clock;
    let walls = state.flag(P::SchemWalls)
        && api::capabilities().contains(api::Permissions::RENDER_THROUGH_WALLS);
    let s = &mut state.schematic;
    sweep();

    let built = s.placed.as_ref().is_some_and(|p| p.geometry.is_some());
    if built && matches!(s.job, Job::Idle) && s.built_layer != layer {
        // The layer filter changed: rebuild the grid, keeping verified statuses.
        s.unload_geometry();
        s.job = Job::Words { index: 0, words: Vec::new() };
    }

    run_job(s, layer);
    selection_frame(s, dimension, clock);
    let Some(placed) = s.placed.as_mut() else {
        return;
    };
    if let Some(handle) = placed.geometry {
        match api::geometry_status(handle) {
            Ok(api::GeometryState::Ready) => {
                placed.drawable = true;
                placed.editing = false;
            }
            Ok(api::GeometryState::Pending) => {}
            Err(error) => {
                s.message = Some(format!("方塊網格: {}", error.detail));
                placed.geometry = None;
                placed.drawable = false;
            }
        }
    }
    if verify && gameplay && placed.geometry.is_some() {
        verify_step(placed, s.placement.origin, feet, layer);
    }
    flush_edits(placed, layer);
    if holo && placed.drawable && budget::remaining_fuel() > HOLO_FUEL {
        let (size, shown) = (placed.size, &placed.shown);
        placed
            .holo
            .step(size, |(x, y, z)| shown[((x * size.2 + z) * size.1 + y) as usize], fuel_low);
    }
    if gameplay && (easy_place || printer) && placed.drawable {
        s.builder.frame(build::Frame {
            placed,
            origin: s.placement.origin,
            easy_place,
            printer,
            use_held: build::use_held(keys_held),
            clock,
        });
    } else {
        s.builder.hint = None;
    }

    let origin = s.placement.origin;
    let mut draws = Vec::new();
    if let (Some(handle), true) = (placed.geometry, placed.drawable) {
        draws.push(instance(
            handle,
            api::Anchor::Block(api::BlockAnchor {
                dimension,
                position: origin,
            }),
        ));
        if holo {
            draws.extend(placed.holo.draws(dimension, origin, holo_alpha));
        }
    }
    submit("horionrs_schem", draws);

    if s.cube.is_none() {
        s.cube = api::create_geometry(&cube_spec()).ok();
    }
    let Some(cube) = s.cube else {
        return;
    };
    let mut lines = Vec::new();
    let size = placed.size;
    if size.0 <= 64 && size.1 <= 64 && size.2 <= 64 {
        lines.push(outline(cube, dimension, origin, (0, 0, 0), size, FRAME, false, 0.0));
    }
    if outlines {
        let mut nearest: Vec<(f32, u32)> = placed
            .wrong
            .iter()
            .take(OUTLINE_SCAN)
            .map(|&i| {
                let (x, y, z) = placed.position(i as usize);
                let d = (origin.0 + x) as f32 + 0.5 - feet.0;
                let e = (origin.1 + y) as f32 + 0.5 - feet.1;
                let f = (origin.2 + z) as f32 + 0.5 - feet.2;
                (d * d + e * e + f * f, i)
            })
            .collect();
        nearest.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, i) in nearest.into_iter().take(MAX_OUTLINES) {
            let color = if placed.status[i as usize] == Status::WrongState { ORANGE } else { RED };
            let cell = placed.position(i as usize);
            lines.push(outline(cube, dimension, origin, cell, (1, 1, 1), color, walls, 0.01));
        }
    }
    submit("horionrs_schem_lines", lines);
}

/// Seconds the client gets to write a save before the file list is read again.
const SAVE_SETTLE: f32 = 1.5;
const SELECTION: (f32, f32, f32, f32) = (1.0, 0.85, 0.2, 1.0);

impl Schematic {
    /// The selected area as minimum corner and size, once both corners are set.
    pub fn selection(&self) -> Option<((i32, i32, i32), (i32, i32, i32))> {
        let [Some(a), Some(b)] = self.corners else {
            return None;
        };
        let min = (a.0.min(b.0), a.1.min(b.1), a.2.min(b.2));
        let size = ((a.0 - b.0).abs() + 1, (a.1 - b.1).abs() + 1, (a.2 - b.2).abs() + 1);
        Some((min, size))
    }

    /// Asks the client to save the selected area into the schematic folder.
    pub fn request_save(&mut self) {
        let Some((min, size)) = self.selection() else {
            self.message = Some("請先設定兩個角落".into());
            return;
        };
        let cells = i64::from(size.0) * i64::from(size.1) * i64::from(size.2);
        if [size.0, size.1, size.2].iter().any(|s| *s > model::MAX_SIDE) || cells > model::MAX_VOLUME as i64 {
            self.message = Some(format!("範圍太大 ({cells} 格)"));
            return;
        }
        let split = |v: i32| (v.div_euclid(65536) as f32, v.rem_euclid(65536) as f32);
        let (xh, xl) = split(min.0);
        let (zh, zl) = split(min.2);
        self.save = Some([xh, xl, min.1 as f32, zh, zl, size.0 as f32, size.1 as f32, size.2 as f32]);
        self.message = Some("儲存中…".into());
    }
}

/// Sends a pending save, re-reads the file list after one, and outlines the selection.
fn selection_frame(s: &mut Schematic, dimension: i32, clock: f32) {
    if let Some(save) = s.save.take() {
        let _ = events::emit(SAVE_CUE, &save);
        s.refresh_at = Some(clock + SAVE_SETTLE);
    }
    if s.refresh_at.is_some_and(|at| clock >= at) {
        s.refresh_at = None;
        s.refresh_files();
        s.message = None;
    }
    if s.cube.is_none() {
        s.cube = api::create_geometry(&cube_spec()).ok();
    }
    let mut draws = Vec::new();
    if let Some(cube) = s.cube {
        for corner in s.corners.iter().flatten() {
            draws.push(outline(cube, dimension, *corner, (0, 0, 0), (1, 1, 1), SELECTION, false, 0.02));
        }
        if let Some((min, size)) = s.selection()
            && size.0 <= 64
            && size.1 <= 64
            && size.2 <= 64
        {
            draws.push(outline(cube, dimension, min, (0, 0, 0), size, SELECTION, false, 0.01));
        }
    }
    submit("horionrs_schem_select", draws);
}

/// An outline box around `cells` blocks starting at `origin + cell`, grown by `inset`.
#[allow(clippy::too_many_arguments)]
fn outline(
    cube: api::Handle,
    dimension: i32,
    origin: (i32, i32, i32),
    cell: (i32, i32, i32),
    cells: (i32, i32, i32),
    color: (f32, f32, f32, f32),
    walls: bool,
    inset: f32,
) -> api::Instance {
    let mut draw = instance(
        cube,
        api::Anchor::World(api::WorldAnchor {
            dimension,
            origin: (
                f64::from(origin.0 + cell.0) - f64::from(inset),
                f64::from(origin.1 + cell.1) - f64::from(inset),
                f64::from(origin.2 + cell.2) - f64::from(inset),
            ),
        }),
    );
    draw.transform.scale = (
        cells.0 as f32 + 2.0 * inset,
        cells.1 as f32 + 2.0 * inset,
        cells.2 as f32 + 2.0 * inset,
    );
    draw.tint = color;
    draw.width = 2.0;
    draw.width_mode = api::WidthMode::Pixels;
    if walls {
        draw.depth = api::Depth::Always;
    }
    draw
}

fn cube_spec() -> api::GeometrySpec {
    const O: f32 = 0.0;
    const I: f32 = 1.0;
    let path = [
        [O, O, O], [I, O, O], [I, I, O], [O, I, O], [O, O, O], [O, O, I], [I, O, I], [I, O, O],
        [I, O, I], [I, I, I], [I, I, O], [I, I, I], [O, I, I], [O, I, O], [O, I, I], [O, O, I],
    ];
    api::GeometrySpec::Line(api::Polyline {
        vertices: path
            .iter()
            .map(|p| api::Vertex {
                position: (p[0], p[1], p[2]),
                color: (1.0, 1.0, 1.0, 1.0),
                uv: (0.0, 0.0),
                data: (0.0, 0.0, 0.0, 0.0),
            })
            .collect(),
        closed: false,
    })
}

fn run_job(s: &mut Schematic, layer: Option<i32>) {
    loop {
        if fuel_low() {
            return;
        }
        match &mut s.job {
            Job::Idle => return,
            Job::Read { offset, length, bytes } => {
                let path = format!("{FOLDER}{}", s.placement.file);
                let want = (*length - *offset).min(u64::from(READ_CHUNK)) as u32;
                match assets::read_range(&path, *offset, want) {
                    Ok(chunk) if !chunk.is_empty() || *offset >= *length => {
                        *offset += chunk.len() as u64;
                        bytes.extend_from_slice(&chunk);
                        if *offset < *length {
                            // One chunk per frame keeps reads inside the mutation budget.
                            return;
                        }
                        let bytes = std::mem::take(bytes);
                        s.job = if s.placement.file.ends_with(".litematic") {
                            match model::Inflater::new(&bytes) {
                                Ok(inflater) => Job::Inflate {
                                    compressed: bytes,
                                    inflater: Box::new(inflater),
                                },
                                Err(error) => {
                                    s.message = Some(format!("格式錯誤: {error}"));
                                    Job::Idle
                                }
                            }
                        } else {
                            Job::Parse { bytes, litematic: false, waited: 0 }
                        };
                        return;
                    }
                    Ok(_) => {
                        s.message = Some("檔案在讀取時變短了".into());
                        s.job = Job::Idle;
                        return;
                    }
                    Err(error) => {
                        s.message = Some(format!("讀取失敗: {}", error.detail));
                        s.job = Job::Idle;
                        return;
                    }
                }
            }
            Job::Inflate { compressed, inflater } => match inflater.step(compressed) {
                None => {}
                Some(Ok(bytes)) => {
                    s.message = Some("解析中…".into());
                    s.job = Job::Parse { bytes, litematic: true, waited: 0 };
                    // Parsing wants a fresh frame.
                    return;
                }
                Some(Err(error)) => {
                    s.message = Some(format!("格式錯誤: {error}"));
                    s.job = Job::Idle;
                    return;
                }
            },
            Job::Parse { bytes, litematic, waited } => {
                if budget::remaining_fuel() < PARSE_FUEL && *waited < PARSE_PATIENCE {
                    *waited += 1;
                    return;
                }
                let bytes = std::mem::take(bytes);
                let parsed = if *litematic {
                    model::parse_litematic_nbt(bytes)
                } else {
                    model::parse_mcstructure(bytes)
                };
                match parsed {
                    Ok(structure) => {
                        let (x, y, z) = structure.size;
                        s.message = Some(format!("{x}×{y}×{z}，建立中…"));
                        s.structure = Some(structure);
                        s.job = Job::Convert;
                    }
                    Err(error) => {
                        s.message = Some(format!("格式錯誤: {error}"));
                        s.job = Job::Idle;
                    }
                }
                return;
            }
            Job::Convert => {
                let Some(structure) = s.structure.as_mut() else {
                    s.job = Job::Idle;
                    return;
                };
                loop {
                    match structure.convert_step() {
                        Ok(true) => {
                            s.job = Job::prepare();
                            break;
                        }
                        Ok(false) if fuel_low() => return,
                        Ok(false) => {}
                        Err(error) => {
                            s.message = Some(format!("格式錯誤: {error}"));
                            s.structure = None;
                            s.job = Job::Idle;
                            return;
                        }
                    }
                }
            }
            Job::Prepare { palette, normalized } => {
                let Some(structure) = &s.structure else {
                    s.job = Job::Idle;
                    return;
                };
                let transform = s.placement.transform;
                // Turning and normalizing go through JSON: a few entries per frame.
                while let Some(block) = structure.palette.get(palette.len()) {
                    if fuel_low() {
                        return;
                    }
                    let turned = transform.block(block);
                    normalized.push(model::normalize_states(&turned.states));
                    palette.push(turned);
                }
                let (palette, normalized) = (std::mem::take(palette), std::mem::take(normalized));
                s.placed = Some(new_placed(structure, transform, palette, normalized));
                s.job = Job::Place { index: 0 };
            }
            Job::Place { index } => {
                let Some(structure) = &s.structure else {
                    s.job = Job::Idle;
                    return;
                };
                let transform = s.placement.transform;
                let Some(placed) = s.placed.as_mut() else {
                    s.job = Job::prepare();
                    return;
                };
                let volume = structure.volume();
                let (sy, sz) = (structure.size.1, structure.size.2);
                let mut i = *index;
                while i < volume {
                    if i % CHECK_EVERY == 0 && i != *index && fuel_low() {
                        *index = i;
                        return;
                    }
                    let source = (i as i32 / (sy * sz), (i as i32 / sz) % sy, i as i32 % sz);
                    let at = placed.index(transform.apply(structure.size, source));
                    let p = structure.cell(i);
                    placed.cells[at] = p;
                    let skip = p == VOID || placed.palette[p as usize].is_air();
                    placed.status[at] = if skip { Status::Skip } else { Status::Unknown };
                    i += 1;
                }
                recount(placed);
                s.job = Job::Words { index: 0, words: Vec::new() };
            }
            Job::Words { index, words } => {
                let Some(placed) = s.placed.as_mut() else {
                    s.job = Job::Idle;
                    return;
                };
                let volume = placed.cells.len();
                if words.is_empty() {
                    words.reserve_exact(volume);
                }
                let mut i = *index;
                while i < volume {
                    if i % CHECK_EVERY == 0 && i != *index && fuel_low() {
                        *index = i;
                        return;
                    }
                    let show = wants(placed, i, layer);
                    placed.shown[i] = show;
                    let palette = if show { u32::from(placed.cells[i]) + 1 } else { 0 };
                    words.push(palette | (GHOST_SKY << 16));
                    i += 1;
                }
                let words = std::mem::take(words);
                s.job = Job::Idle;
                s.built_layer = layer;
                upload(s, words);
                return;
            }
        }
    }
}

fn new_placed(
    structure: &Structure,
    transform: Transform,
    palette: Vec<Block>,
    normalized: Vec<model::States>,
) -> Placed {
    let size = transform.size(structure.size);
    let volume = structure.volume();
    Placed {
        size,
        needed: vec![0; palette.len()],
        totals: vec![0; palette.len()],
        palette,
        normalized,
        cells: vec![VOID; volume],
        status: vec![Status::Skip; volume],
        shown: vec![false; volume],
        wrong: BTreeSet::new(),
        counts: [0; 6],
        geometry: None,
        drawable: false,
        editing: false,
        edits: Vec::new(),
        verify: Verify::default(),
        holo: holo::Holo::default(),
    }
}

/// Recomputes needed materials and the wrong set from statuses.
fn recount(placed: &mut Placed) {
    placed.needed.iter_mut().for_each(|n| *n = 0);
    placed.totals.iter_mut().for_each(|n| *n = 0);
    placed.wrong.clear();
    placed.counts = [0; 6];
    for (i, status) in placed.status.iter().enumerate() {
        placed.counts[*status as usize] += 1;
        if *status != Status::Skip {
            placed.totals[placed.cells[i] as usize] += 1;
        }
        if status.needs_block() {
            placed.needed[placed.cells[i] as usize] += 1;
        }
        if matches!(status, Status::Wrong | Status::WrongState) {
            placed.wrong.insert(i as u32);
        }
    }
}

fn wants(placed: &Placed, index: usize, layer: Option<i32>) -> bool {
    placed.status[index].ghost()
        && layer.is_none_or(|y| placed.position(index).1 == y.min(placed.size.1 - 1))
}

fn upload(s: &mut Schematic, words: Vec<u32>) {
    let Some(placed) = s.placed.as_mut() else {
        return;
    };
    let mut palette = vec![api::BlockState::Named(api::NamedBlock {
        name: "minecraft:air".into(),
        states: "{}".into(),
    })];
    palette.extend(placed.palette.iter().map(|b| {
        api::BlockState::Named(api::NamedBlock {
            name: b.name.clone(),
            states: b.states.clone(),
        })
    }));
    let (x, y, z) = placed.size;
    let spec = api::GeometrySpec::Blocks(api::BlockGrid {
        size: (x as u32, y as u32, z as u32),
        palette,
        cells: words,
    });
    match api::create_geometry(&spec) {
        Ok(handle) => {
            placed.geometry = Some(handle);
            placed.holo.reset(holo::section_count(placed.size));
            placed.drawable = false;
            placed.editing = true;
            placed.edits.clear();
            s.message = None;
        }
        Err(error) => {
            s.message = Some(match error.code {
                api::ErrorCode::Denied => "需要 world_draw 與 render_material 授權".into(),
                _ => format!("方塊網格: {}", error.detail),
            });
        }
    }
}

/// Sends pending cell changes once the previous batch has meshed.
fn flush_edits(placed: &mut Placed, _layer: Option<i32>) {
    let Some(handle) = placed.geometry else {
        return;
    };
    if placed.editing || !placed.drawable || placed.edits.is_empty() {
        return;
    }
    let take = placed.edits.len().min(EDIT_BATCH);
    let batch: Vec<_> = placed.edits.drain(..take).collect();
    if api::update_blocks(handle, &batch).is_ok() {
        placed.editing = true;
    }
}

/// Records a new status and queues the grid edit when the cell's visibility changes.
fn set_status(placed: &mut Placed, index: usize, status: Status, layer: Option<i32>) {
    let old = placed.status[index];
    if old == status {
        return;
    }
    let p = placed.cells[index] as usize;
    if old.needs_block() {
        placed.needed[p] -= 1;
    }
    if status.needs_block() {
        placed.needed[p] += 1;
    }
    if matches!(status, Status::Wrong | Status::WrongState) {
        placed.wrong.insert(index as u32);
    } else {
        placed.wrong.remove(&(index as u32));
    }
    placed.status[index] = status;
    placed.counts[old as usize] -= 1;
    placed.counts[status as usize] += 1;
    let show = wants(placed, index, layer);
    if show != placed.shown[index] {
        placed.shown[index] = show;
        let (x, y, z) = placed.position(index);
        let size = placed.size;
        placed.holo.mark(size, (x, y, z));
        placed.edits.push(api::BlockEdit {
            position: (x as u32, y as u32, z as u32),
            cell: api::BlockCell {
                palette: if show { p as u32 + 1 } else { 0 },
                sky_light: Some(GHOST_SKY as u8),
                block_light: Some(0),
            },
        });
    }
}

/// Reads one terrain section at a time and compares it with the schematic.
fn verify_step(placed: &mut Placed, origin: (i32, i32, i32), feet: (f32, f32, f32), layer: Option<i32>) {
    let (nx, ny, nz) = placed.sections();
    let count = (nx * ny * nz) as usize;
    if placed.verify.stamps.len() != count {
        placed.verify = Verify {
            stamps: vec![None; count],
            ..Verify::default()
        };
    }
    if let Some((section, region, next)) = placed.verify.region.take() {
        compare(placed, origin, section, region, next, layer);
        return;
    }
    let feet = (feet.0.floor() as i32, feet.1.floor() as i32, feet.2.floor() as i32);
    let full = placed.size;
    let bounds = |section: usize| {
        let s = section as i32;
        let (sx, sy, sz) = (s / (ny * nz), (s / nz) % ny, s % nz);
        let min = (sx * SECTION, sy * SECTION, sz * SECTION);
        let max = (
            (min.0 + SECTION).min(full.0),
            (min.1 + SECTION).min(full.1),
            (min.2 + SECTION).min(full.2),
        );
        (min, max)
    };
    let in_range = |(min, max): ((i32, i32, i32), (i32, i32, i32))| {
        let near = |lo: i32, hi: i32, f: i32| lo - f >= -READ_RANGE && hi - f <= READ_RANGE;
        near(origin.0 + min.0, origin.0 + max.0, feet.0)
            && near(origin.1 + min.1, origin.1 + max.1, feet.1)
            && near(origin.2 + min.2, origin.2 + max.2, feet.2)
    };
    let section = match placed.verify.active {
        Some(section) => section,
        None => {
            // Alternate the player's own section with a round-robin over those in reach.
            placed.verify.near_turn = !placed.verify.near_turn;
            let local = (feet.0 - origin.0, feet.1 - origin.1, feet.2 - origin.2);
            let own = ((0..full.0).contains(&local.0)
                && (0..full.1).contains(&local.1)
                && (0..full.2).contains(&local.2))
            .then(|| {
                let s = (local.0 / SECTION, local.1 / SECTION, local.2 / SECTION);
                ((s.0 * ny + s.1) * nz + s.2) as usize
            })
            .filter(|_| placed.verify.near_turn);
            let start = placed.verify.cursor;
            let found = own.or_else(|| {
                (0..count)
                    .map(|k| (start + k) % count)
                    .find(|&s| in_range(bounds(s)))
            });
            let Some(section) = found else {
                return;
            };
            if own != Some(section) {
                placed.verify.cursor = (section + 1) % count;
            }
            placed.verify.active = Some(section);
            section
        }
    };
    let (min, max) = bounds(section);
    if !in_range((min, max)) {
        placed.verify.active = None;
        return;
    }
    let position = |(x, y, z): (i32, i32, i32)| terrain::Position {
        x: origin.0 + x,
        y: origin.1 + y,
        z: origin.2 + z,
    };
    let query = terrain::RegionQuery {
        min: position(min),
        max: position(max),
        geometry: terrain::Geometry::empty(),
    };
    match terrain::read_region(query, placed.verify.stamps[section]) {
        Ok(terrain::ReadResult::Pending) => {}
        Ok(terrain::ReadResult::Unchanged(_)) => placed.verify.active = None,
        Ok(terrain::ReadResult::Changed(region)) => {
            placed.verify.active = None;
            placed.verify.stamps[section] = Some(region.stamp);
            if !fuel_low() {
                compare(placed, origin, section, region, 0, layer);
            } else {
                placed.verify.region = Some((section, region, 0));
            }
        }
        Err(_) => placed.verify.active = None,
    }
}

/// Liquids and air count as an empty spot waiting for its block.
fn empty(name: Option<&str>) -> bool {
    matches!(
        name,
        None | Some(
            "minecraft:air"
                | "minecraft:water"
                | "minecraft:flowing_water"
                | "minecraft:lava"
                | "minecraft:flowing_lava"
        )
    )
}

/// Compares region cells from `next` on, pausing when fuel runs low.
fn compare(
    placed: &mut Placed,
    _origin: (i32, i32, i32),
    section: usize,
    region: terrain::Region,
    next: usize,
    layer: Option<i32>,
) {
    let (_, ny, nz) = placed.sections();
    let s = section as i32;
    let base = ((s / (ny * nz)) * SECTION, ((s / nz) % ny) * SECTION, (s % nz) * SECTION);
    let size = (
        (placed.size.0 - base.0).min(SECTION),
        (placed.size.1 - base.1).min(SECTION),
        (placed.size.2 - base.2).min(SECTION),
    );
    let cells = (size.0 * size.1 * size.2) as usize;
    // What each (expected palette, actual region palette) pair means, computed once.
    let mut verdicts: HashMap<(u16, u16), Status> = HashMap::new();
    // Region states are normalized only when a verdict needs them: parsing JSON is costly.
    let mut actual: Vec<Option<model::States>> = vec![None; region.palette.len()];
    for cell in next..cells {
        if cell % CHECK_EVERY == 0 && cell != next && fuel_low() {
            placed.verify.region = Some((section, region, cell));
            return;
        }
        let c = cell as i32;
        let local = (c / (size.2 * size.1), c % size.1, (c / size.1) % size.2);
        let index = placed.index((base.0 + local.0, base.1 + local.1, base.2 + local.2));
        let expected = placed.cells[index];
        if placed.status[index] == Status::Skip {
            continue;
        }
        let loaded = region
            .loaded
            .get(cell / 64)
            .is_some_and(|word| word >> (cell % 64) & 1 == 1);
        let status = if !loaded {
            Status::Unknown
        } else {
            let slot = region.states.get(cell).copied().unwrap_or(u16::MAX);
            *verdicts.entry((expected, slot)).or_insert_with(|| {
                let state = region.palette.get(slot as usize);
                let name = state.and_then(|s| s.identifier.as_deref());
                let want = &placed.palette[expected as usize];
                if empty(name) {
                    Status::Missing
                } else if name == Some(want.name.as_str()) {
                    let states = state.zip(actual.get_mut(slot as usize)).map(|(state, cache)| {
                        &*cache.get_or_insert_with(|| {
                            state
                                .canonical_state
                                .as_deref()
                                .map(model::normalize_states)
                                .unwrap_or_default()
                        })
                    });
                    if states.is_none_or(|s| model::agrees(&placed.normalized[expected as usize], s)) {
                        Status::Correct
                    } else {
                        Status::WrongState
                    }
                } else {
                    Status::Wrong
                }
            })
        };
        set_status(placed, index, status, layer);
    }
}

/// Splits a folder listing into sub-folders (`name/`) and schematic files, both sorted.
fn split_listing(listing: &str) -> (Vec<&str>, Vec<&str>) {
    let mut folders = Vec::new();
    let mut files = Vec::new();
    for name in listing.lines().map(str::trim).filter(|n| !n.is_empty()) {
        if name.ends_with('/') {
            folders.push(name);
        } else if name.ends_with(".mcstructure") || name.ends_with(".litematic") {
            files.push(name);
        }
    }
    (folders, files)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(size: (i32, i32, i32)) -> Placed {
        let volume = (size.0 * size.1 * size.2) as usize;
        Placed {
            size,
            palette: vec![Block {
                name: "minecraft:stone".into(),
                states: "{}".into(),
            }],
            normalized: vec![model::States::new()],
            cells: vec![0; volume],
            status: vec![Status::Unknown; volume],
            shown: vec![true; volume],
            needed: vec![volume as u32],
            totals: vec![volume as u32],
            wrong: BTreeSet::new(),
            counts: [volume as u32, 0, 0, 0, 0, 0],
            geometry: None,
            drawable: false,
            editing: false,
            edits: Vec::new(),
            verify: Verify::default(),
            holo: holo::Holo::default(),
        }
    }

    #[test]
    fn grid_positions_round_trip() {
        let p = placed((3, 5, 4));
        for i in 0..60 {
            assert_eq!(p.index(p.position(i)), i);
        }
        assert_eq!(p.sections(), (1, 1, 1));
        assert_eq!(placed((17, 32, 33)).sections(), (2, 2, 3));
    }

    #[test]
    fn statuses_drive_materials_edits_and_outlines() {
        let mut p = placed((2, 1, 1));
        set_status(&mut p, 0, Status::Correct, None);
        assert_eq!(p.needed[0], 1);
        assert_eq!(p.edits.len(), 1);
        assert_eq!(p.edits[0].cell.palette, 0);
        set_status(&mut p, 1, Status::Wrong, None);
        assert_eq!(p.needed[0], 1);
        assert!(p.wrong.contains(&1));
        set_status(&mut p, 1, Status::Missing, None);
        assert!(p.wrong.is_empty());
        // Wrong hid cell 1; missing shows it again.
        assert_eq!(p.edits.len(), 3);
        assert_eq!(p.edits[2].cell.palette, 1);
        assert_eq!(p.counts[Status::Correct as usize], 1);
        assert_eq!(p.counts[Status::Missing as usize], 1);
        assert_eq!(p.counts[Status::Unknown as usize], 0);
    }

    #[test]
    fn selection_orders_corners_and_encodes_the_save_cue() {
        let mut s = Schematic::new();
        s.request_save();
        assert!(s.save.is_none());
        s.corners = [Some((-70_000, 5, 3)), Some((-69_998, 2, 3))];
        assert_eq!(s.selection(), Some(((-70_000, 2, 3), (3, 4, 1))));
        s.request_save();
        let cue = s.save.unwrap();
        assert_eq!(f64::from(cue[0]) * 65536.0 + f64::from(cue[1]), -70_000.0);
        assert_eq!(&cue[2..], &[2.0, 0.0, 3.0, 3.0, 4.0, 1.0]);
        s.corners = [Some((0, 0, 0)), Some((400, 0, 0))];
        s.save = None;
        s.request_save();
        assert!(s.save.is_none());
    }

    #[test]
    fn single_layer_hides_other_heights() {
        let p = placed((1, 3, 1));
        assert!(wants(&p, 1, Some(1)));
        assert!(!wants(&p, 0, Some(1)));
        // A layer above the top shows the top.
        assert!(wants(&p, 2, Some(40)));
    }

    #[test]
    fn quarter_turns_keep_the_centre() {
        let mut origin = (10, 5, 20);
        let mut size = (5, 2, 2);
        for _ in 0..4 {
            let next = pivot(origin, size);
            let centre = |o: (i32, i32, i32), s: (i32, i32, i32)| (2 * o.0 + s.0, 2 * o.2 + s.2);
            let (a, b) = (centre(origin, size), centre(next, (size.2, size.1, size.0)));
            assert!((a.0 - b.0).abs() <= 1 && (a.1 - b.1).abs() <= 1);
            origin = next;
            size = (size.2, size.1, size.0);
        }
        assert_eq!(origin, (10, 5, 20));
    }

    #[test]
    fn wheel_moves_along_the_nearest_axis() {
        assert_eq!(axis_step((0.9, -0.2, 0.1), 2), (2, 0, 0));
        assert_eq!(axis_step((-0.1, -0.95, 0.2), 1), (0, -1, 0));
        assert_eq!(axis_step((0.3, 0.1, -0.8), -1), (0, 0, 1));
        // The client camera faces negative Z at a yaw of zero (checked in game).
        let (_, _, z) = build::look((0.0, 0.0));
        assert!(z < -0.99);
    }

    #[test]
    fn splits_folders_from_schematics() {
        let (folders, files) = split_listing("a.litematic\nbuilds/\nnotes.txt\nb.mcstructure\n");
        assert_eq!(folders, ["builds/"]);
        assert_eq!(files, ["a.litematic", "b.mcstructure"]);
    }
}
