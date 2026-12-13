//! NBT serialization and loading for extended world entities.

use super::*;

impl Entity<WorldEntityKind> {
    pub(in crate::entities) fn save_extra(&self) -> Tag {
        let mut data = self.original.clone();
        save_state::write_motion(
            &mut data,
            self.state.position,
            self.velocity,
            [self.state.yaw, self.state.head_pitch],
            self.grounded,
            self.ext_bounds(),
        );
        if matches!(self.state.kind, WorldEntityKind::Mob(_)) {
            self.write_living(&mut data);
        }
        Tag::Compound(data)
    }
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

impl Entities {
    pub(in crate::entities) fn load_extra(
        &mut self,
        name: &str,
        pos: DVec3,
        velocity: DVec3,
        t: &Tag,
    ) -> bool {
        let Some(kind) = WorldEntityKind::from_key(name) else {
            return false;
        };
        let id = self.spawn_extended(kind, pos, velocity);
        if let Some(e) = self.extra.last_mut().filter(|e| e.state.id == id) {
            e.restore(t);
            if kind == WorldEntityKind::Mob(MobSpecies::Wolf) {
                wolves::migrate_armor(&mut e.original);
            }
        } else if let Some(e) = self.hostiles.last_mut().filter(|e| e.state.id == id) {
            e.restore(t);
        } else if let Some(e) = self.list.last_mut().filter(|e| e.state.id == id) {
            e.restore(t);
        }
        true
    }
}
