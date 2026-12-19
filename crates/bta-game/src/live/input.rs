//! Keyboard, mouse and keybind handling for the windowed client.

use super::LiveApp;
use crate::config::DEBUG_CHORDS;
use crate::gui::{Screen, menu::MenuKind, screen_for_action, stack_name};
use bta_world::InputCommand;
use std::time::{Duration, Instant};
use winit::{
    event::{MouseButton, MouseScrollDelta},
    keyboard::KeyCode,
    window::CursorGrabMode,
};

/// `KEY_FLY`: a Left-Ctrl tap shorter than this toggles flight; longer
/// holds (with the wheel) adjust the flight speed instead.
const FLY_TAP: Duration = Duration::from_millis(400);
const MOUSE_KEYS: [&str; 5] = [
    "MouseLeft",
    "MouseRight",
    "MouseMiddle",
    "MouseBack",
    "MouseForward",
];

fn mouse_key_index(button: MouseButton) -> Option<usize> {
    [
        MouseButton::Left,
        MouseButton::Right,
        MouseButton::Middle,
        MouseButton::Back,
        MouseButton::Forward,
    ]
    .iter()
    .position(|&candidate| candidate == button)
}

impl LiveApp {
    pub(super) fn set_grab(&mut self, grab: bool) {
        if grab == self.grabbed {
            return;
        }
        let Some(w) = &self.window else { return };
        if grab {
            if let Some(session) = &mut self.session {
                session.click_timer = 10_004;
            }
            let locked = w.set_cursor_grab(CursorGrabMode::Locked);
            if locked.is_err()
                && let Err(e) = w.set_cursor_grab(CursorGrabMode::Confined)
            {
                tracing::warn!("cursor grab unavailable: {e}");
            }
            w.set_cursor_visible(false);
        } else {
            if let Some(session) = &mut self.session {
                session.attack_edge = false;
                session.use_edge = false;
            }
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
            Some(Screen::WorldSettings) => self.gui.world_type_search(),
            Some(Screen::Guidebook) => self.gui.guide.search.focused,
            Some(
                Screen::Chat
                | Screen::RenameWorld(_)
                | Screen::LabelEditor
                | Screen::WandMobPicker
                | Screen::NbtEditor
                | Screen::SignEdit
                | Screen::Create
                | Screen::Console
                | Screen::TextureViewer
                | Screen::FontViewer
                | Screen::ModelViewer,
            ) => true,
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
            || MOUSE_KEYS
                .iter()
                .zip(self.mouse_keys)
                .any(|(&k, down)| down && k == key)
    }

    pub(super) fn key(&mut self, code: KeyCode, pressed: bool, repeat: bool) {
        let name = format!("{code:?}");
        if self.gui.in_game()
            && ["forward", "back"]
                .iter()
                .any(|action| self.launcher.config.key_for(action) == name)
            && let Some(session) = &mut self.session
        {
            session.auto_walk = false;
        }
        if pressed {
            self.keys.insert(code);
        } else {
            self.keys.remove(&code);
        }
        if !pressed {
            if name == self.launcher.config.key_for("debug")
                && std::mem::take(&mut self.debug_pressed)
                && self.gui.in_game()
            {
                let control = self.keys.contains(&KeyCode::ControlLeft)
                    || self.keys.contains(&KeyCode::ControlRight);
                let option = if control {
                    "show_frame_times"
                } else {
                    "show_debug_screen"
                };
                self.toggle_debug_option(option, None, false);
            }
            if name == self.launcher.config.key_for("fly")
                && let Some(s) = &mut self.session
                && let Some((t, wheeled)) = s.fly_press.take()
                && is_fly_tap(s.sim.player.gamemode, t.elapsed(), wheeled)
                && self.gui.in_game()
            {
                s.commands.push(InputCommand::ToggleNoclip);
            }
            return;
        }
        if self.gui.top() == Some(&Screen::Title) && self.gui.doom.press(code, self.gui.gui_tick())
        {
            self.audio
                .play_sound("mob.pig", bta_audio::SoundCategory::Gui, 1., 1.);
            return;
        }
        if !matches!(self.gui.top(), Some(Screen::Chat | Screen::Create)) {
            match code {
                KeyCode::Backspace => self.input.backspace = true,
                KeyCode::Enter | KeyCode::NumpadEnter => self.input.enter = true,
                KeyCode::Tab => self.input.tab = true,
                KeyCode::ArrowUp => self.input.key_up = true,
                KeyCode::ArrowDown => self.input.key_down = true,
                _ => {}
            }
        }
        if repeat
            && self.gui.top() == Some(&Screen::Guidebook)
            && matches!(code, KeyCode::ArrowLeft | KeyCode::ArrowRight)
        {
            self.input.key = Some(name);
            return;
        }
        if repeat {
            if self.gui.top() == Some(&Screen::HudEditor)
                && [
                    "hud_nudge_up",
                    "hud_nudge_down",
                    "hud_nudge_left",
                    "hud_nudge_right",
                ]
                .iter()
                .any(|action| self.launcher.config.key_for(action) == name)
            {
                self.input.key = Some(name);
            }
            return;
        }
        self.input.key = Some(name.clone());
        let in_game = self.gui.in_game() && self.session.is_some();
        if code == KeyCode::Escape
            || (code == KeyCode::Backspace
                && self.gui.top() == Some(&Screen::Inventory)
                && !self.typing())
        {
            match self.gui.top().cloned() {
                Some(
                    Screen::Title | Screen::Loading(_) | Screen::Death | Screen::ControllerSetup,
                ) => {}
                Some(Screen::WorldSettings) if self.gui.close_world_type_picker() => {}
                Some(Screen::Credits) if self.gui.dismiss_credits_overlay() => {}
                Some(Screen::Controls | Screen::Options)
                    if self.gui.options.rebinding.is_some() => {}
                Some(Screen::Controls | Screen::Options) => {
                    self.gui.pop();
                    self.apply_pending_asset_packs();
                }
                Some(Screen::SoundTest) => {
                    self.audio.preview(None);
                    self.gui.pop();
                }
                Some(Screen::HudEditor) => {}
                Some(Screen::PhotoMode) => self.gui.stack.clear(),
                Some(Screen::Sleep) => {
                    self.queue(InputCommand::WakeUp);
                    self.gui.pop();
                }
                Some(Screen::Inventory) => {
                    self.gui.pop();
                    self.close_inventory();
                }
                Some(Screen::LabelEditor) => {
                    let name = self.gui.finish_label_input(&self.input);
                    if let Some(s) = &mut self.session {
                        s.sim.finish_label(self.gui.item_slot, &name);
                    }
                    self.gui.pop();
                }
                Some(Screen::SignEdit) => {
                    let config = &self.launcher.config;
                    let keyboard = config.option_switch("force_onscreen_keyboard", false)
                        || self
                            .gui
                            .selected_controller(
                                &self.controllers.snapshots,
                                &config.selected_controller,
                            )
                            .is_some();
                    if keyboard && self.gui.sign.as_ref().is_some_and(|s| s.keyboard) {
                        self.input.enter = true;
                        return;
                    }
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
        if name == self.launcher.config.key_for("show_console")
            && crate::gui::options::developer_mode(&self.launcher.config)
        {
            self.input.text.clear();
            if self.gui.top() == Some(&Screen::Console) {
                self.gui.pop();
            } else {
                self.gui.push(Screen::Console);
            }
            return;
        }
        if self.gui.top() == Some(&Screen::TextureViewer) && self.held("debug") {
            if name == self.launcher.config.key_for("debug_texture_atlas") {
                self.gui.pop();
                self.input.text.clear();
                return;
            }
            if name == self.launcher.config.key_for("debug_texture_layer") {
                self.gui.debug_viewers.next_texture_layer();
                self.input.text.clear();
                return;
            }
        }
        if self.typing() {
            if name == self.launcher.config.key_for("screenshot") {
                self.screenshot = Some(super::panorama::Capture::from_keys(&self.keys));
            }
            return;
        }
        if in_game {
            if name == self.launcher.config.key_for("debug") {
                self.debug_pressed = true;
                return;
            }
            if self.held("debug")
                && let Some(action) = DEBUG_CHORDS
                    .into_iter()
                    .find(|action| self.launcher.config.key_for(action) == name)
            {
                self.debug_pressed = false;
                match action {
                    "collision_boxes" => self.toggle_debug_option(
                        "show_collision_boxes",
                        Some("options.showCollisionBoxes"),
                        false,
                    ),
                    "chunk_borders" => self.toggle_debug_option(
                        "show_chunk_borders",
                        Some("options.showChunkBorders"),
                        false,
                    ),
                    "pause_focus" => self.toggle_debug_option(
                        "pause_on_lost_focus",
                        Some("options.pauseOnLostFocus"),
                        true,
                    ),
                    "item_debug_info" => self.toggle_debug_option(
                        "show_item_debug_info",
                        Some("options.showItemDebugInfo"),
                        false,
                    ),
                    "clear_chat" => self.gui.chat.clear_messages(),
                    "debug_texture_atlas" => self.gui.push(Screen::TextureViewer),
                    "debug_texture_layer" => self.gui.debug_viewers.next_texture_layer(),
                    "debug_reload_chunks" => {
                        if let Some(session) = &mut self.session {
                            session.sim.world.invalidate_all_sections();
                        }
                        self.gui.set_status("Reloaded chunk meshes");
                    }
                    "debug_reload_client" => self.reload_client_resources(),
                    "debug_smooth_lighting" => {
                        self.launcher.config.smooth_lighting =
                            !self.launcher.config.smooth_lighting;
                        self.show_debug_option_feedback(
                            "options.ambientOcclusion",
                            self.launcher.config.smooth_lighting,
                        );
                        self.apply_renderer_config();
                        if let Some(session) = &mut self.session {
                            session.sim.world.invalidate_all_sections();
                        }
                        if let Err(e) = self.launcher.save_config() {
                            self.gui.set_status(format!("saving options failed: {e:#}"));
                        }
                    }
                    "debug_lightmap" => self.toggle_debug_lightmap(),
                    "debug_fullbright" => {
                        if self.session.as_ref().is_some_and(|session| session.cheats) {
                            self.fullbright = !self.fullbright;
                        }
                        let value = if self.fullbright { "On" } else { "Off" };
                        self.gui
                            .hud
                            .show_option_feedback(format!("Fullbright: {value}"));
                    }
                    "debug_shortcuts" => self.show_debug_shortcuts(),
                    _ => self.key_action(action, true),
                }
                return;
            }
            if self.held("debug") {
                self.debug_pressed = false;
                return;
            }
        }
        self.dispatch_binding(&name, in_game);
    }

    fn dispatch_binding(&mut self, name: &str, in_game: bool) {
        let actions: Vec<&'static str> = crate::config::KEYBINDS
            .iter()
            .map(|(a, _, _)| *a)
            .filter(|a| !DEBUG_CHORDS.contains(a) && self.launcher.config.key_for(a) == name)
            .collect();
        for action in actions {
            self.key_action(action, in_game);
        }
    }

    fn toggle_debug_option(&mut self, key: &str, label: Option<&str>, default: bool) {
        let config = &mut self.launcher.config;
        let on = !config.option_switch(key, default);
        config.extra.insert(key.into(), f32::from(u8::from(on)));
        if let Some(label) = label {
            self.show_debug_option_feedback(label, on);
        }
        if let Err(e) = self.launcher.save_config() {
            self.gui.set_status(format!("saving options failed: {e:#}"));
        }
    }

    fn show_debug_option_feedback(&mut self, label: &str, on: bool) {
        let lang = &self.assets.lang;
        let name = lang.translate(label);
        let value = lang.translate(if on { "options.on" } else { "options.off" });
        self.gui
            .hud
            .show_option_feedback(format!("{name}: {value}"));
    }

    fn toggle_debug_lightmap(&mut self) {
        let config = &mut self.launcher.config;
        config.colorized_lightmap = !config.colorized_lightmap;
        let style = if config.colorized_lightmap {
            "Colored"
        } else {
            "Gray"
        };
        self.gui
            .hud
            .show_option_feedback(format!("Lightmap: {style}"));
        self.apply_renderer_config();
        if let Err(error) = self.launcher.save_config() {
            self.gui
                .set_status(format!("saving options failed: {error:#}"));
        }
    }

    fn show_debug_shortcuts(&mut self) {
        use crate::config::{KEYBINDS, key_display};
        let config = &self.launcher.config;
        let debug = key_display(config.key_for("debug"));
        let mut chords: Vec<_> = KEYBINDS
            .iter()
            .filter(|(action, _, _)| DEBUG_CHORDS.contains(action) && *action != "debug_shortcuts")
            .map(|(action, label, _)| (key_display(config.key_for(action)), label))
            .collect();
        chords.sort_by(|a, b| a.0.cmp(&b.0));
        self.gui.chat_line("§eKeyboard shortcuts: ");
        for (key, label) in chords {
            self.gui.chat_line(format!("{debug} + {key}: {label}"));
        }
        let release = key_display(config.key_for("release_cursor"));
        self.gui.chat_line(format!("{release}: Release Cursor"));
    }

    pub(super) fn key_action(&mut self, action: &str, in_game: bool) {
        if let Some(slot) = crate::config::HOTBAR_BINDINGS
            .iter()
            .position(|&key| key == action)
        {
            if in_game {
                self.select_hotbar(slot as u8);
            } else if self.gui.top() == Some(&Screen::Inventory) {
                self.input.hotbar_key = Some(slot as u8);
            }
            return;
        }
        match action {
            "release_cursor" if in_game => {
                self.cursor_released = true;
                self.set_grab(false);
            }
            "toggle_frame_limit" if in_game => {
                let config = &mut self.launcher.config;
                let vsync = config.vsync || self.cli.as_ref().is_some_and(|options| options.vsync);
                if let Some(options) = &mut self.cli {
                    options.vsync = false;
                }
                config.vsync = !vsync;
                config.extra.insert("fps_limit".to_owned(), 0.0);
                self.apply_renderer_config();
                if let Err(error) = self.launcher.save_config() {
                    self.gui
                        .set_status(format!("saving options failed: {error:#}"));
                }
            }
            "attack" if in_game => {
                if let Some(s) = &mut self.session {
                    s.attack_edge = true;
                }
            }
            "interact" if in_game => {
                if let Some(s) = &mut self.session {
                    s.use_edge = true;
                }
            }
            "pick_block" if in_game => self.queue_pick_block(),
            "sort_inventory" if self.gui.top() == Some(&Screen::Inventory) => {
                self.input.sort_key = true
            }
            "center_view" if in_game => {
                if let Some(s) = &mut self.session {
                    s.pitch = 0.0;
                }
            }
            "cinematic_camera" if in_game => self.toggle_debug_option("cinematic", None, false),
            "statistics" if in_game => self.gui.push(Screen::Stats),
            "toggle_info_overlay" if in_game => {
                if self.keys.contains(&KeyCode::ControlLeft)
                    || self.keys.contains(&KeyCode::ControlRight)
                {
                    let config = &mut self.launcher.config;
                    let mode = config.option_value("overlay_mode", 0.0) as u8;
                    config
                        .extra
                        .insert("overlay_mode".into(), f32::from((mode % 3 + 1) % 3));
                } else {
                    let overlays = &mut self.launcher.config.overlays;
                    let show = !overlays.iter().any(|enabled| *enabled);
                    overlays.fill(show);
                }
            }
            "toggle_fog" if in_game => {
                let reverse = self.keys.contains(&KeyCode::ShiftLeft)
                    || self.keys.contains(&KeyCode::ShiftRight);
                let distance = cycle_render_distance(self.launcher.config.render_distance, reverse);
                self.launcher.config.render_distance = distance;
                self.render_distance = distance;
                self.apply_renderer_config();
            }
            "toggle_gamma" if in_game => {
                let reverse = self.keys.contains(&KeyCode::ShiftLeft)
                    || self.keys.contains(&KeyCode::ShiftRight);
                self.launcher.config.gamma = cycle_gamma(self.launcher.config.gamma, reverse);
            }
            "lock_rotation" if in_game => {
                if self.keys.contains(&KeyCode::ControlLeft)
                    || self.keys.contains(&KeyCode::ControlRight)
                {
                    let config = &mut self.launcher.config;
                    let mode = config.option_value("rotation_overlay_mode", 0.0) as u8;
                    config.extra.insert(
                        "rotation_overlay_mode".into(),
                        f32::from((mode % 4 + 1) % 4),
                    );
                } else if let Some(s) = &mut self.session {
                    s.sim.placement_rotation = if s.sim.placement_rotation.is_some() {
                        None
                    } else {
                        Some([s.yaw, s.pitch])
                    };
                }
            }
            "fullscreen" => {
                let config = &mut self.launcher.config;
                let fullscreen = !config.option_switch("fullscreen", false);
                config
                    .extra
                    .insert("fullscreen".into(), f32::from(u8::from(fullscreen)));
                self.apply_fullscreen();
                if let Err(e) = self.launcher.save_config() {
                    self.gui.set_status(format!("saving options failed: {e:#}"));
                }
            }
            "screenshot" => self.screenshot = Some(super::panorama::Capture::from_keys(&self.keys)),
            // `KEY_IMMERSIVE_MODE`: off, hide the HUD, hide the HUD and the hand.
            "hide_hud" if self.session.is_some() => {
                let c = &mut self.launcher.config;
                c.immersive_mode = next_immersive_mode(c.immersive_mode);
            }
            "photo_mode" if in_game => self.gui.open_photo_mode(),
            "auto_walk" if in_game => {
                if let Some(s) = &mut self.session {
                    s.auto_walk = true;
                }
            }
            "easy_bridge" if in_game => {
                self.launcher.config.easy_bridge = !self.launcher.config.easy_bridge;
            }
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
            "show_recipe" | "show_usage"
                if self.gui.top() == Some(&Screen::Inventory)
                    && self.gui.slots.hover_item.is_some() =>
            {
                if let (Some(it), Some(s)) = (self.gui.slots.hover_item, &mut self.session) {
                    let name = stack_name(&self.assets, it);
                    self.gui.guide_lookup(name, action == "show_usage");
                    s.sim.award("open_guidebook");
                    self.gui.achievements.collect_sim_progress(&mut s.sim);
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
                    let creative = self
                        .session
                        .as_ref()
                        .is_some_and(|s| s.sim.player.creative());
                    self.open_menu(if creative {
                        MenuKind::Creative
                    } else {
                        MenuKind::Player
                    });
                }
            }
            "drop" => {
                if in_game {
                    let whole = self.keys.contains(&KeyCode::ControlLeft)
                        || self.keys.contains(&KeyCode::ControlRight);
                    self.queue(if whole {
                        InputCommand::DropStack
                    } else {
                        InputCommand::DropItem
                    });
                } else if self.gui.top() == Some(&Screen::Inventory) {
                    self.input.drop_key = true;
                }
            }
            "chat" | "command" | "guidebook" | "achievements"
                if in_game
                    || (action == "guidebook" && self.gui.top() == Some(&Screen::Inventory)) =>
            {
                if let Some(screen) = screen_for_action(action) {
                    // The key's own character must not land in the chat line.
                    self.input.text.clear();
                    if screen == Screen::Chat {
                        self.input.text_edits.clear();
                        self.input.backspace = false;
                        self.input.enter = false;
                        self.input.tab = false;
                        self.input.key_up = false;
                        self.input.key_down = false;
                    }
                    if action == "command" {
                        self.gui.chat.input = "/".into();
                    } else if action == "chat" {
                        self.gui.chat.input.clear();
                    }
                    if screen == Screen::Guidebook {
                        if let Some(s) = &mut self.session {
                            s.sim.award("open_guidebook");
                            self.gui.achievements.collect_sim_progress(&mut s.sim);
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

    /// Middle click uses the pick ray rather than the normal interaction reach.
    fn queue_pick_block(&mut self) {
        if let Some(s) = &mut self.session
            && let Some(hit) = s.sim.pick_target()
        {
            let control = self.keys.contains(&KeyCode::ControlLeft)
                || self.keys.contains(&KeyCode::ControlRight);
            let pos = [hit.pos.x, hit.pos.y, hit.pos.z];
            s.commands.push(if control {
                InputCommand::PickBlockWithData { pos }
            } else {
                InputCommand::PickBlock { pos }
            });
        }
    }

    pub(super) fn queue(&mut self, cmd: InputCommand) {
        if let Some(s) = &mut self.session {
            s.commands.push(cmd);
        }
    }

    pub(super) fn select_hotbar(&mut self, i: u8) {
        if let Some(s) = &mut self.session
            && s.sim.player.held_object.is_none()
        {
            s.hotbar = Some(i);
            s.commands.push(InputCommand::SelectHotbar(i));
        }
    }

    pub(super) fn mouse_button(&mut self, button: MouseButton, pressed: bool) {
        let in_game = self.gui.in_game() && self.session.is_some();
        if let Some(index) = mouse_key_index(button) {
            self.mouse_keys[index] = pressed;
            if pressed {
                if in_game && self.cursor_released && self.focused {
                    self.cursor_released = false;
                    self.set_grab(true);
                }
                self.input.key = Some(MOUSE_KEYS[index].into());
                if matches!(self.gui.top(), Some(Screen::Controls | Screen::Options))
                    && self.gui.options.rebinding.is_some()
                {
                    return;
                }
                let creative_middle = button == MouseButton::Middle
                    && self.gui.top() == Some(&Screen::Inventory)
                    && self
                        .session
                        .as_ref()
                        .is_some_and(|session| session.sim.player.creative());
                if !creative_middle
                    && (!self.typing() || self.gui.top() == Some(&Screen::Inventory))
                {
                    self.dispatch_binding(MOUSE_KEYS[index], in_game);
                }
                if in_game {
                    return;
                }
            }
        }
        if pressed
            && matches!(
                button,
                MouseButton::Left | MouseButton::Right | MouseButton::Middle
            )
            && self.gui.top() == Some(&Screen::Inventory)
        {
            self.input.slot_modifiers = Some([
                self.keys.contains(&KeyCode::ShiftLeft) || self.keys.contains(&KeyCode::ShiftRight),
                self.keys.contains(&KeyCode::ControlLeft)
                    || self.keys.contains(&KeyCode::ControlRight),
                self.keys.contains(&KeyCode::AltLeft) || self.keys.contains(&KeyCode::AltRight),
                self.keys.contains(&KeyCode::Space),
            ]);
            self.input.slot_drag_start = Some(self.input.mouse);
            self.input.slot_drag_path.clear();
        }
        if pressed && button == MouseButton::Right && self.activator_menu_open() {
            self.input.right_drag_start = Some(self.input.mouse);
            self.input.right_drag_path.clear();
        }
        self.ui_mouse_button(button, pressed);
    }

    pub(super) fn activator_menu_open(&self) -> bool {
        self.gui.top() == Some(&Screen::Inventory)
            && matches!(
                self.gui.menu.kind,
                crate::gui::menu::MenuKind::Tile(_, crate::gui::menu::TileUi::Activator)
            )
    }

    pub(super) fn ui_mouse_button(&mut self, button: MouseButton, pressed: bool) {
        if pressed
            && self.gui.top() == Some(&Screen::Guidebook)
            && matches!(button, MouseButton::Back | MouseButton::Forward)
        {
            self.gui.guide.history(button == MouseButton::Forward);
            return;
        }
        match button {
            MouseButton::Left => {
                self.input.down = pressed;
                self.input.pressed |= pressed;
                self.input.released |= !pressed;
            }
            MouseButton::Middle => {
                self.input.middle_pressed |= pressed;
                self.input.middle_down = pressed;
            }
            MouseButton::Right => {
                self.input.right_pressed |= pressed;
                self.input.right_down = pressed;
            }
            _ => {}
        }
    }

    pub(super) fn apply_keyboard_look(&mut self, dt: f32) {
        if !self.focused || !self.gui.in_game() {
            return;
        }
        let axis = |positive, negative| {
            f32::from(u8::from(self.held(positive))) - f32::from(u8::from(self.held(negative)))
        };
        let yaw = axis("look_right", "look_left");
        let pitch = axis("look_down", "look_up");
        let sensitivity = self.launcher.config.mouse_sensitivity_position();
        if let Some(s) = &mut self.session {
            let speed = keyboard_look_speed(
                dt,
                sensitivity,
                self.zoom.sensitivity(),
                s.sim.player.crouched,
            );
            turn(s, yaw * speed, pitch * speed, false);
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
            if ctrl && s.sim.player.flying {
                let v = wheel_flight_speed(self.launcher.config.flight_speed, y);
                s.commands.push(InputCommand::SetFlightSpeed(v));
                if let Some((_, wheeled)) = &mut s.fly_press {
                    *wheeled = true;
                }
                self.launcher.config.flight_speed = v;
                let lang = &self.assets.lang;
                self.gui.hud.show_option_feedback(flight_speed_feedback(
                    lang.translate("options.flightSpeed"),
                    lang.translate("options.off"),
                    v,
                ));
                if let Err(error) = self.launcher.save_config() {
                    self.gui
                        .set_status(format!("saving options failed: {error:#}"));
                }
            } else {
                let cur = s.hotbar.unwrap_or(s.sim.inventory.selected) as i32;
                let next = (cur - y.signum() as i32).rem_euclid(9) as u8;
                self.select_hotbar(next);
            }
        }
    }

    /// Raw mouse motion turns the camera while the cursor is grabbed. With
    /// `SMOOTH_CAMERA` the motion is gathered for [`Self::apply_smooth_look`].
    pub(super) fn mouse_motion(&mut self, delta: (f64, f64)) {
        let cfg = &self.launcher.config;
        if self.grabbed
            && let Some(s) = &mut self.session
        {
            let (dx, dy) = (delta.0 as f32, delta.1 as f32);
            if cfg.option_switch("cinematic", false) {
                s.pending_look[0] += dx;
                s.pending_look[1] += dy;
                return;
            }
            let sens = cfg.mouse_sensitivity * self.zoom.sensitivity();
            turn(s, dx * sens, dy * sens, cfg.invert_mouse);
        }
    }

    /// `WorldRenderer.updateCameraAndRender` once per frame: the cinematic camera
    /// feeds this frame's motion through the `MouseFilter`s (which keep gliding
    /// with no new motion); otherwise the filters reset.
    pub(super) fn apply_smooth_look(&mut self) {
        let cfg = &self.launcher.config;
        let Some(s) = &mut self.session else { return };
        let delta = std::mem::take(&mut s.pending_look);
        if !cfg.option_switch("cinematic", false) {
            s.look_filter = Default::default();
            return;
        }
        if !self.grabbed {
            return;
        }
        // Java works in `f2 = (0.6 s + 0.2)³ · 8` units turned by 0.15°; this port's
        // sensitivity is degrees per pixel (0.15 at Java's default `f2 = 1`).
        let f2 = cfg.mouse_sensitivity * self.zoom.sensitivity() / 0.15;
        let [fx, fy] = &mut s.look_filter;
        let dx = fx.smoothed(delta[0] * f2, 0.05 * f2) * 0.15;
        let dy = fy.smoothed(delta[1] * f2, 0.05 * f2) * 0.15;
        turn(s, dx, dy, cfg.invert_mouse);
    }
}

/// `PlayerLocal.interpolateTurn` with `INVERT_MOUSE` flipping the pitch.
fn turn(s: &mut super::session::Session, yaw: f32, pitch: f32, invert: bool) {
    let pitch = if invert { -pitch } else { pitch };
    s.yaw = (s.yaw + yaw).rem_euclid(360.0);
    s.pitch = (s.pitch + pitch).clamp(-90.0, 90.0);
}

fn cycle_render_distance(value: u32, reverse: bool) -> u32 {
    let min = *crate::config::RENDER_DISTANCE_RANGE.start();
    let max = *crate::config::RENDER_DISTANCE_RANGE.end();
    match (reverse, value) {
        (true, v) if v <= min => max,
        (false, v) if v >= max => min,
        (true, v) => ((v - 1) / 8 * 8).max(min),
        (false, v) => (v / 8 * 8 + 8).min(max),
    }
}

fn cycle_gamma(value: f32, reverse: bool) -> f32 {
    let step = if value < 0.125 {
        0
    } else if value < 0.375 {
        1
    } else if value > 0.875 {
        4
    } else if value > 0.625 {
        3
    } else {
        2
    };
    ((step + if reverse { 4 } else { 1 }) % 5) as f32 * 0.25
}

/// `net.minecraft.client.input.MouseFilter`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct MouseFilter {
    target: f32,
    applied: f32,
    velocity: f32,
}

impl MouseFilter {
    /// `getSmoothedDelta(delta, factor)`.
    pub(crate) fn smoothed(&mut self, delta: f32, factor: f32) -> f32 {
        self.target += delta;
        let mut d = (self.target - self.applied) * factor;
        self.velocity += (d - self.velocity) * 0.5;
        if (d > 0.0 && d > self.velocity) || (d < 0.0 && d < self.velocity) {
            d = self.velocity;
        }
        self.applied += d;
        d
    }
}

/// `KEY_FLY` released: a short tap toggles flight unless the wheel was used to
/// change the flight speed during the hold.
fn is_fly_tap(mode: bta_world::Gamemode, held: Duration, wheeled: bool) -> bool {
    mode.has_player_flight() && !wheeled && held < FLY_TAP
}

fn keyboard_look_speed(dt: f32, sensitivity: f32, zoom: f32, sneaking: bool) -> f32 {
    let speed = 150.0 * dt * (sensitivity + 0.5) * zoom;
    if sneaking { speed * 0.5 } else { speed }
}

/// Physical key names are shared by live keyboard bindings and scenario input.
pub(crate) fn hotbar_digit(key: &str) -> Option<u8> {
    match key.strip_prefix("Digit")?.as_bytes() {
        [digit @ b'1'..=b'9'] => Some(digit - b'1'),
        _ => None,
    }
}

/// `KEY_HOTBAR_SWITCH` (Tab): the next hotbar row, Shift+Tab the previous one.
pub(super) fn hotbar_switch(shift: bool) -> InputCommand {
    InputCommand::CycleHotbarRow { reverse: shift }
}

/// `KEY_IMMERSIVE_MODE` (`F1`): off -> hide the HUD -> hide the HUD and hand -> off.
pub(crate) fn next_immersive_mode(mode: u8) -> u8 {
    (mode + 1) % 3
}

/// `HudComponents.DYNAMIC_TOOLTIP.setOptionNameAndValueString(FLIGHT_SPEED)`.
/// `OptionFloat.getDisplayString` truncates `value * 100` and uses `options.off` at 0.
fn flight_speed_feedback(name: &str, off: &str, speed: f32) -> String {
    if speed == 0.0 {
        format!("{name}: {off}")
    } else {
        format!("{name}: {}%", (speed * 100.0) as i32)
    }
}

/// Ctrl + wheel while creative-flying: the flight speed in `0.05` steps, `0..=5`.
pub(crate) fn wheel_flight_speed(speed: f32, scroll: f32) -> f32 {
    if scroll == 0.0 {
        return speed;
    }
    (((speed * 20.0).round() + scroll.signum()) / 20.0).clamp(0.0, 5.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_input_hotkeys_flight_filter_and_hotbar() {
        for target in [
            "https://github.com/Kxnar/bta-rust/issues/new?a=1&b=2",
            "My Saves/Test (1)",
        ] {
            let command = crate::live::actions::external_command(target.as_ref());
            assert_eq!(
                command.get_args().collect::<Vec<_>>(),
                [std::ffi::OsStr::new(target)]
            );
            #[cfg(windows)]
            assert_eq!(command.get_program(), "explorer.exe");
        }
        {
            assert_eq!(keyboard_look_speed(1.0, 0.5, 1.0, false), 150.0);
            assert_eq!(keyboard_look_speed(1.0, 0.5, 1.0, true), 75.0);
            assert_eq!(keyboard_look_speed(1.0, 0.5, 0.25, true), 18.75);
        }
        {
            assert_eq!(cycle_render_distance(13, false), 16);
            assert_eq!(cycle_render_distance(16, true), 8);
            assert_eq!(cycle_render_distance(32, false), 2);
            assert_eq!(cycle_render_distance(2, true), 32);
            assert_eq!(cycle_gamma(0.5, false), 0.75);
            assert_eq!(cycle_gamma(1.0, false), 0.0);
            assert_eq!(cycle_gamma(0.0, true), 1.0);
        }
        {
            let mut f = MouseFilter::default();
            // getSmoothedDelta(10, 0.05): d = 0.5, velocity 0.25, clamped to 0.25.
            assert_eq!(f.smoothed(10.0, 0.05), 0.25);
            // With no new motion the camera keeps easing toward the target.
            let next = f.smoothed(0.0, 0.05);
            assert!(next > 0.0 && next < 0.5);
            let mut total = 0.25 + next;
            for _ in 0..2000 {
                total += f.smoothed(0.0, 0.05);
            }
            assert!((total - 10.0).abs() < 1e-2, "{total}");
        }
        {
            assert_eq!(next_immersive_mode(0), 1);
            assert_eq!(next_immersive_mode(1), 2);
            assert_eq!(next_immersive_mode(2), 0);
            // Default bind and the HUD rule (`immersive == 0` draws the HUD).
            let c = crate::config::GameConfig::default();
            assert_eq!(c.key_for("hide_hud"), "F1");
            assert_eq!(c.immersive_mode, 0);
        }
        {
            assert!((wheel_flight_speed(1.0, 1.0) - 1.05).abs() < 1e-6);
            assert!(
                (wheel_flight_speed(1.0, -3.0) - 0.95).abs() < 1e-6,
                "one step per read"
            );
            for (speed, value) in [
                (0.0, "OFF"),
                (0.5, "50%"),
                (1.05, "104%"),
                (4.95, "494%"),
                (5.0, "500%"),
            ] {
                assert_eq!(
                    flight_speed_feedback("Flight Speed", "OFF", speed),
                    format!("Flight Speed: {value}")
                );
            }
            assert_eq!(wheel_flight_speed(1.0, 0.0), 1.0);
            assert_eq!(wheel_flight_speed(0.02, -1.0), 0.0);
            assert_eq!(wheel_flight_speed(4.99, 1.0), 5.0);
            let mut v = 0.0;
            for _ in 0..200 {
                v = wheel_flight_speed(v, 1.0);
            }
            assert_eq!(v, 5.0);
            // A Ctrl press that wheeled never toggles flight on release.
            use bta_world::Gamemode::{Creative, Spectator, Survival};
            let tap = Duration::from_millis(50);
            assert!(is_fly_tap(Spectator, tap, false));
            assert!(!is_fly_tap(Survival, tap, false));
            assert!(!is_fly_tap(Spectator, tap, true));
            assert!(!is_fly_tap(Creative, tap, true));
        }
        {
            use bta_world::Gamemode::Creative;
            assert!(is_fly_tap(Creative, Duration::from_millis(120), false));
            assert!(is_fly_tap(Creative, Duration::from_millis(399), false));
            assert!(!is_fly_tap(Creative, Duration::from_millis(400), false));
            assert!(!is_fly_tap(Creative, Duration::from_millis(900), false));
            // Ctrl + wheel adjusted the flight speed: no toggle on release.
            assert!(!is_fly_tap(Creative, Duration::from_millis(100), true));
        }
        {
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
            sim.player.held_object = Some(bta_world::HeldObject {
                block: bta_world::ids::DIRT,
                meta: 0,
                entity: None,
            });
            for cmd in [
                InputCommand::SelectHotbar(5),
                hotbar_switch(false),
                hotbar_switch(true),
            ] {
                run(&mut sim, cmd);
                assert_eq!(
                    (sim.inventory.selected, sim.inventory.hotbar_offset),
                    (0, 9)
                );
            }
            sim.player.held_object = None;
            run(&mut sim, InputCommand::SelectHotbar(5));
            assert_eq!(sim.inventory.selected, 5);
        }
    }

    use bta_world::{InputFrame, WorldType};
}
