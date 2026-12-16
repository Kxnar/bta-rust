use super::*;
use crate::{
    BlockPos, Direction,
    ids::*,
    player::liquid::{self, Liquid},
};

// ItemTags.IS_FIRE_PROOF in Items 8.0.1. Acid deals generic damage.
fn fireproof(id: u16) -> bool {
    matches!(id, 16392 | 16404..=16407 | 16421 | 16438..=16441)
}

fn still(id: u16) -> bool {
    matches!(id, FLUID_WATER_STILL | FLUID_LAVA_STILL | FLUID_ACID_STILL)
}

impl Entities {
    pub fn drain_collected(&mut self) -> impl Iterator<Item = EntityRenderState<ItemStack>> + '_ {
        self.collected.drain(..)
    }

    // Player.onLivingUpdate runs before EntityItem.tick decrements pickupDelay.
    pub(crate) fn pickup_drops(
        &mut self,
        player: Aabb,
        inv: &mut Inventory,
        reg: &RegistryBundle,
    ) -> Vec<(ItemStack, bool)> {
        let reach = player.expand(-1., -0.5, -1.).expand(1., 0.5, 1.);
        let mut pickups = Vec::new();
        let sounds = &mut self.sounds;
        let collected = &mut self.collected;
        self.list.retain_mut(|e| {
            if e.pickup_delay == 0
                && reach.intersects(&e.bounds())
                && let EntityKind::Dropped(item) = &mut e.state.kind
            {
                let original = *item;
                let old = item.count;
                item.count = inv.insert(*item, reg);
                if old != item.count {
                    if item.count == 0 {
                        let pitch = ((e.rng.next_float() - e.rng.next_float()) * 0.7 + 1.0) * 4.0;
                        sounds.push(EntitySound {
                            key: "item.pickup",
                            position: e.state.position - DVec3::Y * 0.125,
                            volume: 1.0,
                            pitch,
                        });
                    }
                    pickups.push((
                        ItemStack {
                            count: old - item.count,
                            ..*item
                        },
                        item.count == 0,
                    ));
                }
                if item.count == 0 {
                    collected.push(e.interpolated(1.).map_kind(|_| original));
                    return false;
                }
                return true;
            }
            true
        });
        pickups
    }
}

// Index both ticked and unticked drops. The latter can be consumed before
// their turn, or survive with a new age and pickup delay.
#[derive(Default)]
pub(super) struct DropGrid(rustc_hash::FxHashMap<BlockPos, Vec<usize>>);

impl DropGrid {
    pub(super) fn new(list: &[Entity]) -> Self {
        let mut grid = Self::default();
        for (i, e) in list.iter().enumerate() {
            if matches!(e.state.kind, EntityKind::Dropped(_)) {
                grid.0
                    .entry(BlockPos::from_coords(e.state.position.to_array()))
                    .or_default()
                    .push(i);
            }
        }
        grid
    }

    pub(super) fn clump(&mut self, list: &mut [Entity], i: usize, old: DVec3) {
        let cell = BlockPos::from_coords(list[i].state.position.to_array());
        let prev = BlockPos::from_coords(old.to_array());
        if cell != prev
            && let Some(group) = self.0.get_mut(&prev)
        {
            group.retain(|&j| j != i);
            let group = self.0.entry(cell).or_default();
            if !group.contains(&i) {
                group.push(i);
            }
        }
        let reach = list[i].bounds().expand(-0.5, 0., -0.5).expand(0.5, 0., 0.5);
        // Search for item centers up to half an item outside the reach box.
        let mut indices = Vec::new();
        for pos in liquid::cells(liquid::inset(reach, -0.125)) {
            if let Some(group) = self.0.get(&pos) {
                indices.extend_from_slice(group);
            }
        }
        indices.sort_unstable();
        for j in indices {
            if i == j || !reach.intersects(&list[j].bounds()) {
                continue;
            }
            let [a, b] = list.get_disjoint_mut([i, j]).unwrap();
            let (EntityKind::Dropped(first), EntityKind::Dropped(second)) =
                (a.state.kind, b.state.kind)
            else {
                continue;
            };
            // EntityItem.clumpToNearbyStack has a hard limit independent of inventory slots.
            if second.count == 0
                || !first.can_stack_with(second)
                || u32::from(first.count) + u32::from(second.count) > 64
            {
                continue;
            }
            let consumed = second.count > first.count;
            let (keep, remove) = if consumed { (b, a) } else { (a, b) };
            keep.age = keep.age.min(remove.age);
            keep.pickup_delay = keep.pickup_delay.max(remove.pickup_delay);
            if let EntityKind::Dropped(stack) = &mut keep.state.kind {
                stack.count = first.count + second.count;
            }
            remove.remove_drop();
            if consumed {
                break;
            }
        }
    }
}

impl Entity {
    // Keep list indices stable until the end of the clumping pass.
    pub(super) fn remove_drop(&mut self) {
        if let EntityKind::Dropped(stack) = &mut self.state.kind {
            stack.count = 0;
        }
    }

    pub(super) fn tick_drop(&mut self, world: &World, body: Aabb, stack: ItemStack) -> bool {
        let (wet, current) = liquid::water_contact(world, body, true);
        self.velocity += current;
        if wet {
            self.fire = 0;
        }
        let mut damage = 0;
        if self.fire > 0 {
            if self.fire % 20 == 0 && !fireproof(stack.id) {
                damage += 1;
            }
            self.fire -= 1;
        }
        let (lava, acid) = liquid::damaging_liquids(world, body);
        if lava {
            if !fireproof(stack.id) {
                damage += 4;
            }
            self.fire = 600;
        }
        if self.exposure.tick(acid) {
            self.acid_burst = true;
            damage += 4;
        }
        if damage > 0 {
            self.drop_health = self.drop_health.saturating_sub(damage);
            if self.drop_health == 0 {
                return false;
            }
        }
        self.was_in_water = Some(wet);
        self.drop_motion(world, body, stack);
        true
    }

    // EntityItem.handleFriction and handleBuoyancy use the center of the item,
    // and only BlockLogicFluidStill participates in buoyancy.
    fn drop_motion(&mut self, world: &World, body: Aabb, stack: ItemStack) {
        let pos = BlockPos::from_coords(self.state.position.to_array());
        let below = pos.offset(Direction::Down);
        let id = world.block(pos);
        let fluid = Liquid::of(id).filter(|_| still(id));
        let flowing = fluid.is_some_and(|kind| liquid::flow_at(world, pos, kind).is_finite());
        let floor = if self.grounded || fluid.is_some() {
            world.block(below)
        } else {
            AIR
        };
        let mut friction = if !self.grounded {
            0.98_f32
        } else if floor == AIR {
            0.588
        } else {
            world.blocks.friction(floor)
        };
        if flowing {
            if !still(floor) {
                friction = world.blocks.friction(floor);
            }
            if matches!(floor, ICE | PERMAICE) {
                friction *= 1.005;
            } else {
                friction += 0.3;
            }
        }
        self.velocity.x *= f64::from(friction);
        self.velocity.z *= f64::from(friction);
        self.velocity.y *= 0.98;
        let immersed = fluid.is_some_and(|kind| {
            let height = kind.corner(world, pos);
            (height == 1. || f64::from(height) > self.state.position.y - f64::from(pos.y) + 0.14)
                && kind.touches(world, body)
        });
        if !immersed {
            self.velocity.y -= 0.04;
            return;
        }
        self.velocity.x *= f64::from(0.98_f32);
        self.velocity.z *= f64::from(0.98_f32);
        self.velocity.y += if flowing { -0.02 } else { 0.001 };
        if matches!(floor, 550 | 600)
            || (floor == 601
                && world
                    .tile_tag(below)
                    .filter(|t| t.get_byte("hasItem") == Some(1))
                    .and_then(|t| t.get("item"))
                    .and_then(save_state::stack)
                    .is_some_and(|filter| filter.id == stack.id && filter.meta == stack.meta))
        {
            self.velocity.y -= 0.02;
        }
    }

    pub(super) fn drop_contact(&mut self, world: &World) -> bool {
        let EntityKind::Dropped(stack) = self.state.kind else {
            return true;
        };
        let body = liquid::inset(self.bounds(), 0.001);
        let wet = self.was_in_water == Some(true);
        let mut burning = false;
        for p in liquid::cells(body) {
            burning |= match world.block(p) {
                COBWEB => {
                    self.stuck_in_cobweb = true;
                    self.fall_distance = 0.;
                    false
                }
                FLUID_LAVA_STILL | FLUID_LAVA_FLOWING => Liquid::Lava.intersects_at(world, body, p),
                FIRE | 633 | 634 => crate::player::fire_touches(world, p, body),
                _ => false,
            };
        }
        if burning {
            if !fireproof(stack.id) {
                self.drop_health = self.drop_health.saturating_sub(1);
                if self.drop_health == 0 {
                    return false;
                }
            }
            if !wet {
                self.fire += 1;
                if self.fire == 0 {
                    self.fire = 300;
                }
            }
        } else if self.fire <= 0 {
            self.fire = -1;
        }
        if wet && self.fire > 0 {
            self.fire = -1;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChunkPos, WorldType};

    fn pool(block: u16) -> World {
        let mut w = World::new(6681, WorldType::Empty);
        w.ensure_chunk(ChunkPos::default()).unwrap();
        for x in 6..=10 {
            for z in 6..=10 {
                w.set_block(BlockPos { x, y: 10, z }, STONE, 0);
                for y in 11..=12 {
                    w.set_block(BlockPos { x, y, z }, block, 0);
                }
            }
        }
        w
    }

    // HAZ-07: DroppedAudit uses a zero-velocity drop with its bottom 0.15 above the floor.
    #[test]
    fn dropped_item_damage_buoyancy_and_currents() {
        // Pinned TileEntityMesh, book entity 52 at age 1, one wet face above.
        {
            let mut world = pool(FLUID_WATER_STILL);
            let pos = BlockPos { x: 8, y: 10, z: 8 };
            world.set_block(pos, 600, 0);
            let mut drops = Entities {
                next: 51,
                ..Default::default()
            };
            drops.spawn(
                EntityKind::Dropped(ItemStack::new(16468, 1)),
                DVec3::new(8.5, 11.4, 8.5),
                DVec3::ZERO,
            );
            drops.tick_actors(&world, DVec3::ZERO, false);
            let player = DVec3::new(4.5, 10., 4.5);
            assert_eq!(drops.siphon_items(&world, &[pos], player), 1);
            let velocity = DVec3::new(
                -0.15005990284046436,
                -0.03229221475340002,
                -0.09731868514348999,
            );
            assert!(
                drops.list[0].velocity.abs_diff_eq(velocity, 1e-12),
                "{:?}",
                drops.list[0].velocity
            );
            for _ in 0..32 {
                drops.tick_actors(&world, player, false);
                drops.siphon_items(&world, &[pos], player);
            }
            assert!(drops.list[0].state.position.y < 10.);
        }
        {
            let world = pool(COBWEB);
            let mut entities = Entities::default();
            entities.spawn(
                EntityKind::Dropped(ItemStack::new(STONE, 1)),
                DVec3::new(8.5, 12., 8.5),
                DVec3::ZERO,
            );
            let mut inv = Inventory::default();
            let reg = crate::inventory::fallback_registry();
            for y in [11.96, 11.95604, 11.95404] {
                entities.tick(&world, DVec3::ZERO, &mut inv, &reg);
                assert!((entities.list[0].state.position.y - y).abs() < 1e-9);
            }
        }
        {
            for (fluid, id, ticks, removed) in [
                (FLUID_LAVA_STILL, STONE, 2, true),
                (FLUID_LAVA_STILL, 16392, 140, false),
                (FLUID_ACID_STILL, STONE, 40, true),
                (FLUID_ACID_STILL, 16392, 40, true),
                (FLUID_WATER_STILL, STONE, 50, false),
            ] {
                let w = pool(fluid);
                let mut entities = Entities::default();
                entities.spawn(
                    EntityKind::Dropped(ItemStack::new(id, 1)),
                    DVec3::new(8.5, 11.275, 8.5),
                    DVec3::ZERO,
                );
                let mut inv = Inventory::default();
                let reg = crate::inventory::fallback_registry();
                for t in 1..=ticks {
                    entities.tick(&w, DVec3::ZERO, &mut inv, &reg);
                    if t == 1 {
                        let e = &entities.list[0];
                        assert!((e.state.position.y - 11.276).abs() < 1e-9);
                        assert_eq!(
                            e.drop_health,
                            if fluid == FLUID_LAVA_STILL && id == STONE {
                                3
                            } else {
                                8
                            }
                        );
                    }
                    assert_eq!(
                        entities.list.is_empty(),
                        t == ticks && removed,
                        "fluid {fluid}, item {id}, tick {t}"
                    );
                }
            }
        }
        {
            let w = pool(FLUID_ACID_STILL);
            let mut entities = Entities::default();
            entities.spawn(
                EntityKind::Dropped(ItemStack::new(STONE, 1)),
                DVec3::new(8.5, 11.275, 8.5),
                DVec3::ZERO,
            );
            entities.list[0].age = 19;
            entities.list[0].drop_health = 4;
            let nbt = entities.list[0].save();
            let mut restored = Entities::default();
            assert!(restored.load(&nbt));
            let mut inv = Inventory::default();
            let reg = crate::inventory::fallback_registry();
            for t in 1..=20 {
                restored.tick(&w, DVec3::ZERO, &mut inv, &reg);
                assert_eq!(restored.list.is_empty(), t == 20);
            }
        }
        {
            // DroppedAudit, arrangement 0 (level pool) and 1 (eastward current).
            for (altitude, flowing, ticks, x, y) in [
                (0.15, false, 10, 8.5, 11.2018284),
                (0.15, true, 10, 8.9871076, 11.0),
                (0.75, true, 1, 8.5126, 11.71),
            ] {
                let mut w = pool(AIR);
                for x in 6..=10 {
                    for z in 6..=10 {
                        w.set_block(
                            BlockPos { x, y: 11, z },
                            FLUID_WATER_STILL,
                            u8::from(flowing && x > 8),
                        );
                    }
                }
                let mut drops = Entities::default();
                drops.spawn(
                    EntityKind::Dropped(ItemStack::new(STONE, 1)),
                    DVec3::new(8.5, 11.125 + altitude, 8.5),
                    DVec3::ZERO,
                );
                for _ in 0..ticks {
                    drops.tick_actors(&w, DVec3::ZERO, true);
                }
                assert!(
                    drops.list[0]
                        .state
                        .position
                        .distance(DVec3::new(x, y + 0.125, 8.5))
                        < 1e-6
                );
            }
        }
    }

    fn drop_at(drops: &mut Entities, offset: DVec3, count: u16, delay: u16) {
        drops.spawn(
            EntityKind::Dropped(ItemStack::new(STONE, count)),
            DVec3::new(8.5, 11.125, 8.5) + offset,
            DVec3::ZERO,
        );
        drops.list.last_mut().unwrap().pickup_delay = delay;
    }

    #[test]
    fn dropped_item_pickup_clumping_and_expiry() {
        {
            let w = pool(AIR);
            let player = DVec3::new(8.5, 11., 8.5);
            let reg = crate::inventory::fallback_registry();
            let mut inv = Inventory::default();
            let mut drops = Entities::default();
            drop_at(&mut drops, DVec3::new(1.2, 0., 1.2), 1, 0);
            drop_at(&mut drops, DVec3::X * 1.45, 2, 0);
            drop_at(&mut drops, DVec3::Y * 2.4, 3, 0);
            let got = drops.tick(&w, player, &mut inv, &reg);
            assert_eq!(got, [(ItemStack::new(STONE, 1), true)]);
            let collected = drops.drain_collected().collect::<Vec<_>>();
            assert_eq!(collected.len(), 1);
            assert_eq!(collected[0].kind, ItemStack::new(STONE, 1));
            let mut drops = Entities::default();
            drop_at(&mut drops, DVec3::X * 0.1, 20, 0);
            drop_at(&mut drops, DVec3::ZERO, 5, 40);
            assert_eq!(
                drops.tick(&w, player, &mut inv, &reg),
                [(ItemStack::new(STONE, 20), true)]
            );
            for _ in 1..40 {
                assert!(drops.tick(&w, player, &mut inv, &reg).is_empty());
            }
            assert_eq!(
                drops.tick(&w, player, &mut inv, &reg),
                [(ItemStack::new(STONE, 5), true)]
            );
        }
        {
            let w = pool(AIR);
            for (offset, first, second) in [
                (DVec3::X * 0.1, 40, 40),
                (DVec3::X * 0.8, 15, 40),
                (DVec3::Y * 0.4, 15, 40),
            ] {
                let mut drops = Entities::default();
                drop_at(&mut drops, offset, first, 0);
                drop_at(&mut drops, DVec3::ZERO, second, 0);
                drops.tick_actors(&w, DVec3::ZERO, true);
                assert_eq!(drops.list.len(), 2);
            }
            let mut drops = Entities::default();
            drop_at(&mut drops, DVec3::X * 0.6, 31, 40);
            drop_at(&mut drops, DVec3::ZERO, 33, 0);
            drops.list[1].age = 15;
            drops.tick_actors(&w, DVec3::ZERO, true);
            assert_eq!(drops.list.len(), 1);
            let e = &drops.list[0];
            assert_eq!(e.state.kind, EntityKind::Dropped(ItemStack::new(STONE, 64)));
            assert_eq!(e.state.position.x, 8.5);
            assert_eq!(e.age, 1);
            assert_eq!(e.pickup_delay, 38);
        }
        {
            assert!(!item_expired(1, 0));
            assert!(!item_expired(19, 0));
            assert!(item_expired(20, 0));
        }
    }
}
