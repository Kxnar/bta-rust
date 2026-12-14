//! Live prepare against the local BTA 8.0.1 install. Skipped (passes) if no BTA JAR or
//! JDK is present. All cache writes go to the temp dir or `$XDG_CACHE_HOME/bta-rust/`.

use std::time::Instant;

use bta_assets::{Archetype, PreparedAssets, models::NO_MODEL, paths};
use bta_prepare::{DiscoveryConfig, PrepareOptions, discover, exporter, prepare};

fn live_available() -> bool {
    let d = match discover(&DiscoveryConfig::default()) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("SKIP: discovery failed: {e:#}");
            return false;
        }
    };
    if d.jar().is_none() {
        eprintln!("SKIP: no local BTA 8.0.1 JAR found");
        return false;
    }
    if let Err(e) = exporter::find_java() {
        eprintln!("SKIP: {e:#}");
        return false;
    }
    true
}

#[test]
#[ignore = "slow cold JAR prepare; run with --ignored or gate.py --parity"]
fn live_prepare_and_warm_load() {
    if !live_available() {
        return;
    }

    // 1a. Default cache: prepare (cold or warm), then again -> must be warm and identical.
    let first = prepare(&PrepareOptions::default()).expect("default prepare");
    eprintln!(
        "default cache {} ({}) in {:.2}s from {:?} {}",
        first.cache_dir.display(),
        if first.warm { "warm" } else { "cold" },
        first.elapsed.as_secs_f64(),
        first.source.kind,
        first.source.path.display()
    );
    let second = prepare(&PrepareOptions::default()).expect("default prepare (2nd)");
    assert!(second.warm, "second default prepare must reuse the cache");
    assert_eq!(second.cache_dir, first.cache_dir);
    assert_eq!(second.manifest.jar_sha256, first.manifest.jar_sha256);
    eprintln!(
        "default cache warm check in {:.1}ms",
        second.elapsed.as_secs_f64() * 1e3
    );
    let default_load = PreparedAssets::load_default().expect("load_default");
    assert_eq!(default_load.cache_dir, first.cache_dir);
    check_parity_assets(&default_load);
    let mut best_default = f64::MAX;
    for _ in 0..5 {
        let t = Instant::now();
        let a = PreparedAssets::load_default().expect("load_default");
        best_default = best_default.min(t.elapsed().as_secs_f64() * 1e3);
        drop(a);
    }
    eprintln!("WARM PreparedAssets::load_default best={best_default:.1}ms");

    // 1b. Stage a stale version marker and binary, then prepare without --force.
    let tmp_root = std::env::temp_dir().join(format!("bta-rust-live-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_root);
    let name = first.cache_dir.file_name().unwrap();
    let stale_dir = tmp_root.join(name);
    std::fs::create_dir_all(&stale_dir).unwrap();
    std::fs::write(
        tmp_root.join(paths::CURRENT_POINTER),
        name.as_encoded_bytes(),
    )
    .unwrap();
    std::fs::write(
        stale_dir.join(paths::READY_STAMP),
        "bta-rust prepared cache\nschema=1\nformat=3\n",
    )
    .unwrap();
    std::fs::write(stale_dir.join(paths::REGISTRY_BIN), b"stale registry").unwrap();
    assert!(paths::current_cache_dir(&tmp_root).is_none());
    let error = PreparedAssets::load(&stale_dir).unwrap_err();
    assert!(error.to_string().contains("incompatible format"));
    let opts = PrepareOptions {
        cache_root: Some(tmp_root.clone()),
        ..Default::default()
    };
    let cold = prepare(&opts).expect("cold prepare into temp cache");
    assert!(!cold.warm);
    assert_eq!(cold.cache_dir, stale_dir);
    eprintln!(
        "COLD prepare: {:.2}s  sounds_linked={}",
        cold.elapsed.as_secs_f64(),
        cold.sounds_linked
    );
    for (name, d) in &cold.phases {
        eprintln!("  {name:<14} {:>9.1}ms", d.as_secs_f64() * 1e3);
    }
    let warm = prepare(&opts).expect("warm prepare into temp cache");
    assert!(warm.warm);

    // 2. Counts.
    let m = &cold.manifest;
    eprintln!(
        "counts: blocks={} items={} biomes={} recipes={} textures={} models={}",
        m.block_count, m.item_count, m.biome_count, m.recipe_count, m.texture_count, m.model_count
    );
    assert!(m.block_count >= 450, "blocks {}", m.block_count);
    assert!(m.item_count >= 600, "items {}", m.item_count);
    assert!(m.biome_count >= 40, "biomes {}", m.biome_count);
    assert!(m.recipe_count >= 680, "recipes {}", m.recipe_count);
    assert!(m.texture_count >= 500, "textures {}", m.texture_count);
    assert!(m.model_count >= 1000, "models {}", m.model_count);

    // 4. Warm load timing (best of 3 to dampen a loaded machine).
    let mut best = f64::MAX;
    let mut assets = None;
    for _ in 0..3 {
        let t = Instant::now();
        let a = PreparedAssets::load(&cold.cache_dir).expect("warm load");
        best = best.min(t.elapsed().as_secs_f64() * 1e3);
        assets = Some(a);
    }
    let assets = assets.unwrap();
    check_parity_assets(&assets);
    check_runtime_metadata(&assets);
    check_creative_catalog(&assets);
    eprintln!(
        "WARM PreparedAssets::load best={best:.1}ms (binaries {:.1}ms, side {:.1}ms, visuals {:.1}ms, on-demand atlas={})",
        assets.timings.binaries.as_secs_f64() * 1e3,
        assets.timings.side_assets.as_secs_f64() * 1e3,
        assets.timings.visuals.as_secs_f64() * 1e3,
        assets.timings.atlas_baked_on_demand
    );
    assert!(!assets.timings.atlas_baked_on_demand);
    assert!(
        assets.lang.len() > 1000,
        "lang entries {}",
        assets.lang.len()
    );
    assert_eq!(assets.lang.name_of("tile.stone"), "Stone");
    assert!(assets.sounds.events.len() > 100);
    assert!(assets.colormaps.grass().is_some() && assets.colormaps.foliage().is_some());
    assert!(assets.gui.contains_key("background.png"));
    assert_eq!(
        assets.atlas.layers as usize,
        assets.atlas.texture_count() + 1
    );

    // 3. Key blocks resolve to non-missing layers and models.
    let expect = [
        ("stone", Archetype::Cube, true),
        ("grass", Archetype::Cube, true),
        ("dirt", Archetype::Cube, true),
        ("fluid_water_still", Archetype::Fluid, false),
        ("planks_oak", Archetype::Cube, true),
        ("log_oak", Archetype::Cube, true),
        ("torch_coal", Archetype::Torch, true),
        ("stairs_planks_oak", Archetype::Stairs, true),
        ("slab_planks_oak", Archetype::Slab, true),
    ];
    for (name, arch, needs_model) in expect {
        let def = assets
            .block_by_name(&format!("block/{name}"))
            .unwrap_or_else(|| panic!("block {name} missing"));
        let v = assets.visuals.get(def.id as usize, 0);
        assert_eq!(v.archetype, arch, "{name} archetype");
        assert!(
            v.side_layers.iter().all(|&l| l != 0),
            "{name} has missing face textures: {:?}",
            v.side_layers
        );
        if needs_model {
            assert_ne!(v.model, NO_MODEL, "{name} has no baked JSON model");
            let model = assets.visuals.model(v).unwrap();
            assert!(!model.elements.is_empty(), "{name} model has no elements");
            assert!(
                model
                    .elements
                    .iter()
                    .flat_map(|e| e.faces.iter().flatten())
                    .all(|f| f.layer != 0),
                "{name} model has missing face textures"
            );
        }
        eprintln!(
            "  {name:<18} id={:<4} layers={:?} model={}",
            def.id,
            v.side_layers,
            assets
                .visuals
                .model(v)
                .map(|m| m.id.as_str())
                .unwrap_or("-")
        );
    }
    // Grass top is tinted, sides use the grass side texture.
    let grass = assets.block_by_name("block/grass").unwrap();
    assert_eq!(grass.tint_source, "grass");
    let gv = assets.visuals.get(grass.id as usize, 0);
    assert_eq!(
        assets.atlas.layer_names[gv.side_layers[1] as usize],
        "minecraft:block/grass/top"
    );
    // Wool metadata variants differ.
    if let Some(wool) = assets.block_by_name("block/wool") {
        assert_ne!(
            assets.visuals.get(wool.id as usize, 0).side_layers,
            assets.visuals.get(wool.id as usize, 14).side_layers
        );
    }

    let _ = std::fs::remove_dir_all(&tmp_root);
}

fn check_creative_catalog(assets: &PreparedAssets) {
    let registry = &assets.registry;
    let catalog = &registry.creative_catalog;
    assert_eq!(catalog.len(), 1008);
    let counts: Vec<_> = catalog
        .as_chunks::<36>()
        .0
        .iter()
        .map(|page| page.iter().flatten().count())
        .collect();
    assert_eq!(
        counts,
        [
            34, 29, 30, 28, 27, 27, 33, 36, 31, 26, 26, 26, 26, 26, 26, 26, 26, 30, 20, 30, 33, 31,
            21, 16, 32, 34, 25, 12
        ]
    );
    let mut tagged = 0;
    assert_eq!(registry.subtype_keys.len(), registry.items.len());
    for item in catalog.iter().flatten() {
        assert!(item.count > 0);
        assert!(!item.display_name.contains("Mystery Wood"));
        assert_eq!(assets.lang.name_of(&item.item_key), item.display_name);
        if item.nbt.is_empty() {
            assert_eq!(
                registry.display_name(item.id, item.meta),
                Some(item.display_name.as_str())
            );
            assert_eq!(
                assets.lang.item_stack_name(registry, item.id, item.meta),
                Some(item.display_name.as_str())
            );
        } else {
            let (_, root) = bta_core::nbt::read_named_root(item.nbt.as_slice()).unwrap();
            assert!(root.as_compound().is_some_and(|tag| !tag.is_empty()));
            tagged += 1;
        }
    }
    assert_eq!(tagged, 10);
    let find = |name| {
        catalog
            .iter()
            .flatten()
            .find(|s| s.display_name == name)
            .unwrap()
    };
    assert_eq!(find("Pine Log").item_key, "tile.log.pine");
    let planks = find("Red Wooden Planks");
    assert_eq!(
        registry.display_name(planks.id, planks.meta | 0x20),
        Some("Red Wooden Planks")
    );
    let slab = find("Red Wooden Slab");
    assert_eq!(
        registry.display_name(slab.id, slab.meta | 2),
        Some("Red Wooden Slab")
    );
    let visual = assets.item_block_visual(slab.id, slab.meta).unwrap();
    let model = assets.visuals.model(visual).unwrap();
    assert_eq!(model.id, "minecraft:block/slab/planks/red/lower");
    assert!(model.elements.iter().all(|e| e.to[1] <= 8.0));
    let binding = registry
        .item_models
        .iter()
        .find(|m| m.item_id == slab.id)
        .unwrap();
    assert!(binding.should_render_3d && binding.gui_transform.is_some());
    let water = find("Steel Water Bucket");
    let lava = find("Steel Lava Bucket");
    assert_eq!((water.id, water.meta), (lava.id, lava.meta));
    assert_ne!(water.nbt, lava.nbt);
    assert_ne!(water.icon_texture, lava.icon_texture);
    eprintln!(
        "creative: {} slots, {} stacks, {} gaps, {tagged} tagged",
        catalog.len(),
        counts.iter().sum::<usize>(),
        catalog.iter().filter(|s| s.is_none()).count()
    );
}

fn check_runtime_metadata(assets: &PreparedAssets) {
    let reg = &assets.registry;
    eprintln!(
        "runtime: recipes={} blast={} trommel={} achievements={} stats={} entities={} world_types={} splashes={} sprites={}",
        reg.recipes.len(),
        reg.blast_furnace_recipes.len(),
        reg.trommel_recipes.len(),
        reg.achievements.len(),
        reg.stats.len(),
        reg.entities.len(),
        reg.world_types.len(),
        assets.splashes.len(),
        assets.gameplay_sprites.len()
    );
    assert_eq!(reg.recipes.len(), 690);
    for (table, kind, count) in [
        (&reg.blast_furnace_recipes, "minecraft:smelting/blast", 60),
        (&reg.trommel_recipes, "minecraft:trommeling", 9),
    ] {
        assert_eq!(table.len(), count);
        let combined: Vec<_> = reg
            .recipes
            .iter()
            .filter(|r| r.recipe_type == kind)
            .collect();
        assert_eq!(
            serde_json::to_value(&combined).unwrap(),
            serde_json::to_value(table).unwrap()
        );
        assert!(table.iter().all(|r| !r.inputs.is_empty()));
    }
    assert!(
        reg.blast_furnace_recipes
            .iter()
            .any(|r| r.inputs.len() == 2)
    );
    assert!(reg.blast_furnace_recipes.iter().all(|r| r.output.is_some()));
    assert!(reg.trommel_recipes.iter().all(|r| {
        !r.weighted_outputs.is_empty()
            && r.weighted_outputs
                .iter()
                .all(|o| o.min_yield <= o.max_yield && o.weight > 0.0)
    }));

    assert_eq!(reg.block_properties.len(), reg.blocks.len());
    assert_eq!(reg.item_properties.len(), reg.items.len());
    for block in &reg.blocks {
        let p = reg.block_props(block.id).unwrap();
        assert_eq!(p.blast_resistance, block.blast_resistance);
        assert_eq!(p.slipperiness, block.friction);
    }
    let block = |name| {
        let def = assets.block_by_name(name).unwrap();
        reg.block_props(def.id).unwrap()
    };
    let stone = block("block/stone");
    assert!(stone.is_solid && stone.blocks_motion && stone.step_sound.is_some());
    assert!(stone.tags.iter().any(|tag| tag == "MINEABLE_BY_PICKAXE"));
    assert!(block("block/planks_oak").flammability > 0);
    let water = block("block/fluid_water_still");
    assert!(!water.blocks_motion && water.tags.iter().any(|tag| tag == "IS_WATER"));
    for item in &reg.items {
        let props = reg.item_props(item.id).unwrap();
        assert_eq!(props.max_damage.clamp(0, 65535) as u16, item.max_damage);
    }
    assert!(reg.item_properties.values().any(|p| p.armor_slot.is_some()));
    assert!(reg.item_properties.values().any(|p| p.heal_amount > 0));
    assert!(reg.item_properties.values().any(|p| p.fuel_ticks > 0));
    assert!(
        reg.item_properties
            .values()
            .any(|p| p.tool_material.is_some())
    );

    let first = reg
        .achievements
        .iter()
        .find(|a| a.id == "minecraft:achievement/open_inventory")
        .unwrap();
    assert_eq!((first.x, first.y), (Some(0), Some(0)));
    assert!(first.parent_key.is_none() && first.icon_item_id > 0);
    assert_eq!(reg.achievements.len(), 57);
    assert!(reg.achievements.iter().any(|a| a.is_special));
    assert_eq!(reg.stats.len(), 2085);
    assert!(reg.stats.iter().any(|s| s.item_id.is_some()));
    assert!(reg.stats.iter().any(|s| s.entity_key.is_some()));

    let ids: std::collections::BTreeSet<_> = reg.entities.iter().map(|e| e.numeric_id).collect();
    assert_eq!(reg.entities.len(), 39);
    assert_eq!(ids.len(), reg.entities.len());
    for class in ["hostile", "passive", "neutral"] {
        assert!(reg.entities.iter().any(|e| {
            e.classification == class
                && e.max_health.is_some_and(|h| h > 0)
                && e.width.is_some_and(|w| w > 0.0)
                && e.height.is_some_and(|h| h > 0.0)
        }));
    }
    assert_eq!(reg.world_types.len(), 22);
    assert!(
        reg.world_types
            .iter()
            .all(|w| { w.sea_level == w.ocean_y && w.min_y < w.max_y && w.dimension_id.is_some() })
    );
    let overworld = reg
        .world_types
        .iter()
        .find(|w| w.key == "minecraft:overworld.default")
        .unwrap();
    let seasons = overworld.season_config.as_ref().unwrap();
    assert!(seasons.is_cycle && seasons.seasons.len() > 1);
    assert!(
        seasons
            .seasons
            .iter()
            .all(|s| s.length_days.is_some_and(|d| d > 0))
    );
    assert!(reg.world_types.iter().any(|w| {
        w.season_config.as_ref().is_some_and(|config| {
            !config.is_cycle && config.seasons.len() == 1 && config.seasons[0].length_days.is_none()
        })
    }));

    // The binary index points back to the exact assets copied from the local JAR.
    let splash_text = std::fs::read_to_string(assets.cache_dir.join(paths::SPLASHES_TXT)).unwrap();
    let text: Vec<_> = splash_text
        .lines()
        .map(|s| s.trim_matches(|c| c <= ' '))
        .filter(|s| !s.is_empty())
        .collect();
    assert_eq!(assets.splashes, text);
    assert!(!assets.splashes.is_empty());

    let file = std::fs::File::open(&assets.manifest.jar_path).unwrap();
    let jar = zip::ZipArchive::new(std::io::BufReader::new(file)).unwrap();
    let families = [
        "particle/",
        "environment/",
        "art/",
        "armor/",
        "gui/container/",
        "gui/sprites/",
    ];
    for family in families {
        let prefix = format!("assets/minecraft/textures/{family}");
        let members: Vec<_> = jar
            .file_names()
            .filter_map(|name| name.strip_prefix(&prefix))
            .filter(|name| name.ends_with(".png"))
            .collect();
        assert!(!members.is_empty(), "{family}");
        for name in members {
            let rel = format!("{family}{name}");
            assert!(assets.gameplay_sprites.contains(&rel), "{rel}");
            assert!(
                assets
                    .cache_dir
                    .join(paths::ASSETS_DIR)
                    .join("textures")
                    .join(&rel)
                    .is_file()
            );
        }
    }
    for rel in (0..10).map(|i| format!("block/breaking/{i}.png")).chain(
        [
            "terrain/moon.png",
            "misc/shadow.png",
            "misc/water.png",
            "misc/vignette.png",
            "misc/pumpkinblur.png",
        ]
        .into_iter()
        .map(str::to_owned),
    ) {
        assert!(assets.gameplay_sprites.contains(&rel), "{rel}");
        let image = assets.load_texture(&rel).unwrap();
        assert!(image.width > 0 && image.height > 0, "{rel}");
    }
}

/// Font, GUI sprites, block masks, item hints, and entity models from the parity pass.
fn check_parity_assets(assets: &PreparedAssets) {
    eprintln!(
        "ui assets loaded in {:.1}ms",
        assets.timings.ui_assets.as_secs_f64() * 1e3
    );
    // Font.
    let f = &assets.font;
    let gi = f.glyph('i').expect("glyph i");
    let gw = f.glyph('W').expect("glyph W");
    let sp = f.glyph(' ').expect("glyph space");
    eprintln!(
        "font: pages={} sizes={}B i={gi:?} W.advance={} space.advance={}",
        f.page_count,
        f.glyph_sizes.len(),
        gw.advance_px,
        sp.advance_px
    );
    assert_eq!(f.glyph_sizes.len(), 3072);
    assert_eq!(f.page_count, 12);
    assert!(gi.advance_px < gw.advance_px);
    assert_eq!(sp.advance_px, 4.0);
    assert_eq!(gi.height_px, 8.0);
    assert_eq!(gi.advance_px, gi.width_px + 1.0);
    assert!(f.measure_width("Hello World", 1.0) > f.measure_width("Hi", 1.0));
    assert_eq!(
        f.measure_width("§cHi", 2.0),
        f.measure_width("Hi", 1.0) * 2.0
    );

    // GUI sprites.
    let g = &assets.gui_sprites;
    assert!(g.missing.is_empty(), "missing gui sprites: {:?}", g.missing);
    let dims = |i: &bta_assets::RgbaImage| (i.width, i.height);
    assert_eq!(dims(&g.mclogo), (274, 50));
    assert_eq!(dims(&g.button), (200, 20));
    assert_eq!(dims(&g.hotbar), (182, 22));
    assert_eq!(dims(&g.crosshair), (15, 15));
    assert_eq!(dims(&g.clouds), (256, 256));
    assert_eq!(dims(&g.sun), (32, 32));
    assert_eq!(dims(&g.moon), (32, 32));
    // The pinned atlas contains 12 default pages, one monospace page and 222 Unicode pages.
    assert_eq!(g.font_pages.len(), 12);
    assert_eq!(assets.font_texture_pages().len(), 12 + 1 + 222);
    assert!(g.font_pages.iter().all(|p| dims(p) == (256, 256)));
    assert_eq!(
        assets.gui["font/default/font_00.png"].rgba,
        g.font_pages[0].rgba
    );
    let default_tooltip = g.tooltip_styles.iter().find(|s| s.id == "default").unwrap();
    assert_eq!(default_tooltip.border.rgba, g.tooltip_border.rgba);
    assert!(g.scaling_of("button").is_some());
    eprintln!(
        "gui: mclogo {:?} button {:?} hotbar {:?} crosshair {:?} heart {:?} inventory {:?} tooltip_border {:?} title_backgrounds={}",
        dims(&g.mclogo),
        dims(&g.button),
        dims(&g.hotbar),
        dims(&g.crosshair),
        dims(&g.heart_full),
        dims(&g.container_inventory),
        dims(&g.tooltip_border),
        g.title_backgrounds.len()
    );
    assert!(g.title_backgrounds.len() >= 30);
    let bg = g.load_title_background(0).expect("title background 0");
    assert!(bg.width > 0 && bg.height > 0);

    let creative = g.load_sprite("container/creative.png").unwrap();
    assert_eq!(dims(&creative), (512, 512));
    assert!(
        g.load_sprite_scaling("sprites/widgets/slider/slider_background.png")
            .unwrap()
            .is_some()
    );
    let track = assets
        .sounds
        .resolve_event("music.original.overworld")
        .into_iter()
        .find(|s| s.title.as_deref() == Some("Living Mice"))
        .unwrap();
    assert_eq!(track.artist.as_deref(), Some("C418"));

    // Every installed PNG in the sprites and containers families is checked against
    // the jar index above. Decode representatives through the public lazy GUI API.
    for path in [
        "container/guidebook/cover.png",
        "container/guidebook/guidebook.png",
        "container/guidebook/mob.png",
        "sprites/screen/guidebook/slot.png",
        "sprites/widgets/switch/switch_disabled.png",
        "sprites/widgets/slider/slider_highlighted.png",
        "sprites/screen/creative/clear.png",
        "sprites/screen/options/clear_highlighted.png",
        "sprites/screen/stats/mined.png",
        "sprites/misc/icon_reset.png",
        "sprites/misc/button_reset.png",
        "sprites/misc/button_support.png",
        "sprites/misc/button_folder.png",
        "sprites/misc/button_random.png",
        "sprites/toast_music.png",
        "sprites/hud/fire.png",
        "sprites/hud/acid.png",
        "sprites/hud/heart/vehicle/pig/full.png",
    ] {
        assert!(g.load_sprite(path).unwrap().width > 0, "{path}");
    }
    for row in 0..4 {
        assert_eq!(
            dims(
                &g.load_sprite(&format!("sprites/hud/hotbar_selector{row}.png"))
                    .unwrap()
            ),
            (6, 22)
        );
    }

    // Block masks.
    let atlas = &assets.atlas;
    assert_eq!(atlas.cmask_bytes.len(), atlas.rgba_bytes.len() / 4);
    assert_eq!(atlas.emiss_bytes.len(), atlas.rgba_bytes.len() / 4);
    assert!(
        atlas
            .layer_names
            .iter()
            .all(|n| !n.ends_with(".cmask") && !n.ends_with(".emiss")),
        "mask PNGs must not be atlas layers"
    );
    let acid = atlas.layer("block/fluid/acid/flowing");
    let sprite = atlas.sprites[usize::from(acid)];
    assert_eq!((sprite.width, sprite.height), (32, 32));
    let strip = assets.load_texture("block/fluid/acid/flowing.png").unwrap();
    let anim = atlas.animations.iter().find(|a| a.layer == acid).unwrap();
    assert_eq!((anim.frame_count, anim.frame_time), (8, 7));
    assert_eq!(anim.frames_rgba, strip.rgba);
    assert_eq!(atlas.layer_rgba(acid), &strip.rgba[..32 * 32 * 4]);
    let glow = atlas.mask_animations[1]
        .iter()
        .find(|a| a.layer == acid)
        .unwrap();
    assert_eq!(glow.frame_count, 8);
    for frame in glow.frames_rgba.as_chunks::<4096>().0 {
        assert_eq!(
            bta_assets::atlas::mask_plane(frame),
            atlas.layer_emiss(acid)
        );
    }
    let side = atlas.layer("minecraft:block/grass/side");
    assert_ne!(side, 0);
    let m = atlas.layer_cmask(side);
    let top: u32 = m[..16].iter().map(|&v| v as u32).sum();
    let bottom: u32 = m[15 * 16..].iter().map(|&v| v as u32).sum();
    eprintln!(
        "grass/side cmask rows: top sum={top} bottom sum={bottom}; cmask layers={} emissive layers={}",
        atlas.layer_has_cmask.iter().filter(|&&b| b).count(),
        atlas.layer_is_emissive.iter().filter(|&&b| b).count()
    );
    assert!(top > 0 && bottom == 0);
    assert!(
        atlas
            .layer_cmask(atlas.layer("minecraft:block/stone"))
            .iter()
            .all(|&v| v == 255)
    );
    assert!(atlas.layer_is_emissive.iter().any(|&b| b));

    // Item render hints.
    let item = |name: &str| {
        let ns = format!("minecraft:{name}");
        assets
            .registry
            .items
            .iter()
            .find(|i| i.namespace_id == ns)
            .unwrap_or_else(|| panic!("item {name} missing"))
            .id
    };
    for name in [
        "block/stone",
        "block/planks_oak",
        "block/grass",
        "block/stairs_planks_oak",
        "block/slab_planks_oak",
    ] {
        assert!(
            assets.item_is_render_3d(item(name)),
            "{name} must render 3D"
        );
    }
    assert!(
        !assets.item_is_render_3d(item("block/torch_coal")),
        "coal torch must be 2D"
    );
    eprintln!(
        "item hints: {} items, {} 3D, {} full-bright",
        assets.item_hints.len(),
        assets
            .item_hints
            .hints
            .values()
            .filter(|h| h.render_3d)
            .count(),
        assets
            .item_hints
            .hints
            .values()
            .filter(|h| h.full_bright)
            .count()
    );

    // Entity models.
    let geo = &assets.entity_geo;
    assert!(geo.errors.is_empty(), "entity geo errors: {:?}", geo.errors);
    for name in bta_assets::entity_geo::CORE_ENTITIES {
        let m = geo
            .model(name)
            .unwrap_or_else(|| panic!("entity model {name} missing"));
        assert!(m.cube_count() > 0, "{name} has no cubes");
    }
    for (key, _) in bta_assets::entity_geo::ENTITY_TEXTURES {
        assert!(
            geo.texture(key).is_some_and(|t| t.width > 0),
            "texture {key}"
        );
    }
    eprintln!(
        "entity geo: {} models; pig bones={} player cubes={} textures={}",
        geo.models.len(),
        geo.model("pig").unwrap().bones.len(),
        geo.model("player").unwrap().cube_count(),
        geo.textures.len()
    );
}
