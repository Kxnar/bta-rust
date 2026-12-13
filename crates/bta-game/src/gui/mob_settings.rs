//! ScreenWorldSettings.PAGE_MOB_SPAWNING, in EntityDispatcher registration order.
use super::{
    BUTTON_HOVER, BUTTON_TEXT, GuiContext, Ui, WHITE, centered_left,
    options::layout::OptionsLayout, sheets, world_settings::Settings,
};

// 8.0.1 entries assignable to Mob with a non-null nameKey.
const MOBS: [&str; 18] = [
    "zombie",
    "zombie_armored",
    "zombie_pigman",
    "creeper",
    "skeleton",
    "spider",
    "slime",
    "ghast",
    "snowman",
    "pig",
    "sheep",
    "cow",
    "chicken",
    "squid",
    "wolf",
    "firefly_cluster",
    "butterfly",
    "deer",
];
const TOP: f32 = 24.;
const ROW: f32 = 24.;

pub(super) fn draw(
    ui: &mut Ui<'_>,
    ctx: &GuiContext<'_>,
    settings: &mut Settings,
    layout: &OptionsLayout,
    bottom: f32,
) {
    let total = ROW * (MOBS.len() + 2) as f32;
    let view = bottom - TOP;
    let max_scroll = (total - view).max(0.);
    let [mx, my] = ui.mouse;
    if mx > layout.row_x && mx < layout.scrollbar_x + 6. {
        settings.scroll -= ui.input.scroll / if ui.input.ctrl { 0.01 } else { 0.05 };
    }
    settings.scroll = settings.scroll.clamp(0., max_scroll);
    let mut y = TOP + 4. - settings.scroll.floor();
    let clip = [TOP, bottom];
    let lang = &ctx.assets.lang;
    for (key, enabled) in [
        (
            "gui.world_settings.page.mob_spawning.hostile",
            &mut settings.allow_hostile,
        ),
        (
            "gui.world_settings.page.mob_spawning.passive",
            &mut settings.allow_passive,
        ),
    ] {
        if toggle(ui, ctx, layout, clip, y, lang.translate(key), *enabled) {
            *enabled = !*enabled;
        }
        y += ROW;
    }
    for mob in MOBS {
        if y + 20. > TOP && y < bottom {
            let id = format!("minecraft:{mob}");
            let name = if mob == "zombie_armored" {
                "armored_zombie"
            } else {
                mob
            };
            let key = format!("guidebook.section.mob.{name}.name");
            let enabled = settings.mob_overrides.get(&id).copied().unwrap_or(true);
            if toggle(ui, ctx, layout, clip, y, lang.translate(&key), enabled) {
                // SpawnerConfig retains explicit true values, including resets.
                settings.mob_overrides.insert(id, !enabled);
            }
        }
        y += ROW;
    }
    if max_scroll <= 0. {
        settings.scroll_drag = None;
        return;
    }
    let x = layout.scrollbar_x;
    let fraction = view / total;
    let height = (fraction * view).floor().max(32.);
    let top = (TOP + (view - height) * (settings.scroll / max_scroll)).floor();
    let track = [x, TOP, 6., view];
    ui.fill(track, [0, 0, 0, 255]);
    ui.fill([x, top, 6., height], [128, 128, 128, 255]);
    ui.fill([x + 1., top, 5., height - 1.], [192, 192, 192, 255]);
    if ui.input.pressed && !ui.consumed && ui.hovered(track) {
        settings.scroll_drag = Some((my, settings.scroll));
        ui.consumed = true;
    }
    if !ui.input.down {
        settings.scroll_drag = None;
    } else if let Some((start, scroll)) = settings.scroll_drag {
        settings.scroll = (scroll + (my - start) / fraction).clamp(0., max_scroll);
    }
}

// ButtonComponent uses inclusive mouse bounds and accepts any mouse button.
// Its 100px SwitchElement has page-specific translated on/off labels.
fn toggle(
    ui: &mut Ui<'_>,
    ctx: &GuiContext<'_>,
    layout: &OptionsLayout,
    clip: [f32; 2],
    y: f32,
    label: &str,
    enabled: bool,
) -> bool {
    if y + 20. <= clip[0] || y >= clip[1] {
        return false;
    }
    let [mx, my] = ui.mouse;
    let x = layout.control_x;
    let over = (clip[0]..=clip[1]).contains(&my) && (y..=y + 20.).contains(&my);
    let label_hover = over && (layout.row_x..=x + 100.).contains(&mx);
    let text_clip = clip.map(|edge| edge * ui.s);
    ui.list.text_shadow_clipped(
        [layout.row_x * ui.s, (y + 6.) * ui.s],
        label,
        ui.s,
        if label_hover { BUTTON_HOVER } else { WHITE },
        text_clip,
    );
    let start = layout.row_x + ui.width(label) + 8.;
    let end = if enabled { x } else { layout.reset_x } - 8.;
    if end > start {
        ui.fill_clipped([start, y + 10., end - start, 1.], [127, 127, 127, 95], clip);
    }
    if !enabled {
        let hover = over && ui.hovered([layout.reset_x, y, 20., 20.]);
        let sprite = if hover {
            "gui/sprites/misc/icon_reset_highlighted.png"
        } else {
            "gui/sprites/misc/icon_reset.png"
        };
        if let Some(icon) = sheets::pixel_sprite(ctx.assets, sprite) {
            for &(rx, ry, len, color) in &icon.runs {
                ui.fill_clipped(
                    [
                        layout.reset_x + f32::from(rx),
                        y + f32::from(ry),
                        f32::from(len),
                        1.,
                    ],
                    color,
                    clip,
                );
            }
        }
    }
    let rect = [x, y, 100., 20.];
    let hover = over && ui.hovered(rect);
    let handle = x + if enabled { 34. } else { 0. };
    ui.sheet_split("switch_bg", 200., rect, clip);
    ui.sheet_split(
        if hover { "switch_hl" } else { "switch" },
        200.,
        [handle, y, 66., 20.],
        clip,
    );
    let state = ctx.assets.lang.translate(if enabled {
        "gui.world_settings.page.mob_spawning.button.on"
    } else {
        "gui.world_settings.page.mob_spawning.button.off"
    });
    let left = centered_left(handle + 33., ui.width(state));
    ui.list.text_shadow_clipped(
        [left * ui.s, (y + 6.) * ui.s],
        state,
        ui.s,
        if hover { BUTTON_HOVER } else { BUTTON_TEXT },
        text_clip,
    );
    let pressed = ui.input.pressed || ui.input.right_pressed || ui.input.middle_pressed;
    if pressed
        && !ui.consumed
        && over
        && mx >= if enabled { x } else { layout.reset_x }
        && mx <= x + 100.
    {
        ui.consumed = true;
        ui.clicks += 1;
        return true;
    }
    false
}
