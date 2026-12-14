//! Poll SDL's standard gamepad mapping without requiring an SDL window or a
//! system library at link time. All calls run on the winit event-loop thread.

use std::{
    ffi::{CStr, c_char, c_void},
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use libloading::Library;
use winit::{event::MouseButton, keyboard::KeyCode};

use super::LiveApp;
use crate::{
    config::GameConfig,
    gui::{
        PadSnapshot, Screen, TextEdit,
        machines::MachineKind,
        menu::{MenuKind, SlotRef},
    },
};

type Handle = *mut c_void;
#[repr(C)]
struct Guid([u8; 16]);

struct Sdl {
    _library: Library,
    quit: unsafe extern "C" fn(u32),
    update: unsafe extern "C" fn(),
    count: unsafe extern "C" fn() -> i32,
    is_gamepad: unsafe extern "C" fn(i32) -> i32,
    open: unsafe extern "C" fn(i32) -> Handle,
    close: unsafe extern "C" fn(Handle),
    attached: unsafe extern "C" fn(Handle) -> i32,
    instance: unsafe extern "C" fn(i32) -> i32,
    guid: unsafe extern "C" fn(i32) -> Guid,
    name: unsafe extern "C" fn(Handle) -> *const c_char,
    axis: unsafe extern "C" fn(Handle, i32) -> i16,
    button: unsafe extern "C" fn(Handle, i32) -> u8,
}

const SDL_GAMEPAD: u32 = 0x2000;

impl Sdl {
    fn load() -> Result<Self> {
        let library = [
            "libSDL2-2.0.so.0",
            "SDL2.dll",
            "libSDL2-2.0.0.dylib",
            "libSDL2.dylib",
        ]
        .into_iter()
        // SAFETY: SDL is loaded only from the platform's normal library search path.
        .find_map(|name| unsafe { Library::new(name) }.ok())
        .context("SDL2 gamepad library unavailable")?;
        // SAFETY: the SDL2 symbols below use the ABI and types declared in its public headers.
        let sdl = unsafe {
            let init: unsafe extern "C" fn(u32) -> i32 = *library.get(b"SDL_InitSubSystem\0")?;
            let sdl = Self {
                quit: *library.get(b"SDL_QuitSubSystem\0")?,
                update: *library.get(b"SDL_GameControllerUpdate\0")?,
                count: *library.get(b"SDL_NumJoysticks\0")?,
                is_gamepad: *library.get(b"SDL_IsGameController\0")?,
                open: *library.get(b"SDL_GameControllerOpen\0")?,
                close: *library.get(b"SDL_GameControllerClose\0")?,
                attached: *library.get(b"SDL_GameControllerGetAttached\0")?,
                instance: *library.get(b"SDL_JoystickGetDeviceInstanceID\0")?,
                guid: *library.get(b"SDL_JoystickGetDeviceGUID\0")?,
                name: *library.get(b"SDL_GameControllerName\0")?,
                axis: *library.get(b"SDL_GameControllerGetAxis\0")?,
                button: *library.get(b"SDL_GameControllerGetButton\0")?,
                _library: library,
            };
            anyhow::ensure!(init(SDL_GAMEPAD) == 0, "SDL2 gamepad initialization failed");
            sdl
        };
        Ok(sdl)
    }
}

struct Device {
    handle: Handle,
    instance: i32,
    snapshot: PadSnapshot,
}

pub(super) struct Controllers {
    sdl: Option<Sdl>,
    devices: Vec<Device>,
    next_scan: Instant,
    pub(super) snapshots: Vec<PadSnapshot>,
    pub(super) state: ControllerState,
    pub(super) sneak_latched: bool,
    was_in_game: bool,
    last_inventory_slot: Option<SlotRef>,
    craft_hold_ticks: f32,
}

impl Controllers {
    pub(super) fn new() -> Self {
        Self {
            sdl: Sdl::load()
                .inspect_err(|error| tracing::debug!(%error))
                .ok(),
            devices: Vec::new(),
            next_scan: Instant::now(),
            snapshots: Vec::new(),
            state: ControllerState::default(),
            sneak_latched: false,
            was_in_game: false,
            last_inventory_slot: None,
            craft_hold_ticks: 0.0,
        }
    }

    fn poll(&mut self, now: Instant) {
        let Some(sdl) = &self.sdl else { return };
        // SAFETY: the SDL subsystem is initialized, the library is owned here, and
        // only non-null handles opened here are queried and closed.
        unsafe {
            (sdl.update)();
            self.devices.retain(|device| {
                let attached = (sdl.attached)(device.handle) != 0;
                if !attached {
                    (sdl.close)(device.handle);
                }
                attached
            });
            if now >= self.next_scan {
                self.next_scan = now + Duration::from_millis(500);
                for index in 0..(sdl.count)() {
                    let instance = (sdl.instance)(index);
                    if instance < 0
                        || (sdl.is_gamepad)(index) == 0
                        || self.devices.iter().any(|d| d.instance == instance)
                    {
                        continue;
                    }
                    let handle = (sdl.open)(index);
                    if handle.is_null() {
                        continue;
                    }
                    let name = (sdl.name)(handle);
                    let name = if name.is_null() {
                        "Controller".into()
                    } else {
                        CStr::from_ptr(name).to_string_lossy().into_owned()
                    };
                    let guid = (sdl.guid)(index)
                        .0
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect();
                    self.devices.push(Device {
                        handle,
                        instance,
                        snapshot: PadSnapshot {
                            instance,
                            guid,
                            name,
                            ..Default::default()
                        },
                    });
                }
            }
            self.snapshots.clear();
            for device in &mut self.devices {
                device.snapshot.axes = std::array::from_fn(|axis| {
                    (f32::from((sdl.axis)(device.handle, axis as i32)) / 32767.0).max(-1.0)
                });
                device.snapshot.buttons =
                    std::array::from_fn(|button| (sdl.button)(device.handle, button as i32) != 0);
                self.snapshots.push(device.snapshot.clone());
            }
        }
    }
}

impl Drop for Controllers {
    fn drop(&mut self) {
        if let Some(sdl) = &self.sdl {
            // SAFETY: all handles belong to the initialized SDL2 subsystem owned here.
            unsafe {
                for device in &self.devices {
                    (sdl.close)(device.handle);
                }
                (sdl.quit)(SDL_GAMEPAD);
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct ControllerState {
    pub(super) movement: [f32; 2],
    look: [f32; 2],
    pub(super) buttons: [bool; 15],
    pub(super) attack: bool,
    pub(super) interact: bool,
    connected: bool,
}

fn stick([x, y]: [f32; 2], deadzone: f32) -> [f32; 2] {
    let length = x.hypot(y);
    if length <= deadzone {
        return [0.0; 2];
    }
    let dx = x / length * deadzone;
    let dy = y / length * deadzone;
    [(x - dx) / (1.0 - dx.abs()), (y - dy) / (1.0 - dy.abs())]
}

impl ControllerState {
    fn from_pad(pad: Option<&PadSnapshot>, cfg: &GameConfig) -> Self {
        let Some(pad) = pad else {
            return Self::default();
        };
        let [lx, ly, rx, ry, lt, rt] = pad.axes;
        let mut buttons = pad.buttons;
        if cfg.option_switch("controller_swap_ab", false) {
            buttons.swap(0, 1);
        }
        if cfg.option_switch("controller_swap_xy", false) {
            buttons.swap(2, 3);
        }
        let swap = cfg.option_switch("controller_swap_triggers", false);
        if swap {
            buttons.swap(9, 10);
        }
        Self {
            movement: stick([lx, ly], cfg.option_value("controller_deadzone_left", 0.25)),
            look: stick(
                [rx, ry],
                cfg.option_value("controller_deadzone_right", 0.25),
            ),
            buttons,
            attack: if swap { lt > 0.5 } else { rt > 0.5 },
            interact: if swap { rt > 0.5 } else { lt > 0.5 },
            connected: true,
        }
    }
}

fn slot_at(
    slots: &[([f32; 2], SlotRef)],
    cursor: [f32; 2],
    scale: f32,
) -> Option<([f32; 2], SlotRef)> {
    slots.iter().copied().find(|(pos, _)| {
        (pos[0] - cursor[0]).abs() < 10.0 * scale && (pos[1] - cursor[1]).abs() < 10.0 * scale
    })
}

fn move_slot(
    slots: &[([f32; 2], SlotRef)],
    current: [f32; 2],
    direction: usize,
    scale: f32,
) -> Option<[f32; 2]> {
    let axis = usize::from(direction < 2);
    let sign = if direction.is_multiple_of(2) {
        -1.0
    } else {
        1.0
    };
    let in_line = slots
        .iter()
        .map(|&(point, _)| point)
        .filter(|p| (p[1 - axis] - current[1 - axis]).abs() < 12.0 * scale);
    let first = |a: &[f32; 2], b: &[f32; 2]| (a[axis] * sign).total_cmp(&(b[axis] * sign));
    in_line
        .clone()
        .filter(|p| (p[axis] - current[axis]) * sign > 0.0)
        .min_by(first)
        .or_else(|| in_line.min_by(first))
}

fn crafting_group_slot(
    menu: MenuKind,
    current: Option<SlotRef>,
    result_trigger: bool,
    remembered: &mut Option<SlotRef>,
) -> Option<SlotRef> {
    let (input, output, fallback, remember_from) = match menu {
        MenuKind::Player => (SlotRef::Craft(0), SlotRef::CraftOut, 22, 10),
        MenuKind::Workbench(_) => (SlotRef::Craft(4), SlotRef::CraftOut, 23, 0),
        MenuKind::Furnace(_) => (SlotRef::Furnace(0), SlotRef::Furnace(2), 22, 16),
        MenuKind::Machine(_, MachineKind::BlastFurnace) => {
            (SlotRef::Machine(0), SlotRef::Machine(3), 21, 15)
        }
        _ => return None,
    };
    let is_input = current.is_some_and(|slot| menu.is_controller_craft_input(slot));
    if result_trigger {
        if current == Some(output) {
            return remembered.or(Some(SlotRef::Inv(fallback)));
        }
        if let Some(slot @ SlotRef::Inv(_)) = current {
            *remembered = Some(slot);
        }
        return Some(output);
    }
    if current.is_none() || is_input {
        return if is_input {
            remembered.or(Some(SlotRef::Inv(fallback)))
        } else {
            Some(SlotRef::Inv(fallback))
        };
    }
    if let Some(slot @ SlotRef::Inv(i)) = current
        && i >= remember_from
    {
        *remembered = Some(slot);
    }
    Some(input)
}

fn held_craft_repeats(ticks: &mut f32, pressed: bool, held: bool, elapsed: f32) -> u32 {
    if !held {
        *ticks = 0.0;
        return 0;
    }
    if pressed || *ticks == 0.0 {
        *ticks = 1.0;
        return 0;
    }
    let repeats = |ticks: f32| (ticks as u32).saturating_sub(9) / 2;
    let before = repeats(*ticks);
    *ticks += elapsed * 20.0;
    repeats(*ticks) - before
}

impl LiveApp {
    pub(super) fn poll_controllers(&mut self, now: Instant, dt: f32) {
        self.controllers.poll(now);
        let cfg = &self.launcher.config;
        let selected = self
            .gui
            .selected_controller(&self.controllers.snapshots, &cfg.selected_controller);
        let state = ControllerState::from_pad(selected.filter(|_| self.focused), cfg);
        let old = std::mem::replace(&mut self.controllers.state, state);
        let pressed = |i: usize| state.buttons[i] && !old.buttons[i];
        let in_game = self.gui.in_game() && self.session.is_some();
        let opened_screen =
            std::mem::replace(&mut self.controllers.was_in_game, in_game) && !in_game;
        let craft_screen = self.gui.top() == Some(&Screen::Inventory);
        self.input.controller_craft_repeats = held_craft_repeats(
            &mut self.controllers.craft_hold_ticks,
            pressed(0),
            craft_screen && state.buttons[0],
            dt,
        );
        if !state.connected {
            self.controllers.sneak_latched = false;
        } else if in_game
            && pressed(8)
            && self.session.as_ref().is_some_and(|s| !s.sim.player.flying)
        {
            self.controllers.sneak_latched = !self.controllers.sneak_latched;
        }
        if !state.connected && !old.connected {
            return;
        }
        if in_game {
            let speed = 300.0
                * dt
                * (cfg.option_value("controller_sensitivity", 0.5) + 0.5)
                * self.zoom.sensitivity();
            if let Some(session) = &mut self.session {
                session.yaw = (session.yaw + state.look[0] * speed).rem_euclid(360.0);
                session.pitch = (session.pitch + state.look[1] * speed).clamp(-90.0, 90.0);
                if state.attack && !old.attack {
                    session.attack_edge = true;
                }
                if state.interact && !old.interact {
                    session.use_edge = true;
                }
            }
            for (button, action) in [
                (1, "drop"),
                (7, "perspective"),
                (9, "hotbar_left"),
                (10, "hotbar_right"),
            ] {
                if pressed(button) {
                    self.key_action(action, true);
                }
            }
            if pressed(11) || pressed(12) {
                self.queue(super::input::hotbar_switch(pressed(11)));
            }
            if pressed(13)
                && self
                    .session
                    .as_ref()
                    .is_some_and(|s| s.sim.player.gamemode.has_player_flight())
            {
                self.queue(bta_world::InputCommand::ToggleNoclip);
            }
            if pressed(2) || pressed(3) {
                self.key_action("inventory", true);
            } else if pressed(6) {
                self.gui.push(Screen::Pause);
            }
            if pressed(14) {
                self.key_action("guidebook", true);
            }
        } else if self.focused {
            if self.gui.photo_active() {
                self.gui
                    .photo
                    .controller(state.look, state.buttons[9], state.interact);
            }
            let scale = crate::gui::scaled_resolution(
                self.window.as_ref().map_or(1280, |w| w.inner_size().width) as f32,
                self.window.as_ref().map_or(720, |w| w.inner_size().height) as f32,
                cfg.gui_scale,
            ) as f32;
            if let Some(window) = &self.window {
                let size = window.inner_size();
                let speed = scale
                    * 300.0
                    * dt
                    * (cfg.option_value("controller_menu_sensitivity", 0.5) + 0.5);
                let limits = [
                    size.width.saturating_sub(1) as f32,
                    size.height.saturating_sub(1) as f32,
                ];
                let old_cursor = self.input.mouse;
                if opened_screen && state.connected {
                    self.input.mouse = [size.width as f32 / 2.0, size.height as f32 / 2.0];
                }
                for ((pos, axis), limit) in
                    self.input.mouse.iter_mut().zip(state.movement).zip(limits)
                {
                    *pos = (*pos + (axis * axis * axis + axis) / 2.0 * speed).clamp(0.0, limit);
                }
                if self.gui.top() == Some(&Screen::Inventory) {
                    let slots = &self.gui.slots.controller_slots;
                    let current = slot_at(slots, self.input.mouse, scale);
                    if let Some((pos, _)) = current {
                        for direction in [3, 2, 0, 1].into_iter().filter(|d| pressed(11 + d)) {
                            if let Some(next) = move_slot(slots, pos, direction, scale) {
                                self.input.mouse = next;
                            }
                        }
                    }
                    for result in [false, true] {
                        let trigger = if result {
                            state.attack && !old.attack
                        } else {
                            state.interact && !old.interact
                        };
                        if trigger
                            && let Some(target) = crafting_group_slot(
                                self.gui.menu.kind,
                                current.map(|(_, slot)| slot),
                                result,
                                &mut self.controllers.last_inventory_slot,
                            )
                            && let Some((point, _)) = slots.iter().find(|(_, slot)| *slot == target)
                        {
                            self.input.mouse = *point;
                        }
                    }
                }
                if state.movement != [0.0; 2] || old_cursor != self.input.mouse {
                    let _ = window.set_cursor_position(winit::dpi::PhysicalPosition::new(
                        self.input.mouse[0],
                        self.input.mouse[1],
                    ));
                }
            }
            if state.buttons[0] != old.buttons[0] {
                self.ui_mouse_button(MouseButton::Left, state.buttons[0]);
            }
            if state.buttons[3] != old.buttons[3] {
                self.ui_mouse_button(MouseButton::Right, state.buttons[3]);
            }
            if pressed(2) && self.gui.top() == Some(&Screen::Inventory) {
                self.input.pressed = true;
                self.input.controller_quick_move = true;
            }
            if self.gui.top() == Some(&Screen::ControllerSetup) && pressed(1) {
                self.gui.pop();
            } else if pressed(1) {
                if matches!(self.gui.top(), Some(Screen::Chat | Screen::Create)) {
                    self.input
                        .text_edits
                        .push(TextEdit::Backspace { word: false });
                } else {
                    self.key(KeyCode::Backspace, true, false);
                    self.key(KeyCode::Backspace, false, false);
                }
            }
            if pressed(6) {
                self.key(KeyCode::Escape, true, false);
                self.key(KeyCode::Escape, false, false);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controller_navigation_deadzone_and_craft_repeat() {
        {
            let slots = [[10.0, 10.0], [30.0, 10.0], [10.0, 30.0], [30.0, 30.0]]
                .map(|pos| (pos, SlotRef::CraftOut));
            assert_eq!(move_slot(&slots, slots[0].0, 3, 1.0), Some(slots[1].0));
            assert_eq!(move_slot(&slots, slots[1].0, 1, 1.0), Some(slots[3].0));
            assert_eq!(move_slot(&slots, slots[0].0, 0, 1.0), Some(slots[2].0));
            assert_eq!(slot_at(&slots, [50.0, 10.0], 1.0), None);
        }
        {
            let mut last = None;
            let select = |current, result, last: &mut Option<SlotRef>| {
                crafting_group_slot(MenuKind::Player, current, result, last)
            };
            assert_eq!(select(None, false, &mut last), Some(SlotRef::Inv(22)));
            assert_eq!(select(None, true, &mut last), Some(SlotRef::CraftOut));
            assert_eq!(
                select(Some(SlotRef::Inv(20)), false, &mut last),
                Some(SlotRef::Craft(0))
            );
            assert_eq!(
                select(Some(SlotRef::Craft(4)), false, &mut last),
                Some(SlotRef::Inv(20))
            );
            assert_eq!(
                select(Some(SlotRef::Inv(6)), true, &mut last),
                Some(SlotRef::CraftOut)
            );
            assert_eq!(
                select(Some(SlotRef::CraftOut), true, &mut last),
                Some(SlotRef::Inv(6))
            );
        }
        {
            let mut ticks = 0.0;
            assert_eq!(held_craft_repeats(&mut ticks, true, true, 0.05), 0);
            assert_eq!(held_craft_repeats(&mut ticks, false, true, 0.45), 0);
            assert_eq!(held_craft_repeats(&mut ticks, false, true, 0.05), 1);
            assert_eq!(held_craft_repeats(&mut ticks, false, true, 0.20), 2);
            assert_eq!(held_craft_repeats(&mut ticks, false, false, 1.00), 0);
            assert_eq!(ticks, 0.0);
        }
        {
            assert_eq!(stick([0.1, 0.1], 0.25), [0.0, 0.0]);
            assert_eq!(stick([1.0, 0.0], 0.25), [1.0, 0.0]);
            let mut config = GameConfig::default();
            let mut pad = PadSnapshot {
                axes: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                ..Default::default()
            };
            pad.buttons[1] = true;
            assert!(ControllerState::from_pad(Some(&pad), &config).interact);
            config.extra.insert("controller_swap_triggers".into(), 1.0);
            config.extra.insert("controller_swap_ab".into(), 1.0);
            let state = ControllerState::from_pad(Some(&pad), &config);
            assert!(state.attack && !state.interact && state.buttons[0] && !state.buttons[1]);
        }
    }
}
