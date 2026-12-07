//! Achievement progress (`StatFileWriter`): the 57 BTA 8.0.1 achievements from the
//! registry, unlock rules for the ones the client can observe, persistence in the data
//! directory, and the "Achievement get!" toast queue.

use bta_core::registry::{AchievementDef, RegistryBundle};
use bta_world::ItemStack;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::time::Instant;

/// Seconds a toast stays (including its slide in/out).
pub const TOAST_SECONDS: f32 = 3.0;

/// What the player just did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    OpenInventory,
    OpenGuidebook,
    Pickup(ItemStack),
    Crafted(ItemStack),
    Smelted(ItemStack),
    /// Entered dimension (0 overworld, 1 nether).
    Dimension(i32),
    /// Swimming in a liquid while in the Nether.
    NetherSwim,
}

/// Item namespace predicate of an unlock rule.
type ItemRule = fn(&str) -> bool;

/// Unlock rules: `(achievement key, trigger kind, item namespace predicate)`.
fn rule(key: &str) -> Option<(&'static str, ItemRule)> {
    Some(match key.trim_start_matches("achievement/") {
        "mine_wood" => ("pickup", |n| n.starts_with("minecraft:block/log_")),
        "build_workbench" => ("craft", |n| n == "minecraft:block/workbench"),
        "build_pickaxe" => ("craft", |n| n.starts_with("minecraft:item/tool_pickaxe_")),
        "build_better_pickaxe" => ("craft", |n| {
            n.starts_with("minecraft:item/tool_pickaxe_") && !n.ends_with("_wood")
        }),
        "build_furnace" => ("craft", |n| n.starts_with("minecraft:block/furnace_stone")),
        "build_hoe" => ("craft", |n| n.starts_with("minecraft:item/tool_hoe_")),
        "build_sword" => ("craft", |n| n.starts_with("minecraft:item/tool_sword_")),
        "make_bread" => ("craft", |n| n == "minecraft:item/food_bread"),
        "bake_cake" => ("craft", |n| n == "minecraft:item/food_cake"),
        "craft_pumpkin_pie" => ("craft", |n| n == "minecraft:item/food_pumpkin_pie"),
        "craft_icecream" => ("craft", |n| n.contains("icecream")),
        "on_a_rail" => ("craft", |n| n == "minecraft:block/rail"),
        "craft_hand_cannon" => ("craft", |n| n.starts_with("minecraft:item/handcannon")),
        "craft_conduit" => ("craft", |n| n == "minecraft:block/conduit"),
        "craft_steel_bucket" => ("craft", |n| n == "minecraft:item/bucket_steel"),
        "blast_furnace" => ("craft", |n| n.starts_with("minecraft:block/furnace_blast")),
        "acquire_iron" => ("smelt", |n| n == "minecraft:item/ingot_iron"),
        "cook_fish" => ("smelt", |n| n == "minecraft:item/food_fish_cooked"),
        "obtain_steel" => ("smelt", |n| n == "minecraft:item/ingot_steel"),
        "get_diamonds" => ("pickup", |n| n == "minecraft:item/diamond"),
        "get_nethercoal" => ("pickup", |n| n == "minecraft:item/nethercoal"),
        "collect_rubyglass" => ("pickup", |n| n == "minecraft:item/rubyglass_crystal"),
        "collect_pumice" => ("pickup", |n| n.starts_with("minecraft:block/pumice")),
        "collect_stone" => ("pickup", |n| n.starts_with("minecraft:block/cobble_")),
        "get_chainmail" => ("craft", |n| n.contains("chainmail")),
        _ => return None,
    })
}

#[derive(Default)]
pub struct Achievements {
    unlocked: BTreeSet<String>,
    toasts: VecDeque<(String, Instant)>,
    path: Option<PathBuf>,
    /// The simulation's statistics (`Sim::stats`: blocks mined, items crafted, kills...).
    pub stats: BTreeMap<String, i64>,
}

pub fn default_path() -> PathBuf {
    crate::config::data_dir().join("achievements.json")
}

impl Achievements {
    pub fn load(path: PathBuf) -> Self {
        let unlocked = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<BTreeSet<String>>(&b).ok())
            .unwrap_or_default();
        Self {
            unlocked,
            toasts: VecDeque::new(),
            path: Some(path),
            stats: BTreeMap::new(),
        }
    }

    /// Mirror the simulation's authoritative unlocks. `ids` are the achievement ids
    /// `Sim::unlocked_achievements` / `Sim::drain_achievement_toasts` report; they map
    /// onto registry keys and unlock regardless of parents (the world already decided).
    /// With `toast`, newly mirrored ones slide in. Returns the newly unlocked keys.
    pub fn sync_from_sim<'a>(
        &mut self,
        reg: &RegistryBundle,
        ids: impl IntoIterator<Item = &'a str>,
        toast: bool,
    ) -> Vec<String> {
        let mut out = vec![];
        for id in ids {
            let Some(a) = reg.achievements.iter().find(|a| a.id == id || a.key == id) else {
                continue;
            };
            if self.unlocked.insert(a.key.clone()) {
                if toast {
                    self.toasts.push_back((a.key.clone(), Instant::now()));
                }
                out.push(a.key.clone());
            }
        }
        if !out.is_empty() {
            self.save();
        }
        out
    }

    /// A statistic mirrored from the simulation (0 when never counted).
    pub fn stat(&self, key: &str) -> i64 {
        self.stats.get(key).copied().unwrap_or(0)
    }

    fn save(&self) {
        if let Some(p) = &self.path
            && let Ok(json) = serde_json::to_vec(&self.unlocked)
        {
            let _ = crate::config::write_atomic(p, &json);
        }
    }

    pub fn is_unlocked(&self, key: &str) -> bool {
        self.unlocked.contains(key)
    }

    pub fn count(&self) -> usize {
        self.unlocked.len()
    }

    /// Unlockable when its parent is unlocked (or it has none).
    pub fn can_unlock(&self, a: &AchievementDef) -> bool {
        a.parent_key.as_ref().is_none_or(|p| self.is_unlocked(p))
    }

    /// Unlock `key` if allowed; returns true when newly unlocked (and queues a toast).
    pub fn unlock(&mut self, reg: &RegistryBundle, key: &str) -> bool {
        let Some(a) = reg.achievements.iter().find(|a| a.key == key) else {
            return false;
        };
        if self.is_unlocked(key) || !self.can_unlock(a) {
            return false;
        }
        self.unlocked.insert(key.to_string());
        self.toasts.push_back((key.to_string(), Instant::now()));
        self.save();
        true
    }

    /// Apply a gameplay trigger; returns the newly unlocked keys.
    pub fn trigger(&mut self, reg: &RegistryBundle, t: Trigger) -> Vec<String> {
        let direct = match t {
            Trigger::OpenInventory => Some("achievement/open_inventory"),
            Trigger::OpenGuidebook => Some("achievement/open_guidebook"),
            Trigger::Dimension(1) => Some("achievement/enter_nether"),
            Trigger::NetherSwim => Some("achievement/swim_nether"),
            _ => None,
        };
        if let Some(k) = direct {
            return if self.unlock(reg, k) {
                vec![k.to_string()]
            } else {
                vec![]
            };
        }
        let (kind, stack) = match t {
            Trigger::Pickup(s) => ("pickup", s),
            Trigger::Crafted(s) => ("craft", s),
            Trigger::Smelted(s) => ("smelt", s),
            _ => return vec![],
        };
        let Some(ns) = reg
            .items
            .iter()
            .find(|i| i.id == stack.id)
            .map(|i| i.namespace_id.clone())
        else {
            return vec![];
        };
        // A block item's namespace may be the block's.
        let block_ns = reg
            .items
            .iter()
            .find(|i| i.id == stack.id)
            .and_then(|i| i.block_id)
            .and_then(|b| reg.blocks.iter().find(|d| d.id == b))
            .map(|b| b.namespace_id.clone());
        let mut out = vec![];
        // Unlock in registry order so a parent unlocked by the same event counts.
        let keys: Vec<String> = reg.achievements.iter().map(|a| a.key.clone()).collect();
        for key in keys {
            if let Some((k, pred)) = rule(&key)
                && k == kind
                && (pred(&ns) || block_ns.as_deref().is_some_and(pred))
                && self.unlock(reg, &key)
            {
                out.push(key);
            }
        }
        out
    }

    /// The toast to draw now with its age in seconds (older ones expire).
    pub fn current_toast(&mut self) -> Option<(String, f32)> {
        while let Some((_, at)) = self.toasts.front() {
            if at.elapsed().as_secs_f32() > TOAST_SECONDS {
                self.toasts.pop_front();
                // The next toast starts when the previous one leaves.
                if let Some(next) = self.toasts.front_mut() {
                    next.1 = Instant::now();
                }
            } else {
                break;
            }
        }
        self.toasts
            .front()
            .map(|(k, at)| (k.clone(), at.elapsed().as_secs_f32()))
    }
}

/// Toast slide offset (0 = fully shown, 1 = above the screen), `GuiAchievement`.
pub fn toast_slide(age: f32) -> f32 {
    let t = age / TOAST_SECONDS;
    let edge = if t < 0.5 { t * 2.0 } else { (1.0 - t) * 2.0 };
    let e = (1.0 - edge * 4.0).clamp(0.0, 1.0);
    e * e * e
}

#[cfg(test)]
mod tests {
    use super::*;
    use bta_core::registry::ItemDef;

    fn ach(key: &str, parent: Option<&str>) -> AchievementDef {
        serde_json::from_value(serde_json::json!({
            "key": key, "parent_key": parent, "name_key": key, "desc_key": key,
            "icon_item_id": 1, "page": 0, "x": 0, "y": 0, "is_special": false, "is_secret": false
        }))
        .unwrap()
    }

    #[test]
    fn unlocks_respect_parents_and_persist() {
        let mut reg = RegistryBundle {
            achievements: vec![
                ach("achievement/open_inventory", None),
                ach("achievement/mine_wood", Some("achievement/open_inventory")),
            ],
            ..Default::default()
        };
        reg.items.push(ItemDef {
            id: 9,
            namespace_id: "minecraft:block/log_oak".into(),
            translation_key: String::new(),
            max_stack_size: 64,
            max_damage: 0,
            has_subtypes: false,
            is_block_item: true,
            block_id: None,
            icon_texture: None,
        });
        let path = std::env::temp_dir().join(format!("bta-ach-{}.json", std::process::id()));
        let mut a = Achievements::load(path.clone());
        assert!(
            a.trigger(&reg, Trigger::Pickup(ItemStack::new(9, 1)))
                .is_empty()
        );
        assert_eq!(a.trigger(&reg, Trigger::OpenInventory).len(), 1);
        assert_eq!(
            a.trigger(&reg, Trigger::Pickup(ItemStack::new(9, 1))),
            vec!["achievement/mine_wood".to_string()]
        );
        assert!(a.current_toast().is_some());
        let back = Achievements::load(path.clone());
        assert_eq!(back.count(), 2);
        let _ = std::fs::remove_file(path);
        assert!(toast_slide(TOAST_SECONDS / 2.0) < 1e-6);
        // Simulation unlocks mirror in by id, ignoring parents.
        let mut reg2 = reg.clone();
        reg2.achievements[1].id = "minecraft:mine_wood".into();
        let mut b = Achievements::default();
        assert_eq!(
            b.sync_from_sim(&reg2, ["minecraft:mine_wood"], true),
            vec!["achievement/mine_wood".to_string()]
        );
        assert!(b.is_unlocked("achievement/mine_wood"));
        assert!(b.current_toast().is_some());
        assert!(
            b.sync_from_sim(&reg2, ["minecraft:mine_wood"], true)
                .is_empty()
        );
        assert!((toast_slide(0.0) - 1.0).abs() < 1e-6);
    }
}
