use crate::{
    Aabb, BlockPos, World,
    entities::{DamageType, MobSpecies},
    ids::{BOULDER_MAGMATIC, BOULDER_SULFURIC, BRIMTHAW, ICE_SKATES, MAGMA},
    input::InputFrame,
    physics,
};
use bta_core::nbt::{Compound, NbtTag as Tag};
use glam::DVec3;

pub(crate) mod liquid;
use liquid::Liquid;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Travel {
    Normal,
    Boat,
    Stationary,
}

const SPIKES: u16 = 550;

// Entity.isInWall samples eight corners. Collapse duplicate block coordinates
// when both ends of an axis fall in the same cell.
pub(crate) fn head_in_wall(world: &World, head: DVec3, width: f32) -> bool {
    let side = f64::from(width * 0.45);
    let offset = DVec3::new(side, f64::from(0.05_f32), side);
    let lo = BlockPos::from_coords((head - offset).to_array());
    let hi = BlockPos::from_coords((head + offset).to_array());
    let ends = |a, b| std::iter::once(a).chain((a != b).then_some(b));
    for z in ends(lo.z, hi.z) {
        for y in lo.y..=hi.y {
            for x in ends(lo.x, hi.x) {
                let pos = BlockPos { x, y, z };
                let id = world.block(pos);
                if id == 0 {
                    continue;
                }
                // Dirt paths, farmland, permaice and conduits override BlockLogic.
                let meta = if crate::block_props::is_slab(id) {
                    world.meta(pos)
                } else {
                    0
                };
                if matches!(id, 210 | 700 | 731 | 824) || world.blocks.is_normal_cube(id, meta) {
                    return true;
                }
            }
        }
    }
    false
}

pub(crate) fn fire_touches(world: &World, p: BlockPos, body: Aabb) -> bool {
    let id = world.block(p);
    if !matches!(id, crate::ids::FIRE | 633 | 634) {
        return false;
    }
    let bounds = physics::selection_bounds_at(world, p, id, world.meta(p));
    body.min_x <= bounds.max_x
        && body.max_x >= bounds.min_x
        && body.min_y <= bounds.max_y
        && body.max_y >= bounds.min_y
        && body.min_z <= bounds.max_z
        && body.max_z >= bounds.min_z
}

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
        let mut entity = tag.get("entity").cloned();
        if let Some(Tag::Compound(fields)) = &mut entity {
            crate::legacy_items::convert_basket(fields);
        }
        (1..=0x3fff).contains(&block).then(|| Self {
            block,
            meta: tag.get_short("meta").unwrap_or(0) as u8,
            entity,
        })
    }

    pub(crate) fn encode(&self) -> Tag {
        let mut fields = Compound::from([
            ("type".into(), Tag::String("block".into())),
            ("block".into(), Tag::Int(self.block.into())),
            ("meta".into(), Tag::Short(self.meta.into())),
        ]);
        if let Some(tile) = &self.entity {
            let mut tile = tile.clone();
            crate::containers::strip_tile_state(&mut tile);
            fields.insert("entity".into(), tile);
        }
        Tag::Compound(fields)
    }
}
/// The attacker that `Player.hurt` receives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Assailant {
    /// Dispatcher key, for the encounter statistics.
    pub key: &'static str,
    pub at: DVec3,
    /// A `MobMonster` or `ProjectileArrow`, whose damage follows the difficulty.
    pub scaled: bool,
}

impl Assailant {
    pub(crate) fn mob(species: MobSpecies, at: DVec3) -> Self {
        Self {
            key: species.key(),
            at,
            scaled: species.is_monster(),
        }
    }
    pub(crate) fn player(at: DVec3) -> Self {
        Self {
            key: "minecraft:player",
            at,
            scaled: false,
        }
    }
}

/// Statistic callbacks `Player` raises that only the owning `Sim` can store
/// (STAT-20, STAT-15). The `Sim` drains them each tick.
#[derive(Clone, Debug, Default)]
pub(crate) struct StatEvents {
    /// `Player.jump`: one per jump.
    pub jumps: u32,
    /// `Player.hurt`: the damage argument of every call that got past the
    /// early returns, before armour and the invulnerability window.
    pub damage_taken: i64,
    /// `MobZombiePig.tick`: twenty pigmen target the player.
    pub most_wanted: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct MovementStats {
    pub delta: DVec3,
    pub water: bool,
    pub acid: bool,
    pub submerged: bool,
    pub climbing: bool,
    pub landed: f64,
}

/// `Gamemodes`: the five registered 8.0.1 game modes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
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
    /// ArgumentTypeGameMode accepts both namespaced registry paths and legacy IDs.
    pub fn from_argument(value: &str) -> Option<Self> {
        let (namespace, path) = value.split_once(':').unwrap_or(("minecraft", value));
        let short = path.strip_prefix("gamemode/").unwrap_or(path);
        Self::from_id(&format!("{namespace}:gamemode/{short}"))
            .or_else(|| value.parse().ok().and_then(Self::from_legacy))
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
    /// `Gamemode.hasBlockConsumption`. Creative and Spectator keep the stack.
    pub const fn has_block_consumption(self) -> bool {
        matches!(self, Self::Survival | Self::Hardcore | Self::Adventure)
    }
    /// `Gamemode.hasPlayerFlight`.
    pub const fn has_player_flight(self) -> bool {
        matches!(self, Self::Creative | Self::Spectator)
    }
    pub const fn has_instant_portal_travel(self) -> bool {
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
    pub(crate) push: crate::entities::Push,
    pub held_object: Option<HeldObject>,
    pub position: DVec3,
    pub velocity: DVec3,
    pub yaw: f32,
    pub pitch: f32,
    pub grounded: bool,
    pub crouched: bool,
    pub(crate) dwarf: bool,
    /// `Player.gamemode` (WORLD-01..03).
    pub gamemode: Gamemode,
    pub flying: bool,
    pub flight_speed: f32,
    pub flight_smoothness: f32,
    pub score: i32,
    pub sleeping: bool,
    pub sleep_ticks: u16,
    pub sleep_pos: Option<BlockPos>,
    /// `Player.hurt` reached a sleeper; the `Sim` runs `wakeUpPlayer`.
    pub(crate) startled: bool,
    pub health: i32,
    pub(crate) invulnerable_ticks: u32,
    /// `Mob.prevHealth`: the health before the last fresh hit (HUD-03).
    pub prev_health: i32,
    /// `Entity.tickCount`, counted from when the player joined.
    pub(crate) tick_count: u32,
    /// `Entity.isSprinting()`, driven by `PlayerLocal.onLivingUpdate`.
    pub sprinting: bool,
    /// The `allowSprinting` game rule, set by the simulation each tick.
    pub(crate) allow_sprinting: bool,
    sprint_timer: u8,
    /// `PlayerInput.moveForward` from the previous tick.
    last_move_forward: f32,
    /// `Player.speed` includes the sprint bonus from the end of the previous tick.
    sprint_speed: bool,
    horizontal_collision: bool,
    pub air_supply: i32,
    pub armor_points: i32,
    pub(crate) fire_ticks: u16,
    pub(crate) sulfuric_fire: bool,
    /// `Entity.maxFireTicks`: the burn length last set, for the fire bar.
    max_fire_ticks: u16,
    fire_seen: u16,
    fire_contact_delay: u8,
    acid_exit_ticks: u8,
    acid_intensity: u8,
    acid_drain: u8,
    pub(crate) acid_wear: u8,
    skating: bool,
    last_skate_strafe: f32,
    /// Native armor slots in head, chest, legs, boots order.
    pub armor: [Option<crate::ItemStack>; 4],
    last_armor_items: [Option<u16>; 4],
    damage_rng: bta_core::rng::JavaRandom,
    pub fall_distance: f64,
    pub(crate) movement_stats: MovementStats,
    pub(crate) stat_events: StatEvents,
    pub stuck_in_cobweb: bool,
    pub stuck_in_spikes: bool,
    age: u64,
    pub dead: bool,
    /// A lethal baseTick can advance deathTime before the next Player.setupScale.
    pub(crate) death_time: u8,
    pub(crate) hurt_time: u8,
    death_size: bool,
    pub(crate) death_message: Option<&'static str>,
    pub(crate) pending_hurt_sound: Option<(DVec3, bool)>,
    pub walk_dist: f32,
    pub prev_walk_dist: f32,
    /// `Entity.nextStep`: the `walk_dist` mark of the next step sound.
    next_step: i32,
    pub bob_velocity: f32,
    pub prev_bob_velocity: f32,
    pub bob_pitch: f32,
    pub prev_bob_pitch: f32,
    pub swing_progress: f32,
    pub prev_swing_progress: f32,
    pub equip_progress: f32,
    pub prev_equip_progress: f32,
    healing: std::collections::BTreeMap<u16, (i32, u8)>,
    swing_tick: u8,
    equipped: Option<(u16, i16)>,
    /// `ItemRenderer.lastSlot`.
    equipped_slot: usize,
    last_damage: i32,
    /// Entity dispatcher IDs received during entity ticks, before Sim updates stats.
    pub(crate) encounters: Vec<&'static str>,
}
impl Player {
    pub(crate) fn death_puffs(&mut self) -> impl Iterator<Item = crate::sim::ParticleEvent> + '_ {
        let pos = self.position;
        let height = self.height();
        let width = if self.sleeping || self.death_size {
            0.2f32
        } else {
            0.6
        };
        let rng = &mut self.damage_rng;
        (0..20).map(move |_| {
            let velocity = DVec3::new(
                rng.next_gaussian(),
                rng.next_gaussian(),
                rng.next_gaussian(),
            ) * 0.02;
            let position = pos
                + DVec3::new(
                    f64::from(rng.next_float() * width * 2. - width),
                    f64::from(rng.next_float() * height),
                    f64::from(rng.next_float() * width * 2. - width),
                );
            crate::sim::ParticleEvent {
                position,
                kind: crate::sim::ParticleKind::DeathPuff { velocity },
            }
        })
    }
    pub(crate) fn saved_fire(&self) -> i16 {
        if self.fire_ticks > 0 {
            self.fire_ticks.min(i16::MAX as u16) as i16
        } else {
            -i16::from(self.fire_contact_delay)
        }
    }
    pub(crate) fn restore_fire(&mut self, ticks: i16) {
        self.fire_ticks = ticks.max(0) as u16;
        self.fire_contact_delay = ticks.saturating_neg().clamp(0, 20) as u8;
        self.max_fire_ticks = self.fire_ticks;
        self.fire_seen = self.fire_ticks;
    }
    /// Entity.isOnFire for the local player overlay.
    pub fn is_burning(&self) -> bool {
        self.fire_ticks > 0 && !self.gamemode.invulnerable() && !self.dead
    }

    pub fn uses_sulfuric_fire_overlay(&self) -> bool {
        self.is_burning() && self.sulfuric_fire
    }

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
    /// `Player.swingItem`: restart the swing at progress index `-1`.
    pub(crate) fn swing_arm(&mut self) {
        self.swing_tick = 8;
    }
    /// `Player.updateAI`: advance `swingProgressInt` and write `swingProgress`.
    pub(crate) fn advance_swing(&mut self) {
        self.swing_progress = if self.swing_tick > 0 {
            self.swing_tick -= 1;
            (7 - self.swing_tick) as f32 / 8.
        } else {
            0.
        };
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
            dwarf: false,
            gamemode: Gamemode::Survival,
            flying: false,
            flight_speed: 0.5,
            flight_smoothness: 0.5,
            score: 0,
            sleeping: false,
            sleep_ticks: 0,
            sleep_pos: None,
            startled: false,
            health: 20,
            invulnerable_ticks: 0,
            prev_health: 0,
            tick_count: 0,
            push: Default::default(),
            sprinting: false,
            allow_sprinting: false,
            sprint_timer: 0,
            last_move_forward: 0.,
            sprint_speed: false,
            horizontal_collision: false,
            air_supply: 300,
            armor_points: 0,
            fire_ticks: 0,
            sulfuric_fire: false,
            max_fire_ticks: 0,
            fire_seen: 0,
            fire_contact_delay: 0,
            acid_exit_ticks: 0,
            acid_intensity: 0,
            acid_drain: 0,
            acid_wear: 0,
            skating: false,
            last_skate_strafe: 0.,
            armor: [None; 4],
            last_armor_items: [None; 4],
            damage_rng: bta_core::rng::JavaRandom::new(
                position.x.to_bits() as i64 ^ position.z.to_bits() as i64,
            ),
            fall_distance: 0.,
            movement_stats: MovementStats::default(),
            stat_events: StatEvents::default(),
            stuck_in_cobweb: false,
            stuck_in_spikes: false,
            age: 0,
            dead: false,
            death_time: 0,
            hurt_time: 0,
            death_size: false,
            death_message: None,
            pending_hurt_sound: None,
            walk_dist: 0.,
            prev_walk_dist: 0.,
            next_step: 1,
            bob_velocity: 0.,
            prev_bob_velocity: 0.,
            bob_pitch: 0.,
            prev_bob_pitch: 0.,
            swing_progress: 0.,
            prev_swing_progress: 0.,
            equip_progress: 0.,
            prev_equip_progress: 0.,
            healing: Default::default(),
            swing_tick: 0,
            equipped: None,
            equipped_slot: 0,
            last_damage: 0,
            encounters: Vec::new(),
        }
    }
    // Player.setupScale stores dimensions as floats before Entity.setBounds.
    pub(crate) fn height(&self) -> f32 {
        if self.sleeping || self.death_size {
            return 0.2;
        }
        match (self.dwarf, self.crouched) {
            (true, true) => 0.5,
            (true, false) => 0.8,
            (false, true) => 1.5,
            (false, false) => 1.8,
        }
    }
    pub(crate) fn riding_height(&self) -> f64 {
        if self.dwarf { 0.05 } else { -0.5 }
    }
    pub(crate) fn bounds(&self) -> Aabb {
        let p = self.position;
        let radius = f64::from(if self.sleeping || self.death_size {
            0.1f32
        } else {
            0.3f32
        });
        Aabb {
            min_x: p.x - radius,
            max_x: p.x + radius,
            min_y: p.y,
            max_y: p.y + f64::from(self.height()),
            min_z: p.z - radius,
            max_z: p.z + radius,
        }
    }
    pub fn eye(&self) -> DVec3 {
        self.position + DVec3::Y * f64::from(self.height() - 0.18)
    }
    pub fn look(&self) -> DVec3 {
        let (sy, cy) = f64::from(self.yaw).to_radians().sin_cos();
        let (sp, cp) = f64::from(self.pitch).to_radians().sin_cos();
        DVec3::new(-sy * cp, -sp, cy * cp)
    }
    pub(crate) fn reach(&self) -> f64 {
        match self.gamemode {
            Gamemode::Spectator => 5000.,
            Gamemode::Creative => 6.,
            _ => 4.5,
        }
    }
    pub fn underwater(&self, w: &World) -> bool {
        self.head_liquid(w) == Some(Liquid::Water)
    }

    pub fn is_skating(&self) -> bool {
        self.skating
    }
    /// Test body contact against the water surface without applying a current.
    pub fn touches_water(&self, w: &World) -> bool {
        liquid::water_contact(w, self.bounds(), false).0
    }

    pub(crate) fn head_in_water_or_acid(&self, w: &World) -> bool {
        matches!(self.head_liquid(w), Some(Liquid::Water | Liquid::Acid))
    }

    fn head_liquid(&self, w: &World) -> Option<Liquid> {
        let eye = self.eye();
        let p = BlockPos::from_coords(eye.to_array());
        let surface = (p.y + 1) as f32 - (liquid::height_fraction(w.meta(p)) - 0.2);
        Liquid::of(w.block(p)).filter(|_| eye.y < f64::from(surface))
    }
    #[cfg(test)]
    pub(crate) fn damage(&mut self, amount: i32) -> bool {
        self.hurt(2, amount, DamageType::Combat, None)
    }
    /// `Player.hurt(attacker, damage, type)`. Returns whether the hit was accepted.
    pub(crate) fn hurt(
        &mut self,
        difficulty: i32,
        mut amount: i32,
        kind: DamageType,
        by: Option<Assailant>,
    ) -> bool {
        if self.health <= 0 || self.dead || self.gamemode.invulnerable() {
            return false;
        }
        self.startled |= self.sleeping;
        if by.is_some_and(|by| by.scaled) {
            amount = match difficulty {
                0 => 0,
                1 => amount / 3 + 1,
                3 => amount * 3 / 2,
                _ => amount,
            };
        }
        // Snowmen throw harmless snowballs that still count and push.
        if amount == 0 && by.is_none_or(|by| by.key != MobSpecies::Snowman.key()) {
            return false;
        }
        // Both statistics count before Mob.hurt looks at the flash window.
        self.stat_events.damage_taken += i64::from(amount);
        self.encounters.extend(by.map(|by| by.key));
        let fresh = self.invulnerable_ticks <= 10;
        if !fresh && amount <= self.last_damage {
            return false;
        }
        let died = if amount == 0 {
            self.invulnerable_ticks = 20;
            self.prev_health = self.health;
            self.last_damage = 0;
            false
        } else {
            self.hurt_with_armor(amount, kind.resist_index())
        };
        if fresh && let Some(by) = by {
            self.knock_back(by.at);
        }
        if died {
            // Player.getDeathMessageKey tests MobZombie before its subclasses.
            self.death_message = Some(match by.map(|a| a.key) {
                Some("minecraft:zombie" | "minecraft:zombie_armored" | "minecraft:giant") => {
                    "messages.death.player.killed_by.zombie"
                }
                Some("minecraft:zombie_pigman") => "messages.death.player.killed_by.zombie_pig",
                Some("minecraft:creeper") => "messages.death.player.killed_by.creeper",
                Some("minecraft:skeleton") => "messages.death.player.killed_by.skeleton",
                Some("minecraft:spider") => "messages.death.player.killed_by.spider",
                Some("minecraft:ghast" | "minecraft:fireball") => {
                    "messages.death.player.killed_by.ghast"
                }
                Some("minecraft:slime") => "messages.death.player.killed_by.slime",
                Some("minecraft:wolf") => "messages.death.player.killed_by.wolf",
                Some("minecraft:pig") => "messages.death.player.killed_by.pig",
                Some("minecraft:arrow_golden") => "messages.death.player.killed_by.arrow_golden",
                Some("minecraft:arrow" | "minecraft:arrow_purple" | "minecraft:arrow_flaming") => {
                    "messages.death.player.killed_by.arrow"
                }
                _ => "messages.death.player.generic",
            });
            self.begin_death(by.map(|by| by.at), fresh);
        }
        true
    }
    /// `Mob.knockBack`: half the old motion, plus 0.4 away from and above `from`.
    fn knock_back(&mut self, from: DVec3) {
        let (mut dx, mut dz) = (from.x - self.position.x, from.z - self.position.z);
        while dx * dx + dz * dz < 1e-4 {
            dx = (self.damage_rng.next_double() - self.damage_rng.next_double()) * 0.01;
            dz = (self.damage_rng.next_double() - self.damage_rng.next_double()) * 0.01;
        }
        const FORCE: f64 = 0.4f32 as f64;
        let length = f64::from((dx * dx + dz * dz).sqrt() as f32);
        self.velocity *= 0.5;
        self.velocity.x -= dx / length * FORCE;
        self.velocity.y = (self.velocity.y + FORCE).min(FORCE);
        self.velocity.z -= dz / length * FORCE;
    }
    /// The player's share of `Explosion.damageEntities`: the hit, then a fling that
    /// also moves players who take no damage.
    pub(crate) fn blast(
        &mut self,
        difficulty: i32,
        damage: i32,
        push: DVec3,
        by: Option<Assailant>,
    ) {
        self.hurt(difficulty, damage, DamageType::Blast, by);
        if self.gamemode != crate::Gamemode::Spectator {
            // Only cannonballs include their own shooter in the query.
            let reduced = if by.is_some_and(|a| a.key == "minecraft:player") {
                1.
            } else {
                1. - self.protection(3) / 2.
            };
            self.fall_distance = 0.;
            self.push
                .fling(&mut self.velocity, push * f64::from(reduced));
        }
    }
    pub(crate) fn refresh_armor(&mut self) {
        self.armor_points = (self.protection(0) * 20.).round() as i32;
    }
    pub(crate) fn armor_items_changed(&mut self) -> bool {
        let items = self.armor.map(|stack| stack.map(|item| item.id));
        std::mem::replace(&mut self.last_armor_items, items) != items
    }
    fn protection(&self, kind: usize) -> f32 {
        self.armor
            .iter()
            .flatten()
            .filter_map(|s| crate::inventory::armor_properties(s.id))
            .map(|piece| piece.resist[kind] * piece.weight)
            .sum()
    }
    fn hurt_in_environment(&mut self, w: &World, amount: i32, armor_kind: Option<usize>) {
        // Player.hurt wakes before armor and hurt cooldown are evaluated.
        self.startled |= self.sleeping && !self.gamemode.invulnerable() && !self.dead;
        if !self.dead && !self.gamemode.invulnerable() && amount > 0 {
            self.stat_events.damage_taken += i64::from(amount);
        }
        if self.hurt_with_armor(amount, armor_kind) {
            // Mob.onDeath chooses the message before Player.onDeath shrinks the body.
            self.death_message = Some(self.environment_death_key(w));
            self.begin_death(None, false);
        }
    }
    /// `Entity.thunderHit`: five fire damage, then one step towards burning.
    pub(crate) fn thunder_hit(&mut self, w: &World) {
        self.hurt_in_environment(w, 5, Some(2));
        if self.fire_ticks > 0 {
            self.fire_ticks = self.fire_ticks.saturating_add(1);
        } else if self.fire_contact_delay > 0 {
            self.fire_contact_delay -= 1;
            if self.fire_contact_delay == 0 {
                self.fire_ticks = 300;
            }
        } else {
            self.fire_ticks = 1;
        }
    }
    fn environment_death_key(&self, w: &World) -> &'static str {
        let body = self.bounds();
        let feet = BlockPos::from_coords(self.position.to_array());
        if Liquid::Lava.touches(w, body) {
            "messages.death.player.lava"
        } else if Liquid::Acid.touches(w, body) {
            "messages.death.player.acid"
        } else if w.block(feet) == SPIKES {
            "messages.death.player.spikes"
        } else if self.fall_distance > 0. {
            "messages.death.player.fall"
        } else if self.air_supply <= 0 {
            "messages.death.player.drowned"
        } else if self.fire_ticks > 0 {
            "messages.death.player.fire"
        } else {
            "messages.death.player.generic"
        }
    }

    pub fn death_ticks(&self) -> Option<u8> {
        self.dead.then_some(self.death_time)
    }

    pub(crate) fn revive(&mut self) {
        self.dead = false;
        self.death_size = false;
        self.death_time = 0;
    }

    /// Player.onDeath replaces the ordinary damage knockback before any
    /// additional push from Explosion.doExplosionA is applied.
    pub(crate) fn begin_death(&mut self, attacker: Option<DVec3>, fresh: bool) {
        if self.death_size || self.death_time != 0 {
            return;
        }
        self.death_size = true;
        self.velocity = DVec3::new(0., 0.1, 0.);
        let Some(source) = attacker else { return };
        // Mob.hurt clears attackedAtYaw on stronger hits within the cooldown.
        let attacked_yaw = if fresh {
            let mut dx = source.x - self.position.x;
            let mut dz = source.z - self.position.z;
            while dx * dx + dz * dz < 1e-4 {
                dx = (self.damage_rng.next_double() - self.damage_rng.next_double()) * 0.01;
                dz = (self.damage_rng.next_double() - self.damage_rng.next_double()) * 0.01;
            }
            (dz.atan2(dx) * 180. / std::f64::consts::PI) as f32 - self.yaw
        } else {
            0.
        };
        let angle = (attacked_yaw + self.yaw) * std::f32::consts::PI / 180.;
        self.velocity.x = f64::from(-crate::math::trig(angle, true) * 0.1);
        self.velocity.z = f64::from(-crate::math::trig(angle, false) * 0.1);
    }

    /// Returns true on the transition to death.
    fn hurt_with_armor(&mut self, amount: i32, kind: Option<usize>) -> bool {
        if self.dead || self.gamemode.invulnerable() || amount <= 0 {
            return false;
        }
        let fresh_hit = self.invulnerable_ticks <= 10;
        let actual = if !fresh_hit {
            (amount - self.last_damage).max(0)
        } else {
            self.invulnerable_ticks = 20;
            self.prev_health = self.health;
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
            if fresh_hit {
                self.hurt_time = 10;
                self.pending_hurt_sound = Some((self.position, self.dead));
            }
        }
        self.dead
    }
    /// `Mob.heartsFlashTime`.
    pub fn hearts_flash_time(&self) -> u32 {
        self.invulnerable_ticks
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

    pub(crate) fn eat_bucket_food(&mut self, id: u16, milk: bool, instant: bool) {
        if self.dead {
            return;
        }
        if milk {
            self.invulnerable_ticks = 10;
        } else if instant {
            self.heal(15);
        } else {
            self.healing.entry(id).or_default().0 += 15;
        }
    }
    pub(crate) fn heal(&mut self, hp: i32) {
        if !self.dead && hp > 0 {
            self.health = self.health.saturating_add(hp).min(20);
            self.invulnerable_ticks = 10;
        }
    }
    /// `ItemRenderer.updateEquippedItem` (MODEL-13). Java compares stack objects: the
    /// hand stays up when the same stack only gains wear or when another stack has the
    /// same id and metadata. Without object identity, wear on a damageable item in the
    /// same slot is the in-place change and every other metadata change is a new stack.
    pub(crate) fn update_equip(
        &mut self,
        held: Option<crate::ItemStack>,
        slot: usize,
        damageable: bool,
    ) {
        let same = match (held, self.equipped) {
            (None, None) => true,
            (Some(now), Some((id, meta))) => {
                now.id == id && (now.meta == meta || (damageable && slot == self.equipped_slot))
            }
            _ => false,
        };
        let held = held.map(|s| (s.id, s.meta));
        if same {
            self.equipped = held;
            self.equipped_slot = slot;
        }
        self.prev_equip_progress = self.equip_progress;
        let target = if same { 1.0 } else { 0.0 };
        self.equip_progress += (target - self.equip_progress).clamp(-0.4, 0.4);
        if self.equip_progress < 0.1 {
            self.equipped = held;
            self.equipped_slot = slot;
        }
    }
    /// The same item in the same slot with a different `meta`: the only case in
    /// which `update_equip` needs to know whether the item is damageable.
    pub(crate) fn equip_damage_changed(&self, now: crate::ItemStack, slot: usize) -> bool {
        self.equipped
            .is_some_and(|(id, meta)| id == now.id && meta != now.meta)
            && slot == self.equipped_slot
    }
    /// `ItemRenderer.resetEquippedProgress`: the hand snaps down (`height = 0`).
    pub(crate) fn reset_equip_progress(&mut self) {
        self.equip_progress = 0.;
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
        // Noclip movement has no ground contact, even inside a solid block.
        if self.flying {
            return None;
        }
        physics::advance_steps(
            &mut self.walk_dist,
            &mut self.next_step,
            w,
            override_step_sound,
            self.position,
            moved,
            !self.dead,
        )
        .filter(|_| !self.skating)
    }
    /// `PlayerLocal.onLivingUpdate`: a forward double-tap within seven ticks or the
    /// sprint key starts a sprint on the ground; slowing below 0.8 forward, a
    /// horizontal collision or the game rule stops it.
    fn update_sprint(&mut self, input: &InputFrame) {
        const FORWARD: f32 = 0.8;
        // Player.onLivingUpdate set this tick's speed from last tick's sprint state.
        self.sprint_speed = self.sprinting;
        self.sprint_timer = self.sprint_timer.saturating_sub(1);
        let was_forward = self.last_move_forward >= FORWARD;
        // PlayerInput.tick: sneaking scales the forward input by 0.3.
        let forward = input.forward.clamp(-1., 1.) * if self.crouched { 0.3 } else { 1. };
        self.last_move_forward = forward;
        let can_sprint = self.allow_sprinting;
        if self.grounded && !was_forward && forward >= FORWARD && !self.sprinting && can_sprint {
            if self.sprint_timer == 0 {
                self.sprint_timer = 7;
            } else {
                self.sprinting = true;
                self.sprint_timer = 0;
            }
        }
        if self.grounded && can_sprint && input.sprint {
            self.sprinting = true;
        }
        if self.sprinting && (forward < FORWARD || self.horizontal_collision || !can_sprint) {
            self.sprinting = false;
        }
    }
    pub fn tick(&mut self, w: &World, input: &InputFrame) {
        self.tick_in_weather(w, input, crate::Weather::Clear);
    }

    pub(crate) fn tick_in_weather(
        &mut self,
        w: &World,
        input: &InputFrame,
        weather: crate::Weather,
    ) {
        self.tick_body(w, input, weather, Travel::Normal, self.dwarf);
        self.advance_swing();
    }

    pub(crate) fn tick_body(
        &mut self,
        w: &World,
        input: &InputFrame,
        weather: crate::Weather,
        travel: Travel,
        dwarf: bool,
    ) {
        self.push.begin_tick();
        self.acid_wear = 0;
        let moving = travel != Travel::Stationary;
        self.movement_stats = MovementStats::default();
        self.prev_walk_dist = self.walk_dist;
        self.prev_bob_velocity = self.bob_velocity;
        self.prev_bob_pitch = self.bob_pitch;
        self.prev_swing_progress = self.swing_progress;
        if self.dead {
            if self.death_time > 20 {
                return;
            }
            self.advance_hurt_timers();
            self.advance_healing();
            // Player.tick restores the current pose before Mob.onLivingUpdate.
            self.death_size = false;
            self.update_crouch(w, input.sneak);
            self.dwarf = dwarf;
            self.tick_death(w, moving);
            return;
        }
        self.tick_count = self.tick_count.wrapping_add(1);
        self.age = self.age.wrapping_add(1);
        // PlayerLocal decides sprinting before Player.onLivingUpdate updates sneaking.
        if moving {
            self.update_sprint(input);
            self.update_crouch(w, input.sneak);
        }
        // Player.tick checks clearance with the previous scale before setupScale.
        self.dwarf = dwarf;
        let body = self.bounds();
        let (water, current) = liquid::water_contact(w, body, moving && !self.flying);
        let (lava, acid) = liquid::damaging_liquids(w, body);
        self.environment_before_move(w, water, lava, acid, travel);
        // Mob.baseTick decrements both timers after suffocation and before food.
        self.advance_hurt_timers();
        self.advance_healing();
        // Player.onLivingUpdate: Peaceful heals a point every 20 ticks.
        if w.difficulty == 0 && self.health < 20 && self.tick_count.is_multiple_of(20) {
            self.heal(1);
        }
        if self.dead {
            // Fire and drowning can kill during baseTick, after setupScale.
            self.tick_death(w, moving);
            return;
        }
        if !moving {
            let feet = BlockPos::from_coords(self.position.to_array());
            self.fire_contact(w, body, water, weather.precipitation_at(w, feet).is_some());
            return;
        }
        let medium = if water {
            Some(Liquid::Water)
        } else if lava {
            Some(Liquid::Lava)
        } else {
            acid.then_some(Liquid::Acid)
        };
        self.velocity += current;
        let old = self.position;
        self.move_player(w, input, medium);
        let moved = self.position - old;
        self.movement_stats = MovementStats {
            delta: moved,
            water,
            acid,
            submerged: matches!(self.head_liquid(w), Some(Liquid::Water | Liquid::Acid)),
            climbing: physics::is_on_ladder(w, self.position),
            landed: 0.0,
        };
        let speed = if self.grounded {
            self.velocity.x.hypot(self.velocity.z).min(0.1) as f32
        } else {
            0.
        };
        self.bob_velocity += (speed - self.bob_velocity) * 0.4;
        let pitch = if self.grounded {
            0.0
        } else {
            (-self.velocity.y * 0.2).atan() as f32 * 15.0
        };
        self.bob_pitch += (pitch - self.bob_pitch) * 0.8;
        let body = self.bounds();
        let wet = liquid::water_contact(w, body, false).0;
        if self.creative() || self.movement_stats.climbing || wet || medium.is_some() {
            self.fall_distance = 0.;
        } else {
            if self.grounded {
                self.movement_stats.landed = self.fall_distance;
                self.hurt_in_environment(w, (self.fall_distance - 3.).ceil() as i32, Some(1));
                self.fall_distance = 0.;
            } else if moved.y < 0. {
                self.fall_distance = f64::from(self.fall_distance as f32 - moved.y as f32);
            }
        }
        let b = self.bounds();
        for x in b.min_x.floor() as i32..=b.max_x.floor() as i32 {
            for z in b.min_z.floor() as i32..=b.max_z.floor() as i32 {
                if (b.min_y.floor() as i32..=b.max_y.floor() as i32)
                    .any(|y| w.block(BlockPos { x, y, z }) == crate::ids::CACTUS)
                {
                    self.hurt_in_environment(w, 1, Some(0));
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
                            id @ (BOULDER_MAGMATIC | BOULDER_SULFURIC) => {
                                self.fire_ticks = 100;
                                self.fire_contact_delay = 0;
                                self.sulfuric_fire = id == BOULDER_SULFURIC;
                            }
                            id @ (MAGMA | BRIMTHAW) if !self.gamemode.invulnerable() => {
                                // Magma dispatches Player.fireHurt(), while brimthaw
                                // calls Entity.fireHurt(Block) with a fixed duration.
                                let protection = (1. - self.protection(2)).max(0.01);
                                self.hurt_in_environment(w, 1, Some(2));
                                self.sulfuric_fire = id == BRIMTHAW;
                                self.fire_ticks = if self.sulfuric_fire {
                                    300
                                } else {
                                    (40. + 260. * protection) as u16
                                };
                                self.fire_contact_delay = 0;
                            }
                            810 | 1031 => {
                                self.velocity.x *= 0.4;
                                self.velocity.z *= 0.4;
                            }
                            620 => {
                                self.stuck_in_cobweb = true;
                                self.fall_distance = 0.;
                            }
                            SPIKES if w.meta(p) & 1 == 0 => {
                                let (period, damage) = if self.crouched {
                                    self.velocity.y = 0.;
                                    (20, 1)
                                } else {
                                    self.stuck_in_spikes = true;
                                    (10, 2)
                                };
                                if self.age.is_multiple_of(period) {
                                    self.hurt_in_environment(w, damage, Some(0));
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            let feet = BlockPos::from_coords(self.position.to_array());
            self.fire_contact(w, b, wet, weather.precipitation_at(w, feet).is_some());
        }
    }

    fn advance_hurt_timers(&mut self) {
        self.invulnerable_ticks = self.invulnerable_ticks.saturating_sub(1);
        self.hurt_time = self.hurt_time.saturating_sub(1);
    }

    fn tick_death(&mut self, w: &World, moving: bool) {
        self.death_time += 1;
        if moving {
            // Mob.isMovementBlocked clears movement input but still runs travel.
            let body = self.bounds();
            let (water, current) = liquid::water_contact(w, body, !self.flying);
            let (lava, acid) = liquid::damaging_liquids(w, body);
            let medium = if water {
                Some(Liquid::Water)
            } else if lava {
                Some(Liquid::Lava)
            } else {
                acid.then_some(Liquid::Acid)
            };
            self.velocity += current;
            self.move_player(w, &InputFrame::default(), medium);
        }
        self.bob_velocity += -self.bob_velocity * 0.4;
        self.bob_pitch += -self.bob_pitch * 0.8;
    }

    pub(crate) fn advance_healing(&mut self) {
        let mut recovered = 0;
        self.healing.retain(|&id, (hp, ticks)| {
            *ticks += 1;
            let interval = match id {
                crate::ids::BUCKET_IRON | crate::ids::BUCKET_STEEL => 4,
                _ => crate::inventory::ticks_per_heal(id),
            };
            if *ticks >= interval {
                *hp -= 1;
                *ticks = 0;
                recovered += 1;
            }
            *hp > 0
        });
        self.heal(recovered);
    }

    fn acid_tick(&mut self, w: &World, acid: bool) {
        if self.gamemode.invulnerable() {
            self.acid_exit_ticks = 0;
            self.acid_intensity = 0;
            self.acid_drain = 0;
            return;
        }
        if acid {
            self.acid_exit_ticks = 2;
            self.acid_drain = 20;
        } else if self.acid_exit_ticks > 0 {
            self.acid_exit_ticks -= 1;
        } else {
            self.acid_drain = self.acid_drain.saturating_sub(1);
            if self.acid_drain == 0 {
                self.acid_intensity = 0;
            }
            return;
        }
        if !self.dead && self.age.is_multiple_of(20) {
            self.acid_intensity = (self.acid_intensity + 1).min(10);
            self.acid_wear = self.acid_intensity;
            for slot in &mut self.armor {
                if let Some(piece) =
                    slot.and_then(|item| crate::inventory::armor_properties(item.id))
                {
                    crate::inventory::corrode(slot, self.acid_wear, i32::from(piece.durability));
                }
            }
            self.refresh_armor();
            let uncovered = self
                .armor
                .iter()
                .filter(|slot| {
                    !slot.is_some_and(|item| crate::inventory::armor_properties(item.id).is_some())
                })
                .count();
            if uncovered > 1 {
                self.hurt_in_environment(w, (uncovered - 1) as i32, None);
            }
        }
    }

    fn environment_before_move(
        &mut self,
        w: &World,
        water: bool,
        lava: bool,
        acid: bool,
        travel: Travel,
    ) {
        if water {
            self.fire_ticks = 0;
            self.sulfuric_fire = false;
            self.fire_contact_delay = 0;
        }
        if self.fire_ticks > 0 {
            if self.fire_ticks.is_multiple_of(20) {
                self.hurt_in_environment(w, 1, Some(2));
            }
            self.fire_ticks -= 1;
        }
        if lava {
            let protection = (1. - self.protection(2)).max(0.01);
            self.hurt_in_environment(w, 4, Some(2));
            self.sulfuric_fire = false;
            self.fire_ticks = (80. + 520. * protection) as u16;
            self.fire_contact_delay = 0;
        }
        if water && travel != Travel::Boat && w.generator.world_type.is_hot() {
            self.hurt_in_environment(w, 1, Some(2));
        }
        self.acid_tick(w, acid);
        if self.position.y < -64. {
            self.hurt_in_environment(w, 4, None);
        }
        if !self.sleeping && head_in_wall(w, self.eye(), 0.6) {
            self.hurt_in_environment(w, 1, None);
        }
        // Mob.trySuffocate: Player.canBreatheUnderwater is
        // gamemode.hasInvulnerablePlayer(), so Creative and Spectator keep air.
        if !self.dead && !self.gamemode.invulnerable() && self.head_in_water_or_acid(w) {
            self.air_supply -= 1;
            if self.air_supply == -20 {
                self.air_supply = 0;
                self.hurt_in_environment(w, 2, None);
            }
            self.fire_ticks = 0;
            self.sulfuric_fire = false;
            self.fire_contact_delay = 0;
        } else {
            self.air_supply = 300;
        }
        self.track_fire();
    }

    /// Every Java site that raises `remainingFireTicks` also sets `maxFireTicks`.
    pub(crate) fn track_fire(&mut self) {
        if self.fire_ticks > self.fire_seen {
            self.max_fire_ticks = self.fire_ticks;
        }
        self.fire_seen = self.fire_ticks;
    }

    /// `HudComponentFireBar`: `(int)min(remaining / max * 20, 20)` half flames.
    pub fn fire_bar(&self) -> i32 {
        if self.fire_ticks == 0 || self.max_fire_ticks == 0 {
            return 0;
        }
        (f32::from(self.fire_ticks) / f32::from(self.max_fire_ticks) * 20.).min(20.) as i32
    }

    pub(crate) fn fire_hurt(&mut self, w: &World) {
        let protection = (1. - self.protection(2)).max(0.01);
        self.hurt_in_environment(w, 1, Some(2));
        self.fire_ticks = (40. + 260. * protection) as u16;
        self.fire_contact_delay = 0;
        self.sulfuric_fire = false;
        self.track_fire();
    }
    fn fire_contact(&mut self, w: &World, body: Aabb, wet: bool, rained_on: bool) {
        if wet {
            self.fire_ticks = 0;
            self.sulfuric_fire = false;
            self.fire_contact_delay = 0;
        }
        let b = liquid::inset(body, 0.001);
        if Liquid::Lava.touches(w, b) || liquid::cells(b).any(|p| fire_touches(w, p, b)) {
            self.hurt_in_environment(w, 1, Some(2));
            if !wet && !rained_on {
                if self.fire_contact_delay != 0 {
                    self.fire_contact_delay -= 1;
                    if self.fire_contact_delay == 0 {
                        // Entity.move sets a fixed timer, unlike Player.fireHurt.
                        self.fire_ticks = 300;
                    }
                } else {
                    self.fire_ticks = self.fire_ticks.saturating_add(1);
                }
            }
        } else if self.fire_ticks == 0 {
            self.sulfuric_fire = false;
            self.fire_contact_delay = 20;
        }
        if rained_on && self.fire_ticks > 0 {
            self.fire_ticks = 0;
            self.fire_contact_delay = 20;
        }
        self.track_fire();
    }

    fn update_crouch(&mut self, w: &World, sneak: bool) {
        if sneak || self.flying {
            self.crouched = sneak;
            return;
        }
        let b = self.bounds();
        let mut inset = Aabb {
            min_x: b.min_x + 0.0125,
            min_y: b.min_y + 0.0125,
            min_z: b.min_z + 0.0125,
            max_x: b.max_x - 0.0125,
            max_y: b.min_y + if self.dwarf { 0.8 } else { f64::from(1.8f32) } - 0.0125,
            max_z: b.max_z - 0.0125,
        };
        if physics::obstacles(w, inset).is_empty() {
            self.crouched = false;
        } else {
            inset.max_y = b.min_y + if self.dwarf { 0.5 } else { 1.5 } - 0.0125;
            if physics::obstacles(w, inset).is_empty() {
                self.crouched = true;
            }
        }
    }

    fn push_out_of_blocks(&mut self, w: &World) {
        use crate::Direction::{Down, East, North, South, Up, West};

        let pushes = |p: BlockPos| {
            let id = w.block(p);
            match id {
                190..=192 | 210 | 700 | 730..=731 => true,
                500..=501 | 580 => false,
                520..=521 | 524 => crate::redstone::piston_base_data(id, w.meta(p)) & 64 == 0,
                _ if crate::block_props::is_slab(id) => w.meta(p) & 3 == 1,
                _ => w.blocks.is_opaque(id),
            }
        };
        let blocked = |p| pushes(p) || !self.dwarf && !self.crouched && pushes(p.offset(Up));
        let reach = f64::from(0.6f32) * 0.35;
        for (dx, dz) in [
            (-reach, reach),
            (-reach, -reach),
            (reach, -reach),
            (reach, reach),
        ] {
            let probe = self.position + DVec3::new(dx, 0.5, dz);
            let cell = BlockPos::from_coords(probe.to_array());
            if !blocked(cell) {
                continue;
            }
            let x = probe.x - f64::from(cell.x);
            let z = probe.z - f64::from(cell.z);
            let dir = [(West, x), (East, 1. - x), (North, z), (South, 1. - z)]
                .into_iter()
                .filter(|(dir, _)| !blocked(cell.offset(*dir)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map_or(Down, |(dir, _)| dir);
            let adjacent = cell.offset(dir);
            let strength = f64::from(0.1f32);
            self.velocity.x = f64::from(adjacent.x - cell.x) * strength;
            self.velocity.z = f64::from(adjacent.z - cell.z) * strength;
        }
    }

    pub(crate) fn apply_look(&mut self, input: &InputFrame) {
        self.yaw = (input.yaw.unwrap_or(self.yaw) + input.look_delta[0]).rem_euclid(360.);
        self.pitch = (input.pitch.unwrap_or(self.pitch) + input.look_delta[1]).clamp(-90., 90.);
    }
    fn move_player(&mut self, w: &World, input: &InputFrame, medium: Option<Liquid>) {
        self.apply_look(input);
        if !self.flying {
            self.push_out_of_blocks(w);
        }
        let feet = BlockPos::from_coords(self.position.to_array());
        let floor = w.block(feet.offset(crate::Direction::Down));
        self.skating = !self.flying
            && medium.is_none()
            && self.armor[3].is_some_and(|s| s.id == ICE_SKATES)
            && matches!(floor, crate::ids::ICE | crate::ids::PERMAICE | 823);
        let friction: f32 = if self.grounded {
            let feet = w.block(feet);
            let support = if feet == crate::ids::OVERLAY_PEBBLES {
                feet
            } else {
                floor
            };
            0.91 * w.blocks.friction(support)
        } else {
            0.91
        };
        let v = self.flight_speed.clamp(0., 5.);
        let s = self.flight_smoothness.clamp(0., 1.);
        let lerp = |a: f32, b: f32| a + (b - a) * s;
        let speed = if self.flying {
            2. * v * lerp(0.5, 0.1)
        } else if let Some(liquid) = medium {
            if liquid == Liquid::Acid { 0.01 } else { 0.02 }
        } else if self.grounded {
            0.1 * (0.1627714 / (friction * friction * friction))
        } else {
            0.02
        };
        let speed = if self.sprint_speed && medium.is_none() && !self.flying {
            speed * 1.3
        } else {
            speed
        };
        let scale = if self.crouched && !self.flying {
            0.3 * 0.98
        } else {
            0.98
        };
        let (strafe, forward) = (
            input.strafe.clamp(-1., 1.) * scale,
            input.forward.clamp(-1., 1.) * scale,
        );
        let angle = self.yaw * std::f32::consts::PI / 180.;
        let (sin, cos) = (
            crate::math::trig(angle, false),
            crate::math::trig(angle, true),
        );
        if !self.skating {
            self.accelerate(strafe, forward, speed, sin, cos);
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
            if let Some(liquid) = medium {
                self.velocity.y += if liquid == Liquid::Acid { 0.02 } else { 0.04 };
            } else if self.grounded {
                self.velocity.y = 0.42;
                // STAT-20: Player.jump adds the jump statistic.
                self.stat_events.jumps += 1;
                if self.sprinting {
                    self.velocity.x -= f64::from(sin * 0.2);
                    self.velocity.z += f64::from(cos * 0.2);
                }
            }
        }
        let can_climb = medium.is_none() && !self.skating;
        if can_climb && physics::is_on_ladder(w, self.position) {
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
        if self.grounded && self.crouched {
            let body = self.bounds();
            for axes in [(true, false), (false, true), (true, true)] {
                let mut x = if axes.0 { delta.x } else { 0. };
                let mut z = if axes.1 { delta.z } else { 0. };
                while (!axes.0 || x != 0.)
                    && (!axes.1 || z != 0.)
                    && physics::obstacles(w, body.offset(x, -1., z)).is_empty()
                {
                    x = x.signum() * (x.abs() - 0.05).max(0.);
                    z = z.signum() * (z.abs() - 0.05).max(0.);
                }
                if axes.0 {
                    delta.x = x;
                }
                if axes.1 {
                    delta.z = z;
                }
            }
        }
        let old_y = self.position.y;
        let movement = physics::move_body(w, self.bounds(), delta, self.grounded, 0.5);
        self.position += movement.delta;
        self.grounded = movement.grounded;
        let horiz_collided = movement.delta.x != delta.x || movement.delta.z != delta.z;
        self.horizontal_collision = horiz_collided;
        for i in 0..3 {
            if movement.delta[i] != delta[i] {
                self.velocity[i] = 0.;
            }
        }
        if can_climb && (input.jump || horiz_collided) && physics::is_on_ladder(w, self.position) {
            self.velocity.y = 0.25;
        }
        if let Some(liquid) = medium {
            self.finish_liquid_move(w, liquid, old_y, horiz_collided);
        } else if self.skating {
            self.finish_skate(strafe, sin, cos);
        } else {
            let friction = self.push.drag(friction, self.grounded);
            self.velocity.x *= f64::from(friction);
            self.velocity.z *= f64::from(friction);
            self.velocity.y = (self.velocity.y - 0.08) * 0.98;
        }
    }

    fn accelerate(&mut self, strafe: f32, forward: f32, speed: f32, sin: f32, cos: f32) {
        let len = (strafe * strafe + forward * forward).sqrt();
        if len >= 0.01 {
            let factor = speed / len.max(1.);
            let (s, f) = (strafe * factor, forward * factor);
            self.velocity.x += f64::from(s * cos - f * sin);
            self.velocity.z += f64::from(f * cos + s * sin);
        }
    }

    fn finish_liquid_move(&mut self, w: &World, medium: Liquid, old_y: f64, hit_wall: bool) {
        self.velocity *= if medium == Liquid::Water { 0.8 } else { 0.5 };
        self.velocity.y -= if medium == Liquid::Acid { 0.01 } else { 0.02 };
        if !hit_wall {
            return;
        }
        let p = BlockPos::from_coords(self.position.to_array());
        let block = w.block(p);
        let lift = if medium == Liquid::Lava {
            0.6
        } else {
            let top = Liquid::of(block).map_or_else(
                || physics::bounds_at(w, p, block, w.meta(p)).max_y - f64::from(p.y),
                |liquid| liquid.surface(w, p),
            );
            f64::from(1. - top as f32) + 0.2
        };
        let next = self.bounds().offset(
            self.velocity.x,
            self.velocity.y + lift - self.position.y + old_y,
            self.velocity.z,
        );
        if physics::is_free(w, liquid::inset(next, 0.01)) {
            self.velocity.y = if medium == Liquid::Acid { 0.2 } else { 0.3 };
        }
    }

    fn finish_skate(&mut self, strafe: f32, sin: f32, cos: f32) {
        self.velocity *= DVec3::new(0.99, 1., 0.99);
        self.velocity.y = (self.velocity.y - 0.08) * 0.98;
        for axis in [0, 2] {
            if self.velocity[axis].abs() < 0.001 {
                self.velocity[axis] = 0.;
            }
            if self.crouched {
                self.velocity[axis] *= 0.8;
            }
        }
        if self.last_skate_strafe * strafe < 0. {
            self.accelerate(strafe * 0.1, 0., 0.125, sin, cos);
            let boost = DVec3::new(-f64::from(0.025 * sin), 0., f64::from(0.025 * cos));
            let velocity = self.velocity + boost;
            if velocity.x * velocity.x + velocity.z * velocity.z < 0.25 {
                self.velocity = velocity;
            }
        }
        if strafe != 0. {
            self.last_skate_strafe = strafe;
        }
    }
}

#[cfg(test)]
mod hurt_tests {
    use super::*;

    fn zombie(at: DVec3) -> Option<Assailant> {
        Some(Assailant::mob(MobSpecies::Zombie, at))
    }

    /// PLAYER-09: only `MobMonster` and arrow damage follows the difficulty.
    #[test]
    fn player_damage_scaling_knockback_and_sleep_interruption() {
        {
            for (species, damage) in [
                (MobSpecies::Zombie, [0, 2, 5, 7]),
                (MobSpecies::Creeper, [0, 2, 5, 7]),
                (MobSpecies::Ghast, [5; 4]),
                (MobSpecies::Slime, [5; 4]),
                (MobSpecies::Wolf, [5; 4]),
            ] {
                for (difficulty, expected) in (0..).zip(damage) {
                    let mut p = Player::new(DVec3::ZERO);
                    let by = Some(Assailant::mob(species, DVec3::X));
                    let hit = p.hurt(difficulty, 5, DamageType::Combat, by);
                    assert_eq!(hit, expected > 0, "{species:?} {difficulty}");
                    assert_eq!(20 - p.health, expected, "{species:?} {difficulty}");
                }
            }
            let mut p = Player::new(DVec3::ZERO);
            assert!(p.hurt(3, 5, DamageType::Blast, None));
            assert_eq!(p.health, 15);
        }
        {
            const FORCE: f64 = 0.4f32 as f64;
            let mut p = Player::new(DVec3::ZERO);
            p.velocity = DVec3::new(0.2, -1., 0.6);
            assert!(p.hurt(2, 2, DamageType::Combat, zombie(DVec3::new(3., 0., 4.))));
            let pushed = DVec3::new(0.1 - 0.6 * FORCE, -0.5 + FORCE, 0.3 - 0.8 * FORCE);
            assert!(p.velocity.distance(pushed) < 1e-12, "{}", p.velocity);
            assert!(p.hurt(2, 5, DamageType::Combat, zombie(DVec3::X)));
            assert!(p.velocity.distance(pushed) < 1e-12);
            assert!(!p.hurt(2, 5, DamageType::Combat, zombie(DVec3::X)));

            // The lift never exceeds 0.4, and damage without an attacker does not push.
            let mut p = Player::new(DVec3::ZERO);
            p.velocity.y = 0.5;
            p.hurt(2, 1, DamageType::Combat, zombie(DVec3::X));
            assert_eq!(p.velocity.y, FORCE);
            let mut p = Player::new(DVec3::ZERO);
            p.hurt(2, 1, DamageType::Combat, None);
            assert_eq!(p.velocity, DVec3::ZERO);
        }
        {
            let mut p = Player::new(DVec3::ZERO);
            let by = Some(Assailant::mob(MobSpecies::Snowman, DVec3::X));
            assert!(p.hurt(2, 0, DamageType::Combat, by));
            assert_eq!((p.health, p.invulnerable_ticks), (20, 20));
            assert!(p.velocity.x < -0.39);
            assert!(p.pending_hurt_sound.is_none());
        }
        {
            let push = DVec3::new(0.5, 0.25, 0.);
            let mut p = Player::new(DVec3::ZERO);
            p.set_creative(true);
            p.fall_distance = 12.;
            p.blast(2, 4, push, None);
            assert_eq!((p.health, p.fall_distance), (20, 0.));
            assert_eq!(p.velocity, push);
            p.blast(2, 4, push, None);
            assert!(p.velocity.distance(push * 2f64.sqrt()) < 1e-12);

            let mut p = Player::new(DVec3::ZERO);
            p.gamemode = crate::Gamemode::Spectator;
            p.blast(2, 4, push, None);
            assert_eq!(p.velocity, DVec3::ZERO);
        }
        {
            let mut p = Player::new(DVec3::ZERO);
            p.sleeping = true;
            p.hurt(0, 5, DamageType::Combat, zombie(DVec3::X));
            assert!(p.startled, "even a hit that Peaceful cancels");
        }
    }
}

#[cfg(test)]
mod death_tests {
    use super::*;
    use crate::{Sim, SimEvent, Weather, WorldType, ids::*};
    use bta_core::chunk::{ChunkData, ChunkSection};

    fn fixture() -> Sim {
        let mut sim = Sim::new(World::new(887, WorldType::Empty)).unwrap();
        sim.player = Player::new(DVec3::new(8.5, 10., 8.5));
        sim.player.health = 1;
        sim.world.set_block(BlockPos { x: 8, y: 9, z: 8 }, STONE, 0);
        sim
    }

    #[test]
    fn player_death_motion_and_impulse_ordering() {
        {
            // Player.hurt, Normal difficulty, empty world, yRot = 37.25.
            let world = World::new(12345, WorldType::Empty);
            let start = DVec3::new(8.5, 43., 8.5);
            let attacker = DVec3::new(11.5, 43., 4.5);
            for (source, repeated, vx, vz) in [
                (None, false, 0., 0.),
                (Some(start + DVec3::X), false, -0.10000000149011612, 0.),
                (
                    Some(attacker),
                    false,
                    -0.05999263748526573,
                    0.07999976724386215,
                ),
                (
                    Some(attacker),
                    true,
                    -0.07960110157728195,
                    -0.060528215020895004,
                ),
            ] {
                let by = source.map(Assailant::player);
                let mut p = Player::new(start);
                p.yaw = 37.25;
                p.velocity = DVec3::new(2., -1., -3.);
                if repeated {
                    assert!(p.hurt(2, 1, DamageType::Combat, by));
                }
                assert!(p.hurt(2, 99, DamageType::Combat, by));
                assert!(p.dead);
                assert_eq!(p.velocity, DVec3::new(vx, 0.1, vz));
                assert_eq!(p.bounds().min_x, 8.399999998509884);
                assert_eq!(p.bounds().max_y, 43.20000000298023);
                assert_eq!(p.eye().y, start.y + f64::from(0.2_f32 - 0.18));
                let input = InputFrame {
                    jump: true,
                    forward: 1.,
                    strafe: 1.,
                    ..Default::default()
                };
                p.tick(&world, &input);
                assert_eq!(p.position, start + DVec3::new(vx, 0.1, vz));
                assert_eq!(p.bounds().max_y, 44.899999952316286);
                assert_eq!(p.velocity.y, 0.019600000000000003);
                p.tick(&world, &input);
                assert_eq!(p.position.y, 43.1196);
                for _ in 2..21 {
                    p.tick(&world, &input);
                }
                assert_eq!(p.position.y, 30.17458172368149);
                let removed = p.position;
                p.tick(&world, &input);
                assert_eq!(p.position, removed);
            }
        }
        {
            let world = World::new(12345, WorldType::Empty);
            let mut p = Player::new(DVec3::new(8.5, 43., 8.5));
            p.health = 1;
            p.fire_ticks = 20;
            p.velocity = DVec3::new(2., -1., -3.);
            p.tick(&world, &InputFrame::default());
            assert_eq!(p.death_time, 1);
            assert_eq!(p.position, DVec3::new(8.5, 43.1, 8.5));
            assert_eq!(p.bounds().max_y, 43.300000002980234);
            p.tick(&world, &InputFrame::default());
            assert_eq!(p.bounds().max_y, 44.91959995231628);
        }
        {
            let mut p = Player::new(DVec3::ZERO);
            let push = DVec3::new(-0.5, 0.2, 0.);
            p.blast(2, 99, push, Some(Assailant::player(DVec3::X)));
            assert_eq!(p.velocity, DVec3::new(-f64::from(0.1_f32), 0.1, 0.) + push);
            p.begin_death(None, false);
            assert_eq!(p.velocity, DVec3::new(-f64::from(0.1_f32), 0.1, 0.) + push);
        }
    }

    #[test]
    fn player_environmental_deaths_and_rain_extinguish() {
        // HEAL-06: the actual attacker selects the localized chat key.
        for (mob, cause) in [
            (MobSpecies::Skeleton, "skeleton"),
            (MobSpecies::ZombiePigman, "zombie_pig"),
            (MobSpecies::Giant, "zombie"),
            (MobSpecies::Wolf, "wolf"),
        ] {
            let mut sim = fixture();
            sim.player.hurt(
                2,
                2,
                DamageType::Combat,
                Some(Assailant::mob(mob, DVec3::ZERO)),
            );
            let key = format!("messages.death.player.killed_by.{cause}");
            assert!(
                sim.step(Default::default())
                    .unwrap()
                    .iter()
                    .any(|e| matches!(e,SimEvent::PlayerDeath{key:k} if *k==key))
            );
        }
        // HEAL-05, PLAYER-20: save the actual timers, including negative fire.
        {
            let mut sim = fixture();
            sim.player.restore_fire(-12);
            sim.player.damage(2);
            sim.step(InputFrame::default()).unwrap();
            let blank = Tag::Compound(Default::default());
            let saved = crate::save_state::write_player(&blank, &sim.player, &sim.inventory);
            assert_eq!(saved.get_short("Fire"), Some(-12));
            assert_eq!(saved.get_short("HurtTime"), Some(9));
            assert_eq!(saved.get_short("DeathTime"), Some(1));
            let mut restored = Player::new(DVec3::ZERO);
            crate::save_state::read_player(&saved, &mut restored, &mut sim.inventory);
            assert_eq!(
                (
                    restored.saved_fire(),
                    restored.hurt_time,
                    restored.death_time
                ),
                (-12, 9, 1)
            );
            for t in 2..=22 {
                sim.step(InputFrame::default()).unwrap();
                let count = sim
                    .drain_particles()
                    .into_iter()
                    .filter(|p| matches!(p.kind, crate::sim::ParticleKind::DeathPuff { .. }))
                    .count();
                assert_eq!(count, if t == 21 { 20 } else { 0 });
            }
        }
        // HEAL-03/04/05: flash protection runs through the hazard pass, then
        // queued food advances even for a sleeping or freshly killed player.
        for sleeping in [false, true] {
            for protected in [false, true] {
                let mut sim = fixture();
                let p = &mut sim.player;
                p.sleeping = sleeping;
                p.fire_ticks = 20;
                p.invulnerable_ticks = if protected { 11 } else { 0 };
                p.last_damage = 1;
                p.healing.insert(BUCKET_IRON, (2, 3));
                p.tick_body(
                    &sim.world,
                    &InputFrame::default(),
                    Weather::Clear,
                    Travel::Stationary,
                    false,
                );
                assert_eq!(p.health, if protected { 2 } else { 0 });
                assert_eq!(p.queued_healing(), 1);
                assert_eq!(p.hearts_flash_time(), if protected { 10 } else { 19 });
                for _ in 0..4 {
                    p.tick(&sim.world, &InputFrame::default());
                }
                assert_eq!(p.queued_healing(), 0);
                assert_eq!(p.health, if protected { 3 } else { 0 });
            }
        }
        // PLAYER-20/21, HAZ-09: dry contact and Player.lavaHurt use
        // distinct timers, even with a full set of diamond armor.
        {
            let mut sim = fixture();
            let p = &mut sim.player;
            p.health = 20;
            p.armor = [16438, 16439, 16440, 16441].map(|id| Some(crate::ItemStack::new(id, 1)));
            p.refresh_armor();
            let body = p.bounds();
            p.fire_contact(&sim.world, body, false, false);
            let head = BlockPos { x: 8, y: 11, z: 8 };
            sim.world.set_block(head, FIRE, 0);
            for _ in 0..19 {
                p.fire_contact(&sim.world, body, false, false);
                assert!(!p.is_burning());
            }
            p.fire_contact(&sim.world, body, false, false);
            assert_eq!(p.fire_ticks, 300);
            sim.world.set_block(head, FLUID_LAVA_STILL, 0);
            let (lava, acid) = liquid::damaging_liquids(&sim.world, body);
            assert!(lava);
            p.environment_before_move(&sim.world, false, lava, acid, Travel::Normal);
            assert_eq!(p.fire_ticks, 85);
        }
        {
            for cause in [
                "lava", "acid", "spikes", "fall", "drowned", "fire", "generic",
            ] {
                let mut sim = fixture();
                let feet = BlockPos { x: 8, y: 10, z: 8 };
                match cause {
                    "lava" => {
                        sim.world.set_block(feet, FLUID_LAVA_STILL, 0);
                    }
                    "acid" => {
                        sim.world.set_block(feet, FLUID_ACID_STILL, 0);
                        sim.player.age = 19;
                    }
                    "spikes" => {
                        sim.world.set_block(feet, SPIKES, 0);
                        sim.player.age = 9;
                    }
                    "fall" => {
                        sim.player.position.y += 0.05;
                        sim.player.velocity.y = -0.2;
                        sim.player.fall_distance = 8.;
                    }
                    "drowned" => {
                        sim.world.set_block(feet, FLUID_WATER_STILL, 0);
                        sim.world.set_block(
                            feet.offset(crate::Direction::Up),
                            FLUID_WATER_STILL,
                            0,
                        );
                        sim.player.air_supply = -19;
                    }
                    "fire" => sim.player.fire_ticks = 20,
                    _ => sim.player.position.y = -65.,
                }
                let events = sim.step(InputFrame::default()).unwrap();
                let keys: Vec<_> = events
                    .iter()
                    .filter_map(|event| match event {
                        SimEvent::PlayerDeath { key } => Some(*key),
                        _ => None,
                    })
                    .collect();
                assert_eq!(keys, [format!("messages.death.player.{cause}")]);
                assert!(
                    !sim.step(InputFrame::default())
                        .unwrap()
                        .iter()
                        .any(|event| matches!(event, SimEvent::PlayerDeath { .. }))
                );
            }
        }
        {
            for mask in 0..64 {
                let mut sim = fixture();
                let feet = BlockPos { x: 8, y: 10, z: 8 };
                if mask & 1 != 0 {
                    sim.world.set_block(feet, SPIKES, 0);
                }
                if mask & 2 != 0 {
                    sim.world
                        .set_block(feet.offset(crate::Direction::Up), FLUID_ACID_STILL, 0);
                }
                if mask & 4 != 0 {
                    sim.world.set_block(feet, FLUID_LAVA_STILL, 0);
                }
                if mask & 8 != 0 {
                    sim.player.fall_distance = 8.;
                }
                if mask & 16 != 0 {
                    sim.player.air_supply = 0;
                }
                if mask & 32 != 0 {
                    sim.player.fire_ticks = 20;
                }
                sim.player.hurt_in_environment(&sim.world, 100, None);
                let key = sim.player.death_message.unwrap();
                let cause = [
                    (4, "lava"),
                    (2, "acid"),
                    (1, "spikes"),
                    (8, "fall"),
                    (16, "drowned"),
                    (32, "fire"),
                ]
                .into_iter()
                .find_map(|(bit, name)| (mask & bit != 0).then_some(name))
                .unwrap_or("generic");
                assert_eq!(key, format!("messages.death.player.{cause}"));
                println!("death-case {mask} {key}");
            }
        }
        {
            for weather in [
                Weather::Clear,
                Weather::Rain,
                Weather::Snow,
                Weather::Storm,
                Weather::Fog,
                Weather::WinterSnow,
                Weather::BloodRain,
            ] {
                for cover in [AIR, STONE, GLASS] {
                    for (label, biome) in [
                        ("plains", "plains"),
                        ("desert", "desert"),
                        ("grasslands", "grasslands"),
                        ("legacy_desert", "legacy.desert"),
                    ] {
                        for fire in [false, true] {
                            let mut world = World::new(887, WorldType::Empty);
                            let mut chunk = ChunkData::default();
                            let mut section = Box::new(ChunkSection::new(0));
                            section.set_biome(8, 10, 8, 1);
                            chunk.sections[0] = Some(section);
                            chunk
                                .biome_registry
                                .insert(format!("minecraft:overworld.{biome}"), 1);
                            world.insert_chunk(chunk, false);
                            let mut sim = Sim::new(world).unwrap();
                            sim.player = Player::new(DVec3::new(8.5, 10., 8.5));
                            sim.player.fire_ticks = 40;
                            sim.world.set_block(BlockPos { x: 8, y: 9, z: 8 }, STONE, 0);
                            sim.world
                                .set_block(BlockPos { x: 8, y: 13, z: 8 }, cover, 0);
                            let feet = BlockPos { x: 8, y: 10, z: 8 };
                            if fire {
                                sim.world.set_block(feet, FIRE, 0);
                            }
                            sim.player
                                .tick_in_weather(&sim.world, &InputFrame::default(), weather);
                            let exposed = weather.precipitation_at(&sim.world, feet).is_some();
                            let burning = sim.player.fire_ticks > 0;
                            println!(
                                "rain-case {} {cover} {label} {} {exposed} {burning}",
                                weather as u8,
                                u8::from(fire)
                            );
                            let expected = cover != STONE
                                && match weather {
                                    Weather::Rain | Weather::Storm => {
                                        matches!(biome, "plains" | "grasslands")
                                    }
                                    Weather::Snow => biome == "plains",
                                    Weather::WinterSnow | Weather::BloodRain => true,
                                    _ => false,
                                };
                            assert_eq!(exposed, expected);
                            assert_ne!(burning, expected);
                            if expected {
                                assert_eq!(sim.player.fire_contact_delay, 20);
                            }
                        }
                    }
                }
            }
        }
    }
}
