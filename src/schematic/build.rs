//! Easy Place and Printer: placing schematic blocks through the HorionRS client fork.
//!
//! The mod picks the cell and a solid neighbour to click, selects the hotbar slot holding the
//! block's item (`horionrs.slot`) and aims block use at that neighbour's face (`horionrs.use`).
//! The client then runs its ordinary placement, so reach, game mode, prediction and server
//! validation are unchanged. Easy Place aims at the missing block under the crosshair for the
//! player's own clicks; Printer places nearby missing blocks while the use button is held.

use super::{Placed, Status, model::Block};
use mod_api::bindings::cinnabar::extension::{events, gameplay, item_use, player_state, terrain};

const USE_CUE: &str = "horionrs.use";
const SLOT_CUE: &str = "horionrs.slot";
/// Eye distance within which blocks are aimed at; vanilla survival reach is a little longer.
const REACH: f32 = 4.5;
/// The terrain window around the eye: one full query, aligned so small moves reuse it.
const WINDOW: i32 = mod_api::MAX_TERRAIN_EXTENT as i32;
const WINDOW_ALIGN: i32 = 4;
/// Seconds before the Printer tries the same cell again.
const RETRY_SECONDS: f32 = 1.0;
/// The physical button that holds the Printer, the default use binding.
const USE_BUTTON: &str = "MouseRight";

/// What the terrain window knows about one cell.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Cell {
    Unknown,
    Empty,
    Solid,
}

pub struct Builder {
    window: Option<Window>,
    stamp: Option<terrain::Stamp>,
    /// Cells the Printer recently aimed at, with the clock time of the attempt.
    tried: Vec<((i32, i32, i32), f32)>,
    /// Why nothing is being placed, for the HUD.
    pub hint: Option<String>,
}

struct Window {
    min: (i32, i32, i32),
    cells: Vec<Cell>,
}

impl Window {
    fn get(&self, (x, y, z): (i32, i32, i32)) -> Cell {
        let (lx, ly, lz) = (x - self.min.0, y - self.min.1, z - self.min.2);
        if !(0..WINDOW).contains(&lx) || !(0..WINDOW).contains(&ly) || !(0..WINDOW).contains(&lz) {
            return Cell::Unknown;
        }
        self.cells[((lx * WINDOW + lz) * WINDOW + ly) as usize]
    }
}

/// What one frame of building needs from the rest of the mod.
pub struct Frame<'a> {
    pub placed: &'a Placed,
    pub origin: (i32, i32, i32),
    pub easy_place: bool,
    pub printer: bool,
    pub use_held: bool,
    pub clock: f32,
}

impl Builder {
    pub const fn new() -> Self {
        Self {
            window: None,
            stamp: None,
            tried: Vec::new(),
            hint: None,
        }
    }

    /// Aims block use for this frame, emitting the client cues.
    pub fn frame(&mut self, frame: Frame) {
        self.hint = None;
        let Some(camera) = gameplay::read_camera().ok().flatten() else {
            return;
        };
        let eye = (camera.position.x, camera.position.y, camera.position.z);
        self.refresh_window(eye);
        let Some(window) = &self.window else {
            return;
        };
        let hotbar = hotbar();
        self.tried.retain(|(_, at)| frame.clock - *at < RETRY_SECONDS);

        let target = if frame.printer && frame.use_held {
            self.printer_target(&frame, window, eye, &hotbar)
        } else if frame.easy_place {
            easy_place_target(&frame, window, eye, (camera.yaw, camera.pitch))
        } else {
            None
        };
        let Some(cell) = target else {
            return;
        };
        let local = (cell.0 - frame.origin.0, cell.1 - frame.origin.1, cell.2 - frame.origin.2);
        let block = &frame.placed.palette[frame.placed.cells[frame.placed.index(local)] as usize];
        let item = item_for(block);
        let Some(slot) = hotbar.slots.iter().position(|id| id.as_deref() == Some(item.as_str())) else {
            self.hint = Some(format!("快捷欄沒有 {}", item.trim_start_matches("minecraft:")));
            return;
        };
        let Some((support, face)) = support(window, cell) else {
            self.hint = Some("旁邊沒有可以點擊的方塊".into());
            return;
        };
        if hotbar.selected != Some(slot as u8) {
            let _ = events::emit(SLOT_CUE, &[slot as f32]);
            // Aim only once the right item is in hand.
            return;
        }
        let split = |v: i32| (v.div_euclid(65536) as f32, v.rem_euclid(65536) as f32);
        let (xh, xl) = split(support.0);
        let (zh, zl) = split(support.2);
        let _ = events::emit(USE_CUE, &[xh, xl, support.1 as f32, zh, zl, f32::from(face)]);
        if frame.printer && frame.use_held {
            self.tried.push((cell, frame.clock));
            let _ = item_use::pulse_use();
        }
    }

    /// Keeps the terrain window around the eye subscribed and decoded.
    fn refresh_window(&mut self, eye: (f32, f32, f32)) {
        let align = |v: f32| ((v.floor() as i32 - WINDOW / 2 + 2).div_euclid(WINDOW_ALIGN)) * WINDOW_ALIGN;
        let min = (align(eye.0), align(eye.1), align(eye.2));
        if self.window.as_ref().is_some_and(|w| w.min != min) {
            self.window = None;
            self.stamp = None;
        }
        let query = terrain::RegionQuery {
            min: terrain::Position { x: min.0, y: min.1, z: min.2 },
            max: terrain::Position {
                x: min.0 + WINDOW,
                y: min.1 + WINDOW,
                z: min.2 + WINDOW,
            },
            geometry: terrain::Geometry::empty(),
        };
        if let Ok(terrain::ReadResult::Changed(region)) = terrain::read_region(query, self.stamp) {
            self.stamp = Some(region.stamp);
            let empty: Vec<bool> = region
                .palette
                .iter()
                .map(|state| super::empty(state.identifier.as_deref()))
                .collect();
            let cells = (0..(WINDOW * WINDOW * WINDOW) as usize)
                .map(|cell| {
                    let loaded = region
                        .loaded
                        .get(cell / 64)
                        .is_some_and(|word| word >> (cell % 64) & 1 == 1);
                    if !loaded {
                        return Cell::Unknown;
                    }
                    match region.states.get(cell) {
                        Some(&slot) if !empty.get(slot as usize).copied().unwrap_or(true) => Cell::Solid,
                        _ => Cell::Empty,
                    }
                })
                .collect();
            self.window = Some(Window { min, cells });
        }
    }

    /// The nearest reachable missing block, bottom layers first, that the hotbar can place.
    fn printer_target(
        &self,
        frame: &Frame,
        window: &Window,
        eye: (f32, f32, f32),
        hotbar: &Hotbar,
    ) -> Option<(i32, i32, i32)> {
        let reach = REACH.ceil() as i32;
        let base = (eye.0.floor() as i32, eye.1.floor() as i32, eye.2.floor() as i32);
        let mut best: Option<((i32, i32, i32), (i32, f32))> = None;
        for dx in -reach..=reach {
            for dy in -reach..=reach {
                for dz in -reach..=reach {
                    let cell = (base.0 + dx, base.1 + dy, base.2 + dz);
                    let distance = distance(eye, cell);
                    if distance > REACH || self.tried.iter().any(|(c, _)| *c == cell) {
                        continue;
                    }
                    let Some(index) = placed_index(frame, cell) else {
                        continue;
                    };
                    if !wanted(frame.placed, index) || window.get(cell) != Cell::Empty {
                        continue;
                    }
                    let block = &frame.placed.palette[frame.placed.cells[index] as usize];
                    let item = item_for(block);
                    if !hotbar.slots.iter().any(|id| id.as_deref() == Some(item.as_str()))
                        || support(window, cell).is_none()
                    {
                        continue;
                    }
                    let key = (cell.1, distance);
                    if best.is_none_or(|(_, k)| key.0 < k.0 || (key.0 == k.0 && key.1 < k.1)) {
                        best = Some((cell, key));
                    }
                }
            }
        }
        best.map(|(cell, _)| cell)
    }
}

/// Unit view direction for a camera yaw and pitch in radians.
pub fn look((yaw, pitch): (f32, f32)) -> (f32, f32, f32) {
    (-yaw.sin() * pitch.cos(), -pitch.sin(), -yaw.cos() * pitch.cos())
}

/// The first missing schematic block along the view ray, stopping at real terrain.
fn easy_place_target(
    frame: &Frame,
    window: &Window,
    eye: (f32, f32, f32),
    (yaw, pitch): (f32, f32),
) -> Option<(i32, i32, i32)> {
    let direction = look((yaw, pitch));
    for cell in ray_cells(eye, direction, REACH) {
        if window.get(cell) == Cell::Solid {
            return None;
        }
        if let Some(index) = placed_index(frame, cell)
            && wanted(frame.placed, index)
        {
            return Some(cell);
        }
    }
    None
}

/// Block cells a ray passes through, nearest first (Amanatides and Woo).
fn ray_cells(origin: (f32, f32, f32), direction: (f32, f32, f32), reach: f32) -> Vec<(i32, i32, i32)> {
    let o = [origin.0, origin.1, origin.2];
    let d = [direction.0, direction.1, direction.2];
    let mut cell = o.map(|v| v.floor() as i32);
    let step = d.map(|v| if v > 0.0 { 1 } else { -1 });
    let mut next = [0.0f32; 3];
    let mut delta = [f32::INFINITY; 3];
    for axis in 0..3 {
        if d[axis] != 0.0 {
            delta[axis] = (1.0 / d[axis]).abs();
            let edge = if d[axis] > 0.0 { cell[axis] as f32 + 1.0 } else { cell[axis] as f32 };
            next[axis] = (edge - o[axis]) / d[axis];
        } else {
            next[axis] = f32::INFINITY;
        }
    }
    let mut cells = vec![(cell[0], cell[1], cell[2])];
    loop {
        let axis = (0..3).min_by(|a, b| next[*a].total_cmp(&next[*b])).unwrap_or(0);
        if next[axis] > reach {
            return cells;
        }
        cell[axis] += step[axis];
        next[axis] += delta[axis];
        cells.push((cell[0], cell[1], cell[2]));
    }
}

fn distance(eye: (f32, f32, f32), cell: (i32, i32, i32)) -> f32 {
    let d = |e: f32, c: i32| e - (c as f32 + 0.5);
    (d(eye.0, cell.0).powi(2) + d(eye.1, cell.1).powi(2) + d(eye.2, cell.2).powi(2)).sqrt()
}

fn placed_index(frame: &Frame, cell: (i32, i32, i32)) -> Option<usize> {
    let local = (cell.0 - frame.origin.0, cell.1 - frame.origin.1, cell.2 - frame.origin.2);
    let (sx, sy, sz) = frame.placed.size;
    ((0..sx).contains(&local.0) && (0..sy).contains(&local.1) && (0..sz).contains(&local.2))
        .then(|| frame.placed.index(local))
}

/// The schematic still needs a block here and the spot is not known to be taken.
fn wanted(placed: &Placed, index: usize) -> bool {
    matches!(placed.status[index], Status::Missing | Status::Unknown)
}

/// A solid neighbour to click and the face of it that touches `cell`, preferring the floor.
fn support(window: &Window, cell: (i32, i32, i32)) -> Option<((i32, i32, i32), u8)> {
    let (x, y, z) = cell;
    // Neighbour offset and the neighbour's face pointing back at `cell`.
    let options = [
        ((x, y - 1, z), 1),
        ((x, y, z - 1), 3),
        ((x, y, z + 1), 2),
        ((x - 1, y, z), 5),
        ((x + 1, y, z), 4),
        ((x, y + 1, z), 0),
    ];
    options
        .into_iter()
        .find(|(neighbour, _)| window.get(*neighbour) == Cell::Solid)
}

struct Hotbar {
    /// Item identifiers of slots 0..8.
    slots: Vec<Option<String>>,
    selected: Option<u8>,
}

fn hotbar() -> Hotbar {
    let Some(equipment) = player_state::read_equipment().ok().flatten() else {
        return Hotbar {
            slots: Vec::new(),
            selected: None,
        };
    };
    Hotbar {
        slots: equipment
            .inventory
            .iter()
            .take(9)
            .map(|slot| slot.item.as_ref().and_then(|item| item.identifier.clone()))
            .collect(),
        selected: equipment.selected_slot,
    }
}

/// The item that places `block`; most blocks share their identifier with their item.
pub fn item_for(block: &Block) -> String {
    let short = block.name.trim_start_matches("minecraft:");
    let item = match short {
        "wooden_door" => "oak_door",
        "standing_sign" | "wall_sign" => "oak_sign",
        "redstone_wire" => "redstone",
        "reeds" => "sugar_cane",
        "unpowered_repeater" | "powered_repeater" => "repeater",
        "unpowered_comparator" | "powered_comparator" => "comparator",
        "unlit_redstone_torch" => "redstone_torch",
        "daylight_detector_inverted" => "daylight_detector",
        "tripwire" | "trip_wire" => "string",
        "cocoa" => "cocoa_beans",
        "wheat" => "wheat_seeds",
        "carrots" => "carrot",
        "potatoes" => "potato",
        "beetroot" => "beetroot_seeds",
        "melon_stem" => "melon_seeds",
        "pumpkin_stem" => "pumpkin_seeds",
        "water" | "flowing_water" => "water_bucket",
        "lava" | "flowing_lava" => "lava_bucket",
        "standing_banner" | "wall_banner" => "banner",
        other => {
            if let Some(base) = other.strip_prefix("lit_").filter(|b| *b != "pumpkin") {
                return format!("minecraft:{base}");
            }
            if let Some(slab) = other.strip_suffix("_double_slab") {
                return format!("minecraft:{slab}_slab");
            }
            other
        }
    };
    format!("minecraft:{item}")
}

/// Whether the player holds the use button this frame.
pub fn use_held(keys_held: &[String]) -> bool {
    keys_held.iter().any(|key| key == USE_BUTTON)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(name: &str) -> Block {
        Block {
            name: name.into(),
            states: "{}".into(),
        }
    }

    #[test]
    fn items_for_blocks() {
        assert_eq!(item_for(&block("minecraft:stone")), "minecraft:stone");
        assert_eq!(item_for(&block("minecraft:lit_furnace")), "minecraft:furnace");
        assert_eq!(item_for(&block("minecraft:lit_pumpkin")), "minecraft:lit_pumpkin");
        assert_eq!(item_for(&block("minecraft:oak_double_slab")), "minecraft:oak_slab");
        assert_eq!(item_for(&block("minecraft:wooden_door")), "minecraft:oak_door");
    }

    #[test]
    fn rays_walk_adjacent_cells() {
        let cells = ray_cells((0.5, 0.5, 0.5), (1.0, 0.0, 0.0), 3.0);
        assert_eq!(cells, vec![(0, 0, 0), (1, 0, 0), (2, 0, 0), (3, 0, 0)]);
        let cells = ray_cells((0.5, 0.5, 0.5), (0.0, -1.0, 0.0), 1.2);
        assert_eq!(cells, vec![(0, 0, 0), (0, -1, 0)]);
        for pair in ray_cells((0.2, 1.7, 0.3), (0.6, -0.5, 0.62), 5.0).windows(2) {
            let (a, b) = (pair[0], pair[1]);
            assert_eq!((a.0 - b.0).abs() + (a.1 - b.1).abs() + (a.2 - b.2).abs(), 1);
        }
    }

    #[test]
    fn support_prefers_the_floor_and_faces_the_cell() {
        let mut cells = vec![Cell::Empty; (WINDOW * WINDOW * WINDOW) as usize];
        let window = |cells: &Vec<Cell>| Window { min: (0, 0, 0), cells: cells.clone() };
        assert!(support(&window(&cells), (5, 5, 5)).is_none());
        let at = |p: (i32, i32, i32)| ((p.0 * WINDOW + p.2) * WINDOW + p.1) as usize;
        cells[at((6, 5, 5))] = Cell::Solid;
        assert_eq!(support(&window(&cells), (5, 5, 5)), Some(((6, 5, 5), 4)));
        cells[at((5, 4, 5))] = Cell::Solid;
        assert_eq!(support(&window(&cells), (5, 5, 5)), Some(((5, 4, 5), 1)));
    }
}
