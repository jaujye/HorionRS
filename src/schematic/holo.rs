//! The blue hologram layer over missing schematic blocks, like Litematica's ghost overlay.
//!
//! Block grids only take a white tint, so the colour comes from a second, translucent mesh:
//! the outer faces of every shown cell, one mesh per 16³ section. A section is rebuilt only
//! when its shown cells change, one section per frame to stay inside the frame's mutation
//! byte budget; opacity is the instance tint, so changing it needs no rebuild.

use mod_api::drawing::{api, instance};

/// Section side, matching the verification sections.
const SIDE: i32 = 16;
/// Faces per section mesh; about 232 bytes each, well inside the 1 MiB mutation budget.
const MAX_FACES: usize = 2_500;
/// How far faces sit outside the block, so they never z-fight the textured grid.
const GROW: f32 = 0.004;
/// Hologram blue, before opacity.
const BLUE: (f32, f32, f32) = (0.25, 0.55, 1.0);
/// Tries a section gets before it is skipped as too costly.
const MAX_ABORTS: u32 = 3;

/// Unit offsets and face corners (counter-clockwise from outside) for the six directions.
const FACES: [((i32, i32, i32), [[f32; 3]; 4]); 6] = [
    (
        (0, -1, 0),
        [[0., 0., 0.], [1., 0., 0.], [1., 0., 1.], [0., 0., 1.]],
    ),
    (
        (0, 1, 0),
        [[0., 1., 0.], [0., 1., 1.], [1., 1., 1.], [1., 1., 0.]],
    ),
    (
        (0, 0, -1),
        [[0., 0., 0.], [0., 1., 0.], [1., 1., 0.], [1., 0., 0.]],
    ),
    (
        (0, 0, 1),
        [[0., 0., 1.], [1., 0., 1.], [1., 1., 1.], [0., 1., 1.]],
    ),
    (
        (-1, 0, 0),
        [[0., 0., 0.], [0., 0., 1.], [0., 1., 1.], [0., 1., 0.]],
    ),
    (
        (1, 0, 0),
        [[1., 0., 0.], [1., 1., 0.], [1., 1., 1.], [1., 0., 1.]],
    ),
];

#[derive(Default)]
pub struct Holo {
    /// One mesh per section, `None` when it has no shown cells.
    meshes: Vec<Option<api::Handle>>,
    dirty: Vec<bool>,
    /// Where the next dirty-section search starts.
    cursor: usize,
    /// A section had more faces than fit and was cut short.
    pub clipped: bool,
    /// Consecutive tries that ran out of fuel.
    aborts: u32,
}

impl Holo {
    /// Forgets every mesh and marks all `count` sections for building.
    pub fn reset(&mut self, count: usize) {
        self.clear();
        self.meshes = vec![None; count];
        self.dirty = vec![true; count];
    }

    /// Releases every mesh.
    pub fn clear(&mut self) {
        for handle in self.meshes.drain(..).flatten() {
            super::retire(handle);
        }
        self.dirty.clear();
        self.cursor = 0;
        self.clipped = false;
    }

    /// Marks the section holding `cell` (and neighbours whose shared faces change) for rebuild.
    pub fn mark(&mut self, size: (i32, i32, i32), cell: (i32, i32, i32)) {
        let sections = sections(size);
        let (x, y, z) = cell;
        for (dx, dy, dz) in [
            (0, 0, 0),
            (-1, 0, 0),
            (1, 0, 0),
            (0, -1, 0),
            (0, 1, 0),
            (0, 0, -1),
            (0, 0, 1),
        ] {
            let c = (x + dx, y + dy, z + dz);
            if c.0 < 0 || c.1 < 0 || c.2 < 0 || c.0 >= size.0 || c.1 >= size.1 || c.2 >= size.2 {
                continue;
            }
            let s = section_index(sections, (c.0 / SIDE, c.1 / SIDE, c.2 / SIDE));
            if let Some(flag) = self.dirty.get_mut(s) {
                *flag = true;
            }
        }
    }

    /// Rebuilds at most one dirty section. `shown(cell)` says whether a cell is drawn.
    /// `low()` says the frame is running out of fuel; the section then waits for a later frame.
    pub fn step(
        &mut self,
        size: (i32, i32, i32),
        shown: impl Fn((i32, i32, i32)) -> bool,
        low: impl Fn() -> bool,
    ) {
        let count = self.dirty.len();
        let Some(section) = (0..count)
            .map(|i| (self.cursor + i) % count)
            .find(|&i| self.dirty[i])
        else {
            return;
        };
        self.cursor = (section + 1) % count.max(1);
        let sections = sections(size);
        let s = section as i32;
        let base = (
            (s / (sections.1 * sections.2)) * SIDE,
            ((s / sections.2) % sections.1) * SIDE,
            (s % sections.2) * SIDE,
        );
        let Some((mesh, clipped)) = section_mesh(size, base, &shown, &low) else {
            // Out of fuel: retry next frame, but give up on a section that never fits.
            self.aborts += 1;
            if self.aborts >= MAX_ABORTS {
                self.aborts = 0;
                self.dirty[section] = false;
                self.clipped = true;
            } else {
                self.cursor = section;
            }
            return;
        };
        self.aborts = 0;
        self.clipped |= clipped;
        let created = if mesh.indices.is_empty() {
            None
        } else {
            match api::create_geometry(&api::GeometrySpec::Triangles(mesh)) {
                Ok(handle) => Some(handle),
                // Out of budget this frame: try again next frame.
                Err(_) => return,
            }
        };
        if let Some(old) = std::mem::replace(&mut self.meshes[section], created) {
            super::retire(old);
        }
        self.dirty[section] = false;
    }

    /// Instances for every built section at `origin`.
    pub fn draws(
        &self,
        dimension: i32,
        origin: (i32, i32, i32),
        opacity: f32,
    ) -> Vec<api::Instance> {
        let a = opacity.clamp(0.0, 1.0);
        self.meshes
            .iter()
            .flatten()
            .map(|&handle| {
                let mut draw = instance(
                    handle,
                    api::Anchor::Block(api::BlockAnchor {
                        dimension,
                        position: origin,
                    }),
                );
                // Premultiplied blending wants colour already scaled by coverage.
                draw.tint = (BLUE.0 * a, BLUE.1 * a, BLUE.2 * a, a);
                draw
            })
            .collect()
    }
}

fn sections(size: (i32, i32, i32)) -> (i32, i32, i32) {
    let up = |side: i32| (side + SIDE - 1) / SIDE;
    (up(size.0), up(size.1), up(size.2))
}

fn section_index(sections: (i32, i32, i32), (x, y, z): (i32, i32, i32)) -> usize {
    ((x * sections.1 + y) * sections.2 + z) as usize
}

/// Sections a structure of `size` splits into.
pub fn section_count(size: (i32, i32, i32)) -> usize {
    let s = sections(size);
    (s.0 * s.1 * s.2) as usize
}

/// The outer faces of shown cells in one section, positioned relative to the structure origin.
fn section_mesh(
    size: (i32, i32, i32),
    base: (i32, i32, i32),
    shown: &impl Fn((i32, i32, i32)) -> bool,
    low: &impl Fn() -> bool,
) -> Option<(api::Mesh, bool)> {
    let inside = |c: (i32, i32, i32)| {
        c.0 >= 0 && c.1 >= 0 && c.2 >= 0 && c.0 < size.0 && c.1 < size.1 && c.2 < size.2
    };
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for x in base.0..(base.0 + SIDE).min(size.0) {
        for z in base.2..(base.2 + SIDE).min(size.2) {
            if low() {
                return None;
            }
            for y in base.1..(base.1 + SIDE).min(size.1) {
                if !shown((x, y, z)) {
                    continue;
                }
                for (normal, corners) in FACES {
                    let next = (x + normal.0, y + normal.1, z + normal.2);
                    if inside(next) && shown(next) {
                        continue;
                    }
                    if indices.len() / 6 >= MAX_FACES {
                        return Some((api::Mesh { vertices, indices }, true));
                    }
                    let first = vertices.len() as u32;
                    for corner in corners {
                        // Corners move outwards by GROW so faces float just off the block.
                        let grow = |v: f32| if v > 0.5 { 1.0 + GROW } else { -GROW };
                        vertices.push(api::Vertex {
                            position: (
                                x as f32 + grow(corner[0]),
                                y as f32 + grow(corner[1]),
                                z as f32 + grow(corner[2]),
                            ),
                            color: (1.0, 1.0, 1.0, 1.0),
                            uv: (0.0, 0.0),
                            data: (0.0, 0.0, 0.0, 0.0),
                        });
                    }
                    indices.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
                }
            }
        }
    }
    Some((api::Mesh { vertices, indices }, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meshes_only_outer_faces() {
        // Two cells side by side share one hidden face: 10 faces.
        let (mesh, clipped) = section_mesh((2, 1, 1), (0, 0, 0), &|_| true, &|| false).unwrap();
        assert!(!clipped);
        assert_eq!(mesh.indices.len() / 6, 10);
        assert_eq!(mesh.vertices.len(), 40);
        // A hidden cell is left out entirely.
        let (mesh, _) = section_mesh((2, 1, 1), (0, 0, 0), &|c| c.0 == 0, &|| false).unwrap();
        assert_eq!(mesh.indices.len() / 6, 6);
        let low = mesh
            .vertices
            .iter()
            .map(|v| v.position.0)
            .fold(f32::MAX, f32::min);
        assert!(low < 0.0);
    }

    #[test]
    fn marks_neighbouring_sections() {
        let mut holo = Holo::default();
        let size = (32, 16, 16);
        holo.dirty = vec![false; section_count(size)];
        holo.mark(size, (15, 3, 3));
        assert_eq!(holo.dirty, [true, true]);
        holo.dirty = vec![false; 2];
        holo.mark(size, (3, 3, 3));
        assert_eq!(holo.dirty, [true, false]);
    }
}
