use bytemuck::{Pod, Zeroable};
use std::ops::Range;

/// Maps an exact tenths-based AO sum from `{0, 8, 10}` across 4 samples (0..=40 tenths)
/// to a 4-bit code `0..=14` matching `AO_TABLE` in `terrain.wgsl`.
#[inline]
pub(crate) fn encode_ao(a: f32) -> Option<u8> {
    let tenths = (a * 10.0).round();
    if (a * 10.0 - tenths).abs() > 1e-4 {
        return None;
    }
    match tenths as i32 {
        0 => Some(0),
        10 => Some(1),
        20 => Some(2),
        30 => Some(3),
        40 => Some(4),
        8 => Some(5),
        16 => Some(6),
        18 => Some(7),
        24 => Some(8),
        26 => Some(9),
        28 => Some(10),
        32 => Some(11),
        34 => Some(12),
        36 => Some(13),
        38 => Some(14),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuadFace {
    pub origin: [u16; 3],
    pub size: [u16; 2],
    pub direction: u8,
    pub layer: u16,
    pub light: [u8; 4],
    /// 4-bit AO code per corner (`0..=3` for integer 0..3; `0..=14` when block-aligned).
    pub ao: [u8; 4],
    pub tint: u32,
    pub(crate) flip: bool,
    pub(crate) fluid_uv: bool,
}
#[repr(C)]
#[derive(Pod, Zeroable, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PackedQuad(pub [u32; 4]);
impl PackedQuad {
    pub(crate) fn pack(q: QuadFace) -> Self {
        let block_aligned = q.origin.into_iter().all(|v| (v & 15) == 0);
        debug_assert!(
            q.origin.into_iter().all(|v| v <= 256)
                && q.size.into_iter().all(|v| (1..=256).contains(&v))
                && q.direction < 6
                && q.layer < 16384
                && (block_aligned || q.ao.into_iter().all(|v| v < 4))
                && q.ao.into_iter().all(|v| v < 15)
        );
        let [x, y, z] = q.origin.map(u32::from);
        let [w, h] = q.size.map(u32::from);
        let lo_ao =
            q.ao.iter()
                .enumerate()
                .fold(0, |a, (i, v)| a | u32::from(v & 3) << (2 * i));
        let word0 = if block_aligned {
            let hi_ao =
                q.ao.iter()
                    .enumerate()
                    .fold(0, |a, (i, v)| a | u32::from((v >> 2) & 3) << (2 * i));
            (x >> 4)
                | ((y >> 4) << 5)
                | ((z >> 4) << 10)
                | (hi_ao << 15)
                | u32::from(q.direction) << 27
                | u32::from(q.flip) << 30
                | (1u32 << 31)
        } else {
            x | y << 9 | z << 18 | u32::from(q.direction) << 27 | u32::from(q.flip) << 30
        };
        Self([
            word0,
            // Width is 1..=256. Store width - 1 to free bit 8 for BlockModelFluid.
            (w - 1) | u32::from(q.fluid_uv) << 8 | h << 9 | u32::from(q.layer) << 18,
            u32::from_le_bytes(q.light),
            lo_ao | q.tint << 8,
        ])
    }
    pub fn unpack(self) -> QuadFace {
        let [a, b, c, d] = self.0;
        let block_aligned = (a >> 31) != 0;
        let (origin, ao) = if block_aligned {
            (
                [0, 5, 10].map(|s| (((a >> s) & 31) << 4) as u16),
                std::array::from_fn(|i| {
                    let lo = (d >> (2 * i)) & 3;
                    let hi = (a >> (15 + 2 * i)) & 3;
                    ((hi << 2) | lo) as u8
                }),
            )
        } else {
            (
                [0, 9, 18].map(|s| ((a >> s) & 511u32) as u16),
                std::array::from_fn(|i| ((d >> (2 * i)) & 3) as u8),
            )
        };
        QuadFace {
            origin,
            size: [(b & 255) as u16 + 1, ((b >> 9) & 511) as u16],
            fluid_uv: b & 256 != 0,
            direction: ((a >> 27) & 7) as u8,
            flip: a & (1 << 30) != 0,
            layer: (b >> 18) as u16,
            light: c.to_le_bytes(),
            ao,
            tint: d >> 8,
        }
    }
}
#[repr(C)]
#[derive(Pod, Zeroable, Clone, Copy, Debug)]
pub struct CustomVertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub tex_layer: u32,
    /// Packed light byte, followed by an eight-bit face brightness.
    pub(crate) light_and_shade: u32,
    pub(crate) tint_rgba: u32,
}
#[derive(Debug, Default)]
pub struct SectionMesh {
    pub quads: Vec<PackedQuad>,
    pub buckets: [Range<u32>; 7],
    pub cutout_quads: Vec<PackedQuad>,
    pub cutout_buckets: [Range<u32>; 7],
    pub custom_opaque: Vec<CustomVertex>,
    pub(crate) leaf_faces: Vec<CustomVertex>,
    pub translucent_quads: Vec<PackedQuad>,
    pub custom_translucent: Vec<CustomVertex>,
    /// Section-local conservative AABB covering all geometry in this section.
    pub(crate) aabb_min: [f32; 3],
    pub(crate) aabb_max: [f32; 3],
}
impl SectionMesh {
    /// All non-packed terrain vertices, including back-face-culled models.
    pub fn custom_vertices(&self) -> impl Iterator<Item = &CustomVertex> {
        self.custom_opaque
            .iter()
            .chain(&self.leaf_faces)
            .chain(&self.custom_translucent)
    }

    pub(crate) fn bytes(&self) -> usize {
        (self.quads.len() + self.cutout_quads.len() + self.translucent_quads.len()) * 16
            + (self.custom_opaque.len() + self.leaf_faces.len() + self.custom_translucent.len())
                * 32
    }
    /// Compute conservative section-local AABB over all packed and custom geometry.
    pub(crate) fn compute_aabb(&mut self) {
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        let mut include = |p: [f32; 3]| {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        };
        for q in self
            .quads
            .iter()
            .chain(&self.cutout_quads)
            .chain(&self.translucent_quads)
        {
            let f = q.unpack();
            let o = f.origin.map(|v| f32::from(v) / 16.0);
            let mut m = o;
            let [_, u, v] = AXES[f.direction as usize];
            m[u] += f32::from(f.size[0]) / 16.0;
            m[v] += f32::from(f.size[1]) / 16.0;
            include(o);
            include(m);
        }
        for v in self.custom_vertices() {
            include(v.pos);
        }
        if lo[0].is_finite() {
            // Small conservative pad so grazing faces / floating point rounding never clip.
            self.aabb_min = lo.map(|x| x - 0.02);
            self.aabb_max = hi.map(|x| x + 0.02);
        } else {
            self.aabb_min = [0.0; 3];
            self.aabb_max = [16.0; 3];
        }
    }
}
// (normal axis, horizontal extent axis, vertical extent axis). Same ordering in terrain.wgsl.
pub(crate) const AXES: [[usize; 3]; 6] = [
    [1, 0, 2],
    [1, 0, 2],
    [2, 0, 1],
    [2, 0, 1],
    [0, 2, 1],
    [0, 2, 1],
];
pub(crate) const CORNERS: [[usize; 2]; 4] = [[0, 0], [1, 0], [1, 1], [0, 1]];
pub(crate) const TRI: [usize; 6] = [0, 1, 2, 2, 3, 0];
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packing() {
        assert_eq!(size_of::<PackedQuad>(), 16);
        assert_eq!(size_of::<CustomVertex>(), 32);
        for x in 0..=256 {
            for dir in 0..6 {
                let block_aligned = x % 16 == 0;
                let ao = if block_aligned {
                    [0, 5, 10, 14]
                } else {
                    [0, 1, 2, 3]
                };
                let q = QuadFace {
                    origin: [x, 256 - x, x],
                    size: [x.max(1), (256 - x).max(1)],
                    direction: dir,
                    layer: 16383,
                    light: [0xf0, 0x0f, 0x45, 0xab],
                    ao,
                    tint: 0x8fa531,
                    flip: x % 2 == 0,
                    fluid_uv: dir % 2 == 0,
                };
                assert_eq!(PackedQuad::pack(q).unpack(), q);
            }
        }
    }
}
