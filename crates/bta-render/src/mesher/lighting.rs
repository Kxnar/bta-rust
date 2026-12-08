//! Per-corner smooth lighting, ambient occlusion, and waterbed light sampling.

use super::*;

#[inline(always)]
pub(super) fn cell_ao(id: u16, opaque: bool) -> u8 {
    if opaque {
        10
    } else if (290..=300).contains(&id) {
        8
    } else {
        0
    }
}
#[inline]
pub(super) fn max_light(a: u8, b: u8) -> u8 {
    (a & 0xf0).max(b & 0xf0) | (a & 15).max(b & 15)
}

// ChunkCache.getLightIndex: water has Block.isLitInteriorSurface set.
// Faces facing water sample the brightest saved sky and block light independently.
#[inline]
pub(super) fn render_light(
    n: &SectionNeighborhood,
    id: u16,
    x: i32,
    y: i32,
    z: i32,
    saved: u8,
) -> u8 {
    if !matches!(id, FLUID_WATER_STILL | FLUID_WATER_FLOWING) {
        return saved;
    }
    [
        (0, 1, 0),
        (0, -1, 0),
        (1, 0, 0),
        (-1, 0, 0),
        (0, 0, 1),
        (0, 0, -1),
    ]
    .into_iter()
    .fold(saved, |light, (dx, dy, dz)| {
        max_light(light, n.packed_light(x + dx, y + dy, z + dz))
    })
}
// LightIndexHelper.avg(a,b,c,d) uses two pairwise averages before the final
// average. Integer rounding after each pair is visible at light boundaries.
fn average_light(a: u8, b: u8) -> u8 {
    ((((a >> 4) + (b >> 4)) / 2) << 4) | (((a & 15) + (b & 15)) / 2)
}
pub(super) fn smooth(cells: &[Cell], base: usize, dir: usize) -> ([u8; 4], [u8; 4]) {
    let [_, u, v] = AXES[dir];
    let front = cells[base];
    let mut light = [0; 4];
    let mut ao = [0; 4];
    for (i, [x, y]) in CORNERS.into_iter().enumerate() {
        let a = STRIDE[u] * (2 * x as isize - 1);
        let b = STRIDE[v] * (2 * y as isize - 1);
        let s = cells[base.wrapping_add_signed(a)];
        let t = cells[base.wrapping_add_signed(b)];
        let corner = cells[base.wrapping_add_signed(a + b)];
        let occ = f32::from(front.ao) * 0.1
            + if s.opaque && t.opaque {
                3.0
            } else {
                f32::from(s.ao + t.ao + corner.ao) * 0.1
            };
        ao[i] = occ.clamp(0.0, 3.0).round() as u8;
        let diagonal = if s.opaque && t.opaque { s } else { corner };
        // A solid sample contributes occlusion, but its internal (usually zero)
        // light index is replaced by the center index in StaticBlockModelMojang.
        let index = |c: Cell| if c.opaque { front.light } else { c.light };
        light[i] = average_light(
            average_light(front.light, index(s)),
            average_light(index(t), index(diagonal)),
        );
    }
    (light, ao)
}
