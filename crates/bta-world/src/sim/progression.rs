use super::fluids::SULFUR;
use super::*;
use bta_core::nbt::{Compound, NbtTag as Tag};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Progress {
    unlocked: BTreeSet<String>,
    stats: BTreeMap<String, i64>,
    toasts: Vec<String>,
    minecart_trip: Option<DVec3>,
    rider_fall_distance: f32,
    dimension_entry: Option<DVec3>,
    acid_contact_ticks: u32,
    last_water_placement: Option<FluidPlacement>,
    last_acid_placement: Option<FluidPlacement>,
    /// `minecraft:encounter_*` keys per dispatcher key; `None` when unregistered.
    encounter_keys: BTreeMap<&'static str, Option<String>>,
}

#[derive(Clone, Copy)]
struct FluidPlacement {
    pos: BlockPos,
    dimension: i32,
    tick: i64,
}
impl Progress {
    pub(super) fn read(t: &Tag) -> Self {
        let mut result = Self::default();
        if let Some(items) = t.get_list("BtaRustAchievements") {
            result.unlocked.extend(items.iter().filter_map(|t| {
                if let Tag::String(s) = t {
                    Some(s.clone())
                } else {
                    None
                }
            }));
        }
        if let Some(fields) = t.get_compound("BtaRustStats") {
            for (k, v) in fields {
                if let Tag::Long(n) = v {
                    result.stats.insert(k.clone(), *n);
                }
            }
        }
        result
    }
    pub(super) fn save(&self, fields: &mut Compound) {
        fields.insert(
            "BtaRustAchievements".into(),
            Tag::List {
                elem_tag: 8,
                items: self.unlocked.iter().cloned().map(Tag::String).collect(),
            },
        );
        fields.insert(
            "BtaRustStats".into(),
            Tag::Compound(
                self.stats
                    .iter()
                    .map(|(k, v)| (k.clone(), Tag::Long(*v)))
                    .collect(),
            ),
        );
    }
}
impl Sim {
    pub fn unlocked_achievements(&self) -> &BTreeSet<String> {
        &self.progress.unlocked
    }
    pub fn restore_achievement_unlocks<'a>(&mut self, keys: impl IntoIterator<Item = &'a str>) {
        for key in keys {
            if let Some(def) = self.registry.achievements.iter().find(|a| a.key == key) {
                let id = achievement_id(def);
                self.progress.unlocked.insert(id.to_owned());
                self.progress.stats.entry(id.to_owned()).or_insert(1);
            }
        }
    }
    /// Java keeps the local player's achievements in one profile across saves.
    pub fn apply_achievement_profile(&mut self, keys: &BTreeSet<String>) {
        for def in &self.registry.achievements {
            let id = achievement_id(def);
            if !keys.contains(&def.key) && self.progress.unlocked.remove(id) {
                self.progress.stats.remove(id);
            }
        }
        self.restore_achievement_unlocks(keys.iter().map(String::as_str));
    }
    pub fn stats(&self) -> &BTreeMap<String, i64> {
        &self.progress.stats
    }
    pub fn clear_stats(&mut self) {
        self.progress = Progress::default();
    }

    /// Grant the chosen achievement's prerequisites, or revoke it and its dependants.
    /// An absent key represents the command's wildcard.
    pub fn command_achievement(&mut self, key: Option<&str>, grant: bool) -> bool {
        let registry = self.registry.clone();
        let achievements = &registry.achievements;
        let target = key.and_then(|key| achievements.iter().find(|def| def.key == key));
        if key.is_some() && target.is_none() {
            return false;
        }
        if grant && target.is_some_and(|def| self.progress.unlocked.contains(achievement_id(def))) {
            return false;
        }
        let lineage = |mut current: usize| {
            let def = &achievements[current];
            let mut chain = vec![def];
            while let Some(parent) = achievements[current]
                .parent_key
                .as_ref()
                .and_then(|key| achievements.iter().position(|entry| &entry.key == key))
            {
                let entry = &achievements[parent];
                if chain.iter().any(|known| known.key == entry.key) {
                    break;
                }
                chain.push(entry);
                current = parent;
            }
            chain
        };
        if grant {
            for (index, def) in achievements.iter().enumerate() {
                if target.is_some_and(|target| target.key != def.key) {
                    continue;
                }
                for parent in lineage(index).into_iter().rev() {
                    if let Some(key) = parent.key.strip_prefix("achievement/") {
                        self.award(key);
                    }
                }
            }
        } else {
            for (index, def) in achievements.iter().enumerate() {
                if target
                    .is_none_or(|target| lineage(index).iter().any(|entry| entry.key == target.key))
                {
                    let id = achievement_id(def);
                    self.progress.unlocked.remove(id);
                    self.progress.stats.remove(id);
                }
            }
        }
        true
    }

    /// The Debug page adds one to each zero-valued stat, keeping existing counts.
    pub fn unlock_all_stats(&mut self) {
        for stat in &self.registry.stats {
            let count = self.progress.stats.entry(stat.key.clone()).or_default();
            if *count == 0 {
                *count = 1;
            }
        }
        for achievement in &self.registry.achievements {
            let id = achievement_id(achievement);
            self.progress.stats.entry(id.to_owned()).or_insert(1);
            if self.progress.unlocked.insert(id.to_owned()) {
                self.progress.toasts.push(id.to_owned());
            }
        }
    }

    pub fn drain_achievement_toasts(&mut self) -> Vec<String> {
        std::mem::take(&mut self.progress.toasts)
    }
    pub fn award(&mut self, key: &str) {
        let Some(def) = self
            .registry
            .achievements
            .iter()
            .find(|a| a.key.strip_prefix("achievement/") == Some(key))
        else {
            return;
        };
        if let Some(parent) = &def.parent_key
            && !self.registry.achievements.iter().any(|candidate| {
                &candidate.key == parent
                    && self.progress.unlocked.contains(achievement_id(candidate))
            })
        {
            return;
        }
        let id = achievement_id(def);
        let unlocked = self.progress.unlocked.contains(id);
        let previous = self
            .progress
            .stats
            .get(id)
            .copied()
            .unwrap_or(i64::from(unlocked));
        let count = (previous as i32).wrapping_add(1);
        if count > 0 {
            self.progress.stats.insert(id.to_owned(), i64::from(count));
            if !unlocked {
                self.progress.unlocked.insert(id.to_owned());
                self.progress.toasts.push(id.to_owned());
            }
        } else {
            self.progress.stats.remove(id);
            self.progress.unlocked.remove(id);
        }
    }
    /// STAT-23: `Player.onLivingUpdate` counts every entity near the body, and
    /// `Player.hurt` every attacker.
    pub(super) fn record_contacts(&mut self) {
        if self.player.health > 0 && !self.player.dead {
            let contacts = self.entities.player_contacts(self.player.bounds());
            self.player.encounters.extend(contacts);
        }
        while let Some(key) = self.player.encounters.pop() {
            self.count_encounter(key);
        }
    }

    pub(super) fn count_stat(&mut self, key: &str, n: i64) {
        if n <= 0 {
            return;
        }
        if !self.progress.stats.contains_key(key)
            && !self.registry.stats.iter().any(|s| s.key == key)
        {
            return;
        }
        let val = self.progress.stats.entry(key.into()).or_default();
        *val = val.saturating_add(n);
    }
    /// `Player.mobEncounterStats`: the dispatcher key's encounter counter.
    pub(super) fn count_encounter(&mut self, entity_key: &'static str) {
        if !self.progress.encounter_keys.contains_key(entity_key) {
            let key = format!("minecraft:encounter_{}", entity_key.replace(':', "_"));
            let registered = self.progress.stats.contains_key(&key)
                || self.registry.stats.iter().any(|stat| stat.key == key);
            self.progress
                .encounter_keys
                .insert(entity_key, registered.then_some(key));
        }
        if let Some(Some(key)) = self.progress.encounter_keys.get(entity_key) {
            let value = self.progress.stats.entry(key.clone()).or_default();
            *value = value.saturating_add(1);
        }
    }
    /// STAT-20: apply the statistic callbacks the player raised this tick.
    pub(super) fn flush_player_stats(&mut self) {
        let events = std::mem::take(&mut self.player.stat_events);
        if events.jumps > 0 {
            self.count_stat("minecraft:jump", i64::from(events.jumps));
        }
        if events.damage_taken > 0 {
            self.count_stat("minecraft:damage_taken", events.damage_taken);
        }
        // MobZombiePig.tick: only while Most Wanted is not yet counted.
        if events.most_wanted
            && self
                .progress
                .stats
                .get("minecraft:achievement/most_wanted")
                .is_none_or(|&count| count <= 0)
        {
            self.award("most_wanted");
        }
    }
    /// `ItemStack.useItemOnBlock`, `hitEntity` and `onBlockDestroyed` count a use.
    pub(super) fn item_used(&mut self, id: u16) {
        self.item_stat(id, "used", 1);
    }
    /// `ItemStack.damageItem` counts a break when the player's tool wears out.
    pub(super) fn item_broken(&mut self, id: u16) {
        self.item_stat(id, "broken", 1);
    }
    pub(super) fn item_stat(&mut self, id: u16, action: &str, count: u16) {
        if let Some(item) = self.registry.items.iter().find(|i| i.id == id) {
            let key = format!("{}_stat_{action}", item.namespace_id);
            self.count_stat(&key, i64::from(count));
        }
    }
    pub(super) fn harvested_block(&mut self, id: u16) {
        if let Some(block) = self.registry.blocks.iter().find(|block| block.id == id) {
            let key = format!("{}_stat_mined", block.namespace_id);
            self.count_stat(&key, 1);
        }
        if matches!(id, 1..=4 | 7 | 803 | 1032)
            && ["stone", "basalt", "limestone", "granite", "permafrost"]
                .into_iter()
                .all(|stone| {
                    self.progress
                        .stats
                        .get(&format!("minecraft:block/{stone}_stat_mined"))
                        .is_some_and(|&count| count > 0)
                })
        {
            self.award("collect_stone");
        }
    }
    pub(super) fn record_mounted_travel(&mut self, last_position: DVec3, seat: DVec3) {
        use entities::{MobSpecies, WorldEntityKind};
        let Some((kind, grounded, wet)) = self.mounted.and_then(|id| self.entities.rider_stats(id))
        else {
            return;
        };
        let delta = seat - last_position;
        let distance = (delta.length() as f32 * 100.0).round() as i64;
        match kind {
            WorldEntityKind::Minecart if distance > 0 => {
                self.count_stat("minecraft:travel_minecart", distance);
                if let Some(start) = self.progress.minecart_trip {
                    if start.distance_squared(seat) >= 1_000_000.0 {
                        self.award("on_a_rail");
                    }
                } else {
                    self.progress.minecart_trip = Some(seat.floor());
                }
            }
            WorldEntityKind::Boat => self.count_stat("minecraft:travel_boat", distance),
            WorldEntityKind::Mob(MobSpecies::Pig) => {
                self.count_stat("minecraft:travel_pig", distance);
                if grounded || wet {
                    if grounded && !wet && self.progress.rider_fall_distance > 5.0 {
                        self.award("fly_pig");
                    }
                    self.progress.rider_fall_distance = 0.0;
                } else if delta.y < 0.0 {
                    self.progress.rider_fall_distance -= delta.y as f32;
                }
            }
            _ => {}
        }
    }

    pub(super) fn end_riding(&mut self) {
        self.progress.minecart_trip = None;
        self.progress.rider_fall_distance = 0.;
    }

    pub(super) fn record_player_movement(&mut self) {
        let motion = self.player.movement_stats;
        if motion.acid && !self.player.gamemode.invulnerable() {
            self.progress.acid_contact_ticks = self.progress.acid_contact_ticks.saturating_add(1);
            if self.progress.acid_contact_ticks > 200 {
                self.award("acid_bath");
            }
        } else {
            self.progress.acid_contact_ticks = 0;
        }
        if self.mounted.is_some() {
            return;
        }
        if motion.landed >= 2.0 {
            self.count_stat(
                "minecraft:travel_fall",
                (motion.landed * 100.0).round() as i64,
            );
        }
        let horizontal = (motion.delta.x.hypot(motion.delta.z) as f32 * 100.0).round() as i64;
        if motion.submerged {
            self.count_stat(
                "minecraft:travel_dive",
                (motion.delta.length() as f32 * 100.0).round() as i64,
            );
        } else if motion.water {
            self.count_stat("minecraft:travel_swim", horizontal);
            if horizontal > 0 && self.dimension == 1 {
                self.award("swim_nether");
            }
        } else if motion.climbing {
            self.count_stat(
                "minecraft:travel_climb",
                (motion.delta.y * 100.0).round() as i64,
            );
        } else if self.player.grounded {
            self.count_stat("minecraft:travel_walk", horizontal);
        } else if horizontal > 25 {
            self.count_stat("minecraft:travel_fly", horizontal);
        }
    }

    pub(super) fn record_nether_progress(&mut self) {
        if self.dimension != 1 {
            return;
        }
        if !self.ticks.is_multiple_of(100) {
            return;
        }
        let pos = BlockPos::from_coords(self.player.position.to_array());
        let key = match self.world.biome_at(pos) {
            Some("minecraft:nether.sulfur_pools") => "discover_sulfurpools",
            Some("minecraft:nether.volcanic_islands") => "discover_volcanicislands",
            Some("minecraft:nether.crystal_forest" | "minecraft:nether.crystal_plains") => {
                "discover_crystalforest"
            }
            Some("minecraft:nether.old_world" | "minecraft:nether.old_world.desert") => {
                "discover_oldworld"
            }
            _ => return,
        };
        self.award(key);
    }

    pub fn record_dimension_transition(&mut self, scaled_position: DVec3) {
        if !self.player.dead
            && self
                .progress
                .dimension_entry
                .is_some_and(|entry| entry.distance_squared(scaled_position) > 64_000_000.0)
        {
            self.award("fast_travel");
        }
        self.progress.dimension_entry = Some(scaled_position.floor());
    }

    pub fn crafted_recipe(&mut self, item: ItemStack, acid_conversion: bool) {
        self.receive_item(item, true);
        if acid_conversion {
            self.award("acid_cobble_conversion");
        }
    }

    pub(super) fn record_mob_kill(&mut self, species: entities::MobSpecies) {
        use entities::MobSpecies::*;
        self.player.score = self.player.score.wrapping_add(species.kill_score());
        self.count_stat("minecraft:kills_mob", 1);
        if matches!(
            species,
            Zombie
                | ArmoredZombie
                | ZombiePigman
                | Creeper
                | Skeleton
                | Spider
                | Giant
                | Snowman
                | Scorpion
        ) {
            self.award("kill_enemy");
        }
    }

    pub(super) fn note_fluid_placement(
        &mut self,
        state: crate::bucket::BucketContent,
        pos: BlockPos,
    ) {
        use crate::bucket::BucketContent::{Acid, Water};
        let placement = Some(FluidPlacement {
            pos,
            dimension: self.dimension,
            tick: self
                .world
                .storage
                .as_ref()
                .map_or(self.ticks as i64, |save| save.level.total_time),
        });
        match state {
            Water => self.progress.last_water_placement = placement,
            Acid => self.progress.last_acid_placement = placement,
            _ => {}
        }
    }

    pub(super) fn record_acid_hardening(&mut self, pos: BlockPos, formed: u16) {
        let tick = self
            .world
            .storage
            .as_ref()
            .map_or(self.ticks as i64, |save| save.level.total_time);
        let recent = |entry: Option<FluidPlacement>| {
            entry.is_some_and(|entry| {
                let dx = f64::from(entry.pos.x) - f64::from(pos.x);
                let dy = f64::from(entry.pos.y) - f64::from(pos.y);
                let dz = f64::from(entry.pos.z) - f64::from(pos.z);
                entry.dimension == self.dimension
                    && tick.wrapping_sub(entry.tick) <= 240
                    && dx * dx + dy * dy + dz * dz <= 256.0
            })
        };
        let acid = recent(self.progress.last_acid_placement);
        if formed == SULFUR && (acid || recent(self.progress.last_water_placement)) {
            self.award("acid_sulfur_conversion");
        } else if matches!(formed, STONE | GRANITE | BASALT | LIMESTONE) && acid {
            self.award("acid_stone_generation");
        }
    }

    pub fn armor_slot_changed(&mut self) {
        let mut chainmail = 0;
        let mut materials = BTreeSet::new();
        for item in self.player.armor.into_iter().flatten() {
            if matches!(item.id, 16430..=16433) && item.meta == 0 {
                chainmail += 1;
            }
            let material = match item.id {
                16426..=16429 => "leather",
                16430..=16433 => "chainmail",
                16434..=16437 => "iron",
                16438..=16441 => "diamond",
                16442..=16445 => "gold",
                16489..=16492 => "steel",
                // These armor-slot items share Java's null material.
                QUIVER | QUIVER_GOLD | 16527 => "",
                _ => continue,
            };
            materials.insert(material);
        }
        if chainmail == 4 {
            self.award("get_chainmail");
        }
        if materials.len() >= 4 {
            self.award("all_armor_types");
        }
    }

    fn has_picked_up(&self, item_id: u16) -> bool {
        self.registry.items.iter().any(|item| {
            item.id == item_id
                && self
                    .progress
                    .stats
                    .get(&format!("{}_stat_picked_up", item.namespace_id))
                    .is_some_and(|&count| count > 0)
        })
    }

    pub(super) fn picked_up_item(&mut self, item: ItemStack, fully_collected: bool) {
        self.receive_item(item, false);
        if fully_collected {
            self.count_inventory_pickup(item.id);
        }
        let group = match item.id {
            16520..=16523 => (16520..=16523, "caught_em_all"),
            18384..=18395 => (18384..=18395, "all_music_discs"),
            _ => return,
        };
        if group.0.into_iter().all(|id| self.has_picked_up(id)) {
            self.award(group.1);
        }
    }

    pub fn count_inventory_pickup(&mut self, item_id: u16) {
        self.item_stat(item_id, "picked_up", 1);
    }

    pub(super) fn receive_item(&mut self, s: ItemStack, crafted: bool) {
        if crafted {
            self.item_stat(s.id, "crafted", s.count);
        }
        // 8.0.1 SlotResult compares ItemBucket.getState() to STATE_ICECREAM
        // by reference. The pooled ID never equals the constant by identity,
        // so none of the four ice cream recipes awards craft_icecream.
        let key = match (crafted, s.id) {
            (false, 280..=287 | 1072) => "mine_wood",
            (false, 16462) => "kill_cow",
            (false, DIAMOND) => "get_diamonds",
            (false, 16488) => "get_nethercoal",
            (false, 16555) => "collect_rubyglass",
            (false, 233) => "collect_pumice",
            (false, ICE) => "crush_blocks",
            (_, 16498) => "obtain_steel",
            (true, WORKBENCH) => "build_workbench",
            (true, TOOL_PICKAXE_WOOD) => "build_pickaxe",
            (
                true,
                TOOL_PICKAXE_STONE | TOOL_PICKAXE_IRON | TOOL_PICKAXE_GOLD | TOOL_PICKAXE_DIAMOND
                | TOOL_PICKAXE_STEEL,
            ) => {
                self.award("build_better_pickaxe");
                "build_pickaxe"
            }
            (true, 16395 | 16396 | 16400 | 16404 | 16411 | 16493) => "build_sword",
            (true, FURNACE_STONE_IDLE) => "build_furnace",
            (true, FURNACE_BLAST_IDLE) => "blast_furnace",
            (true, 16563) => "craft_steel_bucket",
            (true, FOOD_CAKE) => "bake_cake",
            (true, FOOD_PUMPKIN_PIE) => "craft_pumpkin_pie",
            (true, HANDCANNON_UNLOADED) => "craft_hand_cannon",
            (true, 824) => "craft_conduit",
            (true, 16430..=16433) => "repair_armor",
            (true, 16418..=16422 | 16497) => "build_hoe",
            _ => return,
        };
        self.award(key);
    }
    pub fn smelted_item(&mut self, s: ItemStack) {
        self.item_stat(s.id, "crafted", s.count);
        match s.id {
            16393 => self.award("acquire_iron"),
            FOOD_BREAD => self.award("make_bread"),
            FOOD_FISH_COOKED => self.award("cook_fish"),
            _ => {}
        }
    }
}

fn achievement_id(def: &bta_core::registry::AchievementDef) -> &str {
    if def.id.is_empty() { &def.key } else { &def.id }
}

#[cfg(test)]
mod tests;
