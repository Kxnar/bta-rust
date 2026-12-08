//! The achievement tree, client profile unlocks, and achievement toasts.

use super::{CONTAINER_TEXT, GuiContext, GuiState, Ui, WHITE, draw_item_icon, wrap};
use crate::config::key_display;
use bta_core::registry::{AchievementDef, RegistryBundle};
use bta_world::ItemStack;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::time::Instant;

/// Seconds a toast stays (including its slide in/out).
pub(crate) const TOAST_SECONDS: f32 = 3.0;

#[derive(Default)]
pub(crate) struct Achievements {
    unlocked: BTreeSet<String>,
    toasts: VecDeque<(String, Instant)>,
    path: Option<PathBuf>,
    /// The simulation's statistics (`Sim::stats`: blocks mined, items crafted, kills...).
    pub(crate) stats: BTreeMap<String, i64>,
}

pub(crate) fn default_path() -> PathBuf {
    crate::config::data_dir().join("achievements.json")
}

impl Achievements {
    pub(crate) fn load(path: PathBuf) -> Self {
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
    pub(crate) fn sync_from_sim<'a>(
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

    pub(crate) fn wipe(&mut self) {
        self.unlocked.clear();
        self.stats.clear();
        self.toasts.clear();
        self.save();
    }

    fn save(&self) {
        if let Some(p) = &self.path
            && let Ok(json) = serde_json::to_vec(&self.unlocked)
        {
            let _ = crate::config::write_atomic(p, &json);
        }
    }

    pub(crate) fn is_unlocked(&self, key: &str) -> bool {
        self.unlocked.contains(key)
    }

    /// Unlockable when its parent is unlocked (or it has none).
    pub(crate) fn can_unlock(&self, a: &AchievementDef) -> bool {
        a.parent_key.as_ref().is_none_or(|p| self.is_unlocked(p))
    }

    pub(crate) fn restore_into_sim(&self, sim: &mut bta_world::Sim) {
        sim.restore_achievement_unlocks(self.unlocked.iter().map(String::as_str));
    }

    pub(crate) fn collect_sim_progress(&mut self, sim: &mut bta_world::Sim) {
        let toasts = sim.drain_achievement_toasts();
        self.sync_from_sim(&sim.registry, toasts.iter().map(String::as_str), true);
    }

    /// The toast to draw now with its age in seconds (older ones expire).
    pub(crate) fn current_toast(&mut self) -> Option<(String, f32)> {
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
pub(crate) fn toast_slide(age: f32) -> f32 {
    let t = age / TOAST_SECONDS;
    let edge = if t < 0.5 { t * 2.0 } else { (1.0 - t) * 2.0 };
    let e = (1.0 - edge * 4.0).clamp(0.0, 1.0);
    e * e * e
}

/// Pan and page of the achievement tree screen.
#[derive(Clone, Debug, Default)]
pub(crate) struct AchievementView {
    pub(crate) page: i32,
    pub(crate) scroll: Option<[f32; 2]>,
    drag: Option<[f32; 2]>,
}

fn ax(a: &bta_core::registry::AchievementDef) -> i32 {
    a.x.unwrap_or(0)
}

fn ay(a: &bta_core::registry::AchievementDef) -> i32 {
    a.y.unwrap_or(0)
}

impl GuiState {
    /// "Achievement get!" toast sliding down at the top right.
    pub(super) fn draw_toast(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>) {
        let Some((key, age)) = self.achievements.current_toast() else {
            return;
        };
        if age > TOAST_SECONDS {
            return;
        }
        let Some(a) = ctx
            .assets
            .registry
            .achievements
            .iter()
            .find(|a| a.key == key)
        else {
            return;
        };
        let y = -32.0 * toast_slide(age);
        let x = ui.lw - 160.0;
        if !ui.sheet("toast", [0.0, 0.0, 160.0, 32.0], x, y) {
            ui.panel([x, y, 160.0, 32.0]);
        }
        ui.text(x + 30.0, y + 7.0, "Achievement get!", [255, 255, 0, 255]);
        let name = ctx.assets.lang.translate(&a.name_key).to_string();
        ui.text(x + 30.0, y + 18.0, &name, WHITE);
        draw_item_icon(
            ui,
            ctx,
            ItemStack {
                id: a.icon_item_id,
                count: 1,
                meta: a.icon_meta.max(0),
            },
            x + 8.0,
            y + 8.0,
            16.0,
        );
    }

    /// `ScreenAchievements`: the achievement tree with pan, pages and tooltips.
    pub(super) fn achievements_screen(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>) {
        ui.world_scrim();
        let reg = &ctx.assets.registry;
        let (lw, lh) = (ui.lw, ui.lh);
        let (w, h) = (256.0, 202.0);
        let (gx, gy) = (((lw - w) / 2.0).floor(), ((lh - h) / 2.0).floor());
        ui.panel([gx, gy, w, h]);
        let area = [gx + 16.0, gy + 17.0, 224.0, 155.0];
        let page = self.ach_view.page;
        let nodes: Vec<_> = reg
            .achievements
            .iter()
            .filter(|a| a.page.unwrap_or(0) as i32 == page)
            .collect();
        let (minx, maxx, miny, maxy) =
            nodes
                .iter()
                .fold((i32::MAX, i32::MIN, i32::MAX, i32::MIN), |m, a| {
                    (
                        m.0.min(ax(a)),
                        m.1.max(ax(a)),
                        m.2.min(ay(a)),
                        m.3.max(ay(a)),
                    )
                });
        let bounds = if nodes.is_empty() {
            [0.0, 0.0, 0.0, 0.0]
        } else {
            [
                minx as f32 * 24.0 - 112.0,
                maxx as f32 * 24.0 - 112.0 + 26.0,
                miny as f32 * 24.0 - 77.0,
                maxy as f32 * 24.0 - 77.0 + 26.0,
            ]
        };
        let mut scroll = self
            .ach_view
            .scroll
            .unwrap_or([(bounds[0] + bounds[1]) / 2.0, (bounds[2] + bounds[3]) / 2.0]);
        // Drag to pan.
        if ui.input.down && (ui.hovered(area) || self.ach_view.drag.is_some()) {
            if let Some(last) = self.ach_view.drag {
                scroll[0] -= ui.mouse[0] - last[0];
                scroll[1] -= ui.mouse[1] - last[1];
            }
            self.ach_view.drag = Some(ui.mouse);
        } else {
            self.ach_view.drag = None;
        }
        scroll[0] = scroll[0].clamp(bounds[0].min(bounds[1]), bounds[0].max(bounds[1]));
        scroll[1] = scroll[1].clamp(bounds[2].min(bounds[3]), bounds[2].max(bounds[3]));
        self.ach_view.scroll = Some(scroll);
        // Background: darkened dirt that scrolls with the tree.
        ui.fill(area, [0, 0, 0, 255]);
        ui.dirt(area, [56, 48, 40, 255]);
        let to_screen = |ax: i32, ay: i32| {
            [
                (area[0] + ax as f32 * 24.0 - scroll[0]).floor(),
                (area[1] + ay as f32 * 24.0 - scroll[1]).floor(),
            ]
        };
        let clip = |r: [f32; 4]| -> Option<[f32; 4]> {
            let x0 = r[0].max(area[0]);
            let y0 = r[1].max(area[1]);
            let x1 = (r[0] + r[2]).min(area[0] + area[2]);
            let y1 = (r[1] + r[3]).min(area[1] + area[3]);
            (x1 > x0 && y1 > y0).then_some([x0, y0, x1 - x0, y1 - y0])
        };
        let pulse =
            ((self.gui_tick() as f32 / 20.0 * std::f32::consts::TAU / 2.0).sin() > 0.6) as u8;
        // Parent links.
        for a in &nodes {
            let Some(parent) = a
                .parent_key
                .as_ref()
                .and_then(|p| nodes.iter().find(|n| &n.key == p))
            else {
                continue;
            };
            let done = self.achievements.is_unlocked(&a.key);
            let can = self.achievements.can_unlock(a);
            let color = if done {
                [0x70, 0x70, 0x70, 255]
            } else if can {
                [0, 255, 0, if pulse == 1 { 255 } else { 130 }]
            } else {
                [0, 0, 0, 255]
            };
            let [cx, cy] = to_screen(ax(a), ay(a)).map(|v| v + 11.0);
            let [px, py] = to_screen(ax(parent), ay(parent)).map(|v| v + 11.0);
            let hseg = [cx.min(px), cy, (cx - px).abs() + 1.0, 1.0];
            let vseg = [px, cy.min(py), 1.0, (cy - py).abs() + 1.0];
            for seg in [hseg, vseg] {
                if let Some(r) = clip(seg) {
                    ui.fill(r, color);
                }
            }
        }
        // Nodes.
        let mut tip = None;
        for a in &nodes {
            let [x, y] = to_screen(ax(a), ay(a));
            if x < area[0] - 2.0
                || y < area[1] - 2.0
                || x + 24.0 > area[0] + area[2] + 2.0
                || y + 24.0 > area[1] + area[3] + 2.0
            {
                continue;
            }
            let done = self.achievements.is_unlocked(&a.key);
            let can = self.achievements.can_unlock(a);
            let hidden = a.is_secret && !done;
            let b: u8 = if done {
                255
            } else if can {
                if pulse == 1 { 190 } else { 160 }
            } else {
                76
            };
            let frame = if hidden {
                "ach_secret"
            } else if a.is_special {
                "ach_special"
            } else {
                "ach_normal"
            };
            if !ui.sheet_tinted(
                frame,
                [0.0, 0.0, 26.0, 26.0],
                [x - 2.0, y - 2.0, 26.0, 26.0],
                [b, b, b, 255],
            ) {
                ui.fill([x - 2.0, y - 2.0, 26.0, 26.0], [b / 2, b / 2, b / 2, 255]);
            }
            if !hidden {
                draw_item_icon(
                    ui,
                    ctx,
                    ItemStack {
                        id: a.icon_item_id,
                        count: 1,
                        meta: a.icon_meta.max(0),
                    },
                    x + 3.0,
                    y + 3.0,
                    16.0,
                );
                if !done {
                    ui.fill(
                        [x + 3.0, y + 3.0, 16.0, 16.0],
                        [0, 0, 0, if can { 90 } else { 170 }],
                    );
                }
            }
            if ui.hovered([x - 2.0, y - 2.0, 26.0, 26.0]) && ui.hovered(area) {
                tip = Some(*a);
            }
        }
        ui.text_flat(gx + 15.0, gy + 5.0, "Achievements", CONTAINER_TEXT);
        let pages = reg
            .achievements
            .iter()
            .map(|a| a.page.unwrap_or(0) as i32)
            .max()
            .unwrap_or(0)
            + 1;
        let label = if page == 1 { "Nether" } else { "Overworld" };
        if ui.button([gx + 16.0, gy + h - 26.0, 80.0, 20.0], label, pages > 1) {
            self.ach_view.page = (page + 1) % pages;
            self.ach_view.scroll = None;
        }
        let count = format!(
            "{}/{}",
            nodes
                .iter()
                .filter(|a| self.achievements.is_unlocked(&a.key))
                .count(),
            nodes.len()
        );
        ui.text_flat(gx + 104.0, gy + h - 20.0, &count, CONTAINER_TEXT);
        if ui.button([gx + w - 96.0, gy + h - 26.0, 80.0, 20.0], "Done", true) {
            self.pop();
        }
        if let Some(a) = tip {
            let done = self.achievements.is_unlocked(&a.key);
            let hidden = a.is_secret && !done;
            let name = if hidden {
                "???".to_string()
            } else {
                ctx.assets.lang.translate(&a.name_key).to_string()
            };
            let color = if a.is_special { "§e" } else { "§f" };
            let mut lines = vec![format!("{color}{name}")];
            let desc = if hidden {
                "Keep playing to discover this achievement.".to_string()
            } else {
                ctx.assets
                    .lang
                    .translate(&a.desc_key)
                    .replace("%1$s", &key_display(ctx.config.key_for("inventory")))
            };
            lines.extend(wrap(ui, &desc, 120.0).into_iter().map(|l| format!("§7{l}")));
            if done {
                lines.push("§9Taken!".into());
            } else if !self.achievements.can_unlock(a)
                && let Some(p) = a
                    .parent_key
                    .as_ref()
                    .and_then(|p| reg.achievements.iter().find(|x| &x.key == p))
            {
                lines.push(format!(
                    "§cRequires '{}'",
                    ctx.assets.lang.translate(&p.name_key)
                ));
            }
            ui.tooltip(&lines);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ach(key: &str, parent: Option<&str>) -> AchievementDef {
        serde_json::from_value(serde_json::json!({
            "key": key, "parent_key": parent, "name_key": key, "desc_key": key,
            "icon_item_id": 1, "page": 0, "x": 0, "y": 0, "is_special": false, "is_secret": false
        }))
        .unwrap()
    }

    #[test]
    fn sim_unlocks_mirror_and_persist() {
        let reg = RegistryBundle {
            achievements: vec![
                ach("achievement/open_inventory", None),
                ach("achievement/mine_wood", Some("achievement/open_inventory")),
            ],
            ..Default::default()
        };
        let path = std::env::temp_dir().join(format!("bta-ach-{}.json", std::process::id()));
        let mut a = Achievements::load(path.clone());
        assert_eq!(
            a.sync_from_sim(
                &reg,
                ["achievement/open_inventory", "achievement/mine_wood"],
                true
            )
            .len(),
            2
        );
        assert!(a.current_toast().is_some());
        let back = Achievements::load(path.clone());
        assert_eq!(back.unlocked.len(), 2);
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
