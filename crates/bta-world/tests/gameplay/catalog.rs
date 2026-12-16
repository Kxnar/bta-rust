use super::*;

// https://bta.miraheze.org/wiki/Creative#Pick_block
// Test the actual selection command. A double slab, lit machine, upper half,
// or painted block need not produce the block ID or metadata under the cursor.
#[test]
#[ignore = "slow live JVM oracle; run with --ignored or gate.py --parity"]
fn live_catalog_pick_and_stack() {
    if !jar_present() {
        return;
    }
    let rows = live_oracle(&[vec!["catalog".into(), "FLAT".into(), "0".into()]]);
    let reg = std::sync::Arc::new(
        serde_json::from_slice::<RegistryBundle>(&export_registry(&["--full"])).unwrap(),
    );
    let mut sim = Sim::with_registry(World::new(0, WorldType::Flat), reg.clone()).unwrap();
    sim.player.set_creative(true);
    sim.execute_command("/gamerule doMobSpawning false");
    let pos = BlockPos { x: 8, y: 80, z: 8 };
    sim.player.position = glam::DVec3::new(8.5, 7., 8.5);
    sim.step(InputFrame::default()).unwrap();
    let mut blocks = std::collections::BTreeSet::new();
    let mut items = std::collections::BTreeSet::new();
    let mut used_items = std::collections::BTreeSet::new();
    let mut notes = std::collections::BTreeSet::new();
    let fallback = RegistryBundle::default();
    let mut failures = Vec::new();
    for line in std::str::from_utf8(&rows).unwrap().lines() {
        let fields: Vec<_> = line.split_whitespace().collect();
        let id = fields[1].parse().unwrap();
        match fields[0] {
            // https://bta.miraheze.org/wiki/Note_Block#Redstone_component
            // Strike a note above each material, including the special cases
            // that override material (e.g. permafrost redstone ore).
            "N" => {
                assert!(notes.insert(id));
                let note = BlockPos { x: 8, y: 8, z: 11 };
                sim.world.set_block(note.offset(Direction::Down), id, 0);
                sim.world.set_block(note, ids::NOTE_BLOCK, 0);
                sim.inventory = Inventory::default();
                let events = sim
                    .step(InputFrame {
                        use_pressed: true,
                        ..Default::default()
                    })
                    .unwrap();
                let key = events.iter().find_map(|event| match event {
                    SimEvent::WorldSound { key, .. } => key.strip_prefix("note."),
                    _ => None,
                });
                if key != Some(fields[2]) {
                    failures.push(format!("{line}: heard {key:?}"));
                }
                sim.world.set_block(note.offset(Direction::Down), 0, 0);
            }
            "B" => {
                let meta = fields[2].parse().unwrap();
                assert!(blocks.insert((id, meta)));
                sim.inventory = Inventory::default();
                sim.world.set_block(pos, id, meta);
                assert_eq!(sim.world.block(pos), id);
                sim.step(InputFrame {
                    commands: vec![InputCommand::PickBlock { pos: [8, 80, 8] }],
                    ..Default::default()
                })
                .unwrap();
                let expected = (fields[3] != "-1")
                    .then(|| (fields[3].parse().unwrap(), 1, fields[4].parse().unwrap()));
                let actual = sim.inventory.held().map(|s| (s.id, s.count, s.meta));
                if actual != expected {
                    failures.push(format!("{line}: picked {actual:?}"));
                }
            }
            "U" => {
                assert!(used_items.insert(id));
                let mut game =
                    Sim::with_registry(World::new(0, WorldType::Flat), reg.clone()).unwrap();
                game.execute_command("/gamerule doMobSpawning false");
                game.player.position = glam::DVec3::new(8.5, 7., 6.5);
                game.inventory.slots[0] = Some(ItemStack::new(id, 1));
                game.step(InputFrame {
                    yaw: Some(0.),
                    pitch: Some(40.),
                    use_pressed: true,
                    ..Default::default()
                })
                .unwrap();
                let grass = BlockPos { x: 8, y: 6, z: 8 };
                let above = grass.offset(Direction::Up);
                let actual = (
                    game.world.block(grass),
                    game.world.block(above),
                    game.world.meta(above),
                );
                let expected = (
                    fields[3].parse::<u16>().unwrap(),
                    // ItemStack.useItemOnBlock returns before the tile tick.
                    // Sim::step also lets the sensor detect the player in front.
                    match fields[4].parse::<u16>().unwrap() {
                        500 => 501,
                        block => block,
                    },
                    fields[5].parse::<u8>().unwrap(),
                );
                if actual != expected {
                    failures.push(format!("{line}: grass and placement {actual:?}"));
                }
                // Only compare consumption when the block action handled the
                // click. Otherwise the held item can still be used in air.
                if fields[2] == "true" {
                    let held = game.inventory.held().map(|s| (s.id, s.count, s.meta));
                    let expected = (fields[6] != "0")
                        .then(|| (id, fields[6].parse().unwrap(), fields[7].parse().unwrap()));
                    if held != expected {
                        failures.push(format!("{line}: held {held:?}"));
                    }
                }
            }
            "I" => {
                assert!(items.insert(id));
                let limit: u16 = fields[2].parse().unwrap();
                assert_eq!(
                    ItemStack::new(id, 1).max_stack_size(&fallback),
                    limit,
                    "fallback {line}"
                );
                let mut inventory = Inventory::default();
                assert_eq!(inventory.insert(ItemStack::new(id, limit + 1), &reg), 0);
                assert_eq!(
                    inventory.slots[0],
                    Some(ItemStack::new(id, limit)),
                    "{line}"
                );
                assert_eq!(inventory.slots[1], Some(ItemStack::new(id, 1)), "{line}");
            }
            _ => panic!("{line}"),
        }
    }
    assert_eq!(used_items.len(), 646);
    assert_eq!(items.len(), 647);
    assert_eq!(items, reg.items.iter().map(|i| i.id).collect());
    assert_eq!(notes.len(), 455);
    assert_eq!(notes, reg.blocks.iter().map(|b| b.id).collect());
    assert_eq!(blocks.len(), 455 * 6);
    survival_pickup(reg);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn survival_pickup(reg: std::sync::Arc<RegistryBundle>) {
    use bta_world::entities::EntityKind;
    use glam::DVec3;
    let mut stacks: Vec<_> = reg.items.iter().map(|i| ItemStack::new(i.id, 1)).collect();
    stacks.extend(
        reg.creative_catalog
            .iter()
            .flatten()
            .map(ItemStack::from_creative_entry),
    );
    println!("{} pickup cases", stacks.len());
    let mut sim = Sim::with_registry(World::new(887, WorldType::Empty), reg).unwrap();
    sim.execute_command("/gamerule doMobSpawning false");
    sim.player.position = DVec3::new(8.5, 10., 8.5);
    sim.player.set_creative(false);
    // Dropped entities are ticked only while the surrounding 5x5 area is loaded.
    sim.world
        .ensure_chunks((-2..=2).flat_map(|x| (-2..=2).map(move |z| ChunkPos { x, z })))
        .unwrap();
    sim.world
        .set_block(BlockPos { x: 8, y: 9, z: 8 }, ids::STONE, 0);
    for stack in stacks {
        sim.inventory.slots.fill(None);
        sim.entities
            .spawn(EntityKind::Dropped(stack), sim.player.position, DVec3::ZERO);
        for _ in 0..10 {
            sim.step(InputFrame::default()).unwrap();
        }
        assert!(sim.inventory.slots.iter().all(Option::is_none), "{stack:?}");
        sim.step(InputFrame::default()).unwrap();
        assert_eq!(
            sim.inventory
                .slots
                .iter()
                .flatten()
                .copied()
                .collect::<Vec<_>>(),
            [stack],
            "{stack:?}"
        );
        assert!(
            !sim.entities
                .render_states()
                .any(|e| matches!(e.kind, EntityKind::Dropped(_)))
        );
    }
}
