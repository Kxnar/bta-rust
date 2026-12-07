//! Live prepare against the local BTA 8.0.1 install. Skipped (passes) if no BTA JAR or
//! JDK is present. All cache writes go to the temp dir or `$XDG_CACHE_HOME/bta-rust/`.

use std::time::Instant;

use bta_assets::{Archetype, PreparedAssets, models::NO_MODEL};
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

    // 1b. Fresh temp cache: full cold prepare.
    let tmp_root = std::env::temp_dir().join(format!("bta-rust-live-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_root);
    let opts = PrepareOptions {
        cache_root: Some(tmp_root.clone()),
        ..Default::default()
    };
    let cold = prepare(&opts).expect("cold prepare into temp cache");
    assert!(!cold.warm);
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
    eprintln!(
        "WARM PreparedAssets::load best={best:.1}ms (binaries {:.1}ms, side {:.1}ms, visuals {:.1}ms, on-demand atlas={})",
        assets.timings.binaries.as_secs_f64() * 1e3,
        assets.timings.side_assets.as_secs_f64() * 1e3,
        assets.timings.visuals.as_secs_f64() * 1e3,
        assets.timings.atlas_baked_on_demand
    );
    if best > 200.0 {
        eprintln!("WARNING: warm load {best:.1}ms exceeds the 200ms target");
    }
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
