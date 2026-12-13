//! `SpawnerMobs.isUnsafeToSleep` and `performSleepSpawning` (SIM-09).

use super::super::{farming::offset, spawning::suffocates};
use super::*;
use crate::entities::{MobSpecies, WorldEntityKind};

impl Sim {
    // BlockLogicBed.getNearestEmptyTilePos scans both halves, including overlap.
    pub(super) fn bed_exit(&self, head: BlockPos, mut skip: usize) -> Option<BlockPos> {
        let foot = head.offset(crate::redstone::repeater_input(self.world.meta(head)).opposite());
        for base in [head, foot] {
            for x in -1..=1 {
                for z in -1..=1 {
                    let p = offset(base, x, 0, z);
                    if crate::redstone::normal_cube(&self.world, p.offset(Direction::Down))
                        && self.world.block(p) == AIR
                        && self.world.block(p.offset(Direction::Up)) == AIR
                    {
                        if skip == 0 {
                            return Some(p);
                        }
                        skip -= 1;
                    }
                }
            }
        }
        None
    }

    // SpawnerMobs.isUnsafeToSleep and performSleepSpawning repeat the same search.
    pub(super) fn nightmare_candidate(&mut self) -> Option<(MobSpecies, BlockPos)> {
        use MobSpecies::{ArmoredZombie, Skeleton, Spider, Zombie};
        if !self.rule_or("doNightmares", true) || self.player.gamemode.invulnerable() {
            return None;
        }
        let player = self.player.position;
        let base = BlockPos::from_coords(player.to_array());
        let height = self.world.generator.world_type.height() as i32;
        for _ in 0..20 {
            let mut delta =
                |n| self.spawn_rng.next_int_bounded(n) - self.spawn_rng.next_int_bounded(n);
            let mut p = offset(base, delta(32), delta(16), delta(32));
            let start = p.y.clamp(1, height);
            p.y = start - 1;
            while p.y > 2 && !suffocates(&self.world, p) {
                p.y -= 1;
            }
            while p.y < start + 16
                && p.y < height
                && (!suffocates(&self.world, p.offset(Direction::Down))
                    || suffocates(&self.world, p)
                    || self.world.blocks.is_liquid(self.world.block(p)))
            {
                p.y += 1;
            }
            if p.y >= start + 16 {
                continue;
            }
            let species = [Spider, Zombie, Skeleton, ArmoredZombie]
                [self.spawn_rng.next_int_bounded(4) as usize];
            self.spawn_rng.next_float(); // moveTo yaw, reset on successful placement
            let pos = effects::center(p) - DVec3::Y * 0.5;
            if !self.can_spawn_mob(species, pos) {
                continue;
            }
            let path = crate::pathfinding::ground_path(&self.world, pos, player, 32, species);
            let Some(&last) = path.last().filter(|_| path.len() > 1) else {
                continue;
            };
            let center = effects::center(last);
            // The ray targets the node corner, but proximity uses its center.
            let ray = center - DVec3::splat(0.5) - player;
            if (center - player).abs().max_element() < 1.5
                && physics::raycast(
                    &self.world,
                    player + DVec3::Y * 1.5,
                    ray,
                    ray.length(),
                    false,
                )
                .is_none()
            {
                return Some((species, p));
            }
        }
        None
    }

    pub(super) fn interrupt_sleep(&mut self, events: &mut Vec<SimEvent>) -> bool {
        let Some((species, origin)) = self.nightmare_candidate() else {
            return false;
        };
        let bed = BlockPos::from_coords(self.player.position.to_array());
        let exit = self
            .bed_exit(bed, 1)
            .unwrap_or(origin.offset(Direction::Up));
        let pos = effects::center(exit) - DVec3::Y * 0.5;
        let id = self
            .entities
            .spawn_extended(WorldEntityKind::Mob(species), pos, DVec3::ZERO);
        self.entities.set_spawn_yaw(id, 0.);
        self.entities.spawn_init(&self.world, id);
        self.wake_up();
        // World block event 2001 plays break effects without removing the block.
        let below = BlockPos::from_coords(self.player.position.to_array()).offset(Direction::Down);
        events.push(SimEvent::BlockBroken {
            pos: below,
            id: self.world.block(below),
        });
        let key = match species {
            MobSpecies::Spider => "mob.spider",
            MobSpecies::Skeleton => "mob.skeleton",
            MobSpecies::Zombie | MobSpecies::ArmoredZombie => "mob.zombie",
            _ => unreachable!(),
        };
        events.push(SimEvent::WorldSound {
            key,
            at: pos,
            volume: 1.,
            pitch: (self.sound_rng.next_float() - self.sound_rng.next_float()) * 0.2 + 1.,
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: BlockPos = BlockPos { x: 8, y: 4, z: 8 };

    fn room() -> Sim {
        let mut s = Sim::new(World::new(51, WorldType::Empty)).unwrap();
        s.world.ensure_chunk(HEAD.chunk()).unwrap();
        for x in 0..16 {
            for z in 0..16 {
                s.world.set_block(BlockPos { x, y: 3, z }, STONE, 0);
                s.world.write_light(BlockPos { x, y: 4, z }, 0, 0);
            }
        }
        s.world.set_block(HEAD, 610, 8);
        s.world.set_block(HEAD.offset(Direction::North), 610, 0);
        s.seasons.time = 18000;
        s.player.position = DVec3::new(8.5, 4., 7.5);
        s
    }

    #[test]
    fn bed_nightmare_rules_and_exemptions() {
        {
            // BTA 8.0.1, world.rand seed 51. First draw selects a zombie at (4,4,7).
            let mut s = room();
            s.sleep_at(HEAD);
            assert!(!s.player.sleeping);
            assert_eq!(
                s.drain_feedback(),
                ["Respawn point set.", "It's not safe to sleep here."]
            );
            assert_eq!(s.entities.capped_mobs().count(), 0);
            assert_eq!(s.bed_spawn, Some(HEAD));

            s.execute_command("/gamerule doNightmares false");
            s.sleep_at(HEAD);
            assert!(s.player.sleeping);
            assert_eq!(s.player.position, DVec3::new(8.5, 4.9375, 8.9));
            s.execute_command("/gamerule doNightmares true");
            s.spawn_rng = bta_core::rng::JavaRandom::new(51);
            s.player.sleep_ticks = 99;
            let mut events = Vec::new();
            s.tick_sleep_with_events(&mut events);
            assert!(matches!(
                events.as_slice(),
                [
                    SimEvent::BlockBroken { id: STONE, .. },
                    SimEvent::WorldSound {
                        key: "mob.zombie",
                        ..
                    }
                ]
            ));
            assert!(!s.player.sleeping);
            assert_eq!(s.seasons.time, 18000);
            assert_eq!(s.world.meta(HEAD), 8);
            assert_eq!(s.player.position, DVec3::new(7.5, 4.1, 7.5));
            let mob = s.entities.hostile_render_states().next().unwrap();
            assert_eq!(mob.kind, crate::entities::HostileKind::Zombie);
            assert_eq!(mob.position, DVec3::new(7.5, 4., 8.5));
        }
        {
            let mut s = room();
            s.world.difficulty = 0;
            s.sleep_at(HEAD);
            assert!(!s.player.sleeping);
            assert_eq!(
                s.drain_feedback(),
                ["Respawn point set.", "It's not safe to sleep here."]
            );
            s.execute_command("/gamerule doNightmares false");
            s.sleep_at(HEAD);
            s.execute_command("/gamerule doNightmares true");
            s.spawn_rng.set_seed(51);
            s.player.sleep_ticks = 99;
            s.tick_sleep();
            assert!(s.seasons.time >= 24000);
            assert_eq!(s.entities.capped_mobs().count(), 0);
        }
        {
            for mode in [
                crate::Gamemode::Creative,
                crate::Gamemode::Spectator,
                crate::Gamemode::Survival,
            ] {
                let mut s = room();
                s.player.gamemode = mode;
                if mode == crate::Gamemode::Survival {
                    for x in 0..16 {
                        for z in 0..16 {
                            s.world.write_light(BlockPos { x, y: 4, z }, 0, 1);
                        }
                    }
                    s.entities.spawn_extended(
                        WorldEntityKind::Mob(MobSpecies::Spider),
                        DVec3::new(6., 4., 6.),
                        DVec3::ZERO,
                    );
                }
                s.sleep_at(HEAD);
                assert!(s.player.sleeping);
                s.player.sleep_ticks = 99;
                s.tick_sleep();
                assert!(!s.player.sleeping);
                assert!(s.seasons.time >= 24000);
            }
        }
    }
}
