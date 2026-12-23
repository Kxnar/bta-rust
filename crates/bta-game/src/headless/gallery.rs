//! Offscreen gallery of every GUI screen, used by the GUI parity test.

use super::*;
use crate::{
    app::Camera,
    gui::{
        Screen, SignEdit,
        machines::{self, Machine, MachineKind},
        menu::MenuKind,
    },
    present::tile_entities,
    scenario::TempDir,
};
use bta_render::RendererConfig;
use bta_world::{BlockPos, ItemStack, World, inventory::block_item};

fn find_item(reg: &bta_core::registry::RegistryBundle, needle: &str) -> Option<u16> {
    reg.items
        .iter()
        .find(|i| i.namespace_id.contains(needle))
        .map(|i| i.id)
}

struct Shot {
    name: &'static str,
    stack: Vec<Screen>,
    menu: MenuKind,
    prep: fn(&mut GuiState),
    with_sim: bool,
    f3: bool,
    /// Cursor in logical GUI pixels.
    mouse: [f32; 2],
    setup: fn(&mut Sim),
}

pub(crate) fn render(
    assets: Arc<PreparedAssets>,
    dir: &Path,
    width: u32,
    height: u32,
) -> Result<Vec<(&'static str, PathBuf, usize)>> {
    std::fs::create_dir_all(dir)?;
    let rd = 6;
    let config = RendererConfig {
        width,
        height,
        view_distance: rd as f32 * 16.0,
        ..Default::default()
    };
    let mut r = BtaRenderer::new_headless(assets.clone(), config)?;
    let mut info = app::system_info(&r, true);
    info.cache = Some("/cache/bta-rust/v8.0.1".into());
    let temp = TempDir::new("gui-gallery")?;
    let world = World::create_new(
        temp.path().join("world"),
        "Gallery",
        12345,
        bta_world::WorldType::OverworldDefault,
    )?;
    let mut sim = Sim::with_registry(world, Arc::new(assets.registry.clone()))?;
    app::apply_camera(
        &mut sim,
        Camera {
            pos: [0.5, 100.0, 0.5],
            yaw: 45.0,
            pitch: 20.0,
        },
    );
    let c = streaming::player_chunk(&sim);
    sim.world
        .ensure_chunks(streaming::spiral(rd).iter().map(|&(dx, dz)| ChunkPos {
            x: c.x + dx,
            z: c.z + dz,
        }))?;
    let reg = sim.registry.clone();
    let mut put = |slot: usize, id: Option<u16>, n: u16| {
        if let Some(id) = id {
            sim.inventory.slots[slot] = Some(ItemStack::new(id, n));
        }
    };
    let block = |ns: &str| {
        reg.blocks
            .iter()
            .find(|b| b.namespace_id == format!("minecraft:block/{ns}"))
            .map(|b| block_item(&reg, b.id))
    };
    put(0, block("grass"), 64);
    put(1, block("torch_coal"), 32);
    put(2, find_item(&reg, "pickaxe_iron"), 1);
    put(3, block("stone"), 48);
    put(4, find_item(&reg, "food_apple"), 5);
    put(5, block("planks_oak"), 16);
    put(6, find_item(&reg, "sword_iron"), 1);
    put(9, block("dirt"), 12);
    put(12, find_item(&reg, "item/stick"), 7);
    put(13, block("log_oak"), 20);
    put(20, block("leaves_oak"), 64);
    put(30, block("sand"), 33);
    put(31, block("cobble_stone"), 64);
    put(32, block("glass"), 9);
    sim.player.set_creative(true);

    fn none(_: &mut Sim) {}
    fn survival(sim: &mut Sim) {
        sim.player.set_creative(false);
        sim.player.flying = false;
        sim.player.health = 13;
        sim.player.armor_points = 7;
        sim.player.air_supply = 152;
        sim.inventory.selected = 1;
    }
    fn creative_arm(sim: &mut Sim) {
        sim.player.set_creative(true);
        sim.inventory.selected = 8;
    }
    fn grass_in_hand(sim: &mut Sim) {
        survival(sim);
        sim.player.air_supply = 300;
        sim.inventory.selected = 0;
    }
    fn dead(sim: &mut Sim) {
        survival(sim);
        sim.player.health = 0;
        sim.player.dead = true;
    }
    let (lw, lh) = (
        (width as f32 / crate::gui::scaled_resolution(width as f32, height as f32, 0) as f32)
            .ceil(),
        (height as f32 / crate::gui::scaled_resolution(width as f32, height as f32, 0) as f32)
            .ceil(),
    );
    let cx = (lw / 2.0).floor();
    let gx = ((lw - 176.0) / 2.0).floor();
    let gy = ((lh - 166.0) / 2.0).floor();
    let q = (lh / 4.0).floor();
    fn no_prep(_: &mut GuiState) {}
    fn chat_prep(g: &mut GuiState) {
        g.chat_line("<Player> hello from BTA-Rust");
        g.chat_line("§eAvailable commands:");
        g.chat.input = "/time set no".into();
    }
    fn cover_prep(g: &mut GuiState) {
        g.guide.spread = 0;
    }
    fn pages_prep(g: &mut GuiState) {
        g.guide.spread = 3;
    }
    fn sign_prep(g: &mut GuiState) {
        g.sign = Some(SignEdit {
            pos: BlockPos { x: 0, y: 64, z: 0 },
            lines: [
                "Welcome to".into(),
                "Better than".into(),
                "Adventure!".into(),
                String::new(),
            ],
            line: 2,
            picture: 0,
            ink: 15,
            glowing: false,
            paint: None,
            wall: false,
            keyboard: true,
        });
    }
    let shot = |name, stack, mouse, with_sim, setup| Shot {
        name,
        stack,
        menu: MenuKind::Player,
        prep: no_prep,
        with_sim,
        f3: false,
        mouse,
        setup,
    };
    let shots = vec![
        shot(
            "credits",
            vec![Screen::Title, Screen::Credits],
            [cx, q],
            false,
            none,
        ),
        shot("title", vec![Screen::Title], [cx, q + 58.0], false, none),
        shot(
            "worlds",
            vec![Screen::Title, Screen::Worlds],
            [cx + 60.0, lh - 42.0],
            false,
            none,
        ),
        shot(
            "create",
            vec![Screen::Title, Screen::Worlds, Screen::Create],
            [cx, 136.0],
            false,
            none,
        ),
        shot(
            "asset_packs",
            vec![Screen::Title, Screen::AssetPacks],
            [cx, lh - 18.0],
            false,
            none,
        ),
        shot(
            "options",
            vec![Screen::Pause, Screen::Options],
            [cx - 80.0, q + 30.0],
            true,
            creative_arm,
        ),
        shot(
            "pause",
            vec![Screen::Pause],
            [cx, q + 18.0],
            true,
            creative_arm,
        ),
        shot(
            "inventory",
            vec![Screen::Inventory],
            [gx + 16.0, gy + 150.0],
            true,
            survival,
        ),
        Shot {
            menu: MenuKind::Workbench(ORIGIN),
            ..shot(
                "crafting",
                vec![Screen::Inventory],
                [gx + 38.0, gy + 25.0],
                true,
                survival,
            )
        },
        Shot {
            menu: MenuKind::Creative,
            ..shot(
                "creative",
                vec![Screen::Inventory],
                [gx + 34.0, gy + 16.0],
                true,
                creative_arm,
            )
        },
        Shot {
            menu: MenuKind::Chest(ORIGIN, Some(ORIGIN)),
            ..shot(
                "chest",
                vec![Screen::Inventory],
                [gx + 20.0, gy + 20.0],
                true,
                survival,
            )
        },
        Shot {
            menu: MenuKind::Furnace(ORIGIN),
            ..shot(
                "furnace",
                vec![Screen::Inventory],
                [gx + 60.0, gy + 20.0],
                true,
                survival,
            )
        },
        Shot {
            menu: MenuKind::Machine(machine_pos(0), MachineKind::BlastFurnace),
            ..shot(
                "blast_furnace",
                vec![Screen::Inventory],
                [gx, gy],
                true,
                survival,
            )
        },
        Shot {
            menu: MenuKind::Machine(machine_pos(1), MachineKind::Trommel),
            ..shot("trommel", vec![Screen::Inventory], [gx, gy], true, survival)
        },
        Shot {
            menu: MenuKind::Machine(machine_pos(2), MachineKind::Dispenser),
            ..shot(
                "dispenser",
                vec![Screen::Inventory],
                [gx, gy],
                true,
                survival,
            )
        },
        Shot {
            prep: |g| g.guide.spread = 1,
            ..shot(
                "guidebook_index",
                vec![Screen::Guidebook],
                [0., 0.],
                true,
                survival,
            )
        },
        Shot {
            prep: |g| g.guide.spread = 2,
            ..shot(
                "guidebook_search",
                vec![Screen::Guidebook],
                [0., 0.],
                true,
                survival,
            )
        },
        Shot {
            prep: |g| g.guide.spread = 46,
            ..shot(
                "guidebook_mobs",
                vec![Screen::Guidebook],
                [0., 0.],
                true,
                creative_arm,
            )
        },
        Shot {
            prep: pages_prep,
            ..shot(
                "guidebook",
                vec![Screen::Guidebook],
                [cx - 120.0, 50.0],
                true,
                survival,
            )
        },
        shot(
            "achievements",
            vec![Screen::Achievements],
            [cx, q],
            true,
            survival,
        ),
        Shot {
            prep: |g| g.chat.picker = true,
            ..shot("chat_emotes", vec![Screen::Chat], [0., 0.], true, survival)
        },
        Shot {
            prep: chat_prep,
            ..shot("chat", vec![Screen::Chat], [0.0, 0.0], true, survival)
        },
        Shot {
            prep: |gui| gui.open_label(0, 0),
            ..shot("label", vec![], [0., 0.], true, survival)
        },
        shot(
            "wand",
            vec![Screen::WandMobPicker],
            [0., 0.],
            true,
            creative_arm,
        ),
        Shot {
            prep: |gui| gui.doom.enabled = true,
            ..shot("doom", vec![], [0., 0.], true, survival)
        },
        Shot {
            prep: |gui| {
                sign_prep(gui);
                let edit = gui.sign.as_mut().unwrap();
                edit.wall = true;
                edit.picture = 1;
            },
            ..shot(
                "sign_wall",
                vec![Screen::SignEdit],
                [0., 0.],
                true,
                survival,
            )
        },
        Shot {
            prep: sign_prep,
            ..shot("sign", vec![Screen::SignEdit], [0.0, 0.0], true, survival)
        },
        shot(
            "controls",
            vec![Screen::Pause, Screen::Options, Screen::Controls],
            [cx - 120.0, 40.0],
            true,
            creative_arm,
        ),
        shot("death", vec![Screen::Death], [cx, q + 82.0], true, dead),
        shot(
            "stats",
            vec![Screen::Pause, Screen::Stats],
            [cx, 60.0],
            true,
            survival,
        ),
        shot(
            "photo_mode",
            vec![Screen::PhotoMode],
            [cx, lh - 10.0],
            true,
            none,
        ),
        Shot {
            prep: |g| g.gallery_settings_page(1),
            ..shot(
                "game_rules",
                vec![Screen::WorldSettings],
                [cx, 60.],
                false,
                none,
            )
        },
        Shot {
            prep: |g| g.gallery_settings_page(2),
            ..shot(
                "mob_settings",
                vec![Screen::WorldSettings],
                [cx, 60.],
                false,
                none,
            )
        },
        shot(
            "world_settings",
            vec![
                Screen::Title,
                Screen::Worlds,
                Screen::Create,
                Screen::WorldSettings,
            ],
            [cx, 60.0],
            false,
            none,
        ),
        shot(
            "sleep",
            vec![Screen::Sleep],
            [cx, lh - 30.0],
            true,
            survival,
        ),
        Shot {
            prep: cover_prep,
            ..shot(
                "guidebook_cover",
                vec![Screen::Guidebook],
                [cx - 100.0, 60.0],
                true,
                survival,
            )
        },
        Shot {
            menu: MenuKind::Tile(machine_pos(3), crate::gui::menu::TileUi::Activator),
            ..shot(
                "activator",
                vec![Screen::Inventory],
                [gx, gy],
                true,
                survival,
            )
        },
        Shot {
            menu: MenuKind::Tile(machine_pos(4), crate::gui::menu::TileUi::Flag),
            ..shot(
                "flag_editor",
                vec![Screen::Inventory],
                [gx + 60.0, gy + 30.0],
                true,
                survival,
            )
        },
        shot("hud_survival", vec![], [0.0, 0.0], true, survival),
        shot("hud_creative_arm", vec![], [0.0, 0.0], true, creative_arm),
        shot("hud_grass_hand", vec![], [0.0, 0.0], true, grass_in_hand),
        Shot {
            f3: true,
            ..shot("hud_f3", vec![], [0.0, 0.0], true, grass_in_hand)
        },
    ];
    r.set_season(sim.seasons);
    r.flush_all_meshes(&mut sim.world, sim.player.eye())?;
    let reg = sim.registry.clone();
    let item = |ns: &str| find_item(&reg, ns);
    let mut blast = Machine::new(MachineKind::BlastFurnace);
    blast.slots[0] = item("item/ingot_iron").map(|id| ItemStack::new(id, 12));
    blast.slots[2] = item("item/nethercoal").map(|id| ItemStack::new(id, 5));
    blast.slots[3] = item("item/ingot_steel").map(|id| ItemStack::new(id, 3));
    (blast.burn_ticks, blast.max_burn_ticks, blast.cook_ticks) = (900, 1600, 60);
    sim.world
        .set_block(machine_pos(0), machines::BLAST_FURNACE_IDLE, 0);
    sim.world
        .set_container(machine_pos(0), blast.to_container());
    let mut trommel = Machine::new(MachineKind::Trommel);
    trommel.slots[0] = block("gravel").map(|id| ItemStack::new(id, 32));
    trommel.slots[4] = item("item/coal").map(|id| ItemStack::new(id, 8));
    (trommel.burn_ticks, trommel.max_burn_ticks) = (700, 1600);
    sim.world
        .set_block(machine_pos(1), machines::TROMMEL_IDLE, 0);
    sim.world
        .set_container(machine_pos(1), trommel.to_container());
    let mut disp = Machine::new(MachineKind::Dispenser);
    disp.slots[4] = item("ammo_arrow").map(|id| ItemStack::new(id, 64));
    sim.world.set_block(machine_pos(2), machines::DISPENSER, 0);
    sim.world.set_container(machine_pos(2), disp.to_container());
    sim.world.set_block(machine_pos(3), 561, 0);
    let mut act = [None; 9];
    act[2] = item("ammo_arrow").map(|id| ItemStack::new(id, 16));
    sim.world.set_container(
        machine_pos(3),
        bta_world::containers::Container::Activator {
            slots: act,
            stack_selector: 2,
            locked_slots: 0,
        },
    );
    sim.world.set_block(machine_pos(4), tile_entities::FLAG, 0);
    let dye = item("item/dye");
    let pixels = std::array::from_fn(|i| ((i % 24) / 8 + 1) as u8 * u8::from((i / 24) % 4 != 0));
    sim.world.set_container(
        machine_pos(4),
        bta_world::containers::Container::Flag {
            pixels,
            colors: [1i16, 11, 4].map(|m| dye.map(|id| ItemStack::with_meta(id, 1, m))),
            flipped: true,
        },
    );
    let fx = crate::present::effects::ClientEffects::new(&sim);
    let mut out = vec![];
    for s in shots {
        sim.player.set_creative(true);
        sim.player.flying = true;
        sim.player.health = 20;
        sim.player.armor_points = 0;
        sim.player.air_supply = 300;
        sim.player.dead = false;
        sim.inventory.selected = 0;
        // A ticking game raises the hand to full equip; this sim never ticks.
        sim.player.equip_progress = 1.0;
        sim.player.prev_equip_progress = 1.0;
        (s.setup)(&mut sim);
        let scale = crate::gui::scaled_resolution(width as f32, height as f32, 0) as f32;
        let mut gui = GuiState::default();
        gui.stack = s.stack.clone();
        gui.menu.kind = s.menu;
        gui.menu.craft[4] = block("log_oak").map(|id| ItemStack::new(id, 1));
        (s.prep)(&mut gui);
        gui.hud.show_f3 = s.f3;
        gui.refresh_worlds(sample_worlds(), vec![]);
        gui.worlds.selected = Some(0);
        let mut cfg = GameConfig::default();
        let icon_world = s.with_sim.then_some(&sim.world);
        let icon = |id, meta| r.item_stack_icon_in_world(id, meta, icon_world);
        let measure = |t: &str| r.measure_text(t, 1.0);
        let input = UiInput {
            mouse: [s.mouse[0] * scale + 1.0, s.mouse[1] * scale + 1.0],
            ..Default::default()
        };
        let debug = debug_info(None, Default::default(), &[16.6, 16.8, 17.0], &sim, &fx);
        let mut list = UiDrawList::new();
        let mut ctx = GuiContext {
            config: &mut cfg,
            sim: s.with_sim.then_some(&sim),
            third_person: fx.camera.is_third_person(),
            assets: &assets,
            subtitles: &[],
            controllers: &[],
            icon: &icon,
            measure: &measure,
            info: &info,
            debug: Some(&debug),
            preparing: false,
        };
        gui.draw(&mut list, width as f32, height as f32, &input, &mut ctx);
        let sample = app::SampledEffects::sample(&fx, &sim, 0.0, Default::default());
        if let Some(i) = gui.backdrop {
            r.set_title_backdrop(i)?;
        }
        let view = app::sample_view(
            &sim,
            app::View::of_player(&sim),
            70.0,
            0.0,
            |id| r.item_icon_layer(id),
            gui.shows_hand(),
        );
        let mut frame = sample.world_frame(view, &sim, rd, gui.shows_hand());
        crate::app::apply_visibility_settings(&mut frame, &cfg, Some(&sim));
        crate::app::apply_post_settings(&mut frame, &cfg, &sim);
        r.render_frame(&frame, &list)?;
        let path = dir.join(format!("{}.png", s.name));
        r.capture_screenshot_png(&path)?;
        let (_, _, px) = r.capture_offscreen_rgba()?;
        let distinct: std::collections::HashSet<[u8; 4]> =
            px.as_chunks::<4>().0.iter().copied().collect();
        out.push((s.name, path, distinct.len()));
    }
    Ok(out)
}

const ORIGIN: BlockPos = BlockPos { x: 0, y: 0, z: 0 };

/// Machine tile entities live in the (loaded) spawn chunk, under the floor.
fn machine_pos(i: i32) -> BlockPos {
    BlockPos {
        x: 2 + i,
        y: 1,
        z: 2,
    }
}

fn sample_worlds() -> Vec<crate::config::WorldSummary> {
    (0..3)
        .map(|i| crate::config::WorldSummary {
            dir_name: format!("World{}", i + 1),
            path: PathBuf::from(format!("/saves/World{}", i + 1)),
            name: ["My Survival World", "Creative Build", "Seasons Test"][i].into(),
            seed: [12345, -42, 8008135][i],
            last_played: 0,
            world_type: "minecraft:overworld.default".into(),
            corrupted: false,
        })
        .collect()
}
