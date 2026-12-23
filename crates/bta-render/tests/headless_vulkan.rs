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

#[cfg(unix)]
#[test]
#[ignore = "slow headless Vulkan GPU test; run with --ignored or gate.py --parity"]
fn pack_block_poses_draw_in_the_gui_and_third_person() -> Result<()> {
    let Some(cache) = paths::current_cache_dir(&paths::version_root()) else {
        return Ok(());
    };
    let temp =
        TempSave(std::env::temp_dir().join(format!("bta-pack-poses-{}", std::process::id())));
    let pack = temp.0.join("pack");
    let models = pack.join("assets/minecraft/models/block");
    fs::create_dir_all(&models)?;
    fs::write(pack.join("pack.txt"), "Synthetic pose fixture\n")?;
    fs::write(
        models.join("stone.json"),
        r#"{
            "parent":"minecraft:block/cube_all",
            "textures":{"all":"minecraft:block/stone"},
            "display":{
                "gui":{"translation":[12,0,0],"rotation":[21,144,-18],"scale":[0.8,1,0.6]},
                "thirdperson_righthand":{"translation":[-3,7,5],"rotation":[31,-46,67],"scale":[1.1,0.7,0.3]},
                "thirdperson_lefthand":{"translation":[5,2,-4],"rotation":[-19,55,24],"scale":[0.8,1.35,0.6]}
            }
        }"#,
    )?;
    let base = temp.0.join("base");
    std::os::unix::fs::symlink(cache, &base)?;
    let pack = bta_assets::packs::AssetPack::open(&pack).context("open synthetic pose pack")?;
    let overlay = bta_assets::packs::overlay_cache(&base, &[&pack])?;
    let assets = Arc::new(PreparedAssets::load(&overlay)?);
    let cfg = RendererConfig {
        width: 160,
        height: 128,
        ..Default::default()
    };
    let mut renderer = BtaRenderer::new_headless(assets.clone(), cfg)?;
    let mut ui = UiDrawList::new();
    ui.rect([0., 0., 160., 128.], [0, 0, 0, 255]);
    let slot = bta_render::SlotRect {
        x: 28.,
        y: 34.,
        size: 32.,
    };
    assert!(ui.iso_block_model(&assets, 1, 0, [255; 4], [255; 4], slot));
    renderer.render_frame(&Frame::default(), &ui)?;
    let (_, _, gui) = renderer.capture_offscreen_rgba()?;
    let lit: Vec<_> = gui
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter_map(|(i, rgba)| (rgba[0] > 20).then_some(i % 160))
        .collect();
    assert!(lit.len() > 100);
    assert!(lit.iter().copied().min().unwrap() > 40);

    let mut frame = Frame::default();
    frame.camera.camera_pos = DVec3::new(3., 2.1, -3.);
    frame.camera.forward = Vec3::new(-3., -1.1, 3.).normalize();
    frame.effects.third_person_player = Some(bta_render::PlayerModel::default());
    for left in [false, true] {
        frame.effects.player_skin.left_handed = left;
        frame.world.held_item_id = None;
        renderer.render_frame(&frame, &UiDrawList::new())?;
        let (_, _, empty_hands) = renderer.capture_offscreen_rgba()?;
        frame.world.held_item_id = Some(1);
        renderer.render_frame(&frame, &UiDrawList::new())?;
        let (_, _, posed) = renderer.capture_offscreen_rgba()?;
        assert!(differing_pixels(&empty_hands, &posed) > 20, "hand {left}");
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
                ..Default::default()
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
    // The outer water sides sit just inside the block and overlap at corners.
    for (x, z) in [
        (-0.0001, 0.0001),
        (0.0001, -0.0001),
        (2.0001, 0.9999),
        (1.9999, 1.0001),
    ] {
        assert!(
            m.custom_translucent
                .iter()
                .any(|v| { (v.pos[0] - x).abs() < 1e-6 && (v.pos[2] - z).abs() < 1e-6 })
        );
    }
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
        for q in m
            .quads
            .iter()
            .chain(&m.cutout_quads)
            .chain(&m.translucent_quads)
        {
            let f = q.unpack();
            assert!(u32::from(f.layer) < assets.atlas.layers && f.direction < 6);
        }
        for v in m.custom_vertices() {
            assert!(
                v.pos.iter().chain(&v.uv).all(|f| f.is_finite())
                    && v.tex_layer < assets.atlas.layers
            );
        }
    }
}

fn check_mob_fire(renderer: &mut BtaRenderer) -> Result<()> {
    use bta_render::EntityAppearance as Appearance;
    use bta_world::entities::{Entities, MobSpecies, WorldEntityKind};

    let mut frame = Frame::default();
    frame.effects.entity_shadows = false;
    let ui = UiDrawList::new();
    for distance in [4., 48.] {
        for species in [
            MobSpecies::Zombie,
            MobSpecies::Skeleton,
            MobSpecies::ArmoredZombie,
            MobSpecies::ZombiePigman,
            MobSpecies::Giant,
            MobSpecies::Snowman,
        ] {
            let p = species.properties();
            let pos = DVec3::new(0., -0.5 * f64::from(p.height), -distance);
            let mut mobs = Entities::default();
            mobs.spawn_extended(WorldEntityKind::Mob(species), pos, DVec3::ZERO);
            let pose = if let Some(e) = mobs.interpolated_hostiles(0.).next() {
                e.map_kind(Appearance::Hostile)
            } else {
                mobs.interpolated_extras(0.)
                    .next()
                    .unwrap()
                    .pose
                    .map_kind(|_| match species {
                        MobSpecies::ArmoredZombie => Appearance::ArmoredZombie,
                        MobSpecies::ZombiePigman => Appearance::ZombiePigman,
                        MobSpecies::Giant => Appearance::Giant,
                        MobSpecies::Snowman => Appearance::Snowman,
                        _ => unreachable!(),
                    })
            };
            assert!(distance < f64::from(pose.render_radius));
            frame.world.entities = vec![pose];
            renderer.render_frame(&frame, &ui)?;
            let cold = renderer.capture_offscreen_rgba()?.2;
            frame.world.entities[0].fire_size = Some([p.width, p.height]);
            renderer.render_frame(&frame, &ui)?;
            let hot = renderer.capture_offscreen_rgba()?.2;
            assert!(
                differing_pixels(&cold, &hot) > 0,
                "{species:?} at {distance}"
            );
        }
    }
    Ok(())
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
            let m = f32::from(mask[i]) / 255.;
            // Nethercoal has binary emission. Both samples retain the same south normal.
            assert!(matches!(emit[i], 0 | 255));
            let light = lightmap[usize::from(face.light[0] | (emit[i] & 15))];
            for c in 0..3 {
                let tinted =
                    f32::from(pixels[4 * i + c]) * (1. - m + m * f32::from(tint[c]) / 255.);
                let expected = tinted * 0.782958 * f32::from(light[c]) / 255.;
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
        light_sample: position + glam::DVec3::Y * 1.188,
        yaw: 0.,
        body_yaw: 0.,
        head_yaw: 12.,
        head_pitch: 8.,
        age_ticks: 0.,
        limb_swing: 0.,
        limb_swing_amount: 0.8,
        hurt_ticks: 0,
        fire_size: None,
        death_time: 0.,
        render_radius: 64.,
        skin_variant: 0,
        chicken_flap: [0.; 2],
        fade_alpha: 1.,
        swelling: 0.,
        charged: false,
        nocked: false,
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
        light_sample: position + glam::DVec3::Y * 0.594,
        yaw: 0.,
        body_yaw: 0.,
        head_yaw: 0.,
        head_pitch: 0.,
        age_ticks: 0.,
        limb_swing: 0.,
        limb_swing_amount: 0.,
        hurt_ticks: 0,
        fire_size: None,
        death_time: 0.,
        render_radius: 64.,
        skin_variant: 0,
        chicken_flap: [0.; 2],
        fade_alpha: 1.,
        swelling: 0.,
        charged: false,
        nocked: false,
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
#[ignore = "slow headless Vulkan GPU test; run with --ignored or gate.py --parity"]
fn vulkan_world_quality_filters_and_tint() -> Result<()> {
    {
        use bta_assets::models::LeavesQuality::{Fancy, Fast, Smart};
        use bta_world::{ChunkData, ChunkSection};
        if paths::current_cache_dir(&paths::version_root()).is_none() {
            return Ok(());
        }
        let assets = Arc::new(PreparedAssets::load_default()?);
        let table = BlockTable::from_registry(&assets.registry);
        let mut cfg = RendererConfig {
            width: 320,
            height: 200,
            ..Default::default()
        };
        let mut renderer = BtaRenderer::new_headless(assets.clone(), cfg.clone())?;
        let mut world = World::new(7, WorldType::Flat);
        world.blocks = table;
        let mut chunk = ChunkData::default();
        let mut section = ChunkSection::new(0);
        section.sky_light.fill(255);
        for z in 2..10 {
            for x in 3..13 {
                for y in 5..9 {
                    section.set_block(x, y, z, 290);
                }
            }
        }
        chunk.sections[0] = Some(Box::new(section));
        world.insert_chunk(chunk, false);
        let frame = Frame {
            camera: FrameCamera {
                camera_pos: DVec3::new(8., 7., 13.),
                forward: Vec3::NEG_Z,
                ..Default::default()
            },
            ..Default::default()
        };
        let ui = UiDrawList::new();
        let mut shots = Vec::new();
        for quality in [Fast, Smart, Fancy] {
            cfg.mesh_options.leaves_quality = quality;
            renderer.update_config(cfg.clone());
            renderer.flush_all_meshes(&mut world, frame.camera.camera_pos)?;
            renderer.render_frame(&frame, &ui)?;
            shots.push(renderer.capture_offscreen_rgba()?.2);
        }
        assert!(differing_pixels(&shots[0], &shots[2]) > 100);
        assert!(differing_pixels(&shots[1], &shots[2]) > 100);
        for id in 290..=300 {
            let fast = assets.visuals.for_quality(id, 0, Fast, false);
            assert!(
                fast.side_layers
                    .iter()
                    .all(|&layer| !assets.atlas.layer_has_alpha[layer as usize]),
                "Fast leaf block {id} has a transparent texture"
            );
        }
        let smart = assets.visuals.for_quality(290, 0, Smart, false);
        assert_eq!(assets.visuals.model(smart).unwrap().elements.len(), 2);
        assert_eq!(
            assets.visuals.for_quality(290, 0, Smart, true),
            assets.visuals.for_quality(290, 0, Fancy, true)
        );
        let mut world = World::new(0, WorldType::Flat);
        world.blocks = BlockTable::from_registry(&assets.registry);
        let mut chunk = ChunkData::default();
        let mut section = ChunkSection::new(0);
        section.sky_light.fill(255);
        for x in 1..15 {
            for z in 1..15 {
                for y in [7, 10] {
                    section.set_block(x, y, z, bta_world::ids::FLUID_WATER_STILL);
                }
            }
        }
        chunk.sections[0] = Some(Box::new(section));
        world.insert_chunk(chunk, false);
        let frame = Frame {
            camera: FrameCamera {
                camera_pos: DVec3::new(8., 14., 8.),
                forward: Vec3::NEG_Y,
                ..Default::default()
            },
            ..Default::default()
        };
        renderer.clear_world()?;
        renderer.flush_all_meshes(&mut world, frame.camera.camera_pos)?;
        renderer.render_frame(&frame, &ui)?;
        let checked = renderer.capture_offscreen_rgba()?.2;
        cfg.transparency_depth_check = false;
        renderer.update_config(cfg);
        renderer.render_frame(&frame, &ui)?;
        assert!(differing_pixels(&checked, &renderer.capture_offscreen_rgba()?.2) > 100);
    }
    {
        if paths::current_cache_dir(&paths::version_root()).is_none() {
            return Ok(());
        }
        let assets = Arc::new(PreparedAssets::load_default()?);
        let mut cfg = RendererConfig::default();
        let mut renderer = BtaRenderer::new_headless(assets, cfg.clone())?;
        let ui = UiDrawList::new();
        let mut frame = Frame::default();
        frame.camera.camera_pos = DVec3::new(0.5, 10.5, 3.);
        frame.world.show_hand = true;
        frame.world.selected_bounds = Some([0., 0., 0., 1., 1., 1.]);
        frame.world.selection = Some(bta_world::physics::RaycastHit {
            pos: bta_world::BlockPos { x: 0, y: 10, z: 0 },
            face: bta_world::Direction::South,
            distance: 2.,
        });
        let mut renders = Vec::new();
        for v in [0., 0.01, 0.25, 1.] {
            frame.effects.outline_visibility = v;
            renderer.render_frame(&frame, &ui)?;
            renders.push(renderer.capture_offscreen_rgba()?.2);
        }
        assert_eq!(differing_pixels(&renders[0], &renders[1]), 0);
        let thin = differing_pixels(&renders[0], &renders[2]);
        let thick = differing_pixels(&renders[0], &renders[3]);
        assert!(
            thin > 0 && thick > thin * 2,
            "outline pixels {thin}/{thick}"
        );
        // An incomplete sample must never produce a one-frame full cube.
        frame.world.selected_bounds = None;
        renderer.render_frame(&frame, &ui)?;
        assert_eq!(
            differing_pixels(&renders[0], &renderer.capture_offscreen_rgba()?.2),
            0
        );
        frame.world.selected_bounds = Some([0., 0., 0., 1., 1., 1.]);
        let mut world = World::new(0, WorldType::Flat);
        world.ensure_chunks([
            ChunkPos { x: 0, z: 0 },
            ChunkPos { x: 0, z: 1 },
            ChunkPos { x: 0, z: 2 },
        ])?;
        frame.camera.camera_pos = DVec3::new(8., 8., 8.);
        renderer.flush_all_meshes(&mut world, frame.camera.camera_pos)?;
        for gpu in [false, true] {
            cfg.gpu_culling = gpu;
            cfg.frustum_culling = true;
            renderer.update_config(cfg.clone());
            renderer.render_frame(&frame, &ui)?;
            let culled = renderer.drawn_counts().sections;
            cfg.frustum_culling = false;
            renderer.update_config(cfg.clone());
            renderer.render_frame(&frame, &ui)?;
            let unculled = renderer.drawn_counts().sections;
            assert!(unculled > culled, "GPU culling {gpu}: {culled}/{unculled}");
        }
    }
    {
        if paths::current_cache_dir(&paths::version_root()).is_none() {
            return Ok(());
        }
        let assets = Arc::new(PreparedAssets::load_default()?);
        let mut config = RendererConfig {
            width: 400,
            height: 250,
            clouds: false,
            ..Default::default()
        };
        let mut renderer = BtaRenderer::new_headless(assets, config.clone())?;
        let mut world = World::new(0, WorldType::OverworldDefault);
        world.insert_chunk(
            bta_world::ChunkData {
                temperature_map: [0.; 256],
                ..Default::default()
            },
            false,
        );
        let mut f = Frame::default();
        f.world.source = Some(&world);
        f.camera.camera_pos = DVec3::new(8., 90., 8.);
        f.camera.forward = Vec3::new(0., 0.6, -1.).normalize();
        let ui = UiDrawList::new();
        for (time, expected) in [(6000, false), (18000, true)] {
            f.world.season = bta_world::SeasonState::new(time);
            config.aurora = false;
            renderer.update_config(config.clone());
            renderer.render_frame(&f, &ui)?;
            let disabled = renderer.capture_offscreen_rgba()?.2;
            config.aurora = true;
            renderer.update_config(config.clone());
            renderer.render_frame(&f, &ui)?;
            let enabled = renderer.capture_offscreen_rgba()?.2;
            let difference = differing_pixels(&disabled, &enabled);
            assert_eq!(
                difference > 100,
                expected,
                "{time}: {difference} differing pixels"
            );
        }
    }
    {
        if paths::current_cache_dir(&paths::version_root()).is_none() {
            return Ok(());
        }
        let assets = Arc::new(PreparedAssets::load_default()?);
        let (width, height) = (192, 128);
        let base = RendererConfig {
            width,
            height,
            ..Default::default()
        };
        let mut renderer = BtaRenderer::new_headless(assets, base.clone())?;
        let mut world = World::new(1, WorldType::Flat);
        world.ensure_chunk(ChunkPos::default())?;
        let frame = Frame {
            camera: FrameCamera {
                camera_pos: DVec3::new(8., 14., 13.),
                forward: Vec3::new(0., -0.4, -1.).normalize(),
                ..Default::default()
            },
            effects: bta_render::FrameEffects {
                post_processing: bta_render::PostProcessing {
                    // Exercise the sampling branch without shifting across a source texel.
                    heat_haze: 0.0001,
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        };
        renderer.flush_all_meshes(&mut world, frame.camera.camera_pos)?;
        for step in [16, 8, 4, 2] {
            renderer.update_config(RendererConfig {
                render_scale: 1. / step as f32,
                ..base.clone()
            });
            renderer.render_frame(&frame, &UiDrawList::new())?;
            let (_, _, rgba) = renderer.capture_offscreen_rgba()?;
            let pixel = |x, y| &rgba[4 * (y * width as usize + x)..][..4];
            assert!(rgba.as_chunks::<4>().0.iter().any(|p| p != pixel(0, 0)));
            for y in 0..height as usize {
                for x in 0..width as usize {
                    assert_eq!(
                        pixel(x, y),
                        pixel(x / step * step, y / step * step),
                        "{step} at ({x}, {y})"
                    );
                }
            }
        }
    }
    {
        use bta_render::PostProcessing;
        if paths::current_cache_dir(&paths::version_root()).is_none() {
            return Ok(());
        }
        let assets = Arc::new(PreparedAssets::load_default()?);
        let (width, height) = (480, 270);
        let mut renderer = BtaRenderer::new_headless(
            assets,
            RendererConfig {
                width,
                height,
                clouds: false,
                ..Default::default()
            },
        )?;
        let mut frame = Frame::default();
        frame.camera.forward = Vec3::new(0.0, 0.7, -1.0).normalize();
        frame.world.atmosphere = Some(bta_world::AtmosphereState {
            celestial_angle: 0.5,
            sky_color: [0.14, 0.24, 0.38],
            fog_color: [0.14, 0.24, 0.38],
            sunrise_sunset_color: None,
            star_brightness: 1.0,
            cloud_offset: [0.; 2],
            cloud_height: -500.,
        });
        let mut ui = UiDrawList::new();
        ui.rect([3.0, 3.0, 16.0, 16.0], [235, 43, 28, 255]);
        renderer.render_frame(&frame, &ui)?;
        let baseline = renderer.capture_offscreen_rgba()?.2;
        for filters in [
            PostProcessing {
                fxaa: true,
                ..Default::default()
            },
            PostProcessing {
                bloom: 1,
                ..Default::default()
            },
            PostProcessing {
                bloom: 2,
                ..Default::default()
            },
            PostProcessing {
                heat_haze: 12.0,
                time: 3.0,
                ..Default::default()
            },
            PostProcessing {
                saturation: -0.5,
                channels: [0.2, 0.0, 0.0],
                ..Default::default()
            },
        ] {
            frame.effects.post_processing = filters;
            renderer.render_frame(&frame, &ui)?;
            let pixels = renderer.capture_offscreen_rgba()?.2;
            assert_ne!(baseline, pixels, "{filters:?} did not change the world");
            let hud = (7 * width as usize + 7) * 4;
            assert_eq!(baseline[hud..hud + 4], pixels[hud..hud + 4]);
        }
        // Gamma is applied to the blended menu, even when it fully covers the world.
        ui.clear();
        ui.rect([0., 0., width as f32, height as f32], [32, 64, 128, 255]);
        ui.rect([0., 0., 16., 16.], [128, 160, 224, 128]);
        frame.effects.post_processing = PostProcessing::default();
        renderer.render_frame(&frame, &ui)?;
        let baseline = renderer.capture_offscreen_rgba()?.2;
        for gamma in [0., 1.] {
            frame.effects.display_gamma = gamma;
            renderer.render_frame(&frame, &ui)?;
            let corrected = renderer.capture_offscreen_rgba()?.2;
            for (raw, actual) in baseline[..3].iter().zip(&corrected[..3]) {
                let expected = (255. * (f32::from(*raw) / 255.).powf(1.5 - gamma)).round() as u8;
                assert!(
                    actual.abs_diff(expected) <= 1,
                    "gamma {gamma}: {actual} vs {expected}"
                );
            }
        }
    }
    {
        use bta_render::mesher::particle_block_color;
        use bta_world::{BlockPos, SeasonState, World, WorldType};

        if paths::current_cache_dir(&paths::version_root()).is_none() {
            return Ok(());
        }
        let assets = PreparedAssets::load_default()?;
        let mut world = World::new(12345, WorldType::OverworldDefault);
        let pos = BlockPos { x: 8, y: 64, z: 8 };
        world.ensure_chunk(pos.chunk())?;
        let summer = SeasonState::new(21 * 24000);
        let winter = SeasonState::new(49 * 24000);
        let tint = |id, season| particle_block_color(&assets, &world, season, pos, id, 0, true);
        for id in [290, 320, 321] {
            let summer_faces = tint(id, summer);
            assert_ne!(summer_faces[0], 0xffffff, "block {id}");
            assert_ne!(summer_faces, tint(id, winter), "block {id}");
            assert!(summer_faces.iter().all(|&rgb| rgb == summer_faces[0]));
        }
        let grass = tint(200, summer);
        assert_eq!(grass[0], 0xffffff);
        assert!(grass[1..].iter().all(|&rgb| rgb != 0xffffff));
        assert_eq!(tint(1, summer), [0xffffff; 6]);
    }
    Ok(())
}
#[test]
#[ignore = "slow headless Vulkan GPU test; run with --ignored or gate.py --parity"]
fn vulkan_ui_fonts_tooltips_and_signs() -> Result<()> {
    {
        if paths::current_cache_dir(&paths::version_root()).is_none() {
            return Ok(());
        }
        let assets = Arc::new(PreparedAssets::load_default()?);
        let styles = &assets.gui_sprites.tooltip_styles;
        assert_eq!(styles.len(), 17);
        let mut renderer = BtaRenderer::new_headless(assets.clone(), RendererConfig::default())?;
        let mut ui = UiDrawList::new();
        ui.rect([0., 0., 1280., 720.], [36, 54, 78, 255]);
        for (i, style) in styles.iter().enumerate() {
            let x = 10. + (i % 8) as f32 * 120.;
            let y = 10. + (i / 8) as f32 * 60.;
            ui.tooltip_background(i, style, [x, y, 88., 30.], 1.);
        }
        renderer.render_frame(&Frame::default(), &ui)?;
        let (width, _, pixels) = renderer.capture_offscreen_rgba()?;
        let mut boxes = BTreeSet::new();
        for (i, style) in styles.iter().enumerate() {
            let x = 10 + i % 8 * 120;
            let y = 10 + i / 8 * 60;
            if style.id == "crt" {
                let pixel = |x, y| {
                    let start = 4 * (y * width as usize + x);
                    &pixels[start..start + 4]
                };
                // Native CRT inner is solid. Border texel (1, 1) sits two pixels
                // outside the inner rectangle because this style pads left/top by 3.
                assert_eq!(pixel(x + 40, y + 15), &style.inner.rgba[..4]);
                let texel = 4 * (style.border.width as usize + 1);
                assert_eq!(pixel(x - 2, y - 2), &style.border.rgba[texel..texel + 4]);
            }
            let mut image = Vec::new();
            for row in y - 4..y + 37 {
                let start = 4 * (row * width as usize + x - 4);
                image.extend_from_slice(&pixels[start..start + 4 * 96]);
            }
            assert!(
                boxes.insert(image),
                "duplicate tooltip render for {}",
                style.id
            );
        }
        assert_eq!(styles[0].id, "default");
        assert_eq!(styles[0].padding, [0.; 4]);
        assert_eq!(
            styles.iter().find(|s| s.id == "crt").unwrap().padding,
            [3., 3., 3., 6.]
        );
    }
    {
        use bta_render::{TileEntityKind, TileEntityRender};
        if paths::current_cache_dir(&paths::version_root()).is_none() {
            return Ok(());
        }
        let assets = Arc::new(PreparedAssets::load_default()?);
        let mut renderer = BtaRenderer::new_headless(
            assets,
            RendererConfig {
                width: 640,
                height: 360,
                ..Default::default()
            },
        )?;
        let ui = UiDrawList::new();
        let mut frame = Frame::default();
        frame.camera.camera_pos = DVec3::new(0.5, 0.8, 2.);
        for glowing in [false, true] {
            frame.effects.tile_entities = vec![TileEntityRender {
                pos: bta_world::BlockPos { x: 0, y: 0, z: 0 },
                kind: TileEntityKind::Sign {
                    paint: None,
                    picture: 0,
                    lines: ["Text".into(), String::new(), String::new(), String::new()],
                    wall: false,
                    rotation: 0,
                    ink: 4,
                    glowing,
                },
            }];
            frame.effects.fancy_sign_outlines = false;
            renderer.render_frame(&frame, &ui)?;
            let fast = renderer.capture_offscreen_rgba()?.2;
            frame.effects.fancy_sign_outlines = true;
            renderer.render_frame(&frame, &ui)?;
            let difference = differing_pixels(&fast, &renderer.capture_offscreen_rgba()?.2);
            if glowing {
                assert!(difference > 10, "outline changed {difference} pixels");
            } else {
                assert_eq!(difference, 0);
            }
        }
        renderer.render_frame(&frame, &ui)?;
        let plain = renderer.capture_offscreen_rgba()?.2;
        let TileEntityKind::Sign { picture, .. } = &mut frame.effects.tile_entities[0].kind else {
            unreachable!();
        };
        *picture = 4;
        renderer.render_frame(&frame, &ui)?;
        let pictured = renderer.capture_offscreen_rgba()?.2;
        assert!(differing_pixels(&plain, &pictured) > 10);

        let TileEntityKind::Sign { paint, .. } = &mut frame.effects.tile_entities[0].kind else {
            unreachable!();
        };
        *paint = Some(14);
        renderer.render_frame(&frame, &ui)?;
        assert!(differing_pixels(&pictured, &renderer.capture_offscreen_rgba()?.2) > 10);
    }
    {
        use bta_assets::FontChoice;
        if paths::current_cache_dir(&paths::version_root()).is_none() {
            return Ok(());
        }
        let assets = Arc::new(PreparedAssets::load_default()?);
        let unicode = assets.font_glyph(FontChoice::Unicode, '中').unwrap();
        assert_eq!(assets.font_glyph(FontChoice::Default, '中'), Some(unicode));
        assert_eq!(
            assets.font_glyph(FontChoice::Monospace, '中'),
            Some(unicode)
        );
        let mut renderer = BtaRenderer::new_headless(assets, RendererConfig::default())?;
        let mut ui = UiDrawList::new();
        ui.rect([0., 0., 1280., 720.], [16, 16, 16, 255]);
        ui.text_centered([200., 40.], "Wii 中", 3., [255; 4]);
        let mut captures = Vec::new();
        for font in [
            FontChoice::Default,
            FontChoice::Monospace,
            FontChoice::Unicode,
        ] {
            renderer.set_font(font);
            let width = renderer.measure_text("Wii", 1.);
            if font == FontChoice::Monospace {
                assert_eq!(width, 18.);
            }
            renderer.render_frame(&Frame::default(), &ui)?;
            let pixels = renderer.capture_offscreen_rgba()?.2;
            assert!(
                pixels.as_chunks::<4>().0.iter().any(|p| p[0] > 180),
                "{font:?} did not render text"
            );
            assert!(
                !captures.contains(&pixels),
                "{font:?} drew identical glyphs"
            );
            captures.push(pixels);
        }
    }
    Ok(())
}

#[test]
#[ignore = "slow headless Vulkan GPU test; run with --ignored or gate.py --parity"]
fn vulkan_scene_doors_and_capes() -> Result<()> {
    {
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
        check_mob_fire(&mut renderer)?;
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
        let mut menu_frame = Frame::default();
        renderer.render_frame(&menu_frame, &menu)?;
        let ui_at_level_zero = renderer.capture_offscreen_rgba()?.2;
        menu_frame.effects.terrain_mipmap_levels = 4;
        renderer.render_frame(&menu_frame, &menu)?;
        assert!(
            renderer.capture_offscreen_rgba()?.2 == ui_at_level_zero,
            "terrain mipmaps changed menu pixels"
        );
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
        let drawn = renderer.drawn_counts();
        assert!(drawn.quads > 100);
        let rgba = check_pixels(&renderer, &sky, "bta_test_overworld.png", true)?;
        // Both fallback paths must agree on section origins and visibility.
        let counted = renderer.gpu.supports_mdi_count;
        let mdi = renderer.gpu.supports_mdi;
        for (use_mdi, use_count) in [(mdi, false), (false, false)] {
            renderer.gpu.supports_mdi = use_mdi;
            renderer.gpu.supports_mdi_count = use_count;
            renderer.render_frame(&frame, &ui)?;
            assert_eq!(renderer.drawn_counts(), drawn);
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
            drawn.quads,
            drawn.sections,
            stats.resident_sections,
            stats.using_gpu_culling
        );
        let mut mipmapped = frame.clone();
        mipmapped.effects.terrain_mipmap_levels = 4;
        renderer.render_frame(&mipmapped, &ui)?;
        let smooth = renderer.capture_offscreen_rgba()?.2;
        assert!(smooth != rgba, "distant terrain must use the mip chain");
        mipmapped.effects.terrain_mipmap_smooth = false;
        renderer.render_frame(&mipmapped, &ui)?;
        assert!(
            renderer.capture_offscreen_rgba()?.2 != smooth,
            "Rough and Smooth must produce different terrain pixels"
        );
        renderer.render_frame(&frame, &ui)?;
        assert!(
            renderer.capture_offscreen_rgba()?.2 == rgba,
            "disabling terrain mipmaps must restore the original pixels"
        );
        capture_parity(&mut renderer, &world, &assets, &frame)?;
        let cfg = RendererConfig {
            smooth_lighting: false,
            colorized_lightmap: false,
            gpu_culling: false,
            vertical_fov_radians: Some(65f32.to_radians()),
            mesh_options: bta_render::MeshOptions {
                greedy_meshing: false,
                ..Default::default()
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
        let saves = PathBuf::from(
            std::env::var_os("HOME").context("HOME is required to locate Prism saves")?,
        )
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
        renderer.render_frame(&frame, &ui)?;
        println!(
            "Prism {}: {} drawn quads at {:?}",
            src.display(),
            renderer.drawn_counts().quads,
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
        assert_eq!(renderer.drawn_counts().quads, 0);
    }
    {
        use bta_render::{MeshOptions, mesher::mesh_section};
        use bta_world::{BlockPos, ChunkSection, physics::selection_bounds_at};
        if paths::current_cache_dir(&paths::version_root()).is_none() {
            return Ok(());
        }
        let assets = PreparedAssets::load_default()?;
        let mut world = World::new(0, WorldType::Flat);
        world.blocks = BlockTable::from_registry(&assets.registry);
        let block = BlockPos { x: 4, y: 4, z: 4 };
        let axes = [[0, 2], [0, 2], [0, 1], [0, 1], [2, 1], [2, 1]];
        for (id, meta) in (590..=599)
            .flat_map(|id| (0..16).map(move |meta| (id, meta)))
            .chain(
                [90, 91]
                    .into_iter()
                    .flat_map(|id| (0..8).map(move |meta| (id, meta))),
            )
        {
            let mut section = ChunkSection::new(0);
            section.set_block(4, 4, 4, id);
            section.set_meta(4, 4, 4, meta);
            let mut snapshot = fixture_section();
            snapshot.sections[13] = Some(Arc::new(section));
            let mesh = mesh_section(
                &snapshot,
                &assets,
                &world.blocks,
                Default::default(),
                MeshOptions::default(),
            );
            let mut lo = Vec3::splat(f32::INFINITY);
            let mut hi = Vec3::splat(f32::NEG_INFINITY);
            for vertex in mesh.custom_vertices() {
                let pos = Vec3::from_array(vertex.pos);
                lo = lo.min(pos);
                hi = hi.max(pos);
            }
            for packed in mesh
                .quads
                .iter()
                .chain(&mesh.cutout_quads)
                .chain(&mesh.translucent_quads)
            {
                let quad = packed.unpack();
                let from = Vec3::from_array(quad.origin.map(f32::from)) / 16.;
                let mut to = from;
                for (axis, size) in axes[usize::from(quad.direction)].into_iter().zip(quad.size) {
                    to[axis] += f32::from(size) / 16.;
                }
                lo = lo.min(from);
                hi = hi.max(to);
            }
            let bounds = selection_bounds_at(&world, block, id, meta);
            let expected = if id >= 590 {
                (
                    Vec3::new(bounds.min_x as f32, 4., bounds.min_z as f32),
                    Vec3::new(bounds.max_x as f32, 5., bounds.max_z as f32),
                )
            } else {
                // Pinned fence-gate templates, rotated about the tile center.
                let (near, far) = match meta {
                    4 | 7 => (7., 15.),
                    5 | 6 => (1., 9.),
                    _ => (7., 9.),
                };
                let (mut min, mut max) = (Vec3::new(0., 5., near), Vec3::new(16., 16., far));
                if meta & 1 != 0 {
                    min = Vec3::new(min.z, min.y, min.x);
                    max = Vec3::new(max.z, max.y, max.x);
                }
                (Vec3::splat(4.) + min / 16., Vec3::splat(4.) + max / 16.)
            };
            assert_eq!((lo, hi), expected, "block {id}, metadata {meta}");
        }
    }
    {
        if paths::current_cache_dir(&paths::version_root()).is_none() {
            return Ok(());
        }
        let mut assets = PreparedAssets::load_default()?;
        assert!(assets.entity_geo.model("player.cape").is_some());
        let temp =
            TempSave(std::env::temp_dir().join(format!("bta-cape-test-{}", std::process::id())));
        let cape_dir = temp.0.join(paths::ASSETS_DIR).join("textures/entity/char");
        fs::create_dir_all(&cape_dir)?;
        image::RgbaImage::from_pixel(64, 32, image::Rgba([255, 0, 190, 255]))
            .save(cape_dir.join("cape.png"))?;
        assets.cache_dir = temp.0.clone();
        let mut renderer = BtaRenderer::new_headless(
            Arc::new(assets),
            RendererConfig {
                width: 320,
                height: 240,
                clouds: false,
                ..Default::default()
            },
        )?;
        let mut frame = Frame::default();
        // Above the world, sampling light yields full skylight without meshing terrain.
        frame.effects.third_person_player = Some(bta_render::PlayerModel {
            position: DVec3::new(0.0, 270.0, 0.0),
            ..Default::default()
        });
        let ui = UiDrawList::new();
        let mut changed = false;
        for z in [-3.0_f64, 3.0] {
            frame.camera.camera_pos = DVec3::new(0.0, 271.1, z);
            frame.camera.forward = Vec3::new(0.0, 0.0, -z.signum() as f32);
            frame.effects.player_skin.cape = false;
            renderer.render_frame(&frame, &ui)?;
            let disabled = renderer.capture_offscreen_rgba()?.2;
            frame.effects.player_skin.cape = true;
            renderer.render_frame(&frame, &ui)?;
            let enabled = renderer.capture_offscreen_rgba()?.2;
            changed |= enabled
                .as_chunks::<4>()
                .0
                .iter()
                .zip(disabled.as_chunks::<4>().0)
                .any(|(on, off)| {
                    on != off
                        && on[0] > 40
                        && on[0] > on[1].saturating_add(30)
                        && on[2] > on[1].saturating_add(20)
                });
        }
        assert!(
            changed,
            "enabling the cape did not draw its supplied texture"
        );
    }
    Ok(())
}

#[test]
#[ignore = "disposable save and headless Vulkan map comparison"]
fn held_map_pages() -> Result<()> {
    use bta_world::{InputFrame, ItemStack, Sim, sim::maps::MAP};
    let assets = Arc::new(PreparedAssets::load_default()?);
    let mut renderer = BtaRenderer::new_headless(
        assets,
        RendererConfig {
            width: 640,
            height: 480,
            ..Default::default()
        },
    )?;
    let temp = TempSave(std::env::temp_dir().join(format!("bta-map-{}", std::process::id())));
    fs::create_dir(&temp.0)?;
    let dir = temp.0.join("flat");
    let mut world = World::create_new(&dir, "Maps", 7, WorldType::Flat)?;
    // Match the pinned visual oracle's 9x9 loaded flat region.
    world.ensure_chunks((-4..=4).flat_map(|x| (-4..=4).map(move |z| ChunkPos { x, z })))?;
    let mut sim = Sim::new(world)?;
    sim.player.position = DVec3::new(0.5, 72., 0.5);
    sim.player.yaw = 0.;
    sim.player.pitch = 90.;
    let slot = sim.inventory.active_slot_index();
    // ItemModelBucket uses the same state and charge count in slots and in hand.
    let nether = World::new(7, WorldType::Nether);
    let mut layers = BTreeSet::new();
    let mut capture_bucket = |stack: ItemStack| -> Result<Vec<u8>> {
        sim.inventory.slots[slot] = Some(stack);
        let mut frame = Frame {
            world: bta_render::FrameWorld::from_sim(&sim, 4, 1.),
            ..Default::default()
        };
        frame.world.show_hand = true;
        frame.world.equip_progress = 1.;
        assert_eq!(frame.world.held_item_id, Some(stack.id));
        assert_eq!(frame.world.held_item_meta, stack.meta);
        let layer = renderer.item_stack_icon_layer(stack.id, stack.meta);
        assert_ne!(layer, 0);
        assert!(layers.insert(layer));
        let hot = renderer.item_stack_icon_in_world(stack.id, stack.meta, Some(&nether));
        if stack.language_key_suffix() == Some("water") {
            assert_ne!(hot, 0);
            assert!(layers.insert(hot));
        } else {
            assert_eq!(layer, hot);
        }
        renderer.render_frame(&frame, &UiDrawList::new())?;
        Ok(renderer.capture_offscreen_rgba()?.2)
    };
    let variants = ItemStack::bucket_icon_variants();
    for group in variants.chunk_by(|a, b| a.0.id == b.0.id) {
        let id = group[0].0.id;
        let empty = capture_bucket(ItemStack::new(id, 1))?;
        for (stack, icon) in group {
            let filled = capture_bucket(*stack)?;
            assert!(differing_pixels(&empty, &filled) > 20, "{icon}");
        }
    }
    assert_eq!(layers.len(), 26);
    sim.inventory.slots[slot] = Some(ItemStack::new(MAP, 1));
    let mut capture = |sim: &Sim, name: &str, left: bool, sleeves: [bool; 2]| -> Result<Vec<u8>> {
        let mut frame = Frame::default();
        frame.camera.forward =
            bta_world::physics::camera_direction(sim.player.yaw, sim.player.pitch).as_vec3();
        frame.effects.preview_player = Some(bta_render::PlayerModel {
            head_yaw: sim.player.yaw,
            ..Default::default()
        });
        frame.camera.camera_pos = DVec3::new(0.5, 72., 0.5);
        frame.world.source = Some(&sim.world);
        frame.world.season.time = 6000;
        frame.world.show_hand = true;
        frame.world.equip_progress = 1.;
        frame.world.held_item_id = sim.inventory.held().map(|s| s.id);
        frame.effects.held_map = sim.held_map();
        frame.effects.player_skin.left_handed = left;
        frame.effects.player_skin.sleeve_left = sleeves[0];
        frame.effects.player_skin.sleeve_right = sleeves[1];
        renderer.render_frame(&frame, &UiDrawList::new())?;
        if let Some(out) = std::env::var_os("BTA_MAP_CAPTURE") {
            renderer.capture_screenshot_png(&PathBuf::from(out).join(format!("{name}.png")))?;
        }
        Ok(renderer.capture_offscreen_rgba()?.2)
    };
    assert!(sim.held_map().is_none());
    let blank = capture(&sim, "blank", false, [true; 2])?;
    let paper = (400 * 640 + 590) * 4;
    assert_eq!(&blank[paper..paper + 3], &[124, 124, 87]);
    let click = InputFrame {
        use_pressed: true,
        ..Default::default()
    };
    sim.step(click.clone())?;
    assert_eq!(sim.inventory.held().unwrap().meta, 0);
    for _ in 0..7 {
        sim.step(InputFrame::default())?;
    }
    let page = sim.held_map().context("initialized page")?;
    for (i, &pixel) in page.colors.iter().enumerate() {
        let (x, z) = (i % 128, i / 128);
        let grass = (56..=73).contains(&x) && (57..=73).contains(&z);
        assert_eq!(pixel, if grass { 5 } else { 0 }, "pixel {x},{z}");
    }
    let filled = capture(&sim, "filled", false, [true; 2])?;
    assert!(differing_pixels(&blank, &filled) > 10000);
    assert_eq!(
        differing_pixels(&filled, &capture(&sim, "left", true, [true; 2])?),
        0
    );
    for (name, sleeves) in [("no-left", [false, true]), ("no-right", [true, false])] {
        let other = capture(&sim, name, false, sleeves)?;
        // The stock Steve skin has transparent sleeves, as in the JVM captures.
        assert_eq!(differing_pixels(&filled, &other), 0, "{name}");
    }
    // Pinned client framebuffer samples from the parchment and grass, away
    // from the marker and HUD. Allow one byte of packed shade quantization.
    for (yaw, pitch, paper, grass) in [
        (0., 90., [168, 149, 117], [85, 120, 38]),
        (90., 90., [124, 110, 87], [63, 89, 28]),
        (180., 90., [168, 149, 117], [85, 120, 38]),
        (270., 90., [124, 110, 87], [63, 89, 28]),
        (45., 45., [214, 190, 150], [109, 153, 48]),
    ] {
        sim.player.yaw = yaw;
        sim.player.pitch = pitch;
        let image = capture(&sim, &format!("angle-{yaw}"), false, [true; 2])?;
        for (x, y, rgb) in [(200, 200, paper), (305, 210, grass)] {
            let start = (y * 640 + x) * 4;
            let actual = &image[start..start + 3];
            assert!(
                actual.iter().zip(rgb).all(|(a, b)| a.abs_diff(b) <= 1),
                "yaw {yaw}, ({x},{y}) {actual:?} vs {rgb:?}"
            );
        }
    }
    sim.step(click)?;
    assert_ne!(page.colors, sim.held_map().unwrap().colors);
    let colors = sim.held_map().unwrap().colors;
    sim.save_dirty_chunks()?;
    drop(sim);
    for s in 0..5 {
        assert!(dir.join(format!("data/map_0_scale_{s}.dat")).is_file());
    }
    let mut sim = Sim::new(World::open_save_dir(&dir)?)?;
    assert_eq!(sim.held_map().context("reload")?.colors, colors);
    sim.inventory.slots[slot] = Some(ItemStack::new(MAP, 2));
    sim.step(InputFrame {
        use_pressed: true,
        ..Default::default()
    })?;
    assert!(sim.held_map().is_none());
    assert_eq!(sim.inventory.held().unwrap().count, 1);
    assert!(
        sim.inventory
            .slots
            .iter()
            .flatten()
            .any(|s| s.id == MAP && s.meta == 1 && s.data.get().contains_key("initialized"))
    );
    Ok(())
}

#[cfg(unix)]
#[test]
#[ignore = "slow headless Vulkan GPU test; run with --ignored or gate.py --parity"]
fn piston_and_brazier_gui_icons_match_java_model_projection() -> Result<()> {
    let Some(_) = paths::current_cache_dir(&paths::version_root()) else {
        return Ok(());
    };
    let assets = Arc::new(PreparedAssets::load_default()?);
    let cfg = RendererConfig {
        width: 192,
        height: 48,
        ..Default::default()
    };
    let mut renderer = BtaRenderer::new_headless(assets.clone(), cfg)?;
    let mut ui = UiDrawList::new();
    // Distinct from every sampled icon texel, so a blank icon cannot pass.
    let background = [36, 54, 78, 255];
    ui.rect([0., 0., 192., 48.], background);
    for (i, id) in [520_u16, 521, 524, 631].into_iter().enumerate() {
        let slot = bta_render::SlotRect {
            x: 8. + i as f32 * 46.,
            y: 8.,
            size: 32.,
        };
        assert!(ui.iso_block_model(&assets, id, 0, [255; 4], [255; 4], slot));
    }
    renderer.render_frame(&Frame::default(), &ui)?;
    let (_, _, pixels) = renderer.capture_offscreen_rgba()?;
    let sample = |x: u32, y: u32| {
        let i = ((y * 192 + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
    };
    // Interior RGB from the pinned Java 8.0.1 InvSpriteDumper icons. Each
    // sample sits inside a 3x3 opaque neighborhood and distinguishes faces,
    // UV orientation, or the filled brazier bowl.
    type Pixel = (u32, u32, [u8; 3]);
    let checks: [(u16, &[Pixel]); 4] = [
        (
            520,
            &[
                (16, 6, [110, 110, 110]),
                (10, 16, [65, 65, 65]),
                (22, 16, [74, 61, 36]),
                (24, 20, [57, 46, 27]),
                (18, 12, [122, 94, 51]),
            ],
        ),
        (
            521,
            &[
                (16, 6, [110, 110, 110]),
                (10, 16, [65, 65, 65]),
                (22, 16, [53, 59, 32]),
                (24, 20, [54, 61, 36]),
                (16, 24, [51, 37, 21]),
            ],
        ),
        (
            524,
            &[
                (16, 6, [192, 190, 190]),
                (8, 20, [120, 120, 120]),
                (10, 16, [37, 37, 37]),
                (22, 16, [30, 30, 30]),
                (16, 16, [20, 20, 20]),
            ],
        ),
        (
            631,
            &[
                (16, 22, [80, 80, 80]),
                (10, 16, [91, 91, 91]),
                (8, 20, [47, 47, 47]),
                (24, 20, [33, 33, 33]),
                (17, 18, [63, 63, 63]),
            ],
        ),
    ];
    for (i, (id, samples)) in checks.into_iter().enumerate() {
        let origin_x = 8 + i as u32 * 46;
        let origin_y = 8;
        for &(x, y, rgb) in samples {
            let pixel = sample(origin_x + x, origin_y + y);
            assert_eq!(
                &pixel[..3],
                &rgb,
                "block {id} GUI icon at ({x},{y}) {pixel:?} != Java {rgb:?}"
            );
        }
        assert_eq!(sample(origin_x, origin_y), background);
    }
    Ok(())
}

#[cfg(unix)]
#[test]
#[ignore = "slow headless Vulkan GPU test; run with --ignored or gate.py --parity"]
fn photo_mode_outline2_and_sepia_captures() -> Result<()> {
    if paths::current_cache_dir(&paths::version_root()).is_none() {
        return Ok(());
    }
    let assets = Arc::new(PreparedAssets::load_default()?);
    let (width, height) = (320, 180);
    let mut renderer = BtaRenderer::new_headless(
        assets,
        RendererConfig {
            width,
            height,
            clouds: false,
            ..Default::default()
        },
    )?;
    let mut world = World::new(1, WorldType::Flat);
    world.ensure_chunk(ChunkPos::default())?;
    let camera = FrameCamera {
        camera_pos: DVec3::new(8.0, 18.0, 8.0),
        forward: Vec3::new(0.0, -0.6, -0.8).normalize(),
        ..Default::default()
    };
    renderer.flush_all_meshes(&mut world, camera.camera_pos)?;
    let mut frame = Frame {
        camera,
        world: bta_render::FrameWorld {
            source: Some(&world),
            season: bta_world::SeasonState::new(6000),
            ..Default::default()
        },
        effects: bta_render::FrameEffects {
            photo_ortho: Some(bta_render::OrthoCamera {
                half_height: 16.0,
                fog_multiplier: 1.0,
            }),
            ..Default::default()
        },
    };
    let mut ui = UiDrawList::new();
    ui.rect([4.0, 4.0, 12.0, 12.0], [235, 43, 28, 255]);
    renderer.render_frame(&frame, &ui)?;
    let baseline = renderer.capture_offscreen_rgba()?.2;
    frame.effects.photo_shader = 6;
    frame.effects.photo_intensity = 1.0;
    renderer.render_frame(&frame, &ui)?;
    let outline = renderer.capture_offscreen_rgba()?.2;
    let mut white = 0usize;
    let mut dark = 0usize;
    for px in outline.as_chunks::<4>().0 {
        if px[0] > 240 && px[1] > 240 && px[2] > 240 {
            white += 1;
        }
        if px[0] < 16 && px[1] < 16 && px[2] < 16 {
            dark += 1;
        }
    }
    assert!(
        white > 1_000 && dark > 50,
        "OUTLINE2 should draw Java's white field with dark edges, white={white} dark={dark}"
    );
    frame.effects.photo_shader = 8;
    renderer.render_frame(&frame, &ui)?;
    let sepia = renderer.capture_offscreen_rgba()?.2;
    assert_ne!(baseline, sepia, "SEPIA must change the world image");
    let mut sepia_r = 0u64;
    let mut sepia_b = 0u64;
    for px in sepia.as_chunks::<4>().0 {
        sepia_r += u64::from(px[0]);
        sepia_b += u64::from(px[2]);
    }
    assert!(sepia_r > sepia_b, "SEPIA should warm the capture");
    let hud = (8 * width as usize + 8) * 4;
    assert_eq!(
        baseline[hud..hud + 4],
        sepia[hud..hud + 4],
        "photo shaders run before the HUD"
    );
    frame.effects.photo_shader = 0;
    renderer.render_frame(&frame, &ui)?;
    let none = renderer.capture_offscreen_rgba()?.2;
    assert_eq!(baseline, none, "NONE disables the photo pass");
    Ok(())
}

#[cfg(unix)]
#[test]
#[ignore = "slow headless Vulkan GPU test; run with --ignored or gate.py --parity"]
fn photo_mode_tiltshift_odd_resolution_keeps_center() -> Result<()> {
    if paths::current_cache_dir(&paths::version_root()).is_none() {
        return Ok(());
    }
    let assets = Arc::new(PreparedAssets::load_default()?);
    let (width, height) = (321, 181);
    let mut renderer = BtaRenderer::new_headless(
        assets,
        RendererConfig {
            width,
            height,
            clouds: false,
            ..Default::default()
        },
    )?;
    let mut world = World::new(1, WorldType::Flat);
    world.ensure_chunk(ChunkPos::default())?;
    let camera = FrameCamera {
        camera_pos: DVec3::new(8.0, 18.0, 8.0),
        forward: Vec3::new(0.0, -0.6, -0.8).normalize(),
        ..Default::default()
    };
    renderer.flush_all_meshes(&mut world, camera.camera_pos)?;
    let mut frame = Frame {
        camera,
        world: bta_render::FrameWorld {
            source: Some(&world),
            season: bta_world::SeasonState::new(6000),
            ..Default::default()
        },
        effects: bta_render::FrameEffects {
            photo_ortho: Some(bta_render::OrthoCamera {
                half_height: 16.0,
                fog_multiplier: 1.0,
            }),
            ..Default::default()
        },
    };
    let ui = UiDrawList::new();
    renderer.render_frame(&frame, &ui)?;
    let baseline = renderer.capture_offscreen_rgba()?.2;
    frame.effects.photo_shader = 4;
    frame.effects.photo_intensity = 1.0;
    renderer.render_frame(&frame, &ui)?;
    let tilted = renderer.capture_offscreen_rgba()?.2;
    let cx = width as usize / 2;
    let cy = height as usize / 2;
    let i = (cy * width as usize + cx) * 4;
    assert_eq!(
        baseline[i..i + 3],
        tilted[i..i + 3],
        "TILTSHIFT radius 0 at the odd-resolution center must keep the source pixel"
    );
    assert_ne!(baseline, tilted, "TILTSHIFT must still blur the edges");
    Ok(())
}

#[test]
#[ignore = "slow headless Vulkan GPU test; run with --ignored or gate.py --parity"]
fn vulkan_daylight_arrow_uses_java_light_and_shade() -> Result<()> {
    if paths::current_cache_dir(&paths::version_root()).is_none() {
        return Ok(());
    }
    let assets = Arc::new(PreparedAssets::load_default()?);
    let table = BlockTable::from_registry(&assets.registry);
    let mut renderer = BtaRenderer::new_headless(
        assets,
        RendererConfig {
            width: 320,
            height: 240,
            clouds: false,
            ..Default::default()
        },
    )?;
    let mut world = World::new(0, WorldType::Flat);
    world.blocks = table;
    world.ensure_chunk(ChunkPos::default())?;
    let ground = world.height(8, 8).context("flat grass height")?;
    let position = DVec3::new(8.5, f64::from(ground), 8.5);
    // `Entity.calcLightIndex` for a 0.25-tall arrow: feet + bbHeight * 0.66.
    let light_sample = DVec3::new(position.x, position.y + 0.25 * 0.66, position.z);
    let sample = bta_world::BlockPos::from_coords(light_sample.to_array());
    let light = world.entity_light(sample);
    assert_eq!(
        light, 0xf0,
        "daylight arrow sample {sample:?} light {light:#x}"
    );
    renderer.flush_all_meshes(&mut world, DVec3::new(8.5, f64::from(ground) + 2.2, 11.5))?;
    let mut frame = Frame {
        camera: FrameCamera {
            camera_pos: DVec3::new(8.5, f64::from(ground) + 1.6, 11.2),
            forward: Vec3::new(0., -0.45, -1.).normalize(),
            ..Default::default()
        },
        ..Default::default()
    };
    frame.world.season.time = 6000;
    frame.world.source = Some(&world);
    let ui = UiDrawList::new();
    renderer.render_frame(&frame, &ui)?;
    let terrain = renderer.capture_offscreen_rgba()?.2;
    frame.world.entities = vec![bta_world::entities::EntityRenderState {
        id: 1,
        kind: bta_render::EntityAppearance::Arrow {
            pitch: 0.,
            shake: 0.,
        },
        position,
        light_sample,
        yaw: 0.,
        age_ticks: 0.,
        limb_swing: 0.,
        limb_swing_amount: 0.,
        body_yaw: 0.,
        head_yaw: 0.,
        head_pitch: 0.,
        hurt_ticks: 0,
        fire_size: None,
        death_time: 0.,
        render_radius: 64.,
        skin_variant: 0,
        chicken_flap: [0.; 2],
        fade_alpha: 1.,
        swelling: 0.,
        charged: false,
        nocked: false,
    }];
    renderer.render_frame(&frame, &ui)?;
    let (width, _, drawn) = renderer.capture_offscreen_rgba()?;
    let mut shaft = Vec::new();
    for (i, (before, after)) in terrain
        .as_chunks::<4>()
        .0
        .iter()
        .zip(drawn.as_chunks::<4>().0)
        .enumerate()
    {
        if before == after {
            continue;
        }
        let [r, g, b, _] = *after;
        // Brown shaft texels, excluding white fletching and grass.
        if r > g && r > b && r > 40 && g + 15 < r + 40 {
            shaft.push((i % width as usize, r, g, b));
        }
    }
    assert!(shaft.len() > 20, "arrow shaft pixels {}", shaft.len());
    let mean_r = shaft.iter().map(|p| f32::from(p.1)).sum::<f32>() / shaft.len() as f32;
    // Java's shared up-normal keeps a daylight shaft near the bright capture
    // (~168). Geometric face normals drop it to the dark capture (~89).
    assert!(
        mean_r > 130.,
        "daylight arrow shaft mean R {mean_r:.1} from {} pixels; light {light:#x}",
        shaft.len()
    );
    Ok(())
}
