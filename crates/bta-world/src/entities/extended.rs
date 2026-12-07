use super::*;
use crate::{BlockPos, physics};

/// Spawn-time measurements for mobs constructed by the native entity dispatcher.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MobProperties {
    pub max_health: i32,
    pub width: f32,
    pub height: f32,
    pub attack_strength: i32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum MobSpecies {
    Zombie = 19,
    ArmoredZombie = 20,
    ZombiePigman = 21,
    Creeper = 22,
    Skeleton = 23,
    Spider = 24,
    Giant = 25,
    Slime = 26,
    Ghast = 27,
    Snowman = 28,
    Scorpion = 29,
    Pig = 30,
    Sheep = 31,
    Cow = 32,
    Chicken = 33,
    Squid = 34,
    Wolf = 35,
    FireflyCluster = 36,
    Butterfly = 37,
    Deer = 38,
}
impl MobSpecies {
    pub const ALL: [Self; 20] = [
        Self::Zombie,
        Self::ArmoredZombie,
        Self::ZombiePigman,
        Self::Creeper,
        Self::Skeleton,
        Self::Spider,
        Self::Giant,
        Self::Slime,
        Self::Ghast,
        Self::Snowman,
        Self::Scorpion,
        Self::Pig,
        Self::Sheep,
        Self::Cow,
        Self::Chicken,
        Self::Squid,
        Self::Wolf,
        Self::FireflyCluster,
        Self::Butterfly,
        Self::Deer,
    ];
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Zombie => "minecraft:zombie",
            Self::ArmoredZombie => "minecraft:zombie_armored",
            Self::ZombiePigman => "minecraft:zombie_pigman",
            Self::Creeper => "minecraft:creeper",
            Self::Skeleton => "minecraft:skeleton",
            Self::Spider => "minecraft:spider",
            Self::Giant => "minecraft:giant",
            Self::Slime => "minecraft:slime",
            Self::Ghast => "minecraft:ghast",
            Self::Snowman => "minecraft:snowman",
            Self::Scorpion => "minecraft:scorpion",
            Self::Pig => "minecraft:pig",
            Self::Sheep => "minecraft:sheep",
            Self::Cow => "minecraft:cow",
            Self::Chicken => "minecraft:chicken",
            Self::Squid => "minecraft:squid",
            Self::Wolf => "minecraft:wolf",
            Self::FireflyCluster => "minecraft:firefly_cluster",
            Self::Butterfly => "minecraft:butterfly",
            Self::Deer => "minecraft:deer",
        }
    }
    pub fn kill_score(self) -> i32 {
        match self {
            Self::ArmoredZombie | Self::Ghast => 1000,
            Self::Creeper => 800,
            Self::Skeleton | Self::ZombiePigman | Self::Wolf => 500,
            Self::Zombie | Self::Giant | Self::Snowman => 300,
            Self::Spider | Self::Scorpion => 200,
            Self::Slime => 100,
            Self::FireflyCluster | Self::Butterfly => 0,
            Self::Pig | Self::Sheep | Self::Cow | Self::Chicken | Self::Squid | Self::Deer => 10,
        }
    }
    pub fn properties(self) -> MobProperties {
        let (max_health, width, height, attack_strength) = match self {
            Self::Zombie => (20, 0.6, 1.825, 5),
            Self::ArmoredZombie => (40, 0.6, 1.825, 5),
            Self::ZombiePigman => (20, 0.6, 1.825, 5),
            Self::Creeper => (20, 0.6, 1.6, 2),
            Self::Skeleton => (20, 0.6, 1.825, 2),
            Self::Spider => (20, 1.4, 0.9, 2),
            Self::Giant => (200, 3.6000001, 10.950001, 50),
            Self::Slime => (1, 0.6, 1.825, 0),
            Self::Ghast => (10, 4.0, 4.5, 0),
            Self::Snowman => (20, 0.6, 1.825, 5),
            Self::Scorpion => (20, 1.0, 0.2, 2),
            Self::Pig => (10, 0.9, 0.9, 0),
            Self::Sheep => (10, 0.9, 1.3, 0),
            Self::Cow => (10, 0.9, 1.3, 0),
            Self::Chicken => (4, 0.4, 0.8, 0),
            Self::Squid => (10, 0.95, 0.95, 0),
            Self::Wolf => (8, 0.8, 0.8, 0),
            Self::FireflyCluster => (10, 2.1, 1.3000001, 0),
            Self::Butterfly => (10, 0.5, 0.5, 0),
            Self::Deer => (10, 0.9, 1.3, 0),
        };
        MobProperties {
            max_health,
            width,
            height,
            attack_strength,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldEntityKind {
    Mob(MobSpecies),
    Dropped(ItemStack),
    PrimedTnt,
    Boat,
    Minecart,
    Painting,
    FallingBlock,
    Arrow,
    FlamingArrow,
    GoldenArrow,
    PurpleArrow,
    Fireball,
    Snowball,
    Egg,
    Pebble,
    FishingBobber,
    Cannonball,
}
impl WorldEntityKind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Mob(k) => k.key(),
            Self::Dropped(_) => "minecraft:item",
            Self::PrimedTnt => "minecraft:primed_tnt",
            Self::Boat => "minecraft:boat",
            Self::Minecart => "minecraft:minecart",
            Self::Painting => "minecraft:painting",
            Self::FallingBlock => "minecraft:falling_block",
            Self::Arrow => "minecraft:arrow",
            Self::FlamingArrow => "minecraft:arrow_flaming",
            Self::GoldenArrow => "minecraft:arrow_golden",
            Self::PurpleArrow => "minecraft:arrow_purple",
            Self::Fireball => "minecraft:fireball",
            Self::Snowball => "minecraft:snowball",
            Self::Egg => "minecraft:egg",
            Self::Pebble => "minecraft:pebble",
            Self::FishingBobber => "minecraft:fishing_bobber",
            Self::Cannonball => "minecraft:cannonball",
        }
    }
    pub(crate) fn from_key(key: &str) -> Option<Self> {
        let key = key.strip_prefix("minecraft:").unwrap_or(key);
        let mob = MobSpecies::ALL
            .into_iter()
            .find(|m| m.key().strip_prefix("minecraft:") == Some(key));
        if let Some(mob) = mob {
            return Some(Self::Mob(mob));
        }
        match key {
            "primed_tnt" => Some(Self::PrimedTnt),
            "boat" => Some(Self::Boat),
            "minecart" => Some(Self::Minecart),
            "painting" => Some(Self::Painting),
            "falling_block" => Some(Self::FallingBlock),
            "arrow" => Some(Self::Arrow),
            "arrow_flaming" => Some(Self::FlamingArrow),
            "arrow_golden" => Some(Self::GoldenArrow),
            "arrow_purple" => Some(Self::PurpleArrow),
            "fireball" => Some(Self::Fireball),
            "snowball" => Some(Self::Snowball),
            "egg" => Some(Self::Egg),
            "pebble" => Some(Self::Pebble),
            "fishing_bobber" => Some(Self::FishingBobber),
            "cannonball" => Some(Self::Cannonball),
            _ => None,
        }
    }
}
impl From<MobKind> for MobSpecies {
    fn from(k: MobKind) -> Self {
        match k {
            MobKind::Pig => Self::Pig,
            MobKind::Cow => Self::Cow,
            MobKind::Chicken => Self::Chicken,
            MobKind::Sheep => Self::Sheep,
        }
    }
}
impl From<HostileKind> for MobSpecies {
    fn from(k: HostileKind) -> Self {
        match k {
            HostileKind::Zombie => Self::Zombie,
            HostileKind::Skeleton => Self::Skeleton,
            HostileKind::Creeper => Self::Creeper,
        }
    }
}
#[derive(Clone, Debug)]
pub struct WorldEntity {
    pub pose: EntityRenderState<WorldEntityKind>,
    pub velocity: DVec3,
    pub health: Option<i32>,
    /// Current combat target, if the mob has selected a loaded actor.
    pub target: Option<u64>,
    pub fuse: Option<i16>,
    /// Native mob, vehicle, or projectile-specific fields (wool color, cart type, etc.).
    pub data: Compound,
}
fn pose<K>(s: &EntityRenderState<K>, kind: WorldEntityKind) -> EntityRenderState<WorldEntityKind> {
    EntityRenderState {
        id: s.id,
        kind,
        position: s.position,
        yaw: s.yaw,
        limb_swing: s.limb_swing,
        limb_swing_amount: s.limb_swing_amount,
        body_yaw: s.body_yaw,
        head_yaw: s.head_yaw,
        head_pitch: s.head_pitch,
        hurt_ticks: s.hurt_ticks,
    }
}
impl<K> Entity<K> {
    fn inspect(&self, kind: WorldEntityKind) -> WorldEntity {
        WorldEntity {
            pose: pose(&self.state, kind),
            velocity: self.velocity,
            target: self.target,
            health: match kind {
                WorldEntityKind::Mob(k) => Some(i32::from(
                    if let Some(Tag::Short(h)) = self.original.get("Health") {
                        *h
                    } else {
                        k.properties().max_health as i16
                    },
                )),
                _ => None,
            },
            fuse: match self
                .original
                .get("Fuse")
                .or_else(|| self.original.get("Swell"))
            {
                Some(Tag::Byte(n)) => Some(i16::from(*n)),
                _ => None,
            },
            data: self.original.clone(),
        }
    }
}
fn wolf_alert_range(pos: DVec3) -> Aabb {
    Aabb {
        min_x: pos.x - 16.,
        max_x: pos.x + 17.,
        min_y: pos.y - 4.,
        max_y: pos.y + 5.,
        min_z: pos.z - 16.,
        max_z: pos.z + 17.,
    }
}

pub(crate) fn local_owner(world: &World) -> Option<u128> {
    let id = world.storage.as_ref()?.level.last_player_uuid.as_ref()?;
    u128::from_str_radix(&id.replace('-', ""), 16).ok()
}
pub(crate) fn tamed_wolf(data: &Compound) -> bool {
    data.contains_key("OwnerUUID_msb") && data.contains_key("OwnerUUID_lsb")
        || data.get("BtaRustTamed") == Some(&Tag::Byte(1))
}
pub(crate) fn owned_wolf(data: &Compound, owner: Option<u128>) -> bool {
    match (data.get("OwnerUUID_msb"), data.get("OwnerUUID_lsb")) {
        (Some(Tag::Long(high)), Some(Tag::Long(low))) => {
            owner == Some((u128::from(*high as u64) << 64) | u128::from(*low as u64))
        }
        _ => data.get("BtaRustTamed") == Some(&Tag::Byte(1)),
    }
}
impl Entities {
    pub(crate) fn extended_entities(&self) -> impl Iterator<Item = WorldEntity> + '_ {
        self.list
            .iter()
            .map(|e| {
                e.inspect(match e.state.kind {
                    EntityKind::Passive(k) => WorldEntityKind::Mob(k.into()),
                    EntityKind::Dropped(s) => WorldEntityKind::Dropped(s),
                })
            })
            .chain(
                self.hostiles
                    .iter()
                    .map(|e| e.inspect(WorldEntityKind::Mob(e.state.kind.into()))),
            )
            .chain(self.extra.iter().map(|e| e.inspect(e.state.kind)))
    }
    pub fn interpolated_extras(&self, partial: f32) -> impl Iterator<Item = WorldEntity> + '_ {
        self.extra.iter().map(move |e| {
            let mut actor = e.inspect(e.state.kind);
            actor.pose = e.interpolated(partial);
            actor
        })
    }
    pub fn spawn_bouncy_cannonball(&mut self, pos: DVec3, velocity: DVec3) -> u64 {
        let id = self.spawn_extended(WorldEntityKind::Cannonball, pos, velocity);
        self.data_mut(id)
            .unwrap()
            .insert("BtaRustBounceFuse".into(), Tag::Byte(50));
        id
    }
    pub fn spawn_extended(&mut self, kind: WorldEntityKind, pos: DVec3, velocity: DVec3) -> u64 {
        if let WorldEntityKind::Dropped(stack) = kind {
            return self.spawn(EntityKind::Dropped(stack), pos, velocity);
        }
        if let WorldEntityKind::Mob(mob) = kind {
            let passive = match mob {
                MobSpecies::Pig => Some(MobKind::Pig),
                MobSpecies::Cow => Some(MobKind::Cow),
                MobSpecies::Chicken => Some(MobKind::Chicken),
                MobSpecies::Sheep => Some(MobKind::Sheep),
                _ => None,
            };
            if let Some(k) = passive {
                return self.spawn(EntityKind::Passive(k), pos, velocity);
            }
            let hostile = match mob {
                MobSpecies::Zombie => Some(HostileKind::Zombie),
                MobSpecies::Skeleton => Some(HostileKind::Skeleton),
                MobSpecies::Creeper => Some(HostileKind::Creeper),
                _ => None,
            };
            if let Some(k) = hostile {
                self.next += 1;
                let mut e = Entity::new(self.next, k, pos, velocity);
                e.original
                    .insert("id".into(), Tag::String(kind.key().into()));
                e.original.insert(
                    "Health".into(),
                    Tag::Short(mob.properties().max_health as i16),
                );
                self.hostiles.push(e);
                return self.next;
            }
        }
        self.next += 1;
        let mut e = Entity::new(self.next, kind, pos, velocity);
        if kind == WorldEntityKind::Mob(MobSpecies::Butterfly) {
            // MobButterfly.spawnInit gives each of the four colors equal weight.
            let variant = e.rng.next_int_bounded(2) as i8;
            let color = (e.rng.next_double() * 4.) as i8;
            e.original.insert("SkinVariant".into(), Tag::Byte(variant));
            e.original.insert("Color".into(), Tag::Byte(color));
        }
        e.original
            .insert("id".into(), Tag::String(kind.key().into()));
        if let WorldEntityKind::Mob(k) = kind {
            e.original.insert(
                "Health".into(),
                Tag::Short(k.properties().max_health as i16),
            );
        }
        match kind {
            WorldEntityKind::Mob(MobSpecies::Slime) => {
                let size = [1, 2, 4][e.rng.next_int_bounded(3) as usize];
                e.original.insert("Size".into(), Tag::Int(size - 1));
                e.original
                    .insert("Health".into(), Tag::Short((size * size) as i16));
            }
            WorldEntityKind::Mob(MobSpecies::FireflyCluster) => {
                let cluster = e.rng.next_int_bounded(6);
                let count = e.rng.next_int_bounded(5) + 3;
                e.original.insert("ClusterSize".into(), Tag::Int(cluster));
                e.original.insert("FireflyCount".into(), Tag::Int(count));
            }
            _ => {}
        }
        if kind == WorldEntityKind::PrimedTnt {
            e.original.insert("Fuse".into(), Tag::Byte(80));
        }
        self.extra.push(e);
        self.next
    }
    pub(crate) fn spawn_tnt(&mut self, pos: DVec3, fuse: i8, rng: &mut JavaRandom) {
        let a = (rng.next_double() * std::f64::consts::TAU) as f32 * std::f32::consts::PI / 180.;
        self.spawn_extended(
            WorldEntityKind::PrimedTnt,
            pos,
            DVec3::new(f64::from(-a.sin() * 0.02), 0.2, f64::from(-a.cos() * 0.02)),
        );
        self.extra
            .last_mut()
            .unwrap()
            .original
            .insert("Fuse".into(), Tag::Byte(fuse));
    }
    pub(crate) fn anger_wolves(&mut self, struck: u64) {
        let Some(wolf) = self.extra.iter_mut().find(|e| e.state.id == struck) else {
            return;
        };
        wolf.original.insert("Sitting".into(), Tag::Byte(0));
        if tamed_wolf(&wolf.original) || wolf.original.get("Angry") == Some(&Tag::Byte(1)) {
            return;
        }
        let nearby = wolf_alert_range(wolf.state.position);
        for wolf in &mut self.extra {
            if wolf.state.kind == WorldEntityKind::Mob(MobSpecies::Wolf)
                && !tamed_wolf(&wolf.original)
                && wolf.target.is_none()
                && wolf.ext_bounds().intersects(&nearby)
            {
                wolf.original.insert("Angry".into(), Tag::Byte(1));
            }
        }
    }
    pub(crate) fn alert_wolves(
        &mut self,
        world: &World,
        pos: DVec3,
        target: u64,
        species: MobSpecies,
        attacking: bool,
    ) {
        if matches!(species, MobSpecies::Creeper | MobSpecies::Ghast) {
            return;
        }
        let owner = local_owner(world);
        if species == MobSpecies::Wolf
            && self
                .extra
                .iter()
                .any(|e| e.state.id == target && owned_wolf(&e.original, owner))
        {
            return;
        }
        let range = wolf_alert_range(pos);
        for wolf in &mut self.extra {
            if wolf.state.kind == WorldEntityKind::Mob(MobSpecies::Wolf)
                && wolf.target.is_none()
                && owned_wolf(&wolf.original, owner)
                && wolf.ext_bounds().intersects(&range)
                && !(attacking && wolf.original.get("Sitting") == Some(&Tag::Byte(1)))
            {
                wolf.target = Some(target);
            }
        }
    }
    pub(crate) fn tick_extra(
        &mut self,
        world: &mut World,
        player: &mut crate::Player,
    ) -> Vec<(DVec3, f32, bool)> {
        let mut blasts = Vec::new();
        let mut hits = Vec::new();
        let mut attackers = Vec::new();
        let owner_uuid = local_owner(world);
        let mut hatch = Vec::new();
        let targets: Vec<_> = self
            .list
            .iter()
            .filter_map(|e| match e.state.kind {
                EntityKind::Passive(k) => Some((e.state.id, MobSpecies::from(k), e.bounds())),
                _ => None,
            })
            .chain(
                self.hostiles
                    .iter()
                    .map(|e| (e.state.id, MobSpecies::from(e.state.kind), e.bounds())),
            )
            .chain(self.extra.iter().filter_map(|e| match e.state.kind {
                WorldEntityKind::Mob(k) => Some((e.state.id, k, e.ext_bounds())),
                _ => None,
            }))
            .collect();
        self.extra.retain_mut(|e| {
            use WorldEntityKind::*;
            let p = e.state.position;
            if !world.has_chunk(crate::sim::column(p)) {
                return true;
            }
            let kind = e.state.kind;
            match kind {
                PrimedTnt => {
                    e.velocity.y -= 0.04;
                    let m = move_body(world, e.ext_bounds(), e.velocity, e.grounded, 0.);
                    e.state.position += m.delta;
                    e.grounded = m.grounded;
                    e.velocity *= 0.98;
                    if e.grounded {
                        e.velocity *= DVec3::new(0.7, -0.5, 0.7);
                    }
                    let fuse = e.original.entry("Fuse".into()).or_insert(Tag::Byte(80));
                    if let Tag::Byte(n) = fuse {
                        if *n <= 0 {
                            blasts.push((e.state.position + DVec3::Y * 0.5, 4., false));
                            return false;
                        }
                        *n -= 1;
                    }
                }
                Arrow | FlamingArrow | GoldenArrow | PurpleArrow | Snowball | Egg | Pebble
                | Cannonball | Fireball => {
                    let arrow = matches!(kind, Arrow | FlamingArrow | GoldenArrow | PurpleArrow);
                    if arrow && e.original.get("inGround") == Some(&Tag::Byte(1)) {
                        return true;
                    }
                    let bouncy = kind == Cannonball && e.original.contains_key("BtaRustBounceFuse");
                    if bouncy && let Some(Tag::Byte(fuse)) = e.original.get_mut("BtaRustBounceFuse")
                    {
                        if *fuse <= 0 {
                            blasts.push((p + DVec3::Y * 0.25, 1.5, false));
                            return false;
                        }
                        *fuse -= 1;
                    }
                    let speed = e.velocity.length();
                    let block = physics::raycast_block(world, p, e.velocity, speed);
                    let reach = block.as_ref().map_or(speed, |h| h.distance);
                    let dir = e.velocity.normalize_or_zero();
                    let owner = match e.original.get("BtaRustOwner") {
                        Some(Tag::Long(id)) => Some(*id as u64),
                        _ => None,
                    };
                    let actor = targets
                        .iter()
                        .filter(|(id, _, _)| Some(*id) != owner || e.age >= 5)
                        .filter_map(|(id, k, b)| {
                            Some((physics::ray_box(p, dir, *b, reach)?.0, *id, *k))
                        })
                        .min_by(|a, b| a.0.total_cmp(&b.0));
                    let player_hit =
                        (!player.creative && !player.dead && (owner != Some(0) || e.age >= 5))
                            .then(|| physics::ray_box(p, dir, player.bounds(), reach))
                            .flatten();
                    e.age = e.age.saturating_add(1);
                    let damage = match kind {
                        Arrow => 5,
                        FlamingArrow => 6,
                        GoldenArrow | PurpleArrow => 2,
                        Pebble => 1,
                        _ => 0,
                    };
                    let struck = if player_hit
                        .is_some_and(|(d, _)| actor.is_none_or(|(a, _, _)| d <= a))
                    {
                        let before = player.health;
                        player.damage(damage);
                        if player.health < before
                            && let Some(id) = owner
                            && let Some((_, species, _)) = targets.iter().find(|(i, _, _)| *i == id)
                        {
                            attackers.push((id, *species));
                        }
                        true
                    } else if let Some((_, id, k)) = actor {
                        hits.push((id, k, damage, dir * 0.4, owner == Some(0)));
                        true
                    } else {
                        false
                    };
                    if bouncy
                        && !struck
                        && let Some(hit) = block
                    {
                        let (x, y, z) = hit.face.normal();
                        let normal = DVec3::new(x.into(), y.into(), z.into());
                        let incident = e.velocity.dot(normal);
                        e.state.position += dir * hit.distance + normal * 0.001;
                        e.velocity =
                            (e.velocity - normal * incident) * 0.6 - normal * incident * 0.4;
                        if hit.face == crate::Direction::Up && incident.abs() < 0.25 {
                            e.velocity = DVec3::ZERO;
                        }
                        return true;
                    }
                    if struck || block.is_some() {
                        e.state.position += dir
                            * actor
                                .map(|a| a.0)
                                .or_else(|| player_hit.map(|a| a.0))
                                .unwrap_or(reach);
                        if kind == Egg && e.rng.next_int_bounded(8) == 0 {
                            let count = if e.rng.next_int_bounded(32) == 0 {
                                4
                            } else {
                                1
                            };
                            hatch.extend(std::iter::repeat_n(e.state.position, count));
                        }
                        if kind == Fireball || kind == Cannonball && (block.is_some() || bouncy) {
                            blasts.push((
                                e.state.position + DVec3::Y * 0.5,
                                1.5,
                                kind == Fireball && owner != Some(0),
                            ));
                        }
                        if !arrow || struck {
                            return false;
                        }
                        e.original.insert("inGround".into(), Tag::Byte(1));
                        e.velocity = DVec3::ZERO;
                    } else {
                        e.state.position += e.velocity;
                        let v = e.state.position.floor().as_ivec3();
                        let id = world.block(BlockPos {
                            x: v.x,
                            y: v.y,
                            z: v.z,
                        });
                        let drag = if matches!(
                            id,
                            crate::ids::FLUID_WATER_FLOWING | crate::ids::FLUID_WATER_STILL
                        ) {
                            0.8f32
                        } else if matches!(kind, GoldenArrow | Fireball) {
                            1.
                        } else {
                            0.99
                        };
                        e.velocity *= f64::from(drag);
                        e.velocity.y -= f64::from(match kind {
                            GoldenArrow => 0.02f32,
                            Cannonball if bouncy => 0.06,
                            Cannonball => 0.09,
                            Fireball => 0.,
                            _ => 0.03,
                        });
                    }
                }
                FallingBlock => {
                    let id = match e.original.get("Tile") {
                        Some(Tag::Short(id)) => *id as u16 & 0x3fff,
                        _ => return false,
                    };
                    let meta = match e.original.get("TileData") {
                        Some(Tag::Short(m)) => *m as u8,
                        _ => 0,
                    };
                    if e.original.get("hasRemovedBlock") != Some(&Tag::Byte(1)) {
                        let q = BlockPos::from_coords(p.to_array());
                        if world.block(q) == id {
                            world.set_block(q, crate::ids::AIR, 0);
                        }
                        e.original.insert("hasRemovedBlock".into(), Tag::Byte(1));
                    }
                    e.velocity.y -= 0.04;
                    let m = move_body(world, e.ext_bounds(), e.velocity, e.grounded, 0.);
                    e.state.position += m.delta;
                    e.velocity *= 0.98;
                    e.grounded = m.grounded;
                    if m.grounded {
                        let q = BlockPos::from_coords(e.state.position.to_array());
                        if world.blocks.is_replaceable(world.block(q)) {
                            world.set_block(q, id, meta);
                        }
                        return false;
                    }
                }
                FishingBobber => {
                    let q = BlockPos::from_coords(p.to_array());
                    if e.original.get("BtaRustOwner") == Some(&Tag::Long(0))
                        && (player.dead || player.position.distance_squared(p) > 1024.)
                    {
                        return false;
                    }
                    let wet = matches!(
                        world.block(q),
                        crate::ids::FLUID_WATER_STILL | crate::ids::FLUID_WATER_FLOWING
                    );
                    let m = move_body(world, e.ext_bounds(), e.velocity, e.grounded, 0.);
                    e.state.position += m.delta;
                    e.grounded = m.grounded;
                    let catch = e
                        .original
                        .entry("Catchable".into())
                        .or_insert(Tag::Short(0));
                    if let Tag::Short(n) = catch
                        && wet
                    {
                        if *n > 0 {
                            *n -= 1;
                        } else if e.rng.next_int_bounded(
                            if world.block(q.offset(crate::Direction::Up)) == 324 {
                                400
                            } else {
                                500
                            },
                        ) == 0
                        {
                            *n = 10 + e.rng.next_int_bounded(30) as i16;
                            e.velocity.y -= 0.2;
                        }
                        if *n > 0 {
                            e.velocity.y -= f64::from(
                                e.rng.next_float() * e.rng.next_float() * e.rng.next_float(),
                            ) * 0.2;
                        }
                    }
                    e.velocity.y += if wet { 0.04 } else { -0.04 };
                    if wet {
                        e.velocity.y *= 0.8;
                    }
                    e.velocity *= if wet {
                        0.92 * 0.9
                    } else if e.grounded {
                        0.5
                    } else {
                        0.92
                    };
                }
                Mob(MobSpecies::Squid) => {
                    let is_water = |pos| {
                        matches!(
                            world.block(pos),
                            crate::ids::FLUID_WATER_FLOWING | crate::ids::FLUID_WATER_STILL
                        )
                    };
                    let tile = BlockPos::from_coords((p + DVec3::Y * 0.25).to_array());
                    let in_water = is_water(tile);
                    let mut rot_vel = match e.original.get("BtaRustSquidRotVel") {
                        Some(Tag::Float(v)) => *v,
                        _ => 1.0 / (e.rng.next_float() + 1.0) * 0.2,
                    };
                    let mut phase = match e.original.get("BtaRustSquidPhase") {
                        Some(Tag::Float(v)) => *v,
                        _ => e.rng.next_float() * std::f32::consts::TAU,
                    };
                    let mut speed = match e.original.get("BtaRustSquidSpeed") {
                        Some(Tag::Float(v)) => *v,
                        _ => 0.0,
                    };
                    phase += rot_vel;
                    if phase > std::f32::consts::TAU {
                        phase -= std::f32::consts::TAU;
                        if e.rng.next_int_bounded(10) == 0 {
                            rot_vel = 1.0 / (e.rng.next_float() + 1.0) * 0.2;
                        }
                    }
                    let mut dir = match (
                        e.original.get("BtaRustSquidDx"),
                        e.original.get("BtaRustSquidDy"),
                        e.original.get("BtaRustSquidDz"),
                    ) {
                        (Some(Tag::Float(x)), Some(Tag::Float(y)), Some(Tag::Float(z))) => {
                            DVec3::new(f64::from(*x), f64::from(*y), f64::from(*z))
                        }
                        _ => DVec3::ZERO,
                    };
                    if in_water {
                        let tentacle = if phase < std::f32::consts::PI {
                            let f = phase / std::f32::consts::PI;
                            if f > 0.75 {
                                speed = 1.0;
                            }
                            (f * f * std::f32::consts::PI).sin() * std::f32::consts::PI * 0.25
                        } else {
                            speed *= 0.9;
                            0.0
                        };
                        e.state.limb_swing_amount = tentacle;
                        if e.wander == 0 || dir.length_squared() < 1e-6 {
                            let a = e.rng.next_float() * std::f32::consts::TAU;
                            let mut dy = -0.1 + e.rng.next_float() * 0.2;
                            if !is_water(tile.offset(crate::Direction::Up)) && dy > 0.0 {
                                dy = -0.08;
                            }
                            dir = DVec3::new(
                                f64::from(a.cos() * 0.2),
                                f64::from(dy),
                                f64::from(a.sin() * 0.2),
                            );
                            e.wander = 40 + e.rng.next_int_bounded(40) as u32;
                        }
                        e.wander = e.wander.saturating_sub(1);
                        if !is_water(tile.offset(crate::Direction::Up)) && dir.y > 0.0 {
                            dir.y = -0.05;
                        }
                        e.velocity = dir * f64::from(speed);
                        let m = move_body(world, e.ext_bounds(), e.velocity, false, 0.);
                        e.state.position += m.delta;
                        e.grounded = m.grounded;
                        if (m.delta.x - e.velocity.x).abs() > 1e-5
                            || (m.delta.y - e.velocity.y).abs() > 1e-5
                            || (m.delta.z - e.velocity.z).abs() > 1e-5
                        {
                            e.wander = 0;
                        }
                        let horiz = e.velocity.x.hypot(e.velocity.z);
                        if horiz > 1e-4 || e.velocity.y.abs() > 1e-4 {
                            let wrap = |angle: f32| (angle + 180.).rem_euclid(360.) - 180.;
                            let target_yaw =
                                (-e.velocity.x).atan2(e.velocity.z).to_degrees() as f32;
                            e.state.body_yaw += wrap(target_yaw - e.state.body_yaw) * 0.1;
                            e.state.yaw = e.state.body_yaw;
                            e.state.head_yaw = e.state.body_yaw;
                            let target_pitch = -horiz.atan2(e.velocity.y).to_degrees() as f32;
                            e.state.head_pitch += (target_pitch - e.state.head_pitch) * 0.1;
                        }
                    } else {
                        e.state.limb_swing_amount = phase.sin().abs() * std::f32::consts::PI * 0.25;
                        e.velocity.x = 0.0;
                        e.velocity.z = 0.0;
                        e.velocity.y = (e.velocity.y - 0.08) * 0.98;
                        let m = move_body(world, e.ext_bounds(), e.velocity, e.grounded, 0.);
                        e.state.position += m.delta;
                        e.grounded = m.grounded;
                        if m.delta.y != e.velocity.y {
                            e.velocity.y = 0.0;
                        }
                        e.state.head_pitch += (-90.0 - e.state.head_pitch) * 0.02;
                    }
                    e.state.hurt_ticks = e.state.hurt_ticks.saturating_sub(1);
                    e.original
                        .insert("BtaRustSquidRotVel".into(), Tag::Float(rot_vel));
                    e.original
                        .insert("BtaRustSquidPhase".into(), Tag::Float(phase));
                    e.original
                        .insert("BtaRustSquidSpeed".into(), Tag::Float(speed));
                    e.original
                        .insert("BtaRustSquidDx".into(), Tag::Float(dir.x as f32));
                    e.original
                        .insert("BtaRustSquidDy".into(), Tag::Float(dir.y as f32));
                    e.original
                        .insert("BtaRustSquidDz".into(), Tag::Float(dir.z as f32));
                }
                Mob(MobSpecies::Ghast | MobSpecies::FireflyCluster | MobSpecies::Butterfly) => {
                    if e.wander == 0 {
                        let v = DVec3::new(
                            f64::from(e.rng.next_float() * 2. - 1.),
                            f64::from(e.rng.next_float() * 2. - 1.),
                            f64::from(e.rng.next_float() * 2. - 1.),
                        );
                        e.velocity += v.normalize_or_zero() * 0.1;
                        e.wander = e.rng.next_int_bounded(5) as u32 + 2;
                    }
                    e.wander -= 1;
                    e.state.position +=
                        move_body(world, e.ext_bounds(), e.velocity, false, 0.).delta;
                    e.velocity *= 0.91;
                }
                Mob(MobSpecies::Slime) => {
                    let delta = player.position - p;
                    let size = match e.original.get("Size") {
                        Some(Tag::Int(n)) => n.saturating_add(1).clamp(1, 4),
                        _ => 1,
                    };
                    if e.grounded {
                        if e.wander == 0 {
                            e.wander = (e.rng.next_int_bounded(20) + 10) as u32;
                            if delta.length() < 16. {
                                e.wander /= 3;
                            }
                            let dir = (delta * DVec3::new(1., 0., 1.)).normalize_or_zero();
                            e.velocity = dir * 0.1 * f64::from(size) + DVec3::Y * 0.42;
                        } else {
                            e.wander -= 1;
                        }
                    }
                    if size > 1 && delta.length() < 0.6 * f64::from(size) {
                        let before = player.health;
                        player.damage(size);
                        if player.health < before {
                            attackers.push((e.state.id, MobSpecies::Slime));
                        }
                    }
                    e.advance(world, player.position, e.ext_bounds(), true);
                }
                Mob(MobSpecies::Wolf) => {
                    let sitting = e.original.get("Sitting") == Some(&Tag::Byte(1));
                    if sitting {
                        e.target = None;
                    }
                    let target = e
                        .target
                        .and_then(|id| targets.iter().find(|(i, _, _)| *i == id));
                    if target.is_none() {
                        e.target = None;
                    }
                    let angry = e.original.get("Angry") == Some(&Tag::Byte(1));
                    let dest = target
                        .map(|(_, _, bounds)| {
                            DVec3::new(
                                (bounds.min_x + bounds.max_x) * 0.5,
                                bounds.min_y,
                                (bounds.min_z + bounds.max_z) * 0.5,
                            )
                        })
                        .unwrap_or(player.position);
                    let delta = dest - p;
                    let following =
                        target.is_none() && !angry && owned_wolf(&e.original, owner_uuid);
                    if !sitting
                        && e.grounded
                        && (target.is_some() || angry || following)
                        && delta.length_squared() > if following { 25. } else { 1. }
                    {
                        e.approach(world, dest, following);
                    }
                    e.wander = e.wander.saturating_sub(1);
                    if delta.length_squared() < 1.5 * 1.5 && e.wander == 0 {
                        if let Some(&(id, species, _)) = target {
                            hits.push((id, species, 4, delta.normalize_or_zero() * 0.2, false));
                            e.wander = 20;
                        } else if angry {
                            let before = player.health;
                            player.damage(2);
                            if player.health < before {
                                attackers.push((e.state.id, MobSpecies::Wolf));
                            }
                            e.wander = 20;
                        }
                    }
                    e.advance(world, player.position, e.ext_bounds(), true);
                }
                Mob(species) => {
                    if matches!(species, MobSpecies::Deer)
                        || player.position.distance_squared(p) > 16. * 16.
                        || player.creative
                        || player.dead
                    {
                        e.wander_step();
                    }
                    let bounds = e.ext_bounds();
                    e.advance(world, player.position, bounds, true);
                }
                _ => {}
            }
            e.state.position.y >= -64.
        });
        for (id, species) in attackers {
            self.alert_wolves(world, player.position, id, species, false);
        }
        for (id, k, damage, push, from_player) in hits {
            if self.hurt_actor(id, k, damage, push) && from_player {
                player.score = player.score.saturating_add(k.kill_score());
            }
        }
        for p in hatch {
            self.spawn(EntityKind::Passive(MobKind::Chicken), p, DVec3::ZERO);
        }
        blasts
    }
}
impl Entity<WorldEntityKind> {
    fn approach(&mut self, world: &World, dest: DVec3, following: bool) {
        let from = BlockPos::from_coords(self.state.position.to_array());
        let to = BlockPos::from_coords(dest.to_array());
        let distance = self.state.position.distance_squared(dest);
        if distance <= 16. * 16.
            && let Some(next) = crate::pathfinding::ground_path(world, from, to, 16).first()
        {
            let delta = DVec3::new(f64::from(next.x) + 0.5, 0., f64::from(next.z) + 0.5)
                - self.state.position * DVec3::new(1., 0., 1.);
            let dir = delta.normalize_or_zero() * 0.1;
            self.velocity.x = dir.x;
            self.velocity.z = dir.z;
            if next.y > from.y {
                self.velocity.y = 0.42;
            }
        } else if following && distance > 12. * 12. {
            // BTA checks the outside ring of a 5x5 square around the owner's feet.
            for dx in -2i32..=2 {
                for dz in -2i32..=2 {
                    let p = BlockPos {
                        x: to.x + dx,
                        y: to.y,
                        z: to.z + dz,
                    };
                    if (dx.abs() == 2 || dz.abs() == 2)
                        && world.contains(p)
                        && world
                            .blocks
                            .is_opaque(world.block(p.offset(crate::Direction::Down)))
                        && !world.blocks.is_collidable(world.block(p))
                        && !world
                            .blocks
                            .is_collidable(world.block(p.offset(crate::Direction::Up)))
                    {
                        self.state.position =
                            DVec3::new(p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5);
                        return;
                    }
                }
            }
        }
    }
    pub(super) fn ext_bounds(&self) -> Aabb {
        let (w, h) = match self.state.kind {
            WorldEntityKind::Mob(MobSpecies::Slime) if self.original.contains_key("Size") => {
                let size = match self.original.get("Size") {
                    Some(Tag::Int(n)) => n.saturating_add(1).clamp(1, 4),
                    _ => 1,
                } as f32
                    * 0.5;
                (size, size)
            }
            WorldEntityKind::Mob(MobSpecies::FireflyCluster) => {
                let n = match self.original.get("ClusterSize") {
                    Some(Tag::Int(n)) => (*n).clamp(0, 6),
                    _ => 2,
                } as f32;
                (0.1 + n, 0.1 + n * 0.6)
            }
            WorldEntityKind::Mob(k) => {
                let a = k.properties();
                (a.width, a.height)
            }
            WorldEntityKind::PrimedTnt | WorldEntityKind::FallingBlock => (0.98, 0.98),
            WorldEntityKind::Boat => (1.5, 0.6),
            WorldEntityKind::Minecart => (0.98, 0.7),
            _ => (0.25, 0.25),
        };
        let p = self.state.position;
        let r = f64::from(w) / 2.;
        let y = if matches!(
            self.state.kind,
            WorldEntityKind::PrimedTnt
                | WorldEntityKind::FallingBlock
                | WorldEntityKind::Boat
                | WorldEntityKind::Minecart
        ) {
            p.y - f64::from(h) / 2.
        } else {
            p.y
        };
        Aabb {
            min_x: p.x - r,
            max_x: p.x + r,
            min_y: y,
            max_y: y + f64::from(h),
            min_z: p.z - r,
            max_z: p.z + r,
        }
    }
    pub(super) fn save_extra(&self) -> Tag {
        let mut data = self.original.clone();
        save_state::write_motion(
            &mut data,
            self.state.position,
            self.velocity,
            [self.state.yaw, self.state.head_pitch],
            self.grounded,
            self.ext_bounds(),
        );
        Tag::Compound(data)
    }
}

impl Entities {
    pub(crate) fn reel_bobber(&mut self, player: DVec3) -> bool {
        let Some(i) = self.extra.iter().position(|e| {
            e.state.kind == WorldEntityKind::FishingBobber
                && e.original.get("BtaRustOwner") == Some(&Tag::Long(0))
        }) else {
            return false;
        };
        let e = self.extra.remove(i);
        if matches!(e.original.get("Catchable"),Some(Tag::Short(n)) if *n>0) {
            let d = player - e.state.position;
            self.spawn(
                EntityKind::Dropped(ItemStack::new(crate::ids::FOOD_FISH_RAW, 1)),
                e.state.position,
                d * 0.1 + DVec3::Y * d.length().sqrt() * 0.08,
            );
        }
        true
    }
    pub(crate) fn ambient_particles(&mut self) -> Vec<(crate::sim::ParticleKind, DVec3)> {
        use crate::sim::ParticleKind;
        let mut out = Vec::new();
        for e in &mut self.extra {
            match e.state.kind {
                WorldEntityKind::Mob(MobSpecies::FireflyCluster) => {
                    let n = match e.original.get("FireflyCount") {
                        Some(Tag::Int(n)) => (*n).clamp(0, 10),
                        _ => 3,
                    };
                    let b = e.ext_bounds();
                    let delta = DVec3::new(
                        (e.rng.next_double() * 2. - 1.) * (b.max_x - b.min_x),
                        (e.rng.next_double() * 2. - 1.) * (b.max_y - b.min_y),
                        (e.rng.next_double() * 2. - 1.) * (b.max_z - b.min_z),
                    );
                    if e.rng.next_int_bounded((10 - n).max(1)) == 0 {
                        out.push((ParticleKind::Firefly, e.state.position + delta));
                    }
                }
                WorldEntityKind::PrimedTnt => {
                    out.push((ParticleKind::Smoke, e.state.position + DVec3::Y * 0.5))
                }
                WorldEntityKind::Fireball => out.push((ParticleKind::Flame, e.state.position)),
                _ => {}
            }
        }
        out
    }
}
