//! Optional HUD activated by ScreenMainMenu's key sequence.
use super::{GuiContext, Ui, WHITE, hud::hotbar_selector_index, stack_name};
use bta_core::nbt::NbtTag;
use winit::keyboard::KeyCode;

#[derive(Default)]
pub(crate) struct Doom {
    progress: usize,
    pub(crate) enabled: bool,
    pub(crate) hurt: bool,
    start: u64,
}

impl Doom {
    pub(super) fn reset_sequence(&mut self) {
        self.progress = 0;
    }

    pub(crate) fn press(&mut self, key: KeyCode, tick: u64) -> bool {
        use KeyCode::*;
        const SEQUENCE: [KeyCode; 11] = [
            KeyI, KeyD, KeyS, KeyP, KeyI, KeyS, KeyP, KeyO, KeyP, KeyD, Enter,
        ];
        if SEQUENCE[self.progress] != key {
            self.progress = 0;
            return false;
        }
        self.progress += 1;
        if self.progress != SEQUENCE.len() {
            return false;
        }
        self.progress = 0;
        self.enabled = !self.enabled;
        self.start = tick;
        true
    }

    pub(super) fn draw(&self, ui: &mut Ui<'_>, ctx: &GuiContext<'_>, tick: u64) {
        let Some(sim) = ctx.sim else { return };
        let p = &sim.player;
        let inv = &sim.inventory;
        let mid = ui.lw / 2.;
        let x = mid.floor();
        let h = ui.lh;
        ui.sheet("doom", [0., 0., 197., 43.], mid - 197., h - 43.);
        ui.sheet("doom", [0., 43., 197., 43.], mid, h - 43.);
        for i in 0..((mid - 197.) / 128.).ceil() as i32 {
            let dx = 197. + i as f32 * 128.;
            ui.sheet("doom", [0., 86., 128., 43.], mid - dx - 128., h - 43.);
            ui.sheet("doom", [0., 86., 128., 43.], mid + dx, h - 43.);
        }
        let phase = tick.saturating_sub(self.start) % 200;
        let face = if p.gamemode.invulnerable() {
            192.
        } else if p.health == 0 {
            224.
        } else if self.hurt {
            128.
        } else if phase > 175 {
            32.
        } else if phase > 150 {
            64.
        } else {
            0.
        };
        ui.sheet("doom", [face, 224., 32., 32.], x - 16., h - 36.);
        if let Some(stack) = inv.held() {
            number(ui, i32::from(stack.count), x - 160., h - 32.);
        }
        number(ui, percent(p.health), x - 116., h - 32.);
        let active = inv.active_slot_index();
        for i in 0..9 {
            let px = x - 90. + 14. * (i % 5) as f32;
            let py = h - 38. + 14. * (i / 5) as f32;
            let selected = i == active % 9;
            ui.sheet(
                "doom",
                [if selected { 0. } else { 13. }, 196., 13., 13.],
                px,
                py,
            );
            ui.text(
                px + 4.,
                py + 3.,
                &(i + 1).to_string(),
                if selected {
                    [160, 160, 160, 255]
                } else {
                    WHITE
                },
            );
        }
        number(ui, percent(p.armor_points), x + 48., h - 32.);
        ui.sheet(
            "doom",
            [0., 129., 6., 6.],
            x + 76.,
            h - 36. + 9. * f32::from(hotbar_selector_index(inv.hotbar_offset)),
        );
        let start = active - (active % 9).saturating_sub(5);
        for (row, slot) in inv.slots[start..start + 4].iter().enumerate() {
            let Some(stack) = *slot else { continue };
            let i = start + row;
            let left = x + 94.;
            let top = h - 37. + row as f32 * 9.;
            let units = stack_name(ctx.assets, stack)
                .encode_utf16()
                .take(10)
                .collect::<Vec<_>>();
            let name = String::from_utf16_lossy(&units).to_uppercase();
            if i == active {
                let data = stack.data.get();
                let color = match (data.get("overrideColor"), data.get("color")) {
                    (Some(NbtTag::Byte(1)), Some(NbtTag::Byte(id))) if (0..16).contains(id) => *id,
                    _ => 0,
                };
                ui.text(left, top, &format!("§{color:x}{name}"), WHITE);
            } else {
                ui.text_flat(left, top, &name, [64, 64, 64, 255]);
            }
            for (value, offset) in [
                (stack.count, 70.),
                (stack.max_stack_size(&ctx.assets.registry), 88.),
            ] {
                ui.text(
                    left + offset - if value < 10 { 0. } else { 6. },
                    top,
                    &value.to_string(),
                    [255, 255, 160, 255],
                );
            }
        }
    }
}

fn percent(value: i32) -> i32 {
    ((value.max(0) as f32 / 20.) * 100.) as i32
}

fn number(ui: &mut Ui<'_>, mut value: i32, mut x: f32, y: f32) {
    const WIDTH: [f32; 10] = [9., 7., 9., 9., 11., 9., 9., 9., 9., 9.];
    const U: [f32; 10] = [0., 9., 16., 25., 34., 45., 54., 63., 72., 81.];
    // drawNumber uses the nonzero quotient as the loop condition.
    while value > 0 {
        let digit = (value % 10) as usize;
        x -= WIDTH[digit];
        ui.sheet("doom", [U[digit], 209., WIDTH[digit], 15.], x, y);
        x -= 1.;
        value /= 10;
    }
}

#[test]
fn title_code_restarts_on_mismatch_and_toggles() {
    use KeyCode::*;
    let mut state = Doom::default();
    for key in [KeyI, KeyD, KeyD, Enter] {
        assert!(!state.press(key, 0));
    }
    for enabled in [true, false] {
        for key in [KeyI, KeyD, KeyS, KeyP, KeyI, KeyS, KeyP, KeyO, KeyP, KeyD] {
            assert!(!state.press(key, 0));
        }
        assert!(state.press(Enter, 0));
        assert_eq!(state.enabled, enabled);
    }
    assert_eq!((percent(0), percent(13), percent(20)), (0, 65, 100));
}
