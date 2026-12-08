//! Keyboard, mouse and keybind handling for the windowed client.

use super::LiveApp;
use crate::gui::{Screen, achievements::Trigger, menu::MenuKind, screen_for_action, stack_name};
use bta_world::InputCommand;
use std::time::{Duration, Instant};
use winit::{
    event::{MouseButton, MouseScrollDelta},
    keyboard::KeyCode,
    window::{CursorGrabMode, Fullscreen},
};

/// `KEY_FLY`: a Left-Ctrl tap shorter than this toggles creative flight; longer
/// holds (with the wheel) adjust the flight speed instead.
const FLY_TAP: Duration = Duration::from_millis(400);
/// Ticks between repeated item uses while the use button is held.
pub(super) const USE_REPEAT_TICKS: u32 = 4;

impl LiveApp {
    pub(super) fn set_grab(&mut self, grab: bool) {
        if grab == self.grabbed {
            return;
        }
        let Some(w) = &self.window else { return };
        if grab {
            let locked = w.set_cursor_grab(CursorGrabMode::Locked);
            if locked.is_err()
                && let Err(e) = w.set_cursor_grab(CursorGrabMode::Confined)
            {
                tracing::warn!("cursor grab unavailable: {e}");
            }
            w.set_cursor_visible(false);
        } else {
            let _ = w.set_cursor_grab(CursorGrabMode::None);
            w.set_cursor_visible(true);
            if let Some(r) = &self.renderer {
                let (width, height) = r.gpu.dimensions();
                let _ = w.set_cursor_position(winit::dpi::PhysicalPosition::new(
                    f64::from(width) / 2.0,
                    f64::from(height) / 2.0,
                ));
            }
        }
        self.grabbed = grab;
    }

    /// Whether a text field has keyboard focus (bindings are suspended).
    fn typing(&self) -> bool {
        match self.gui.top() {
            Some(Screen::Chat | Screen::SignEdit | Screen::Create) => true,
            Some(Screen::Controls | Screen::Options) => {
                self.gui.options.rebinding.is_some() || self.gui.options.search_focus
            }
            Some(Screen::Inventory) => {
                self.gui.menu.kind == MenuKind::Creative && self.gui.creative.focus
            }
            _ => false,
        }
    }

    pub(super) fn held(&self, action: &str) -> bool {
        let key = self.launcher.config.key_for(action);
        self.keys.iter().any(|k| format!("{k:?}") == key)
    }

    pub(super) fn key(&mut self, code: KeyCode, pressed: bool, repeat: bool) {
        if pressed {
            self.keys.insert(code);
        } else {
            self.keys.remove(&code);
        }
        if !pressed {
            if format!("{code:?}") == self.launcher.config.key_for("fly")
                && let Some(s) = &mut self.session
                && let Some((t, wheeled)) = s.fly_press.take()
                && is_fly_tap(t.elapsed(), wheeled)
                && s.sim.player.creative
                && self.gui.in_game()
            {
                s.commands.push(InputCommand::ToggleNoclip);
            }
            return;
        }
        match code {
            KeyCode::Backspace => self.input.backspace = true,
            KeyCode::Enter | KeyCode::NumpadEnter => self.input.enter = true,
            KeyCode::Tab => self.input.tab = true,
            KeyCode::ArrowUp => self.input.key_up = true,
            KeyCode::ArrowDown => self.input.key_down = true,
            _ => {}
        }
        if repeat {
            return;
        }
        let name = format!("{code:?}");
        self.input.key = Some(name.clone());
        let in_game = self.gui.in_game() && self.session.is_some();
        if code == KeyCode::Escape {
            match self.gui.top().cloned() {
                Some(Screen::Title) | Some(Screen::Loading(_)) | Some(Screen::Death) => {}
                Some(Screen::Controls | Screen::Options)
                    if self.gui.options.rebinding.is_some() => {}
                Some(Screen::PhotoMode) => self.gui.stack.clear(),
                Some(Screen::Sleep) => {
                    self.queue(InputCommand::WakeUp);
                    self.gui.pop();
                }
                Some(Screen::Inventory) => {
                    self.gui.pop();
                    self.close_inventory();
                }
                Some(Screen::SignEdit) => {
                    self.sign_done();
                    self.gui.pop();
                }
                Some(_) => {
                    self.gui.pop();
                    if self.gui.stack.is_empty() && self.session.is_none() {
                        self.gui.push(Screen::Title);
                    }
                }
                None if self.session.is_some() => self.gui.push(Screen::Pause),
                None => {}
            }
            return;
        }
        if self.typing() {
            return;
        }
        if let Some(i) = hotbar_digit(&name) {
            if in_game {
                self.select_hotbar(i);
            } else if self.gui.top() == Some(&Screen::Inventory) {
                self.input.hotbar_key = Some(i);
            }
        }
        let actions: Vec<&'static str> = crate::config::KEYBINDS
            .iter()
            .map(|(a, _, _)| *a)
            .filter(|a| self.launcher.config.key_for(a) == name)
            .collect();
        for action in actions {
            self.key_action(action, in_game);
        }
    }

    fn key_action(&mut self, action: &str, in_game: bool) {
        match action {
            "debug" => self.gui.hud.show_f3 = !self.gui.hud.show_f3,
            "fullscreen" => {
                self.fullscreen = !self.fullscreen;
                if let Some(w) = &self.window {
                    w.set_fullscreen(self.fullscreen.then_some(Fullscreen::Borderless(None)));
                }
            }
            "screenshot" => self.screenshot = true,
            // `KEY_IMMERSIVE_MODE`: off, hide the HUD, hide the HUD and the hand.
            "hide_hud" if self.session.is_some() => {
                let c = &mut self.launcher.config;
                c.immersive_mode = next_immersive_mode(c.immersive_mode);
            }
            "photo_mode" if in_game => self.gui.open_photo_mode(),
            "fly" if in_game => {
                if let Some(s) = &mut self.session {
                    s.fly_press = Some((Instant::now(), false));
                }
            }
            "hotbar_switch" if in_game => {
                let shift = self.keys.contains(&KeyCode::ShiftLeft)
                    || self.keys.contains(&KeyCode::ShiftRight);
                self.queue(hotbar_switch(shift));
            }
            "hotbar_left" | "hotbar_right" if in_game => {
                if let Some(s) = &self.session {
                    let cur = i32::from(s.hotbar.unwrap_or(s.sim.inventory.selected));
                    let d = if action == "hotbar_left" { -1 } else { 1 };
                    self.select_hotbar((cur + d).rem_euclid(9) as u8);
                }
            }
            "sneak" if in_game && self.launcher.config.toggle_sneaking => {
                if let Some(s) = &mut self.session {
                    s.sneak_latched = !s.sneak_latched;
                }
            }
            // `KEY_SHOW_RECIPE` / `KEY_SHOW_USAGE` over a container slot.
            "guidebook" | "show_usage"
                if self.gui.top() == Some(&Screen::Inventory)
                    && self.gui.slots.hover_item.is_some() =>
            {
                if let (Some(it), Some(s)) = (self.gui.slots.hover_item, &self.session) {
                    let name = stack_name(&self.assets, it.id, it.meta);
                    let reg = s.sim.registry.clone();
                    self.gui
                        .guide_lookup(&reg, name, it.id, action == "show_usage");
                }
            }
            "perspective" if in_game => {
                if let Some(s) = &mut self.session {
                    s.fx.camera = s.fx.camera.next();
                }
            }
            "inventory" => {
                if self.gui.top() == Some(&Screen::Inventory) {
                    self.gui.pop();
                    self.close_inventory();
                } else if in_game {
                    let creative = self.session.as_ref().is_some_and(|s| s.sim.player.creative);
                    self.open_menu(if creative {
                        MenuKind::Creative
                    } else {
                        MenuKind::Player
                    });
                }
            }
            "drop" => {
                if in_game {
                    self.queue(InputCommand::DropItem);
                } else if self.gui.top() == Some(&Screen::Inventory) {
                    self.input.drop_key = true;
                }
            }
            "chat" | "command" | "guidebook" | "achievements" if in_game => {
                if let Some(screen) = screen_for_action(action) {
                    // The key's own character must not land in the chat line.
                    self.input.text.clear();
                    if action == "command" {
                        self.gui.chat.input = "/".into();
                    } else if action == "chat" {
                        self.gui.chat.input.clear();
                    }
                    if screen == Screen::Guidebook {
                        if let Some(s) = &self.session {
                            self.gui
                                .achievements
                                .trigger(&s.sim.registry, Trigger::OpenGuidebook);
                        }
                        self.gui.open_guidebook_cover();
                    } else {
                        self.gui.push(screen);
                    }
                }
            }
            "guidebook" | "achievements"
                if matches!(
                    self.gui.top(),
                    Some(Screen::Guidebook | Screen::Achievements)
                ) =>
            {
                if screen_for_action(action).as_ref() == self.gui.top() {
                    self.gui.pop();
                }
            }
            "gamemode" if in_game && self.session.as_ref().is_some_and(|s| s.cheats) => {
                self.queue(InputCommand::ToggleGamemode);
            }
            _ => {}
        }
    }

    /// Creative middle click: pick the targeted block into the hotbar.
    fn queue_pick_block(&mut self) {
        if let Some(s) = &mut self.session
            && s.sim.player.creative
            && let Some(hit) = s.sim.target()
        {
            let id = s.sim.world.block(hit.pos);
            s.commands.push(InputCommand::PickCreative(id));
        }
    }

    pub(super) fn queue(&mut self, cmd: InputCommand) {
        if let Some(s) = &mut self.session {
            s.commands.push(cmd);
        }
    }

    pub(super) fn select_hotbar(&mut self, i: u8) {
        if let Some(s) = &mut self.session {
            s.hotbar = Some(i);
            s.commands.push(InputCommand::SelectHotbar(i));
        }
    }

    pub(super) fn mouse_button(&mut self, button: MouseButton, pressed: bool) {
        let in_game = self.gui.in_game() && self.session.is_some();
        match button {
            MouseButton::Left => {
                self.input.down = pressed;
                self.input.pressed |= pressed;
                self.input.released |= !pressed;
                self.lmb = pressed && in_game;
            }
            MouseButton::Middle => {
                self.input.middle_pressed |= pressed;
                if pressed && in_game {
                    self.queue_pick_block();
                }
            }
            MouseButton::Right => {
                self.input.right_pressed |= pressed;
                self.input.right_down = pressed;
                self.rmb = pressed && in_game;
                if pressed
                    && in_game
                    && let Some(s) = &mut self.session
                {
                    s.use_edge = true;
                    s.use_timer = USE_REPEAT_TICKS;
                }
            }
            _ => {}
        }
    }

    pub(super) fn mouse_wheel(&mut self, delta: MouseScrollDelta) {
        let y = match delta {
            MouseScrollDelta::LineDelta(_, y) => y,
            MouseScrollDelta::PixelDelta(p) => (p.y / 40.0) as f32,
        };
        self.input.scroll += y;
        let ctrl = self.held("fly");
        if self.gui.in_game() && y != 0.0 && self.zoom.wheel(y) {
            // Hold-C zoom consumes the wheel.
        } else if self.gui.in_game()
            && y != 0.0
            && let Some(s) = &mut self.session
        {
            if ctrl && s.sim.player.creative {
                let v = wheel_flight_speed(s.sim.player.flight_speed, y);
                s.commands.push(InputCommand::SetFlightSpeed(v));
                if let Some((_, wheeled)) = &mut s.fly_press {
                    *wheeled = true;
                }
            } else {
                let cur = s.hotbar.unwrap_or(s.sim.inventory.selected) as i32;
                let next = (cur - y.signum() as i32).rem_euclid(9) as u8;
                self.select_hotbar(next);
            }
        }
    }

    /// Raw mouse motion turns the camera while the cursor is grabbed.
    pub(super) fn mouse_motion(&mut self, delta: (f64, f64)) {
        if self.grabbed
            && let Some(s) = &mut self.session
        {
            let sens = self.launcher.config.mouse_sensitivity * self.zoom.sensitivity();
            s.yaw = (s.yaw + delta.0 as f32 * sens).rem_euclid(360.0);
            s.pitch = (s.pitch + delta.1 as f32 * sens).clamp(-90.0, 90.0);
        }
    }
}

/// `KEY_FLY` released: a short tap toggles flight unless the wheel was used to
/// change the flight speed during the hold.
fn is_fly_tap(held: Duration, wheeled: bool) -> bool {
    !wheeled && held < FLY_TAP
}

/// Physical key names are shared by live keyboard bindings and scenario input.
pub(crate) fn hotbar_digit(key: &str) -> Option<u8> {
    match key.strip_prefix("Digit")?.as_bytes() {
        [digit @ b'1'..=b'9'] => Some(digit - b'1'),
        _ => None,
    }
}

/// `KEY_HOTBAR_SWITCH` (Tab): the next hotbar row, Shift+Tab the previous one.
fn hotbar_switch(shift: bool) -> InputCommand {
    InputCommand::CycleHotbarRow { reverse: shift }
}

/// `KEY_IMMERSIVE_MODE` (`F1`): off -> hide the HUD -> hide the HUD and hand -> off.
pub(crate) fn next_immersive_mode(mode: u8) -> u8 {
    (mode + 1) % 3
}

/// Ctrl + wheel while creative-flying: the flight speed in `0.05` steps, `0..=5`.
pub(crate) fn wheel_flight_speed(speed: f32, scroll: f32) -> f32 {
    if scroll == 0.0 {
        return speed;
    }
    (speed + 0.05 * scroll.signum()).clamp(0.0, 5.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bta_world::{InputFrame, WorldType};

    #[test]
    fn f1_cycles_immersive_mode_and_hides_the_hud() {
        assert_eq!(next_immersive_mode(0), 1);
        assert_eq!(next_immersive_mode(1), 2);
        assert_eq!(next_immersive_mode(2), 0);
        // Default bind and the HUD rule (`immersive == 0` draws the HUD).
        let c = crate::config::GameConfig::default();
        assert_eq!(c.key_for("hide_hud"), "F1");
        assert_eq!(c.immersive_mode, 0);
    }

    #[test]
    fn ctrl_wheel_steps_flight_speed_by_0_05_within_0_to_5() {
        assert!((wheel_flight_speed(1.0, 1.0) - 1.05).abs() < 1e-6);
        assert!(
            (wheel_flight_speed(1.0, -3.0) - 0.95).abs() < 1e-6,
            "one step per read"
        );
        assert_eq!(wheel_flight_speed(1.0, 0.0), 1.0);
        assert_eq!(wheel_flight_speed(0.02, -1.0), 0.0);
        assert_eq!(wheel_flight_speed(4.99, 1.0), 5.0);
        let mut v = 0.0;
        for _ in 0..200 {
            v = wheel_flight_speed(v, 1.0);
        }
        assert_eq!(v, 5.0);
        // A Ctrl press that wheeled never toggles flight on release.
        assert!(!is_fly_tap(Duration::from_millis(50), true));
    }

    #[test]
    fn ctrl_tap_under_400ms_toggles_flight() {
        assert!(is_fly_tap(Duration::from_millis(120), false));
        assert!(is_fly_tap(Duration::from_millis(399), false));
        assert!(!is_fly_tap(Duration::from_millis(400), false));
        assert!(!is_fly_tap(Duration::from_millis(900), false));
        // Ctrl + wheel adjusted the flight speed: no toggle on release.
        assert!(!is_fly_tap(Duration::from_millis(100), true));
    }

    #[test]
    fn tab_cycles_hotbar_rows_like_java() {
        let mut sim = bta_world::Sim::new(bta_world::World::new(1, WorldType::Empty)).unwrap();
        sim.inventory.slots = [None; 36];
        sim.inventory.slots[9] = Some(bta_world::ItemStack::new(1, 1));
        let run = |sim: &mut bta_world::Sim, cmd| {
            sim.step(InputFrame {
                commands: vec![cmd],
                ..Default::default()
            })
            .unwrap();
        };
        let row = |sim: &bta_world::Sim| {
            crate::gui::hud::hotbar_selector_index(sim.inventory.hotbar_offset)
        };
        assert_eq!(row(&sim), 3);
        for (shift, offset) in [(false, 9), (false, 18), (true, 9), (true, 0), (true, 27)] {
            run(&mut sim, hotbar_switch(shift));
            assert_eq!(sim.inventory.hotbar_offset, offset);
        }
        run(&mut sim, hotbar_switch(true));
        run(&mut sim, hotbar_switch(true));
        assert_eq!(sim.inventory.hotbar_offset, 9);
        assert_eq!(sim.inventory.hotbar()[0].map(|s| s.id), Some(1));
        assert_eq!(row(&sim), 0);
    }
}
