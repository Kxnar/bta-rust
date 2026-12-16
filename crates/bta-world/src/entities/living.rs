//! Shared living-mob state from Java `Entity.baseTick`, `Mob.baseTick` and `Mob.hurt`:
//! fire, air, fall distance and the hearts-flash hurt window.

use super::*;
use crate::{BlockPos, weather::Weather};

/// `DamageType`. `None` in [`Hurt::kind`] is Java's `null` type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DamageType {
    Combat,
    Blast,
    Fall,
    Fire,
    Drown,
}
impl DamageType {
    /// `DamageType.shouldDamageArmor`.
    pub(crate) fn damages_armor(self) -> bool {
        self != Self::Drown
    }
    /// Index into [`crate::inventory::ArmorPiece::resist`] (`ArmorMaterial.getProtection`).
    pub(crate) fn resist_index(self) -> Option<usize> {
        match self {
            Self::Combat => Some(0),
            Self::Fall => Some(1),
            Self::Fire => Some(2),
            Self::Blast => Some(3),
            Self::Drown => None,
        }
    }
}

/// The attacker classes that `Mob.hurt` overrides test with `instanceof`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Attacker {
    /// `hurt(null, ...)`: environment damage without knockback.
    None,
    Player,
    /// An ownerless `ProjectileArrow` (owned projectiles pass their owner).
    Arrow,
    Mob(MobSpecies),
    /// Any other entity, such as primed TNT in an explosion.
    Other,
}

/// One `Mob.hurt(attacker, damage, type)` call. `push` is the knockback that the
/// first hit of a flash window applies.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hurt {
    pub damage: i32,
    pub kind: Option<DamageType>,
    pub attacker: Attacker,
    pub push: DVec3,
}
impl Hurt {
    pub(crate) fn player(damage: i32, push: DVec3) -> Self {
        Self {
            damage,
            kind: Some(DamageType::Combat),
            attacker: Attacker::Player,
            push,
        }
    }
    pub(crate) fn environment(damage: i32, kind: Option<DamageType>) -> Self {
        Self {
            damage,
            kind,
            attacker: Attacker::None,
            push: DVec3::ZERO,
        }
    }
}

/// `Explosion.exploder`, which decides the griefing rule, and `isFlaming`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Blast {
    pub source: BlastSource,
    pub flaming: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum BlastSource {
    Cannonball {
        player: bool,
        mob: Option<Assailant>,
    },
    /// No exploder: primed TNT, beds and ownerless projectiles (`doExplosionGriefing`).
    World,
    Player,
    /// A mob, or a projectile a mob fired (`doMobGriefing`).
    Mob(Option<Assailant>),
}
impl BlastSource {
    pub(crate) fn of_owner(owner: Option<u64>, mob: Option<Assailant>) -> Self {
        match owner {
            None => Self::World,
            Some(0) => Self::Player,
            Some(_) => Self::Mob(mob),
        }
    }
}

/// What `Mob.onDeath` needs after the hit that killed the actor.
pub(crate) struct DeathDrops {
    pub position: DVec3,
    pub data: Compound,
    pub seed: i64,
    /// The actor's own random as it was at death, for drops Java rolls from it.
    pub rng: JavaRandom,
    /// `Entity.isOnFire()` when the actor died.
    pub burning: bool,
}

/// Per-tick world state that living-mob updates read.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MobEnv {
    /// `World.skyDarken`.
    pub sky_darkness: u8,
    pub weather: Weather,
    /// `WeatherManager.getWeatherPower`.
    pub weather_power: f32,
    pub has_sky: bool,
    pub nether: bool,
}
#[cfg(test)]
impl Default for MobEnv {
    fn default() -> Self {
        Self {
            sky_darkness: 0,
            weather: Weather::Clear,
            weather_power: 0.,
            has_sky: true,
            nether: false,
        }
    }
}
impl MobEnv {
    /// `World.isDaytime`.
    pub(crate) fn daytime(&self) -> bool {
        self.sky_darkness < 4
    }
    /// `World.getLightBrightness`: the world type's ramp at `getBlockLightValue`.
    pub(crate) fn brightness(&self, world: &World, p: BlockPos) -> f32 {
        let light = world.packed_light(p);
        let sky = if self.has_sky { light >> 4 } else { 0 };
        let level = sky.saturating_sub(self.sky_darkness).max(light & 15);
        crate::lighting::ramp_with_min(level, if self.nether { 0.15 } else { 0.05 })
    }
    /// `World.isBlockBeingRainedOn`.
    pub(crate) fn rained_on(&self, world: &World, p: BlockPos) -> bool {
        world.height(p.x, p.z).is_some_and(|h| h <= p.y)
            && world
                .biome_at(p)
                .is_some_and(|b| self.weather.precipitation(b).is_some())
    }
    /// `MobZombie`, `MobSkeleton` and `MobSnowman`: the daylight test before
    /// `random.nextFloat()`, and the weather test after it.
    fn sunlit(&self, world: &World, feet: BlockPos, brightness: f32) -> bool {
        self.daytime()
            && brightness > 0.5
            && world.height(feet.x, feet.z).is_some_and(|h| h <= feet.y)
    }
    fn dry_enough_to_burn(&self) -> bool {
        // `!weather.isDamp()`, except Fog at power 0.8 or more.
        !matches!(
            self.weather,
            Weather::Rain
                | Weather::Snow
                | Weather::Storm
                | Weather::WinterSnow
                | Weather::BloodRain
        ) && (self.weather != Weather::Fog || self.weather_power < 0.8)
            && self.weather != Weather::Nether
    }
}

impl<K> Entity<K> {
    /// `Entity.isOnFire()` for a mob of `mob`.
    pub(super) fn burning(&self, mob: MobSpecies) -> bool {
        !mob.fire_immune() && self.fire > 0
    }
    pub(super) fn death_drops(&mut self, mob: MobSpecies) -> DeathDrops {
        DeathDrops {
            position: self.state.position,
            data: self.original.clone(),
            rng: self.rng.clone(),
            seed: self.rng.next_long(),
            burning: self.burning(mob),
        }
    }
    fn heal_raw(&mut self, mob: MobSpecies, amount: i32) -> bool {
        let max = match mob {
            MobSpecies::Wolf if super::tamed_wolf(&self.original) => 20,
            MobSpecies::Slime => match self.original.get("Size") {
                Some(Tag::Int(size)) => size
                    .saturating_add(1)
                    .saturating_pow(2)
                    .min(i32::from(i16::MAX)),
                _ => 1,
            },
            _ => mob.properties().max_health,
        };
        let health = self.health(mob);
        let before = *health;
        *health = (i32::from(before) + amount).clamp(0, max) as i16;
        *health != before
    }
    fn health(&mut self, mob: MobSpecies) -> &mut i16 {
        let hp = self
            .original
            .entry("Health".into())
            .or_insert(Tag::Short(mob.properties().max_health as i16));
        if !matches!(hp, Tag::Short(_)) {
            *hp = Tag::Short(0);
        }
        let Tag::Short(h) = hp else { unreachable!() };
        h
    }
    /// `Mob.damageEntity`, with `MobWolf`'s armor reduction.
    fn damage_entity(&mut self, mob: MobSpecies, amount: i32, kind: Option<DamageType>) {
        let amount = if mob == MobSpecies::Wolf {
            super::extended::wolf_armor_damage(self, amount, kind)
        } else {
            amount
        };
        let h = self.health(mob);
        *h = (i32::from(*h) - amount).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
    }
    /// `Mob.hurt` and the species overrides: `None` when the damage was refused,
    /// else whether the actor died.
    pub(super) fn hit(
        &mut self,
        mob: MobSpecies,
        h: Hurt,
        sounds: &mut Vec<EntitySound>,
    ) -> Option<bool> {
        let before = i32::from(*self.health(mob));
        let dead = self.hurt(mob, h, sounds);
        if mob == MobSpecies::ArmoredZombie {
            let after = i32::from(*self.health(mob));
            self.shed_chainlinks(before, after);
        }
        dead
    }
    /// `Mob.hurt` with each species' overrides.
    fn hurt(&mut self, mob: MobSpecies, h: Hurt, sounds: &mut Vec<EntitySound>) -> Option<bool> {
        let mut damage = h.damage;
        if mob == MobSpecies::Wolf {
            // MobWolf.hurt stands the wolf up and halves damage from other mobs.
            self.original.insert("Sitting".into(), Tag::Byte(0));
            if !matches!(
                h.attacker,
                Attacker::None | Attacker::Player | Attacker::Arrow
            ) {
                damage = (damage + 1) / 2;
            }
        }
        // MobButterfly.hurt only accepts environmental damage; MobZombiePig.hurt
        // refuses fire.
        if mob == MobSpecies::Butterfly
            && matches!(h.kind, Some(DamageType::Combat | DamageType::Fall))
            || mob == MobSpecies::ZombiePigman && h.kind == Some(DamageType::Fire)
        {
            return None;
        }
        self.idle = 0;
        if self.dying() {
            return None;
        }
        let first = if self.hearts_flash > 10 {
            if damage <= self.last_damage {
                return None;
            }
            self.damage_entity(mob, damage - self.last_damage, h.kind);
            self.last_damage = damage;
            false
        } else {
            self.last_damage = damage;
            self.hearts_flash = 20;
            self.damage_entity(mob, damage, h.kind);
            if damage > 0 {
                self.state.hurt_ticks = 10;
            }
            true
        };
        if first {
            self.velocity += h.push;
        }
        let dead = self.dying();
        // Mob.hurt: playDeathSound, or playHurtSound when damage > 0.
        if first
            && (dead || damage > 0)
            && let Some(sound) = EntitySound::hurt(mob, dead, self.state.position, &mut self.rng)
        {
            sounds.push(sound);
        }
        Some(dead)
    }
    /// `Mob.isUnderAcidOrWater` at `getHeadHeight`.
    fn head_under_water(&self, world: &World, mob: MobSpecies, height: f64) -> bool {
        let head = self.state.position.y + height * mob.head_scale();
        let p = BlockPos::from_coords([self.state.position.x, head, self.state.position.z]);
        let id = world.block(p);
        if !matches!(
            id,
            crate::ids::FLUID_WATER_STILL | crate::ids::FLUID_WATER_FLOWING | 1062 | 1063
        ) {
            return false;
        }
        let level = world.meta(p) & 15;
        let depth = if level >= 8 { 0 } else { level };
        // (y + 1) - (BlockLogicFluid.getHeight(meta) - 0.2).
        let surface = (p.y + 1) as f32 - (f32::from(depth + 1) / 8. - 0.2);
        head < f64::from(surface)
    }
}

impl Entities {
    pub(crate) fn heal_mobs(&mut self, id: Option<u64>, amount: i32) -> Option<usize> {
        let mut found = id.is_none();
        let mut changed = 0;
        macro_rules! heal {
            ($e:ident,$species:expr)=> {
                if id.is_none_or(|id|id==$e.state.id){
                    found=true;
                    if let Some(mob)=$species {
                        changed+=usize::from($e.heal_raw(mob,amount));
                    }
                }
            }
        }
        for e in &mut self.list {
            heal!(
                e,
                match e.state.kind {
                    EntityKind::Passive(k) => Some(k.into()),
                    _ => None,
                }
            );
        }
        for e in &mut self.hostiles {
            heal!(e, Some(e.state.kind.into()));
        }
        for e in &mut self.extra {
            heal!(
                e,
                match e.state.kind {
                    WorldEntityKind::Mob(k) => Some(k),
                    _ => None,
                }
            );
        }
        found.then_some(changed)
    }
    /// `Entity.baseTick` and `Mob.baseTick` before the AI step: fire damage,
    /// drowning and the hurt and hearts-flash timers. Daylight ignition from
    /// `MobZombie`, `MobSkeleton` and `MobSnowman.onLivingUpdate` follows.
    pub(crate) fn living_tick(&mut self, world: &World, env: &MobEnv) {
        let mut deaths = Vec::new();
        let mut shed = Vec::new();
        macro_rules! group {
            ($group:expr, $species:expr, $bounds:ident) => {
                for e in &mut $group {
                    let Some(mob) = $species(e) else { continue };
                    if e.asleep || !world.has_chunk(crate::sim::column(e.state.position)) {
                        continue;
                    }
                    if e.base_tick(world, env, mob, e.$bounds(), &mut self.sounds) {
                        deaths.push((mob, e.death_drops(mob)));
                    }
                    shed.append(&mut e.shed);
                }
            };
        }
        group!(
            self.list,
            |e: &Entity| match e.state.kind {
                EntityKind::Passive(k) => Some(MobSpecies::from(k)),
                _ => None,
            },
            bounds
        );
        group!(
            self.hostiles,
            |e: &Entity<HostileKind>| Some(MobSpecies::from(e.state.kind)),
            bounds
        );
        group!(
            self.extra,
            |e: &Entity<WorldEntityKind>| match e.state.kind {
                WorldEntityKind::Mob(k) => Some(k),
                _ => None,
            },
            ext_bounds
        );
        for (mob, d) in deaths {
            self.drop_loot(mob, d, Attacker::None);
        }
        self.spawn_shed(shed);
    }
    /// Spawns chainlinks that armored zombies shed this tick.
    pub(super) fn spawn_shed(&mut self, shed: Vec<(DVec3, DVec3)>) {
        for (position, velocity) in shed {
            self.spawn(
                EntityKind::Dropped(ItemStack::new(16503, 1)),
                position,
                velocity,
            );
        }
    }
}

impl<K> Entity<K> {
    /// One living base tick. Returns whether fire or drowning killed the mob.
    fn base_tick(
        &mut self,
        world: &World,
        env: &MobEnv,
        mob: MobSpecies,
        body: Aabb,
        sounds: &mut Vec<EntitySound>,
    ) -> bool {
        let height = body.max_y - body.min_y;
        if mob == MobSpecies::ZombiePigman {
            self.pigman_grunt(sounds);
        }
        self.living_call(mob, sounds);
        let mut died = false;
        // The end of the previous Entity.move: rain puts a burning mob out.
        if self.fire > 0
            && env.rained_on(world, BlockPos::from_coords(self.state.position.to_array()))
        {
            self.put_out_fire();
            if let Some(pitch) = self.pending_fizz.take() {
                sounds.push(EntitySound {
                    key: "random.fizz",
                    position: self.state.position,
                    volume: 0.7,
                    pitch,
                });
            }
        }
        // Entity.checkOnWater: water puts the mob out.
        let hot = world.generator.world_type.is_hot();
        let wet = if hot {
            crate::player::liquid::water_contact(world, body, false).0
        } else {
            self.was_in_water == Some(true)
        };
        if wet {
            self.fire = 0;
            self.fall_distance = 0.;
        }
        if self.fire > 0 {
            if mob.fire_immune() {
                self.fire = (self.fire - 4).max(0);
            } else {
                if self.fire % 20 == 0 {
                    died |= self.hit(mob, Hurt::environment(1, Some(DamageType::Fire)), sounds)
                        == Some(true);
                }
                self.fire -= 1;
            }
        }
        let (lava, acid) = crate::player::liquid::damaging_liquids(world, body);
        if !mob.fire_immune() && lava {
            died |=
                self.hit(mob, Hurt::environment(4, Some(DamageType::Fire)), sounds) == Some(true);
            self.fire = 600;
        }
        if hot && wet && !matches!(mob, MobSpecies::Ghast | MobSpecies::ZombiePigman) {
            died |=
                self.hit(mob, Hurt::environment(1, Some(DamageType::Fire)), sounds) == Some(true);
        }
        if self.exposure.tick(acid) && !self.dying() {
            self.acid_burst = true;
            died |= self.hit(mob, Hurt::environment(4, None), sounds) == Some(true);
        }
        // Entity.baseTick: Mob.outOfWorld is hurt(null, 4, null), which the hurt
        // window thins out. Fireflies refuse all damage.
        if self.state.position.y < -64. && mob != MobSpecies::FireflyCluster {
            died |= self.hit(mob, Hurt::environment(4, None), sounds) == Some(true);
        }
        let head =
            self.state.position + DVec3::Y * f64::from(height as f32 * mob.head_scale() as f32);
        if !self.dying() && crate::player::head_in_wall(world, head, mob.properties().width) {
            died |= self.hit(mob, Hurt::environment(1, None), sounds) == Some(true);
        }
        let under = !self.dying() && self.head_under_water(world, mob, height);
        if mob == MobSpecies::Squid {
            // MobSquid.trySuffocate: squid run out of air out of the water.
            if !self.dying() && !under {
                self.air -= 1;
                if self.air == -20 {
                    self.air = 0;
                    died |= self.hit(mob, Hurt::environment(2, Some(DamageType::Drown)), sounds)
                        == Some(true);
                }
                self.fire = 0;
            } else {
                self.air = 300;
            }
        } else if under && !mob.breathes_underwater() {
            // Mob.trySuffocate.
            self.air -= 1;
            if self.air == -20 {
                self.air = 0;
                for _ in 0..8 {
                    for _ in 0..3 {
                        let _ = self.rng.next_float() - self.rng.next_float();
                    }
                }
                died |= self.hit(mob, Hurt::environment(2, Some(DamageType::Drown)), sounds)
                    == Some(true);
            }
            self.fire = 0;
        } else {
            self.air = 300;
        }
        self.state.hurt_ticks = self.state.hurt_ticks.saturating_sub(1);
        self.hearts_flash = self.hearts_flash.saturating_sub(1);
        if !died && !self.dying() && !self.no_ai() {
            self.daylight_ignition(world, env, mob, height);
        }
        died
    }
    /// `MobZombie`, `MobSkeleton` and `MobSnowman.onLivingUpdate`'s sunlight fire.
    /// `MobZombiePig.becomeAngryAt`.
    pub(super) fn become_angry(&mut self) {
        let anger = 400 + self.rng.next_int_bounded(400);
        let delay = self.rng.next_int_bounded(40);
        self.original
            .insert("Anger".into(), Tag::Short(anger as i16));
        self.original
            .insert("BtaRustSoundDelay".into(), Tag::Int(delay));
    }
    /// `Mob.baseTick`'s ambient roll (AUDIO-08): `nextInt(1000) < livingSoundTime++`
    /// plays the living call and restarts the countdown at the species interval.
    pub(super) fn living_call(&mut self, mob: MobSpecies, sounds: &mut Vec<EntitySound>) {
        let roll = self.rng.next_int_bounded(1000);
        let time = self.living_sound_time;
        self.living_sound_time = time.saturating_add(1);
        if roll >= time {
            return;
        }
        self.living_sound_time = -combat::ambient_sound_interval(mob);
        let wolf = if mob == MobSpecies::Wolf {
            combat::WolfVoice {
                angry: self.original.get("Angry") == Some(&Tag::Byte(1)),
                tamed: extended::tamed_wolf(&self.original),
                health: i32::from(*self.health(mob)),
            }
        } else {
            combat::WolfVoice::default()
        };
        if let Some(sound) = EntitySound::living(mob, wolf, self.state.position, &mut self.rng) {
            sounds.push(sound);
        }
    }
    /// The start of `MobZombiePig.tick`: the delayed angry grunt.
    fn pigman_grunt(&mut self, sounds: &mut Vec<EntitySound>) {
        let Some(Tag::Int(delay)) = self.original.get_mut("BtaRustSoundDelay") else {
            return;
        };
        if *delay <= 0 {
            return;
        }
        *delay -= 1;
        if *delay == 0 {
            self.original.remove("BtaRustSoundDelay");
            let pitch = ((self.rng.next_float() - self.rng.next_float()) * 0.2 + 1.) * 1.8;
            sounds.push(EntitySound {
                key: "mob.zombiepig.zpigangry",
                position: self.state.position,
                volume: 2.,
                pitch,
            });
        }
    }
    fn daylight_ignition(&mut self, world: &World, env: &MobEnv, mob: MobSpecies, height: f64) {
        if !matches!(
            mob,
            // MobZombie.onLivingUpdate, inherited by armored zombies, giants and pigmen.
            MobSpecies::Zombie
                | MobSpecies::ArmoredZombie
                | MobSpecies::Giant
                | MobSpecies::ZombiePigman
                | MobSpecies::Skeleton
                | MobSpecies::Snowman
        ) {
            return;
        }
        if !env.daytime() {
            return;
        }
        let p = self.state.position;
        let feet = BlockPos::from_coords(p.to_array());
        let eye = BlockPos::from_coords([p.x, p.y + height * 0.66, p.z]);
        let f = env.brightness(world, eye);
        let weather_allows = if mob == MobSpecies::Snowman {
            // MobSnowman: snowfall protects it, and fog only from power 0.75.
            (env.weather != Weather::Fog || env.weather_power < 0.75)
                && !matches!(env.weather, Weather::Snow | Weather::WinterSnow)
        } else {
            env.dry_enough_to_burn()
        };
        if env.sunlit(world, feet, f)
            && self.rng.next_float() * 30. < (f - 0.4) * 2.
            && weather_allows
        {
            self.fire = 300;
        }
    }
}

impl<K> Entity<K> {
    /// `Entity.move` after the collision sweep, for a mob: `checkOnWater(false)`,
    /// `checkFallDamage` and the cactus `onEntityCollision` over the inset body.
    /// The damage is applied by [`Entities::mob_feedback`] in the same tick.
    pub(super) fn entity_move_effects(&mut self, world: &World, moved: Aabb, dy: f64) {
        let wet = (self.fall_distance > 0. || dy < 0. || self.fire > 0)
            && super::swimming::water_contact(world, moved).is_some();
        if wet {
            self.fall_distance = 0.;
        }
        if self.grounded {
            if self.fall_distance > 0. {
                // Mob.causeFallDamage.
                let damage = (self.fall_distance - 3.).ceil() as i32;
                if damage > 0 {
                    self.pending_fall = damage;
                }
                self.fall_distance = 0.;
            }
        } else if dy < 0. {
            self.fall_distance -= dy as f32;
        }
        self.block_effects(world, moved, wet);
    }

    pub(super) fn block_effects(&mut self, world: &World, moved: Aabb, wet: bool) {
        self.contacts = crate::physics::mob_contacts(world, moved);
        self.stuck_in_spikes |= self.contacts.spikes;
        if self.contacts.cobweb {
            self.stuck_in_cobweb = true;
            self.fall_distance = 0.;
        }
        if self.contacts.burning {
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
            self.put_out_fire();
        }
    }
    /// `Entity.move`: water or rain puts a burning entity out with `random.fizz`.
    fn put_out_fire(&mut self) {
        let pitch = 1.6 + (self.rng.next_float() - self.rng.next_float()) * 0.4;
        self.pending_fizz = Some(pitch);
        self.fire = -1;
    }
    /// Apply the fall and block contact damage recorded during this tick’s move.
    pub(super) fn apply_move_damage(
        &mut self,
        mob: MobSpecies,
        sounds: &mut Vec<EntitySound>,
    ) -> bool {
        let mut died = false;
        if let Some(pitch) = self.pending_fizz.take() {
            sounds.push(EntitySound {
                key: "random.fizz",
                position: self.state.position,
                volume: 0.7,
                pitch,
            });
        }
        let fall = std::mem::take(&mut self.pending_fall);
        // MobChicken.causeFallDamage does nothing.
        if fall > 0 && mob != MobSpecies::Chicken {
            died |= self.hit(mob, Hurt::environment(fall, Some(DamageType::Fall)), sounds)
                == Some(true);
        }
        let contacts = std::mem::take(&mut self.contacts);
        if contacts.spikes && self.exposure.phase.is_multiple_of(10) {
            died |= self.hit(mob, Hurt::environment(2, None), sounds) == Some(true);
        }
        if contacts.cactus {
            died |=
                self.hit(mob, Hurt::environment(1, Some(DamageType::Combat)), sounds) == Some(true);
        }
        if contacts.hot_surface && !mob.fire_immune() {
            died |=
                self.hit(mob, Hurt::environment(1, Some(DamageType::Fire)), sounds) == Some(true);
            self.fire = 300;
        }
        if contacts.burning && !mob.fire_immune() {
            died |=
                self.hit(mob, Hurt::environment(1, Some(DamageType::Fire)), sounds) == Some(true);
        }
        died
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChunkPos, WorldType};

    fn flat() -> World {
        let mut w = World::new(12345, WorldType::Flat);
        w.ensure_chunk(ChunkPos { x: 0, z: 0 }).unwrap();
        w
    }
    fn env(sky_darkness: u8, weather: Weather) -> MobEnv {
        MobEnv {
            sky_darkness,
            weather,
            weather_power: 1.,
            has_sky: true,
            nether: false,
        }
    }
    fn health(mobs: &Entities, id: u64) -> i32 {
        mobs.extended_entities()
            .find(|e| e.pose.id == id)
            .and_then(|e| e.health)
            .unwrap()
    }
    fn spawn(mobs: &mut Entities, mob: MobSpecies, at: DVec3) -> u64 {
        mobs.spawn_extended(WorldEntityKind::Mob(mob), at, DVec3::ZERO)
    }

    /// AI-07: a stronger hit during the first half of the flash window deals the difference.
    #[test]
    fn mob_hurt_flash_fall_and_ladder_descent() {
        {
            let mut mobs = Entities::default();
            let pig = spawn(&mut mobs, MobSpecies::Pig, DVec3::new(1.5, 7., 1.5));
            assert!(!mobs.hurt_actor(pig, MobSpecies::Pig, 1, DVec3::ZERO));
            assert!(!mobs.hurt_actor(pig, MobSpecies::Pig, 5, DVec3::ZERO));
            assert_eq!(health(&mobs, pig), 5);
            // Not stronger than the last hit: rejected.
            assert!(!mobs.hurt_actor(pig, MobSpecies::Pig, 5, DVec3::ZERO));
            assert_eq!(health(&mobs, pig), 5);
            let world = flat();
            for _ in 0..10 {
                mobs.living_tick(&world, &env(11, Weather::Clear));
            }
            // heartsFlashTime is 10: a fresh hit again.
            assert!(!mobs.hurt_actor(pig, MobSpecies::Pig, 1, DVec3::ZERO));
            assert_eq!(health(&mobs, pig), 4);
        }
        {
            let world = flat();
            let reg = RegistryBundle::default();
            for (height, expected) in [(3., 10), (8., 5)] {
                let mut mobs = Entities::default();
                let cow = mobs.spawn(
                    EntityKind::Passive(MobKind::Cow),
                    DVec3::new(5.5, 7. + height, 5.5),
                    DVec3::ZERO,
                );
                mobs.list[0].original.insert("noAI".into(), Tag::Byte(0));
                for _ in 0..40 {
                    let e = &mut mobs.list[0];
                    let body = e.bounds();
                    e.advance(&world, body, None, false);
                    mobs.mob_feedback(&world, &reg, &mut Vec::new());
                }
                assert_eq!(health(&mobs, cow), expected, "drop of {height}");
            }
        }
        {
            let mut world = flat();
            let ladder = BlockPos { x: 5, y: 46, z: 5 };
            world.set_block(ladder, 70, 2);
            let start = DVec3::new(5.5, 46.5, 5.5);
            let mut cow = Entity::new(1, EntityKind::Passive(MobKind::Cow), start, DVec3::Y * -0.5);
            let body = cow.bounds();
            cow.advance(&world, body, None, false);
            assert!(
                (cow.state.position.y - 46.25).abs() < 1e-9,
                "{}",
                cow.state.position.y
            );
            world.set_block(ladder, crate::ids::AIR, 0);
            let mut air = Entity::new(2, EntityKind::Passive(MobKind::Cow), start, DVec3::Y * -0.5);
            let body = air.bounds();
            air.advance(&world, body, None, false);
            assert!((air.state.position.y - 46.).abs() < 1e-9);
        }
    }

    /// SIM-16 and AI-03: Mob.trySuffocate drowns land mobs; MobSquid's inverted
    /// rule drowns squid out of the water.
    #[test]
    fn mob_environmental_hazards_and_daylight_burn() {
        {
            let mut world = flat();
            for y in 7..12 {
                world.set_block(BlockPos { x: 5, y, z: 5 }, crate::ids::FLUID_WATER_STILL, 0);
            }
            let mut mobs = Entities::default();
            let cow = spawn(&mut mobs, MobSpecies::Cow, DVec3::new(5.5, 7., 5.5));
            let squid = spawn(&mut mobs, MobSpecies::Squid, DVec3::new(9.5, 7., 9.5));
            let swimmer = spawn(&mut mobs, MobSpecies::Squid, DVec3::new(5.5, 9., 5.5));
            for _ in 0..319 {
                mobs.living_tick(&world, &env(0, Weather::Clear));
            }
            assert_eq!(health(&mobs, cow), 10);
            assert_eq!(health(&mobs, squid), 10);
            mobs.living_tick(&world, &env(0, Weather::Clear));
            assert_eq!(health(&mobs, cow), 8);
            assert_eq!(health(&mobs, squid), 8);
            assert_eq!(health(&mobs, swimmer), 10);
        }
        {
            for (fluid, hp, fire) in [
                (crate::ids::FLUID_WATER_STILL, 9, 0),
                (crate::ids::FLUID_LAVA_STILL, 6, 600),
            ] {
                let mut world = flat();
                world.generator.world_type = WorldType::OverworldHell;
                world.set_block(BlockPos { x: 5, y: 7, z: 5 }, fluid, 0);
                let mut mobs = Entities::default();
                let pos = DVec3::new(5.5, 7., 5.5);
                let cow = spawn(&mut mobs, MobSpecies::Cow, pos);
                let ghast = spawn(&mut mobs, MobSpecies::Ghast, pos);
                let before = health(&mobs, ghast);
                mobs.living_tick(&world, &env(0, Weather::Clear));
                assert_eq!(health(&mobs, cow), hp);
                assert_eq!(mobs.list[0].fire, fire);
                assert_eq!(health(&mobs, ghast), before);
                assert_eq!(mobs.extra[0].fire, 0);
            }
        }
        {
            let mut world = flat();
            world.set_block(BlockPos { x: 6, y: 8, z: 5 }, crate::ids::STONE, 0);
            let mut mobs = Entities::default();
            let cow = spawn(&mut mobs, MobSpecies::Cow, DVec3::new(5.8, 7., 5.5));
            let clear = spawn(&mut mobs, MobSpecies::Cow, DVec3::new(5.5, 7., 5.5));
            mobs.living_tick(&world, &env(0, Weather::Clear));
            assert_eq!(health(&mobs, cow), 9);
            assert_eq!(health(&mobs, clear), 10);
        }
        {
            let mut world = flat();
            world.set_block(BlockPos { x: 8, y: 12, z: 8 }, crate::ids::COBWEB, 0);
            let mut mobs = Entities::default();
            spawn(&mut mobs, MobSpecies::Cow, DVec3::new(8.5, 11.5, 8.5));
            let e = &mut mobs.list[0];
            e.fall_distance = 12.;
            e.entity_move_effects(&world, e.bounds(), -1.);
            assert_eq!(e.fall_distance, 0.);
            world.set_block(BlockPos { x: 8, y: 12, z: 8 }, crate::ids::AIR, 0);
            e.velocity = DVec3::new(0.4, -1., -0.4);
            let start = e.state.position;
            e.advance(&world, e.bounds(), None, false);
            assert_eq!(e.state.position, start + DVec3::new(0.1, -0.05, -0.1));
            assert_eq!(e.velocity.x, 0.);
            assert!(!e.stuck_in_cobweb);
        }
        {
            for (id, meta, expected, fire, trapped) in [
                (550, 0, [10, 10, 8, 8, 6], -1, true),
                (550, 1, [10; 5], -1, false),
                (630, 0, [9, 9, 9, 8, 8], 1, false),
                (1063, 0, [10, 10, 10, 10, 6], -1, false),
                (273, 0, [6, 6, 5, 2, 1], 601, false),
            ] {
                let mut world = flat();
                for x in 6..=10 {
                    for z in 6..=10 {
                        for y in 11..=12 {
                            world.set_block(BlockPos { x, y, z }, id, meta);
                        }
                    }
                }
                let mut mobs = Entities::default();
                let cow = spawn(&mut mobs, MobSpecies::Cow, DVec3::new(8.5, 11.1, 8.5));
                for t in 1..=20 {
                    mobs.living_tick(&world, &env(0, Weather::Clear));
                    let e = &mut mobs.list[0];
                    let _ = e.trapped_motion();
                    e.entity_move_effects(&world, e.bounds(), 0.);
                    mobs.mob_feedback(&world, &RegistryBundle::default(), &mut Vec::new());
                    if let Some(index) = [1, 9, 10, 19, 20].iter().position(|&tick| tick == t) {
                        assert_eq!(
                            health(&mobs, cow),
                            expected[index],
                            "block {id}:{meta}, tick {t}"
                        );
                        assert_eq!(mobs.list[0].fire, fire, "block {id}:{meta}, tick {t}");
                        assert_eq!(mobs.list[0].stuck_in_spikes, trapped);
                    }
                }
                if trapped {
                    let e = &mut mobs.list[0];
                    e.velocity = DVec3::new(0.4, 0.1, -0.4);
                    assert_eq!(e.trapped_motion(), DVec3::new(0.1, 0.1, -0.1));
                    assert_eq!(e.velocity, DVec3::ZERO);
                }
            }
        }
        {
            let mut world = flat();
            world.set_block(BlockPos { x: 6, y: 7, z: 5 }, crate::ids::CACTUS, 0);
            let mut mobs = Entities::default();
            let cow = mobs.spawn(
                EntityKind::Passive(MobKind::Cow),
                DVec3::new(5.6, 7., 5.5),
                DVec3::ZERO,
            );
            let e = &mut mobs.list[0];
            let body = e.bounds();
            e.advance(&world, body, None, false);
            mobs.mob_feedback(&world, &RegistryBundle::default(), &mut Vec::new());
            assert_eq!(health(&mobs, cow), 9);
        }
        {
            let day = env(0, Weather::Clear);
            for mob in [
                MobSpecies::Zombie,
                MobSpecies::ArmoredZombie,
                MobSpecies::ZombiePigman,
                MobSpecies::Giant,
                MobSpecies::Skeleton,
                MobSpecies::Snowman,
            ] {
                assert!(ignition_ticks(mob, day).is_some(), "{mob:?}");
            }
            assert!(ignition_ticks(MobSpecies::Creeper, day).is_none());
            let night = env(11, Weather::Clear);
            assert!(ignition_ticks(MobSpecies::Zombie, night).is_none());
            let rain = env(0, Weather::Rain);
            assert!(ignition_ticks(MobSpecies::Zombie, rain).is_none());
            // Snowmen only resist snowfall, not rain.
            assert!(ignition_ticks(MobSpecies::Snowman, rain).is_some());
            assert!(ignition_ticks(MobSpecies::Snowman, env(0, Weather::Snow)).is_none());
            let mut fog = env(0, Weather::Fog);
            assert!(ignition_ticks(MobSpecies::Zombie, fog).is_none());
            fog.weather_power = 0.5;
            assert!(ignition_ticks(MobSpecies::Zombie, fog).is_some());
        }
        {
            let world = flat();
            let mut mobs = Entities::default();
            let zombie = spawn(&mut mobs, MobSpecies::Zombie, DVec3::new(5.5, 7., 5.5));
            mobs.hostiles[0].fire = 40;
            for _ in 0..41 {
                mobs.living_tick(&world, &env(11, Weather::Clear));
            }
            assert_eq!(health(&mobs, zombie), 18);
            assert_eq!(
                mobs.interpolated_hostiles(0.).next().unwrap().fire_size,
                None
            );
        }
    }

    fn ignition_ticks(mob: MobSpecies, env: MobEnv) -> Option<u32> {
        let world = flat();
        let mut mobs = Entities::default();
        spawn(&mut mobs, mob, DVec3::new(5.5, 7., 5.5));
        (0..2000).find(|_| {
            mobs.living_tick(&world, &env);
            let e = mobs
                .hostiles
                .first()
                .map(|e| e.fire)
                .or(mobs.extra.first().map(|e| e.fire));
            let burning = e.unwrap() > 0;
            if burning {
                let size = mobs
                    .interpolated_hostiles(0.5)
                    .map(|p| p.fire_size)
                    .chain(
                        mobs.interpolated_extras_ref(&world, 0.5)
                            .map(|(e, _)| e.pose.fire_size),
                    )
                    .next()
                    .unwrap();
                let p = mob.properties();
                assert_eq!(size, Some([p.width, p.height]), "{mob:?}");
            }
            burning
        })
    }

    /// ANIMAL-11: wolves halve damage from attackers other than players and arrows.
    #[test]
    fn wolf_damage_reduction_and_armor() {
        {
            let mut mobs = Entities::default();
            let wolf = spawn(&mut mobs, MobSpecies::Wolf, DVec3::new(1.5, 7., 1.5));
            mobs.data_mut(wolf)
                .unwrap()
                .insert("Health".into(), Tag::Short(20));
            mobs.extra[0].rng = JavaRandom::new(0);
            let zombie = Hurt {
                damage: 5,
                kind: Some(DamageType::Combat),
                attacker: Attacker::Mob(MobSpecies::Zombie),
                push: DVec3::ZERO,
            };
            mobs.hurt_actor_with(wolf, MobSpecies::Wolf, zombie);
            assert_eq!(health(&mobs, wolf), 17);
        }
        {
            let mut mobs = Entities::default();
            let wolf = spawn(&mut mobs, MobSpecies::Wolf, DVec3::new(1.5, 7., 1.5));
            let data = mobs.data_mut(wolf).unwrap();
            data.insert("Health".into(), Tag::Short(20));
            data.insert(
                "Armor".into(),
                Tag::compound([
                    ("id", Tag::Short(16556)),
                    ("Count", Tag::Byte(1)),
                    ("Damage", Tag::Short(0)),
                    ("Expanded", Tag::Byte(1)),
                    ("Version", Tag::Int(19135)),
                ]),
            );
            // new Random(0).nextFloat() > 0.5 rounds 4.5 down.
            mobs.extra[0].rng = JavaRandom::new(0);
            mobs.hurt_actor(wolf, MobSpecies::Wolf, 5, DVec3::ZERO);
            assert_eq!(health(&mobs, wolf), 16);
            let armor = mobs.data_mut(wolf).unwrap().get("Armor").cloned().unwrap();
            assert_eq!(armor.get_short("Damage"), Some(1));
        }
    }

    fn drops(mobs: &Entities) -> Vec<ItemStack> {
        mobs.list
            .iter()
            .filter_map(|e| match e.state.kind {
                EntityKind::Dropped(s) => Some(s),
                _ => None,
            })
            .collect()
    }
    fn kill(mobs: &mut Entities, id: u64, mob: MobSpecies, attacker: Attacker) {
        let hit = Hurt {
            attacker,
            ..Hurt::environment(1000, Some(DamageType::Combat))
        };
        assert!(mobs.hurt_actor_with(id, mob, hit));
    }

    /// SIM-04: pigmen drop pork, raw gold or a gold sword, never cloth.
    #[test]
    fn mob_death_loot_and_special_drops() {
        // 8.0.1 MobSnowman.dropDeathItems, seeded before the two death-pitch draws.
        // The wiki's Snowball page omits both rare ice cream drops.
        for (seed, bucket) in [
            (0, None),
            (3720, Some((16562, 1))),
            (1744, Some((16563, 3))),
        ] {
            let mut mobs = Entities::default();
            let id = spawn(&mut mobs, MobSpecies::Snowman, DVec3::new(0.5, 7., 0.5));
            mobs.extra[0].rng = JavaRandom::new(seed);
            kill(&mut mobs, id, MobSpecies::Snowman, Attacker::Player);
            let loot = drops(&mobs);
            let mut rest = loot.as_slice();
            if let Some((id, charges)) = bucket {
                let expected = ItemStack::new(id, 1)
                    .filled_bucket("minecraft:icecream", charges)
                    .unwrap();
                assert_eq!(rest.first(), Some(&expected));
                rest = &rest[1..];
            }
            assert!(rest.len() <= 2 && rest.iter().all(|s| *s == ItemStack::new(16460, 1)));
        }
        {
            let mut mobs = Entities::default();
            for i in 0..200 {
                let id = spawn(
                    &mut mobs,
                    MobSpecies::ZombiePigman,
                    DVec3::new(f64::from(i), 7., 0.),
                );
                kill(&mut mobs, id, MobSpecies::ZombiePigman, Attacker::None);
            }
            let loot = drops(&mobs);
            assert!(
                loot.iter()
                    .all(|s| matches!(s.id, 16447 | 16510 | 16411) && s.count == 1)
            );
            assert!(loot.iter().any(|s| s.id == 16447));
            assert!(loot.iter().any(|s| s.id == 16510));
        }
        {
            let mut mobs = Entities::default();
            for (mob, cooked) in [
                (MobSpecies::Pig, 16448),
                (MobSpecies::Deer, 16551),
                (MobSpecies::ZombiePigman, 16448),
            ] {
                for _ in 0..20 {
                    let id = spawn(&mut mobs, mob, DVec3::new(0.5, 7., 0.5));
                    if let Some(e) = mobs.list.iter_mut().find(|e| e.state.id == id) {
                        e.fire = 100;
                    }
                    if let Some(e) = mobs.extra.iter_mut().find(|e| e.state.id == id) {
                        e.fire = 100;
                    }
                    kill(&mut mobs, id, mob, Attacker::Player);
                }
                let loot = drops(&mobs);
                assert!(loot.iter().any(|s| s.id == cooked), "{mob:?}");
                assert!(
                    !loot.iter().any(|s| matches!(s.id, 16447 | 16550)),
                    "{mob:?}"
                );
                mobs.list.clear();
            }
        }
        {
            let mut mobs = Entities::default();
            let creeper = spawn(&mut mobs, MobSpecies::Creeper, DVec3::new(0.5, 7., 0.5));
            kill(&mut mobs, creeper, MobSpecies::Creeper, Attacker::Player);
            assert!(drops(&mobs).iter().all(|s| s.id == 16417));
            let creeper = spawn(&mut mobs, MobSpecies::Creeper, DVec3::new(0.5, 7., 0.5));
            kill(
                &mut mobs,
                creeper,
                MobSpecies::Creeper,
                Attacker::Mob(MobSpecies::Skeleton),
            );
            // The disc rolls from the creeper's random after its death sound.
            let discs: Vec<_> = drops(&mobs).into_iter().filter(|s| s.id != 16417).collect();
            assert_eq!(discs.len(), 1);
            assert!((18384..=18394).contains(&discs[0].id) && discs[0].count == 1);
        }
        {
            let world = flat();
            let mut mobs = Entities::default();
            let ghast = spawn(&mut mobs, MobSpecies::Ghast, DVec3::new(8.5, 20., 2.5));
            kill(&mut mobs, ghast, MobSpecies::Ghast, Attacker::Player);
            assert!((3..=8).contains(&mobs.list.len()));
            assert!(
                mobs.list
                    .iter()
                    .all(|e| e.homing == Some(0) && e.pickup_delay == 20)
            );
            assert!(drops(&mobs).iter().all(|s| *s == ItemStack::new(16417, 1)));

            let player = DVec3::new(8.5, 4., 13.5);
            let start = mobs.list[0].state.position.distance(player);
            let mut inv = crate::inventory::Inventory::default();
            let reg = bta_core::registry::RegistryBundle::default();
            let mut closest = start;
            for _ in 0..40 {
                mobs.tick(&world, player, &mut inv, &reg);
                if let Some(e) = mobs.list.first() {
                    closest = closest.min(e.state.position.distance(player));
                }
            }
            assert!(closest < 3., "{start} -> {closest}");

            // Another killer gets the whole stack at the ghast.
            let mut mobs = Entities::default();
            let ghast = spawn(&mut mobs, MobSpecies::Ghast, DVec3::new(8.5, 20., 8.5));
            kill(&mut mobs, ghast, MobSpecies::Ghast, Attacker::None);
            let stack = drops(&mobs);
            assert_eq!(stack.len(), 1);
            assert!(stack[0].id == 16417 && (3..=8).contains(&stack[0].count));
            assert_eq!(mobs.list[0].homing, None);
        }
        {
            let mut mobs = Entities::default();
            let wolf = spawn(&mut mobs, MobSpecies::Wolf, DVec3::new(0.5, 7., 0.5));
            let data = &mut mobs.extra[0].original;
            data.insert(
                "HeldItem".into(),
                Tag::Compound(save_state::write_stack(ItemStack::new(18395, 1))),
            );
            data.insert(
                "Armor".into(),
                Tag::Compound(save_state::write_stack(ItemStack::new(16556, 1))),
            );
            kill(&mut mobs, wolf, MobSpecies::Wolf, Attacker::Player);
            // The killing blow wears the armor before it drops.
            let loot = drops(&mobs);
            assert_eq!(loot[0], ItemStack::new(18395, 1));
            assert_eq!((loot[1].id, loot.len()), (16556, 2));
        }
    }
}
