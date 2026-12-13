//! Ground paths use the minimum corner of the mob's bounding box as the node.
use crate::{BlockPos, Direction, World, entities::MobSpecies};
use glam::DVec3;
use rustc_hash::FxHashMap;

#[derive(PartialEq)]
enum Clearance {
    Free,
    Blocked,
    Water,
    Lava,
}

struct Volume<'a> {
    world: &'a World,
    width: i32,
    height: i32,
    creeper: bool,
}

impl Volume<'_> {
    fn check(&self, p: BlockPos) -> Clearance {
        let w = self.world;
        for x in p.x..p.x + self.width {
            for y in p.y..p.y + self.height {
                for z in p.z..p.z + self.width {
                    let q = BlockPos { x, y, z };
                    if !w.contains(q) {
                        return Clearance::Blocked;
                    }
                    match w.block(q) {
                        0 => (),
                        590..=599 => {
                            if w.meta(q) & 4 == 0 {
                                return Clearance::Blocked;
                            }
                        }
                        570..=574 if self.creeper && w.meta(q) & 12 == 8 => return Clearance::Free,
                        270 | 271 => return Clearance::Water,
                        272 | 273 => return Clearance::Lava,
                        id if w.blocks.material_blocks_motion(id) => return Clearance::Blocked,
                        _ => (),
                    }
                }
            }
        }
        Clearance::Free
    }

    fn step(&self, mut q: BlockPos, climb: bool) -> Option<BlockPos> {
        if self.check(q) != Clearance::Free {
            q.y += 1;
            if !climb || self.check(q) != Clearance::Free {
                return None;
            }
        }
        for drop in 1..=4 {
            if q.y <= 0 {
                break;
            }
            match self.check(q.offset(Direction::Down)) {
                Clearance::Lava => return None,
                Clearance::Free if drop == 4 => return None,
                Clearance::Free if q.y > 1 => q.y -= 1,
                _ => break,
            }
        }
        Some(q)
    }
}

struct Node {
    parent: Option<BlockPos>,
    cost: f32,
    priority: f32,
    index: Option<usize>,
}

// Java's indexed min-heap keeps ties in place on insertion and prefers the
// right child when sinking. Both choices affect which equal-cost route wins.
#[derive(Default)]
struct Search {
    nodes: FxHashMap<BlockPos, Node>,
    heap: Vec<BlockPos>,
}

impl Search {
    fn put(&mut self, i: usize, p: BlockPos) {
        self.heap[i] = p;
        self.nodes.get_mut(&p).unwrap().index = Some(i);
    }

    fn visit(&mut self, p: BlockPos, parent: Option<BlockPos>, cost: f32, priority: f32) {
        let mut i = if let Some(node) = self.nodes.get(&p) {
            let Some(i) = node.index else { return };
            if cost >= node.cost {
                return;
            }
            i
        } else {
            self.heap.push(p);
            self.heap.len() - 1
        };
        self.nodes.insert(
            p,
            Node {
                parent,
                cost,
                priority,
                index: Some(i),
            },
        );
        while i > 0 {
            let j = (i - 1) / 2;
            let above = self.heap[j];
            if self.nodes[&above].priority <= priority {
                break;
            }
            self.put(i, above);
            i = j;
        }
        self.put(i, p);
    }

    fn pop(&mut self) -> Option<BlockPos> {
        let p = *self.heap.first()?;
        self.nodes.get_mut(&p).unwrap().index = None;
        let last = self.heap.pop()?;
        if !self.heap.is_empty() {
            let mut i = 0;
            while 2 * i + 1 < self.heap.len() {
                let mut j = 2 * i + 1;
                if j + 1 < self.heap.len()
                    && self.nodes[&self.heap[j + 1]].priority <= self.nodes[&self.heap[j]].priority
                {
                    j += 1
                }
                let below = self.heap[j];
                if self.nodes[&below].priority >= self.nodes[&last].priority {
                    break;
                }
                self.put(i, below);
                i = j;
            }
            self.put(i, last);
        }
        Some(p)
    }
}

fn distance(p: BlockPos, q: BlockPos) -> f32 {
    let (x, y, z) = ((p.x - q.x) as f32, (p.y - q.y) as f32, (p.z - q.z) as f32);
    (x * x + y * y + z * z).sqrt()
}

pub(crate) fn waypoint(p: BlockPos, species: MobSpecies) -> DVec3 {
    let offset = f64::from((species.properties().width + 2.) as i32) * 0.5;
    DVec3::new(
        f64::from(p.x) + offset,
        f64::from(p.y),
        f64::from(p.z) + offset,
    )
}

pub(crate) fn reached(pos: DVec3, goal: DVec3, species: MobSpecies) -> bool {
    let d = goal - pos;
    d.x * d.x + d.z * d.z < f64::from((species.properties().width * 2.).powi(2))
}

pub(crate) fn ground_path(
    world: &World,
    from: DVec3,
    to: DVec3,
    max_distance: u16,
    species: MobSpecies,
) -> Vec<BlockPos> {
    let a = species.properties();
    let volume = Volume {
        world,
        width: (a.width + 1.) as i32,
        height: (a.height + 1.) as i32,
        creeper: species == MobSpecies::Creeper,
    };
    let half = f64::from(a.width * 0.5);
    let corner = |p: DVec3| BlockPos::from_coords((p - DVec3::new(half, 0., half)).to_array());
    let (from, to) = (corner(from), corner(to));
    let mut search = Search::default();
    search.visit(from, None, 0., distance(from, to));
    let mut closest = from;
    while let Some(p) = search.pop() {
        if p == to {
            closest = p;
            break;
        }
        if distance(p, to) < distance(closest, to) {
            closest = p
        }
        let climb = volume.check(p.offset(Direction::Up)) == Clearance::Free;
        for d in [
            Direction::South,
            Direction::West,
            Direction::East,
            Direction::North,
        ] {
            let Some(q) = volume.step(p.offset(d), climb) else {
                continue;
            };
            let h = distance(q, to);
            if h < f32::from(max_distance) {
                let cost = search.nodes[&p].cost + distance(p, q);
                search.visit(q, Some(p), cost, cost + h);
            }
        }
    }
    if closest == from && from != to {
        return Vec::new();
    }
    let mut result = vec![closest];
    while let Some(parent) = search.nodes[&closest].parent {
        result.push(parent);
        closest = parent;
    }
    result.reverse();
    result
}

#[test]
fn java_corridor_routes() {
    use MobSpecies::{Cow, Wolf};
    let mut w = World::new(391, crate::WorldType::Empty);
    w.ensure_chunk(BlockPos { x: 0, y: 20, z: 0 }.chunk())
        .unwrap();
    for x in 0..16 {
        for z in 7..=9 {
            for y in 20..=25 {
                if z != 8 || y == 20 {
                    w.set_block(BlockPos { x, y, z }, 1, 0);
                }
            }
        }
    }
    let center = |x: i32| DVec3::new(f64::from(x) + 0.5, 21., 8.5);
    // Path.getPos traces from the pinned 8.0.1 client, in both directions.
    for gate in 6..=8 {
        for (floor, upper, meta) in [
            (0, 1, 0),
            (271, 0, 0),
            (273, 0, 0),
            (1063, 0, 0),
            (590, 591, 4),
            (590, 591, 0),
            (1, 1, 0),
            (0, 0, 0),
        ] {
            for y in 21..=25 {
                let id = if y == 21 {
                    floor
                } else if y == 22 || upper == 1 && (floor == 0 || y == 23) {
                    upper
                } else {
                    0
                };
                w.set_block(BlockPos { x: gate, y, z: 8 }, id, meta);
            }
            for mob in [Wolf, Cow] {
                let blocked = floor == 273
                    || floor == 1
                    || floor == 590 && meta == 0
                    || upper == 1 && mob == Cow;
                for (start, target) in [(3, 12), (4, 11), (2, 13), (12, 3)] {
                    let path = ground_path(&w, center(start), center(target), 16, mob);
                    let dir = (target - start).signum();
                    let end = if blocked { gate - dir } else { target };
                    assert_eq!(
                        path.len(),
                        start.abs_diff(end) as usize + 1,
                        "{mob:?} {floor} {upper} {meta} {start}"
                    );
                    for (i, p) in path.into_iter().enumerate() {
                        let x = start + dir * i as i32;
                        let y = if x == gate && floor == 271 { 22. } else { 21. };
                        assert_eq!(waypoint(p, mob), DVec3::new(f64::from(x + 1), y, 9.));
                    }
                }
            }
        }
    }
}

pub(crate) fn turn_towards(yaw: &mut f32, delta: DVec3) {
    turn_by(yaw, delta, 30.);
}

pub(crate) fn turn_by(yaw: &mut f32, delta: DVec3, limit: f32) {
    let desired = delta.z.atan2(delta.x).to_degrees() as f32 - 90.;
    let mut turn = (desired - *yaw) % 360.;
    if turn < -180. {
        turn += 360.;
    }
    if turn >= 180. {
        turn -= 360.;
    }
    *yaw += turn.clamp(-limit, limit);
}
