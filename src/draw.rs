//! World-space drawing: ESP boxes, tracers, container boxes, chunk borders and the block
//! outline, plus the chunk counter's terrain and actor counts.
//!
//! Four small geometries are uploaded once per session and dimension; every frame
//! places instances of them in named frame groups, which expire by themselves when a
//! module is turned off.

use crate::{Module, P, State};
use mod_api::{
    bindings::cinnabar::extension::{gameplay, player_state, terrain},
    drawing::{api, instance},
};

/// Longest tracer drawn, kept inside the host's 64-block primitive extent.
const MAX_TRACER_BLOCKS: f32 = 60.0;
/// How far below the eye a tracer starts, so it is not a single point on screen.
const TRACER_DROP: f64 = 0.35;
const CHEST_LIMIT: u32 = 128;
const CHUNK: i32 = 16;
/// The counter searches as far as terrain reads reach, keeping the nearest blocks.
const COUNT_RANGE: f32 = 128.0;
const COUNT_LIMIT: u32 = 1024;
/// Outline boxes stand this far off the block faces so they do not z-fight them.
const OUTLINE_INSET: f32 = 0.004;

/// Every container in one terrain search: searches are limited to four per callback, and the
/// chunk counter needs three.
const CONTAINERS: [&str; 6] = [
    "minecraft:chest",
    "minecraft:trapped_chest",
    "minecraft:barrel",
    "minecraft:shulker_box",
    "minecraft:undyed_shulker_box",
    "minecraft:ender_chest",
];
const ITEM: &str = "minecraft:item";

type Color = (f32, f32, f32, f32);
const PLAYER: Color = (0.2, 0.9, 1.0, 1.0);
const MOB: Color = (1.0, 0.65, 0.1, 1.0);
const ITEM_COLOR: Color = (1.0, 1.0, 1.0, 1.0);
const HURT: Color = (1.0, 0.15, 0.15, 1.0);
const CONTAINER: Color = (1.0, 0.8, 0.2, 1.0);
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

/// What the player's chunk holds, for the bottom-left counter.
#[derive(Clone, Default, PartialEq)]
pub struct ChunkCounts {
    pub chunk: (i32, i32),
    pub hoppers: usize,
    pub pistons: usize,
    pub sticky: usize,
    pub entities: usize,
    pub items: usize,
    pub players: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum ActorKind {
    Player,
    Item,
    Mob,
}

fn kind(actor: &player_state::Actor) -> ActorKind {
    if actor.player {
        ActorKind::Player
    } else if actor.identifier == ITEM {
        ActorKind::Item
    } else {
        ActorKind::Mob
    }
}

pub fn distance(a: (f32, f32, f32), b: (f32, f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)).sqrt()
}

fn chunk_of(x: f32, z: f32) -> (i32, i32) {
    (
        (x.floor() as i32).div_euclid(CHUNK),
        (z.floor() as i32).div_euclid(CHUNK),
    )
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

/// How an instance is stroked.
#[derive(Clone, Copy)]
struct Stroke {
    width: f32,
    through_walls: bool,
}

const THIN: Stroke = Stroke {
    width: 2.0,
    through_walls: false,
};

/// One instance of `geometry` at a world origin with a per-axis scale.
fn place(
    geometry: api::Handle,
    dimension: i32,
    origin: (f64, f64, f64),
    scale: (f32, f32, f32),
    tint: Color,
    stroke: Stroke,
) -> api::Instance {
    let mut draw = instance(
        geometry,
        api::Anchor::World(api::WorldAnchor { dimension, origin }),
    );
    draw.transform.scale = scale;
    draw.tint = tint;
    draw.width = stroke.width;
    draw.width_mode = api::WidthMode::Pixels;
    if stroke.through_walls {
        draw.depth = api::Depth::Always;
    }
    draw
}

/// Counts the chunk counter's blocks and actors; runs without the drawing grant.
fn count(
    state: &mut State,
    world: &player_state::WorldObservation,
    frame: Option<&gameplay::Snapshot>,
    actors: &[player_state::ObservedActor],
    local: u64,
) {
    let chunk = chunk_of(world.position.0, world.position.2);
    let mut counts = state
        .counts
        .clone()
        .filter(|counts| counts.chunk == chunk)
        .unwrap_or(ChunkCounts {
            chunk,
            ..ChunkCounts::default()
        });
    if frame.is_some() {
        for (p, identifier, slot) in [
            (P::CountHoppers, "minecraft:hopper", &mut counts.hoppers),
            (P::CountPistons, "minecraft:piston", &mut counts.pistons),
            (P::CountSticky, "minecraft:sticky_piston", &mut counts.sticky),
        ] {
            if !state.flag(p) {
                continue;
            }
            let found = terrain::find_blocks(&[identifier.to_owned()], COUNT_RANGE, COUNT_LIMIT);
            *slot = state
                .note("chunkcount", found)
                .unwrap_or_default()
                .iter()
                .filter(|b| (b.x.div_euclid(CHUNK), b.z.div_euclid(CHUNK)) == chunk)
                .count();
        }
    }
    let (mut entities, mut items, mut players) = (0, 0, 0);
    for observed in actors {
        let actor = &observed.actor;
        if actor.runtime_id == local || chunk_of(actor.position.0, actor.position.2) != chunk {
            continue;
        }
        match kind(actor) {
            ActorKind::Player => players += 1,
            ActorKind::Item => items += 1,
            ActorKind::Mob => entities += 1,
        }
    }
    (counts.entities, counts.items, counts.players) = (entities, items, players);
    state.counts = Some(counts);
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
    let outline = state.enabled(Module::Outline);
    if borders && state.flag(P::CountOn) {
        count(state, world, frame, actors, local);
    } else {
        state.counts = None;
    }
    if !(esp || tracers || chests || borders || outline) {
        return;
    }
    let permissions = api::capabilities();
    if !permissions.contains(api::Permissions::WORLD_DRAW) {
        state.note::<(), _>("drawing", Err("world_draw grant missing"));
        return;
    }
    let walls_granted = permissions.contains(api::Permissions::RENDER_THROUGH_WALLS);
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

    let container_tracers = tracers && state.flag(P::TrContainers);
    let containers = if (chests || container_tracers) && frame.is_some() {
        let names: Vec<String> = CONTAINERS.iter().map(|name| (*name).to_owned()).collect();
        // A search is a subscription: it returns nothing at first and fills in over frames.
        let found = terrain::find_blocks(&names, state.value(P::ChestRange), CHEST_LIMIT);
        state.note("chestesp", found).unwrap_or_default()
    } else {
        Vec::new()
    };

    if esp {
        let stroke = Stroke {
            width: state.value(P::EspWidth),
            through_walls: walls_granted && state.flag(P::EspWalls),
        };
        let (players, mobs) = (state.flag(P::EspPlayers), state.flag(P::EspMobs));
        let draws: Vec<_> = actors
            .iter()
            .filter(|o| o.actor.runtime_id != local)
            .filter(|o| match kind(&o.actor) {
                ActorKind::Player => players,
                ActorKind::Mob => mobs,
                ActorKind::Item => false,
            })
            .map(|o| {
                let (min, max) = bounds(&o.actor);
                place(
                    geometry.cube,
                    dimension,
                    (min.0.into(), min.1.into(), min.2.into()),
                    (max.0 - min.0, max.1 - min.1, max.2 - min.2),
                    actor_color(&o.actor),
                    stroke,
                )
            })
            .collect();
        group(state, "horionrs_esp", &draws);
    }

    if tracers && let Some(frame) = frame {
        let stroke = Stroke {
            width: state.value(P::TrWidth),
            through_walls: walls_granted,
        };
        let start = (
            f64::from(frame.eye.x),
            f64::from(frame.eye.y) - TRACER_DROP,
            f64::from(frame.eye.z),
        );
        let (players, mobs, items) = (
            state.flag(P::TrPlayers),
            state.flag(P::TrMobs),
            state.flag(P::TrItems),
        );
        let actor_targets = actors
            .iter()
            .filter(|o| o.actor.runtime_id != local)
            .filter(|o| match kind(&o.actor) {
                ActorKind::Player => players,
                ActorKind::Mob => mobs,
                ActorKind::Item => items,
            })
            .map(|o| {
                let (min, max) = bounds(&o.actor);
                let centre = (
                    (min.0 + max.0) * 0.5,
                    (min.1 + max.1) * 0.5,
                    (min.2 + max.2) * 0.5,
                );
                (centre, actor_color(&o.actor))
            });
        let container_targets = containers
            .iter()
            .filter(|_| container_tracers)
            .map(|b| {
                let centre = (b.x as f32 + 0.5, b.y as f32 + 0.5, b.z as f32 + 0.5);
                (centre, CONTAINER)
            });
        let draws: Vec<_> = actor_targets
            .chain(container_targets)
            .filter_map(|(target, color)| {
                let mut delta = (
                    target.0 - start.0 as f32,
                    target.1 - start.1 as f32,
                    target.2 - start.2 as f32,
                );
                let length = distance(delta, (0.0, 0.0, 0.0));
                if !length.is_finite() || length < 0.5 {
                    return None;
                }
                if length > MAX_TRACER_BLOCKS {
                    let shrink = MAX_TRACER_BLOCKS / length;
                    delta = (delta.0 * shrink, delta.1 * shrink, delta.2 * shrink);
                }
                Some(place(geometry.diagonal, dimension, start, delta, color, stroke))
            })
            .collect();
        group(state, "horionrs_tracers", &draws);
    }

    if chests && frame.is_some() {
        let stroke = Stroke {
            width: state.value(P::ChestWidth),
            through_walls: walls_granted,
        };
        let draws: Vec<_> = containers
            .iter()
            .map(|b| {
                place(
                    geometry.cube,
                    dimension,
                    (b.x.into(), b.y.into(), b.z.into()),
                    (1.0, 1.0, 1.0),
                    CONTAINER,
                    stroke,
                )
            })
            .collect();
        group(state, "horionrs_chests", &draws);
    }

    if borders {
        let height = state.value(P::ChunkHeight) as i32 / 2 * 2;
        let draws = chunk_borders(
            geometry,
            dimension,
            world.position,
            height,
            state.flag(P::ChunkGrid),
        );
        group(state, "horionrs_chunks", &draws);
    }

    if outline {
        let target = gameplay::read_block_target().ok().flatten();
        let draws: Vec<_> = target
            .map(|centre| {
                let color = if state.flag(P::OutRainbow) {
                    rainbow(state.clock * state.value(P::OutRainbowSpeed))
                } else {
                    (
                        state.value(P::OutRed),
                        state.value(P::OutGreen),
                        state.value(P::OutBlue),
                        1.0,
                    )
                };
                let offset = 0.5 + OUTLINE_INSET;
                let side = 1.0 + 2.0 * OUTLINE_INSET;
                place(
                    geometry.cube,
                    dimension,
                    (
                        f64::from(centre.x - offset),
                        f64::from(centre.y - offset),
                        f64::from(centre.z - offset),
                    ),
                    (side, side, side),
                    color,
                    Stroke {
                        width: state.value(P::OutWidth),
                        through_walls: walls_granted && state.flag(P::OutWalls),
                    },
                )
            })
            .into_iter()
            .collect();
        group(state, "horionrs_outline", &draws);
    }
}

/// A fully saturated colour whose hue cycles once per unit of `phase`.
fn rainbow(phase: f32) -> Color {
    let hue = phase.rem_euclid(1.0) * 6.0;
    let x = 1.0 - (hue % 2.0 - 1.0).abs();
    let (r, g, b) = match hue as u32 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    };
    (r, g, b, 1.0)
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
    } else {
        match kind(actor) {
            ActorKind::Player => PLAYER,
            ActorKind::Item => ITEM_COLOR,
            ActorKind::Mob => MOB,
        }
    }
}

/// Java's F3+G cage: blue chunk corners and 16-block levels, cyan and yellow subdivisions
/// (and with `grid`, every block) on the current chunk's faces, and red corners of the eight
/// neighbouring chunks. `height` is the cage height in blocks, centred on the feet.
fn chunk_borders(
    geometry: Geometry,
    dimension: i32,
    feet: (f32, f32, f32),
    height: i32,
    grid: bool,
) -> Vec<api::Instance> {
    let chunk_x = (feet.0.floor() as i32).div_euclid(CHUNK) * CHUNK;
    let chunk_z = (feet.2.floor() as i32).div_euclid(CHUNK) * CHUNK;
    let base = (feet.1.floor() as i32).div_euclid(2) * 2 - height / 2;
    let mut draws = Vec::new();
    let mut vertical = |x: i32, z: i32, color: Color| {
        draws.push(place(
            geometry.vertical,
            dimension,
            (x.into(), base.into(), z.into()),
            (1.0, height as f32, 1.0),
            color,
            THIN,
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
    let step_by = if grid { 1 } else { 2 };
    for step in (step_by..CHUNK).step_by(step_by as usize) {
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
    for y in (base..=base + height).step_by(step_by as usize) {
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
            THIN,
        ));
    }
    draws
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_round_toward_negative_infinity() {
        assert_eq!(chunk_of(-0.5, 15.9), (-1, 0));
        assert_eq!(chunk_of(16.0, -16.0), (1, -1));
    }

    #[test]
    fn rainbow_stays_in_range() {
        for i in 0..100 {
            let (r, g, b, _) = rainbow(i as f32 * 0.037 - 1.0);
            assert!([r, g, b].iter().all(|c| (0.0..=1.0).contains(c)));
        }
    }
}
