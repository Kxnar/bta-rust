use super::*;
use crate::Aabb;

impl Sim {
    pub(super) fn update_vent_stack(&mut self, p: BlockPos, placed: bool) {
        let stacked = self.world.block(p.offset(Direction::Down)) == THERMAL_VENT;
        if placed {
            let charge = if stacked {
                self.drop_rng.next_int_bounded(4) as u8
            } else {
                0
            };
            self.world.set_metadata_without_neighbor_updates(p, charge);
        } else if !stacked && self.world.meta(p) & 7 != 0 {
            self.world.set_metadata_without_neighbor_updates(p, 0);
        }
    }

    pub(super) fn tick_vent(&mut self, p: BlockPos) {
        if self
            .world
            .blocks
            .is_opaque(self.world.block(p.offset(Direction::Up)))
        {
            return;
        }
        if self.world.block(p.offset(Direction::Down)) != THERMAL_VENT {
            self.update_vent_stack(p, false);
            return;
        }
        if self.drop_rng.next_int_bounded(4) == 0 {
            return;
        }
        let charge = self.world.meta(p) & 7;
        if charge < 4 {
            self.world
                .set_metadata_without_neighbor_updates(p, charge + 1);
            return;
        }
        let center = effects::center(p);
        let plume = center + DVec3::Y * 0.625;
        for _ in 0..40 {
            let x = (f64::from(self.drop_rng.next_float()) - 0.5) * 0.5;
            let z = (f64::from(self.drop_rng.next_float()) - 0.5) * 0.5;
            let lift = 0.25 + f64::from(self.drop_rng.next_float());
            let velocity = DVec3::new(x, 0.25 + f64::from(self.drop_rng.next_float()), z);
            self.particle(ParticleKind::VentSmoke { lift }, plume);
            self.particle(ParticleKind::VentFlame { velocity }, plume);
        }
        self.thermal_ping(center);
        let area = Aabb {
            min_x: center.x - 1.5,
            min_y: center.y - 0.5,
            min_z: center.z - 1.5,
            max_x: center.x + 1.5,
            max_y: center.y + 6.5,
            max_z: center.z + 1.5,
        };
        self.entities.fling_in(area, DVec3::Y * 2.);
        if area.intersects(&self.player.bounds()) {
            self.player.fall_distance = 0.;
            self.player
                .push
                .fling(&mut self.player.velocity, DVec3::Y * 2.);
            self.award("flingVent");
        }
        if self.world.owned_vents.remove(&p) {
            self.award("explode_stacked_vent");
        }
        self.world.set_metadata_without_neighbor_updates(p, 0);
    }

    fn thermal_ping(&mut self, position: DVec3) {
        let distance = self.player.position.distance(position);
        if distance > 200. {
            return;
        }
        let pitch = 0.8 + (self.drop_rng.next_float() - self.drop_rng.next_float()) * 0.45;
        let mut play = |key| {
            self.entities.sounds.push(entities::EntitySound {
                position,
                key,
                volume: 20.,
                pitch,
            })
        };
        if distance <= 40. {
            play("tile.crumble");
        } else if distance <= 120. {
            play("tile.deepcrumble");
        }
        if self.world.generator.world_type.is_nether() {
            play(if distance <= 40. {
                "tile.deepboom"
            } else {
                "tile.deepquietboom"
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bta_core::rng::JavaRandom;

    const TOP: BlockPos = BlockPos { x: 8, y: 40, z: 8 };
    fn setup(below: u16, roof: u16) -> Sim {
        let mut sim = Sim::new(World::new(62498, WorldType::Empty)).unwrap();
        sim.world.ensure_chunk(TOP.chunk()).unwrap();
        sim.world.set_block(TOP.offset(Direction::Down), below, 0);
        sim.world.set_block(TOP, THERMAL_VENT, 3);
        sim.world.set_block(TOP.offset(Direction::Up), roof, 0);
        sim.player.position = DVec3::splat(300.);
        sim.drop_rng = JavaRandom::new(0);
        sim
    }

    // BLOCK-18: VentAudit, ten BlockLogicThermalVent.updateTick calls with seed 0.
    #[test]
    fn vent_launch_placement_and_push() {
        {
            for (below, roof, expected, next) in [
                (AIR, AIR, [0; 10], 1360),
                (801, AIR, [0; 10], 1360),
                (AIR, STONE, [3; 10], 1360),
                (THERMAL_VENT, STONE, [3; 10], 1360),
                (THERMAL_VENT, AIR, [4, 0, 1, 2, 2, 2, 2, 2, 3, 4], 8098),
            ] {
                let mut sim = setup(below, roof);
                sim.entities.spawn(
                    EntityKind::Passive(entities::MobKind::Cow),
                    DVec3::new(8.5, 41., 8.5),
                    DVec3::ZERO,
                );
                for charge in expected {
                    sim.tick_vent(TOP);
                    assert_eq!(sim.world.meta(TOP), charge);
                }
                assert_eq!(sim.drop_rng.next_int_bounded(10000), next);
                let erupted = next == 8098;
                assert_eq!(
                    sim.extended_entities().next().unwrap().velocity.y,
                    if erupted { 2. } else { 0. }
                );
                let particles = sim.drain_particles();
                assert_eq!(particles.len(), if erupted { 80 } else { 0 });
                for pair in particles.as_chunks::<2>().0 {
                    assert!(matches!(pair[0].kind, ParticleKind::VentSmoke { .. }));
                    assert!(matches!(pair[1].kind, ParticleKind::VentFlame { .. }));
                    assert_eq!(pair[0].position, DVec3::new(8.5, 41.125, 8.5));
                }
            }
        }
        {
            let mut sim = setup(THERMAL_VENT, AIR);
            for (seed, charge) in [2, 1, 2, 0, 1].into_iter().enumerate() {
                sim.drop_rng = JavaRandom::new(seed as i64 * 12345);
                sim.update_vent_stack(TOP, true);
                assert_eq!(sim.world.meta(TOP), charge);
            }
            sim.world.owned_vents.insert(TOP);
            sim.player.position = DVec3::new(8.5, 41., 8.5);
            sim.player.fall_distance = 10.;
            sim.player.velocity = DVec3::ZERO;
            for times in 1..=2 {
                sim.world.set_metadata_without_neighbor_updates(TOP, 4);
                sim.drop_rng = JavaRandom::new(0);
                sim.tick_vent(TOP);
                assert!((sim.player.velocity.y - 2. * f64::from(times).sqrt()).abs() < 1e-10);
                assert_eq!(sim.player.fall_distance, 0.);
                assert_eq!(sim.entities.sounds.last().unwrap().key, "tile.crumble");
                assert!(!sim.world.owned_vents.contains(&TOP));
            }
            sim.world.set_metadata_without_neighbor_updates(TOP, 3);
            sim.world.set_block(TOP.offset(Direction::Down), AIR, 0);
            sim.react_to_changes(0);
            assert_eq!(sim.world.meta(TOP), 0);
            sim.world.owned_vents.insert(TOP);
            sim.world.set_block(TOP, AIR, 0);
            assert!(!sim.world.owned_vents.contains(&TOP));
        }
    }
}
