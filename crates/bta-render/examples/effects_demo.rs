//! Temporary visual check of new render paths (not committed).
use bta_assets::PreparedAssets;
use bta_render::*;
use bta_world::{
    BlockPos, BlockTable, ChunkData, ChunkSection, World, WorldType, entities::EntityRenderState,
    ids::*,
};
use glam::{DVec3, Vec3};
use std::sync::Arc;

fn ent<K>(id: u64, kind: K, p: DVec3, yaw: f32) -> EntityRenderState<K> {
    EntityRenderState {
        id,
        kind,
        position: p,
        yaw,
        limb_swing: 0.,
        limb_swing_amount: 0.,
        body_yaw: yaw,
        head_yaw: yaw,
        head_pitch: 0.,
        hurt_ticks: 0,
    }
}

fn main() -> anyhow::Result<()> {
    let assets = Arc::new(PreparedAssets::load_default()?);
    let blocks = BlockTable::from_registry(&assets.registry);
    let mut world = World::new(0, WorldType::Flat);
    world.blocks = blocks.clone();
    for cx in -1..=1 {
        for cz in -1..=1 {
            let mut c = ChunkData {
                x_pos: cx,
                z_pos: cz,
                ..Default::default()
            };
            c.temperature_map.fill(0.8);
            let mut s = ChunkSection::new(0);
            s.sky_light.fill(255);
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..4 {
                        s.set_block(x, y, z, if y == 3 { GRASS } else { DIRT });
                    }
                }
            }
            if (cx, cz) == (0, 0) {
                // Pool with a flowing edge.
                for x in 2..7 {
                    for z in 2..7 {
                        s.set_block(x, 3, z, FLUID_WATER_STILL);
                    }
                }
                for (i, x) in (7..11).enumerate() {
                    s.set_block(x, 3, 4, FLUID_WATER_FLOWING);
                    s.set_meta(x, 3, 4, (i * 2 + 1) as u8);
                }
                // Redstone line with rising power.
                for (i, z) in (2..14).enumerate() {
                    s.set_block(12, 4, z, 450);
                    s.set_meta(12, 4, z, (i + 3).min(15) as u8);
                }
                s.set_block(13, 4, 8, 450);
                s.set_meta(13, 4, 8, 15);
                for x in 2..6 {
                    s.set_block(x, 4, 12, 80);
                }
                s.set_block(6, 4, 12, 90);
                for x in 7..10 {
                    s.set_block(x, 4, 12, 890);
                }
                s.set_block(9, 4, 9, STONE);
            }
            c.sections[0] = Some(Box::new(s));
            world.insert_chunk(c, false);
        }
    }
    let config = RendererConfig {
        width: 1280,
        height: 720,
        view_distance: 48.,
        ..Default::default()
    };
    let mut r = BtaRenderer::new_headless(assets.clone(), config)?;
    let f = RenderFrameInput {
        camera_pos: DVec3::new(8., 9., 18.),
        forward: Vec3::new(0., -0.45, -1.).normalize(),
        season: bta_world::SeasonState::new(6000),
        ..Default::default()
    };
    r.flush_all_meshes(&mut world, f.camera_pos)?;
    let mut particles = vec![];
    for i in 0..12 {
        let kinds = [
            ParticleKind::Smoke,
            ParticleKind::Flame,
            ParticleKind::Heart,
            ParticleKind::Note,
            ParticleKind::Bubble,
            ParticleKind::LavaSpark,
        ];
        particles.push(Particle {
            size: 0.15,
            age: (i as f32) / 12.,
            ..Particle::new(kinds[i % 6], DVec3::new(3. + i as f64 * 0.5, 6.5, 9.))
        });
    }
    let player = PlayerModel {
        position: DVec3::new(10.5, 4., 10.5),
        body_yaw: 200.,
        head_yaw: 200.,
        limb_swing: 1.,
        limb_swing_amount: 0.6,
        armor: [
            Some(ArmorMaterial::Iron),
            Some(ArmorMaterial::Diamond),
            None,
            Some(ArmorMaterial::Gold),
        ],
        ..Default::default()
    };
    r.set_extra_state(RenderExtraState {
        breaking: Some((BlockPos { x: 9, y: 4, z: 9 }, 0.55)),
        weather: WeatherState {
            precipitation: 0.6,
            snow: false,
            ..Default::default()
        },
        particles,
        entities: vec![
            ent(
                1,
                ExtraEntity::PrimedTnt { fuse: 10. },
                DVec3::new(4.5, 4., 9.5),
                0.,
            ),
            ent(
                2,
                ExtraEntity::FallingBlock {
                    block: SAND,
                    meta: 0,
                },
                DVec3::new(6.5, 5., 9.5),
                0.,
            ),
            ent(
                3,
                ExtraEntity::Slime {
                    size: 2,
                    squish: 0.,
                },
                DVec3::new(2.5, 4., 9.5),
                30.,
            ),
            ent(
                4,
                ExtraEntity::Wolf {
                    tamed: true,
                    angry: false,
                    sitting: false,
                    tail_angle: 0.6,
                },
                DVec3::new(13.5, 4., 11.),
                160.,
            ),
            ent(
                5,
                ExtraEntity::Painting {
                    motive: "alban".into(),
                    width: 1,
                    height: 1,
                },
                DVec3::new(9.5, 4.5, 8.96),
                0.,
            ),
        ],
        tile_entities: vec![TileEntityRender {
            pos: BlockPos { x: 7, y: 4, z: 10 },
            kind: TileEntityKind::Sign {
                lines: [
                    "Hello".into(),
                    "BTA 8.0.1".into(),
                    "".into(),
                    "parity".into(),
                ],
                wall: false,
                rotation: 8,
            },
        }],
        third_person_player: Some(player.clone()),
        preview_player: Some(player),
        entity_shadows: true,
        ..Default::default()
    });
    let mut ui = UiDrawList::new();
    ui.player_preview(1150., 300., 60., -30., -10.);
    let details = FrameDetails {
        world: Some(&world),
        show_hand: false,
        ..Default::default()
    };
    r.render_frame_with_details(&f, &details, &ui)?;
    r.capture_screenshot_png(std::path::Path::new(
        &std::env::args()
            .nth(1)
            .unwrap_or("/tmp/effects_demo.png".into()),
    ))?;
    Ok(())
}
