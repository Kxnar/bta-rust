use super::*;
use crate::entities::{MobSpecies, WorldEntityKind};
use bta_core::registry::{AchievementDef, BlockDef, ItemDef};

fn achievement(key: &str, parent: Option<&str>) -> AchievementDef {
    AchievementDef {
        id: format!("minecraft:achievement/{key}"),
        key: format!("achievement/{key}"),
        name_key: String::new(),
        desc_key: String::new(),
        parent_key: parent.map(|key| format!("achievement/{key}")),
        icon_item_id: 0,
        icon_meta: 0,
        page: None,
        x: None,
        y: None,
        is_special: false,
        is_secret: false,
        clientside: false,
    }
}

fn setup(achievements: &[(&str, Option<&str>)]) -> Sim {
    let mut reg = crate::inventory::fallback_registry();
    reg.achievements = achievements
        .iter()
        .map(|&(key, parent)| achievement(key, parent))
        .collect();
    Sim::with_registry(World::new(555, WorldType::Flat), Arc::new(reg)).unwrap()
}

fn count(sim: &Sim, key: &str) -> i64 {
    sim.stats()
        .get(&format!("minecraft:achievement/{key}"))
        .copied()
        .unwrap_or_default()
}

#[test]
fn achievements_core_collection_and_armor() {
    {
        let mut sim = setup(&[
            ("acquire_iron", None),
            ("down_the_drain", Some("acquire_iron")),
        ]);
        let pos = BlockPos { x: 4, y: 10, z: 4 };
        sim.world.ensure_chunk(pos.chunk()).unwrap();
        sim.world.set_block(pos, 600, 0);
        for x in 2..=6 {
            for z in 2..=6 {
                for y in 11..=12 {
                    sim.world
                        .set_block(BlockPos { x, y, z }, FLUID_WATER_STILL, 0);
                }
            }
        }
        let (_, meshes) = sim.tick_machines();
        assert_eq!(meshes, [pos]);
        let stack = ItemStack::new(16468, 1);
        sim.entities.spawn(
            EntityKind::Dropped(stack),
            DVec3::new(4.5, 11.4, 4.5),
            DVec3::ZERO,
        );
        sim.player.position = DVec3::new(0.5, 10., 0.5);
        sim.entities
            .tick_actors(&sim.world, sim.player.position, false);
        sim.tick_meshes(&meshes);
        assert_eq!(count(&sim, "down_the_drain"), 0);
        sim.restore_achievement_unlocks(["achievement/acquire_iron"]);
        sim.tick_meshes(&meshes);
        assert_eq!(count(&sim, "down_the_drain"), 1);
        sim.player.position.x = 16.;
        sim.tick_meshes(&meshes);
        assert_eq!(count(&sim, "down_the_drain"), 1);
        sim.player.position.x = 0.5;
        let side = pos.offset(Direction::East);
        sim.world.set_block(side, FLUID_WATER_STILL, 0);
        sim.tick_meshes(&meshes);
        assert_eq!(count(&sim, "down_the_drain"), 1);
        sim.world.set_block(side, AIR, 0);
        sim.world.set_block(pos, 601, 0);
        for (filter, expected) in [
            (None, 1),
            (Some(ItemStack::new(STONE, 1)), 1),
            (Some(stack), 2),
        ] {
            sim.world.set_container(pos, Container::MeshGold { filter });
            sim.tick_meshes(&meshes);
            assert_eq!(count(&sim, "down_the_drain"), expected);
            assert_eq!(
                physics::drop_collides(&sim.world, pos, 601, stack),
                filter != Some(stack)
            );
        }
        assert_eq!(
            sim.drain_achievement_toasts(),
            ["minecraft:achievement/down_the_drain"]
        );
    }
    {
        let mut registry = crate::inventory::fallback_registry();
        registry.achievements = vec![achievement("enter_nether", None)];
        let mut sim =
            Sim::with_registry(World::new(555, WorldType::Nether), Arc::new(registry)).unwrap();
        assert_eq!(count(&sim, "enter_nether"), 0);
        sim.step(Default::default()).unwrap();
        assert_eq!(count(&sim, "enter_nether"), 1);
        sim.step(Default::default()).unwrap();
        assert_eq!(count(&sim, "enter_nether"), 2);
        assert_eq!(
            sim.drain_achievement_toasts(),
            ["minecraft:achievement/enter_nether"]
        );
    }
    {
        let mut sim = setup(&[
            ("open_inventory", None),
            ("build_pickaxe", Some("open_inventory")),
            ("build_better_pickaxe", Some("build_pickaxe")),
        ]);
        sim.player.score = 79;
        let pickaxe = ItemStack::new(TOOL_PICKAXE_STONE, 1);

        sim.receive_item(pickaxe, true);
        assert_eq!(count(&sim, "build_pickaxe"), 0);
        assert!(sim.drain_achievement_toasts().is_empty());

        sim.restore_achievement_unlocks(["achievement/open_inventory"]);
        assert_eq!(count(&sim, "open_inventory"), 1);
        sim.receive_item(pickaxe, true);
        assert_eq!(count(&sim, "build_pickaxe"), 1);
        assert_eq!(count(&sim, "build_better_pickaxe"), 0);
        sim.receive_item(pickaxe, true);
        assert_eq!(count(&sim, "build_pickaxe"), 2);
        assert_eq!(count(&sim, "build_better_pickaxe"), 1);
        assert_eq!(
            sim.drain_achievement_toasts(),
            [
                "minecraft:achievement/build_pickaxe",
                "minecraft:achievement/build_better_pickaxe"
            ]
        );
        assert_eq!(sim.player.score, 79);
    }
    {
        let mut sim = setup(&[("collect_stone", None)]);
        let stones = [
            (1, "stone"),
            (2, "basalt"),
            (4, "granite"),
            (3, "limestone"),
            (7, "permafrost"),
        ];
        for (id, name) in stones {
            Arc::make_mut(&mut sim.registry).blocks.push(BlockDef {
                id,
                namespace_id: format!("minecraft:block/{name}"),
                translation_key: String::new(),
                hardness: 1.5,
                blast_resistance: 10.,
                light_block: 255,
                light_emission: 0,
                material: "stone".into(),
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
            sim.progress
                .stats
                .insert(format!("minecraft:block/{name}_stat_mined"), 0);
        }
        sim.picked_up_item(ItemStack::new(COBBLE_STONE, 1), true);
        for (id, _) in stones {
            assert_eq!(count(&sim, "collect_stone"), 0);
            sim.harvested_block(id);
        }
        assert_eq!(count(&sim, "collect_stone"), 1);
    }
    {
        let mut sim = setup(&[("obtain_steel", None)]);
        let steel = ItemStack::new(16498, 3);
        sim.smelted_item(steel);
        assert_eq!(count(&sim, "obtain_steel"), 0);
        sim.receive_item(steel, true);
        assert_eq!(count(&sim, "obtain_steel"), 1);
        sim.picked_up_item(steel, true);
        assert_eq!(count(&sim, "obtain_steel"), 2);
    }
    {
        let mut sim = setup(&[
            ("crush_blocks", None),
            ("all_music_discs", None),
            ("caught_em_all", None),
            ("collect_pumice", None),
        ]);
        let ids = (16520..=16523).chain(18384..=18395);
        for id in ids {
            let namespace_id = format!("minecraft:item/{id}");
            Arc::make_mut(&mut sim.registry).items.push(ItemDef {
                id,
                namespace_id: namespace_id.clone(),
                translation_key: String::new(),
                max_stack_size: 1,
                max_damage: 0,
                has_subtypes: false,
                is_block_item: false,
                block_id: None,
                icon_texture: None,
            });
            sim.progress
                .stats
                .insert(format!("{namespace_id}_stat_picked_up"), 0);
        }
        for (ids, award) in [
            (16520..=16523, "caught_em_all"),
            (18384..=18395, "all_music_discs"),
        ] {
            for id in ids.clone() {
                assert_eq!(count(&sim, award), 0);
                sim.picked_up_item(ItemStack::new(id, 3), id != *ids.end());
            }
            assert_eq!(count(&sim, award), 0);
            sim.picked_up_item(ItemStack::new(*ids.end(), 2), true);
            assert_eq!(count(&sim, award), 1);
            assert_eq!(
                sim.stats()[&format!("minecraft:item/{}_stat_picked_up", ids.end())],
                1
            );
        }
        sim.picked_up_item(ItemStack::new(232, 1), true);
        assert_eq!(count(&sim, "collect_pumice"), 0);
        sim.picked_up_item(ItemStack::new(233, 1), true);
        sim.picked_up_item(ItemStack::new(ICE, 1), true);
        assert_eq!(count(&sim, "collect_pumice"), 1);
        assert_eq!(count(&sim, "crush_blocks"), 1);
    }
    {
        let mut sim = setup(&[
            ("repair_armor", None),
            ("get_chainmail", Some("repair_armor")),
            ("all_armor_types", None),
        ]);
        sim.receive_item(ItemStack::new(16430, 1), true);
        assert_eq!(count(&sim, "repair_armor"), 1);
        assert_eq!(count(&sim, "get_chainmail"), 0);
        sim.player.armor = [16430, 16431, 16432, 16433].map(|id| Some(ItemStack::new(id, 1)));
        sim.player.armor[0].as_mut().unwrap().meta = 1;
        sim.armor_slot_changed();
        assert_eq!(count(&sim, "get_chainmail"), 0);
        sim.player.armor[0].as_mut().unwrap().meta = 0;
        sim.armor_slot_changed();
        assert_eq!(count(&sim, "get_chainmail"), 1);
        sim.player.armor = [16426, QUIVER, 16436, 16441].map(|id| Some(ItemStack::new(id, 1)));
        sim.armor_slot_changed();
        assert_eq!(count(&sim, "all_armor_types"), 1);
    }
}

#[test]
fn achievements_travel_biomes_and_riding() {
    {
        let mut sim = setup(&[("on_a_rail", None)]);
        sim.receive_item(ItemStack::new(540, 1), true);
        sim.player.position = DVec3::new(0.25, 14., 0.);
        sim.mounted = Some(sim.entities.spawn_extended(
            WorldEntityKind::Minecart,
            sim.player.position,
            DVec3::ZERO,
        ));

        sim.record_mounted_travel(sim.player.position, DVec3::new(0.75, 14., 0.));
        sim.record_mounted_travel(sim.player.position, DVec3::new(999.99, 14., 0.));
        assert_eq!(count(&sim, "on_a_rail"), 0);
        sim.record_mounted_travel(sim.player.position, DVec3::new(1000., 14., 0.));
        assert_eq!(count(&sim, "on_a_rail"), 1);
        sim.end_riding();
        sim.record_mounted_travel(sim.player.position, DVec3::new(1100., 14., 0.));
        assert_eq!(count(&sim, "on_a_rail"), 1);
    }
    {
        use bta_core::chunk::{ChunkData, ChunkSection};

        let entries = [
            ("sulfur_pools", "discover_sulfurpools"),
            ("volcanic_islands", "discover_volcanicislands"),
            ("crystal_plains", "discover_crystalforest"),
            ("crystal_forest", "discover_crystalforest"),
            ("old_world.desert", "discover_oldworld"),
            ("old_world", "discover_oldworld"),
        ];
        for (biome, award) in entries {
            let mut sim = setup(&[(award, None)]);
            sim.player.position = DVec3::new(24.5, 12.0, 8.5);
            let mut chunk = ChunkData {
                x_pos: 1,
                ..Default::default()
            };
            let mut section = ChunkSection::new(0);
            section.set_biome(8, 12, 8, 2);
            chunk.sections[0] = Some(Box::new(section));
            chunk
                .biome_registry
                .insert(format!("minecraft:nether.{biome}"), 2);
            sim.world.insert_chunk(chunk, false);
            assert_eq!(
                sim.world
                    .biome_at(BlockPos::from_coords(sim.player.position.to_array())),
                Some(format!("minecraft:nether.{biome}").as_str())
            );

            sim.ticks = 100;
            sim.record_nether_progress();
            assert_eq!(count(&sim, award), 0);
            sim.dimension = 1;
            sim.ticks = 99;
            sim.record_nether_progress();
            assert_eq!(count(&sim, award), 0);
            sim.ticks = 100;
            sim.record_nether_progress();
            assert_eq!(count(&sim, award), 1, "{biome}");
        }
    }
    {
        let mut sim = setup(&[("fast_travel", None)]);
        sim.record_dimension_transition(DVec3::new(0.75, 64., 0.));
        sim.record_dimension_transition(DVec3::new(8000., 64., 0.));
        assert_eq!(count(&sim, "fast_travel"), 0);
        sim.record_dimension_transition(DVec3::new(16000.01, 64., 0.));
        assert_eq!(count(&sim, "fast_travel"), 1);
        sim.player.dead = true;
        sim.record_dimension_transition(DVec3::new(25000., 64., 0.));
        assert_eq!(count(&sim, "fast_travel"), 1);
    }
    {
        let mut sim = setup(&[("fly_pig", None)]);
        sim.player.position = DVec3::new(8.5, 20., 8.5);
        let pig = sim.entities.spawn(
            EntityKind::Passive(entities::MobKind::Pig),
            sim.player.position,
            DVec3::ZERO,
        );
        sim.mounted = Some(pig);
        for _ in 0..30 {
            sim.step(Default::default()).unwrap();
        }
        assert_eq!(count(&sim, "fly_pig"), 1);
    }
}

#[test]
fn achievements_acid_and_combat_encounters() {
    {
        let mut sim = setup(&[
            ("light_sign", None),
            ("get_sensed", None),
            ("flingVent", None),
            ("explode_stacked_vent", None),
        ]);
        let p = BlockPos { x: 8, y: 9, z: 8 };
        sim.world.ensure_chunk(p.chunk()).unwrap();
        sim.world.set_block(p, 710, 0);
        sim.inventory.slots[0] = Some(ItemStack::new(16476, 2));
        assert!(sim.use_sign(p));
        assert!(!sim.use_sign(p));
        assert_eq!(count(&sim, "light_sign"), 1);

        sim.world.set_block(p, 500, Direction::West as u8);
        sim.player.position = DVec3::new(10.5, 9., 8.5);
        sim.update_sensors();
        assert_eq!(count(&sim, "get_sensed"), 0);
        sim.player.position.x = 6.5;
        sim.update_sensors();
        assert_eq!(count(&sim, "get_sensed"), 1);

        sim.world.set_block(p, THERMAL_VENT, 0);
        let top = p.offset(Direction::Up);
        let stack = ItemStack::new(THERMAL_VENT, 1);
        sim.inventory.slots[0] = Some(stack);
        sim.place_held_block_at(
            RaycastHit {
                pos: p,
                face: Direction::Up,
                distance: 2.,
            },
            stack,
            0.5,
            &mut Vec::new(),
        );
        assert_eq!(sim.world.block(top), THERMAL_VENT);
        sim.player.position = DVec3::new(8.5, 11., 8.5);
        for _ in 0..32 {
            sim.tick_vent(top);
            if count(&sim, "flingVent") > 0 {
                break;
            }
        }
        assert_eq!(count(&sim, "flingVent"), 1);
        assert_eq!(count(&sim, "explode_stacked_vent"), 1);
    }
    for (depth, key) in [(0, "acid_sulfur_conversion"), (2, "acid_stone_generation")] {
        let mut sim = setup(&[("collect_acid", None), (key, Some("collect_acid"))]);
        sim.player.position = DVec3::new(8.5, 7., 5.5);
        sim.player.yaw = 0.;
        sim.player.pitch = 0.;
        let p = BlockPos { x: 8, y: 8, z: 8 };
        sim.world.ensure_chunk(p.chunk()).unwrap();
        sim.world.set_block(p, FLUID_ACID_STILL, 0);
        sim.inventory.slots[0] = Some(ItemStack::new(16562, 1));
        sim.use_bucket(&mut Vec::new());
        assert_eq!(count(&sim, "collect_acid"), 1);
        sim.world.set_block(p.offset(Direction::South), STONE, 0);
        sim.use_bucket(&mut Vec::new());
        assert_eq!(sim.world.block(p), FLUID_ACID_FLOWING);
        let target = if depth == 0 {
            p
        } else {
            let q = p.offset(Direction::East);
            sim.world.set_block(q, FLUID_ACID_FLOWING, depth);
            q
        };
        sim.world
            .set_block(target.offset(Direction::East), FLUID_WATER_STILL, 0);
        sim.neighborhood_fluids(target, true);
        assert_eq!(count(&sim, key), 1, "{key}");
    }
    {
        let mut sim = setup(&[("acid_cobble_conversion", None)]);
        let stone = ItemStack::new(STONE, 1);
        sim.crafted_recipe(stone, false);
        sim.smelted_item(stone);
        assert_eq!(count(&sim, "acid_cobble_conversion"), 0);
        sim.crafted_recipe(stone, true);
        assert_eq!(count(&sim, "acid_cobble_conversion"), 1);
    }
    {
        let mut sim = setup(&[("acid_bath", None), ("swim_nether", None)]);
        sim.player.movement_stats.acid = true;
        for _ in 0..200 {
            sim.record_player_movement();
        }
        assert_eq!(count(&sim, "acid_bath"), 0);
        sim.record_player_movement();
        assert_eq!(count(&sim, "acid_bath"), 1);
        sim.player.movement_stats.acid = false;
        sim.record_player_movement();
        sim.player.movement_stats.acid = true;
        sim.record_player_movement();
        assert_eq!(count(&sim, "acid_bath"), 1);

        // Player.acidTick: hasInvulnerablePlayer resets acidStandingTicks.
        for mode in [Gamemode::Creative, Gamemode::Spectator] {
            let mut sim = setup(&[("acid_bath", None)]);
            sim.player.gamemode = mode;
            sim.player.movement_stats.acid = true;
            for _ in 0..201 {
                sim.record_player_movement();
            }
            assert_eq!(count(&sim, "acid_bath"), 0, "{mode:?}");
            assert_eq!(sim.progress.acid_contact_ticks, 0, "{mode:?}");
            assert!(sim.drain_achievement_toasts().is_empty(), "{mode:?}");
        }
        {
            let mut sim = setup(&[("acid_bath", None)]);
            sim.player.movement_stats.acid = true;
            for _ in 0..200 {
                sim.record_player_movement();
            }
            assert_eq!(sim.progress.acid_contact_ticks, 200);
            sim.player.gamemode = Gamemode::Spectator;
            sim.record_player_movement();
            assert_eq!(sim.progress.acid_contact_ticks, 0);
            assert_eq!(count(&sim, "acid_bath"), 0);
            sim.player.gamemode = Gamemode::Survival;
            for _ in 0..200 {
                sim.record_player_movement();
            }
            assert_eq!(count(&sim, "acid_bath"), 0);
            sim.record_player_movement();
            assert_eq!(count(&sim, "acid_bath"), 1);
        }
        for mode in [Gamemode::Hardcore, Gamemode::Adventure] {
            let mut sim = setup(&[("acid_bath", None)]);
            sim.player.gamemode = mode;
            sim.player.movement_stats.acid = true;
            for _ in 0..200 {
                sim.record_player_movement();
            }
            assert_eq!(count(&sim, "acid_bath"), 0, "{mode:?}");
            sim.record_player_movement();
            assert_eq!(count(&sim, "acid_bath"), 1, "{mode:?}");
        }
        {
            let mut sim = setup(&[("acid_bath", None)]);
            sim.player.gamemode = Gamemode::Spectator;
            let feet = BlockPos::from_coords(sim.player.position.to_array());
            sim.world.ensure_chunk(feet.chunk()).unwrap();
            sim.world.set_block(feet, FLUID_ACID_STILL, 0);
            sim.world
                .set_block(feet.offset(Direction::Up), FLUID_ACID_STILL, 0);
            for _ in 0..201 {
                sim.step(Default::default()).unwrap();
            }
            assert!(sim.player.movement_stats.acid);
            assert_eq!(sim.progress.acid_contact_ticks, 0);
            assert_eq!(count(&sim, "acid_bath"), 0);
            assert!(sim.drain_achievement_toasts().is_empty());
        }

        sim.dimension = 1;
        sim.player.movement_stats.delta = DVec3::new(0.01, 0., 0.);
        sim.player.movement_stats.water = true;
        sim.player.movement_stats.submerged = true;
        sim.record_player_movement();
        assert_eq!(count(&sim, "swim_nether"), 0);
        sim.player.movement_stats.submerged = false;
        sim.record_player_movement();
        assert_eq!(count(&sim, "swim_nether"), 1);
    }
    {
        use crate::bucket::BucketContent::{Acid, Water};
        let mut sim = setup(&[
            ("acid_stone_generation", None),
            ("acid_sulfur_conversion", None),
        ]);
        let conversion = BlockPos { x: 8, y: 14, z: 8 };
        let nearby = BlockPos {
            x: conversion.x + 16,
            ..conversion
        };
        sim.note_fluid_placement(Water, nearby);
        sim.ticks = 240;
        sim.record_acid_hardening(conversion, STONE);
        sim.record_acid_hardening(conversion, SULFUR);
        assert_eq!(count(&sim, "acid_stone_generation"), 0);
        assert_eq!(count(&sim, "acid_sulfur_conversion"), 1);
        sim.ticks += 1;
        sim.record_acid_hardening(conversion, SULFUR);
        assert_eq!(count(&sim, "acid_sulfur_conversion"), 1);

        sim.note_fluid_placement(Acid, nearby);
        sim.dimension = 1;
        sim.record_acid_hardening(conversion, STONE);
        assert_eq!(count(&sim, "acid_stone_generation"), 0);
        sim.dimension = 0;
        sim.record_acid_hardening(conversion, STONE);
        assert_eq!(count(&sim, "acid_stone_generation"), 1);
        sim.note_fluid_placement(
            Acid,
            BlockPos {
                x: nearby.x + 1,
                ..nearby
            },
        );
        sim.record_acid_hardening(conversion, STONE);
        assert_eq!(count(&sim, "acid_stone_generation"), 1);
    }
    {
        use entities::MobSpecies::*;
        let mut sim = setup(&[("kill_enemy", None)]);
        sim.progress.stats.insert("minecraft:kills_mob".into(), 0);
        sim.record_mob_kill(Ghast);
        sim.record_mob_kill(Slime);
        assert_eq!(count(&sim, "kill_enemy"), 0);
        sim.record_mob_kill(Snowman);
        assert_eq!(count(&sim, "kill_enemy"), 1);
        assert_eq!(sim.stats()["minecraft:kills_mob"], 3);
        assert_eq!(sim.player.score, 1400);
    }
    {
        use crate::entities::MobSpecies::{Cow, Deer, Zombie};
        let mut sim = setup(&[]);
        sim.player.set_creative(false);
        let cow = "minecraft:encounter_minecraft_cow";
        let deer = "minecraft:encounter_minecraft_deer";
        let zombie = "minecraft:encounter_minecraft_zombie";
        let snowman = "minecraft:encounter_minecraft_snowman";
        for key in [cow, deer, zombie, snowman] {
            sim.progress.stats.insert(key.into(), 0);
        }

        let pos = sim.player.position;
        let target = WorldEntityKind::Mob(Cow);
        let id = sim
            .entities
            .spawn_extended(target, pos + DVec3::X, DVec3::ZERO);
        sim.entities
            .spawn_extended(WorldEntityKind::Mob(Deer), pos + DVec3::Y * 3., DVec3::ZERO);
        sim.entities
            .spawn_extended(WorldEntityKind::Mob(Zombie), pos - DVec3::Z, DVec3::ZERO);
        sim.record_contacts();
        sim.record_contacts();
        assert_eq!(sim.stats()[cow], 2);
        assert_eq!(sim.stats()[deer], 0);
        assert_eq!(sim.stats()[zombie], 2);
        sim.attack_actor(id, target);
        sim.attack_actor(id, target);
        assert_eq!(sim.stats()[cow], 4);

        sim.player.position += DVec3::X * 10.;
        for i in 0..2 {
            assert_eq!(hurt(&mut sim, Zombie, 2), i == 0);
        }
        hurt(&mut sim, Zombie, 0);
        hurt(&mut sim, MobSpecies::Snowman, 0);
        sim.record_contacts();
        assert_eq!(sim.stats()[zombie], 4);
        assert_eq!(sim.stats()[snowman], 1);
        sim.player.set_creative(true);
        hurt(&mut sim, Zombie, 2);
        sim.record_contacts();
        assert_eq!(sim.stats()[zombie], 4);
    }
}

fn hurt(sim: &mut Sim, mob: MobSpecies, amount: i32) -> bool {
    let by = crate::player::Assailant::mob(mob, sim.player.position);
    sim.player
        .hurt(2, amount, entities::DamageType::Combat, Some(by))
}

fn stat(sim: &Sim, key: &str) -> i64 {
    sim.stats().get(key).copied().unwrap_or_default()
}
fn track(sim: &mut Sim, keys: &[&str]) {
    for key in keys {
        sim.progress.stats.insert((*key).into(), 0);
    }
}

/// STAT-20: play time, jump, drop, death, damage taken and damage dealt.
#[test]
fn stat_counters_and_most_wanted() {
    // IAccumulatable returns success when the second slab fills the cell.
    {
        let mut registry = crate::inventory::fallback_registry();
        let mut slab = registry.items[0].clone();
        slab.id = 154;
        slab.block_id = Some(154);
        slab.namespace_id = "minecraft:block/slab_planks_oak_painted".into();
        let used = format!("{}_stat_used", slab.namespace_id);
        registry.items.push(slab);
        let mut sim =
            Sim::with_registry(World::new(555, WorldType::Flat), Arc::new(registry)).unwrap();
        track(&mut sim, &[&used]);
        sim.world.blocks.palette.extend([154]);
        let pos = BlockPos { x: 8, y: 14, z: 8 };
        sim.world.set_block(pos, 154, 0x70);
        let stack = ItemStack::with_meta(154, 1, 0x70);
        sim.inventory.slots[0] = Some(stack);
        let hit = RaycastHit {
            pos,
            face: Direction::Up,
            distance: 2.,
        };
        sim.place_held_block_at(hit, stack, 0.5, &mut Vec::new());
        assert_eq!(sim.world.meta(pos), 0x71);
        assert!(sim.inventory.held().is_none());
        assert_eq!(stat(&sim, &used), 1);
    }
    {
        let mut sim = setup(&[]);
        track(
            &mut sim,
            &[
                "minecraft:playtime",
                "minecraft:jump",
                "minecraft:drop",
                "minecraft:deaths",
                "minecraft:damage_taken",
                "minecraft:damage_dealt",
            ],
        );
        sim.step(Default::default()).unwrap();
        sim.step(Default::default()).unwrap();
        assert_eq!(stat(&sim, "minecraft:playtime"), 2);

        sim.throw_player_stack(ItemStack::new(STONE, 1));
        assert_eq!(stat(&sim, "minecraft:drop"), 1);

        sim.player.stat_events.jumps = 1;
        sim.player.damage(4);
        sim.step(Default::default()).unwrap();
        assert_eq!(stat(&sim, "minecraft:jump"), 1);
        assert_eq!(stat(&sim, "minecraft:damage_taken"), 4);

        sim.player.health = 0;
        sim.player.dead = true;
        sim.step(Default::default()).unwrap();
        assert_eq!(stat(&sim, "minecraft:deaths"), 1);
    }
    {
        let mut sim = setup(&[]);
        let pickaxe = sim
            .registry
            .items
            .iter()
            .find(|item| item.id == TOOL_PICKAXE_WOOD)
            .map(|item| item.namespace_id.clone())
            .unwrap_or_default();
        if pickaxe.is_empty() {
            return;
        }
        let used = format!("{pickaxe}_stat_used");
        let broken = format!("{pickaxe}_stat_broken");
        track(&mut sim, &[&used, &broken]);
        sim.item_used(TOOL_PICKAXE_WOOD);
        sim.item_broken(TOOL_PICKAXE_WOOD);
        assert_eq!((stat(&sim, &used), stat(&sim, &broken)), (1, 1));
    }
    {
        let mut sim = setup(&[]);
        let name = sim
            .registry
            .items
            .iter()
            .find(|item| item.id == IRON_INGOT_FOR_TEST)
            .map(|item| item.namespace_id.clone());
        let Some(name) = name else { return };
        let key = format!("{name}_stat_picked_up");
        track(&mut sim, &[&key]);
        let mut target = Some(ItemStack::new(IRON_INGOT_FOR_TEST, 3));
        sim.transfer_slot(&mut target, None);
        assert_eq!(stat(&sim, &key), 1);
        assert!(target.is_none());
    }
    {
        use entities::{MobSpecies, WorldEntityKind};
        let mut sim = setup(&[
            ("enter_nether", None),
            ("most_wanted", Some("enter_nether")),
        ]);
        sim.restore_achievement_unlocks(["achievement/enter_nether"]);
        sim.world.difficulty = 2;
        let at = sim.player.position + DVec3::new(6., 0., 0.);
        // Java ticks an entity only while every chunk within 32 blocks is loaded.
        let center = BlockPos::from_coords(at.to_array()).chunk();
        for x in center.x - 2..=center.x + 2 {
            for z in center.z - 2..=center.z + 2 {
                sim.world.ensure_chunk(ChunkPos { x, z }).unwrap();
            }
        }
        for _ in 0..19 {
            let id = sim.entities.spawn_extended(
                WorldEntityKind::Mob(MobSpecies::ZombiePigman),
                at,
                DVec3::ZERO,
            );
            sim.entities
                .actor(id)
                .unwrap()
                .data
                .insert("Anger".into(), bta_core::nbt::NbtTag::Short(400));
        }
        sim.step(Default::default()).unwrap();
        assert_eq!(count(&sim, "most_wanted"), 1);
    }
}

const IRON_INGOT_FOR_TEST: u16 = 16393;
