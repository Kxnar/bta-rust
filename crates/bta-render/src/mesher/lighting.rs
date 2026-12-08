//! Per-corner smooth lighting, ambient occlusion, and waterbed light sampling.

use super::*;

#[inline(always)]
pub(super) fn cell_ao(id: u16, opaque: bool, leaf_shadow: bool) -> u8 {
    if matches!(id, 820 | 821 | 827) {
        // Glowstone and the rubyglass column and brick are opaque for culling,
        // but their block logic returns zero ambient occlusion strength.
        0
    } else if opaque {
        10
    } else if leaf_shadow && (290..=300).contains(&id) {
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
pub(super) fn raise_block_light(light: u8, emission: u8) -> u8 {
    (light & 0xf0) | (light & 15).max(emission)
}

pub(super) fn smooth(
    cells: &[Cell],
    base: usize,
    dir: usize,
    emission: u8,
    max_occlusion: f32,
) -> ([u8; 4], [f32; 4]) {
    let [_, u, v] = AXES[dir];
    let front = cells[base];
    let mut light = [0; 4];
    let mut ao = [0.0; 4];
    for (i, [x, y]) in CORNERS.into_iter().enumerate() {
        let a = STRIDE[u] * (2 * x as isize - 1);
        let b = STRIDE[v] * (2 * y as isize - 1);
        let s = cells[base.wrapping_add_signed(a)];
        let t = cells[base.wrapping_add_signed(b)];
        let corner = cells[base.wrapping_add_signed(a + b)];
        // Dragonfly averages four sample brightnesses. Express the loss in
        // quarter-brightness units so exact packed-quad levels need no conversion.
        let diagonal = if s.opaque && t.opaque { t } else { corner };
        ao[i] = [front, s, t, diagonal]
            .into_iter()
            .map(|cell| f32::from(cell.ao).min(max_occlusion))
            .sum::<f32>()
            / 10.0;
        // A solid sample contributes occlusion, but its internal (usually zero)
        // light index is replaced by the center index in StaticBlockModelMojang.
        let index =
            |c: Cell| raise_block_light(if c.opaque { front.light } else { c.light }, emission);
        light[i] = average_light(
            average_light(raise_block_light(front.light, emission), index(s)),
            average_light(index(t), index(diagonal)),
        );
    }
    (light, ao)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaf_ao_keeps_fractional_strength_and_solid_corner_can_be_black() {
        let air = Cell {
            id: 0,
            meta: 0,
            opaque: false,
            light: 0xf0,
            ao: 0,
        };
        let mut cells = vec![air; 18 * 18 * 18];
        let base = cell_index([1, 1, 1]);
        let [_, u, v] = AXES[1];
        let du = STRIDE[u] as usize;
        let dv = STRIDE[v] as usize;
        cells[base - du].ao = 8;
        assert_eq!(smooth(&cells, base, 1, 0, 10.).1, [0.8, 0.0, 0.0, 0.8]);
        for i in [base, base - du, base - dv] {
            cells[i].opaque = true;
            cells[i].ao = 10;
        }
        assert_eq!(smooth(&cells, base, 1, 0, 10.).1[0], 4.0);
    }
}
