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
        ItemStack {
            id: st.id.parse().unwrap(),
            count: st.amount,
            meta: st.meta,
        }
    })
}
fn registry() -> RegistryBundle {
    let cmd = Command::new("python3")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/machine_registry.py"
        ))
        .arg(oracle_jar().canonicalize().unwrap())
        .output()
        .unwrap();
    assert!(
        cmd.status.success(),
        "{}",
        String::from_utf8_lossy(&cmd.stderr)
    );
    let mut reg = RegistryBundle::default();
    for line in String::from_utf8(cmd.stdout).unwrap().lines() {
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
                assert_eq!(burn, s[6].parse().unwrap(), "{line}");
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
                    s[2].parse().unwrap(),
                    "{line}"
                );
                assert_eq!(
                    BlastFurnace::fuel_ticks(id),
                    s[3].parse().unwrap(),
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
            for _ in 0..s[2].parse::<usize>().unwrap() {
                sim.step(Default::default()).unwrap();
                assert_eq!(sim.world.block(p(-1, 16, 0)), REDSTONE_TORCH_ACTIVE);
            }
            sim.step(Default::default()).unwrap();
            assert_eq!(sim.world.block(p(-1, 16, 0)), s[1].parse().unwrap());
        }
        "DELAY" => {
            let dest = p(6, 20, 0);
            sim.world
                .set_block(dest, REPEATER_IDLE, s[1].parse::<u8>().unwrap() << 2);
            sim.world.set_block(p(6, 20, 1), LEVER_COBBLE_STONE, 21);
            for _ in 0..s[2].parse::<usize>().unwrap() {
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
