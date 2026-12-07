use anyhow::{Context, Result, ensure};
use bta_assets::{PreparedAssets, paths};
use bta_render::{BtaRenderer, RenderFrameInput, RendererConfig, UiDrawList};
use bta_world::{BlockTable, ChunkPos, World, WorldType};
use glam::{DVec3, Vec3};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

fn copy_tree(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir(dst)?;
    for entry in fs::read_dir(src)? {
        let e = entry?;
        let dest = dst.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_tree(&e.path(), &dest)?;
        } else if e.file_type()?.is_file() {
            fs::copy(e.path(), dest)?;
        }
    }
    Ok(())
}
struct TempSave(PathBuf);
impl Drop for TempSave {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn region(center: ChunkPos) -> impl Iterator<Item = ChunkPos> {
    (-3..=3).flat_map(move |x| {
        (-3..=3).map(move |z| ChunkPos {
            x: center.x + x,
            z: center.z + z,
        })
    })
}
/// Select an occupied cluster from McRegion's location tables; spawn can be far from explored terrain.
fn saved_region(root: &Path) -> Result<(ChunkPos, BTreeSet<ChunkPos>)> {
    let mut chunks = BTreeSet::new();
    for f in fs::read_dir(root.join("dimensions/0/region"))? {
        let f = f?;
        let name = f.file_name();
        let Some(name) = name.to_str() else { continue };
        let parts = name.split('.').collect::<Vec<_>>();
        if parts.len() != 4 || parts[0] != "r" || parts[3] != "mcr" {
            continue;
        }
        let (rx, rz) = (parts[1].parse::<i32>()?, parts[2].parse::<i32>()?);
        use std::io::Read;
        let mut header = [0u8; 4096];
        fs::File::open(f.path())?.read_exact(&mut header)?;
        for (i, loc) in header.as_chunks::<4>().0.iter().enumerate() {
            if *loc != [0; 4] {
                chunks.insert(ChunkPos {
                    x: rx * 32 + (i % 32) as i32,
                    z: rz * 32 + (i / 32) as i32,
                });
            }
        }
    }
    let p = *chunks
        .iter()
        .max_by_key(|p| region(**p).filter(|q| chunks.contains(q)).count())
        .context("empty saved region")?;
    Ok((p, chunks))
}
fn view(world: &World, c: ChunkPos) -> RenderFrameInput {
    let x = c.x * 16 + 8;
    let z = c.z * 16 + 27;
    RenderFrameInput {
        camera_pos: DVec3::new(
            x as f64,
            world.height(x, z).unwrap_or(70).max(65) as f64 + 9.,
            z as f64,
        ),
        forward: Vec3::new(-0.18, -0.25, -1.).normalize(),
        ..Default::default()
    }
}
fn check_pixels(r: &BtaRenderer, sky: &[u8], file: &str, shoreline: bool) -> Result<Vec<u8>> {
    let path = std::env::temp_dir().join(file);
    r.capture_screenshot_png(&path)?;
    let (w, h, p) = r.capture_offscreen_rgba()?;
    assert_eq!((w, h), (1280, 720));
    let (mut terrain, mut blue, mut sum, mut sq) = (0usize, 0usize, 0f64, 0f64);
    let (mut green, mut stone, mut water) = (0usize, 0usize, 0usize);
    for (px, bg) in p
        .as_chunks::<4>()
        .0
        .iter()
        .zip(sky.as_chunks::<4>().0.iter())
    {
        let [r, g, b] = [px[0], px[1], px[2]].map(i32::from);
        if px != bg {
            terrain += 1;
            green += usize::from(g > r + 3 && g > b + 3);
            stone += usize::from((r - b).abs() < 12 && (g - r).abs() < 12 && r > 45);
            water += usize::from(b > r + 22 && b > g + 18);
        } else if b > r + 20 && b > g {
            blue += 1;
        }
        let l = (r + g + b) as f64 / 3.;
        sum += l;
        sq += l * l;
    }
    let n = f64::from(w * h);
    let variance = sq / n - (sum / n).powi(2);
    println!(
        "{}: changed terrain pixels {terrain}, sky blue {blue}, green {green}, stone-gray {stone}, water-blue {water}, variance {variance:.1}",
        path.display()
    );
    ensure!(
        terrain > 20000
            && green + stone + water > 1000
            && blue > 1000
            && variance > 100.
            && (!shoreline || green > 1000 && stone > 1000 && water > 1000),
        "terrain image checks failed"
    );
    Ok(p)
}

fn fixture_section() -> bta_world::SectionNeighborhood {
    bta_world::SectionNeighborhood {
        pos: Default::default(),
        revision: 0,
        sections: std::array::from_fn(|_| None),
        loaded: [false; 27],
        height_maps: Default::default(),
        temperature_maps: Default::default(),
        humidity_maps: Default::default(),
        temperature_map: Arc::new([0.65; 256]),
        humidity_map: Arc::new([0.8; 256]),
        biome_registry: Default::default(),
    }
}

fn check_mesher(assets: &PreparedAssets, table: &BlockTable) {
    use bta_render::{MeshOptions, mesher::mesh_section};
    use bta_world::{ChunkSection, ids::*};
    let mut n = fixture_section();
    let mut s = ChunkSection::new(0);
    s.sky_light.fill(0xff);
    for x in 4..12 {
        for z in 4..12 {
            s.set_block(x, 8, z, STONE);
        }
    }
    n.sections[13] = Some(Arc::new(s));
    let mesh = |n: &bta_world::SectionNeighborhood, greedy| {
        mesh_section(
            n,
            assets,
            table,
            Default::default(),
            MeshOptions {
                greedy_meshing: greedy,
            },
        )
    };
    let mut sparse = bta_core::chunk::ChunkData {
        height_map: [128; 256],
        ..Default::default()
    };
    let mut section = Box::new(ChunkSection::new(7));
    section.set_block(8, 15, 8, GRASS);
    section.set_block(15, 15, 8, GRASS);
    sparse.sections[7] = Some(section);
    assert!(sparse.sections[8..].iter().all(Option::is_none));
    let mut world = World::new(0, WorldType::Flat);
    world.blocks = table.clone();
    world.insert_chunk(sparse, false);
    let snapshot = world
        .snapshot_section_3x3(bta_world::SectionPos { x: 0, y: 7, z: 0 })
        .unwrap();
    let grass = mesh(&snapshot, false);
    let tops = &grass.quads[grass.buckets[1].start as usize..grass.buckets[1].end as usize];
    let [top, edge] = tops else {
        panic!("expected two grass top faces, got {}", tops.len());
    };
    let [top, edge] = [top.unpack(), edge.unpack()];
    assert_eq!(top.origin, [128, 256, 128]);
    assert_eq!(top.light, [0xf0; 4]);
    // The corners facing the unloaded east chunk average its unknown light.
    assert_eq!(edge.origin, [240, 256, 128]);
    assert_eq!(edge.light, [0xf0, 0x70, 0x70, 0xf0]);

    let raw = mesh(&n, false);
    let merged = mesh(&n, true);
    assert_eq!(raw.buckets[1].len(), 64);
    assert_eq!(merged.buckets[1].len(), 1);
    let top = merged.quads[merged.buckets[1].start as usize].unpack();
    assert_eq!(
        (top.origin, top.size, top.light, top.ao),
        ([64, 144, 64], [128, 128], [0xf0; 4], [0; 4])
    );
    let mut s = ChunkSection::new(0);
    s.set_block(0, 7, 0, FLUID_WATER_STILL);
    s.set_block(1, 7, 0, FLUID_WATER_FLOWING);
    s.set_block(3, 7, 0, FLUID_LAVA_STILL);
    s.set_block(5, 7, 0, FLOWER_RED);
    s.set_block(7, 7, 0, TORCH_COAL);
    s.set_meta(7, 7, 0, 1);
    n.sections[13] = Some(Arc::new(s));
    let m = mesh(&n, true);
    assert_eq!(m.translucent_quads.len(), 10);
    assert!(
        m.translucent_quads
            .iter()
            .map(|q| q.unpack())
            .filter(|q| q.direction == 1)
            .all(|q| q.origin[1] == 7 * 16 + 14)
    );
    assert_eq!(m.quads.len(), 6);
    assert!(m.custom_opaque.len() > 12);

    // Every registry/meta pair goes through the same mesher used by the workers.
    let cases: Vec<_> = assets
        .registry
        .blocks
        .iter()
        .flat_map(|b| (0..16).map(move |meta| (b.id, meta)))
        .collect();
    for batch in cases.chunks(512) {
        let mut s = ChunkSection::new(0);
        for (i, &(id, meta)) in batch.iter().enumerate() {
            let (x, y, z) = (2 * (i % 8), 2 * (i / 64), 2 * (i / 8 % 8));
            s.set_block(x, y, z, id);
            s.set_meta(x, y, z, meta);
        }
        n.sections[13] = Some(Arc::new(s));
        let m = mesh(&n, true);
        for q in m.quads.iter().chain(&m.translucent_quads) {
            let f = q.unpack();
            assert!(u32::from(f.layer) < assets.atlas.layers && f.direction < 6);
        }
        for v in m.custom_opaque.iter().chain(&m.custom_translucent) {
            assert!(
                v.pos.iter().chain(&v.uv).all(|f| f.is_finite())
                    && v.tex_layer < assets.atlas.layers
            );
        }
    }
}

#[test]
fn headless_vulkan() -> Result<()> {
    if !paths::version_root().join("current").exists() {
        eprintln!("skipping: prepared BTA cache absent");
        return Ok(());
    }
    let assets = Arc::new(PreparedAssets::load_default()?);
    let blocks = BlockTable::from_registry(&assets.registry);
    check_mesher(&assets, &blocks);
    let mut renderer = BtaRenderer::new_headless(assets.clone(), RendererConfig::default())?;
    let info = renderer.adapter_info();
    println!(
        "Adapter {info:?}; MDI={}, MDI count={}",
        renderer.gpu.supports_mdi, renderer.gpu.supports_mdi_count
    );
    assert_eq!(info.backend, wgpu::Backend::Vulkan);
    assert!(matches!(
        info.device_type,
        wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
    ));
    assert!(!info.name.to_lowercase().contains("llvmpipe"));
    let mut menu = UiDrawList::new();
    menu.textured_rect(
        [0., 0., 1280., 720.],
        bta_render::UiTexture::Background,
        [0., 0., 40., 22.5],
        [100, 100, 100, 255],
    );
    menu.text_centered([640., 135.], "BETTER THAN ADVENTURE!", 3., [255; 4]);
    for (i, label) in ["Singleplayer", "Multiplayer", "Options", "Quit"]
        .into_iter()
        .enumerate()
    {
        let y = 250. + 42. * i as f32;
        menu.rect([470., y, 340., 32.], [65, 65, 65, 255]);
        menu.text_shadow([520., y + 8.], label, 2., [255; 4]);
    }
    let item = renderer.item_icon_layer(18393);
    assert_ne!(item, 0);
    menu.atlas_icon([40., 40., 32., 32.], item);
    let mut ui_times = vec![];
    renderer.render_frame(&Default::default(), &menu)?;
    for _ in 0..30 {
        ui_times.push(
            renderer
                .render_frame(&Default::default(), &menu)?
                .frame_time_ms,
        );
    }
    ui_times.sort_by(f64::total_cmp);
    println!(
        "1280x720 menu: median {:.3} ms (30 GPU-completed frames)",
        (ui_times[14] + ui_times[15]) * 0.5
    );
    let mut world = World::new(12345, WorldType::OverworldDefault);
    world.blocks = blocks.clone();
    // Shoreline with exposed terrain, trees and translucent water in the same view.
    let center = ChunkPos { x: 6, z: -39 };
    world.ensure_chunks(region(center))?;
    let frame = view(&world, center);
    let ui = UiDrawList::new();
    renderer.render_frame(&frame, &ui)?;
    let sky = renderer.capture_offscreen_rgba()?.2;
    renderer.flush_all_meshes(&mut world, frame.camera_pos)?;
    let stats = renderer.render_frame(&frame, &ui)?;
    assert_eq!(stats.active_mesh_jobs, 0);
    assert_eq!(stats.using_gpu_culling, renderer.gpu.supports_mdi);
    assert!(stats.drawn_quads > 100);
    let rgba = check_pixels(&renderer, &sky, "bta_test_overworld.png", true)?;
    // Both fallback paths must agree on section origins and visibility.
    let counted = renderer.gpu.supports_mdi_count;
    let mdi = renderer.gpu.supports_mdi;
    for (use_mdi, use_count) in [(mdi, false), (false, false)] {
        renderer.gpu.supports_mdi = use_mdi;
        renderer.gpu.supports_mdi_count = use_count;
        let other = renderer.render_frame(&frame, &ui)?;
        assert_eq!(stats.drawn_quads, other.drawn_quads);
        let fallback = renderer.capture_offscreen_rgba()?.2;
        let different = fallback
            .as_chunks::<4>()
            .0
            .iter()
            .zip(rgba.as_chunks::<4>().0.iter())
            .filter(|(a, b)| a != b)
            .count();
        assert!(different < 100, "fallback differs at {different} pixels");
    }
    renderer.gpu.supports_mdi = mdi;
    renderer.gpu.supports_mdi_count = counted;
    let mut times = vec![];
    for _ in 0..30 {
        times.push(renderer.render_frame(&frame, &ui)?.frame_time_ms);
    }
    times.sort_by(f64::total_cmp);
    println!(
        "1280x720, 30 completed frames: median {:.3} ms, p95 {:.3} ms, p99 {:.3} ms; {} drawn quads, {} drawn / {} resident sections, GPU culling {}",
        (times[14] + times[15]) * 0.5,
        times[28],
        times[29],
        stats.drawn_quads,
        stats.drawn_sections,
        stats.resident_sections,
        stats.using_gpu_culling
    );
    // A queued snapshot may complete after a second edit. The final render must
    // agree with a fresh mesh of the same world. Also exercise eviction/re-entry.
    let edit = bta_world::BlockPos {
        x: frame.camera_pos.x as i32,
        y: frame.camera_pos.y as i32,
        z: frame.camera_pos.z as i32 - 4,
    };
    assert!(world.set_block(edit, bta_world::ids::STONE, 0));
    renderer.sync_world(&mut world, frame.camera_pos)?;
    assert!(world.set_block(edit, bta_world::ids::GLASS, 0));
    renderer.flush_all_meshes(&mut world, frame.camera_pos)?;
    renderer.render_frame(&frame, &ui)?;
    let latest = renderer.capture_offscreen_rgba()?.2;
    renderer.flush_all_meshes(&mut world, frame.camera_pos + DVec3::X * 2048.)?;
    assert_eq!(renderer.render_frame(&frame, &ui)?.resident_sections, 0);
    renderer.flush_all_meshes(&mut world, frame.camera_pos)?;
    renderer.render_frame(&frame, &ui)?;
    let rebuilt = renderer.capture_offscreen_rgba()?.2;
    let differences = latest
        .as_chunks::<4>()
        .0
        .iter()
        .zip(rebuilt.as_chunks::<4>().0)
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        differences < 100,
        "stale mesh differs at {differences} pixels"
    );
    let saves = Path::new(
        "/home/kenar/.local/share/PrismLauncher/instances/bta.v8.0.1.mmc/minecraft/saves",
    );
    let src = ["New World", "flat test"]
        .map(|s| saves.join(s))
        .into_iter()
        .find(|p| p.is_dir())
        .context("missing Prism New World / flat test save fixture")?;
    let root = std::env::temp_dir().join(format!(
        "bta-render-prism-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    copy_tree(&src, &root)?;
    let _cleanup = TempSave(root.clone());
    let (c, saved) = saved_region(&root)?;
    let mut prism = World::open_save_dir(&root)?;
    prism.blocks = blocks;
    for pos in region(c).filter(|p| saved.contains(p)) {
        let chunk = prism
            .storage
            .as_ref()
            .unwrap()
            .load_chunk(pos)?
            .context("expected saved chunk")?;
        prism.insert_chunk(chunk, false);
    }
    let frame = view(&prism, c);
    renderer.clear_world()?;
    renderer.render_frame(&frame, &ui)?;
    let sky = renderer.capture_offscreen_rgba()?.2;
    renderer.flush_all_meshes(&mut prism, frame.camera_pos)?;
    let stats = renderer.render_frame(&frame, &ui)?;
    println!(
        "Prism {}: {} drawn quads at {:?}",
        src.display(),
        stats.drawn_quads,
        frame.camera_pos
    );
    check_pixels(&renderer, &sky, "bta_test_prism.png", false)?;
    // Width requiring padded readback, and an instanced UI draw over terrain.
    renderer.resize(317, 191);
    let mut ui = UiDrawList::new();
    ui.rect([2., 3., 15., 11.], [230, 40, 75, 255]);
    ui.text_shadow([20., 12.], "BTA 8.0.1", 2., [255; 4]);
    renderer.render_frame(&frame, &ui)?;
    let (w, h, p) = renderer.capture_offscreen_rgba()?;
    assert_eq!((w, h, p.len()), (317, 191, 317 * 191 * 4));
    assert_eq!(
        &p[(4 * 317 + 3) * 4..(4 * 317 + 3) * 4 + 4],
        &[230, 40, 75, 255]
    );
    let mut sim = bta_world::Sim::with_registry(prism, Arc::new(assets.registry.clone()))?;
    sim.player.position = frame.camera_pos + DVec3::X * 2048.;
    let unloaded = sim.unload_chunks_outside_radius(0)?;
    assert!(!unloaded.is_empty());
    renderer.evict_sections(&unloaded);
    let stats = renderer.render_frame(&frame, &ui)?;
    assert_eq!(stats.resident_sections, 0);
    assert_eq!(stats.drawn_quads, 0);
    Ok(())
}
