//! ScreenSignEditor cancels the tile renderer's yaw. In orthographic projection
//! only the front faces of the post and board remain visible.
use super::{SignEdit, Ui, sheets};
use bta_assets::{PreparedAssets, SIGN_BOARD_COLORS, SIGN_PICTURES};

const SCALE: f32 = 93.75;
const MODEL: f32 = SCALE * 0.041666668;
const FONT: f32 = SCALE * 0.011111113;

fn geometry(width: f32, wall: bool) -> [f32; 4] {
    let center = if wall { 13. } else { 20. };
    let y = SCALE * (1.0625 + 0.75) - (center + 6.) * MODEL;
    [width / 2. - 12. * MODEL, y, 24. * MODEL, 12. * MODEL]
}

fn paint(sign: &SignEdit) -> Option<&'static str> {
    sign.paint
        .and_then(|n| SIGN_BOARD_COLORS.get(usize::from(n)).copied())
}

pub(super) fn board(
    ui: &mut Ui<'_>,
    assets: &PreparedAssets,
    sign: &SignEdit,
    picture: u8,
    [x, y, w, h]: [f32; 4],
    dim: bool,
) {
    let name = SIGN_PICTURES
        .get(usize::from(picture))
        .copied()
        .unwrap_or("none");
    let Some(face) = sheets::sign_face(assets, paint(sign), name, dim) else {
        return;
    };
    let sx = w / face.size[0] as f32;
    let sy = h / face.size[1] as f32;
    for &(dx, dy, len, color) in &face.runs {
        ui.fill(
            [
                x + f32::from(dx) * sx,
                y + f32::from(dy) * sy,
                f32::from(len) * sx,
                sy,
            ],
            color,
        );
    }
}

pub(super) fn draw(
    ui: &mut Ui<'_>,
    assets: &PreparedAssets,
    sign: &SignEdit,
    blink: bool,
    fancy: bool,
) {
    let rect = geometry(ui.lw, sign.wall);
    let x = ui.lw / 2.;
    if !sign.wall {
        let sheet = paint(sign).map_or_else(|| "sign".into(), |c| format!("sign-board-{c}"));
        ui.sheet_tinted(
            &sheet,
            [2., 16., 2., 14.],
            [x - MODEL, rect[1] + rect[3], 2. * MODEL, 14. * MODEL],
            [255; 4],
        );
    }
    board(ui, assets, sign, sign.picture, rect, false);
    let mut ink = assets.sign_colors[usize::from(sign.ink.min(15))];
    if sign.glowing {
        for v in &mut ink[..3] {
            *v = v.saturating_add(96);
        }
    }
    let scale = ui.s * FONT;
    for (i, line) in sign.lines.iter().enumerate() {
        let marked = blink && i == sign.line;
        let markers = if marked {
            ui.width("> ") + ui.width(" <")
        } else {
            0.
        };
        let left = x - ((ui.width(line) + markers) / 2.).floor() * FONT;
        let y = rect[1] + 6. * MODEL + (10. * i as f32 - 20.) * FONT;
        let center = left + ui.width("> ") * FONT;
        let right = center + ui.width(line) * FONT;
        let mut text = |x: f32, value: &str, color: [u8; 4]| {
            let pos = [x * ui.s, y * ui.s];
            if sign.glowing && fancy {
                let border = [color[0] / 4, color[1] / 4, color[2] / 4, 255];
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        if dx != 0 || dy != 0 {
                            ui.list.text(
                                [pos[0] + dx as f32 * scale, pos[1] + dy as f32 * scale],
                                value,
                                scale,
                                border,
                            );
                        }
                    }
                }
            }
            ui.list.text(pos, value, scale, color);
        };
        if marked {
            text(left, "> ", [0, 0, 0, 255]);
            text(center, line, ink);
            text(right, " <", [0, 0, 0, 255]);
        } else {
            text(left, line, ink);
        }
    }
}

#[test]
fn sign_model_projection() {
    assert_eq!(geometry(426., false), [166.125, 68.359375, 93.75, 46.875]);
    assert_eq!(geometry(426., true), [166.125, 95.703125, 93.75, 46.875]);
}
