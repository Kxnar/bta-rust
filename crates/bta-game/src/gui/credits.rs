//! ScreenCredits, including its clickable contributor cards.
use super::{Action, GuiContext, GuiState, Rgba, Ui, WHITE, YELLOW, centered_left};
use bta_render::{UiSprite, UiTexture};

const TOP: f32 = 24.;
const LINE: f32 = 9.; // FontFile.fontHeight() + 1
const LOGO_Y: f32 = 130.;
const FIRST_ROW: f32 = LOGO_Y + 70.;
const TEXT: Rgba = [127, 127, 127, 255];

#[derive(Clone, Debug)]
enum Row {
    Category(String),
    Thanks(String),
    Credit(String, String),
}

#[derive(Clone, Debug, Default)]
pub(super) struct CreditsState {
    rows: Vec<Row>,
    scroll: f32,
    drag: Option<(f32, f32)>,
    overlay: Option<usize>,
    hue: u16,
}

impl CreditsState {
    fn scroll_by_wheel(&mut self, wheel: f32, ctrl: bool, limit: f32) {
        // PixelDelta can deliver less than one line per frame.
        let delta = if ctrl { wheel * -0.01 } else { wheel / -0.05 };
        self.scroll = (self.scroll + delta).clamp(0., limit);
    }
}

fn parse(source: &str) -> Vec<Row> {
    let mut lines = source.lines().map(str::trim).peekable();
    let mut rows = Vec::new();
    while let Some(line) = lines.next() {
        rows.push(if let Some(name) = line.strip_prefix('*') {
            Row::Category(name.into())
        } else if let Some(name) = line.strip_prefix('!') {
            Row::Thanks(name.into())
        } else {
            let mut details = String::new();
            while let Some(item) = lines.next_if(|s| s.starts_with("--")) {
                if details.is_empty() {
                    details.push_str("Contributions: \n");
                }
                details.push_str(" • ");
                details.push_str(item[2..].trim());
                details.push('\n');
            }
            Row::Credit(line.into(), details)
        });
    }
    rows
}

// Color.HSBtoRGB(hue / 360, 1, 1). Every Thanks row advances once per render.
fn rainbow(hue: u16) -> Rgba {
    let h = hue as f32 / 360. * 6.;
    let f = h.fract();
    let up = (f * 255.).round() as u8;
    let down = ((1. - f) * 255.).round() as u8;
    let [r, g, b] = match h as u8 {
        0 => [255, up, 0],
        1 => [down, 255, 0],
        2 => [0, 255, up],
        3 => [0, down, 255],
        4 => [up, 0, 255],
        _ => [255, 0, down],
    };
    [r, g, b, 255]
}

fn heading(ui: &mut Ui<'_>, name: &str, y: f32, color: Rgba) {
    let center = ((ui.lw - name.encode_utf16().count() as f32) / 2.).trunc();
    ui.text_flat(
        centered_left(center, ui.width(name).ceil()),
        y,
        &format!("§l{name}"),
        color,
    );
}

fn background(ui: &mut Ui<'_>, rect: [f32; 4], start: f32, end: f32, shade: u8) {
    ui.list.textured_rect(
        ui.px(rect),
        UiTexture::Background,
        [0., start / 32., rect[2] / 32., end / 32.],
        [shade, shade, shade, 255],
    );
}

/// Returns false when a click falls outside the open card.
fn card(ui: &mut Ui<'_>, name: &str, details: &str, click: bool) -> bool {
    let names = super::wrap(ui, name, 180.);
    let top = names.len() as f32 * LINE + 4.;
    let body = if details.is_empty() {
        0.
    } else {
        super::wrap(ui, details, 200.).len() as f32 * LINE + 4.
    };
    let height = top + body;
    let x = ((ui.lw - 200.) / 2.).trunc();
    let y = ((ui.lh - height) / 2.).trunc();
    let [mx, my] = ui.mouse.map(f32::trunc);
    if click && (!(x..=x + 200.).contains(&mx) || !(y..=y + height).contains(&my)) {
        return false;
    }
    ui.fill([0., 0., ui.lw, ui.lh], [16, 16, 16, 192]);
    ui.fill([x - 1., y - 1., 202., height + 2.], [160, 160, 160, 255]);
    background(ui, [x, y, 200., height], 0., height, 64);
    if body > 0. {
        background(ui, [x, y + top, 200., body], 0., -body, 32);
    }
    for (i, line) in names.iter().enumerate() {
        let left = x + ((180. - ui.width(line).ceil()) / 2.).trunc();
        ui.text_flat(left, y + 2. + i as f32 * LINE, &format!("§l{line}"), WHITE);
    }
    for (i, line) in super::wrap(ui, details, 198.).iter().enumerate() {
        ui.text_flat(x + 1., y + top + 2. + i as f32 * LINE, line, TEXT);
    }
    true
}

impl GuiState {
    pub(crate) fn dismiss_credits_overlay(&mut self) -> bool {
        self.credits.overlay.take().is_some()
    }

    pub(super) fn credits_screen(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        _out: &mut Vec<Action>,
    ) {
        let state = &mut self.credits;
        if state.rows.is_empty() {
            let source = std::fs::read_to_string(ctx.assets.cache_dir.join("credits.txt"))
                .ok()
                // Older prepared caches predate extraction of this root resource.
                .or_else(|| {
                    let jar = bta_assets::packs::PackSource::Zip(
                        ctx.assets.manifest.jar_path.clone().into(),
                    );
                    String::from_utf8(jar.read("credits.txt").ok()??).ok()
                })
                .unwrap_or_else(|| "An error occurred while loading the credits.".into());
            state.rows = parse(&source);
        }
        if ui.input.backspace {
            state.overlay = None;
        }
        let [mx, my] = ui.mouse.map(f32::trunc);
        let cx = (ui.lw / 2.).floor();
        let bottom = ui.lh - 28.;
        let region = bottom - TOP;
        // Include the gaps so the final thanks scrolls clear of the footer.
        let total = FIRST_ROW - TOP + (LINE + 1.) * state.rows.len() as f32 + 6.;
        let limit = (total - region).max(0.);
        let click = ui.input.pressed && !ui.consumed;
        let open = state.overlay.is_some();
        // mouseClicked runs before wheel scrolling and tests even the rows
        // behind the fixed strips. Scissor applies only to rendering.
        if click && !open {
            let first = FIRST_ROW - state.scroll.trunc();
            if my >= first {
                let index = ((my - first) / (LINE + 1.)) as usize;
                if let Some(Row::Credit(name, _)) = state.rows.get(index) {
                    let width = ui.width(name).ceil();
                    if mx >= ((ui.lw - width) / 2.).trunc() && mx <= ((ui.lw + width) / 2.).trunc()
                    {
                        state.overlay = Some(index);
                        ui.clicks += 1;
                    }
                }
            }
        }
        state.scroll_by_wheel(ui.input.scroll, ui.input.ctrl, limit);
        ui.opaque_base();
        let offset = state.scroll.trunc();
        background(
            ui,
            [0., TOP, ui.lw, region],
            TOP + offset,
            bottom + offset,
            32,
        );
        let ratio = region / total;
        if limit > 0. {
            let x = ui.lw - 6.;
            let height = (ratio * region).trunc().max(32.);
            let y = (TOP + (region - height) * (state.scroll / limit)) as i32 as f32;
            ui.fill([x, TOP, 6., region], [0, 0, 0, 255]);
            ui.fill([x, y, 6., height], [128, 128, 128, 255]);
            ui.fill([x + 1., y, 5., height - 1.], [192, 192, 192, 255]);
            if ui.input.pressed || ui.input.right_pressed || ui.input.middle_pressed {
                state.drag = ((x..=ui.lw).contains(&mx) && (TOP..bottom).contains(&my))
                    .then_some((my, state.scroll));
            }
            if !(ui.input.down || ui.input.right_down || ui.input.middle_down) {
                state.drag = None;
            }
            if let Some((start, old)) = state.drag {
                state.scroll = (old + (my - start) * ratio.recip()).clamp(0., limit);
            }
        }
        let logo_y = LOGO_Y - state.scroll.trunc();
        super::port_logo::draw(ui, cx, logo_y - 100.);
        heading(ui, "Lead Contributor", logo_y - 30., WHITE);
        ui.text_flat(
            centered_left(cx, ui.width("Kxnar").ceil()),
            logo_y - 20.,
            "Kxnar",
            TEXT,
        );
        ui.sprite(UiSprite::McLogo, cx - 137., logo_y, 274., 50., WHITE);
        let mut y = FIRST_ROW - state.scroll.trunc();
        for row in &state.rows {
            if y + LINE >= TOP && y < bottom {
                match row {
                    Row::Category(name) | Row::Thanks(name) => {
                        let color = if matches!(row, Row::Thanks(_)) {
                            rainbow(state.hue)
                        } else {
                            WHITE
                        };
                        heading(ui, name, y, color);
                    }
                    Row::Credit(name, _) => {
                        let width = ui.width(name).ceil();
                        let hover = mx >= ((ui.lw - width) / 2.).trunc()
                            && mx <= ((ui.lw + width) / 2.).trunc()
                            && (y..=y + LINE).contains(&my);
                        ui.text_flat(
                            centered_left(cx, width),
                            y,
                            name,
                            if hover { YELLOW } else { TEXT },
                        );
                    }
                }
            }
            y += LINE + 1.;
        }
        state.hue = (state.hue + 1) % 360;
        if let Some(Row::Credit(name, details)) = state.overlay.and_then(|i| state.rows.get(i))
            && !card(ui, name, details, click && open)
        {
            state.overlay = None;
        }
        // Opaque fixed strips clip partial rows and the logo at the scissor edges.
        background(ui, [0., 0., ui.lw, TOP], 0., TOP, 64);
        background(ui, [0., bottom, ui.lw, 28.], bottom, ui.lh, 64);
        let title = ctx.assets.lang.translate("gui.credits.label.title");
        ui.text_flat(centered_left(cx, ui.width(title).ceil()), 5., title, WHITE);
        let done = ctx.assets.lang.translate("gui.credits.button.done");
        if ui.button([cx - 100., ui.lh - 24., 200., 20.], done, true) {
            self.pop();
        }
    }
}

#[test]
fn credits_rows_and_scrolling() {
    let mut state = CreditsState::default();
    for (wheel, expected) in [(-0.25, 5.), (-1., 25.), (-1., 30.), (2., 0.)] {
        state.scroll_by_wheel(wheel, false, 30.);
        assert_eq!(state.scroll, expected);
    }

    let rows = parse(
        "*Special Thanks\ncloud54\n--Gloomstone textures\n--Timer texture\n\n!Thank you for playing",
    );
    assert_eq!(rows.len(), 4);
    assert!(
        matches!(&rows[1], Row::Credit(name, details) if name == "cloud54" && details == "Contributions: \n • Gloomstone textures\n • Timer texture\n")
    );
    assert!(
        matches!(&rows[2], Row::Credit(name, details) if name.is_empty() && details.is_empty())
    );
    assert_eq!(rainbow(0), [255, 0, 0, 255]);
    assert_eq!(rainbow(120), [0, 255, 0, 255]);
}
