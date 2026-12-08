use super::*;
use bta_core::nbt::{Compound, NbtTag as Tag};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Progress {
    unlocked: BTreeSet<String>,
    stats: BTreeMap<String, i64>,
    toasts: Vec<String>,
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
    pub fn stats(&self) -> &BTreeMap<String, i64> {
        &self.progress.stats
    }
    pub fn clear_stats(&mut self) {
        self.progress = Progress::default();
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
            if self.progress.unlocked.insert(achievement.id.clone()) {
                self.progress.toasts.push(achievement.id.clone());
            }
        }
    }

    pub fn drain_achievement_toasts(&mut self) -> Vec<String> {
        std::mem::take(&mut self.progress.toasts)
    }
    pub(super) fn award(&mut self, key: &str) {
        let Some(def) = self
            .registry
            .achievements
            .iter()
            .find(|a| a.key.strip_prefix("achievement/") == Some(key))
        else {
            return;
        };
        if self.progress.unlocked.insert(def.id.clone()) {
            self.player.score = self.player.score.saturating_add(1);
            self.progress.toasts.push(def.id.clone());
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
    pub(super) fn item_stat(&mut self, id: u16, action: &str, count: u16) {
        if let Some(item) = self.registry.items.iter().find(|i| i.id == id) {
            let key = format!("{}_stat_{action}", item.namespace_id);
            self.count_stat(&key, i64::from(count));
        }
    }
    pub(super) fn receive_item(&mut self, s: ItemStack, crafted: bool) {
        self.item_stat(s.id, if crafted { "crafted" } else { "picked_up" }, s.count);
        let key = match (crafted, s.id) {
            (false, 280..=287) => "mine_wood",
            (false, 16462) => "kill_cow",
            (false, DIAMOND) => "get_diamonds",
            (false, 16488) => "get_nethercoal",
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
            (true, 16418..=16422 | 16497) => "build_hoe",
            _ => return,
        };
        self.award(key);
    }
    pub(super) fn smelted_item(&mut self, s: ItemStack) {
        self.item_stat(s.id, "crafted", s.count);
        match s.id {
            16393 => self.award("acquire_iron"),
            FOOD_BREAD => self.award("make_bread"),
            FOOD_FISH_COOKED => self.award("cook_fish"),
            16498 => self.award("obtain_steel"),
            _ => {}
        }
    }
}
