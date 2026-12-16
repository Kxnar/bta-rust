//! The achievement tree, client profile unlocks, and achievement toasts.

mod background;
mod toasts;

use super::{
    GuiContext, GuiState, Rgba, Ui, WHITE, YELLOW, centered_left, draw_item_icon, sheets, wrap,
};
use crate::config::key_display;
use bta_core::registry::{AchievementDef, RegistryBundle};
use bta_render::UiTexture;
use bta_world::ItemStack;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

#[derive(Default)]
pub(crate) struct Achievements {
    unlocked: BTreeSet<String>,
    toasts: toasts::Toasts,
    path: Option<PathBuf>,
    has_profile: bool,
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
            .and_then(|b| serde_json::from_slice::<BTreeSet<String>>(&b).ok());
        Self {
            has_profile: unlocked.is_some(),
            unlocked: unlocked.unwrap_or_default(),
            toasts: toasts::Toasts::default(),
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
                    self.toasts.unlock(a.key.clone());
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
        self.toasts = Default::default();
        self.save();
    }

    fn save(&mut self) {
        self.has_profile = true;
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
        // A legacy world can seed a missing profile. Once the profile exists,
        // old world snapshots must not undo a revoke or a stats wipe.
        if self.has_profile {
            sim.apply_achievement_profile(&self.unlocked);
        }
    }

    pub(crate) fn collect_sim_progress(&mut self, sim: &mut bta_world::Sim) {
        let toasts = sim.drain_achievement_toasts();
        self.sync_from_sim(&sim.registry, toasts.iter().map(String::as_str), true);
        if self.unlocked.len() <= sim.unlocked_achievements().len() {
            return;
        }
        // A revoke removes progress from the profile too, including descendants.
        let before = self.unlocked.len();
        self.unlocked.retain(|key| {
            sim.registry
                .achievements
                .iter()
                .find(|a| a.key == *key)
                .is_none_or(|a| {
                    sim.unlocked_achievements()
                        .contains(if a.id.is_empty() { key } else { &a.id })
                })
        });
        if self.unlocked.len() != before {
            self.save();
        }
    }
}

/// Pan and page of the achievement tree screen.
#[derive(Clone, Debug, Default)]
pub(crate) struct AchievementView {
    background: background::Backdrop,
    page: usize,
    shift: [f64; 2],
    zoom: f64,
    size: [f32; 2],
    drag: Option<[f32; 2]>,
}

fn ax(a: &bta_core::registry::AchievementDef) -> i32 {
    a.x.unwrap_or(0)
}

fn ay(a: &bta_core::registry::AchievementDef) -> i32 {
    a.y.unwrap_or(0)
}

impl GuiState {
    pub(super) fn achievements_screen(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>) {
        let (w, h) = (ui.lw, ui.lh);
        let [mx, my] = ui.mouse.map(f32::trunc);
        let sidebar = (w / 4.).floor();
        let left = sidebar + 8.;
        let bottom = h - 28.;
        let area = [left, TOP, w - left, bottom - TOP];
        let pages_y = TOP + ((area[3] - 40.) / 2.).floor();
        let pad = self.selected_controller(ctx.controllers, &ctx.config.selected_controller);
        let view = &mut self.ach_view;
        if (ui.input.pressed || ui.input.right_pressed || ui.input.middle_pressed)
            && (0. ..=sidebar - 6.).contains(&mx)
            && (pages_y..=pages_y + 40.).contains(&my)
        {
            view.page = usize::from(my > pages_y + 20.);
            view.size = [0.; 2];
            ui.clicks += 1;
        }
        let reg = &ctx.assets.registry;
        let nodes: Vec<_> = reg
            .achievements
            .iter()
            .filter(|a| a.page == Some(view.page))
            .collect();
        let stats = &self.achievements;
        view.update(ui, area, &nodes, pad, ctx.config);
        let zoom = view.zoom as f32;
        let [sx, sy] = view.shift;
        let pos = |a: &AchievementDef, offset: f64| {
            [
                left + area[2] / 2. + ((f64::from(ax(a) * 24) - sx + offset) * view.zoom) as f32,
                TOP + area[3] / 2. + ((f64::from(ay(a) * 24) - sy + offset) * view.zoom) as f32,
            ]
        };
        ui.opaque_base();
        view.background
            .draw(ui, ctx, area, view.page, view.shift, view.zoom);
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let dim = ((ms % 600) as f64 / 600. * std::f64::consts::TAU).sin() >= 0.6;
        // ScreenAchievements draws unlocked links last, including their bends.
        for unlocked in [false, true] {
            for &child in &nodes {
                if stats.is_unlocked(&child.key) != unlocked || stats.hidden(child) {
                    continue;
                }
                let Some(parent) = child
                    .parent_key
                    .as_ref()
                    .and_then(|key| nodes.iter().copied().find(|a| &a.key == key))
                else {
                    continue;
                };
                if stats.hidden(parent) {
                    continue;
                }
                let color = if unlocked {
                    [112, 112, 112, 255]
                } else if stats.can_unlock(child) {
                    let alpha = if dim { 130 } else { 255 };
                    if view.page == 0 {
                        [0, 255, 0, alpha]
                    } else {
                        [255, 0, 0, alpha]
                    }
                } else if view.page == 0 {
                    [0, 0, 0, 255]
                } else {
                    [0, 34, 51, 255]
                };
                let [x, y] = pos(child, 11.);
                let [px, py] = pos(parent, 11.);
                ui.fill([x.min(px), y, (px - x).abs() + 1., 1.], color);
                let y0 = y.min(py) + 1.;
                let y1 = y.max(py);
                ui.fill([px, y0.min(y1), 1., (y1 - y0).abs()], color);
            }
        }
        let mut tip = None;
        for &a in &nodes {
            let [x, y] = pos(a, 0.);
            if x < left - 24. * zoom || y < TOP - 24. * zoom || x > w || y > bottom {
                continue;
            }
            let hidden = stats.hidden(a);
            let b = if stats.is_unlocked(&a.key) {
                255
            } else if !hidden && stats.can_unlock(a) {
                if dim { 153 } else { 204 }
            } else {
                76
            };
            let frame = if a.is_secret {
                "ach_secret"
            } else if a.is_special {
                "ach_special"
            } else {
                "ach_normal"
            };
            ui.sheet_tinted(
                frame,
                [0., 0., 26., 26.],
                [x - 2. * zoom, y - 2. * zoom, 26. * zoom, 26. * zoom],
                [b, b, b, 255],
            );
            if !hidden {
                let brightness = if stats.can_unlock(a) { b } else { 26 };
                super::draw_item_icon_tinted(
                    ui,
                    ctx,
                    ItemStack::with_meta(a.icon_item_id, 1, a.icon_meta.max(0)),
                    [x + 3. * zoom, y + 3. * zoom, 16. * zoom],
                    Some([brightness, brightness, brightness, 255]),
                );
            }
            if (0. ..w).contains(&mx)
                && (TOP..bottom).contains(&my)
                && (x..=x + 22. * zoom).contains(&mx)
                && (y..=y + 22. * zoom).contains(&my)
            {
                tip = Some(a);
            }
        }
        // Draw the opaque surrounding strips after the panel to clip partial
        // frames and posed item icons. Background UVs follow screen coordinates.
        strip(ui, [0., TOP, sidebar, area[3]], 32);
        strip(ui, [sidebar, TOP, 8., area[3]], 64);
        strip(ui, [0., 0., w, TOP], 64);
        strip(ui, [0., bottom, w, 28.], 64);
        let lang = &ctx.assets.lang;
        let cx = (w / 2.).floor();
        let done = ui.button(
            [cx - 100., h - 24., 200., 20.],
            lang.translate("gui.achievements.button.done"),
            true,
        );
        let mut page_tip = None;
        // Both vanilla pages fit in the minimum 320x240 logical resolution.
        for (i, (key, icon)) in [("overworld", 200), ("nether", 800)]
            .into_iter()
            .enumerate()
        {
            let y = pages_y + i as f32 * 20.;
            let hover = (4. ..sidebar - 4.).contains(&mx) && (y..y + 20.).contains(&my);
            let mut count = 0;
            let mut unlocked = 0;
            for a in reg.achievements.iter().filter(|a| a.page == Some(i)) {
                count += 1;
                unlocked += i32::from(stats.is_unlocked(&a.key));
            }
            draw_item_icon(ui, ctx, ItemStack::new(icon, 1), 4., y + 1., 16.);
            if count > 0
                && unlocked == count
                && let Some(star) =
                    sheets::pixel_sprite(ctx.assets, "gui/sprites/screen/achievement/star.png")
            {
                // The 13px source is drawn into an 11px square.
                let [sx, sy] = star.size.map(|n| 11. / n as f32);
                for &(rx, ry, len, rgba) in &star.runs {
                    ui.fill(
                        [
                            12. + f32::from(rx) * sx,
                            y + 9. + f32::from(ry) * sy,
                            f32::from(len) * sx,
                            sy,
                        ],
                        rgba,
                    );
                }
            }
            let color = if hover {
                YELLOW
            } else if view.page == i {
                WHITE
            } else {
                [127, 127, 127, 255]
            };
            ui.text(
                23.,
                y + 6.,
                lang.translate(&format!("gui.achievements.page.{key}.name")),
                color,
            );
            if hover {
                let desc = format!("gui.achievements.page.{key}.desc");
                let mut lines = wrap(ui, lang.translate(&desc), 120.);
                let percent = (100. * f64::from(unlocked) / f64::from(count.max(1))).round();
                let progress = lang
                    .translate("gui.achievements.label.completion")
                    .replace("%1$s", &format!("{percent}%"));
                lines.extend(wrap(ui, &progress, 120.).iter().map(|s| format!("§7{s}")));
                page_tip = Some(lines.join("\n"));
            }
        }
        for (x, width) in [(0., sidebar), (left, w - left)] {
            ui.list
                .linear_fade(ui.px([x, TOP, width, 4.]), [0., 0., 0., 1.], [0, 0, 0, 255]);
            ui.list.linear_fade(
                ui.px([x, bottom - 4., width, 4.]),
                [0., 1., 0., 0.],
                [0, 0, 0, 255],
            );
        }
        if let Some(a) = tip {
            stats.tooltip(ui, ctx, a);
        }
        if let Some(text) = page_tip {
            ui.item_tooltip(&text, 8., -4.);
        }
        let title = lang.translate("gui.achievements.label.title");
        ui.text_flat(centered_left(cx, ui.width(title).ceil()), 5., title, WHITE);
        if done {
            self.pop();
        }
    }
}

const TOP: f32 = 24.;

fn strip(ui: &mut Ui<'_>, rect: [f32; 4], shade: u8) {
    let [x, y, w, h] = rect;
    ui.list.textured_rect(
        ui.px(rect),
        UiTexture::Background,
        [x, y, x + w, y + h].map(|v| v / 32.),
        [shade, shade, shade, 255],
    );
}

impl AchievementView {
    fn wheel(&mut self, delta: f32) {
        let change = f64::from(delta.trunc()) / 10.;
        if change != 0. {
            self.zoom = (self.zoom + change).clamp(0.5, 2.);
            for notch in [0.5, 1., 2.] {
                if (self.zoom - notch).abs() < 0.05 {
                    self.zoom = notch;
                    break;
                }
            }
        }
    }

    fn update(
        &mut self,
        ui: &Ui<'_>,
        [left, top, w, h]: [f32; 4],
        nodes: &[&AchievementDef],
        pad: Option<&super::PadSnapshot>,
        config: &crate::config::GameConfig,
    ) {
        if self.size != [w, h] {
            self.size = [w, h];
            self.zoom = 1.;
            self.drag = None;
            // AchievementPageOverworld.onOpenAchievement = BUILD_WORKBENCH,
            // AchievementPageNether.onOpenAchievement = ENTER_NETHER.
            let key = if self.page == 0 {
                "achievement/build_workbench"
            } else {
                "achievement/enter_nether"
            };
            if let Some(a) = nodes.iter().find(|a| a.key == key) {
                self.shift = [ax(a), ay(a)].map(|n| f64::from(n * 24 + 12));
            }
        }
        let [x, y] = ui.mouse.map(f32::trunc);
        if ui.input.down {
            if (left..left + w).contains(&x)
                && (top..top + h).contains(&y)
                && let Some([old_x, old_y]) = self.drag.replace([x, y])
            {
                self.shift[0] -= f64::from(x - old_x) / self.zoom;
                self.shift[1] -= f64::from(y - old_y) / self.zoom;
            }
        } else if let Some(pad) = pad {
            // Joystick.update applies the radial dead zone before ScreenAchievements
            // reads the right stick, with a separate divisor on each axis.
            let [_, _, rx, ry, lt, rt] = pad.axes;
            let magnitude = (rx * rx + ry * ry).sqrt();
            let deadzone = config.option_value("controller_deadzone_right", 0.25);
            if magnitude > deadzone {
                for (shift, axis) in self.shift.iter_mut().zip([rx, ry]) {
                    let d = axis / magnitude * deadzone;
                    *shift += f64::from((axis - d) / (1. - d.abs())) / self.zoom * 4.;
                }
            }
            let (lt, rt) = if config.option_switch("controller_swap_triggers", false) {
                (rt, lt)
            } else {
                (lt, rt)
            };
            if lt > 0.5 {
                self.zoom -= 0.01;
            } else if rt > 0.5 {
                self.zoom += f64::from(0.01_f32);
            }
            self.zoom = self.zoom.clamp(0.5, 2.);
        } else {
            self.drag = None;
        }
        if ui.input.down || pad.is_some() {
            for (axis, extent, coord) in [(0, w, ax as fn(&AchievementDef) -> i32), (1, h, ay)] {
                let pad = f64::from((extent / 4.).floor());
                let min = nodes.iter().map(|a| coord(a)).min().unwrap_or_default();
                let max = nodes.iter().map(|a| coord(a)).max().unwrap_or_default();
                self.shift[axis] = self.shift[axis]
                    .clamp(f64::from(min * 24) - pad, f64::from(max * 24 + 24) + pad);
            }
        }
        if (left..=left + w).contains(&x) && (top..=top + h).contains(&y) {
            self.wheel(ui.input.scroll);
        }
    }
}

fn description(ctx: &GuiContext<'_>, a: &AchievementDef) -> String {
    let desc = ctx
        .assets
        .lang
        .translate(&format!("{}.desc", a.desc_key))
        .to_owned();
    let action = match a.key.as_str() {
        "achievement/open_inventory" => Some("inventory"),
        "achievement/open_guidebook" => Some("guidebook"),
        _ => None,
    };
    if let Some(action) = action {
        let binding = ctx.config.key_for(action);
        if binding.is_empty() {
            format!("Set your {action} keybind in the controls menu!")
        } else {
            let key = key_display(binding);
            desc.replace("%1$s", &key).replace("%s", &key)
        }
    } else {
        desc
    }
}

impl Achievements {
    fn hidden(&self, a: &AchievementDef) -> bool {
        a.is_secret && !self.is_unlocked(&a.key)
    }

    fn tooltip(&self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>, a: &AchievementDef) {
        let lang = &ctx.assets.lang;
        let hidden = self.hidden(a);
        let available = !hidden && self.can_unlock(a);
        let taken = available && self.is_unlocked(&a.key);
        let name = if hidden {
            lang.translate("gui.achievements.label.secret")
        } else {
            lang.translate(&a.name_key)
        };
        let text = if hidden {
            lang.translate("gui.achievements.label.secret.desc")
                .to_owned()
        } else if available {
            description(ctx, a)
        } else {
            let Some(parent) = ctx
                .assets
                .registry
                .achievements
                .iter()
                .find(|p| Some(&p.key) == a.parent_key.as_ref())
            else {
                return;
            };
            lang.translate("gui.achievements.label.requires")
                .replace("%1$s", lang.translate(&parent.name_key))
        };
        let mut width = ui.width(name).ceil().max(120.);
        if hidden {
            width = width.max(ui.width(&text).ceil());
        }
        let lines = wrap(ui, &text, width);
        let height = lines.len() as f32 * 9. + if taken { 12. } else { 0. };
        let [mx, my] = ui.mouse.map(f32::trunc);
        let x = if mx + 8. + width + 3. > ui.lw {
            mx - 8. - width - 3.
        } else {
            mx + 8.
        };
        let y = (my - 4.).min(ui.lh - height - 15.);
        ui.tooltip_background([x - 2., y - 2., width + 7., height + 19.]);
        let body = if available {
            [160, 160, 160, 255]
        } else {
            [112, 80, 80, 255]
        };
        for (i, line) in lines.iter().enumerate() {
            ui.text_flat(x, y + 12. + 9. * i as f32, line, body);
        }
        if taken {
            ui.text(
                x,
                y + height + 8.,
                lang.translate("gui.achievements.label.taken"),
                [144, 144, 255, 255],
            );
        }
        let color: Rgba = match (a.is_secret, a.is_special, available) {
            (true, _, false) => [64, 64, 128, 255],
            (true, _, true) => [128, 128, 255, 255],
            (_, true, false) => [128, 128, 64, 255],
            (_, true, true) => [255, 255, 128, 255],
            (_, _, false) => [128, 128, 128, 255],
            (_, _, true) => WHITE,
        };
        ui.text(x, y, name, color);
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
    fn achievements_wheel_unlocks_and_persistence() {
        toasts::check_stack();
        {
            let reg = RegistryBundle {
                achievements: vec![
                    ach("achievement/open_inventory", None),
                    ach(
                        "achievement/open_guidebook",
                        Some("achievement/open_inventory"),
                    ),
                ],
                ..Default::default()
            };
            let mut sim = bta_world::Sim::with_registry(
                bta_world::World::new(1, bta_world::WorldType::Flat),
                std::sync::Arc::new(reg),
            )
            .unwrap();
            let mut client = Achievements::default();
            for (action, sounds) in [
                ("open_guidebook", 0),
                ("open_inventory", 1),
                ("open_guidebook", 1),
                ("open_guidebook", 0),
            ] {
                sim.award(action);
                client.collect_sim_progress(&mut sim);
                assert_eq!(client.take_unlock_sounds(), sounds);
            }
            assert!(sim.command_achievement(Some("achievement/open_inventory"), false));
            client.collect_sim_progress(&mut sim);
            assert!(client.unlocked.is_empty());
            sim.restore_achievement_unlocks(["achievement/open_inventory"]);
            client.restore_into_sim(&mut sim);
            assert!(sim.unlocked_achievements().is_empty());
            assert!(sim.command_achievement(Some("achievement/open_guidebook"), true));
            client.collect_sim_progress(&mut sim);
            assert_eq!(client.take_unlock_sounds(), 2);
        }
        {
            let mut view = AchievementView {
                zoom: 1.,
                ..Default::default()
            };
            view.wheel(1.);
            assert_eq!(view.zoom, 1.1);
            view.wheel(-1.);
            assert_eq!(view.zoom, 1.);
            view.wheel(15.);
            assert_eq!(view.zoom, 2.);
            view.wheel(-30.);
            assert_eq!(view.zoom, 0.5);
            let mut stats = Achievements::default();
            let mut secret = ach("secret", None);
            secret.is_secret = true;
            assert!(stats.hidden(&secret));
            stats.unlocked.insert(secret.key.clone());
            assert!(!stats.hidden(&secret));
        }
        {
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
            assert_eq!(a.take_unlock_sounds(), 2);
            let back = Achievements::load(path.clone());
            assert_eq!(back.unlocked.len(), 2);
            let _ = std::fs::remove_file(path);
            assert_eq!(a.take_unlock_sounds(), 0);
            // Simulation unlocks mirror in by id, ignoring parents.
            let mut reg2 = reg.clone();
            reg2.achievements[1].id = "minecraft:mine_wood".into();
            let mut b = Achievements::default();
            assert_eq!(
                b.sync_from_sim(&reg2, ["minecraft:mine_wood"], true),
                vec!["achievement/mine_wood".to_string()]
            );
            assert!(b.is_unlocked("achievement/mine_wood"));
            assert_eq!(b.take_unlock_sounds(), 1);
            assert!(
                b.sync_from_sim(&reg2, ["minecraft:mine_wood"], true)
                    .is_empty()
            );
            assert_eq!(b.take_unlock_sounds(), 0);
        }
    }
}
