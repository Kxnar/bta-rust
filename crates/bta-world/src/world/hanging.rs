//! The four CommandHelper hanging features are placed by command only in 8.0.1.
use super::*;
use crate::ItemStack;
use bta_core::rng::JavaRandom;

fn loot(r: &mut JavaRandom) -> Option<ItemStack> {
    // WorldFeatureHangingDungeon.lootNormal in insertion order, including nine records.
    let mut roll = r.next_double() * 1092.;
    for (id, weight, min, max) in [
        (16499, 50, 1, 6),
        (16450, 3, 1, 1),
        (16459, 100, 6, 24),
        (16476, 100, 6, 24),
        (16488, 100, 3, 9),
        (580, 50, 4, 12),
        (540, 50, 12, 32),
        (541, 50, 9, 16),
        (16394, 100, 5, 8),
        (16393, 100, 5, 10),
    ]
    .into_iter()
    .chain((18384..=18392).map(|id| (id, 1, 1, 1)))
    .chain([(232, 100, 2, 7), (16480, 100, 2, 7)])
    {
        roll -= f64::from(weight);
        if roll <= 0. {
            let n = if min == max {
                min
            } else {
                min + r.next_int_bounded(max - min + 1)
            };
            return Some(ItemStack::new(id, n as u16));
        }
    }
    None // 180 empty weight
}

impl World {
    pub(crate) fn place_hanging_dungeon(
        &mut self,
        feature: &str,
        p: BlockPos,
    ) -> Result<(), &'static str> {
        let palette = match feature {
            "HangingDungeonBasalt" => [126, 43, 863],
            "HangingDungeonSlate" => [130, 864, 1070],
            "HangingDungeonGloomstone" => [1034, 46, 867],
            "HangingDungeonNetherrack" => [804, 45, 866],
            _ => return Err("Unknown feature"),
        };
        if !self.hanging_platform(p, palette) {
            return Err("Could not place feature");
        }
        Ok(())
    }

    fn hanging_platform(&mut self, p: BlockPos, palette: [u16; 3]) -> bool {
        let at = |dx, y, dz| BlockPos {
            x: p.x + dx,
            y,
            z: p.z + dz,
        };
        let corners = [(0, 0), (6, 0), (0, 6), (6, 6)];
        let height = self.generator.world_type.height() as i32;
        if !(0..height).contains(&p.y)
            || self
                .ensure_chunks(corners.map(|(x, z)| at(x, p.y, z).chunk()))
                .is_err()
        {
            return false;
        }
        let mut anchors = [p.y; 4];
        for (anchor, (x, z)) in anchors.iter_mut().zip(corners) {
            let Some(y) = (p.y..height).find(|&y| self.blocks.is_solid(self.block(at(x, y, z))))
            else {
                return false;
            };
            *anchor = y;
        }
        let low = *anchors.iter().min().unwrap();
        if low - p.y < 10 {
            return false;
        }
        let floor = low
            - self
                .population_rng
                .next_int_bounded(low - p.y)
                .clamp(10, 32);
        if anchors.iter().any(|&y| y - floor > 64) {
            return false;
        }
        for ((x, z), top) in corners.into_iter().zip(anchors) {
            for y in floor..top {
                // Even a single-entry rope bag consumes a double.
                self.population_rng.next_double();
                self.set_block(at(x, y, z), 111, 0);
            }
        }
        for x in 0..7 {
            for z in 0..7 {
                let roll = self.population_rng.next_double() * 1.85;
                let id = palette[usize::from(roll > 1.) + usize::from(roll > 1.75)];
                self.set_block(at(x, floor, z), id, 0);
            }
        }
        for i in 1..6 {
            for (x, z) in [(i, 0), (i, 6), (0, i), (6, i)] {
                self.population_rng.next_double();
                self.set_block(at(x, floor + 4, z), 111, 0);
            }
        }
        let spawner = at(3, floor + 1, 3);
        self.set_block(spawner, 640, 0);
        self.set_container(
            spawner,
            Container::MobSpawner {
                entity_id: "minecraft:zombie_pigman".into(),
                delay: 20,
            },
        );
        let mut sides = vec![(6, 3), (0, 3), (3, 6), (3, 0)];
        for _ in 0..2 {
            // Java passes size - 1 to nextInt, excluding the last side.
            let (x, z) =
                sides.remove(self.population_rng.next_int_bounded(sides.len() as i32 - 1) as usize);
            let chest = at(x, floor + 1, z);
            let meta = 224 + self.population_rng.next_int_bounded(3) as u8;
            self.set_block(chest, 683, meta);
            let mut slots = [None; 27];
            let mut i = 0;
            // The loop condition draws a fresh bound on every comparison.
            while i < 3 + self.population_rng.next_int_bounded(8) {
                let index = (27. * self.population_rng.next_float()) as usize;
                slots[index] = loot(&mut self.population_rng);
                i += 1;
            }
            self.set_container(chest, Container::Chest(slots));
        }
        if self.population_rng.next_int_bounded(6) == 0 {
            let angle = std::f64::consts::TAU * f64::from(self.population_rng.next_float());
            let dist = f64::from(14. + 7. * self.population_rng.next_float());
            let next = at(
                (dist * angle.cos()).floor() as i32,
                p.y - 2 + self.population_rng.next_int_bounded(5),
                (-dist * angle.sin()).floor() as i32,
            );
            self.hanging_platform(next, palette);
        }
        true
    }
}

#[test]
fn hanging_command_chests() {
    use crate::Sim;
    for (feature, java_hash) in [
        ("HangingDungeonNetherrack", 3337493813528681309_i64),
        ("HangingDungeonBasalt", 132302589751692893),
        ("HangingDungeonGloomstone", -2123499593059545507),
        ("HangingDungeonSlate", -8039830465229420707),
    ] {
        let mut sim = Sim::new(World::new(42, WorldType::Empty)).unwrap();
        let cmd = format!("/place {feature} 4 32 4");
        assert_eq!(sim.execute_command(&cmd), ["Could not place feature"]);
        for x in 0..16 {
            for z in 0..16 {
                sim.world.set_block(BlockPos { x, y: 64, z }, 800, 0);
            }
        }
        assert!(sim.execute_command(&cmd)[0].starts_with("Placed"));
        // Actual 8.0.1 WorldFeatureHangingDungeonBase.place, Random(42).
        // Hash the entire volume below the ceiling in Java x/z/y order.
        let mut hash = 0_i64;
        for x in 0..16 {
            for z in 0..16 {
                for y in 30..64 {
                    let p = BlockPos { x, y, z };
                    let cell = i64::from(sim.world.block(p)) * 256 + i64::from(sim.world.meta(p));
                    hash = hash.wrapping_mul(31).wrapping_add(cell);
                }
            }
        }
        assert_eq!(hash, java_hash, "{feature}");
        for (x, z, meta, items) in [
            (4, 7, 226, [(9, 16488, 9), (10, 16394, 7), (13, 16394, 8)]),
            (7, 10, 225, [(7, 16393, 8), (14, 16476, 8), (17, 16459, 8)]),
        ] {
            let q = BlockPos { x, y: 42, z };
            assert_eq!((sim.world.block(q), sim.world.meta(q)), (683, meta));
            let mut expected = [None; 27];
            for (slot, id, n) in items {
                expected[slot] = Some(ItemStack::new(id, n));
            }
            assert_eq!(sim.world.container(q), Some(Container::Chest(expected)));
        }
    }
}
