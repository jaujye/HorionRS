//! World-space drawing: ESP boxes, tracers, container boxes and chunk borders.
//!
//! Four small geometries are uploaded once per session and dimension; every frame
//! places instances of them in named frame groups, which expire by themselves when a
//! module is turned off.

use crate::{Module, State};
use mod_api::{
    bindings::cinnabar::extension::{gameplay, player_state, terrain},
    drawing::{api, instance},
};

/// Longest tracer drawn, kept inside the host's 64-block primitive extent.
const MAX_TRACER_BLOCKS: f32 = 60.0;
/// How far below the eye a tracer starts, so it is not a single point on screen.
const TRACER_DROP: f64 = 0.35;
const CHEST_RANGE: f32 = 64.0;
const CHEST_LIMIT: u32 = 128;
const CHUNK: i32 = 16;
/// Height of the chunk-border cage around the player, in blocks.
const BORDER_HEIGHT: i32 = 60;

const CONTAINERS: [&str; 5] = [
    "minecraft:chest",
    "minecraft:trapped_chest",
    "minecraft:barrel",
    "minecraft:shulker_box",
    "minecraft:undyed_shulker_box",
];
const ENDER_CHESTS: [&str; 1] = ["minecraft:ender_chest"];

type Color = (f32, f32, f32, f32);
const PLAYER: Color = (0.2, 0.9, 1.0, 1.0);
const MOB: Color = (1.0, 0.65, 0.1, 1.0);
const HURT: Color = (1.0, 0.15, 0.15, 1.0);
const CONTAINER: Color = (1.0, 0.8, 0.2, 1.0);
const ENDER: Color = (0.7, 0.3, 1.0, 1.0);
const BLUE: Color = (0.25, 0.25, 1.0, 1.0);
const CYAN: Color = (0.0, 0.6, 0.6, 1.0);
const YELLOW: Color = (1.0, 1.0, 0.0, 1.0);
const RED: Color = (1.0, 0.0, 0.0, 1.0);
/// Per-block grid lines on the chunk's four walls, dimmer than the 2-block marks.
const GRID: Color = (0.85, 0.85, 0.85, 0.45);

/// Unit geometries, scaled and placed per instance.
#[derive(Clone, Copy)]
pub struct Geometry {
    /// All twelve edges of the unit cube as one path.
    cube: api::Handle,
    /// The diagonal from the origin to (1, 1, 1); a scale of the delta makes any segment.
    diagonal: api::Handle,
    /// A vertical unit line.
    vertical: api::Handle,
    /// A closed unit square in the XZ plane.
    ring: api::Handle,
}

pub fn distance(a: (f32, f32, f32), b: (f32, f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)).sqrt()
}

fn line(points: &[[f32; 3]], closed: bool) -> api::GeometrySpec {
    api::GeometrySpec::Line(api::Polyline {
        vertices: points
            .iter()
            .map(|p| api::Vertex {
                position: (p[0], p[1], p[2]),
                color: (1.0, 1.0, 1.0, 1.0),
                uv: (0.0, 0.0),
                data: (0.0, 0.0, 0.0, 0.0),
            })
            .collect(),
        closed,
    })
}

fn upload() -> Result<Geometry, api::DrawError> {
    const O: f32 = 0.0;
    const I: f32 = 1.0;
    let cube = [
        [O, O, O], [I, O, O], [I, I, O], [O, I, O], [O, O, O], [O, O, I], [I, O, I], [I, O, O],
        [I, O, I], [I, I, I], [I, I, O], [I, I, I], [O, I, I], [O, I, O], [O, I, I], [O, O, I],
    ];
    Ok(Geometry {
        cube: api::create_geometry(&line(&cube, false))?,
        diagonal: api::create_geometry(&line(&[[O, O, O], [I, I, I]], false))?,
        vertical: api::create_geometry(&line(&[[O, O, O], [O, I, O]], false))?,
        ring: api::create_geometry(&line(&[[O, O, O], [I, O, O], [I, O, I], [O, O, I]], true))?,
    })
}

/// One instance of `geometry` at a world origin with a per-axis scale.
fn place(
    geometry: api::Handle,
    dimension: i32,
    origin: (f64, f64, f64),
    scale: (f32, f32, f32),
    tint: Color,
    through_walls: bool,
) -> api::Instance {
    let mut draw = instance(
        geometry,
        api::Anchor::World(api::WorldAnchor { dimension, origin }),
    );
    draw.transform.scale = scale;
    draw.tint = tint;
    draw.width = 2.0;
    draw.width_mode = api::WidthMode::Pixels;
    if through_walls {
        draw.depth = api::Depth::Always;
    }
    draw
}

/// Publishes this frame's world drawing for every enabled world module.
pub fn world(
    state: &mut State,
    world: &player_state::WorldObservation,
    frame: Option<&gameplay::Snapshot>,
    actors: &[player_state::ObservedActor],
    local: u64,
) {
    let esp = state.enabled(Module::Esp);
    let tracers = state.enabled(Module::Tracers);
    let chests = state.enabled(Module::ChestEsp);
    let borders = state.enabled(Module::ChunkBorders);
    if !(esp || tracers || chests || borders) {
        return;
    }
    let permissions = api::capabilities();
    if !permissions.contains(api::Permissions::WORLD_DRAW) {
        state.note::<(), _>("drawing", Err("world_draw grant missing"));
        return;
    }
    let through_walls = permissions.contains(api::Permissions::RENDER_THROUGH_WALLS);
    let geometry = match state.geometry {
        Some(geometry) => geometry,
        None => {
            let Some(geometry) = state.note("drawing", upload()) else {
                return;
            };
            state.geometry = Some(geometry);
            geometry
        }
    };
    let dimension = world.dimension;

    if esp {
        let draws: Vec<_> = actors
            .iter()
            .filter(|o| o.actor.runtime_id != local)
            .map(|o| {
                let (min, max) = bounds(&o.actor);
                place(
                    geometry.cube,
                    dimension,
                    (min.0.into(), min.1.into(), min.2.into()),
                    (max.0 - min.0, max.1 - min.1, max.2 - min.2),
                    actor_color(&o.actor),
                    through_walls,
                )
            })
            .collect();
        group(state, "horionrs_esp", &draws);
    }

    if tracers && let Some(frame) = frame {
        let start = (
            f64::from(frame.eye.x),
            f64::from(frame.eye.y) - TRACER_DROP,
            f64::from(frame.eye.z),
        );
        let draws: Vec<_> = actors
            .iter()
            .filter(|o| o.actor.runtime_id != local)
            .filter_map(|o| {
                let (min, max) = bounds(&o.actor);
                let mut delta = (
                    (min.0 + max.0) * 0.5 - start.0 as f32,
                    (min.1 + max.1) * 0.5 - start.1 as f32,
                    (min.2 + max.2) * 0.5 - start.2 as f32,
                );
                let length = distance(delta, (0.0, 0.0, 0.0));
                if !length.is_finite() || length < 0.5 {
                    return None;
                }
                if length > MAX_TRACER_BLOCKS {
                    let shrink = MAX_TRACER_BLOCKS / length;
                    delta = (delta.0 * shrink, delta.1 * shrink, delta.2 * shrink);
                }
                Some(place(
                    geometry.diagonal,
                    dimension,
                    start,
                    delta,
                    actor_color(&o.actor),
                    through_walls,
                ))
            })
            .collect();
        group(state, "horionrs_tracers", &draws);
    }

    if chests && frame.is_some() {
        let mut draws = Vec::new();
        for (identifiers, color) in [(&CONTAINERS[..], CONTAINER), (&ENDER_CHESTS[..], ENDER)] {
            let names: Vec<String> = identifiers.iter().map(|name| (*name).to_owned()).collect();
            // A search is a subscription: it returns nothing at first and fills in over frames.
            let found = terrain::find_blocks(&names, CHEST_RANGE, CHEST_LIMIT);
            for position in state.note("chestesp", found).unwrap_or_default() {
                draws.push(place(
                    geometry.cube,
                    dimension,
                    (position.x.into(), position.y.into(), position.z.into()),
                    (1.0, 1.0, 1.0),
                    color,
                    through_walls,
                ));
            }
        }
        group(state, "horionrs_chests", &draws);
    }

    if borders {
        let draws = chunk_borders(geometry, dimension, world.position);
        group(state, "horionrs_chunks", &draws);
    }
}

fn group(state: &mut State, name: &str, draws: &[api::Instance]) {
    let result = api::replace_frame_group(name, draws);
    if let Err(error) = &result
        && error.code == api::ErrorCode::StaleHandle
    {
        // The session moved on under us; upload the geometry again next frame.
        state.geometry = None;
        return;
    }
    state.note(name, result);
}

/// The union of the actor's boxes, or a player-sized box at its feet when it has none.
fn bounds(actor: &player_state::Actor) -> ((f32, f32, f32), (f32, f32, f32)) {
    let mut boxes = actor.boxes.iter();
    let Some(first) = boxes.next() else {
        let (x, y, z) = actor.position;
        return ((x - 0.3, y, z - 0.3), (x + 0.3, y + 1.8, z + 0.3));
    };
    let (mut min, mut max) = (first.min, first.max);
    for other in boxes {
        min = (min.0.min(other.min.0), min.1.min(other.min.1), min.2.min(other.min.2));
        max = (max.0.max(other.max.0), max.1.max(other.max.1), max.2.max(other.max.2));
    }
    // A degenerate box would be an invalid scale-free smear; give it a visible minimum.
    max = (max.0.max(min.0 + 0.05), max.1.max(min.1 + 0.05), max.2.max(min.2 + 0.05));
    (min, max)
}

fn actor_color(actor: &player_state::Actor) -> Color {
    if actor.hurt {
        HURT
    } else if actor.player {
        PLAYER
    } else {
        MOB
    }
}

/// Java's F3+G cage: blue chunk corners and 16-block levels, cyan and yellow subdivisions
/// on the current chunk's faces, and red corners of the eight neighbouring chunks.
fn chunk_borders(geometry: Geometry, dimension: i32, feet: (f32, f32, f32)) -> Vec<api::Instance> {
    let chunk_x = (feet.0.floor() as i32).div_euclid(CHUNK) * CHUNK;
    let chunk_z = (feet.2.floor() as i32).div_euclid(CHUNK) * CHUNK;
    let base = (feet.1.floor() as i32).div_euclid(2) * 2 - BORDER_HEIGHT / 2;
    let height = BORDER_HEIGHT as f32;
    let mut draws = Vec::new();
    let mut vertical = |x: i32, z: i32, color: Color| {
        draws.push(place(
            geometry.vertical,
            dimension,
            (x.into(), base.into(), z.into()),
            (1.0, height, 1.0),
            color,
            false,
        ));
    };
    // Corners of the 3x3 chunk neighbourhood: the middle four belong to this chunk.
    for ix in -1..=2 {
        for iz in -1..=2 {
            let own = (0..=1).contains(&ix) && (0..=1).contains(&iz);
            vertical(
                chunk_x + ix * CHUNK,
                chunk_z + iz * CHUNK,
                if own { BLUE } else { RED },
            );
        }
    }
    // Every block along the four faces of this chunk: a per-block grid on each wall.
    for step in 1..CHUNK {
        let color = if step % 4 == 0 {
            CYAN
        } else if step % 2 == 0 {
            YELLOW
        } else {
            GRID
        };
        vertical(chunk_x + step, chunk_z, color);
        vertical(chunk_x + step, chunk_z + CHUNK, color);
        vertical(chunk_x, chunk_z + step, color);
        vertical(chunk_x + CHUNK, chunk_z + step, color);
    }
    for y in base..=base + BORDER_HEIGHT {
        let color = if y.rem_euclid(16) == 0 {
            BLUE
        } else if y.rem_euclid(8) == 0 {
            CYAN
        } else if y.rem_euclid(2) == 0 {
            YELLOW
        } else {
            GRID
        };
        draws.push(place(
            geometry.ring,
            dimension,
            (chunk_x.into(), y.into(), chunk_z.into()),
            (CHUNK as f32, 1.0, CHUNK as f32),
            color,
            false,
        ));
    }
    draws
}
