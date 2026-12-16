mod catalog;
use super::{jar_present, live_oracle, oracle_jar};
use bta_core::{registry::*, rng::JavaRandom};
use bta_world::{
    inventory::{Furnace, MiningProperties},
    machines::{BlastFurnace, Trommel},
    *,
};
use std::process::Command;

fn spec(s: &str) -> ItemStackSpec {
    let parts: Vec<_> = s.split(',').collect();
    ItemStackSpec {
        id: parts[0].into(),
        amount: parts[1].parse().unwrap(),
        meta: parts[2].parse().unwrap(),
    }
}
fn stack(s: &str) -> Option<ItemStack> {
    (s != "-").then(|| {
        let st = spec(s);
        ItemStack::with_meta(st.id.parse().unwrap(), st.amount, st.meta)
    })
}
fn export_registry(args: &[&str]) -> Vec<u8> {
    let cmd = Command::new(if cfg!(windows) { "python" } else { "python3" })
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/machine_registry.py"
        ))
        .arg(oracle_jar())
        .args(args)
        .output()
        .unwrap();
    assert!(
        cmd.status.success(),
        "{}",
        String::from_utf8_lossy(&cmd.stderr)
    );
    cmd.stdout
}

fn registry() -> RegistryBundle {
    let mut reg = RegistryBundle::default();
    for line in String::from_utf8(export_registry(&[])).unwrap().lines() {
        let s: Vec<_> = line.split_whitespace().collect();
        match s[0] {
            "I" => {
                let id = s[1].parse().unwrap();
                reg.items.push(ItemDef {
                    id,
                    namespace_id: s[2].into(),
                    translation_key: String::new(),
                    max_stack_size: s[3].parse().unwrap(),
                    max_damage: 0,
                    has_subtypes: false,
                    is_block_item: id < 16384,
                    block_id: (id < 16384).then_some(id),
                    icon_texture: None,
                });
                let props = reg.item_properties.entry(id).or_default();
                props.fuel_ticks = s[4].parse().unwrap();
                props.mining_speed = s[5].parse().unwrap();
            }
            "P" => {
                let id = s[1].parse().unwrap();
                let hardness = s[4].parse().unwrap();
                reg.blocks.push(BlockDef {
                    id,
                    namespace_id: s[2].into(),
                    translation_key: String::new(),
                    material: s[3].into(),
                    hardness,
                    blast_resistance: s[5].parse().unwrap(),
                    light_block: 255,
                    light_emission: 0,
                    material_color: 0,
                    is_solid_render: true,
                    is_cube_shaped: true,
                    is_collidable: true,
                    is_translucent: false,
                    is_liquid: false,
                    is_replaceable: false,
                    friction: 0.6,
                    render_layer: 0,
                    bounds: [0., 0., 0., 1., 1., 1.],
                    particle_texture: None,
                    tint_source: String::new(),
                });
                reg.block_properties.insert(
                    id,
                    BlockProperties {
                        blast_resistance: s[5].parse().unwrap(),
                        mining_level: s[6].parse::<i32>().ok().filter(|&n| n > 0),
                        tags: s[7..].iter().map(|s| s.to_string()).collect(),
                        // The synthetic full-cube registry must let stone relay power.
                        blocks_motion: id == ids::STONE,
                        ..Default::default()
                    },
                );
            }
            "G" => {
                reg.item_groups
                    .insert(s[1].into(), s[2..].iter().map(|st| spec(st)).collect());
            }
            "D" => {
                let dest = match s[1] {
                    "minecraft:smelting" => &mut reg.recipes,
                    "minecraft:smelting/blast" => &mut reg.blast_furnace_recipes,
                    _ => &mut reg.trommel_recipes,
                };
                dest.push(RecipeDef {
                    name: s[2].into(),
                    recipe_type: s[1].into(),
                    output: (s[3] != "-").then(|| spec(s[3])),
                    inputs: s[4..]
                        .iter()
                        .map(|st| match st.strip_prefix('#') {
                            Some(k) => RecipeIngredient {
                                stack: None,
                                group: Some(k.into()),
                            },
                            None => RecipeIngredient {
                                stack: Some(spec(st)),
                                group: None,
                            },
                        })
                        .collect(),
                    symbols: Default::default(),
                    pattern: vec![],
                    weighted_outputs: vec![],
                });
            }
            "W" => reg
                .trommel_recipes
                .last_mut()
                .unwrap()
                .weighted_outputs
                .push(WeightedOutputSpec {
                    stack: spec(s[1]),
                    weight: s[2].parse().unwrap(),
                    min_yield: s[3].parse().unwrap(),
                    max_yield: s[4].parse().unwrap(),
                    meta_range: (s.len() == 7)
                        .then(|| [s[5].parse().unwrap(), s[6].parse().unwrap()]),
                }),
            _ => panic!("{line}"),
        }
    }
    reg
}
#[test]
#[ignore = "slow live JVM oracle; run with --ignored or gate.py --parity"]
fn live_gameplay() {
    if !jar_present() {
        return;
    }
    let bytes = live_oracle(&[vec!["gameplay".into(), "FLAT".into(), "0".into()]]);
    let rows = String::from_utf8(bytes).unwrap();
    let reg = registry();
    assert_eq!(
        (
            reg.recipes.len(),
            reg.blast_furnace_recipes.len(),
            reg.trommel_recipes.len()
        ),
        (27, 60, 9)
    );
    let mut counts = [0; 5];
    let mut trommel_input = None;
    let plain = RegistryBundle::default();
    let blocks = BlockTable::default();
    for line in rows.lines() {
        let s: Vec<_> = line.split_whitespace().collect();
        match s[0] {
            "M" => {
                let id = s[1].parse().unwrap();
                let tool = s[2].parse().unwrap();
                let p = MiningProperties::for_block(
                    &plain,
                    id,
                    (tool != 0).then(|| ItemStack::new(tool, 1)),
                );
                assert_eq!(
                    p,
                    MiningProperties::for_block(
                        &reg,
                        id,
                        (tool != 0).then(|| ItemStack::new(tool, 1))
                    ),
                    "{line}"
                );
                let h = blocks.hardness(id);
                assert_eq!(h, s[3].parse::<f32>().unwrap(), "{line}");
                assert_eq!(p.speed, s[4].parse::<f32>().unwrap(), "{line}");
                assert_eq!(p.harvestable, s[5] == "true", "{line}");
                assert_eq!(p.silk_touch, s[6] == "true", "{line}");
                assert_eq!(p.progress(h, 1.), s[7].parse::<f32>().unwrap(), "{line}");
                counts[0] += 1;
            }
            "X" => {
                let id = s[1].parse().unwrap();
                let mut world = World::new(0, WorldType::Flat);
                world.ensure_chunk(ChunkPos { x: 0, z: 0 }).unwrap();
                for x in 3..=13 {
                    for y in 59..=69 {
                        for z in 3..=13 {
                            world.set_block(BlockPos { x, y, z }, id, 0);
                        }
                    }
                }
                let positions = bta_world::explosion::affected_blocks(
                    &world,
                    &reg,
                    glam::DVec3::new(8.5, 64.5, 8.5),
                    4.,
                    &mut JavaRandom::new(9981),
                );
                let mut actual: Vec<_> = positions
                    .iter()
                    .map(|p| format!("{},{},{}", p.x, p.y, p.z))
                    .collect();
                actual.sort();
                assert_eq!(actual, s[3..], "{id}");
                counts[1] += 1;
            }
            "F" | "B" => {
                let a = stack(s[1]);
                let b = stack(s[2]);
                let ticks = s[5].parse::<u16>().unwrap();
                let (result, burn) = if s[0] == "F" {
                    counts[2] += 1;
                    let mut f = Furnace {
                        input: a,
                        fuel: Some(ItemStack::new(ids::COAL, 1)),
                        ..Default::default()
                    };
                    for _ in 0..ticks {
                        f.tick(&reg);
                    }
                    assert!(f.input.is_none());
                    (f.output, f.burn_ticks)
                } else {
                    counts[3] += 1;
                    let mut f = BlastFurnace {
                        slots: [b, a, Some(ItemStack::new(16488, 1)), None],
                        ..Default::default()
                    };
                    for _ in 0..ticks {
                        f.tick(&reg);
                    }
                    assert!(f.slots[..2].iter().all(Option::is_none), "{line}");
                    (f.slots[3], f.burn_ticks)
                };
                assert_eq!(result, stack(s[4]), "{line}");
                assert_eq!(burn, s[6].parse::<i16>().unwrap(), "{line}");
            }
            "T" => trommel_input = stack(s[1]),
            "R" => {
                let mut random = JavaRandom::new(42);
                for expected in &s[1..] {
                    let mut t = Trommel {
                        slots: [
                            trommel_input,
                            None,
                            None,
                            None,
                            Some(ItemStack::new(ids::COAL, 1)),
                        ],
                        ..Default::default()
                    };
                    for _ in 0..49 {
                        assert!(t.tick(&reg, &mut random).is_none());
                    }
                    assert_eq!(
                        t.tick(&reg, &mut random),
                        stack(expected),
                        "input {trommel_input:?}"
                    );
                }
                counts[4] += 1;
            }
            "FUEL" => {
                let id = s[1].parse().unwrap();
                assert_eq!(
                    reg.item_props(id).unwrap().fuel_ticks,
                    s[2].parse::<i32>().unwrap(),
                    "{line}"
                );
                assert_eq!(
                    BlastFurnace::fuel_ticks(id),
                    s[3].parse::<u16>().unwrap(),
                    "{line}"
                );
            }
            "A" => {
                let id = s[1].parse().unwrap();
                if let Some(piece) = inventory::armor_properties(id) {
                    assert_eq!(piece.weight * piece.resist[0], s[2].parse::<f32>().unwrap());
                    assert_eq!(piece.durability, s[3].parse::<i16>().unwrap());
                    assert_eq!(piece.weight * piece.resist[3], s[4].parse::<f32>().unwrap());
                } else {
                    assert!((16556..=16561).contains(&id));
                } // Wolf armor
            }
            "E" => {
                let k = entities::MobSpecies::ALL
                    .iter()
                    .find(|k| **k as u8 == s[1].parse::<u8>().unwrap())
                    .unwrap()
                    .properties();
                assert_eq!(
                    (k.max_health, k.width, k.height, k.attack_strength),
                    (
                        s[2].parse().unwrap(),
                        s[3].parse().unwrap(),
                        s[4].parse().unwrap(),
                        s[5].parse().unwrap()
                    )
                );
            }
            "WIRE" | "TORCH" | "DELAY" | "PISTON" => circuit(&s),

            _ => panic!("{line}"),
        }
    }
    assert_eq!(counts, [55, 3, 27, 60, 9]);
}

fn circuit(s: &[&str]) {
    use ids::*;
    let mut sim = Sim::new(World::new(0, WorldType::Flat)).unwrap();
    for x in -1..=1 {
        sim.world.ensure_chunk(ChunkPos { x, z: 0 }).unwrap();
    }
    let p = |x, y, z| BlockPos { x, y, z };
    for x in -2..=19 {
        sim.world.set_block(p(x, 14, 0), STONE, 0);
    }
    match s[0] {
        "WIRE" => {
            for x in 0..17 {
                sim.world.set_block(p(x, 15, 0), REDSTONE_WIRE, 0);
            }
            sim.world.set_block(p(-1, 15, 0), LEVER_COBBLE_STONE, 21);
            sim.step(Default::default()).unwrap();
            for (i, power) in s[1..].iter().enumerate() {
                assert_eq!(
                    sim.world.meta(p(i as i32, 15, 0)) & 15,
                    power.parse::<u8>().unwrap()
                );
            }
            sim.world.set_block(p(-1, 15, 0), AIR, 0);
            sim.step(Default::default()).unwrap();
            for x in 0..17 {
                assert_eq!(sim.world.meta(p(x, 15, 0)) & 15, 0);
            }
        }
        "TORCH" => {
            sim.world.set_block(p(-1, 15, 0), STONE, 0);
            sim.world.set_block(p(-2, 15, 0), LEVER_COBBLE_STONE, 18);
            sim.world.set_block(p(-1, 16, 0), REDSTONE_TORCH_ACTIVE, 5);
            // Edits before a step happen at Java runtime R, so an update
            // scheduled with delay d runs during the d-th step.
            for _ in 1..s[2].parse::<usize>().unwrap() {
                sim.step(Default::default()).unwrap();
                assert_eq!(sim.world.block(p(-1, 16, 0)), REDSTONE_TORCH_ACTIVE);
            }
            sim.step(Default::default()).unwrap();
            assert_eq!(sim.world.block(p(-1, 16, 0)), s[1].parse::<u16>().unwrap());
        }
        "DELAY" => {
            let dest = p(6, 20, 0);
            // Match the oracle floor and support the simulated floor lever.
            sim.world.set_block(p(6, 19, 0), STONE, 0);
            sim.world.set_block(p(6, 19, 1), STONE, 0);
            sim.world
                .set_block(dest, REPEATER_IDLE, s[1].parse::<u8>().unwrap() << 2);
            sim.world.set_block(p(6, 20, 1), LEVER_COBBLE_STONE, 21);
            for _ in 1..s[2].parse::<usize>().unwrap() {
                sim.step(Default::default()).unwrap();
                assert_eq!(sim.world.block(dest), REPEATER_IDLE);
            }
            sim.step(Default::default()).unwrap();
            assert_eq!(sim.world.block(dest), REPEATER_ACTIVE);
        }
        "PISTON" => {
            let n = s[1].parse::<i32>().unwrap();
            let info = s[2].parse::<usize>().unwrap();
            for x in 1..=n {
                sim.world.set_block(p(x, 18, 0), STONE, 0);
            }
            if n < 0 {
                sim.world.set_block(p(1, 18, 0), OBSIDIAN, 0);
            }
            assert_eq!(
                redstone::piston_push_length(&sim.world, p(0, 18, 0), Direction::East),
                (info & 128 == 0).then_some(info & 63)
            );
        }
        _ => unreachable!(),
    }
}

fn step(sim: &mut Sim, n: usize) {
    for _ in 0..n {
        sim.step(InputFrame::default()).unwrap();
    }
}

fn use_item(sim: &mut Sim) {
    sim.step(InputFrame {
        use_pressed: true,
        ..Default::default()
    })
    .unwrap();
}

fn with_mob(key: &str, pos: [f64; 3], hp: i16, tamed: bool, sitting: bool, id: u64) -> World {
    use bta_core::nbt::NbtTag as Tag;
    let mut world = World::new(0, WorldType::Flat);
    let mut chunk = world.generator.generate(0, 0);
    // Inert paintings advance the live entity IDs used to seed the wolf's RNG.
    chunk.entities.extend((1..id).map(|_| {
        Tag::Compound(
            [
                ("id".into(), Tag::String("minecraft:painting".into())),
                (
                    "Pos".into(),
                    Tag::List {
                        elem_tag: 6,
                        items: [0.5, 7., 0.5].map(Tag::Double).into(),
                    },
                ),
            ]
            .into(),
        )
    }));
    chunk.entities.push(Tag::Compound(
        [
            ("id".into(), Tag::String(format!("minecraft:{key}"))),
            (
                "Pos".into(),
                Tag::List {
                    elem_tag: 6,
                    items: pos.map(Tag::Double).into(),
                },
            ),
            ("Health".into(), Tag::Short(hp)),
            ("BtaRustTamed".into(), Tag::Byte(tamed.into())),
            ("Sitting".into(), Tag::Byte(sitting.into())),
        ]
        .into(),
    ));
    world.insert_chunk(chunk, false);
    // The chunks within 32 blocks, which the mob needs to tick.
    world
        .ensure_chunks((-2..=2).flat_map(|x| (-2..=2).map(move |z| ChunkPos { x, z })))
        .unwrap();
    world
}

fn test_wolf(row: &[&str], reg: &RegistryBundle) {
    use bta_world::entities::{MobSpecies, WorldEntityKind};
    use glam::DVec3;
    let assist = row[0] == "ASSIST";
    let attacking = assist && row[2] == "true";
    let roam = row[0] == "ROAM";
    let sitting = if roam {
        row[2] == "true"
    } else {
        (assist || row[0] == "FOLLOW") && row[1] == "true"
    };
    let wolf_pos = if row[0] == "FOLLOW" {
        [12.5, 7., 4.5]
    } else if roam {
        [8.5, 7., 4.5]
    } else if assist {
        [5.3, 7., 5.6]
    } else {
        [4.5, 7., 6.]
    };
    let world = with_mob(
        "wolf",
        wolf_pos,
        if row[0] == "ANGRY" { 8 } else { 1 },
        !matches!(row[0], "ANGRY" | "TAME"),
        sitting,
        if roam { row[1].parse().unwrap() } else { 1 },
    );
    let mut sim = Sim::with_registry(world, std::sync::Arc::new(reg.clone())).unwrap();
    sim.player.position = DVec3::new(4.5, 7., 4.5);
    sim.player.pitch = if assist { 0. } else { 30. };
    let wolf = |s: &Sim| {
        s.extended_entities()
            .find(|e| e.pose.kind == WorldEntityKind::Mob(MobSpecies::Wolf))
            .unwrap()
    };
    match row[0] {
        "ROAM" => {
            for x in 0..16 {
                for z in 0..16 {
                    sim.world
                        .set_block(BlockPos { x, y: 6, z }, bta_world::ids::GRASS, 0);
                }
            }
            let before = wolf(&sim).pose.position;
            step(&mut sim, 1);
            let after = wolf(&sim).pose.position;
            assert_eq!(
                (after.x - before.x).hypot(after.z - before.z) > 0.01,
                row[3] == "true",
                "{row:?}"
            );
        }
        "FOLLOW" => {
            step(&mut sim, 20);
            assert_eq!(
                wolf(&sim).pose.position.x < 12.4,
                row[2] == "true",
                "{row:?}"
            );
        }
        "TAME" => {
            sim.player.set_creative(true);
            sim.inventory.slots[0] = Some(ItemStack::new(16480, 1));
            use_item(&mut sim);
            let e = wolf(&sim);
            assert_eq!(
                e.data.get("BtaRustTamed") == Some(&bta_core::nbt::NbtTag::Byte(1)),
                row[1] == "true" && row[4] == "true"
            );
            assert_eq!(
                e.data.get("Sitting") == Some(&bta_core::nbt::NbtTag::Byte(1)),
                row[2] == "true"
            );
            assert_eq!(e.health.unwrap(), row[3].parse::<i32>().unwrap());
            assert!(sim.unlocked_achievements().is_empty() && row.len() == 5);
        }
        "MEAT" => {
            sim.inventory.slots[0] = Some(ItemStack::new(row[1].parse().unwrap(), 2));
            use_item(&mut sim);
            assert_eq!(
                wolf(&sim).health.unwrap(),
                row[2].parse::<i32>().unwrap(),
                "{row:?}"
            );
            assert_eq!(
                sim.inventory.slots[0].unwrap().count,
                row[3].parse::<u16>().unwrap()
            );
        }
        "SIT" => {
            for state in &row[1..] {
                use_item(&mut sim);
                assert_eq!(
                    wolf(&sim).data.get("Sitting") == Some(&bta_core::nbt::NbtTag::Byte(1)),
                    *state == "true"
                );
            }
        }
        "ANGRY" => {
            sim.step(InputFrame {
                attack_held: true,
                pitch: Some(30.),
                ..Default::default()
            })
            .unwrap();
            assert_eq!(
                wolf(&sim).data.get("Angry") == Some(&bta_core::nbt::NbtTag::Byte(1)),
                row[1] == "true"
            );
        }
        "ASSIST" => {
            // A passive target isolates the owner's attack. A zombie in melee range
            // triggers defense, with and without a sitting wolf.
            let species = if attacking {
                MobSpecies::Cow
            } else {
                MobSpecies::Zombie
            };
            let id = sim.entities.spawn_extended(
                WorldEntityKind::Mob(species),
                DVec3::new(4.5, 7., 5.8),
                DVec3::ZERO,
            );
            let health = |s: &Sim| {
                s.extended_entities()
                    .find(|e| e.pose.id == id)
                    .unwrap()
                    .health
                    .unwrap()
            };
            let original = health(&sim);
            if !attacking {
                // The oracle calls player.alert directly. A live zombie first
                // acquires the player, then attacks on its next AI tick.
                let before = sim.player.health;
                sim.step(InputFrame::default()).unwrap();
                assert_eq!(sim.player.health, before);
                assert_ne!(wolf(&sim).target, Some(id));
            }
            sim.step(InputFrame {
                attack_held: attacking,
                pitch: Some(20.),
                ..Default::default()
            })
            .unwrap();
            assert_eq!(wolf(&sim).target == Some(id), row[4] == "true", "{row:?}");
            if !attacking && row[4] == "true" {
                assert!(
                    health(&sim) < original,
                    "defending wolf should bite the attacker"
                );
            }
        }
        _ => unreachable!(),
    }
}

fn machines_edge(row: &[&str], reg: &RegistryBundle) {
    use bta_world::{containers::Container, entities::WorldEntityKind, sim::ParticleKind};
    use ids::*;
    let mut sim = Sim::with_registry(
        World::new(0, WorldType::Flat),
        std::sync::Arc::new(reg.clone()),
    )
    .unwrap();
    let p = BlockPos { x: 4, y: 8, z: 6 };
    let east = p.offset(Direction::East);
    let ahead = east.offset(Direction::East);
    let lever = p.offset(Direction::West);
    // The oracle reports push/pull eligibility. Inspect the final payload after
    // two half steps and tile completion, not the temporary moving block.
    const SETTLED: usize = 3;
    match row[0] {
        "PUSH" => {
            let id = row[1].parse().unwrap();
            sim.world.set_block(east, id, 0);
            sim.world.set_block(p, 521, 5);
            sim.world.set_block(lever.offset(Direction::Down), STONE, 0);
            sim.world.set_block(lever, LEVER_COBBLE_STONE, 21);
            step(&mut sim, SETTLED);
            let encoded: usize = row[2].parse().unwrap();
            assert_eq!(
                sim.world.block(ahead),
                if encoded & 128 == 0 { id } else { AIR },
                "{row:?}"
            );
        }
        "PULL" => {
            let id: u16 = row[1].parse().unwrap();
            sim.world.set_block(p, 521, 128 | 64 | 8 | 5);
            sim.world.set_block(east, 522, 5 | 8);
            sim.world.set_block(ahead, id, 0);
            let mut slots = [None; 27];
            slots[0] = Some(ItemStack::new(DIAMOND, 3));
            if id == CHEST_PLANKS_OAK {
                sim.world.set_container(ahead, Container::Chest(slots));
            }
            step(&mut sim, SETTLED);
            let pulled = row[2] == "1";
            assert_eq!(
                sim.world.block(east),
                if pulled { id } else { AIR },
                "{row:?}"
            );
            assert_eq!(sim.world.block(ahead), if pulled { AIR } else { id });
            if id == CHEST_PLANKS_OAK && pulled {
                assert_eq!(sim.world.container(east).unwrap().slots(), slots);
            }
        }
        "NOTES" | "INST" => {
            sim.player.position = glam::DVec3::new(4.5, 7., 4.5);
            sim.world.set_block(p, NOTE_BLOCK, 0);
            if row[0] == "NOTES" {
                for meta in &row[1..] {
                    use_item(&mut sim);
                    assert_eq!(sim.world.meta(p) & 63, meta.parse::<u8>().unwrap() & 63);
                }
            } else {
                sim.world
                    .set_block(p.offset(Direction::Down), row[1].parse().unwrap(), 0);
                use_item(&mut sim);
                assert!(
                    sim.drain_particles().iter().any(|e| e.kind
                        == ParticleKind::Note {
                            pitch: 1,
                            instrument: row[2].parse().unwrap()
                        }),
                    "{row:?}"
                );
            }
        }
        "TOGGLES" => {
            let support = p.offset(Direction::Down);
            sim.world.set_block(support, STONE, 0);
            sim.world.set_block(p, REDSTONE_TORCH_ACTIVE, 5);
            for (i, v) in row[1..].iter().enumerate() {
                sim.world.set_block(
                    support.offset(Direction::West),
                    LEVER_COBBLE_STONE,
                    if i % 2 == 0 { 18 } else { 2 },
                );
                step(&mut sim, 3);
                assert_eq!(sim.world.block(p), v.parse::<u16>().unwrap(), "toggle {i}");
            }
        }
        "DISP" => {
            let mut item = ItemStack::new(row[1].parse().unwrap(), 1);
            item.meta = match row[3] {
                "minecraft:water" => 257,
                "minecraft:lava" => 513,
                _ => 0,
            };
            sim.world.set_block(p, DISPENSER, 5);
            let mut slots = [None; 9];
            slots[0] = Some(item);
            sim.world.set_container(p, Container::Dispenser(slots));
            sim.world.set_block(lever.offset(Direction::Down), STONE, 0);
            sim.world.set_block(lever, LEVER_COBBLE_STONE, 21);
            step(&mut sim, 5);
            let expected = match row[2] {
                "ProjectileArrow" => WorldEntityKind::Arrow,
                "ProjectileSnowball" => WorldEntityKind::Snowball,
                "ProjectileEgg" => WorldEntityKind::Egg,
                "EntityItem" => WorldEntityKind::Dropped(item),
                other => panic!("{other}"),
            };
            assert!(
                sim.extended_entities().any(|e| e.pose.kind == expected),
                "{row:?}"
            );
            assert!(
                sim.world
                    .container(p)
                    .unwrap()
                    .slots()
                    .iter()
                    .all(Option::is_none)
            );
        }
        _ => unreachable!(),
    }
}

fn progression_edge(row: &[&str], reg: &RegistryBundle) {
    use bta_world::{containers::Container, entities::WorldEntityKind};
    let mut reg = reg.clone();
    let mob = match row[1] {
        "MobZombie" => Some("zombie"),
        "MobCow" => Some("cow"),
        "MobSlime" => Some("slime"),
        _ => None,
    };
    let id: u16 = row[1].parse().unwrap_or(0);
    let world = mob.map_or_else(
        || World::new(0, WorldType::Flat),
        |m| with_mob(m, [4.5, 7., 5.7], 1, false, false, 1),
    );
    if row[0] == "CRAFT" {
        let item_spec = |id: u16| ItemStackSpec {
            id: reg
                .items
                .iter()
                .find(|i| i.id == id)
                .unwrap()
                .namespace_id
                .clone(),
            amount: 1,
            meta: 0,
        };
        reg.recipes.push(RecipeDef {
            name: "test recipe".into(),
            recipe_type: "minecraft:crafting/shapeless".into(),
            pattern: vec![],
            symbols: Default::default(),
            inputs: vec![RecipeIngredient {
                stack: Some(item_spec(ids::DIRT)),
                group: None,
            }],
            output: Some(item_spec(id)),
            weighted_outputs: vec![],
        });
    }
    let mut sim = Sim::with_registry(world, std::sync::Arc::new(reg)).unwrap();
    sim.player.position = glam::DVec3::new(4.5, 7., 4.5);
    match row[0] {
        "CRAFT" => {
            sim.inventory.slots[0] = Some(ItemStack::new(ids::DIRT, 1));
            sim.step(InputFrame {
                commands: vec![InputCommand::Craft("test recipe".into())],
                ..Default::default()
            })
            .unwrap();
            assert!(sim.inventory.slots.iter().flatten().any(|s| s.id == id));
        }
        "SMELT" => {
            let p = BlockPos { x: 4, y: 8, z: 6 };
            sim.world.set_block(p, ids::FURNACE_STONE_IDLE, 0);
            sim.world.set_container(
                p,
                Container::Furnace(Furnace {
                    output: Some(ItemStack::new(id, 1)),
                    ..Default::default()
                }),
            );
            assert!(sim.click_container_slot(p, 2, None));
        }
        "PICKUP" => {
            // The chunks within 32 blocks, which the drop needs to tick.
            sim.world
                .ensure_chunks((-2..=2).flat_map(|x| (-2..=2).map(move |z| ChunkPos { x, z })))
                .unwrap();
            sim.entities.spawn_extended(
                WorldEntityKind::Dropped(ItemStack::new(id, 1)),
                sim.player.position,
                glam::DVec3::ZERO,
            );
            step(&mut sim, 11);
            assert!(sim.inventory.slots.iter().flatten().any(|s| s.id == id));
        }
        "KILL" => {
            sim.step(InputFrame {
                attack_held: true,
                pitch: Some(32.),
                ..Default::default()
            })
            .unwrap();
        }
        _ => unreachable!(),
    }
    let got: Vec<_> = sim
        .unlocked_achievements()
        .iter()
        .map(String::as_str)
        .collect();
    assert_eq!(got, row[2..], "{row:?}");
}

#[test]
#[ignore = "slow live JVM oracle; run with --ignored or gate.py --parity"]
fn live_gameplay_edges() {
    if !jar_present() {
        return;
    }
    let java = live_oracle(&[
        vec!["edges".into(), "FLAT".into(), "0".into()],
        vec!["edges".into(), "NETHER_DEFAULT".into(), "0".into()],
    ]);
    let mut reg = registry();
    for row in String::from_utf8(java).unwrap().lines() {
        let s: Vec<_> = row.split_whitespace().collect();
        match s[0] {
            "ENTER" => {
                let mut sim = Sim::with_registry(
                    World::new(0, WorldType::Nether),
                    std::sync::Arc::new(reg.clone()),
                )
                .unwrap();
                sim.step(InputFrame::default()).unwrap();
                let keys = sim
                    .unlocked_achievements()
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>();
                assert_eq!(keys, s[1..]);
            }
            "ACH" => reg.achievements.push(AchievementDef {
                id: s[1].into(),
                key: s[1].strip_prefix("minecraft:").unwrap().into(),
                name_key: String::new(),
                desc_key: String::new(),
                parent_key: None,
                icon_item_id: 0,
                icon_meta: 0,
                page: None,
                x: None,
                y: None,
                is_special: false,
                is_secret: false,
                clientside: false,
            }),
            "PUSH" | "PULL" | "NOTES" | "INST" | "TOGGLES" | "DISP" => machines_edge(&s, &reg),
            "FOLLOW" | "ROAM" | "TAME" | "MEAT" | "SIT" | "ANGRY" | "ASSIST" => test_wolf(&s, &reg),
            "CRAFT" | "SMELT" | "PICKUP" | "KILL" => progression_edge(&s, &reg),
            _ => panic!("{row}"),
        }
    }
}

#[test]
#[ignore = "slow live JVM oracle; run with --ignored or gate.py --parity"]
fn live_nether_seam_lighting() {
    if !jar_present() {
        return;
    }
    for (kind, key) in [
        (WorldType::Nether, "NETHER_DEFAULT"),
        (WorldType::NetherBeta173, "NETHER_BETA_173"),
    ] {
        let java = live_oracle(&[vec![
            "light".into(),
            key.into(),
            "12345".into(),
            "-5".into(),
            "-5".into(),
        ]]);
        let mut world = World::new(12345, kind);
        for z in -6..=-4 {
            for x in -6..=-4 {
                world.insert_chunk(world.generator.generate(x, z), false);
            }
        }
        let mut tunnel = false;
        for row in String::from_utf8(java).unwrap().lines() {
            let (tag, numbers) = row.split_once(' ').unwrap();
            let n: Vec<i32> = numbers
                .split_whitespace()
                .map(|n| n.parse().unwrap())
                .collect();
            match tag {
                "NAT" => {
                    let p = BlockPos {
                        x: n[0],
                        y: n[1],
                        z: n[2],
                    };
                    assert_eq!(world.block(p), n[3] as u16, "{key} {row}");
                    assert_eq!(
                        world.packed_light(p),
                        (16 * n[4] + n[5]) as u8,
                        "{key} {row}"
                    );
                }
                "LIGHT" => {
                    if !tunnel {
                        for x in 8..=23 {
                            for y in 49..=51 {
                                for z in 7..=9 {
                                    world.set_block(
                                        BlockPos {
                                            x: x - 80,
                                            y,
                                            z: z - 80,
                                        },
                                        if (9..23).contains(&x) && y == 50 && z == 8 {
                                            ids::AIR
                                        } else {
                                            ids::STONE
                                        },
                                        0,
                                    );
                                }
                            }
                        }
                        tunnel = true;
                    }
                    world.set_block(
                        BlockPos {
                            x: -65,
                            y: 50,
                            z: -72,
                        },
                        n[0] as u16,
                        0,
                    );
                    for (x, light) in (9..23).zip(&n[1..]) {
                        assert_eq!(
                            world.packed_light(BlockPos {
                                x: x - 80,
                                y: 50,
                                z: -72
                            }),
                            *light as u8,
                            "{key} {row} x={x}"
                        );
                    }
                }
                _ => panic!("{row}"),
            }
        }
        assert!(tunnel);
    }
}
