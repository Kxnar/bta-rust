use super::*;
use crate::entities::{MobSpecies, WorldEntity, WorldEntityKind};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParticleKind {
    BlockBreak { block: u16, meta: u8 },
    Flame,
    Smoke,
    Explosion,
    Splash,
    Portal,
    Heart,
    Crit,
    Note { pitch: u8, instrument: u8 },
    Firefly,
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
    pub fn vignette_target(&self) -> f32 {
        let b = self.player.bounds();
        let v = self.player.position + DVec3::Y * ((b.max_y - b.min_y) * 0.66);
        let p = BlockPos {
            x: v.x.floor() as i32,
            y: v.y.floor() as i32,
            z: v.z.floor() as i32,
        };
        let packed = self.world.packed_light(p);
        let sky = if self.world.generator.world_type.has_sky() {
            packed >> 4
        } else {
            0
        };
        let level = sky.saturating_sub(self.sky_darkness(0.)).max(packed & 15);
        1. - lighting::ramp_with_min(
            level,
            if self.world.generator.world_type.is_nether() {
                0.15
            } else {
                0.05
            },
        )
    }
    pub(super) fn play_note(&mut self, p: BlockPos, meta: u8) {
        if self
            .world
            .blocks
            .is_opaque(self.world.block(p.offset(Direction::Up)))
        {
            return;
        }
        let below = self.world.block(p.offset(Direction::Down));
        let material = self
            .registry
            .blocks
            .iter()
            .find(|b| b.id == below)
            .map(|b| b.material.as_str());
        let instrument = match (below, material) {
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
        };
        self.particle(
            ParticleKind::Note {
                pitch: meta & 63,
                instrument,
            },
            center(p) + DVec3::Y * 0.7,
        );
        self.sounds.push((
            p,
            [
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
            ][usize::from(instrument)],
        ));
    }
    pub(super) fn ignite_tnt(&mut self, p: BlockPos, chain: bool) {
        if self.world.block(p) != 580 {
            return;
        }
        self.world.set_block(p, AIR, 0);
        let fuse = if chain {
            10 + self.drop_rng.next_int_bounded(20) as i8
        } else {
            80
        };
        self.entities.spawn_tnt(center(p), fuse, &mut self.drop_rng);
        if !chain {
            self.sounds.push((p, "tile.tnt.fuse"));
        }
    }
    pub(super) fn explode(&mut self, pos: DVec3, size: f32) {
        self.explode_with_terrain(pos, size, true);
    }
    pub(super) fn explode_with_terrain(&mut self, pos: DVec3, size: f32, terrain: bool) {
        let points = crate::explosion::affected_blocks(
            &self.world,
            &self.registry,
            pos,
            size,
            &mut self.drop_rng,
        );
        self.entities.blast_mobs(&self.world, pos, size);
        let body = self.player.bounds();
        if let Some((damage, push)) =
            crate::explosion::impact(&self.world, pos, size, self.player.position, body)
        {
            self.player.blast_damage(damage, push);
        }
        self.particle(ParticleKind::Explosion, pos);
        self.sounds.push((
            BlockPos {
                x: pos.x.floor() as i32,
                y: pos.y.floor() as i32,
                z: pos.z.floor() as i32,
            },
            "random.explode",
        ));
        if !terrain {
            return;
        }
        for p in points {
            match self.world.block(p) {
                AIR => {}
                580 => self.ignite_tnt(p, true),
                _ => {
                    self.world.set_block(p, AIR, 0);
                }
            }
        }
    }
    pub(super) fn spawner_tick(&mut self, p: BlockPos, id: &str, delay: &mut i16) {
        let origin = center(p);
        if self.player.position.distance_squared(origin) > 256. {
            return;
        }
        self.particle(ParticleKind::Smoke, origin);
        self.particle(ParticleKind::Flame, origin);
        let next_delay = |r: &mut bta_core::rng::JavaRandom| 200 + r.next_int_bounded(600) as i16;
        if *delay < 0 {
            *delay = next_delay(&mut self.drop_rng)
        }
        if *delay > 0 {
            *delay -= 1;
            return;
        }
        let Some(kind @ WorldEntityKind::Mob(species)) = WorldEntityKind::from_key(id) else {
            return;
        };
        for _ in 0..4 {
            let near = self
                .extended_entities()
                .filter(|e| {
                    e.pose.kind == kind
                        && (e.pose.position - origin)
                            .abs()
                            .cmple(DVec3::new(8.5, 4.5, 8.5))
                            .all()
                })
                .count();
            *delay = next_delay(&mut self.drop_rng);
            if near >= 6 {
                break;
            }
            let r = &mut self.drop_rng;
            let pos = DVec3::new(
                p.x as f64 + (r.next_double() - r.next_double()) * 4.,
                (p.y + r.next_int_bounded(3) - 1) as f64,
                p.z as f64 + (r.next_double() - r.next_double()) * 4.,
            );
            let tile = BlockPos {
                x: pos.x.floor() as i32,
                y: pos.y.floor() as i32,
                z: pos.z.floor() as i32,
            };
            if !self.world.contains(tile) || self.world.blocks.is_collidable(self.world.block(tile))
            {
                continue;
            }
            if matches!(
                species,
                MobSpecies::Pig | MobSpecies::Cow | MobSpecies::Chicken | MobSpecies::Sheep
            ) && self.world.block(tile.offset(Direction::Down)) != GRASS
            {
                continue;
            }
            self.entities.spawn_extended(kind, pos, DVec3::ZERO);
        }
    }
}
pub(super) type ParticleQueue = VecDeque<ParticleEvent>;
