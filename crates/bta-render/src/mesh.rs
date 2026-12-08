use bytemuck::{Pod, Zeroable};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuadFace {
    pub origin: [u16; 3],
    pub size: [u16; 2],
    pub direction: u8,
    pub layer: u16,
    pub light: [u8; 4],
    pub ao: [u8; 4],
    pub tint: u32,
    pub(crate) flip: bool,
    pub(crate) cutout: bool,
}
#[repr(C)]
#[derive(Pod, Zeroable, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PackedQuad(pub [u32; 4]);
impl PackedQuad {
    pub(crate) fn pack(q: QuadFace) -> Self {
        debug_assert!(
            q.origin.into_iter().all(|v| v <= 256)
                && q.size.into_iter().all(|v| (1..=256).contains(&v))
                && q.direction < 6
                && q.layer < 16384
        );
        let [x, y, z] = q.origin.map(u32::from);
        let [w, h] = q.size.map(u32::from);
        let ao =
            q.ao.iter()
                .enumerate()
                .fold(0, |a, (i, v)| a | u32::from(v & 3) << (2 * i));
        Self([
            x | y << 9
                | z << 18
                | u32::from(q.direction) << 27
                | u32::from(q.flip) << 30
                | u32::from(q.cutout) << 31,
            w | h << 9 | u32::from(q.layer) << 18,
            u32::from_le_bytes(q.light),
            ao | q.tint << 8,
        ])
    }
    pub fn unpack(self) -> QuadFace {
        let [a, b, c, d] = self.0;
        QuadFace {
            origin: [0, 9, 18].map(|s| ((a >> s) & 511u32) as u16),
            size: [(b & 511) as u16, ((b >> 9) & 511) as u16],
            direction: ((a >> 27) & 7) as u8,
            flip: a & (1 << 30) != 0,
            cutout: a >> 31 != 0,
            layer: (b >> 18) as u16,
            light: c.to_le_bytes(),
            ao: std::array::from_fn(|i| ((d >> (2 * i)) & 3) as u8),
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
    pub custom_opaque: Vec<CustomVertex>,
    pub(crate) leaf_faces: Vec<CustomVertex>,
    pub translucent_quads: Vec<PackedQuad>,
    pub custom_translucent: Vec<CustomVertex>,
}
impl SectionMesh {
    pub(crate) fn bytes(&self) -> usize {
        (self.quads.len() + self.translucent_quads.len()) * 16
            + (self.custom_opaque.len() + self.leaf_faces.len() + self.custom_translucent.len())
                * 32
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
                let q = QuadFace {
                    origin: [x, 256 - x, x],
                    size: [x.max(1), (256 - x).max(1)],
                    direction: dir,
                    layer: 16383,
                    light: [0xf0, 0x0f, 0x45, 0xab],
                    ao: [0, 1, 2, 3],
                    tint: 0x8fa531,
                    flip: x % 2 == 0,
                    cutout: x % 3 == 0,
                };
                assert_eq!(PackedQuad::pack(q).unpack(), q);
            }
        }
    }
}
