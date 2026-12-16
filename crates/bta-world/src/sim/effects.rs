use super::*;
use crate::entities::{WorldEntity, WorldEntityKind};
use crate::player::Assailant;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParticleKind {
    BlockBreak { block: u16, meta: u8 },
    Rubyglass { face: Direction },
    ArrowTrail { velocity: DVec3 },
    ItemFragment { item: u16 },
    AcidBurst { width: f64, height: f64 },
    VentTrail { velocity: DVec3 },
    Flame,
    Smoke,
    DirectionalSmoke { velocity: DVec3 },
    LargeSmoke,
    VentSmoke { lift: f64 },
    VentFlame { velocity: DVec3 },
    RedstoneDust,
    AshMote,
    Explosion,
    DeathPuff { velocity: DVec3 },
    Splash,
    FishingBubble { velocity: DVec3 },
    FishingSplash { velocity: DVec3 },
    WaterEntry { width: f32, impact: f32 },
    Portal,
    Heart,
    Crit,
    Note { pitch: u8, instrument: u8 },
    Firefly { color: u8 },
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleEvent {
    pub position: DVec3,
    pub kind: ParticleKind,
}
pub(super) fn center(p: BlockPos) -> DVec3 {
    DVec3::new(p.x as f64 + 0.5, p.y as f64 + 0.5, p.z as f64 + 0.5)
}
impl Sim {
    pub fn drain_particles(&mut self) -> Vec<ParticleEvent> {
        self.particles.drain(..).collect()
    }
    pub fn extended_entities(&self) -> impl Iterator<Item = WorldEntity> + '_ {
        self.entities.extended_entities()
    }
    pub(super) fn particle(&mut self, kind: ParticleKind, position: DVec3) {
        if self.particles.len() == 4096 {
            self.particles.pop_front();
        }
        self.particles.push_back(ParticleEvent { kind, position });
    }
    /// `Instrument.getInstrumentFromBlock` for the block below a note block.
    pub(super) fn instrument(&self, below: u16) -> u8 {
        let material = self
            .registry
            .blocks
            .iter()
            .find(|b| b.id == below)
            .map(|b| b.material.as_str());
        match (below, material) {
            (439, _) => 7,
            (434 | 793 | 390..=394 | 400..=404, _) => 8,
            (682 | 683, _) => 10,
            (PERMAFROST | ICE, _) | (_, Some("permafrost" | "ice")) => 9,
            (STONE | COBBLE_STONE | 436, _)
            | (
                _,
                Some(
                    "stone" | "basalt" | "limestone" | "granite" | "slate" | "gloomstone"
                    | "netherrack" | "marble" | "diamond" | "olivine" | "quartz" | "lapis",
                ),
            ) => 1,
            (SAND, _) | (_, Some("sand")) => 2,
            (GLASS, _) | (_, Some("glass")) => 3,
            (LOG_OAK | PLANKS_OAK, _) | (_, Some("wood")) => 4,
            (810, _) | (_, Some("soul_sand")) => 5,
            (_, Some("steel")) => 6,
            _ => 0,
        }
    }
    /// A positional `World.playSoundEffect` in `WORLD_SOUNDS`, delivered with this
    /// tick's events.
    pub(super) fn world_sound(&mut self, key: &'static str, at: DVec3, volume: f32, pitch: f32) {
        self.pending_world_sounds.push(SimEvent::WorldSound {
            key,
            at,
            volume,
            pitch,
        });
    }
    /// `RenderGlobal.levelEvent` 1003: either door sample, chosen by an unseeded
    /// `Math.random()` independent of the new state, at pitch `rand * 0.1 + 0.9`
    /// from the world random, from the block's centre (AUDIO-22).
    pub(super) fn door_event(&mut self, p: BlockPos) {
        let key = if self.sound_rng.next_boolean() {
            "random.door_open"
        } else {
            "random.door_close"
        };
        let pitch = self.drop_rng.next_float() * 0.1 + 0.9;
        self.world_sound(key, center(p), 1.0, pitch);
    }
    pub(super) fn play_note(&mut self, p: BlockPos, meta: u8) {
        if self
            .world
            .blocks
            .is_opaque(self.world.block(p.offset(Direction::Up)))
        {
            return;
        }
        let instrument = self.instrument(self.world.block(p.offset(Direction::Down)));
        self.particle(
            ParticleKind::Note {
                pitch: meta & 63,
                instrument,
            },
            center(p) + DVec3::Y * 0.7,
        );
        // `BlockLogicNote.triggerEvent` (AUDIO-19): pitch `2^((note - 12) / 12)`
        // at volume 3, which widens the 16-block range to 48.
        let key = [
            "note.harp",
            "note.bd",
            "note.snare",
            "note.hat",
            "note.bassattack",
            "note.chant",
            "note.drum_steel",
            "note.chip_triangle",
            "note.guitar_electric",
            "note.celesta",
            "note.wood_block",
        ][usize::from(instrument)];
        let pitch = 2f64.powf(f64::from(i32::from(meta & 63) - 12) / 12.0) as f32;
        self.world_sound(key, center(p), 3.0, pitch);
    }
    pub(super) fn ignite_tnt(&mut self, p: BlockPos, chain: bool) {
        self.world.set_block(p, AIR, 0);
        let fuse = if chain {
            10 + self.drop_rng.next_int_bounded(20) as i8
        } else {
            80
        };
        self.entities
            .spawn_tnt(center(p), fuse, &mut self.tnt_launch_rng);
        if !chain {
            self.sounds.push((p, "tile.tnt.fuse"));
        }
    }
    /// `World.createExplosion`. The `Explosion` constructor picks the griefing rule
    /// from the exploder, and `addEffects` lights fires for a flaming blast.
    pub(super) fn explode_from(&mut self, pos: DVec3, size: f32, blast: crate::entities::Blast) {
        use crate::entities::BlastSource;
        let mut terrain =
            !matches!(blast.source, BlastSource::Mob(_)) || self.rule_or("doMobGriefing", true);
        if blast.source == BlastSource::World && !self.rule_or("doExplosionGriefing", true) {
            terrain = false;
        }
        let cannon = matches!(blast.source, BlastSource::Cannonball { .. });
        let by = match blast.source {
            BlastSource::Cannonball { player, mob } => {
                if player {
                    Some(Assailant::player(self.player.position))
                } else {
                    mob
                }
            }
            BlastSource::Mob(mob) => mob,
            BlastSource::Player => Some(Assailant::player(self.player.position)),
            BlastSource::World => None,
        };
        let points = self.explode_with_terrain(pos, size, terrain && !cannon, by, cannon);
        if terrain && blast.flaming {
            self.explosion_fire(&points);
        }
    }
    /// `Explosion.createFire`: each cleared position over a solid block catches
    /// fire one time in three, sulfuric over the sulfur-burning blocks. Java rolls
    /// a fresh unseeded random here.
    fn explosion_fire(&mut self, points: &std::collections::BTreeSet<BlockPos>) {
        for &p in points {
            let below = self.world.block(p.offset(Direction::Down));
            if self.world.block(p) != AIR
                || !self.world.blocks.is_opaque(below)
                || self.drop_rng.next_int_bounded(3) != 0
            {
                continue;
            }
            let sulfuric = matches!(below, 820 | 1085..=1092 | 1098);
            self.world
                .set_block(p, if sulfuric { 634 } else { FIRE }, 0);
        }
    }
    fn explode_with_terrain(
        &mut self,
        pos: DVec3,
        size: f32,
        terrain: bool,
        by: Option<Assailant>,
        cannon: bool,
    ) -> std::collections::BTreeSet<BlockPos> {
        let points = if cannon {
            Default::default()
        } else {
            crate::explosion::affected_blocks(
                &self.world,
                &self.registry,
                pos,
                size,
                &mut self.drop_rng,
            )
        };
        self.entities.blast_entities(&self.world, pos, size, cannon);
        let body = self.player.bounds();
        if (cannon || by.is_none_or(|a| a.key != "minecraft:player"))
            && let Some((damage, push)) =
                crate::explosion::impact(&self.world, pos, size, self.player.position, body, cannon)
        {
            self.player.blast(self.world.difficulty, damage, push, by);
        }
        self.particle(ParticleKind::Explosion, pos);
        let pitch = (1.0 + (self.sound_rng.next_float() - self.sound_rng.next_float()) * 0.2) * 0.7;
        self.pending_world_sounds.push(SimEvent::WorldSound {
            key: "random.explode",
            at: pos,
            volume: 4.0,
            pitch,
        });
        if !terrain {
            return points;
        }
        for &p in &points {
            self.destroy_by_explosion(p);
        }
        points
    }
    // SIM-20: Explosion.addEffects drops the block before removal. TNT
    // suppresses its item and primes a short fuse in onDestroyedByExplosion.
    fn destroy_by_explosion(&mut self, p: BlockPos) {
        let id = self.world.block(p);
        match id {
            AIR => return,
            580 => return self.ignite_tnt(p, true),
            _ => {}
        }
        let data = self.world.meta(p);
        let drops = match id {
            LAYER_SNOW => [
                Some(ItemStack::new(AMMO_SNOWBALL, u16::from(data & 7) + 1)),
                None,
            ],
            // Specimens only drop intact for WORLD, SILK_TOUCH and PICK_BLOCK.
            870..=874 | 920..=923 => [None, None],
            // BlockLogicPistonMoving.dropWithCause forwards WORLD to the payload.
            523 => self
                .world
                .tile_tag(p)
                .and_then(|t| t.get_int("blockId"))
                .and_then(|id| u16::try_from(id).ok())
                .filter(|&id| id != 523 && crate::world::known_block(id))
                .map_or([None, None], |id| {
                    inventory::world_break_drops(&self.registry, id, data, &mut self.drop_rng)
                }),
            _ if self.world.blocks.is_liquid(id) => [None, None],
            _ => inventory::world_break_drops(&self.registry, id, data, &mut self.drop_rng),
        };
        for mut stack in drops.into_iter().flatten() {
            if id == 712
                && let Some(flag) = self.flag_item_data(p)
            {
                stack.data = flag;
            }
            self.drop_mined_item(p, stack);
        }
        if let Some(event) = self.spill_removed_block(p, id) {
            self.pending_world_sounds.push(event);
        }
        self.world.set_block(p, AIR, 0);
        if id == MOB_SPAWNER {
            self.drop_removed_spawners();
        }
    }

    pub(super) fn spawner_tick(&mut self, p: BlockPos, id: &str, delay: &mut i16) {
        let origin = center(p);
        let active = self.player.position.distance_squared(origin) < 256.;
        self.world.tick_spawner_yaw(p, *delay, active);
        if !active {
            return;
        }
        let mut point = || f64::from(self.drop_rng.next_float()) - 0.5;
        let at = origin + DVec3::new(point(), point(), point());
        self.particle(ParticleKind::Smoke, at);
        self.particle(ParticleKind::Flame, at);
        if self.world.difficulty == 0 || id.eq_ignore_ascii_case("none") {
            return;
        }
        let next_delay = |r: &mut bta_core::rng::JavaRandom| 200 + r.next_int_bounded(600) as i16;
        if *delay == -1 {
            *delay = next_delay(&mut self.drop_rng);
        }
        if *delay > 0 {
            *delay -= 1;
            return;
        }
        let Some(kind @ WorldEntityKind::Mob(species)) = WorldEntityKind::from_key(id) else {
            return;
        };
        let area = Aabb {
            min_x: origin.x - 8.5,
            max_x: origin.x + 8.5,
            min_y: origin.y - 4.5,
            max_y: origin.y + 4.5,
            min_z: origin.z - 8.5,
            max_z: origin.z + 8.5,
        };
        let mut near = self
            .extended_entities()
            .filter(|e| {
                e.pose.kind == kind
                    && self
                        .entities
                        .actor_bounds(e.pose.id)
                        .is_some_and(|b| b.intersects(&area))
            })
            .count();
        for _ in 0..4 {
            if near >= 6 {
                *delay = next_delay(&mut self.drop_rng);
                return;
            }
            let r = &mut self.drop_rng;
            let pos = DVec3::new(
                p.x as f64 + (r.next_double() - r.next_double()) * 4.,
                (p.y + r.next_int_bounded(3) - 1) as f64,
                p.z as f64 + (r.next_double() - r.next_double()) * 4.,
            );
            let yaw = r.next_float() * 360.;
            if self.can_spawn_mob(species, pos) {
                let id = self.entities.spawn_extended(kind, pos, DVec3::ZERO);
                self.entities.set_spawn_yaw(id, yaw);
                self.entities.spawn_init(&self.world, id);
                near += 1;
                for _ in 0..20 {
                    let mut offset = || (f64::from(self.drop_rng.next_float()) - 0.5) * 2.;
                    let at = origin + DVec3::new(offset(), offset(), offset());
                    self.particle(ParticleKind::Smoke, at);
                    self.particle(ParticleKind::Flame, at);
                }
            }
            *delay = next_delay(&mut self.drop_rng);
        }
    }
}
pub(super) type ParticleQueue = VecDeque<ParticleEvent>;

#[cfg(test)]
mod impact_audio_tests {
    use super::*;

    #[test]
    fn impact_audio_uses_the_original_explosion_origin() {
        for (index, position) in [
            DVec3::new(12.375, 17.625, 11.125),
            DVec3::new(-2.25, 23.875, 6.375),
        ]
        .into_iter()
        .enumerate()
        {
            for terrain in [false, true] {
                let mut sim = Sim::new(World::new(887, WorldType::Empty)).unwrap();
                sim.explode_with_terrain(position, 4.0, terrain, None, false);
                let events = sim.step(InputFrame::default()).unwrap();
                let cues: Vec<_> = events
                    .iter()
                    .filter_map(|event| {
                        if let SimEvent::WorldSound {
                            key: "random.explode",
                            at,
                            volume,
                            pitch,
                        } = *event
                        {
                            Some((at, volume, pitch))
                        } else {
                            None
                        }
                    })
                    .collect();
                assert_eq!(cues.len(), 1);
                let (at, volume, pitch) = cues[0];
                assert_eq!(at, position);
                assert_eq!(volume, 4.0);
                println!(
                    "explosion {index}.{terrain} random.explode {} {} {:.9} {:.9} {:.9}",
                    volume.to_bits(),
                    pitch.to_bits(),
                    at.x,
                    at.y,
                    at.z
                );
                assert!(
                    !sim.step(InputFrame::default())
                        .unwrap()
                        .iter()
                        .any(|event| matches!(
                            event,
                            SimEvent::WorldSound {
                                key: "random.explode",
                                ..
                            }
                        ))
                );
            }
        }
    }
}
