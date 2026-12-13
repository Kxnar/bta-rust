use crate::{Aabb, BlockPos, ChunkPos, Direction, World, ids::*};
use glam::DVec3;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Liquid {
    Water,
    Lava,
    Acid,
}

impl Liquid {
    pub(crate) fn of(id: u16) -> Option<Self> {
        match id {
            FLUID_WATER_FLOWING | FLUID_WATER_STILL => Some(Self::Water),
            FLUID_LAVA_FLOWING | FLUID_LAVA_STILL => Some(Self::Lava),
            FLUID_ACID_FLOWING | FLUID_ACID_STILL => Some(Self::Acid),
            _ => None,
        }
    }

    pub(crate) fn touches(self, world: &World, body: Aabb) -> bool {
        cells(body).any(|p| self.intersects_at(world, body, p))
    }

    pub(crate) fn intersects_at(self, world: &World, body: Aabb, p: BlockPos) -> bool {
        Self::of(world.block(p)) == Some(self)
            && body.min_y <= f64::from(p.y) + self.surface(world, p)
    }

    pub(super) fn surface(self, world: &World, pos: BlockPos) -> f64 {
        let [nw, sw, se, ne] = [(0, 0), (0, 1), (1, 1), (1, 0)].map(|(dx, dz)| {
            self.corner(
                world,
                BlockPos {
                    x: pos.x + dx,
                    z: pos.z + dz,
                    ..pos
                },
            )
        });
        f64::from((nw + sw + se + ne) / 4.).max(0.2)
    }

    pub(crate) fn corner(self, world: &World, p: BlockPos) -> f32 {
        let mut height = 0.;
        let mut count = 0;
        for (dx, dz) in [(0, 0), (-1, 0), (0, -1), (-1, -1)] {
            let q = BlockPos {
                x: p.x + dx,
                z: p.z + dz,
                ..p
            };
            if Self::of(world.block(q.offset(Direction::Up))) == Some(self) {
                return 1.;
            }
            let id = world.block(q);
            if Self::of(id) == Some(self) {
                let data = world.meta(q) & 15;
                let fraction = height_fraction(data);
                if data == 0 || data >= 8 {
                    height += fraction * 10.;
                    count += 10;
                }
                height += fraction;
                count += 1;
            } else if !world.blocks.material_is_solid(id) {
                height += 1.;
                count += 1;
            }
        }
        (1. - height / count as f32).max(0.015)
    }
}

pub(super) fn height_fraction(meta: u8) -> f32 {
    let level = meta & 15;
    f32::from(if level >= 8 { 1 } else { level + 1 }) / 8.
}

pub(crate) fn inset(b: Aabb, amount: f64) -> Aabb {
    Aabb {
        min_x: b.min_x + amount,
        min_y: b.min_y + amount,
        min_z: b.min_z + amount,
        max_x: b.max_x - amount,
        max_y: b.max_y - amount,
        max_z: b.max_z - amount,
    }
}

pub(crate) fn cells(b: Aabb) -> impl Iterator<Item = BlockPos> {
    let min = BlockPos::from_coords([b.min_x, b.min_y, b.min_z]);
    let max = BlockPos::from_coords([b.max_x, b.max_y, b.max_z]);
    (min.x..=max.x).flat_map(move |x| {
        (min.y..=max.y).flat_map(move |y| (min.z..=max.z).map(move |z| BlockPos { x, y, z }))
    })
}

/// Check both damaging liquids in one pass over the body. Most cells are air.
pub(crate) fn damaging_liquids(world: &World, body: Aabb) -> (bool, bool) {
    let mut lava = false;
    let mut acid = false;
    for pos in cells(body) {
        let Some(kind) = Liquid::of(world.block(pos)) else {
            continue;
        };
        let hit = match kind {
            Liquid::Water => continue,
            Liquid::Lava => &mut lava,
            Liquid::Acid => &mut acid,
        };
        if !*hit && body.min_y <= f64::from(pos.y) + kind.surface(world, pos) {
            *hit = true;
        }
    }
    (lava, acid)
}

pub(crate) fn water_contact(world: &World, body: Aabb, accelerate: bool) -> (bool, DVec3) {
    let b = inset(body, 0.001);
    let first = BlockPos::from_coords([b.min_x, b.min_y, b.min_z]).chunk();
    let last = BlockPos::from_coords([b.max_x + 1., b.max_y, b.max_z + 1.]).chunk();
    if !(first.x..=last.x).all(|x| (first.z..=last.z).all(|z| world.has_chunk(ChunkPos { x, z }))) {
        return (false, DVec3::ZERO);
    }
    let mut wet = false;
    let mut flow = DVec3::ZERO;
    for p in cells(b).filter(|&p| Liquid::Water.intersects_at(world, b, p)) {
        wet = true;
        if !accelerate {
            return (wet, DVec3::ZERO);
        }
        flow += flow_at(world, p, Liquid::Water);
    }
    (wet, flow.normalize_or_zero() * 0.014)
}

pub(crate) fn flow_at(world: &World, p: BlockPos, liquid: Liquid) -> DVec3 {
    let depth = |q| {
        (Liquid::of(world.block(q)) == Some(liquid)).then(|| {
            let meta = world.meta(q) & 15;
            if meta >= 8 { 0 } else { i32::from(meta) }
        })
    };
    let center = depth(p).unwrap_or_default();
    let mut flow = DVec3::ZERO;
    for side in [
        Direction::West,
        Direction::North,
        Direction::East,
        Direction::South,
    ] {
        let q = p.offset(side);
        let adjacent = depth(q).or_else(|| {
            (!world.blocks.material_blocks_motion(world.block(q)))
                .then(|| depth(q.offset(Direction::Down)).map(|depth| depth + 8))
                .flatten()
        });
        if let Some(adjacent) = adjacent {
            let (x, _, z) = side.normal();
            flow += DVec3::new(f64::from(x), 0., f64::from(z)) * f64::from(adjacent - center);
        }
    }
    // The pinned JOML normalization of a zero vector yields NaN, making the
    // entire accumulated current fail Java's positive-length check.
    flow * flow.length_recip()
}
