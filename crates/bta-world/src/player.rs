use crate::{Aabb, BlockPos, World, input::InputFrame, physics};
use bta_core::nbt::{Compound, NbtTag as Tag};
use glam::DVec3;

/// A native CarriedBlock. Keep the complete tile record so mod and item data
/// survive transfers between the player, a chunk and a storage minecart.
#[derive(Clone, Debug, PartialEq)]
pub struct HeldObject {
    pub block: u16,
    pub meta: u8,
    pub entity: Option<Tag>,
}

impl HeldObject {
    pub(crate) fn decode(tag: &Tag) -> Option<Self> {
        if !tag.get_string("type")?.eq_ignore_ascii_case("block") {
            return None;
        }
        let block = u16::try_from(tag.get_int("block")?).ok()?;
        (1..=0x3fff).contains(&block).then(|| Self {
            block,
            meta: tag.get_short("meta").unwrap_or(0) as u8,
            entity: tag.get("entity").cloned(),
        })
    }

    pub(crate) fn encode(&self) -> Tag {
        let mut fields = Compound::from([
            ("type".into(), Tag::String("block".into())),
            ("block".into(), Tag::Int(self.block.into())),
            ("meta".into(), Tag::Short(self.meta.into())),
        ]);
        if let Some(tile) = &self.entity {
            fields.insert("entity".into(), tile.clone());
        }
        Tag::Compound(fields)
    }
}
/// `Gamemodes`: the five registered 8.0.1 game modes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Gamemode {
    #[default]
    Survival,
    Creative,
    Hardcore,
    Adventure,
    Spectator,
}
impl Gamemode {
    /// `ScreenCreateWorld.GAMEMODES` order.
    pub const CREATABLE: [Self; 4] = [
        Self::Survival,
        Self::Creative,
        Self::Hardcore,
        Self::Adventure,
    ];
    /// Registry key, as saved in the player's `Gamemode` string.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Survival => "minecraft:gamemode/survival",
            Self::Creative => "minecraft:gamemode/creative",
            Self::Hardcore => "minecraft:gamemode/hardcore",
            Self::Adventure => "minecraft:gamemode/adventure",
            Self::Spectator => "minecraft:gamemode/spectator",
        }
    }
    pub fn from_id(id: &str) -> Option<Self> {
        [
            Self::Survival,
            Self::Creative,
            Self::Hardcore,
            Self::Adventure,
            Self::Spectator,
        ]
        .into_iter()
        .find(|m| m.id() == id)
    }
    /// `Gamemodes.getGamemodeByLegacyId`.
    pub const fn from_legacy(id: i32) -> Option<Self> {
        match id {
            0 => Some(Self::Survival),
            1 => Some(Self::Creative),
            2 => Some(Self::Hardcore),
            3 => Some(Self::Adventure),
            4 => Some(Self::Spectator),
            _ => None,
        }
    }
    /// `Gamemode.getLanguageKey`.
    pub const fn language_key(self) -> &'static str {
        match self {
            Self::Survival => "gamemode.survival",
            Self::Creative => "gamemode.creative",
            Self::Hardcore => "gamemode.hardcore",
            Self::Adventure => "gamemode.adventure",
            Self::Spectator => "gamemode.spectator",
        }
    }
    /// `Gamemode.hasPlayerFlight`.
    pub const fn has_player_flight(self) -> bool {
        matches!(self, Self::Creative | Self::Spectator)
    }
    /// `Gamemode.hasInvulnerablePlayer`.
    pub const fn invulnerable(self) -> bool {
        matches!(self, Self::Creative | Self::Spectator)
    }
    /// `Gamemode.canInteract`.
    pub const fn can_interact(self) -> bool {
        !matches!(self, Self::Spectator)
    }
    /// `Gamemode.hasPermaDeath`.
    pub const fn has_perma_death(self) -> bool {
        matches!(self, Self::Hardcore)
    }
    /// `Gamemode.isProperToolNeededToMine`.
    pub const fn proper_tool_needed(self) -> bool {
        matches!(self, Self::Adventure)
    }
}
#[derive(Clone, Debug)]
pub struct Player {
    pub held_object: Option<HeldObject>,
    pub position: DVec3,
    pub velocity: DVec3,
    pub yaw: f32,
    pub pitch: f32,
    pub grounded: bool,
    pub crouched: bool,
    /// `Player.gamemode` (WORLD-01..03).
    pub gamemode: Gamemode,
    pub flying: bool,
    pub flight_speed: f32,
    pub flight_smoothness: f32,
    pub score: i32,
    pub sleeping: bool,
    pub sleep_ticks: u16,
    pub sleep_pos: Option<BlockPos>,
    pub health: i32,
    pub(crate) invulnerable_ticks: u32,
    pub air_supply: i32,
    pub armor_points: i32,
    pub(crate) fire_ticks: u16,
    /// Native armor slots in head, chest, legs, boots order.
    pub armor: [Option<crate::ItemStack>; 4],
    damage_rng: bta_core::rng::JavaRandom,
    pub fall_distance: f64,
    pub stuck_in_cobweb: bool,
    pub stuck_in_spikes: bool,
    age: u64,
    pub dead: bool,
    pub walk_dist: f32,
    pub prev_walk_dist: f32,
    /// `Entity.nextStep`: the `walk_dist` mark of the next step sound.
    next_step: i32,
    pub bob_velocity: f32,
    pub prev_bob_velocity: f32,
    pub swing_progress: f32,
    pub prev_swing_progress: f32,
    pub equip_progress: f32,
    pub prev_equip_progress: f32,
    healing: std::collections::BTreeMap<u16, (i32, u8)>,
    swing_tick: u8,
    equipped: Option<(u16, i16)>,
    last_damage: i32,
}
impl Player {
    /// `getGamemode() == Gamemodes.CREATIVE`.
    pub fn creative(&self) -> bool {
        self.gamemode == Gamemode::Creative
    }
    /// Switch between Creative and Survival, as the debug toggle does.
    pub fn set_creative(&mut self, creative: bool) {
        self.gamemode = if creative {
            Gamemode::Creative
        } else {
            Gamemode::Survival
        };
    }
    pub(crate) fn swing_arm(&mut self) {
        self.swing_tick = 8;
    }
    pub fn new(position: DVec3) -> Self {
        Self {
            held_object: None,
            position,
            velocity: DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            grounded: false,
            crouched: false,
            gamemode: Gamemode::Survival,
            flying: false,
            flight_speed: 0.5,
            flight_smoothness: 0.5,
            score: 0,
            sleeping: false,
            sleep_ticks: 0,
            sleep_pos: None,
            health: 20,
            invulnerable_ticks: 0,
            air_supply: 300,
            armor_points: 0,
            fire_ticks: 0,
            armor: [None; 4],
            damage_rng: bta_core::rng::JavaRandom::new(
                position.x.to_bits() as i64 ^ position.z.to_bits() as i64,
            ),
            fall_distance: 0.,
            stuck_in_cobweb: false,
            stuck_in_spikes: false,
            age: 0,
            dead: false,
            walk_dist: 0.,
            prev_walk_dist: 0.,
            next_step: 1,
            bob_velocity: 0.,
            prev_bob_velocity: 0.,
            swing_progress: 0.,
            prev_swing_progress: 0.,
            equip_progress: 0.,
            prev_equip_progress: 0.,
            healing: Default::default(),
            swing_tick: 0,
            equipped: None,
            last_damage: 0,
        }
    }
    pub(crate) fn bounds(&self) -> Aabb {
        let p = self.position;
        Aabb {
            min_x: p.x - 0.3,
            max_x: p.x + 0.3,
            min_y: p.y,
            max_y: p.y + if self.crouched { 1.5 } else { 1.8 },
            min_z: p.z - 0.3,
            max_z: p.z + 0.3,
        }
    }
    pub fn eye(&self) -> DVec3 {
        self.position + DVec3::Y * if self.crouched { 1.32 } else { 1.62 }
    }
    pub(crate) fn look(&self) -> DVec3 {
        let (sy, cy) = f64::from(self.yaw).to_radians().sin_cos();
        let (sp, cp) = f64::from(self.pitch).to_radians().sin_cos();
        DVec3::new(-sy * cp, -sp, cy * cp)
    }
    pub(crate) fn reach(&self) -> f64 {
        if self.creative() { 6. } else { 4.5 }
    }
    pub fn underwater(&self, w: &World) -> bool {
        let eye = self.eye();
        let p = BlockPos::from_coords(eye.to_array());
        let level = w.meta(p) & 15;
        let depth = if level >= 8 { 0 } else { level };
        matches!(
            w.block(p),
            crate::ids::FLUID_WATER_STILL | crate::ids::FLUID_WATER_FLOWING
        ) && eye.y < f64::from((p.y + 1) as f32 - (f32::from(depth + 1) / 8. - 0.2))
    }
    /// Apply armor-reducible damage (for example a mob attack).
    pub(crate) fn damage(&mut self, amount: i32) {
        self.hurt_with_armor(amount, Some(0));
    }
    pub(crate) fn blast_damage(&mut self, damage: i32, knockback: DVec3) {
        let protection = self.protection(3);
        self.hurt_with_armor(damage, Some(3));
        if !self.creative() {
            self.velocity += knockback * (1. - f64::from(protection) * 0.5);
        }
    }
    pub(crate) fn refresh_armor(&mut self) {
        self.armor_points = (self.protection(0) * 20.).round() as i32;
    }
    fn protection(&self, kind: usize) -> f32 {
        self.armor
            .iter()
            .flatten()
            .filter_map(|s| crate::inventory::armor_properties(s.id))
            .map(|piece| piece.resist[kind] * piece.weight)
            .sum()
    }
    fn hurt(&mut self, amount: i32) {
        self.hurt_with_armor(amount, None);
    }
    fn hurt_with_armor(&mut self, amount: i32, kind: Option<usize>) {
        if self.dead || self.gamemode.invulnerable() || amount <= 0 {
            return;
        }
        let actual = if self.invulnerable_ticks > 10 {
            (amount - self.last_damage).max(0)
        } else {
            self.invulnerable_ticks = 20;
            amount
        };
        if actual > 0 {
            self.last_damage = amount;
            let reduced = if let Some(kind) = kind {
                let scaled = actual as f32 * (1. - self.protection(kind)).max(0.01);
                let reduced = if self.damage_rng.next_float() > 0.5 {
                    scaled.floor()
                } else {
                    scaled.ceil()
                } as i32;
                let wear = ((actual - reduced + 3) / 4) as i16;
                for slot in &mut self.armor {
                    if let Some(s) = slot
                        && let Some(piece) = crate::inventory::armor_properties(s.id)
                    {
                        s.meta = s.meta.saturating_add(wear);
                        if s.meta > piece.durability {
                            *slot = None;
                        }
                    }
                }
                self.refresh_armor();
                reduced
            } else {
                actual
            };
            self.health = self.health.saturating_sub(reduced).max(0);
            self.dead = self.health == 0;
        }
    }
    pub(crate) fn remaining_healing(&self) -> i32 {
        self.queued_healing()
    }
    pub fn queued_healing(&self) -> i32 {
        self.healing.values().map(|&(hp, _)| hp).sum()
    }
    pub(crate) fn eat_food(&mut self, id: u16, instant: bool) {
        let hp = crate::inventory::food_healing(id);
        if instant || crate::inventory::ticks_per_heal(id) == 0 {
            self.heal(hp);
        } else {
            self.healing.entry(id).or_default().0 += hp;
        }
    }
    pub(crate) fn heal(&mut self, hp: i32) {
        if !self.dead && hp > 0 {
            self.health = self.health.saturating_add(hp).min(20);
            self.invulnerable_ticks = 10;
        }
    }
    pub(crate) fn update_equip(&mut self, held: Option<crate::ItemStack>) {
        let held = held.map(|s| (s.id, s.meta));
        self.prev_equip_progress = self.equip_progress;
        let target = if held == self.equipped { 1.0 } else { 0.0 };
        self.equip_progress += (target - self.equip_progress).clamp(-0.4, 0.4);
        if self.equip_progress < 0.1 {
            self.equipped = held;
        }
    }
    /// `Entity.move`'s walk accounting after a move by `moved`, for an entity that
    /// is neither sneaking nor riding: `walkDist` grows by 0.6 per horizontal block
    /// and a step sounds each time it passes `nextStep` by a whole unit while a
    /// block is underfoot. Returns that block for the step sound.
    pub(crate) fn advance_steps(
        &mut self,
        w: &World,
        override_step_sound: impl Fn(u16) -> bool,
        moved: DVec3,
    ) -> Option<(BlockPos, u16)> {
        physics::advance_steps(
            &mut self.walk_dist,
            &mut self.next_step,
            w,
            override_step_sound,
            self.position,
            moved,
            !self.dead,
        )
    }
    pub fn tick(&mut self, w: &World, input: &InputFrame) {
        self.prev_walk_dist = self.walk_dist;
        self.prev_bob_velocity = self.bob_velocity;
        self.prev_swing_progress = self.swing_progress;
        self.invulnerable_ticks = self.invulnerable_ticks.saturating_sub(1);
        if self.dead {
            return;
        }
        if input.attack_held && self.swing_tick == 0 {
            self.swing_tick = 8;
        }
        self.swing_progress = if self.swing_tick > 0 {
            self.swing_tick -= 1;
            (7 - self.swing_tick) as f32 / 8.
        } else {
            0.
        };
        let mut recovered = 0;
        self.healing.retain(|&id, (hp, ticks)| {
            *ticks += 1;
            if *ticks >= crate::inventory::ticks_per_heal(id) {
                *hp -= 1;
                *ticks = 0;
                recovered += 1;
            }
            *hp > 0
        });
        self.heal(recovered);
        self.age = self.age.wrapping_add(1);
        let old = self.position;
        self.move_player(w, input);
        let moved = self.position - old;
        let speed = if self.grounded {
            self.velocity.x.hypot(self.velocity.z).min(0.1) as f32
        } else {
            0.
        };
        self.bob_velocity += (speed - self.bob_velocity) * 0.4;
        let feet = BlockPos::from_coords(self.position.to_array());
        let fluid = w.block(feet);
        if self.creative() || physics::is_on_ladder(w, self.position) || w.blocks.is_liquid(fluid) {
            self.fall_distance = 0.;
        } else {
            if self.grounded {
                self.hurt_with_armor((self.fall_distance - 3.).ceil() as i32, Some(1));
                self.fall_distance = 0.;
            } else if moved.y < 0. {
                self.fall_distance = f64::from(self.fall_distance as f32 - moved.y as f32);
            }
        }
        if matches!(
            fluid,
            crate::ids::FLUID_LAVA_FLOWING | crate::ids::FLUID_LAVA_STILL
        ) {
            self.hurt_with_armor(4, Some(2));
            self.fire_ticks = 600;
        } else if fluid == crate::ids::FIRE {
            self.hurt_with_armor(1, Some(2));
            self.fire_ticks = 300;
        } else if matches!(
            fluid,
            crate::ids::FLUID_WATER_FLOWING | crate::ids::FLUID_WATER_STILL
        ) {
            self.fire_ticks = 0;
        } else if self.fire_ticks > 0 {
            if self.fire_ticks.is_multiple_of(20) {
                self.hurt_with_armor(1, Some(2));
            }
            self.fire_ticks -= 1;
        }
        let eye = BlockPos::from_coords(self.eye().to_array());
        if w.blocks.is_opaque(w.block(eye)) {
            self.hurt(1);
        }
        let b = self.bounds();
        for x in b.min_x.floor() as i32..=b.max_x.floor() as i32 {
            for z in b.min_z.floor() as i32..=b.max_z.floor() as i32 {
                if (b.min_y.floor() as i32..=b.max_y.floor() as i32)
                    .any(|y| w.block(BlockPos { x, y, z }) == crate::ids::CACTUS)
                {
                    self.damage(1);
                }
            }
        }
        if !self.flying {
            let min = DVec3::new(b.min_x, b.min_y, b.min_z) + 0.001;
            let max = DVec3::new(b.max_x, b.max_y, b.max_z) - 0.001;
            for y in min.y.floor() as i32..=max.y.floor() as i32 {
                for z in min.z.floor() as i32..=max.z.floor() as i32 {
                    for x in min.x.floor() as i32..=max.x.floor() as i32 {
                        let p = BlockPos { x, y, z };
                        match w.block(p) {
                            810 => {
                                self.velocity.x *= 0.4;
                                self.velocity.z *= 0.4;
                            }
                            620 => {
                                self.stuck_in_cobweb = true;
                                self.fall_distance = 0.;
                            }
                            550 if w.meta(p) & 1 == 0 => {
                                let (period, damage) = if self.crouched {
                                    self.velocity.y = 0.;
                                    (20, 1)
                                } else {
                                    self.stuck_in_spikes = true;
                                    (10, 2)
                                };
                                if self.age.is_multiple_of(period) {
                                    self.damage(damage);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        if !self.creative() && self.underwater(w) {
            self.air_supply -= 1;
            if self.air_supply <= -20 {
                self.air_supply = 0;
                self.hurt(2);
            }
        } else {
            self.air_supply = 300;
        }
        if self.position.y < -64. {
            self.hurt(4);
        }
    }
    fn move_player(&mut self, w: &World, input: &InputFrame) {
        self.yaw = (input.yaw.unwrap_or(self.yaw) + input.look_delta[0]).rem_euclid(360.);
        self.pitch = (input.pitch.unwrap_or(self.pitch) + input.look_delta[1]).clamp(-90., 90.);
        let mut standing = self.bounds();
        standing.max_y = standing.min_y + 1.8;
        self.crouched = input.sneak && !self.flying
            || self.crouched && !physics::obstacles(w, standing).is_empty();
        let p = self.position;
        let block_at = |dy: f64| BlockPos::from_coords([p.x, p.y + dy, p.z]);
        let fluid = w.block(block_at(0.1));
        let wet = w.blocks.is_liquid(fluid);
        if !self.flying {
            self.velocity += w.water_current(block_at(0.1));
        }
        let friction: f32 = if self.grounded {
            0.91 * w.blocks.friction(w.block(block_at(-0.01)))
        } else {
            0.91
        };
        let v = self.flight_speed.clamp(0., 5.);
        let s = self.flight_smoothness.clamp(0., 1.);
        let lerp = |a: f32, b: f32| a + (b - a) * s;
        let speed = if self.flying {
            2. * v * lerp(0.5, 0.1)
        } else if wet {
            0.02
        } else if self.grounded {
            0.1 * (0.1627714 / (friction * friction * friction))
        } else {
            0.02
        };
        let speed = if input.sprint && !self.crouched && !wet && !self.flying {
            speed * 1.3
        } else {
            speed
        };
        let scale = if self.crouched { 0.3 * 0.98 } else { 0.98 };
        let (s, f) = (
            input.strafe.clamp(-1., 1.) * scale,
            input.forward.clamp(-1., 1.) * scale,
        );
        let len = (s * s + f * f).sqrt();
        let angle = self.yaw * std::f32::consts::PI / 180.;
        let (sin, cos) = (
            crate::math::trig(angle, false),
            crate::math::trig(angle, true),
        );
        if len >= 0.01 {
            let factor = speed / len.max(1.);
            let (s, f) = (s * factor, f * factor);
            self.velocity.x += f64::from(s * cos - f * sin);
            self.velocity.z += f64::from(f * cos + s * sin);
        }
        if self.flying {
            let vertical = if v == 0. { 0. } else { 0.25 + 0.5 * (v - 0.25) };
            self.velocity.y += f64::from(
                (i32::from(input.jump) - i32::from(input.sneak)) as f32
                    * 4.
                    * lerp(0.3, 0.15)
                    * vertical,
            );
            self.position += self.velocity;
            let drag = f64::from(lerp(0.5, 0.91));
            self.velocity *= DVec3::new(drag, f64::from(lerp(0.4, 0.6)), drag);
            self.grounded = false;
            return;
        }
        if input.jump {
            if wet {
                self.velocity.y += 0.04;
            } else if self.grounded {
                self.velocity.y = 0.42;
                if input.sprint {
                    self.velocity.x -= f64::from(sin * 0.2);
                    self.velocity.z += f64::from(cos * 0.2);
                }
            }
        }
        if self.grounded && self.crouched {
            let body = self.bounds();
            for axes in [(true, false), (false, true), (true, true)] {
                let mut x = if axes.0 { self.velocity.x } else { 0. };
                let mut z = if axes.1 { self.velocity.z } else { 0. };
                while (!axes.0 || x != 0.)
                    && (!axes.1 || z != 0.)
                    && physics::obstacles(w, body.offset(x, -1., z)).is_empty()
                {
                    x = x.signum() * (x.abs() - 0.05).max(0.);
                    z = z.signum() * (z.abs() - 0.05).max(0.);
                }
                if axes.0 {
                    self.velocity.x = x;
                }
                if axes.1 {
                    self.velocity.z = z;
                }
            }
        }
        if physics::is_on_ladder(w, self.position) {
            let max = f64::from(0.15f32);
            self.velocity.x = self.velocity.x.clamp(-max, max);
            self.velocity.z = self.velocity.z.clamp(-max, max);
            self.velocity.y = self.velocity.y.max(if self.crouched { 0. } else { -0.25 });
            self.fall_distance = 0.;
        }
        let mut delta = self.velocity;
        if std::mem::take(&mut self.stuck_in_cobweb) {
            delta *= DVec3::new(0.25, 0.05, 0.25);
            self.velocity = DVec3::ZERO;
        }
        if std::mem::take(&mut self.stuck_in_spikes) {
            delta *= DVec3::new(0.25, 1., 0.25);
            self.velocity = DVec3::ZERO;
        }
        let old_y = self.position.y;
        let movement = physics::move_body(w, self.bounds(), delta, self.grounded, 0.5);
        self.position += movement.delta;
        self.grounded = movement.grounded;
        let horiz_collided = movement.delta.x != delta.x || movement.delta.z != delta.z;
        for i in 0..3 {
            if movement.delta[i] != self.velocity[i] {
                self.velocity[i] = 0.;
            }
        }
        if (input.jump || horiz_collided) && physics::is_on_ladder(w, self.position) {
            self.velocity.y = 0.25;
        }
        if wet {
            self.velocity *= if matches!(
                fluid,
                crate::ids::FLUID_LAVA_STILL | crate::ids::FLUID_LAVA_FLOWING
            ) {
                0.5
            } else {
                0.8
            };
            self.velocity.y -= 0.02;
            // Java `Mob.moveEntityWithHeading`: pop out of water/lava onto a 1-block shore.
            if horiz_collided
                && physics::is_free(
                    w,
                    self.bounds().offset(
                        self.velocity.x,
                        self.velocity.y + 0.6 - self.position.y + old_y,
                        self.velocity.z,
                    ),
                )
            {
                self.velocity.y = 0.3;
            }
        } else {
            self.velocity.x *= f64::from(friction);
            self.velocity.z *= f64::from(friction);
            self.velocity.y = (self.velocity.y - 0.08) * 0.98;
        }
    }
}
