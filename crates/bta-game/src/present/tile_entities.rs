//! `FrameEffects::tile_entities` from the simulation's native tile entities: signs
//! with their text, spinning mob spawners, chests and flags.

use bta_render::{TileEntityKind, TileEntityRender};
use bta_world::{BlockPos, Sim, containers::Container};

pub(crate) const SIGN_POST: u16 = 710;
pub(crate) const SIGN_WALL: u16 = 711;
pub(crate) const SIGN_POST_PAINTED: u16 = 713;
pub(crate) const SIGN_WALL_PAINTED: u16 = 714;
pub(crate) const FLAG: u16 = 712;
const CHEST_IDS: std::ops::RangeInclusive<u16> = 680..=683;
const MOB_SPAWNER: u16 = bta_world::ids::MOB_SPAWNER;

/// `textures/misc/colors_flag.png` (`Colors.allFlagColors`) in block-metadata order.
const FLAG_COLORS: [u32; 16] = [
    0xFFFFFF, 0xF76527, 0xC02DD0, 0x4E7ED8, 0xD6C512, 0x2AB71D, 0xE9648C, 0x484848, 0x949E9E,
    0x1E6C8D, 0x6222BC, 0x192796, 0x492B17, 0x334715, 0x9E1D1A, 0x1B1616,
];

/// Flag canvas colour of a dye stack: `allFlagColors[15 - itemMeta]`.
pub(crate) fn flag_rgb(meta: i16) -> [u8; 3] {
    let c = FLAG_COLORS[15 - (meta & 15) as usize];
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}

fn is_sign(id: u16) -> bool {
    matches!(
        id,
        SIGN_POST | SIGN_WALL | SIGN_POST_PAINTED | SIGN_WALL_PAINTED
    )
}

/// `bta_assets` entity model for a spawner's `EntityId`.
fn spawner_model(entity_id: &str) -> &'static str {
    match entity_id
        .strip_prefix("minecraft:")
        .unwrap_or(entity_id)
        .to_ascii_lowercase()
        .as_str()
    {
        "pig" => "pig",
        "sheep" => "sheep",
        "cow" => "cow",
        "chicken" => "chicken",
        "zombie" | "giant" => "zombie",
        "zombie_armored" => "zombie.armored",
        "zombie_pigman" | "pigzombie" => "zombie.pig",
        "skeleton" => "skeleton",
        "creeper" => "creeper",
        "spider" => "spider",
        "slime" => "slime.inner",
        "ghast" => "ghast",
        "squid" => "squid",
        "wolf" => "wolf",
        "scorpion" => "scorpion",
        "snowman" => "snowman",
        "deer" => "deer",
        _ => "pig",
    }
}

fn is_statue(id: u16) -> bool {
    matches!(
        id,
        1010 | 1012 | 1014 | 1016 | 1018 | 1020 | 1075 | 1077 | 1079 | 1081
    )
}

// TileEntityFlag.sway is transient. Track only loaded flags, including those
// outside the camera frustum. Rendering twice at the same tick must not advance it.
#[derive(Default)]
struct FlagSway {
    world: (usize, i64, i32),
    tick: u64,
    phases: std::collections::HashMap<BlockPos, (i32, bool)>,
}

impl FlagSway {
    fn begin(&mut self, world: (usize, i64, i32), tick: u64) {
        if self.world != world || tick < self.tick {
            self.phases.clear();
        }
        for (sway, seen) in self.phases.values_mut() {
            *sway = sway.wrapping_add((tick - self.tick) as i32);
            *seen = false;
        }
        self.world = world;
        self.tick = tick;
    }

    fn angle(&mut self, pos: BlockPos, partial: f32, intensity: f32) -> f32 {
        let (sway, seen) = self.phases.entry(pos).or_insert_with(|| {
            use std::sync::atomic::{AtomicU64, Ordering};
            // Java Random() combines a seed uniquifier with the clock.
            static SEED: AtomicU64 = AtomicU64::new(8682522807148012);
            // Keep the previous value as the seed on both Rust 1.90 and current stable.
            let mut unique = SEED.load(Ordering::Relaxed);
            loop {
                let next = unique.wrapping_mul(1181783497276652981);
                match SEED.compare_exchange_weak(unique, next, Ordering::Relaxed, Ordering::Relaxed)
                {
                    Ok(_) => break,
                    Err(current) => unique = current,
                }
            }
            let mut rng = bta_core::rng::JavaRandom::new(unique as i64 ^ crate::cli::random_seed());
            (rng.next_int_bounded(100), true)
        });
        *seen = true;
        let phase = (f64::from(*sway as f32 + partial) / 1.5 % std::f64::consts::TAU) as f32;
        (f64::from(phase).sin() * f64::from(intensity) * 2.) as f32
    }

    fn finish(&mut self) {
        self.phases.retain(|_, (_, seen)| *seen);
    }
}

thread_local! {
    static FLAG_SWAY: std::cell::RefCell<FlagSway> = Default::default();
}

/// Every renderable tile entity at a `visible` position; the chest at `open_chest` lifts
/// its lid. Decoding is the expensive part, so distant ones are skipped before it.
pub(crate) fn render(
    sim: &Sim,
    partial: f32,
    open_chest: Option<BlockPos>,
    visible: impl Fn(BlockPos) -> bool,
) -> Vec<TileEntityRender> {
    let mut wind = None;
    let world = (
        std::ptr::from_ref(sim) as usize,
        sim.world.generator.seed,
        sim.dimension,
    );
    FLAG_SWAY.with_borrow_mut(|state| state.begin(world, sim.ticks));
    let rendered = sim
        .world
        .tile_entity_tags()
        .filter_map(|(pos, tag)| {
            let id = sim.world.block(pos);
            // Distant flags still advance their sway.
            if id != FLAG && !visible(pos) {
                return None;
            }
            if id == 523 {
                let block = u16::try_from(tag.get_int("blockId")?).ok()?;
                if block == 523 || block == 0 || block >= 16384 {
                    return None;
                }
                let meta = tag.get_int("blockData")? as u8;
                let dir = bta_world::Direction::ALL.get(tag.get_int("facing")? as usize)?;
                let (x, y, z) = dir.normal();
                let extending = tag.get_byte("extending") == Some(1);
                // TileEntityMovingPistonBlock.progressSigned uses thirds for rendering.
                let age = tag.get_int("lifetime").unwrap_or(0) as f32;
                let progress = age * (1. / 3.) + partial.min(1.) * (1. / 3.);
                if progress >= 1. {
                    return None;
                }
                let distance = if extending {
                    progress - 1.
                } else {
                    1. - progress
                };
                // A retracting source leaves the extended bit on the placeholder.
                let source =
                    !extending && matches!(block, 520 | 521 | 524) && sim.world.meta(pos) & 64 != 0;
                return Some(TileEntityRender {
                    pos,
                    kind: TileEntityKind::MovingBlock {
                        block: if source { 522 } else { block },
                        meta,
                        offset: [x, y, z].map(|n| n as f32 * distance),
                        half_head: if source {
                            progress >= 0.5
                        } else {
                            matches!(block, 522 | 525) && progress < 0.5
                        },
                        retracting_base: source.then_some(block),
                    },
                });
            }
            if id == bta_world::ids::BASKET {
                let level = bta_world::containers::basket_fill_level(tag, &sim.world.blocks);
                return (level > 0).then_some(TileEntityRender {
                    pos,
                    kind: TileEntityKind::Basket { level },
                });
            }
            if !is_sign(id)
                && !matches!(id, 920..=923)
                && id != MOB_SPAWNER
                && !CHEST_IDS.contains(&id)
                && !is_statue(id)
                && id != FLAG
            {
                return None;
            }
            let c = Container::decode(tag)?;
            let meta = sim.world.meta(pos);
            let kind = match c {
                Container::Sign(lines) if is_sign(id) => TileEntityKind::Sign {
                    paint: matches!(id, SIGN_POST_PAINTED | SIGN_WALL_PAINTED).then_some(meta >> 4),
                    picture: tag
                        .get_int("Picture")
                        .and_then(|n| u8::try_from(n).ok())
                        .unwrap_or(0),
                    ink: tag
                        .get_int("Color")
                        .filter(|n| (0..=15).contains(n))
                        .unwrap_or(15) as u8,
                    glowing: tag.get_byte("Glowing").is_some_and(|n| n != 0),
                    lines,
                    wall: matches!(id, SIGN_WALL | SIGN_WALL_PAINTED),
                    rotation: meta & 15,
                },
                Container::JarButterfly { color } if matches!(id, 920..=923) => {
                    let (y, yaw, flap) = sim.world.jar_pose(pos, partial);
                    TileEntityKind::JarButterfly {
                        color,
                        y,
                        yaw,
                        flap,
                    }
                }
                Container::MobSpawner { entity_id, .. } if id == MOB_SPAWNER => {
                    if entity_id.is_empty() || entity_id.eq_ignore_ascii_case("none") {
                        return None;
                    }
                    TileEntityKind::MobSpawner {
                        mob: spawner_model(&entity_id).to_string(),
                        rotation: sim.world.spawner_rotation(pos, partial),
                    }
                }
                Container::Chest(_) if CHEST_IDS.contains(&id) => TileEntityKind::Chest {
                    lid_angle: if open_chest == Some(pos) { 1.0 } else { 0.0 },
                    facing: meta & 3,
                    double: (meta >> 2) & 3 != 0,
                },
                Container::Statue { pose, armor, held } => TileEntityKind::Statue {
                    material: match id {
                        1010 => "stone",
                        1012 => "basalt",
                        1014 => "limestone",
                        1016 => "granite",
                        1018 => "marble",
                        1020 => "pigman",
                        1075 => "slate",
                        1077 => "permafrost",
                        1079 => "netherrack",
                        1081 => "gloomstone",
                        _ => return None,
                    },
                    facing: meta & 15,
                    pose,
                    held,
                    armor: armor.map(|stack| {
                        stack
                            .and_then(|item| super::effects::armor_material(&sim.registry, item.id))
                    }),
                },
                Container::Flag {
                    pixels,
                    colors,
                    flipped,
                } if id == FLAG => {
                    let [direction, intensity] = *wind
                        .get_or_insert_with(|| sim.world.wind_at_debug_height(sim.seasons.time));
                    TileEntityKind::Flag {
                        yaw: direction * 360.0
                            + FLAG_SWAY
                                .with_borrow_mut(|state| state.angle(pos, partial, intensity)),
                        short: sim.world.block(BlockPos {
                            y: pos.y - 1,
                            ..pos
                        }) == FLAG,
                        flipped,
                        pixels: pixels.to_vec(),
                        palette: colors.map(|c| {
                            c.filter(|s| s.id == bta_world::ids::DYE)
                                .map_or([255; 3], |s| flag_rgb(s.meta))
                        }),
                    }
                }
                _ => return None,
            };
            Some(TileEntityRender { pos, kind })
        })
        .collect();
    FLAG_SWAY.with_borrow_mut(FlagSway::finish);
    rendered
}

#[cfg(test)]
mod tests {
    use super::*;
    use bta_world::{World, WorldType};

    #[test]
    fn present_statues_signs_and_spawners() {
        {
            let mut sway = FlagSway::default();
            let a = BlockPos { x: 0, y: 1, z: 0 };
            let b = BlockPos { x: 1, ..a };
            let world = (1, 123, 0);
            sway.begin(world, 10);
            sway.phases.insert(a, (0, true));
            sway.phases.insert(b, (3, true));
            assert_eq!(sway.angle(a, 0., 1.), 0.);
            assert_eq!(sway.angle(b, 0., 1.), (2_f64.sin() * 2.) as f32);
            sway.begin(world, 11);
            assert_eq!(sway.angle(a, 0.5, 0.5), 1_f64.sin() as f32);
            sway.finish();
            assert!(!sway.phases.contains_key(&b));
            sway.begin(world, 11);
            assert_eq!(sway.angle(a, 0.5, 0.5), 1_f64.sin() as f32);
            sway.angle(b, 0., 1.);
            assert!((0..100).contains(&sway.phases[&b].0));
            sway.begin(world, 12);
            sway.finish();
            assert!(sway.phases.is_empty());
            sway.angle(a, 0., 1.);
            sway.begin((1, 123, -1), 12);
            assert!(sway.phases.is_empty());
        }
        {
            let mut sim = Sim::new(World::new(5, WorldType::Flat)).unwrap();
            sim.world
                .ensure_chunk(bta_world::ChunkPos { x: 0, z: 0 })
                .unwrap();
            for (i, base) in [520, 521, 524].into_iter().enumerate() {
                let p = BlockPos {
                    x: 4,
                    y: 12,
                    z: 3 + i as i32 * 4,
                };
                let power = p.offset(bta_world::Direction::West);
                let head = p.offset(bta_world::Direction::East);
                sim.world.set_block(p, base, 5);
                for extending in [true, false] {
                    sim.world
                        .set_block(power, if extending { 434 } else { 0 }, 0);
                    // The machine tick increments lifetime before the first frame.
                    for age in 1..=2 {
                        sim.step(Default::default()).unwrap();
                        let pos = if extending { head } else { p };
                        for partial in [0., 0.5] {
                            let tiles = render(&sim, partial, None, |_| true);
                            let tile = tiles.iter().find(|te| te.pos == pos).unwrap();
                            let TileEntityKind::MovingBlock {
                                offset,
                                half_head,
                                retracting_base,
                                ..
                            } = tile.kind
                            else {
                                panic!()
                            };
                            let progress = (age as f32 + partial) / 3.;
                            let expected = if extending {
                                progress - 1.
                            } else {
                                1. - progress
                            };
                            assert!((offset[0] - expected).abs() < 1e-6);
                            assert_eq!(half_head, extending == (progress < 0.5));
                            assert_eq!(retracting_base, (!extending).then_some(base));
                        }
                    }
                    sim.step(Default::default()).unwrap();
                    assert!(
                        render(&sim, 0., None, |_| true)
                            .iter()
                            .all(|te| !matches!(te.kind, TileEntityKind::MovingBlock { .. }))
                    );
                    assert_eq!(sim.world.block(p), base);
                }
            }
            let statues = [
                (1010, "stone"),
                (1012, "basalt"),
                (1014, "limestone"),
                (1016, "granite"),
                (1018, "marble"),
                (1020, "pigman"),
                (1075, "slate"),
                (1077, "permafrost"),
                (1079, "netherrack"),
                (1081, "gloomstone"),
            ];
            use bta_render::ArmorMaterial;
            use bta_world::ItemStack;
            let held = Some(ItemStack::new(16385, 1));
            for (i, &(id, _)) in statues.iter().enumerate() {
                let pos = BlockPos {
                    x: i as i32,
                    y: 10,
                    z: 3,
                };
                assert!(sim.world.set_block(pos, id, i as u8));
                assert!(
                    sim.world
                        .set_block(BlockPos { y: 11, ..pos }, id + 1, i as u8)
                );
                assert!(sim.world.set_container(
                    pos,
                    Container::Statue {
                        pose: (i % 9) as u8,
                        armor: [
                            None,
                            Some(ItemStack::new(
                                if i.is_multiple_of(2) { 16508 } else { 16501 },
                                1,
                            )),
                            None,
                            Some(ItemStack::new(16527, 1)),
                        ],
                        held,
                    }
                ));
            }
            let rendered = render(&sim, 0.0, None, |_| true);
            assert_eq!(rendered.len(), statues.len());
            for te in rendered {
                let i = te.pos.x as usize;
                assert_eq!(te.pos.y, 10);
                assert_eq!(
                    te.kind,
                    TileEntityKind::Statue {
                        material: statues[i].1,
                        facing: i as u8,
                        pose: (i % 9) as u8,
                        armor: [
                            None,
                            Some(if i.is_multiple_of(2) {
                                ArmorMaterial::Quiver
                            } else {
                                ArmorMaterial::GoldenQuiver
                            }),
                            None,
                            Some(ArmorMaterial::IceSkates),
                        ],
                        held,
                    }
                );
            }
        }
        {
            let mut s = Sim::new(World::new(5, WorldType::Flat)).unwrap();
            s.world
                .ensure_chunk(bta_world::ChunkPos { x: 0, z: 0 })
                .unwrap();
            let p = BlockPos { x: 3, y: 20, z: 3 };
            let floor = p.offset(bta_world::Direction::Down);
            assert!(s.world.set_block(floor, bta_world::ids::STONE, 0));
            s.player.position = glam::DVec3::new(3.5, 22.0, 3.5);
            s.player.pitch = 90.;
            s.inventory.slots[0] = Some(bta_world::ItemStack::new(16451, 1));
            s.step(bta_world::InputFrame {
                use_pressed: true,
                ..Default::default()
            })
            .unwrap();
            assert_eq!(s.world.block(p), SIGN_POST);
            assert!(s.finish_sign_edit(
                p,
                [
                    "hello".into(),
                    "a very long sign line".into(),
                    String::new(),
                    "d".into()
                ],
                4
            ));
            let Some(Container::Sign(lines)) = s.world.container(p) else {
                panic!("missing sign");
            };
            assert_eq!(lines[0], "hello");
            assert_eq!(lines[1].chars().count(), 15);
            let q = BlockPos { x: 5, y: 10, z: 5 };
            assert!(s.world.set_block(q, MOB_SPAWNER, 0));
            let r = render(&s, 0.0, None, |_| true);
            assert!(r.iter().any(|t| t.pos == p
            && matches!(&t.kind, TileEntityKind::Sign { lines, wall: false, picture: 4, .. } if lines[0] == "hello")));
            assert!(r.iter().any(|t| t.pos == q
                && matches!(&t.kind, TileEntityKind::MobSpawner { mob, .. } if mob == "pig")));
            // Distant tile entities are skipped, except flags, which keep swaying.
            let flag = BlockPos { x: 9, ..q };
            assert!(s.world.set_block(flag, FLAG, 0));
            let near = render(&s, 0., None, |at| at == q);
            let positions: Vec<_> = near.iter().map(|t| t.pos).collect();
            assert!(positions.contains(&q) && positions.contains(&flag) && positions.len() == 2);
            assert!(s.world.set_block(flag, 0, 0));
            assert_eq!(s.world.spawner_rotation(q, 0.5), 0.);
            let jar = BlockPos { x: 7, ..q };
            for color in 0..4 {
                for (meta, height) in [(0, 0.125), (1, 0.5)] {
                    assert!(s.world.set_block(jar, 920 + color, meta));
                    let tiles = render(&s, 0., None, |_| true);
                    let tile = tiles.iter().find(|t| t.pos == jar).unwrap();
                    assert!(matches!(tile.kind, TileEntityKind::JarButterfly {
                        color: c, y, yaw: 0., flap: 27.5,
                    } if u16::from(c) == color && y == height));
                }
            }
            s.step(Default::default()).unwrap();
            let angle = s.world.spawner_rotation(q, 1.);
            assert!((angle - 10000. / 220.).abs() < 1e-5);
            assert_eq!(s.world.spawner_rotation(q, 0.5), angle / 2.);
            assert_ne!(s.world.jar_pose(jar, 0.), (0.5, 0., 27.5));
            s.player.position.y = 45.;
            s.step(Default::default()).unwrap();
            assert_eq!(s.world.spawner_rotation(q, 0.5), angle);
            for id in [641, 874, 870, 871, 872, 873] {
                assert!(s.world.set_block(jar, id, 0));
                assert!(!render(&s, 0., None, |_| true).iter().any(|t| t.pos == jar));
            }
            // BLOCK-51: no preview entity for a blank spawner.
            for id in ["none", ""] {
                s.world.set_container(
                    q,
                    Container::MobSpawner {
                        entity_id: id.into(),
                        delay: 20,
                    },
                );
                assert!(!render(&s, 0., None, |_| true).iter().any(|t| t.pos == q));
            }
            assert_eq!(spawner_model("minecraft:zombie_pigman"), "zombie.pig");
        }
    }
}
