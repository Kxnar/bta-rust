//! TileEntityMesh and TileEntityMeshGold claim wet drops after entity movement.
use super::*;
use crate::{
    BlockPos, Direction,
    ids::FLUID_WATER_STILL,
    player::liquid::{self, Liquid},
};

struct Mesh {
    pos: BlockPos,
    center: DVec3,
    bounds: Aabb,
    seed: BlockPos,
    filter: Option<ItemStack>,
}

fn corner(p: BlockPos) -> DVec3 {
    DVec3::new(p.x.into(), p.y.into(), p.z.into())
}

impl Mesh {
    fn active(world: &World, pos: BlockPos) -> Option<Self> {
        let filter = match world.block(pos) {
            600 => None,
            601 => {
                let crate::containers::Container::MeshGold { filter } = world.container(pos)?
                else {
                    return None;
                };
                Some(filter?)
            }
            _ => return None,
        };
        let mut faces = Direction::ALL.into_iter().filter(|&d| {
            let q = pos.offset(d);
            world.block(q) == FLUID_WATER_STILL
                && !liquid::flow_at(world, q, Liquid::Water).is_finite()
        });
        let face = faces.next()?;
        if face == Direction::Down || faces.next().is_some() {
            return None;
        }
        let seed = pos.offset(face);
        let center = corner(pos) + DVec3::splat(0.5);
        let normal = corner(seed) - corner(pos);
        let mid = center + normal * 1.5;
        let half = DVec3::splat(2.5) - normal.abs() * 1.5;
        let lo = mid - half;
        let hi = mid + half;
        let bounds = Aabb {
            min_x: lo.x,
            min_y: lo.y,
            min_z: lo.z,
            max_x: hi.x,
            max_y: hi.y,
            max_z: hi.z,
        };
        Some(Self {
            pos,
            center,
            bounds,
            seed,
            filter,
        })
    }

    // Follow Java's outward-only water paths backwards to the single wet face.
    // In the 5x5x2 volume there are at most five steps back to the seed.
    fn connected(&self, world: &World, p: BlockPos) -> bool {
        if p == self.seed {
            return true;
        }
        let b = self.bounds;
        let [x, y, z] = corner(p).to_array();
        if !(b.min_x..b.max_x).contains(&x)
            || !(b.min_y..b.max_y).contains(&y)
            || !(b.min_z..b.max_z).contains(&z)
            || Liquid::of(world.block(p)) != Some(Liquid::Water)
        {
            return false;
        }
        let distance = corner(p).distance_squared(corner(self.seed));
        Direction::ALL.into_iter().any(|d| {
            let q = p.offset(d);
            corner(q).distance_squared(corner(self.seed)) < distance && self.connected(world, q)
        })
    }

    fn reaches(&self, world: &World, origin: DVec3) -> bool {
        let mut cell = origin.floor();
        if !self.connected(world, BlockPos::from_coords(cell.to_array()))
            && !self.connected(
                world,
                BlockPos::from_coords((origin - DVec3::Y * 0.25).to_array()),
            )
        {
            return false;
        }
        // The line of sight must also cross only water. Ties step Z, Y, X.
        let ray = self.center - origin;
        let step = ray.signum();
        let delta = ray.abs().recip();
        let mut next = (cell + (step + DVec3::ONE) * 0.5 - origin).abs() * delta;
        for i in 0..3 {
            if ray[i] == 0. {
                next[i] = f64::INFINITY;
            }
        }
        for _ in 0..28 {
            let p = BlockPos::from_coords(cell.to_array());
            if p == self.pos {
                return true;
            }
            if cell != origin.floor() && Liquid::of(world.block(p)) != Some(Liquid::Water) {
                return false;
            }
            let i = if next.x < next.y && next.x < next.z {
                0
            } else if next.y < next.z {
                1
            } else {
                2
            };
            cell[i] += step[i];
            next[i] += delta[i];
        }
        false
    }

    fn velocity(&self, id: u64, age: u32, origin: DVec3) -> DVec3 {
        let noise = |salt: u32| {
            let mut h = (id as u32)
                .wrapping_mul(0x9e3779b9)
                .wrapping_add(salt.wrapping_mul(0x85ebca6b));
            h = (h ^ (h >> 15)).wrapping_mul(625341585);
            f64::from((h ^ (h >> 13)) >> 8) / 16777216.
        };
        let wander = (f64::from(age) * 0.15 + noise(1) * std::f64::consts::TAU).sin() * 0.1;
        siphon_velocity(
            self.center,
            corner(self.seed) - corner(self.pos),
            origin,
            wander,
            0.8 + noise(3) * 0.4,
            0.85 + noise(4) * 0.3,
        )
    }
}

pub fn siphon_face(world: &World, pos: BlockPos) -> Option<Direction> {
    let mesh = Mesh::active(world, pos)?;
    Direction::ALL
        .into_iter()
        .find(|&d| pos.offset(d) == mesh.seed)
}

/// TileEntityMesh.computeSiphonVelocity is shared by items and client particles.
pub fn siphon_velocity(
    center: DVec3,
    normal: DVec3,
    origin: DVec3,
    wander: f64,
    swirl_jitter: f64,
    pull_jitter: f64,
) -> DVec3 {
    let axis = normal.abs().max_position();
    let mut offset = DVec3::new(wander, wander * 0.5, -wander);
    offset[axis] = 0.;
    let diff = center + offset - origin;
    let distance = diff.length();
    if distance <= 0.01 {
        return DVec3::ZERO;
    }
    let range = distance.min(2.5);
    let pull = 0.05 * pull_jitter * (1. + 2.5 / (range + 0.5));
    let mut velocity = diff * (3. * pull);
    velocity[axis] = diff[axis] * pull;
    let swirl = match axis {
        0 => DVec3::new(0., -diff.z, diff.y),
        1 => DVec3::new(-diff.z, 0., diff.x),
        _ => DVec3::new(-diff.y, diff.x, 0.),
    };
    if swirl.length() > 0.01 {
        velocity += swirl.normalize() * (pull * 1.5 * swirl_jitter * (distance / 0.75).min(1.));
    }
    if velocity[axis] * normal[axis] < 0. {
        velocity[axis] *= 0.5 - 0.2 * (1. - range / 2.5);
    }
    velocity * 0.75
}

impl Entities {
    pub(crate) fn siphon_items(
        &mut self,
        world: &World,
        positions: &[BlockPos],
        player: DVec3,
    ) -> usize {
        if positions.is_empty() {
            self.mesh_owners.clear();
            return 0;
        }
        let meshes: Vec<_> = positions
            .iter()
            .filter_map(|&p| Mesh::active(world, p))
            .collect();
        let mut awards = 0;
        let previous = std::mem::take(&mut self.mesh_owners);
        for item in &mut self.list {
            let EntityKind::Dropped(stack) = item.state.kind else {
                continue;
            };
            if item.was_in_water != Some(true) {
                continue;
            }
            let origin = item.state.position;
            let mut owner = previous
                .get(&item.state.id)
                .copied()
                .filter(|&p| matches!(world.block(p), 600 | 601));
            for mesh in &meshes {
                let reaches = mesh.bounds.intersects(&item.bounds())
                    && mesh
                        .filter
                        .is_none_or(|f| f.id == stack.id && f.meta == stack.meta)
                    && mesh.reaches(world, origin);
                if !reaches {
                    if owner == Some(mesh.pos) {
                        owner = None;
                    }
                    continue;
                }
                if let Some(p) = owner
                    && p != mesh.pos
                    && (corner(p) + DVec3::splat(0.5)).distance_squared(origin)
                        <= mesh.center.distance_squared(origin)
                {
                    continue;
                }
                owner = Some(mesh.pos);
                self.mesh_owners.insert(item.state.id, mesh.pos);
                item.velocity = mesh.velocity(item.state.id, item.age, origin);
                if player.distance_squared(corner(mesh.pos)) < 144. {
                    awards += 1;
                }
            }
        }
        awards
    }
}
