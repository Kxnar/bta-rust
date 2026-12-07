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
        let key = match s.id {
            280..=287 => "mine_wood",
            WORKBENCH if crafted => "build_workbench",
            TOOL_PICKAXE_WOOD if crafted => "build_pickaxe",
            TOOL_PICKAXE_STONE if crafted => "build_better_pickaxe",
            FURNACE_STONE_IDLE if crafted => "build_furnace",
            16393 => "acquire_iron",
            DIAMOND => "get_diamonds",
            FURNACE_BLAST_IDLE if crafted => "blast_furnace",
            16488 => "get_nethercoal",
            16563 if crafted => "craft_steel_bucket",
            FOOD_BREAD if crafted => "make_bread",
            FOOD_CAKE if crafted => "bake_cake",
            16418..=16422 | 16497 if crafted => "build_hoe",
            _ => {
                if self
                    .registry
                    .items
                    .iter()
                    .any(|i| i.id == s.id && i.namespace_id == "minecraft:item/ingot_steel")
                {
                    "obtain_steel"
                } else {
                    return;
                }
            }
        };
        self.award(key);
    }
}
