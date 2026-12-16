//! GuiElementToastsHud uses real time even when the simulation is paused.
use super::*;
use std::{collections::VecDeque, time::Instant};

const HINTS: [&str; 2] = ["achievement/open_inventory", "achievement/open_guidebook"];
const SLOTS: usize = 5;

#[derive(Debug)]
enum Toast {
    Hint(&'static str),
    Unlock(String),
    Music(String, String),
}

#[derive(Default)]
pub(super) struct Toasts {
    active: Vec<(Toast, Instant)>,
    waiting: VecDeque<Toast>,
    sounds: usize,
}

impl Toasts {
    fn start(&mut self, toast: Toast, now: Instant) {
        self.sounds += usize::from(matches!(toast, Toast::Unlock(_)));
        self.active.push((toast, now));
    }

    fn add(&mut self, toast: Toast) {
        if self.active.len() < SLOTS {
            self.start(toast, Instant::now());
        } else {
            self.waiting.push_back(toast);
        }
    }

    pub(super) fn unlock(&mut self, key: String) {
        self.add(Toast::Unlock(key));
    }

    fn update(&mut self, now: Instant, unlocked: &BTreeSet<String>) {
        while self.active.len() < SLOTS {
            let Some(toast) = self.waiting.pop_front() else {
                break;
            };
            self.start(toast, now);
        }
        self.active.retain_mut(|(toast, start)| {
            // AchievementToast pins its clock halfway through the animation
            // until the prerequisite is met and the player actually earns it.
            if let Toast::Hint(key) = toast
                && !unlocked.contains(*key)
            {
                *start = now - std::time::Duration::from_millis(1500);
            }
            toast.progress(now.duration_since(*start).as_millis()) <= 1.
        });
    }
}

impl Toast {
    fn progress(&self, ms: u128) -> f64 {
        ms as f64
            / if matches!(self, Self::Music(..)) {
                6000.
            } else {
                3000.
            }
    }

    fn offset(&self, ms: u128) -> f32 {
        let t = self.progress(ms);
        (-32. * (1. - 8. * t.min(1. - t)).max(0.).powi(4)).trunc() as f32
    }

    fn draw(&self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>, x: f32, y: f32) {
        let reg = &ctx.assets.registry;
        let sheet = if matches!(self, Self::Music(..)) {
            "toast_music"
        } else {
            "toast"
        };
        ui.sheet(sheet, [0., 0., 160., 32.], x, y);
        let message = |ui: &mut Ui<'_>, text: &str| {
            for (i, line) in wrap(ui, text, 120.).iter().enumerate() {
                ui.text_flat(x + 30., y + 7. + i as f32 * 9., line, WHITE);
            }
        };
        let icon = match self {
            Self::Music(title, artist) => {
                if artist.is_empty() {
                    message(ui, title);
                } else {
                    ui.text_flat(x + 30., y + 7., title, WHITE);
                    ui.text_flat(x + 30., y + 18., artist, [175, 175, 175, 255]);
                }
                reg.items
                    .iter()
                    .find(|i| i.namespace_id == "minecraft:item/record_cat")
                    .map(|i| ItemStack::new(i.id, 1))
            }
            Self::Hint(_) | Self::Unlock(_) => {
                let key = match self {
                    Self::Hint(key) => *key,
                    Self::Unlock(key) => key.as_str(),
                    _ => unreachable!(),
                };
                let Some(a) = reg.achievements.iter().find(|a| a.key == key) else {
                    return;
                };
                if matches!(self, Self::Hint(_)) {
                    message(ui, &description(ctx, a));
                } else {
                    let lang = &ctx.assets.lang;
                    ui.text_flat(
                        x + 30.,
                        y + 7.,
                        lang.translate("gui.achievement.label.get"),
                        [255, 255, 0, 255],
                    );
                    ui.text_flat(x + 30., y + 18., lang.translate(&a.name_key), WHITE);
                }
                Some(ItemStack::with_meta(a.icon_item_id, 1, a.icon_meta.max(0)))
            }
        };
        if let Some(stack) = icon {
            draw_item_icon(ui, ctx, stack, x + 8., y + 8., 16.);
        }
    }
}

impl Achievements {
    pub(crate) fn show_hints(&mut self) {
        for key in HINTS {
            if !self.is_unlocked(key)
                && !self
                    .toasts
                    .active
                    .iter()
                    .any(|(t, _)| matches!(t, Toast::Hint(k) if *k == key))
                && !self
                    .toasts
                    .waiting
                    .iter()
                    .any(|t| matches!(t, Toast::Hint(k) if *k == key))
            {
                self.toasts.add(Toast::Hint(key));
            }
        }
    }

    pub(crate) fn take_unlock_sounds(&mut self) -> usize {
        std::mem::take(&mut self.toasts.sounds)
    }

    pub(in crate::gui) fn draw_toasts(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>) {
        let now = Instant::now();
        self.toasts.update(now, &self.unlocked);
        if ctx.sim.is_none() {
            return;
        }
        let x = ui.lw - 160.;
        let mut top = 0.;
        for (toast, start) in &self.toasts.active {
            let offset = toast.offset(now.duration_since(*start).as_millis());
            if offset < 0. {
                ui.list.scissor(Some(ui.px([x, top, 160., 32.])));
            }
            toast.draw(ui, ctx, x, top + offset);
            if offset < 0. {
                ui.list.scissor(None);
            }
            top += 32. + offset;
        }
    }
}

impl GuiState {
    pub(crate) fn show_music_toast(&mut self, title: String, artist: String) {
        self.achievements.toasts.add(Toast::Music(title, artist));
    }
}

#[cfg(test)]
pub(super) fn check_stack() {
    use std::time::Duration;
    let mut g = GuiState::default();
    g.achievements.show_hints();
    g.achievements.show_hints();
    g.show_music_toast("Sweden".into(), "C418".into());
    let a = &mut g.achievements;
    let now = Instant::now() + Duration::from_secs(4);
    a.toasts.update(now, &a.unlocked);
    assert_eq!(a.toasts.active.len(), 3);
    assert_eq!(a.take_unlock_sounds(), 0);
    assert!(matches!(
        a.toasts.active[0].0,
        Toast::Hint("achievement/open_inventory")
    ));
    assert!(matches!(
        a.toasts.active[1].0,
        Toast::Hint("achievement/open_guidebook")
    ));
    let music = &a.toasts.active[2].0;
    assert_eq!(
        [0, 375, 3000, 5625, 6000].map(|ms| music.offset(ms)),
        [-32., -2., 0., -2., -32.]
    );
    a.unlocked.insert(HINTS[0].into());
    for k in ["first", "second", "third", "fourth"] {
        a.toasts.unlock(k.into());
    }
    assert_eq!(a.take_unlock_sounds(), 2);
    assert_eq!(a.toasts.active.len(), 5);
    assert_eq!(a.toasts.waiting.len(), 2);
    let later = now + Duration::from_millis(1501);
    a.toasts.update(later, &a.unlocked);
    a.toasts.update(later, &a.unlocked);
    assert_eq!(a.take_unlock_sounds(), 2);
    assert!(matches!(
        a.toasts.active[0].0,
        Toast::Hint("achievement/open_guidebook")
    ));
    assert!(matches!(&a.toasts.active.last().unwrap().0, Toast::Unlock(k) if k == "fourth"));
    a.toasts
        .update(later + Duration::from_millis(3001), &a.unlocked);
    assert_eq!(a.toasts.active.len(), 1);

    // Exercise the complete exported graph when a prepared registry is available.
    use bta_assets::paths;
    if let Some(dir) = paths::current_cache_dir(&paths::version_root())
        && let Ok(data) = std::fs::read(dir.join(paths::REGISTRY_JSON))
    {
        let reg: RegistryBundle = serde_json::from_slice(&data).unwrap();
        let mut sim = bta_world::Sim::with_registry(
            bta_world::World::new(1, bta_world::WorldType::Flat),
            std::sync::Arc::new(reg),
        )
        .unwrap();
        let mut profile = Achievements::default();
        for _ in 0..2 {
            assert!(sim.command_achievement(None, true));
            profile.collect_sim_progress(&mut sim);
            let count = sim.registry.achievements.len();
            assert_eq!(profile.unlocked.len(), count);
            let mut started = profile.take_unlock_sounds();
            let mut time = Instant::now();
            while !profile.toasts.active.is_empty() || !profile.toasts.waiting.is_empty() {
                time += Duration::from_millis(3001);
                profile.toasts.update(time, &profile.unlocked);
                started += profile.take_unlock_sounds();
            }
            assert_eq!(started, count);
            assert!(sim.command_achievement(None, false));
            profile.collect_sim_progress(&mut sim);
            assert!(profile.unlocked.is_empty());
        }
    }
}
