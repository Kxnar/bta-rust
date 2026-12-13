//! GuidebookPageMob and the 8.0.1 MobInfoRegistry. Guidebook scores, health
//! and advertised drop ranges are independent of the actual combat loot table.
use super::super::{
    GuiContext, Ui, WHITE,
    containers::{ModifierKeys, stack_tooltip},
    options::tooltip_settings,
    stack_name,
    widgets::draw_item_icon_tinted,
};
use MobSpecies::*;
use bta_render::UiSprite;
use bta_world::{ItemStack, entities::MobSpecies};

pub(super) const MOBS: [MobSpecies; 18] = [
    Pig,
    Sheep,
    Cow,
    Chicken,
    Deer,
    Squid,
    Wolf,
    FireflyCluster,
    Butterfly,
    Zombie,
    ArmoredZombie,
    Snowman,
    Creeper,
    Skeleton,
    Spider,
    Slime,
    Ghast,
    ZombiePigman,
];

type Drop = (u16, &'static str);

fn info(species: MobSpecies) -> (&'static str, u8, u16, &'static [Drop]) {
    match species {
        Pig => ("pig", 10, 10, &[(16447, "1-2")]),
        Sheep => ("sheep", 10, 10, &[(110, "1")]),
        Cow => ("cow", 10, 10, &[(16462, "1-5")]),
        Chicken => ("chicken", 4, 10, &[(16416, "1-2")]),
        Deer => ("deer", 10, 10, &[(16550, "1-2")]),
        Squid => ("squid", 10, 10, &[(16479, "1-3")]),
        Wolf => ("wolf", 8, 500, &[]),
        FireflyCluster => ("firefly_cluster", 0, 0, &[]),
        Butterfly => ("butterfly", 0, 0, &[]),
        Zombie => ("zombie", 20, 300, &[(16504, "1-2")]),
        ArmoredZombie => (
            "armored_zombie",
            40,
            1000,
            &[(16504, "1-2"), (16503, "1-4")],
        ),
        Snowman => ("snowman", 20, 300, &[(16460, "1-2")]),
        Creeper => ("creeper", 20, 800, &[(16417, "1-2")]),
        Skeleton => ("skeleton", 20, 500, &[(16480, "1-2"), (16390, "1-2")]),
        Spider => ("spider", 20, 200, &[(16415, "1-2")]),
        Slime => ("slime", 0, 100, &[(16469, "1-2")]),
        Ghast => ("ghast", 20, 1000, &[(16417, "3-16")]),
        ZombiePigman => (
            "zombie_pigman",
            20,
            500,
            &[(16447, "1-2"), (16510, "1-2"), (16411, "1")],
        ),
        Giant | Scorpion => unreachable!("not in MobInfoRegistry"),
    }
}

pub(super) fn name_key(species: MobSpecies) -> &'static str {
    match species {
        Pig => "guidebook.section.mob.pig.name",
        Sheep => "guidebook.section.mob.sheep.name",
        Cow => "guidebook.section.mob.cow.name",
        Chicken => "guidebook.section.mob.chicken.name",
        Deer => "guidebook.section.mob.deer.name",
        Squid => "guidebook.section.mob.squid.name",
        Wolf => "guidebook.section.mob.wolf.name",
        FireflyCluster => "guidebook.section.mob.firefly_cluster.name",
        Butterfly => "guidebook.section.mob.butterfly.name",
        Zombie => "guidebook.section.mob.zombie.name",
        ArmoredZombie => "guidebook.section.mob.armored_zombie.name",
        Snowman => "guidebook.section.mob.snowman.name",
        Creeper => "guidebook.section.mob.creeper.name",
        Skeleton => "guidebook.section.mob.skeleton.name",
        Spider => "guidebook.section.mob.spider.name",
        Slime => "guidebook.section.mob.slime.name",
        Ghast => "guidebook.section.mob.ghast.name",
        ZombiePigman => "guidebook.section.mob.zombie_pigman.name",
        Giant | Scorpion => unreachable!("not in MobInfoRegistry"),
    }
}

fn discovered(ctx: &GuiContext<'_>, species: MobSpecies, index: bool) -> bool {
    // GuidebookSectionMob.Index ignores HIDE_UNDISCOVERED_ITEMS.
    if !index && !ctx.config.option_switch("hide_undiscovered_items", true) {
        return true;
    }
    let key = if species == ArmoredZombie {
        "zombie_armored"
    } else {
        info(species).0
    };
    ctx.sim.is_some_and(|sim| {
        sim.player.creative()
            || sim
                .stats()
                .get(&format!("minecraft:encounter_minecraft_{key}"))
                .copied()
                .unwrap_or(0)
                > 0
    })
}

pub(super) fn name(ctx: &GuiContext<'_>, species: MobSpecies, index: bool) -> String {
    let text = ctx.assets.lang.translate(name_key(species));
    if discovered(ctx, species, index) {
        text.to_owned()
    } else {
        "?".repeat(text.encode_utf16().count())
    }
}

// Defaults from textures/entity/*/variants.json. MobFireflyCluster cycles
// through its four colors instead. Only changed variants play a living sound.
fn cycle(species: MobSpecies, variant: &mut u8) -> Option<&'static str> {
    let (count, sound) = match species {
        Pig => (5, Some("mob.pig")),
        Cow => (4, Some("mob.cow")),
        Chicken => (4, Some("mob.chicken")),
        Deer => (3, None),
        Squid | FireflyCluster => (4, None),
        Zombie => (16, Some("mob.zombie")),
        Snowman => (5, Some("mob.zombie")),
        Skeleton => (5, Some("mob.skeleton")),
        Spider => (4, Some("mob.spider")),
        _ => return None,
    };
    *variant = variant.wrapping_add(1) % count;
    sound
}

const BLACK: [u8; 4] = [0, 0, 0, 255];
const GRAY: [u8; 4] = [80, 80, 80, 255];

pub(super) fn draw(
    ui: &mut Ui<'_>,
    ctx: &GuiContext<'_>,
    origin: [f32; 2],
    species: MobSpecies,
    variant: &mut u8,
) -> Option<&'static str> {
    let [x, y] = origin;
    let lang = &ctx.assets.lang;
    let (key, health, score, drops) = info(species);
    let known = discovered(ctx, species, false);
    ui.text_flat(x + 66., y + 8., &name(ctx, species, false), BLACK);
    if known {
        let mut h = y + 8.;
        if health > 0 {
            h += 12.;
            ui.text_flat(
                x + 66.,
                h,
                lang.translate("guidebook.section.mob.health"),
                GRAY,
            );
            h += 6.;
            // Every registered positive health value is even and at most 40.
            for i in 0..health / 2 {
                if i % 10 == 0 {
                    h += 4.;
                }
                for sprite in [UiSprite::HeartContainer, UiSprite::HeartFull] {
                    ui.sprite(sprite, x + 66. + f32::from(i % 10) * 8., h, 9., 9., WHITE);
                }
            }
        }
        if score > 0 {
            ui.text_flat(
                x + 66.,
                h + 11.,
                &lang
                    .translate("guidebook.section.mob.score")
                    .replace("%s", &score.to_string()),
                GRAY,
            );
        }
    }
    let desc = if known {
        format!("guidebook.section.mob.{key}.desc")
    } else {
        "guidebook.section.mob.undiscovered".to_owned()
    };
    let mut dy = y + 84.;
    let mut line = String::new();
    // The Java width check includes an extra space before the next word,
    // and runs before breaking on an embedded newline.
    let description = lang.translate(&desc).replace("\\n", "\n");
    for word in description.split_terminator(' ') {
        if ui.width(&format!("{line} {word}")) > 142. {
            ui.text_flat(x + 8., dy, &line, GRAY);
            dy += 10.;
            line.clear();
        }
        for (i, part) in word.split_terminator('\n').enumerate() {
            if i > 0 {
                ui.text_flat(x + 8., dy, &line, GRAY);
                dy += 10.;
                line.clear();
            }
            line.push_str(part.trim_end_matches('\r'));
            line.push(' ');
        }
    }
    ui.text_flat(x + 8., dy, &line, GRAY);
    if !known {
        return None;
    }
    let mut tooltip = None;
    if !drops.is_empty() {
        ui.text_flat(
            x + 8.,
            dy + 14.,
            lang.translate("guidebook.section.mob.drops"),
            BLACK,
        );
        for (i, &drop) in drops.iter().enumerate() {
            if let Some(text) = draw_drop(ui, ctx, x + 7. + i as f32 * 21., dy + 26., drop) {
                tooltip = Some(text);
            }
        }
    }
    let [mx, my] = ui.mouse;
    let sound = if (ui.input.pressed || ui.input.right_pressed || ui.input.middle_pressed)
        && mx > x + 9.
        && mx < x + 61.
        && my > y + 9.
        && my < y + 79.
    {
        cycle(species, variant)
    } else {
        None
    };
    ui.list
        .mob_preview(species, *variant, origin, ui.mouse, ui.s);
    if let Some(text) = tooltip {
        ui.item_tooltip(&text, 8., -8.);
    }
    sound
}

fn draw_drop(
    ui: &mut Ui<'_>,
    ctx: &GuiContext<'_>,
    x: f32,
    y: f32,
    (id, amount): Drop,
) -> Option<String> {
    let stack = ItemStack::new(id, 1);
    let known = !ctx.config.option_switch("hide_undiscovered_items", true)
        || ctx.sim.is_some_and(|sim| {
            sim.player.creative()
                || sim
                    .registry
                    .items
                    .iter()
                    .find(|i| i.id == id)
                    .is_some_and(|i| {
                        sim.stats()
                            .get(&format!("{}_stat_picked_up", i.namespace_id))
                            .copied()
                            .unwrap_or(0)
                            > 0
                    })
        });
    ui.sheet("guide_slot", [0., 0., 18., 18.], x, y);
    draw_item_icon_tinted(
        ui,
        ctx,
        stack,
        [x + 1., y + 1., 16.],
        (!known).then_some(BLACK),
    );
    let hover = ui.hovered([x - 1., y - 1., 18., 18.]);
    if hover {
        ui.fill([x + 1., y + 1., 16., 16.], [255, 255, 255, 128]);
    }
    if known {
        ui.text(x + 18. - ui.width(amount).ceil(), y + 10., amount, WHITE);
    }
    if hover {
        let settings = tooltip_settings(ctx.config, &ctx.assets.lang);
        let keys = ModifierKeys {
            description: ui.input.description,
            shift: ui.input.shift,
            ctrl: ui.input.ctrl,
        };
        let text = if known {
            stack_tooltip(
                ctx.assets,
                stack,
                &stack.item_data(),
                &settings,
                false,
                keys,
            )
        } else {
            let mut mask: String = stack_name(ctx.assets, stack)
                .chars()
                .map(|c| if c.is_alphanumeric() { '?' } else { c })
                .collect();
            if settings.descriptions == 2 || keys.description {
                mask.push('\n');
                mask.push_str(ctx.assets.lang.translate("item.unknown.desc"));
            }
            mask
        };
        Some(text)
    } else {
        None
    }
}
