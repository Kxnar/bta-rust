//! Screens over a running world: pause, game over and the in-bed screen.

use super::{Action, GuiContext, GuiState, Screen, Ui, WHITE, icon_button, options, overlays};
#[cfg(test)]
use bta_render::UiDrawList;

fn quit_button(lw: f32, lh: f32) -> [f32; 4] {
    [
        (lw / 2.).floor() - 100.,
        (lh / 4.).floor() - 16. + 120.,
        200.,
        20.,
    ]
}

impl GuiState {
    /// Resolve this transition before another round of world streaming and rendering.
    pub(crate) fn take_pause_quit(
        &mut self,
        input: &mut super::UiInput,
        (w, h): (u32, u32),
        scale: u32,
    ) -> bool {
        if !input.pressed || self.top() != Some(&Screen::Pause) {
            return false;
        }
        let s = super::scaled_resolution(w as f32, h as f32, scale) as f32;
        let rect = quit_button((w as f32 / s).ceil(), (h as f32 / s).ceil());
        if !super::widgets::inside(rect, input.mouse.map(|v| v / s)) {
            return false;
        }
        // The title is drawn on this same frame. Never replay the click there.
        input.end_frame();
        self.button_clicked = true;
        true
    }

    /// `ScreenPause` over the live world: title, yellow score, the BTA 8.0.1 button
    /// grid (`y0 = -16` offsets from `height / 4`) and the bug-report button.
    pub(super) fn pause(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>, out: &mut Vec<Action>) {
        let (lw, lh) = (ui.lw, ui.lh);
        let cx = (lw / 2.0).floor();
        let q = (lh / 4.0).floor() - 16.0;
        let label =
            |key: &'static str, default: &'static str| ctx.assets.lang.get(key).unwrap_or(default);
        ui.world_scrim();
        if let Some(start) = self.pause_saving_since {
            let phase = start.elapsed().as_secs_f32() * 2.0 * std::f32::consts::TAU;
            let gray = ((phase.sin() * 0.2 + 0.8) * 255.0) as u8;
            ui.text(
                8.0,
                lh - 16.0,
                label("gui.ingame_menu.label.saving", "Saving..."),
                [gray, gray, gray, 255],
            );
        }
        ui.centered(
            cx,
            40.0,
            label("gui.ingame_menu.label.title", "Game Menu"),
            WHITE,
        );
        let points = ctx.sim.map_or(self.score, |sim| sim.player.score);
        let yellow = format!("\u{a7}4{points}");
        let score = label("gui.ingame_menu.label.score", "Score: %s")
            .replace("%1$s", &yellow)
            .replacen("%s", &yellow, 1);
        ui.centered(cx, 56.0, &score, [0xFE, 0xFE, 0xFE, 0xFF]);
        if ui.button(
            [cx - 100.0, q + 24.0, 200.0, 20.0],
            label("gui.ingame_menu.button.back_to_game", "Back to game"),
            true,
        ) {
            out.push(Action::Resume);
        }
        if ui.button(
            [cx - 100.0, q + 48.0, 98.0, 20.0],
            label("gui.ingame_menu.button.achievements", "Achievements"),
            true,
        ) {
            self.push(Screen::Achievements);
        }
        if ui.button(
            [cx + 2.0, q + 48.0, 98.0, 20.0],
            label("gui.ingame_menu.button.statistics", "Statistics"),
            true,
        ) {
            self.stats = overlays::StatsState::default();
            self.push(Screen::Stats);
        }
        if ui.button(
            [cx - 100.0, q + 96.0, 98.0, 20.0],
            label("gui.ingame_menu.button.options", "Options..."),
            true,
        ) {
            self.open_options(options::Page::General);
        }
        if ui.button(
            [cx + 2.0, q + 96.0, 98.0, 20.0],
            label("gui.ingame_menu.button.photo_mode", "Photo Mode..."),
            true,
        ) {
            self.open_photo_mode();
        }
        if ui.button(
            quit_button(lw, lh),
            label(
                "gui.ingame_menu.button.save_and_quit",
                "Save and quit to title",
            ),
            true,
        ) {
            out.push(Action::SaveQuit);
        }
        // Button 9: an invisible 8x8 `ButtonElement` in the corner. `mouseClicked`
        // only checks `enabled`, so it still opens Options on the Debug page.
        if ui.clicked([lw - 8.0, lh - 8.0, 8.0, 8.0]) {
            ui.clicks += 1;
            self.open_options(options::Page::Debug);
        }
        // `button_support` replaces the stone body; it opens the bug tracker in Java.
        let support = [cx - 124.0, q + 120.0, 20.0, 20.0];
        if icon_button(ui, ctx, support, "gui/sprites/misc/button_support") {
            out.push(Action::OpenUrl(super::title::NEW_ISSUE.into()));
        }
    }

    /// `ScreenGameOver`: red gradient, "Game Over!", the yellow score, Respawn and
    /// Title Screen.
    pub(super) fn death(&mut self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>, out: &mut Vec<Action>) {
        let (lw, lh) = (ui.lw, ui.lh);
        let cx = (lw / 2.0).floor();
        ui.gradient(
            [0.0, 0.0, lw, lh],
            [0x50, 0, 0, 0x60],
            [0x80, 0x30, 0x30, 0xA0],
        );
        let lang = &ctx.assets.lang;
        ui.text_zoom(
            (lw / 4.).floor() * 2.,
            60.,
            lang.translate("gui.game_over.label.title"),
            2.,
            WHITE,
        );
        let points = ctx.sim.map_or(self.score, |sim| sim.player.score);
        let yellow = format!("§4{points}");
        let score = lang
            .translate("gui.game_over.label.score")
            .replace("%1$s", &yellow)
            .replacen("%s", &yellow, 1);
        ui.centered(cx, 100.0, &score, WHITE);
        let q = (lh / 4.0).floor();
        let respawn = if self.respawn_spectate {
            lang.translate("gui.game_over.button.respawn.spectator")
        } else {
            lang.translate("gui.game_over.button.respawn")
        };
        if ui.button([cx - 100.0, q + 72.0, 200.0, 20.0], respawn, true) {
            out.push(Action::Respawn);
        }
        if ui.button(
            [cx - 100.0, q + 96.0, 200.0, 20.0],
            lang.translate("gui.game_over.button.title_screen"),
            true,
        ) {
            out.push(Action::SaveQuit);
        }
    }

    /// `ScreenSleepSP`: the darkened in-bed view with a Leave Bed button.
    pub(super) fn sleep_screen(&mut self, ui: &mut Ui<'_>, leave: &str, out: &mut Vec<Action>) {
        let (lw, lh) = (ui.lw, ui.lh);
        let cx = (lw / 2.0).floor();
        ui.fill([0.0, 0.0, lw, lh], [0, 0, 0, 0x60]);
        if ui.button([cx - 100.0, lh - 40.0, 200.0, 20.0], leave, true) {
            out.push(Action::WakeUp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::UiInput;

    fn measure(t: &str) -> f32 {
        t.chars().count() as f32 * 6.0
    }

    #[test]
    fn pause_quit_consumes_only_the_scaled_button_press() {
        let mut gui = GuiState::default();
        let mut input = UiInput {
            pressed: true,
            mouse: [480., 378.],
            ..Default::default()
        };
        assert!(!gui.take_pause_quit(&mut input, (960, 600), 2));
        gui.push(Screen::Pause);
        for mouse in [[480., 330.], [279., 378.], [680., 378.], [480., 398.]] {
            input.mouse = mouse;
            assert!(!gui.take_pause_quit(&mut input, (960, 600), 2));
            assert!(input.pressed);
        }
        input.mouse = [280., 358.];
        assert!(gui.take_pause_quit(&mut input, (960, 600), 2));
        assert!(!input.pressed);
        assert!(gui.take_button_click());
        assert!(!gui.take_pause_quit(&mut input, (960, 600), 2));
        assert!(!gui.take_button_click());
    }

    #[test]
    fn sleep_screen_opens_in_bed_and_leave_bed_wakes() {
        use bta_world::{BlockPos, ChunkPos, Sim, World, WorldType};
        let mut w = World::new(3, WorldType::Flat);
        w.ensure_chunk(ChunkPos { x: 0, z: 0 }).unwrap();
        let mut sim = Sim::new(w).unwrap();
        let foot = BlockPos { x: 4, y: 10, z: 4 };
        let head = BlockPos { x: 4, y: 10, z: 5 };
        sim.world.set_block(foot, 610, 0);
        sim.world.set_block(head, 610, 8);
        sim.player.position = glam::DVec3::new(4.5, 10.0, 3.5);
        sim.seasons.time = 18000;
        sim.sleep_at(foot);
        assert!(sim.player.sleeping, "{:?}", sim.drain_feedback());
        let mut g = GuiState::default();
        g.sync_sleep(sim.player.sleeping);
        assert_eq!(g.top(), Some(&Screen::Sleep));
        assert!(!g.sim_paused(), "ScreenSleepSP keeps the world ticking");
        g.sync_sleep(true);
        assert_eq!(g.stack.len(), 1, "opened once");
        // "Leave Bed" at (cx - 100, lh - 40, 200, 20): 640x480 is GUI scale 2.
        let mut list = UiDrawList::new();
        let mut drag = None;
        let input = UiInput {
            mouse: [320.0, 420.0],
            pressed: true,
            down: true,
            ..Default::default()
        };
        let mut ui = Ui::with_scale(&mut list, 640.0, 480.0, 0, &input, &mut drag, &measure);
        let mut out = vec![];
        g.sleep_screen(&mut ui, "Leave Bed", &mut out);
        assert!(matches!(out.as_slice(), [Action::WakeUp]));
        sim.wake_up();
        assert!(!sim.player.sleeping);
        assert_eq!(sim.world.meta(head) & 4, 0, "the bed is free again");
        g.sync_sleep(sim.player.sleeping);
        assert!(g.in_game());
        // Never opens over another screen.
        g.stack = vec![Screen::Pause];
        g.sync_sleep(true);
        assert_eq!(g.top(), Some(&Screen::Pause));
    }
}
