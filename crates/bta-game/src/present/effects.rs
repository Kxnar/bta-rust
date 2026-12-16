//! Per-session client effects that feed [`bta_render::FrameEffects`].
//!
//! [`ClientEffects`] mirrors the client-only state BTA keeps outside the simulation:
//! `HudIngame.prevVignetteBrightness`, the F5 perspective, `EffectRenderer` particles
//! and `WorldClient.randomDisplayUpdates`, lightning bolts, the hurt flash
//! (`hurtTime`/`attackedAtYaw`), `timeInPortal`, fire ticks and the limb-swing /
//! body-yaw animation of the local player model. It is ticked with the 20 Hz
//! simulation and sampled every frame with the partial tick.

use super::{camera::CameraMode, particles::ParticleSystem};
use bta_audio::SoundCategory;
use bta_core::registry::RegistryBundle;
use bta_render::{
    ArmorMaterial, Dimension, FrameEffects, LightningBolt, PlayerModel, ScreenEffects, WeatherState,
};
use bta_world::{BlockPos, Direction, Sim, SimEvent, Weather, ids, inventory::block_item};
use glam::DVec3;

/// Ticks BTA's `hurtTime` runs after damage (`maxHurtTime`).
pub(crate) const MAX_HURT_TIME: u8 = 10;
/// `WorldClient.randomDisplayUpdates`: random blocks sampled per tick in a 16-block box.
const DISPLAY_SAMPLES: usize = 1000;
const DISPLAY_RADIUS: i32 = 16;

/// A sound cue raised by a client effect (played by the app's audio engine).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SoundCue {
    pub(crate) key: &'static str,
    pub(crate) pos: Option<DVec3>,
    pub(crate) volume: f32,
    pub(crate) pitch: f32,
    pub(crate) category: Option<SoundCategory>,
}

impl SoundCue {
    fn at(key: &'static str, pos: DVec3, volume: f32, pitch: f32) -> Self {
        Self {
            key,
            pos: Some(pos),
            volume,
            pitch,
            category: None,
        }
    }
    fn ui(key: &'static str, volume: f32, pitch: f32) -> Self {
        Self {
            key,
            pos: None,
            volume,
            pitch,
            category: None,
        }
    }
}

fn water_entry_volume(velocity: DVec3) -> f32 {
    let [x, y, z] = velocity.to_array();
    (((x * x * 0.2 + y * y + z * z * 0.2).sqrt() as f32) * 0.2).min(1.0)
}

fn lightning_sounds(strike: BlockPos, rng: &mut bta_core::rng::JavaRandom) -> [SoundCue; 2] {
    let pos = DVec3::new(
        f64::from(strike.x),
        f64::from(strike.y),
        f64::from(strike.z),
    );
    [
        SoundCue {
            category: Some(SoundCategory::Weather),
            ..SoundCue::at(
                "ambient.weather.thunder",
                pos,
                10000.0,
                0.8 + rng.next_float() * 0.2,
            )
        },
        SoundCue {
            category: Some(SoundCategory::Weather),
            ..SoundCue::at("random.explode", pos, 2.0, 0.5 + rng.next_float() * 0.2)
        },
    ]
}

/// How the current frame is presented.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FrameOptions {
    /// Player overlays drawn with the current world view.
    pub(crate) world_overlays: bool,
    /// `GameSettings.VIGNETTE`.
    pub(crate) vignette: bool,
    /// Drive water/lava/fire/portal animation from `sim.ticks` instead of world time.
    pub(crate) tick_animations: bool,
}

impl Default for FrameOptions {
    fn default() -> Self {
        Self {
            world_overlays: true,
            vignette: true,
            tick_animations: true,
        }
    }
}

/// Block ids resolved from the registry (with the BTA 8.0.1 numeric fallbacks).
#[derive(Clone, Debug)]
struct FxIds {
    torch: u16,
    redstone_torch: u16,
    furnaces_active: [u16; 3],
    fire: [u16; 3],
    portal: [u16; 2],
    fireflies: [(u16, u8); 4],
    pumpkin_items: [u16; 2],
    brazier_lit: u16,
    acid: [u16; 2],
}

#[derive(Clone, Copy, PartialEq)]
enum MachineParticles {
    Furnace,
    BlastFurnace,
    Trommel,
}

impl FxIds {
    fn new(reg: &RegistryBundle) -> Self {
        let id = |ns: &str, fallback: u16| {
            reg.blocks
                .iter()
                .find(|b| b.namespace_id == ns)
                .map_or(fallback, |b| b.id)
        };
        let b = |n: &str, f: u16| id(&format!("minecraft:block/{n}"), f);
        Self {
            torch: b("torch_coal", ids::TORCH_COAL),
            redstone_torch: b("torch_redstone_active", 461),
            furnaces_active: [
                b("furnace_stone_active", 661),
                b("furnace_blast_active", 663),
                b("trommel_active", 671),
            ],
            fire: [b("fire", 630), b("fire_cold", 633), b("fire_sulfuric", 634)],
            portal: [b("portal_nether", 830), b("portal_drift", 831)],
            fireflies: [
                (b("lantern_firefly_green", 870), 0),
                (b("lantern_firefly_blue", 871), 2),
                (b("lantern_firefly_orange", 872), 1),
                (b("lantern_firefly_red", 873), 3),
            ],
            pumpkin_items: [
                block_item(reg, b("pumpkin_carved_idle", 791)),
                block_item(reg, b("pumpkin_redstone", 793)),
            ],
            brazier_lit: b("brazier_active", 632),
            acid: [b("fluid_acid_flowing", 1062), b("fluid_acid_still", 1063)],
        }
    }
}

/// `World.getLightBrightness` ramp: `(1 - f) / (f * 3 + 1) * (1 - min) + min`.
pub(crate) fn brightness_ramp(level: u8, min: f32) -> f32 {
    let f = 1.0 - f32::from(level.min(15)) / 15.0;
    (1.0 - f) / (f * 3.0 + 1.0) * (1.0 - min) + min
}

/// `Entity.getBrightness` for the local player: light at 66% of the body height.
pub(crate) fn player_brightness(sim: &Sim, partial: f32) -> f32 {
    let p = sim.player.position;
    let pos = BlockPos::from_coords([p.x, p.y + 1.8 * 0.66, p.z]);
    let kind = sim.world.generator.world_type;
    let light = sim.world.packed_light(pos);
    let sky = if kind.has_sky() { light >> 4 } else { 0 };
    let level = sky
        .saturating_sub(sim.sky_darkness(partial))
        .max(light & 15);
    brightness_ramp(level, if kind.is_nether() { 0.15 } else { 0.05 })
}

/// Which dimension tag drives sky and fog.
pub(crate) fn dimension_of(sim: &Sim) -> Dimension {
    if sim.dimension == 1 || sim.world.generator.world_type.is_nether() {
        Dimension::Nether
    } else {
        Dimension::Overworld
    }
}

/// Armor model material from an armor item's namespace id.
pub(crate) fn armor_material(reg: &RegistryBundle, item: u16) -> Option<ArmorMaterial> {
    // Both Java renderers dispatch these items before the generic armor material.
    match item {
        16508 => return Some(ArmorMaterial::Quiver),
        16501 => return Some(ArmorMaterial::GoldenQuiver),
        16527 => return Some(ArmorMaterial::IceSkates),
        _ => {}
    }
    let ns = &reg.items.iter().find(|i| i.id == item)?.namespace_id;
    if !ns.contains("armor_") {
        return None;
    }
    Some(if ns.contains("leather") {
        ArmorMaterial::Leather
    } else if ns.contains("chain") {
        ArmorMaterial::Chain
    } else if ns.contains("gold") {
        ArmorMaterial::Gold
    } else if ns.contains("diamond") {
        ArmorMaterial::Diamond
    } else if ns.contains("steel") {
        ArmorMaterial::Steel
    } else {
        ArmorMaterial::Iron
    })
}

/// Precipitation state at the player for the renderer.
pub(crate) fn weather_state(sim: &Sim) -> WeatherState {
    let w = sim.weather();
    let eye = BlockPos::from_coords(sim.player.eye().to_array());
    let biome = sim
        .world
        .biome_at(eye)
        .unwrap_or("minecraft:overworld.plains");
    let local = w.current.precipitation(biome);
    let strength = w.strength().clamp(0.0, 1.0);
    WeatherState {
        precipitation: if local.is_some() { strength } else { 0.0 },
        rain_curtain_strength: Some(if local.is_some() {
            (w.intensity - 0.1).max(0.0) * w.power
        } else {
            0.0
        }),
        celestial_obscuration: Some(if w.current == Weather::Clear {
            0.0
        } else {
            strength
        }),
        snow: matches!(local, Some(Weather::Snow | Weather::WinterSnow)),
        blood_rain: w.current == Weather::BloodRain,
        fog_distance_multiplier: w.current.fog_distance_multiplier(),
    }
}

/// Client-side effect state for one play session.
pub(crate) struct ClientEffects {
    pub(crate) slime_particles: bool,
    pub(crate) particle_distance: f64,
    /// `HurtSound.hurtSound` / `deathSound` (`GameSettings.PLAYER_HURT_SOUND`).
    pub(crate) player_sounds: (&'static str, &'static str),
    /// `PlayerLocal.isSprinting()` for the tick being presented.
    pub(crate) sprinting: bool,
    /// `GameSettings.FOV_MODIFICATION`.
    pub(crate) fov_modification: bool,
    /// `GameSettings.SCREEN_MOTION_EFFECTS`.
    pub(crate) screen_motion: bool,
    /// `WorldRenderer.fovMod` / `fovModOld` (`updateSpeedFov`).
    fov_mod: f32,
    prev_fov_mod: f32,
    pub(crate) camera: CameraMode,
    pub(crate) particles: ParticleSystem,
    ids: FxIds,
    /// `HudIngame.prevVignetteBrightness` (starts at 1).
    vignette: f32,
    bolts: Vec<LightningBolt>,
    hurt_time: u8,
    hurt_yaw: f32,
    last_health: i32,
    portal: f32,
    prev_portal: f32,
    limb_swing: f32,
    prev_limb_swing: f32,
    limb_amount: f32,
    prev_limb_amount: f32,
    body_yaw: f32,
    prev_body_yaw: f32,
    pos: DVec3,
    prev_pos: DVec3,
    in_water: Option<bool>,
    cues: Vec<SoundCue>,
    /// Separate stream for ambient sound rolls so audio never perturbs particles.
    sound_rng: bta_core::rng::JavaRandom,
    /// `EntityRenderer.rainSoundCounter`.
    rain_sound_counter: i32,
    /// Blocks whose break debris already came from `Sim::drain_particles` this tick.
    sim_breaks: Vec<BlockPos>,
    pub(crate) particle_assets: Option<std::sync::Arc<bta_assets::PreparedAssets>>,
    pub(crate) biome_water: bool,
    /// The block mined last tick: position, id, metadata and struck face.
    dig: Option<(BlockPos, u16, u8, Direction)>,
    /// `PlayerController.soundDelay`.
    dig_sound_delay: u8,
    /// The block whose mining tap sounds this tick.
    dig_sound: Option<(BlockPos, u16)>,
}

impl ClientEffects {
    pub(crate) fn hurt_active(&self) -> bool {
        self.hurt_time > 0
    }

    pub(crate) fn new(sim: &Sim) -> Self {
        let pos = sim.player.position;
        let seed = sim.world.generator.seed ^ 0x2545_f491;
        Self {
            slime_particles: true,
            particle_distance: 128.,
            player_sounds: ("mob.player.masculine.hurt", "mob.player.masculine.death"),
            sprinting: false,
            fov_modification: true,
            screen_motion: true,
            fov_mod: 1.0,
            prev_fov_mod: 1.0,
            camera: CameraMode::FirstPerson,
            particles: ParticleSystem::new(seed),
            ids: FxIds::new(&sim.registry),
            vignette: 1.0,
            bolts: vec![],
            hurt_time: 0,
            hurt_yaw: 0.0,
            last_health: sim.player.health,
            portal: 0.0,
            prev_portal: 0.0,
            limb_swing: 0.0,
            prev_limb_swing: 0.0,
            limb_amount: 0.0,
            prev_limb_amount: 0.0,
            body_yaw: sim.player.yaw,
            prev_body_yaw: sim.player.yaw,
            pos,
            prev_pos: pos,
            in_water: None,
            cues: vec![],
            sound_rng: bta_core::rng::JavaRandom::new(seed ^ 0x5eed),
            rain_sound_counter: 0,
            sim_breaks: vec![],
            particle_assets: None,
            biome_water: true,
            dig: None,
            dig_sound_delay: 0,
            dig_sound: None,
        }
    }

    /// `PlayerController.continueDestroyBlock` presentation for each tick spent
    /// mining, including the tick that breaks the block: one `crack` fragment on
    /// the struck face and a dig tap every fourth tick (`playDigSound`). Instant
    /// breaks never crack, and stopping or finishing resets the tap delay.
    fn mining_effects(&mut self, sim: &Sim, events: &[SimEvent]) {
        let prev = self.dig.take();
        self.dig = sim.mining.map(|m| {
            let face = sim
                .target()
                .filter(|h| h.pos == m.pos)
                .map(|h| h.face)
                .or(prev.filter(|d| d.0 == m.pos).map(|d| d.3))
                .unwrap_or(Direction::Up);
            (m.pos, m.block, sim.world.meta(m.pos), face)
        });
        let broke = |pos| {
            events
                .iter()
                .any(|e| matches!(*e, SimEvent::BlockBroken { pos: p, .. } if p == pos))
        };
        let worked = self.dig.or(prev.filter(|d| broke(d.0)));
        self.dig_sound = None;
        let Some((pos, block, meta, face)) = worked else {
            self.dig_sound_delay = 0;
            return;
        };
        let bounds = bta_world::physics::bounds_at(&sim.world, pos, block, meta);
        let tints = self.block_particle_tints(sim, pos, block, meta);
        self.particles
            .block_hit(bounds, block, meta, face, tints[face as usize]);
        if self.dig_sound_delay == 0 {
            self.dig_sound = Some((pos, block));
            self.dig_sound_delay = 3;
        } else {
            self.dig_sound_delay -= 1;
        }
        if self.dig.is_none() {
            self.dig_sound_delay = 0;
        }
    }

    /// The block whose mining tap (`EnumBlockSoundEffectType.DIG`) plays this tick.
    pub(crate) fn dig_sound(&self) -> Option<(BlockPos, u16)> {
        self.dig_sound
    }

    /// Take this tick's authoritative world particle events (`Sim::drain_particles`:
    /// block breaks, spawner flames and smoke, explosions, portal swirls, taming
    /// hearts, critical hits, note-block notes) into the client particle system.
    /// Call once per simulation tick, before [`Self::tick`].
    pub(crate) fn absorb_world(&mut self, sim: &mut Sim) {
        for item in sim.entities.drain_collected() {
            self.particles.pickup(item);
        }
        for e in sim.drain_particles() {
            match e.kind {
                bta_world::sim::ParticleKind::Rubyglass { .. }
                    if e.position.distance_squared(sim.player.eye())
                        > (self.particle_distance * 100.).powi(2) =>
                {
                    continue;
                }
                // Water entry: `tick` plays the splash sound and spawns the full
                // `handleWaterMovement` bubble/splash burst itself.
                bta_world::sim::ParticleKind::Splash => continue,
                bta_world::sim::ParticleKind::WaterEntry { impact, .. } => {
                    let pitch =
                        1.0 + (self.sound_rng.next_float() - self.sound_rng.next_float()) * 0.4;
                    self.cues.push(SoundCue::at(
                        "random.splash",
                        e.position,
                        impact.min(1.0),
                        pitch,
                    ));
                }
                bta_world::sim::ParticleKind::BlockBreak { block, meta } => {
                    let pos = BlockPos::from_coords(e.position.to_array());
                    self.sim_breaks.push(pos);
                    let tints = self.block_particle_tints(sim, pos, block, meta);
                    self.particles.block_destroyed(pos, block, meta, tints);
                    continue;
                }
                _ => {}
            }
            self.particles.world_event(&e);
        }
    }

    pub(super) fn block_particle_tints(
        &self,
        sim: &Sim,
        pos: BlockPos,
        block: u16,
        meta: u8,
    ) -> [u32; 6] {
        self.particle_assets
            .as_ref()
            .map_or([0xffffff; 6], |assets| {
                bta_render::mesher::particle_block_color(
                    assets,
                    &sim.world,
                    sim.seasons,
                    pos,
                    block,
                    meta,
                    self.biome_water,
                )
            })
    }

    /// Sound cues raised since the last call.
    pub(crate) fn take_cues(&mut self) -> Vec<SoundCue> {
        std::mem::take(&mut self.cues)
    }

    /// PlayerLocal can start and finish charging in the same tick.
    fn portal_sounds(&mut self, start: bool, travel: bool) {
        for (play, key) in [(start, "portal.trigger"), (travel, "portal.travel")] {
            if play {
                let pitch = self.particles.rng().next_float() * 0.4 + 0.8;
                self.cues.push(SoundCue::ui(key, 1.0, pitch));
            }
        }
    }

    /// `HudIngame.renderVignette`: converge 1% per rendered frame toward `1 - brightness`.
    pub(crate) fn step_vignette(&mut self, brightness: f32) {
        let target = (1.0 - brightness).clamp(0.0, 1.0);
        self.vignette += (target - self.vignette) * 0.01;
    }

    /// Jump to the converged vignette `clamp(1 - brightness, 0, 1)` (what a capture
    /// after a long settle shows; the Java oracle renders the steady state too).
    pub(crate) fn settle_vignette_steady(&mut self, sim: &Sim) {
        self.vignette = (1.0 - player_brightness(sim, 0.0)).clamp(0.0, 1.0);
    }

    /// Reset per-dimension state after a portal trip or respawn.
    pub(crate) fn reset_world_state(&mut self) {
        self.particles.clear();
        self.bolts.clear();
    }

    /// Advance one 20 Hz game tick after `sim.step` produced `events`.
    pub(crate) fn tick(&mut self, sim: &Sim, events: &[SimEvent]) {
        let p = &sim.player;
        self.prev_pos = if events.contains(&SimEvent::CartEjected) {
            p.position
        } else {
            self.pos
        };
        self.pos = p.position;
        self.prev_limb_swing = self.limb_swing;
        self.prev_limb_amount = self.limb_amount;
        self.prev_body_yaw = self.body_yaw;
        self.hurt_time = self.hurt_time.saturating_sub(1);
        // WorldRenderer.updateSpeedFov: `PlayerLocal.getFovModifier()` is
        // `(speed / baseSpeed + 1) / 2` (sprinting adds 0.3 base speed), times 0.8
        // while carrying an object; 1 with FOV modification off.
        let target = if self.fov_modification {
            let speed = if self.sprinting { 1.3 } else { 1.0 };
            let carry = if p.held_object.is_some() { 0.8 } else { 1.0 };
            (speed + 1.0) / 2.0 * carry
        } else {
            1.0
        };
        self.prev_fov_mod = self.fov_mod;
        self.fov_mod += (target - self.fov_mod) * 0.5;

        // Limb swing (EntityLiving.onUpdate) and body yaw (renderYawOffset).
        let d = self.pos - self.prev_pos;
        let dist = (d.x * d.x + d.z * d.z).sqrt() as f32;
        let target = (dist * 4.0).min(1.0);
        self.limb_amount += (target - self.limb_amount) * 0.4;
        self.limb_swing += self.limb_amount;
        let head = p.yaw;
        let mut body = self.body_yaw;
        if dist > 0.05 {
            let walk = (d.z.atan2(d.x) as f32).to_degrees() - 90.0;
            body += wrap_degrees(walk - body) * 0.3;
        }
        let diff = wrap_degrees(head - body).clamp(-75.0, 75.0);
        self.body_yaw = head - diff;

        // Damage flash and third-person healing particles.
        let eye = p.eye();
        if p.health < self.last_health && !p.dead {
            self.hurt_time = MAX_HURT_TIME;
            self.hurt_yaw = 0.0;
        } else if p.health > self.last_health && self.camera.is_third_person() {
            self.particles.heart(eye + DVec3::new(0.0, 0.6, 0.0));
        }
        self.last_health = p.health;

        // Block debris and mining fragments.
        for e in events {
            if let SimEvent::BlockBroken { pos, id } = *e
                && !self.sim_breaks.contains(&pos)
            {
                let tints = self.block_particle_tints(sim, pos, id, 0);
                self.particles.block_destroyed(pos, id, 0, tints);
            }
        }
        self.sim_breaks.clear();
        self.mining_effects(sim, events);

        // Portals and water entry.
        let feet = BlockPos::from_coords(p.position.to_array());
        let eye_id = sim.world.block(BlockPos::from_coords(eye.to_array()));
        let water = |id| matches!(id, ids::FLUID_WATER_FLOWING | ids::FLUID_WATER_STILL);
        // `timeInPortal` lives in the simulation (PORTAL-01); the trigger sound
        // plays when a charge starts from zero.
        self.portal = sim.time_in_portal;
        self.prev_portal = sim.prev_time_in_portal;
        self.portal_sounds(
            sim.portal_charging() && self.prev_portal == 0.0,
            sim.portal_travel_requested(),
        );
        // `BlockLogicPortal.animationTick` is the only source of `portal.portal`
        // (see `random_display_ticks`); standing in a portal makes no sound of its own.
        let now_in_water = p.touches_water(&sim.world);
        if self.in_water.replace(now_in_water) == Some(false) && now_in_water && !p.dead {
            let volume = water_entry_volume(p.velocity);
            let pitch = 1.0 + (self.sound_rng.next_float() - self.sound_rng.next_float()) * 0.4;
            self.cues
                .push(SoundCue::at("random.splash", p.position, volume, pitch));
            let surface = feet.y as f64 + 1.0;
            for _ in 0..13 {
                let rng = self.particles.rng();
                let (ox, oz) = (rng.next_double() * 1.2 - 0.6, rng.next_double() * 1.2 - 0.6);
                let base = DVec3::new(p.position.x + ox, surface, p.position.z + oz);
                self.particles.bubble(base - DVec3::Y * 0.2);
                self.particles.splash(base);
            }
        }
        if water(eye_id) && sim.ticks.is_multiple_of(20) {
            self.particles.bubble(eye + DVec3::new(0.0, -0.2, 0.0));
        }

        // Lightning bolts and thunder.
        self.bolts.clear();
        self.bolts
            .extend(sim.lightning_bolts().map(|bolt| LightningBolt {
                pos: DVec3::new(
                    f64::from(bolt.at.x) + 0.5,
                    f64::from(bolt.at.y),
                    f64::from(bolt.at.z) + 0.5,
                ),
                seed: bolt.seed,
            }));
        for &strike in sim.lightning_strikes() {
            self.cues
                .extend(lightning_sounds(strike, &mut self.sound_rng));
        }
        self.rain_splashes(sim);
        self.snowfall(sim);
        self.vent_plumes(sim);
        self.random_display_ticks(sim);
        self.particles.time = sim.seasons.time;
        self.particles.tick(&sim.world);
    }

    /// Snowfall: BTA draws snow as falling flake particles around the camera rather
    /// than curtains, `40 * snow^2` per tick in a 10-block box above the ground.
    fn snowfall(&mut self, sim: &Sim) {
        let ws = weather_state(sim);
        if ws.precipitation <= 0.0 {
            return;
        }
        let eye = sim.player.eye();
        let count = (40.0 * ws.precipitation * ws.precipitation) as usize;
        for _ in 0..count {
            let rng = self.particles.rng();
            let x = eye.x + rng.next_double() * 20.0 - 10.0;
            let z = eye.z + rng.next_double() * 20.0 - 10.0;
            let y = eye.y + rng.next_double() * 12.0 - 2.0;
            let column = BlockPos {
                x: x.floor() as i32,
                y: 0,
                z: z.floor() as i32,
            };
            let Some(top) = sim.world.height(column.x, column.z) else {
                continue;
            };
            if y < f64::from(top) {
                continue;
            }
            let snowy = ws.snow
                || matches!(
                    sim.precipitation_at(BlockPos { y: top, ..column }),
                    Some(Weather::Snow | Weather::WinterSnow)
                );
            if snowy {
                self.particles.snowflake(DVec3::new(x, y, z));
            }
        }
    }

    /// `WorldRenderer.addRainParticles`: `100 * rain^2` splashes within 10 blocks.
    fn rain_splashes(&mut self, sim: &Sim) {
        let ws = weather_state(sim);
        let level = self.particles.rain_splash_level(ws.precipitation);
        if level <= 0.0 || ws.snow {
            return;
        }
        let count = (100.0 * level * level) as usize;
        let eye = sim.player.eye();
        let mut sound_at: Option<DVec3> = None;
        let mut hits = 0u32;
        let (cx, cy, cz) = (
            eye.x.floor() as i32,
            eye.y.floor() as i32,
            eye.z.floor() as i32,
        );
        for _ in 0..count {
            let rng = self.particles.rng();
            let x = cx + rng.next_int_bounded(21) - 10;
            let z = cz + rng.next_int_bounded(21) - 10;
            let (fx, fz) = (rng.next_double(), rng.next_double());
            let Some(top) = sim.world.height(x, z) else {
                continue;
            };
            if (top - cy).abs() > 10 {
                continue;
            }
            let pos = BlockPos { x, y: top, z };
            if !matches!(
                sim.precipitation_at(pos),
                Some(Weather::Rain | Weather::BloodRain)
            ) {
                continue;
            }
            let below = sim.world.block(BlockPos { y: top - 1, ..pos });
            let p = DVec3::new(x as f64 + fx, top as f64 + 0.1, z as f64 + fz);
            if matches!(below, ids::FLUID_LAVA_FLOWING | ids::FLUID_LAVA_STILL) {
                self.particles.smoke(p, 1.0);
            } else {
                self.particles.rain_splash(p);
            }
            // Reservoir-pick one splash position for the rain sound.
            hits += 1;
            if self.sound_rng.next_int_bounded(hits as i32) == 0 {
                sound_at = Some(p);
            }
        }
        // `rand.nextInt(3) < rainSoundCounter++`: the rain "loop" is a stream of short
        // `ambient.weather.rain` sounds, quieter and lower when the rain is above you.
        if let Some(p) = sound_at
            && self.sound_rng.next_int_bounded(3) < self.rain_sound_counter
        {
            self.rain_sound_counter = 0;
            let above = p.y > eye.y + 1.0
                && sim
                    .world
                    .height(p.x.floor() as i32, p.z.floor() as i32)
                    .is_some_and(|h| f64::from(h) > eye.y.floor());
            let (volume, pitch) = if above { (0.1, 0.5) } else { (0.2, 1.0) };
            self.cues.push(SoundCue::at(
                "ambient.weather.rain",
                p,
                volume * ws.precipitation.max(0.3),
                pitch,
            ));
        } else {
            self.rain_sound_counter += 1;
        }
    }

    /// TileEntityThermalVent.animationTick performs a second, distance-throttled pass.
    fn vent_plumes(&mut self, sim: &Sim) {
        let range = self.particle_distance * 0.75;
        for pos in sim.world.thermal_vents() {
            let base = DVec3::new(f64::from(pos.x), f64::from(pos.y), f64::from(pos.z));
            let d = base.distance_squared(sim.player.position);
            if d > range * range {
                continue;
            }
            let throttle = if d > 4096. {
                64
            } else if d > 1024. {
                16
            } else {
                4
            };
            if self.particles.rng().next_int_bounded(throttle) == 0
                && let Some(charged) = sim.world.vent_smoke(pos)
            {
                self.particles
                    .vent_plume(base + DVec3::new(0.5, 1.125, 0.5), charged);
            }
        }
    }

    /// Sample nearby blocks for their client-side animation ticks.
    fn random_display_ticks(&mut self, sim: &Sim) {
        let feet = BlockPos::from_coords(sim.player.position.to_array());
        let ids = self.ids.clone();
        for _ in 0..DISPLAY_SAMPLES {
            let rng = self.particles.rng();
            let pos = BlockPos {
                x: feet.x + rng.next_int_bounded(DISPLAY_RADIUS)
                    - rng.next_int_bounded(DISPLAY_RADIUS),
                y: feet.y + rng.next_int_bounded(DISPLAY_RADIUS)
                    - rng.next_int_bounded(DISPLAY_RADIUS),
                z: feet.z + rng.next_int_bounded(DISPLAY_RADIUS)
                    - rng.next_int_bounded(DISPLAY_RADIUS),
            };
            let id = sim.world.block(pos);
            if id == 0 {
                continue;
            }
            let c = DVec3::new(pos.x as f64 + 0.5, pos.y as f64, pos.z as f64 + 0.5);
            if matches!(id, 600 | 601) {
                if let Some(face) = bta_world::entities::siphon_face(&sim.world, pos) {
                    self.particles.siphon(&sim.world, pos, face);
                }
                continue;
            }
            if matches!(id, 231 | 233 | 290 | 294..=297) {
                self.surface_particles(sim, pos, id);
                continue;
            }
            if id == 1065 {
                self.particles.ember(&sim.world, pos);
                continue;
            }
            if id == ids::THERMAL_VENT {
                if let Some(charged) = sim.world.vent_smoke(pos) {
                    self.particles.vent_plume(c + DVec3::Y * 1.125, charged);
                }
                continue;
            }
            // BlockLogicStone.animationTick on the seven registered stone types.
            if matches!(id, 1..=4 | 7 | 803 | 1032)
                && pos.y <= 32
                && sim.world.block(pos.offset(bta_world::Direction::Down)) == 0
                && slime_chunk(sim.world.generator.seed, pos.x >> 4, pos.z >> 4)
                && self.particles.rng().next_int_bounded(50) == 0
                && self.slime_particles
            {
                self.particles.slime_chunk(DVec3::new(
                    f64::from(pos.x),
                    f64::from(pos.y),
                    f64::from(pos.z),
                ));
            }
            if bta_world::redstone::GLOWING_REDSTONE_ORE.contains(&id) {
                for point in
                    bta_world::redstone::ore_dust_positions(&sim.world, pos, self.particles.rng())
                {
                    self.particles.redstone_dust(point);
                }
            } else if id == ids.torch || id == ids.redstone_torch {
                // BlockTorch: wall torches lean 0.27 away from the wall, 0.22 higher.
                let meta = sim.world.meta(pos) & 7;
                let (dx, dz, dy) = match meta {
                    1 => (-0.27, 0.0, 0.22),
                    2 => (0.27, 0.0, 0.22),
                    3 => (0.0, -0.27, 0.22),
                    4 => (0.0, 0.27, 0.22),
                    _ => (0.0, 0.0, 0.0),
                };
                let p = c + DVec3::new(dx, 0.7 + dy, dz);
                if id == ids.torch {
                    self.particles.smoke(p, 1.0);
                    self.particles.flame(p);
                }
            } else if let Some(i) = ids.furnaces_active.iter().position(|&active| active == id) {
                use MachineParticles::*;
                self.machine_particles(
                    pos,
                    sim.world.meta(pos),
                    [Furnace, BlastFurnace, Trommel][i],
                );
            } else if ids.fire.contains(&id) {
                self.fire_crackle(c);
                let rng = self.particles.rng();
                let p = DVec3::new(
                    pos.x as f64 + rng.next_double(),
                    pos.y as f64 + rng.next_double() * 0.5 + 0.5,
                    pos.z as f64 + rng.next_double(),
                );
                self.particles.smoke(p, 2.5);
            } else if matches!(id, ids::FLUID_LAVA_STILL | ids::FLUID_LAVA_FLOWING) {
                let above = sim.world.block(BlockPos {
                    y: pos.y + 1,
                    ..pos
                });
                if above == 0 && self.particles.rng().next_int_bounded(100) == 0 {
                    let rng = self.particles.rng();
                    let p = DVec3::new(
                        pos.x as f64 + rng.next_double(),
                        pos.y as f64 + 1.0,
                        pos.z as f64 + rng.next_double(),
                    );
                    // `FluidLava.animationTick` spawns the spark silently (AUDIO-41).
                    self.particles.lava_spark(p);
                }
                self.fluid_particles(sim, pos, id);
            } else if id == ids.brazier_lit {
                // `BlockLogicBrazier.animationTick` (AUDIO-39): the fire crackle, then
                // three large smoke puffs.
                self.fire_crackle(c);
                for _ in 0..3 {
                    let rng = self.particles.rng();
                    let p = DVec3::new(
                        f64::from(pos.x as f32 + rng.next_float()),
                        f64::from(pos.y as f32 + rng.next_float() * 0.5 + 0.5),
                        f64::from(pos.z as f32 + rng.next_float()),
                    );
                    self.particles.smoke(p, 2.5);
                }
            } else if matches!(id, ids::FLUID_WATER_FLOWING | ids::FLUID_WATER_STILL) {
                // `FluidWater.animationTick` (AUDIO-28): levels 1 to 7 murmur.
                let level = sim.world.meta(pos) & 15;
                let rng = self.particles.rng();
                if level > 0 && level < 8 && rng.next_int_bounded(64) == 0 {
                    let volume = rng.next_float() * 0.25 + 0.75;
                    let pitch = rng.next_float() * 1.0 + 0.5;
                    self.cues.push(SoundCue::at(
                        "liquid.water",
                        c + DVec3::Y * 0.5,
                        volume,
                        pitch,
                    ));
                }
                self.fluid_particles(sim, pos, id);
            } else if ids.acid.contains(&id) {
                // `FluidAcid.animationTick` (AUDIO-38): two independent one-in-64 rolls.
                let at = c + DVec3::Y * 0.5;
                let rng = self.particles.rng();
                if rng.next_int_bounded(64) == 0 {
                    let (volume, pitch) = (rng.next_float() * 0.125, rng.next_float() + 0.5);
                    self.cues
                        .push(SoundCue::at("random.fizz", at, volume, pitch));
                }
                let rng = self.particles.rng();
                if rng.next_int_bounded(64) == 0 {
                    let (volume, pitch) = (rng.next_float() * 0.25 + 0.25, rng.next_float() - 1.0);
                    self.cues
                        .push(SoundCue::at("tile.acidbubble", at, volume, pitch));
                }
                self.fluid_particles(sim, pos, id);
            } else if ids.portal.contains(&id) {
                // `BlockLogicPortal.animationTick` (AUDIO-40): only the source cell
                // (meta bit 2) hums, one time in twenty, from the cell centre.
                let meta = sim.world.meta(pos);
                if meta & 2 != 0 {
                    let rng = self.particles.rng();
                    if rng.next_int_bounded(20) == 0 {
                        let pitch = rng.next_float() * 0.4 + 0.8;
                        self.cues.push(SoundCue::at(
                            "portal.portal",
                            c + DVec3::Y * 0.5,
                            0.5,
                            pitch,
                        ));
                    }
                }
                for _ in 0..4 {
                    self.particles.portal(c + DVec3::Y * 0.5, meta);
                }
            } else if let Some(&(_, color)) = ids.fireflies.iter().find(|(f, _)| *f == id)
                && self.particles.rng().next_int_bounded(3) == 0
            {
                let rng = self.particles.rng();
                let p = c + DVec3::new(
                    f64::from(rng.next_float()) - 0.5,
                    f64::from(rng.next_float()),
                    f64::from(rng.next_float()) - 0.5,
                );
                self.particles.firefly(p, color);
            }
        }
    }

    /// The one-in-24 `fire.fire` roll shared by `BlockLogicFire` and a lit
    /// `BlockLogicBrazier` (AUDIO-13, AUDIO-39): gain `1 + rand`, pitch
    /// `rand * 0.7 + 0.3`, from the block's centre.
    fn fire_crackle(&mut self, c: DVec3) {
        let rng = self.particles.rng();
        if rng.next_int_bounded(24) == 0 {
            let volume = 1.0 + rng.next_float();
            let pitch = rng.next_float() * 0.7 + 0.3;
            self.cues
                .push(SoundCue::at("fire.fire", c + DVec3::Y * 0.5, volume, pitch));
        }
    }

    fn machine_particles(&mut self, pos: BlockPos, meta: u8, kind: MachineParticles) {
        let rng = self.particles.rng();
        let base = DVec3::new(f64::from(pos.x), f64::from(pos.y), f64::from(pos.z));
        if kind == MachineParticles::Trommel {
            let offset = DVec3::new(
                f64::from(rng.next_float()),
                1.0 + f64::from(rng.next_float()) * 0.5,
                f64::from(rng.next_float()),
            );
            self.particles.smoke(base + offset, 1.0);
            return;
        }
        let y = f64::from(rng.next_float() * 6.0 / 16.0);
        let along = f64::from(rng.next_float() * 0.6 - 0.3);
        let blast = kind == MachineParticles::BlastFurnace;
        let outward = if blast { 0.52 } else { f64::from(0.52_f32) };
        let offset = match meta & 7 {
            2 => DVec3::new(along, y, -outward),
            3 => DVec3::new(along, y, outward),
            4 => DVec3::new(-outward, y, along),
            5 => DVec3::new(outward, y, along),
            _ => return,
        };
        let p = base + DVec3::new(0.5, 0., 0.5) + offset;
        self.particles.smoke(p, 1.0);
        if blast {
            self.particles.smoke(p, 2.5);
        } else {
            self.particles.flame(p);
        }
    }

    /// The local player's model at `partial` (third person and the inventory preview).
    pub(crate) fn player_model(&self, sim: &Sim, partial: f32) -> PlayerModel {
        let t = partial.clamp(0.0, 1.0);
        let p = &sim.player;
        let swing = (p.swing_progress - p.prev_swing_progress).rem_euclid(1.0);
        // MODEL-03: `Player.sleepInBedAt` puts the sleeper beside the pillow.
        let bed = p.sleep_pos.filter(|_| p.sleeping).map(|head| {
            let dir = sim.world.meta(head) & 3;
            let (x, z) = [(0.5, 0.9), (0.1, 0.5), (0.5, 0.1), (0.9, 0.5)][usize::from(dir)];
            let corner = DVec3::new(f64::from(head.x), f64::from(head.y), f64::from(head.z));
            (dir, corner + DVec3::new(x, 0.9375, z))
        });
        PlayerModel {
            position: bed.map_or_else(
                || self.prev_pos.lerp(self.pos, f64::from(t)),
                |(_, position)| position,
            ),
            body_yaw: self.prev_body_yaw + wrap_degrees(self.body_yaw - self.prev_body_yaw) * t,
            head_yaw: p.yaw,
            head_pitch: p.pitch,
            limb_swing: self.prev_limb_swing + (self.limb_swing - self.prev_limb_swing) * t,
            limb_swing_amount: (self.prev_limb_amount
                + (self.limb_amount - self.prev_limb_amount) * t)
                .min(1.0),
            swing_progress: (p.prev_swing_progress + t * swing).fract(),
            age_ticks: sim.ticks as f32 + t,
            sneaking: p.crouched,
            mounted: sim.is_riding(),
            carrying: p.held_object.is_some(),
            holding_item: sim.inventory.held().is_some(),
            sleeping: bed.map(|(dir, _)| dir),
            hurt_ticks: self.hurt_time,
            armor: p
                .armor
                .map(|stack| stack.and_then(|s| armor_material(&sim.registry, s.id))),
        }
    }

    /// `WorldRenderer.getFOVModifier(pt, true)` before zoom: the speed FOV factor,
    /// and 10 degrees narrower with the eye in water (both `FOV_MODIFICATION`).
    pub(crate) fn modified_fov(&self, fov: f32, underwater: bool, partial: f32) -> f32 {
        let t = partial.clamp(0.0, 1.0);
        let fov = fov * (self.prev_fov_mod + (self.fov_mod - self.prev_fov_mod) * t);
        if self.fov_modification && underwater {
            fov - 10.0
        } else {
            fov
        }
    }

    /// Carved pumpkin (or redstone pumpkin) worn as a helmet.
    pub(crate) fn wearing_pumpkin(&self, sim: &Sim) -> bool {
        sim.player.armor[0].is_some_and(|s| self.ids.pumpkin_items.contains(&s.id))
    }

    pub(crate) fn pickup_target(&self, partial: f32) -> DVec3 {
        self.prev_pos.lerp(self.pos, f64::from(partial)) - DVec3::Y * 0.5
    }

    /// Sample lighting, weather, particles and player overlays for this frame.
    pub(crate) fn render_state(&self, sim: &Sim, partial: f32, opts: FrameOptions) -> FrameEffects {
        let t = partial.clamp(0.0, 1.0);
        let eye = sim.player.eye();
        let eye_id = sim.world.block(BlockPos::from_coords(eye.to_array()));
        let third = self.camera.is_third_person();
        let screen = ScreenEffects {
            hurt: if self.hurt_time > 0 {
                ((self.hurt_time as f32 - t) / MAX_HURT_TIME as f32).clamp(0.0, 1.0)
            } else {
                0.0
            },
            hurt_yaw: self.hurt_yaw,
            burning: sim.player.is_burning() && !third,
            sulfuric_fire: sim.player.uses_sulfuric_fire_overlay(),
            portal: self.prev_portal + (self.portal - self.prev_portal) * t,
            vignette: if opts.world_overlays && opts.vignette {
                self.vignette.clamp(0.0, 1.0)
            } else {
                0.0
            },
            in_lava: matches!(eye_id, ids::FLUID_LAVA_FLOWING | ids::FLUID_LAVA_STILL),
            in_wall: if third {
                None
            } else {
                let camera = self.prev_pos.lerp(self.pos, f64::from(t)) + eye - sim.player.position;
                sim.view_obstruction(camera)
            },
            pumpkin: !third && opts.world_overlays && self.wearing_pumpkin(sim),
            portal_warp: if self.screen_motion {
                self.prev_portal + (self.portal - self.prev_portal) * t
            } else {
                0.0
            },
            warp_ticks: sim.ticks as f32 + t,
        };
        let model = self.player_model(sim, partial);
        FrameEffects {
            held_map: sim.held_map(),
            contextual_fov: self.fov_modification,
            camera_death_time: sim.player.death_ticks().map(|ticks| f32::from(ticks) + t),
            dimension: dimension_of(sim),
            breaking: sim.mining.map(|m| (m.pos, m.progress.clamp(0.0, 1.0))),
            weather: weather_state(sim),
            lightning: self.bolts.clone(),
            particles: self.particles.render(partial),
            screen,
            third_person_player: third.then(|| model.clone()).filter(|_| !sim.player.dead),
            preview_player: Some(model),
            animation_tick: opts.tick_animations.then_some(sim.ticks),
            entity_shadows: true,
            sky_darkness: Some(sim.sky_darkness(partial)),
            ..Default::default()
        }
    }
}

/// Chunk.getChunkRandom(987234911L), including Java's int-width coordinate squares.
fn slime_chunk(seed: i64, x: i32, z: i32) -> bool {
    let mix = seed
        .wrapping_add(i64::from(x.wrapping_mul(x)) * 4_987_142)
        .wrapping_add(i64::from(x) * 5_947_611)
        .wrapping_add(i64::from(z.wrapping_mul(z)) * 4_392_871)
        .wrapping_add(i64::from(z) * 389_711);
    bta_core::rng::JavaRandom::new(mix ^ 987_234_911).next_int_bounded(10) == 0
}

/// Entity.interpolateTurn shifts both rotation endpoints by the mouse delta,
/// so even at partial tick zero the head follows the live player look.
pub(crate) fn apply_player_look(frame: &mut FrameEffects, yaw: f32, pitch: f32) {
    if let Some(player) = &mut frame.third_person_player {
        player.head_yaw = yaw;
        player.head_pitch = pitch;
    }
}

pub(crate) fn wrap_degrees(a: f32) -> f32 {
    let a = a.rem_euclid(360.0);
    if a >= 180.0 { a - 360.0 } else { a }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effects_world_particles_vents_and_mining() {
        {
            let mut sim = sim();
            let mut fx = ClientEffects::new(&sim);
            let p = DVec3::new(3.5, 65.5, 3.5);
            let pos = BlockPos::from_coords(p.to_array());
            for (id, name) in [(271, "bubbleboiling"), (1063, "acidBoiling")] {
                sim.world.set_block(pos, id, 0);
                fx.particles.clear();
                fx.named_particle(&sim, name, p, DVec3::ZERO, 0);
                fx.particles.tick(&sim.world);
                assert!(fx.particles.render(1.)[0].pos.y > p.y);
                sim.world.set_block(pos, 0, 0);
                for _ in 0..3 {
                    fx.particles.tick(&sim.world);
                }
                assert_eq!(fx.particles.len(), 2);
                assert!(matches!(
                    fx.particles.render(0.)[0].kind,
                    bta_render::ParticleKind::Boiling { popping: true, .. }
                ));
            }
            fx.particles.clear();
            for face in 0..6 {
                fx.named_particle(&sim, "rubyglassLightning", p, DVec3::ZERO, face);
            }
            fx.named_particle(&sim, "footstep", p, DVec3::ZERO, 0);
            for _ in 0..2 {
                fx.particles.tick(&sim.world);
                assert_eq!(fx.particles.len(), 7);
            }
            fx.particles.tick(&sim.world);
            assert_eq!(fx.particles.len(), 1);
            for _ in 3..200 {
                fx.particles.tick(&sim.world);
            }
            assert_eq!(fx.particles.len(), 0);
            sim.world.set_block(pos, 600, 0);
            for x in 2..=4 {
                for z in 2..=4 {
                    sim.world.set_block(BlockPos { x, y: 66, z }, 271, 0);
                }
            }
            fx.particles.siphon(&sim.world, pos, Direction::Up);
            assert!((4..=5).contains(&fx.particles.len()));
            let before = fx.particles.render(1.)[0].pos;
            fx.particles.tick(&sim.world);
            assert!(fx.particles.render(1.)[0].pos.distance(p) < before.distance(p));
            fx.particles.clear();
            sim.world.set_block(pos, 0, 0);
            for name in ["dripWater", "dripAcid", "dripLava"] {
                fx.named_particle(&sim, name, p, DVec3::ZERO, 0);
            }
            fx.particles.tick(&sim.world);
            assert!(
                fx.particles
                    .render(1.)
                    .iter()
                    .all(|drop| drop.pos == p && drop.size > 0.)
            );
        }
        {
            use bta_render::ParticleKind::{Flame, LargeSmoke};

            let mut sim = sim();
            let pos = BlockPos { x: 3, y: 64, z: 5 };
            let above = pos.offset(bta_world::Direction::Up);
            for (cover, meta, height) in [(0, 0, 0.), (723, 0, 0.125), (723, 15, 1.)] {
                sim.world.set_block(above, cover, meta);
                // Java Random(42) rolls a flame burst, Random(0) only smoke.
                let mut particles = ParticleSystem::new(42);
                particles.ember(&sim.world, pos);
                let burst = particles.render(0.);
                assert_eq!(
                    burst.iter().map(|p| p.kind).collect::<Vec<_>>(),
                    [Flame, LargeSmoke, LargeSmoke, LargeSmoke]
                );
                let base = DVec3::new(3.727563680032868, 65.1 + height, 5.683223471759845);
                assert!(burst[0].pos.distance(base) < 1e-12);
                assert!(
                    burst[1..]
                        .iter()
                        .all(|p| p.pos.distance(base + DVec3::Y * 0.3) < 1e-12)
                );
                let mut particles = ParticleSystem::new(0);
                particles.ember(&sim.world, pos);
                let smoke = particles.render(0.);
                assert_eq!(smoke.len(), 1);
                assert_eq!(smoke[0].kind, LargeSmoke);
                let expected = DVec3::new(3.730967787376657, 65.4 + height, 5.240536415671486);
                assert!(smoke[0].pos.distance(expected) < 1e-12);
            }
            sim.world.set_block(above, bta_world::ids::STONE, 0);
            let mut particles = ParticleSystem::new(42);
            particles.ember(&sim.world, pos);
            assert!(particles.render(0.).is_empty());

            // Exercise the display sampler against a row of exposed embers.
            sim.player.position = DVec3::new(8., 64., 5.);
            sim.world.set_block(above, 0, 0);
            for x in 0..16 {
                sim.world.set_block(BlockPos { x, ..pos }, 1065, 0);
            }
            let mut effects = ClientEffects::new(&sim);
            for _ in 0..4 {
                effects.random_display_ticks(&sim);
            }
            assert!(
                effects
                    .particles
                    .render(0.)
                    .iter()
                    .any(|p| p.kind == LargeSmoke && (p.pos.y - 65.4).abs() < 1e-12)
            );
        }
        {
            use MachineParticles::*;
            use bta_render::ParticleKind::{Flame, LargeSmoke, Smoke};

            let sim = sim();
            let mut effects = ClientEffects::new(&sim);
            let pos = BlockPos { x: 3, y: 64, z: 5 };
            // Calls to the three pinned block animation ticks with Random(42).
            let along = -0.267_200_887_203_216_55;
            let y = 64.272_836_387_157_44;
            for (machine, second, distance) in [
                (Furnace, Flame, f64::from(0.52_f32)),
                (BlastFurnace, LargeSmoke, 0.52),
            ] {
                for meta in 0..16 {
                    effects.particles = ParticleSystem::new(42);
                    effects.machine_particles(pos, meta, machine);
                    let particles = effects.particles.render(0.);
                    let (x, z) = match meta & 7 {
                        2 => (3.5 + along, 5.5 - distance),
                        3 => (3.5 + along, 5.5 + distance),
                        4 => (3.5 - distance, 5.5 + along),
                        5 => (3.5 + distance, 5.5 + along),
                        _ => {
                            assert!(particles.is_empty());
                            continue;
                        }
                    };
                    assert_eq!(
                        particles.iter().map(|p| p.kind).collect::<Vec<_>>(),
                        [Smoke, second]
                    );
                    assert!(
                        particles
                            .iter()
                            .all(|p| p.pos.distance(DVec3::new(x, y, z)) < 1e-12)
                    );
                }
            }
            let top = DVec3::new(
                3.727_563_679_218_292,
                65.027_332_603_931_43,
                5.683_223_426_342_011,
            );
            for meta in 0..16 {
                effects.particles = ParticleSystem::new(42);
                effects.machine_particles(pos, meta, Trommel);
                let particles = effects.particles.render(0.);
                assert_eq!(particles.len(), 1);
                assert_eq!(particles[0].kind, Smoke);
                assert!(particles[0].pos.distance(top) < 1e-12);
            }
        }
        {
            let mut sim = sim();
            let pos = BlockPos { x: 8, y: 40, z: 8 };
            sim.world.ensure_chunk(pos.chunk()).unwrap();
            sim.world.set_block(pos, ids::THERMAL_VENT, 3);
            sim.world
                .set_block(pos.offset(bta_world::Direction::Down), ids::THERMAL_VENT, 0);
            let mut fx = ClientEffects::new(&sim);
            fx.particle_distance = 16.;
            sim.player.position = DVec3::new(20.01, 40., 8.);
            for _ in 0..128 {
                fx.vent_plumes(&sim);
            }
            assert!(fx.particles.render(0.).is_empty());
            sim.player.position.x = 20.;
            let roof = pos.offset(bta_world::Direction::Up);
            sim.world.set_block(roof, ids::STONE, 0);
            for _ in 0..128 {
                fx.vent_plumes(&sim);
            }
            assert!(fx.particles.render(0.).is_empty());
            sim.world.set_block(roof, 0, 0);
            for _ in 0..128 {
                fx.vent_plumes(&sim);
                if !fx.particles.render(0.).is_empty() {
                    break;
                }
            }
            let particles = fx.particles.render(0.);
            assert_eq!(particles.len(), 9);
            assert_eq!(
                particles
                    .iter()
                    .filter(|p| p.kind == bta_render::ParticleKind::LargeSmoke)
                    .count(),
                5
            );
            sim.world.set_block(pos, 0, 0);
            assert_eq!(sim.world.thermal_vents().count(), 1);

            // A non-Debug chunk can also arrive without the vent tile tag.
            let mut chunk = sim.world.chunk_data(pos.chunk()).unwrap();
            chunk.tile_entities.clear();
            sim.world = World::new(5, WorldType::Flat);
            sim.world.insert_chunk(chunk, false);
            let bottom = pos.offset(Direction::Down);
            assert_eq!(sim.world.thermal_vents().collect::<Vec<_>>(), [bottom]);
            sim.world.set_block(bottom, 0, 0);
            assert_eq!(sim.world.thermal_vents().count(), 0);
        }
        {
            assert!(slime_chunk(5, 0, 2));
            assert!(!slime_chunk(5, 0, 0));
            let mut sim = sim();
            sim.world
                .ensure_chunk(bta_world::ChunkPos { x: 0, z: 2 })
                .unwrap();
            sim.player.position = DVec3::new(8., 24., 40.);
            for x in 0..16 {
                for z in 32..48 {
                    for y in (20..=32).step_by(2) {
                        sim.world
                            .set_block(BlockPos { x, y, z }, bta_world::ids::STONE, 0);
                    }
                }
            }
            let mut effects = ClientEffects::new(&sim);
            for enabled in [false, true] {
                effects.slime_particles = enabled;
                for _ in 0..16 {
                    effects.random_display_ticks(&sim);
                }
                assert_eq!(
                    effects
                        .particles
                        .render(0.)
                        .iter()
                        .any(|p| matches!(p.kind, bta_render::ParticleKind::SlimeChunk { .. })),
                    enabled
                );
            }
        }
        {
            let mut s = sim();
            s.player.position = DVec3::new(3.5, 7., 3.5);
            let target = BlockPos { x: 3, y: 8, z: 5 };
            s.world.set_block(target, ids::STONE, 0);
            let mut fx = ClientEffects::new(&s);
            let run = |s: &mut Sim, fx: &mut ClientEffects, attack: bool| {
                let events = s
                    .step(bta_world::InputFrame {
                        attack_held: attack,
                        ..Default::default()
                    })
                    .unwrap();
                fx.absorb_world(s);
                fx.tick(s, &events);
                fx.dig_sound()
            };
            let cracks = |fx: &ClientEffects| {
                fx.particles
                    .render(0.0)
                    .iter()
                    .filter(|p| {
                        matches!(
                            p.kind,
                            bta_render::ParticleKind::BlockBreak {
                                block: ids::STONE,
                                ..
                            }
                        )
                    })
                    .count()
            };
            let taps: Vec<bool> = (0..9)
                .map(|_| run(&mut s, &mut fx, true).is_some())
                .collect();
            assert!(s.mining.is_some_and(|m| m.pos == target));
            assert_eq!(
                taps,
                [true, false, false, false, true, false, false, false, true]
            );
            // Fragments live at least five ticks, so the first ones are all still here.
            let mut fx2 = ClientEffects::new(&s);
            for i in 1..=4 {
                run(&mut s, &mut fx2, true);
                assert_eq!(cracks(&fx2), i);
            }
            // Letting go resets soundDelay: the next swing taps at once.
            assert_eq!(run(&mut s, &mut fx, false), None);
            assert!(s.mining.is_none());
            assert_eq!(run(&mut s, &mut fx, true), Some((target, ids::STONE)));
        }
    }

    /// AUDIO-13 and AUDIO-39: fire and braziers crackle on a 1 in 24 roll with gain
    /// `1 + rand` and pitch `rand * 0.7 + 0.3`, half a block above the cell centre.
    #[test]
    fn effects_audio_weather_and_splashes() {
        for instant in [false, true] {
            let mut effects = ClientEffects::new(&sim());
            *effects.particles.rng() = bta_core::rng::JavaRandom::new(42);
            effects.portal_sounds(true, instant);
            let mut cues = effects.take_cues();
            if !instant {
                assert_eq!(cues.len(), 1);
                effects.portal_sounds(false, false);
                effects.portal_sounds(false, true);
                cues.extend(effects.take_cues());
            }
            assert_eq!(
                cues,
                [
                    SoundCue::ui("portal.trigger", 1.0, 1.0910255),
                    SoundCue::ui("portal.travel", 1.0, 0.8218661),
                ]
            );
        }
        {
            let sim = sim();
            let mut effects = ClientEffects::new(&sim);
            let centre = DVec3::new(3.5, 64.5, 5.5);
            let mut cues = Vec::new();
            for seed in 0..400 {
                effects.particles = ParticleSystem::new(seed);
                effects.cues.clear();
                let mut mirror = bta_core::rng::JavaRandom::new(seed);
                effects.fire_crackle(centre);
                let expected = mirror.next_int_bounded(24) == 0;
                assert_eq!(effects.cues.len(), usize::from(expected), "seed {seed}");
                if expected {
                    let volume = 1.0 + mirror.next_float();
                    let pitch = mirror.next_float() * 0.7 + 0.3;
                    let cue = &effects.cues[0];
                    assert_eq!(cue.key, "fire.fire");
                    assert_eq!(cue.pos, Some(centre + DVec3::Y * 0.5));
                    assert_eq!((cue.volume, cue.pitch), (volume, pitch));
                    cues.push((volume, pitch));
                }
            }
            assert!(cues.len() > 5);
            assert!(cues.iter().any(|&(v, p)| v != 1.0 && p != 1.0));
        }
        {
            let mut sim = Sim::new(bta_world::World::new(42, bta_world::WorldType::Flat)).unwrap();
            sim.weather_manager
                .override_weather(Weather::Fog, 6000, 0.4);
            let fog = weather_state(&sim);
            assert_eq!(fog.precipitation, 0.0);
            assert_eq!(fog.celestial_obscuration, Some(0.4));
            sim.weather_manager
                .override_weather(Weather::Clear, 6000, 0.4);
            assert_eq!(weather_state(&sim).celestial_obscuration, Some(0.0));
        }
        {
            let strike = BlockPos { x: 8, y: 78, z: 8 };
            let [thunder, explosion] =
                lightning_sounds(strike, &mut bta_core::rng::JavaRandom::new(42));
            for cue in [&thunder, &explosion] {
                assert_eq!(cue.pos, Some(DVec3::new(8., 78., 8.)));
                assert_eq!(cue.category, Some(SoundCategory::Weather));
            }
            assert_eq!(
                (thunder.key, thunder.volume, thunder.pitch),
                ("ambient.weather.thunder", 10000., 0.9455128)
            );
            assert_eq!(
                (explosion.key, explosion.volume, explosion.pitch),
                ("random.explode", 2., 0.51093304)
            );
        }
        {
            let mut sim = sim();
            let p = BlockPos { x: 8, y: 7, z: 8 };
            sim.player.position = DVec3::new(8.5, 7., 8.5);
            sim.world.set_block(p, ids::FLUID_WATER_STILL, 0);
            let mut effects = ClientEffects::new(&sim);
            effects.tick(&sim, &[]);
            assert!(
                effects
                    .take_cues()
                    .iter()
                    .all(|cue| cue.key != "random.splash")
            );
            sim.world.set_block(p, ids::AIR, 0);
            effects.tick(&sim, &[]);
            sim.world.set_block(p, ids::FLUID_WATER_STILL, 0);
            sim.player.velocity = DVec3::new(4., 0., 0.);
            effects.sound_rng = bta_core::rng::JavaRandom::new(42);
            effects.tick(&sim, &[]);
            let splash = effects
                .take_cues()
                .into_iter()
                .find(|cue| cue.key == "random.splash")
                .unwrap();
            assert_eq!(splash.volume, 0.3577709);
            assert_eq!(splash.pos, Some(sim.player.position));
            assert_eq!(splash.pitch, 1.2691594);
        }
    }

    use bta_world::{World, WorldType};

    fn sim() -> Sim {
        let mut s = Sim::new(World::new(5, WorldType::Flat)).unwrap();
        s.world
            .ensure_chunk(bta_world::ChunkPos { x: 0, z: 0 })
            .unwrap();
        s
    }

    // MOVE-03: ItemRenderer takes the overlay from the burning entity.
    #[test]
    fn effects_screen_vignette_fov_fire_and_hurt() {
        {
            let mut sim = sim();
            let pos = BlockPos { x: 8, y: 46, z: 8 };
            sim.world.set_block(pos, 1092, 0);
            sim.player.position = DVec3::new(8.5, 46.875, 8.5);
            sim.player.grounded = true;
            let effects = ClientEffects::new(&sim);
            sim.player.tick(&sim.world, &Default::default());
            sim.player.position.x += 2.;
            let screen = effects
                .render_state(&sim, 0., FrameOptions::default())
                .screen;
            assert!(screen.burning && screen.sulfuric_fire);
            sim.player.position.y = 46.25; // Below the fluid surface, including the contact inset.
            sim.world
                .set_block(BlockPos { x: 10, ..pos }, ids::FLUID_WATER_STILL, 0);
            sim.player.tick(&sim.world, &Default::default());
            let screen = effects
                .render_state(&sim, 0., FrameOptions::default())
                .screen;
            assert!(!screen.burning && !screen.sulfuric_fire);
        }
        {
            let s = sim();
            let mut fx = ClientEffects::new(&s);
            assert_eq!(fx.vignette, 1.0);
            fx.step_vignette(1.0);
            assert!((fx.vignette - 0.99).abs() < 1e-6);
            let mut fx = ClientEffects::new(&s);
            for _ in 0..81 {
                fx.step_vignette(1.0);
            }
            assert!((fx.vignette - 0.99f32.powi(81)).abs() < 1e-4);
            // In darkness the vignette converges toward 1 - 0.05.
            for _ in 0..2000 {
                fx.step_vignette(brightness_ramp(0, 0.05));
            }
            assert!((fx.vignette - 0.95).abs() < 1e-3);
            assert!((brightness_ramp(15, 0.05) - 1.0).abs() < 1e-6);
            assert!((brightness_ramp(0, 0.05) - 0.05).abs() < 1e-6);
        }
        {
            let s = sim();
            let mut fx = ClientEffects::new(&s);
            fx.settle_vignette_steady(&s);
            let target = (1.0 - player_brightness(&s, 0.0)).clamp(0.0, 1.0);
            assert!((fx.vignette - target).abs() < 1e-6);
            // Already converged: another HUD frame does not move it.
            fx.step_vignette(player_brightness(&s, 0.0));
            assert!((fx.vignette - target).abs() < 1e-6);
            assert!(fx.vignette < 0.5, "daylight captures have no dark ring");
            // Photo Mode: no HUD, no vignette.
            let st = fx.render_state(
                &s,
                0.0,
                FrameOptions {
                    world_overlays: false,
                    vignette: false,
                    ..Default::default()
                },
            );
            assert_eq!(st.screen.vignette, 0.0);
        }
        {
            let s = sim();
            let mut fx = ClientEffects::new(&s);
            assert_eq!(fx.modified_fov(70.0, false, 1.0), 70.0);
            fx.sprinting = true;
            fx.tick(&s, &[]);
            // fovMod moves halfway to (1.3 + 1) / 2 per tick.
            assert!((fx.modified_fov(70.0, false, 1.0) - 70.0 * 1.075).abs() < 1e-4);
            assert!((fx.modified_fov(70.0, false, 0.0) - 70.0).abs() < 1e-4);
            assert!((fx.modified_fov(70.0, true, 1.0) - (70.0 * 1.075 - 10.0)).abs() < 1e-4);
            fx.fov_modification = false;
            for _ in 0..40 {
                fx.tick(&s, &[]);
            }
            assert!((fx.modified_fov(70.0, true, 1.0) - 70.0).abs() < 1e-3);

            fx.portal = 0.5;
            fx.prev_portal = 0.5;
            let st = fx.render_state(&s, 0.0, FrameOptions::default());
            assert_eq!(st.screen.portal_warp, 0.5);
            assert!(st.screen.portal_warp_matrix().is_some());
            fx.screen_motion = false;
            let st = fx.render_state(&s, 0.0, FrameOptions::default());
            assert_eq!(st.screen.portal_warp, 0.0);
            assert_eq!(st.screen.portal, 0.5, "the portal overlay is not gated");
        }
        {
            let mut s = sim();
            let mut fx = ClientEffects::new(&s);
            s.player.health -= 4;
            fx.tick(&s, &[]);
            assert_eq!(fx.hurt_time, MAX_HURT_TIME);
            let st = fx.render_state(&s, 0.0, FrameOptions::default());
            assert!(st.screen.hurt > 0.9);
            assert_eq!(st.dimension, Dimension::Overworld);
            assert!(st.third_person_player.is_none());
            assert!(st.preview_player.is_some());
            assert!(st.entity_shadows);
            assert_eq!(st.animation_tick, Some(s.ticks));
            fx.camera = CameraMode::ThirdPersonBack;
            let st = fx.render_state(
                &s,
                0.5,
                FrameOptions {
                    world_overlays: false,
                    ..Default::default()
                },
            );
            assert!(st.third_person_player.is_some());
            assert_eq!(st.screen.vignette, 0.0);
            // One 20 Hz tick of mouse turns in either perspective, crossing yaw zero.
            for (camera, sign) in [
                (CameraMode::ThirdPersonBack, 1.0_f32),
                (CameraMode::ThirdPersonFront, -1.0),
            ] {
                fx.camera = camera;
                s.player.yaw = (-sign).rem_euclid(360.);
                s.player.pitch = sign * 87.;
                for fps in [20_u32, 30, 60, 144] {
                    for i in 0..fps.div_ceil(20) {
                        let t = (i * 20) as f32 / fps as f32;
                        let delta = 1.5 * (i + 1) as f32;
                        let yaw = sign * (delta - 1.);
                        let pitch = sign * (87. + delta).min(90.);
                        let mut frame = fx.render_state(&s, t, FrameOptions::default());
                        apply_player_look(&mut frame, yaw.rem_euclid(360.), pitch);
                        let p = frame.third_person_player.unwrap();
                        assert_eq!(wrap_degrees(p.head_yaw - yaw), 0., "{camera:?} {fps} {i}");
                        assert_eq!(p.head_pitch, pitch);
                    }
                }
            }
            // Breaking a block spawns 64 debris particles.
            fx.tick(
                &s,
                &[SimEvent::BlockBroken {
                    pos: BlockPos { x: 0, y: 3, z: 0 },
                    id: ids::DIRT,
                }],
            );
            assert!(fx.particles.len() >= 64);
            assert_eq!(wrap_degrees(350.0), -10.0);
            assert_eq!(wrap_degrees(-190.0), 170.0);
        }
    }
}
