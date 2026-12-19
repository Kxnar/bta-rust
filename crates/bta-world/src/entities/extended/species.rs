//! Extended mob species identifiers, defaults, and factory helpers.

use super::*;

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
    /// `Entity.fireImmune`.
    pub(crate) fn fire_immune(self) -> bool {
        matches!(self, Self::Ghast | Self::FireflyCluster)
    }
    /// `Mob.canBreatheUnderwater`.
    pub(crate) fn breathes_underwater(self) -> bool {
        matches!(self, Self::Squid | Self::ZombiePigman | Self::Ghast)
    }
    /// `getHeadHeight() / bbHeight`.
    pub(crate) fn head_scale(self) -> f64 {
        if self == Self::Wolf { 0.8 } else { 0.85 }
    }
    /// Subclasses of `MobMonster`. Ghasts and slimes are not.
    pub(crate) fn is_monster(self) -> bool {
        use MobSpecies::*;
        matches!(
            self,
            Zombie
                | ArmoredZombie
                | ZombiePigman
                | Creeper
                | Skeleton
                | Spider
                | Giant
                | Snowman
                | Scorpion
        )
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
impl Entities {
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
                e.roll_skin_variant();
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
        if matches!(
            kind,
            WorldEntityKind::Arrow
                | WorldEntityKind::FlamingArrow
                | WorldEntityKind::GoldenArrow
                | WorldEntityKind::PurpleArrow
                | WorldEntityKind::Cannonball
        ) {
            e.init_arrow_rotation();
        }
        if matches!(kind, WorldEntityKind::Mob(_)) {
            e.roll_skin_variant();
        }
        if kind == WorldEntityKind::Mob(MobSpecies::Butterfly) {
            // MobButterfly.spawnInit gives each of the four colors equal weight.
            let variant = e.rng.next_int_bounded(2) as i8;
            let color = (e.rng.next_double() * 4.) as i8;
            e.set_skin_variant(variant);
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
                // `MobSlime.jumpDelay` starts at 20, also after a load.
                e.wander = 20;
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
}
