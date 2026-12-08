use anyhow::{Context, Result, ensure};
use bta_assets::{PreparedAssets, paths};
use bta_render::{BtaRenderer, Frame, FrameCamera, RendererConfig, UiDrawList};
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
fn view(world: &World, c: ChunkPos) -> Frame<'static> {
    let x = c.x * 16 + 8;
    let z = c.z * 16 + 27;
    Frame {
        camera: FrameCamera {
            camera_pos: DVec3::new(
                x as f64,
                world.height(x, z).unwrap_or(70).max(65) as f64 + 9.,
                z as f64,
            ),
            forward: Vec3::new(-0.18, -0.25, -1.).normalize(),
            ..Default::default()
        },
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
    // BlockModelFluid: lone sources slope toward their open corners
    // (getFluidHeight 1 - (11/8 + 3) / 14 at an outer corner), so they
    // leave the packed path. Two water blocks: 2 tops, 2 bottoms, 6 sides.
    assert!(m.translucent_quads.is_empty());
    assert_eq!(m.custom_translucent.len(), 10 * 6);
    let tops: Vec<f32> = m
        .custom_translucent
        .iter()
        .map(|v| v.pos[1])
        .filter(|&y| y > 7.25)
        .collect();
    assert!(!tops.is_empty());
    assert!(tops.iter().all(|&y| (7.5..8.).contains(&y)), "{tops:?}");
    // The BTA height formula puts this isolated lava source exactly 11/16 high.
    assert_eq!(m.quads.len(), 6);
    let top = m
        .quads
        .iter()
        .map(|q| q.unpack())
        .find(|f| f.direction == 1)
        .unwrap();
    assert_eq!(top.origin[1], 7 * 16 + 11);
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

fn differing_pixels(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len());
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(x, y)| x != y)
        .count()
}

/// Read texel centers on the south face of an isolated block. The source PNG,
/// masks, meshed biome tint and lightmap predict the displayed color to RGBA8 rounding.
fn check_material_masks(
    renderer: &mut BtaRenderer,
    assets: &PreparedAssets,
    blocks: &BlockTable,
) -> Result<()> {
    use bta_world::{ChunkData, ChunkSection, SectionPos, ids::GRASS, lighting::LightmapHelper};
    let ore = assets
        .block_by_name("minecraft:block/ore_nethercoal_basalt")
        .context("missing nethercoal basalt fixture")?;
    for id in [GRASS, ore.id] {
        let mut world = World::new(0, WorldType::Flat);
        world.blocks = blocks.clone();
        let mut chunk = ChunkData::default();
        let mut section = ChunkSection::new(0);
        section.sky_light.fill(if id == GRASS { 255 } else { 0 });
        section.set_block(8, 8, 8, id);
        chunk.sections[0] = Some(Box::new(section));
        world.insert_chunk(chunk, false);
        let snap = world.snapshot_section_3x3(SectionPos::default()).unwrap();
        let mut frame = Frame::default();
        let mesh = bta_render::mesher::mesh_section(
            &snap,
            assets,
            blocks,
            frame.world.season,
            Default::default(),
        );
        let face = mesh
            .quads
            .iter()
            .map(|q| q.unpack())
            .find(|q| q.direction == 3)
            .context("missing material face")?;
        let pixels = assets.atlas.layer_rgba(face.layer);
        let mask = assets.atlas.layer_cmask(face.layer);
        let emit = assets.atlas.layer_emiss(face.layer);
        let plane = if id == GRASS { mask } else { emit };
        let strongest = plane.iter().enumerate().max_by_key(|(_, v)| *v).unwrap().0;
        assert!(plane[strongest] > 0);
        let weakest = plane
            .iter()
            .position(|v| *v == 0)
            .context("fixture mask covers whole face")?;
        let lightmap =
            LightmapHelper::generate_gray_lightmap(frame.world.season.sky_darkness(0.), 0.);
        let light = lightmap[face.light[0] as usize];
        let tint = [
            (face.tint >> 16) as u8,
            (face.tint >> 8) as u8,
            face.tint as u8,
        ];
        renderer.clear_world()?;
        renderer.flush_all_meshes(&mut world, DVec3::new(8., 8., 12.))?;
        for i in [weakest, strongest] {
            frame.camera.camera_pos = DVec3::new(
                8. + (i % 16) as f64 / 16. + 1. / 32.,
                9. - (i / 16) as f64 / 16. - 1. / 32.,
                11.,
            );
            renderer.render_frame(&frame, &UiDrawList::new())?;
            let (w, h, image) = renderer.capture_offscreen_rgba()?;
            let center = 4 * (h / 2 * w + w / 2) as usize;
            let (m, e) = (f32::from(mask[i]) / 255., f32::from(emit[i]) / 255.);
            for c in 0..3 {
                let tinted =
                    f32::from(pixels[4 * i + c]) * (1. - m + m * f32::from(tint[c]) / 255.);
                let expected = tinted * (e + (1. - e) * 0.782958 * f32::from(light[c]) / 255.);
                assert!(
                    (expected - f32::from(image[center + c])).abs() < 1.6,
                    "block {id} texel {i} channel {c}: expected {expected}, read {}",
                    image[center + c]
                );
            }
        }
    }
    renderer.clear_world()?;
    Ok(())
}

/// With identical front lighting the change of substrate is attenuated by exactly
/// (1 - source_alpha). This exercises the translucent/depth pipeline on the GPU.
fn check_water(renderer: &mut BtaRenderer, blocks: &BlockTable) -> Result<()> {
    use bta_world::{
        ChunkData, ChunkSection,
        ids::{FLUID_WATER_STILL, SAND, STONE},
    };
    let mut sample = |bed, wet, gamma| -> Result<[u8; 3]> {
        let mut chunk = ChunkData::default();
        let mut section = ChunkSection::new(0);
        section.sky_light.fill(255);
        for x in 1..15 {
            for z in 1..15 {
                section.set_block(x, 7, z, bed);
                if wet {
                    section.set_block(x, 8, z, FLUID_WATER_STILL);
                    // Water absorbs three skylight levels. Its interior-surface
                    // light sample must still pick up the open sky above it.
                    section.set_sky_light(x, 8, z, 12);
                }
            }
        }
        chunk.sections[0] = Some(Box::new(section));
        let mut world = World::new(0, WorldType::Flat);
        world.blocks = blocks.clone();
        world.insert_chunk(chunk, false);
        let f = Frame {
            camera: FrameCamera {
                camera_pos: DVec3::new(8.4, 12., 8.4),
                forward: Vec3::NEG_Y,
                ..Default::default()
            },
            effects: bta_render::FrameEffects {
                display_gamma: gamma,
                ..Default::default()
            },
            ..Default::default()
        };
        renderer.clear_world()?;
        renderer.flush_all_meshes(&mut world, f.camera.camera_pos)?;
        renderer.render_frame(&f, &UiDrawList::new())?;
        let (w, h, image) = renderer.capture_offscreen_rgba()?;
        let i = 4 * ((h / 2 * w + w / 2) as usize);
        Ok(image[i..i + 3].try_into()?)
    };
    let dry_sand = sample(SAND, false, 0.5)?;
    let dry_stone = sample(STONE, false, 0.5)?;
    let wet_sand = sample(SAND, true, 0.5)?;
    let wet_stone = sample(STONE, true, 0.5)?;
    // Java applies base.fsh after blending water over the lakebed.
    for gamma in [0., 1.] {
        let adjusted = sample(SAND, true, gamma)?;
        for (raw, actual) in wet_sand.into_iter().zip(adjusted) {
            let expected = 255. * (f32::from(raw) / 255.).powf(1.5 - gamma);
            assert!((f32::from(actual) - expected).abs() <= 1.);
        }
    }
    let mut measured = false;
    for channel in 0..3 {
        let dry = f32::from(dry_sand[channel]) - f32::from(dry_stone[channel]);
        let wet = f32::from(wet_sand[channel]) - f32::from(wet_stone[channel]);
        if dry.abs() > 25. {
            let alpha = 1. - wet / dry;
            // TextureWaterFX texels carry alpha 146..196 (0.57..0.77), animated per tick.
            assert!(
                (0.50..0.70).contains(&alpha),
                "effective water alpha {alpha}, dry {dry_sand:?}/{dry_stone:?}, wet {wet_sand:?}/{wet_stone:?}"
            );
            measured = true;
        }
    }
    assert!(measured);
    renderer.clear_world()?;
    Ok(())
}
fn check_ui_and_sky(renderer: &mut BtaRenderer, assets: &PreparedAssets) -> Result<()> {
    use bta_render::{FrameWorld, UiSprite};
    let frame = Frame::default();
    assert_eq!(
        renderer.measure_text("i §aW", 2.),
        2. * (assets.font.advance('i') + 4. + assets.font.advance('W'))
    );
    let gui = &assets.gui_sprites;
    assert!(gui.title_backgrounds.len() >= 33);
    renderer.set_title_backdrop(32)?;
    assert!(
        renderer
            .set_title_backdrop(gui.title_backgrounds.len())
            .is_err()
    );
    let mut ui = UiDrawList::new();
    ui.sprite(UiSprite::TitleBackdrop, 0., 0., 1280., 720., [255; 4]);
    renderer.render_frame(&frame, &ui)?;
    let photo = renderer.capture_offscreen_rgba()?.2;
    renderer.set_title_backdrop(0)?;
    renderer.render_frame(&frame, &ui)?;
    assert!(differing_pixels(&photo, &renderer.capture_offscreen_rgba()?.2) > 10000);
    ui.clear();
    let gray = [36, 54, 78, 255];
    ui.rect([0., 0., 1280., 720.], gray);
    ui.nine_slice(
        UiSprite::Button,
        [20., 20., 430., 50.],
        [2., 2., 2., 3.],
        1.,
        [255; 4],
    );
    let cross = &gui.crosshair;
    assert_eq!(cross.width, cross.height);
    ui.crosshair_inverted(2., 80., cross.width as f32);
    renderer.render_frame(&frame, &ui)?;
    let (_, _, pixels) = renderer.capture_offscreen_rgba()?;
    let pixel = |x: usize, y: usize| &pixels[4 * (y * 1280 + x)..4 * (y * 1280 + x) + 4];
    // The second tile's first interior texel, then the bottom-right border.
    for (x, y, u, v) in [(218, 22, 2, 2), (449, 69, 199, 19)] {
        let i = 4 * (v * 200 + u);
        assert_eq!(pixel(x, y), &gui.button.rgba[i..i + 4]);
    }
    for (i, src) in cross.rgba.as_chunks::<4>().0.iter().enumerate() {
        let result = pixel(2 + i % cross.width as usize, 80 + i / cross.width as usize);
        if src[3] == 0 {
            assert_eq!(result, gray);
        }
        if *src == [255; 4] {
            assert_eq!(result, &[219, 201, 177, 255]);
        }
    }
    let mut frame = frame;
    frame.camera.forward = Vec3::Y;
    let night = bta_world::AtmosphereState {
        celestial_angle: 0.5,
        sky_color: [0.; 3],
        fog_color: [0.; 3],
        sunrise_sunset_color: None,
        star_brightness: 1.,
        cloud_offset: [0.; 2],
        cloud_height: -500.,
    };
    frame.world = FrameWorld {
        atmosphere: Some(night),
        show_hand: false,
        ..Default::default()
    };
    ui.clear();
    renderer.render_frame(&frame, &ui)?;
    let stars = renderer.capture_offscreen_rgba()?.2;
    frame.world.atmosphere.as_mut().unwrap().star_brightness = 0.;
    renderer.render_frame(&frame, &ui)?;
    assert!(differing_pixels(&stars, &renderer.capture_offscreen_rgba()?.2) > 100);
    Ok(())
}

fn capture_parity(
    renderer: &mut BtaRenderer,
    world: &World,
    assets: &PreparedAssets,
    view: &Frame,
) -> Result<()> {
    use bta_render::{FrameWorld, UiSprite};
    use bta_world::{
        BlockPos,
        entities::{Entities, EntityKind, MobKind},
        ids::{GRASS, TORCH_COAL},
    };
    let mut frame = view.clone();
    frame.world.season.time = 9800;
    frame.camera.forward = Vec3::new(-0.95, 0.03, -0.31).normalize();
    let mut hud = UiDrawList::new();
    hud.text_shadow([8., 8.], "Better than Adventure! §e8.0.1", 2., [255; 4]);
    hud.sprite(UiSprite::Hotbar, 458., 676., 364., 44., [255; 4]);
    hud.sprite(UiSprite::HotbarSelection, 456., 674., 48., 48., [255; 4]);
    let grass = assets.visuals.get(GRASS as usize, 0);
    hud.iso_block_icon(
        grass.side_layers[1],
        grass.side_layers[2],
        grass.side_layers[5],
        [129, 175, 89, 255],
        [255; 4],
        bta_render::SlotRect {
            x: 505.,
            y: 682.,
            size: 31.,
        },
    );
    let torch = renderer.item_icon_layer(TORCH_COAL);
    assert!(torch > 0 && !assets.item_is_render_3d(TORCH_COAL));
    hud.atlas_icon([464., 680., 32., 32.], torch);
    hud.crosshair_inverted(628., 348., 24.);
    frame.world = FrameWorld {
        show_hand: true,
        held_item_id: Some(TORCH_COAL),
        source: Some(world),
        ..frame.world
    };
    renderer.render_frame(&frame, &hud)?;
    let torch_image = renderer.capture_offscreen_rgba()?.2;
    renderer.capture_screenshot_png(Path::new("/tmp/bta_parity_overworld.png"))?;
    let mut times = Vec::new();
    for _ in 0..30 {
        times.push(renderer.render_frame(&frame, &hud)?.frame_time_ms);
    }
    times.sort_by(f64::total_cmp);
    println!(
        "Parity seed 12345 with HUD and held torch, 1280x720 GPU-completed: median {:.3} ms, p95 {:.3} ms",
        0.5 * (times[14] + times[15]),
        times[28]
    );
    frame.world.show_hand = false;
    renderer.render_frame(&frame, &hud)?;
    let no_hand = renderer.capture_offscreen_rgba()?.2;
    assert!(differing_pixels(&torch_image, &no_hand) > 100);

    // Choose three nearby grass columns along the actual generated birch shoreline.
    let aim = view.camera.camera_pos + view.camera.forward.as_dvec3() * 23.;
    let surface = |x, z| {
        let y = world.height(x, z)?;
        (world.block(BlockPos { x, y: y - 1, z }) == GRASS).then_some(y)
    };
    let (x, y, z) = (-10i32..=10)
        .flat_map(|dx| (-10i32..=10).map(move |dz| (dx, dz)))
        .filter_map(|(dx, dz)| {
            let (x, z) = (aim.x as i32 + dx, aim.z as i32 + dz);
            let y = surface(x, z)?;
            ([-2, 2]
                .iter()
                .all(|v| surface(x + v, z).is_some_and(|h| (h - y).abs() <= 1))
                && (1..=6).all(|dz| world.height(x, z + dz).is_some_and(|h| h <= y + 1)))
            .then_some((dx * dx + dz * dz, x, y, z))
        })
        .min()
        .map(|(_, x, y, z)| (x, y, z))
        .context("no grass for shoreline mobs")?;
    let mut entities = Entities::default();
    for (dx, kind) in [(-2, MobKind::Pig), (0, MobKind::Sheep), (2, MobKind::Cow)] {
        let pos = DVec3::new(
            f64::from(x + dx) + 0.5,
            f64::from(surface(x + dx, z).unwrap()),
            f64::from(z) + 0.5,
        );
        entities.spawn(EntityKind::Passive(kind), pos, DVec3::ZERO);
    }
    frame.world.season.time = 6000;
    frame.camera.camera_pos =
        DVec3::new(f64::from(x) + 0.3, f64::from(y) + 2.1, f64::from(z) + 6.5);
    frame.camera.forward = Vec3::new(0., -0.20, -1.).normalize();
    frame.world.entities = entities
        .render_states()
        .cloned()
        .map(|e| e.map_kind(bta_render::EntityAppearance::from))
        .collect();
    for (i, e) in frame.world.entities.iter_mut().enumerate() {
        e.body_yaw = [30., -12., -36.][i];
        e.head_yaw = e.body_yaw + 12.;
    }
    frame.world.show_hand = true;
    frame.world.held_item_id = None;
    let empty = UiDrawList::new();
    renderer.render_frame(&frame, &empty)?;
    renderer.capture_screenshot_png(Path::new("/tmp/bta_parity_mobs_hand.png"))?;
    let with_arm = renderer.capture_offscreen_rgba()?.2;
    frame.world.show_hand = false;
    renderer.render_frame(&frame, &empty)?;
    let without_arm = renderer.capture_offscreen_rgba()?.2;
    assert!(differing_pixels(&with_arm, &without_arm) > 100);
    // Exercise each hostile's GPU model, lightmap lookup and walking pose
    // at the same position so terrain and camera cannot account for differences.
    use bta_world::entities::{EntityRenderState, HostileKind};
    let position = frame.world.entities[1].position;
    frame.world.entities.clear();
    renderer.render_frame(&frame, &empty)?;
    let terrain = renderer.capture_offscreen_rgba()?.2;
    let state = |kind| EntityRenderState {
        id: 1,
        kind,
        position,
        yaw: 0.,
        body_yaw: 0.,
        head_yaw: 12.,
        head_pitch: 8.,
        limb_swing: 0.,
        limb_swing_amount: 0.8,
        hurt_ticks: 0,
        chicken_flap: [0.; 2],
    };
    for kind in [
        HostileKind::Zombie,
        HostileKind::Skeleton,
        HostileKind::Creeper,
    ] {
        frame.world.entities = vec![state(bta_render::EntityAppearance::Hostile(kind))];
        renderer.render_frame(&frame, &empty)?;
        let standing = renderer.capture_offscreen_rgba()?.2;
        assert!(differing_pixels(&terrain, &standing) > 300);
        frame.world.entities[0].limb_swing = 4.;
        renderer.render_frame(&frame, &empty)?;
        assert!(differing_pixels(&standing, &renderer.capture_offscreen_rgba()?.2) > 50);
    }
    frame.world.entities.clear();
    frame
        .world
        .entities
        .push(state(bta_render::EntityAppearance::Passive(
            MobKind::Chicken,
        )));
    renderer.render_frame(&frame, &empty)?;
    let chicken_rest = renderer.capture_offscreen_rgba()?.2;
    frame.world.entities[0].chicken_flap = [1.0, 1.0];
    renderer.render_frame(&frame, &empty)?;
    let chicken_flapping = renderer.capture_offscreen_rgba()?.2;
    assert!(differing_pixels(&chicken_rest, &chicken_flapping) > 20);
    frame.world.entities.clear();
    frame.world.entities.push(EntityRenderState {
        id: 1,
        kind: bta_render::EntityAppearance::Spider,
        position,
        yaw: 0.,
        body_yaw: 0.,
        head_yaw: 0.,
        head_pitch: 0.,
        limb_swing: 0.,
        limb_swing_amount: 0.,
        hurt_ticks: 0,
        chicken_flap: [0.; 2],
    });
    renderer.render_frame(&frame, &empty)?;
    assert!(differing_pixels(&terrain, &renderer.capture_offscreen_rgba()?.2) > 300);
    frame.world.entities.clear();
    frame.world.show_hand = true;
    frame.world.held_item_id = Some(GRASS);
    renderer.render_frame(&frame, &empty)?;
    assert!(differing_pixels(&terrain, &renderer.capture_offscreen_rgba()?.2) > 300);
    Ok(())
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
    check_ui_and_sky(&mut renderer, &assets)?;
    check_water(&mut renderer, &blocks)?;
    check_material_masks(&mut renderer, &assets, &blocks)?;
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
    renderer.flush_all_meshes(&mut world, frame.camera.camera_pos)?;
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
    capture_parity(&mut renderer, &world, &assets, &frame)?;
    let cfg = RendererConfig {
        smooth_lighting: false,
        colorized_lightmap: false,
        gpu_culling: false,
        vertical_fov_radians: Some(65f32.to_radians()),
        mesh_options: bta_render::MeshOptions {
            greedy_meshing: false,
        },
        ..Default::default()
    };
    renderer.update_config(cfg);
    renderer.flush_all_meshes(&mut world, frame.camera.camera_pos)?;
    assert!(!renderer.render_frame(&frame, &ui)?.using_gpu_culling);
    assert!(differing_pixels(&rgba, &renderer.capture_offscreen_rgba()?.2) > 10000);
    renderer.update_config(RendererConfig::default());
    renderer.flush_all_meshes(&mut world, frame.camera.camera_pos)?;
    renderer.render_frame(&frame, &ui)?;
    assert!(differing_pixels(&rgba, &renderer.capture_offscreen_rgba()?.2) < 100);
    // A queued snapshot may complete after a second edit. The final render must
    // agree with a fresh mesh of the same world. Also exercise eviction/re-entry.
    let edit = bta_world::BlockPos {
        x: frame.camera.camera_pos.x as i32,
        y: frame.camera.camera_pos.y as i32,
        z: frame.camera.camera_pos.z as i32 - 4,
    };
    assert!(world.set_block(edit, bta_world::ids::STONE, 0));
    renderer.sync_world(&mut world, frame.camera.camera_pos)?;
    assert!(world.set_block(edit, bta_world::ids::GLASS, 0));
    renderer.flush_all_meshes(&mut world, frame.camera.camera_pos)?;
    renderer.render_frame(&frame, &ui)?;
    let latest = renderer.capture_offscreen_rgba()?.2;
    renderer.flush_all_meshes(&mut world, frame.camera.camera_pos + DVec3::X * 2048.)?;
    assert_eq!(renderer.render_frame(&frame, &ui)?.resident_sections, 0);
    renderer.flush_all_meshes(&mut world, frame.camera.camera_pos)?;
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
    let saves =
        PathBuf::from(std::env::var_os("HOME").context("HOME is required to locate Prism saves")?)
            .join(".local/share/PrismLauncher/instances/bta.v8.0.1.mmc/minecraft/saves");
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
    renderer.flush_all_meshes(&mut prism, frame.camera.camera_pos)?;
    let stats = renderer.render_frame(&frame, &ui)?;
    println!(
        "Prism {}: {} drawn quads at {:?}",
        src.display(),
        stats.drawn_quads,
        frame.camera.camera_pos
    );
    check_pixels(&renderer, &sky, "bta_test_prism.png", false)?;
    // Use the save's dimension cloud height and biome sky at this camera.
    let mut sim = bta_world::Sim::with_registry(prism, Arc::new(assets.registry.clone()))?;
    sim.player.position = frame.camera.camera_pos - DVec3::Y * 1.62;
    sim.seasons = frame.world.season;
    let mut prism_view = frame.clone();
    prism_view.camera.forward = Vec3::new(-0.2, 0.14, -1.).normalize();
    prism_view.world = bta_render::FrameWorld {
        show_hand: false,
        ..bta_render::FrameWorld::from_sim(&sim, 12, 0.)
    };
    renderer.render_frame(&prism_view, &ui)?;
    renderer.capture_screenshot_png(Path::new("/tmp/bta_parity_prism.png"))?;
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
    sim.player.position = frame.camera.camera_pos + DVec3::X * 2048.;
    let unloaded = sim.unload_chunks_outside_radius(0)?;
    assert!(!unloaded.is_empty());
    renderer.evict_sections(&unloaded);
    let stats = renderer.render_frame(&frame, &ui)?;
    assert_eq!(stats.resident_sections, 0);
    assert_eq!(stats.drawn_quads, 0);
    Ok(())
}
