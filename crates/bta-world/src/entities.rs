use crate::{
    Aabb, World,
    inventory::{Inventory, ItemStack},
    physics::move_body,
};
use crate::{ChunkPos, save_state};
use bta_core::nbt::{Compound, NbtTag as Tag};
use bta_core::{registry::RegistryBundle, rng::JavaRandom};
use glam::DVec3;
use std::collections::BTreeMap;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MobKind {
    Pig,
    Sheep,
    Cow,
    Chicken,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityKind {
    Dropped(ItemStack),
    Passive(MobKind),
}
#[derive(Clone, Debug)]
pub struct EntityRenderState {
    pub id: u64,
    pub kind: EntityKind,
    pub position: DVec3,
    pub yaw: f32,
}
struct Entity {
    original: Compound,
    lifetime: u32,
    state: EntityRenderState,
    velocity: DVec3,
    age: u32,
    grounded: bool,
    wander: u32,
    rng: JavaRandom,
}
#[derive(Default)]
pub struct Entities {
    next: u64,
    list: Vec<Entity>,
}
impl Entities {
    pub fn spawn(&mut self, kind: EntityKind, position: DVec3, velocity: DVec3) -> u64 {
        self.next += 1;
        let id = self.next;
        self.list.push(Entity {
            original: Compound::new(),
            lifetime: 12000,
            state: EntityRenderState {
                id,
                kind,
                position,
                yaw: 0.,
            },
            velocity,
            age: 0,
            grounded: false,
            wander: 0,
            rng: JavaRandom::new(id as i64),
        });
        id
    }
    pub fn render_states(&self) -> impl Iterator<Item = &EntityRenderState> {
        self.list.iter().map(|e| &e.state)
    }
    pub fn tick(
        &mut self,
        world: &World,
        player: DVec3,
        inv: &mut Inventory,
        reg: &RegistryBundle,
    ) -> Vec<ItemStack> {
        let mut pickups = Vec::new();
        self.list.retain_mut(|e| {
            e.age = e.age.saturating_add(1);
            let p = e.state.position;
            if !world.contains(crate::BlockPos {
                x: p.x.floor() as i32,
                y: p.y.floor().clamp(0., 255.) as i32,
                z: p.z.floor() as i32,
            }) {
                return true;
            }
            let body = e.bounds();
            let mob = matches!(e.state.kind, EntityKind::Passive(_));
            if mob {
                if e.wander == 0 {
                    e.wander = 40 + e.rng.next_int_bounded(120) as u32;
                    e.state.yaw = e.rng.next_float() * 360.;
                }
                e.wander -= 1;
                if e.grounded && e.wander % 80 < 45 {
                    let (s, c) = f64::from(e.state.yaw).to_radians().sin_cos();
                    e.velocity.x = -s * 0.075;
                    e.velocity.z = c * 0.075;
                }
            }
            e.velocity.y -= if mob { 0.08 } else { 0.04 };
            let m = move_body(
                world,
                body,
                e.velocity,
                e.grounded,
                if mob { 0.5 } else { 0. },
            );
            e.grounded = m.grounded;
            e.state.position += m.delta;
            if m.delta.x != e.velocity.x {
                e.velocity.x = 0.;
            }
            if m.delta.z != e.velocity.z {
                e.velocity.z = 0.;
            }
            if m.delta.y != e.velocity.y {
                e.velocity.y = if mob { 0. } else { -e.velocity.y * 0.5 };
            }
            e.velocity *= 0.98;
            if e.grounded {
                e.velocity.x *= 0.6;
                e.velocity.z *= 0.6;
            }
            if let EntityKind::Dropped(item) = &mut e.state.kind {
                let d = e.state.position - player;
                if e.age >= 10 && d.x * d.x + d.z * d.z < 1.5 * 1.5 && (-0.5..2.).contains(&d.y) {
                    let old = item.count;
                    item.count = inv.insert(*item, reg);
                    if old != item.count {
                        pickups.push(ItemStack {
                            count: old - item.count,
                            ..*item
                        });
                    }
                }
                if item.count == 0 || e.age >= e.lifetime {
                    return false;
                }
            }
            e.state.position.y >= -64.
        });
        pickups
    }
}

impl Entity {
    fn bounds(&self) -> Aabb {
        let p = self.state.position;
        let (radius, height) = match self.state.kind {
            EntityKind::Dropped(_) => (0.125, 0.25),
            EntityKind::Passive(MobKind::Chicken) => (0.15, 0.7),
            EntityKind::Passive(MobKind::Pig) => (0.45, 0.9),
            _ => (0.45, 1.3),
        };
        Aabb {
            min_x: p.x - radius,
            max_x: p.x + radius,
            min_y: p.y,
            max_y: p.y + height,
            min_z: p.z - radius,
            max_z: p.z + radius,
        }
    }
    fn save(&self) -> Tag {
        let mut t = self.original.clone();
        let state = &self.state;
        let key = match state.kind {
            EntityKind::Passive(k) => match k {
                MobKind::Pig => "pig",
                MobKind::Sheep => "sheep",
                MobKind::Cow => "cow",
                MobKind::Chicken => "chicken",
            },
            EntityKind::Dropped(s) => {
                let item = save_state::write_stack(s, t.get("Item"));
                t.insert("Item".into(), Tag::Compound(item));
                t.insert("Age".into(), Tag::Short(self.age.min(32767) as i16));
                t.insert("Lifetime".into(), Tag::Int(self.lifetime as i32));
                "item"
            }
        };
        t.insert("id".into(), Tag::String(format!("minecraft:{key}")));
        t.entry("Health".into()).or_insert(Tag::Short(10));
        t.entry("Air".into()).or_insert(Tag::Short(300));
        save_state::write_motion(
            &mut t,
            state.position,
            self.velocity,
            [state.yaw, 0.],
            self.grounded,
            self.bounds(),
        );
        Tag::Compound(t)
    }
}
impl Entities {
    pub(crate) fn load(&mut self, t: &Tag) -> bool {
        let Some(name) = t.get_string("id") else {
            return false;
        };
        let kind = match name {
            "minecraft:pig" | "Pig" => EntityKind::Passive(MobKind::Pig),
            "minecraft:cow" | "Cow" => EntityKind::Passive(MobKind::Cow),
            "minecraft:sheep" | "Sheep" => EntityKind::Passive(MobKind::Sheep),
            "minecraft:chicken" | "Chicken" => EntityKind::Passive(MobKind::Chicken),
            "minecraft:item" | "Item" => {
                let Some(item) = t.get("Item").and_then(save_state::stack) else {
                    return false;
                };
                EntityKind::Dropped(item)
            }
            _ => return false,
        };
        let Some(pos) = save_state::vector(t, "Pos") else {
            return false;
        };
        if pos.abs().max_element() >= 30_000_000. {
            return false;
        }
        self.spawn(
            kind,
            pos,
            save_state::vector(t, "Motion")
                .unwrap_or_default()
                .clamp(DVec3::splat(-10.), DVec3::splat(10.)),
        );
        let e = self.list.last_mut().unwrap();
        e.age = t.get_short("Age").unwrap_or_default().max(0) as u32;
        e.lifetime = t.get_int("Lifetime").unwrap_or(12000).max(0) as u32;
        e.grounded = t.get_byte("OnGround") == Some(1);
        e.state.yaw = save_state::rotation(t)[0];
        e.original = t.as_compound().unwrap().clone();
        true
    }
    pub(crate) fn records(&self) -> BTreeMap<ChunkPos, Vec<Tag>> {
        let mut map = BTreeMap::<_, Vec<_>>::new();
        for e in &self.list {
            let chunk = crate::sim::column(e.state.position);
            map.entry(chunk).or_default().push(e.save());
        }
        map
    }
    pub(crate) fn retain_chunks(&mut self, mut keep: impl FnMut(ChunkPos) -> bool) {
        self.list
            .retain(|e| keep(crate::sim::column(e.state.position)));
    }
}
