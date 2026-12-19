use super::*;
use crate::{entities, inventory};

#[test]
fn mob_lighting_projectiles_and_poses() {
    {
        use bta_core::nbt::NbtTag as Tag;
        use entities::{Entities, MobSpecies, WorldEntityKind};
        // MODEL-01 and MODEL-02: `MobCreeper.getSwelling` and `getPowered`.
        let world = flat_area();
        let mut mobs = Entities::default();
        let creeper = WorldEntityKind::Mob(MobSpecies::Creeper);
        let id = mobs.spawn_extended(creeper, DVec3::new(5.5, 7., 5.5), DVec3::ZERO);
        let fields = mobs.data_mut(id).unwrap();
        fields.insert("powered".into(), Tag::Byte(1));
        let saved = mobs.records(None).into_values().flatten().next().unwrap();
        let mut mobs = Entities::default();
        assert!(mobs.load(&saved));
        assert!(mobs.interpolated_hostiles(0.).next().unwrap().charged);
        let mut player = crate::Player::new(DVec3::new(5.5, 7., 7.5));
        // One tick to acquire the target, then four fuse ticks.
        for tick in 1..=5 {
            mobs.begin_tick();
            mobs.update_hostiles(&world, &mut player, tick, 0);
        }
        let pose = mobs.interpolated_hostiles(0.25).next().unwrap();
        assert!(
            (pose.swelling - 3.25 / 28.).abs() < 1e-6,
            "{}",
            pose.swelling
        );
        assert!(pose.charged);
    }
    {
        use entities::{MobSpecies, WorldEntityKind};

        let mut world = flat();
        let mut mobs = entities::Entities::default();
        let feet = DVec3::new(3.5, 60., 4.5);
        for (mob, y, direct) in [
            (MobSpecies::Chicken, 60, 0x01),
            (MobSpecies::Zombie, 61, 0x11),
            (MobSpecies::Giant, 67, 0x71),
        ] {
            let id = mobs.spawn_extended(WorldEntityKind::Mob(mob), feet, DVec3::ZERO);
            let light_sample = match mob {
                MobSpecies::Chicken => {
                    mobs.interpolated_states(0.25)
                        .find(|e| e.id == id)
                        .unwrap()
                        .light_sample
                }
                MobSpecies::Zombie => {
                    mobs.interpolated_hostiles(0.25)
                        .find(|e| e.id == id)
                        .unwrap()
                        .light_sample
                }
                _ => {
                    mobs.interpolated_extras(0.25)
                        .find(|e| e.pose.id == id)
                        .unwrap()
                        .pose
                        .light_sample
                }
            };
            let sample = BlockPos::from_coords(light_sample.to_array());
            assert_eq!(sample, p(3, y, 4));
            world.set_block(sample, AIR, 0);
            world.write_light(sample, direct >> 4, direct & 15);
            assert_eq!(world.entity_light(sample), direct);
            world.set_block(sample, 140, 0); // Java's lit-interior oak slab.
            for side in crate::Direction::ALL {
                let (sky, block) = match side {
                    crate::Direction::Up => (14, 2),
                    crate::Direction::West => (4, 14),
                    crate::Direction::Down => (15, 15),
                    _ => (0, 0),
                };
                world.write_light(sample.offset(side), sky, block);
            }
            assert_eq!(world.entity_light(sample), 0xee);
        }
        {
            use entities::{Entities, WorldEntityKind};
            // `Projectile.setSize(0.25, 0.25)` and `Entity.calcLightIndex`:
            // y - heightOffset + ySlideOffset + bbHeight * 0.66, heightOffset = 0.
            let mut world = flat();
            let mut mobs = Entities::default();
            let position = DVec3::new(4.5, 10., 4.5);
            let id = mobs.spawn_extended(WorldEntityKind::Arrow, position, DVec3::X);
            let pose = mobs
                .interpolated_extras(0.25)
                .find(|e| e.pose.id == id)
                .unwrap()
                .pose;
            assert_eq!(pose.light_sample.x, position.x);
            assert_eq!(pose.light_sample.z, position.z);
            assert!((pose.light_sample.y - (position.y + 0.25 * 0.66)).abs() < 1e-12);
            let sample = BlockPos::from_coords(pose.light_sample.to_array());
            assert_eq!(sample, p(4, 10, 4));
            world.set_block(sample, AIR, 0);
            world.write_light(sample, 15, 0);
            assert_eq!(world.entity_light(sample), 0xf0);
        }
    }
    {
        use bta_core::nbt::NbtTag as Tag;
        use entities::{MobSpecies, WorldEntityKind};
        let world = flat_area();
        let mut mobs = entities::Entities::default();
        let skeleton = DVec3::new(5.5, 7., 5.5);
        let owner = mobs.spawn_extended(
            WorldEntityKind::Mob(MobSpecies::Skeleton),
            skeleton,
            DVec3::ZERO,
        );
        let mut player = crate::Player::new(DVec3::new(5.5, 7., 10.5));
        mobs.update_hostiles(&world, &mut player, 1, 0);
        mobs.update_hostiles(&world, &mut player, 2, 0);

        {
            let mut arrows = mobs
                .extended_entities()
                .filter(|e| e.pose.kind == WorldEntityKind::Arrow);
            let arrow = arrows.next().expect("skeleton fired at visible player");
            assert!(arrows.next().is_none());
            let head = f64::from(MobSpecies::Skeleton.properties().height * 0.85);
            let expected = skeleton + DVec3::new(-0.16, head - 0.1, 0.);
            assert!(arrow.pose.position.distance(expected) < 1e-6);
            assert_eq!(
                arrow.data.get("BtaRustOwner"),
                Some(&Tag::Long(owner as i64))
            );
            assert!(arrow.velocity.z > 0.4 && arrow.velocity.y > 0.);
            assert!(
                (arrow.pose.yaw - arrow.velocity.x.atan2(arrow.velocity.z).to_degrees() as f32)
                    .abs()
                    < 1e-5
            );
        }
        // MODEL-14: tick 2 fires and resets attackTime to 30. A skeleton
        // shows the arrow only when the remaining cooldown is below five.
        for tick in 3..=32 {
            mobs.update_hostiles(&world, &mut player, tick, 0);
            let pose = mobs.interpolated_hostiles(1.).next().unwrap();
            assert_eq!(pose.nocked, (28..32).contains(&tick), "tick {tick}");
        }
    }
    {
        use crate::entities::{MobSpecies, WorldEntityKind};
        let mut world = flat();
        for x in 1..15 {
            for z in 1..15 {
                for y in 7..15 {
                    world.set_block(p(x, y, z), FLUID_WATER_STILL, 0);
                }
            }
        }
        let mut sim = Sim::new(world).unwrap();
        let start = DVec3::new(8., 11., 8.);
        let id = sim.entities.spawn_extended(
            WorldEntityKind::Mob(MobSpecies::Squid),
            start,
            DVec3::ZERO,
        );
        let mut saw_pulse = false;
        let mut saw_rest = false;
        let mut swam = false;
        for _ in 0..64 {
            sim.entities
                .tick_extra(&mut sim.world, &mut sim.player, &Default::default(), false);
            let squid = sim
                .entities
                .extended_entities()
                .find(|e| e.pose.id == id)
                .unwrap();
            saw_pulse |= squid.pose.limb_swing_amount > 0.2;
            saw_rest |= squid.pose.limb_swing_amount == 0.;
            swam |= squid.pose.position.distance(start) > 0.5 && squid.pose.head_pitch < 0.;
        }
        assert!(saw_pulse && saw_rest && swam);
    }
    {
        use bta_core::nbt::NbtTag as Tag;
        let mut chunk = WorldGenerator::new(17, WorldType::Flat).generate(0, 0);
        for seed in 0..128 {
            entities::populate_animals(&mut chunk, seed);
            if !chunk.entities.is_empty() {
                break;
            }
        }
        assert!((1..=4).contains(&chunk.entities.len()));
        let mut world = flat();
        let mut mobs = entities::Entities::default();
        for tag in &chunk.entities {
            assert!(mobs.load(tag));
        }
        let mut saved = chunk.entities[0].as_compound().unwrap().clone();
        saved.insert("id".into(), Tag::String("minecraft:skeleton".into()));
        saved.insert("HurtTime".into(), Tag::Short(5));
        saved.insert(
            "Motion".into(),
            Tag::List {
                elem_tag: 6,
                items: [0.1, 0., 0.].map(Tag::Double).to_vec(),
            },
        );
        assert!(mobs.load(&Tag::Compound(saved)));
        world.ensure_chunk(ChunkPos { x: 1, z: 0 }).unwrap();
        // Mob.baseTick counts hurtTime down before the movement step.
        mobs.living_tick(
            &world,
            &entities::MobEnv {
                sky_darkness: 11,
                weather: crate::Weather::Clear,
                weather_power: 0.,
                has_sky: true,
                nether: false,
            },
        );
        mobs.tick(
            &world,
            DVec3::new(8., 7., 8.),
            &mut Inventory::default(),
            &inventory::fallback_registry(),
        );
        let state = mobs.hostile_render_states().next().unwrap();
        assert_eq!(state.kind, entities::HostileKind::Skeleton);
        assert_eq!(state.hurt_ticks, 4);
        assert!(state.limb_swing_amount > 0.);
        assert_eq!(state.limb_swing, state.limb_swing_amount);
        assert!(
            mobs.records(None)
                .values()
                .flatten()
                .any(|t| t.get_string("id") == Some("minecraft:skeleton")
                    && t.get_short("HurtTime") == Some(4))
        );
    }
    {
        use entities::{MobSpecies, WorldEntityKind};
        for (yaw, facing) in [
            (0., DVec3::Z),
            (90., DVec3::NEG_X),
            (180., DVec3::NEG_Z),
            (270., DVec3::X),
        ] {
            let mut sim = Sim::new(flat_area()).unwrap();
            sim.player.position = DVec3::new(8., 14., 8.);
            sim.inventory.slots[0] = Some(ItemStack::new(TOOL_BOW, 1));
            sim.inventory.slots[1] = Some(ItemStack::new(16390, 8));
            sim.step(InputFrame {
                yaw: Some(yaw),
                pitch: Some(0.),
                use_pressed: true,
                ..Default::default()
            })
            .unwrap();
            let arrow = sim
                .extended_entities()
                .find(|e| e.pose.kind == WorldEntityKind::Arrow)
                .unwrap();
            assert!(arrow.velocity.normalize().dot(facing) > 0.99);
            assert!((arrow.pose.position - sim.player.eye()).dot(facing) > 1.);
            let butterfly = sim.entities.spawn_extended(
                WorldEntityKind::Mob(MobSpecies::Butterfly),
                DVec3::new(8., 19., 8.),
                facing,
            );
            sim.entities
                .tick_extra(&mut sim.world, &mut sim.player, &Default::default(), false);
            let insect = sim
                .extended_entities()
                .find(|e| e.pose.id == butterfly)
                .unwrap();
            for pose in [arrow, insect] {
                let (x, z) = f64::from(pose.pose.yaw).to_radians().sin_cos();
                let motion = (pose.velocity * DVec3::new(1., 0., 1.)).normalize();
                assert!(DVec3::new(x, 0., z).dot(motion) > 0.999);
            }
        }
    }
    {
        use entities::WorldEntityKind;

        let mut sim = Sim::new(flat()).unwrap();
        sim.player.position = DVec3::new(8., 14., 8.);
        let use_item = InputFrame {
            use_pressed: true,
            ..Default::default()
        };
        let quiver = ItemStack::new(QUIVER, 1);
        let bow = ItemStack::with_meta(TOOL_BOW, 2, 384);
        sim.inventory.slots[0] = Some(bow);
        sim.inventory.slots[1] = Some(quiver);
        sim.step(use_item.clone()).unwrap();
        assert!(
            !sim.extended_entities()
                .any(|e| e.pose.kind == WorldEntityKind::Arrow)
        );
        assert_eq!(sim.inventory.held(), Some(bow));

        sim.player.armor[1] = Some(quiver);
        sim.step(use_item.clone()).unwrap();
        assert!(
            sim.extended_entities()
                .any(|e| e.pose.kind == WorldEntityKind::Arrow)
        );
        assert_eq!(sim.inventory.held(), Some(ItemStack::new(TOOL_BOW, 1)));
        assert_eq!(sim.inventory.slots[1], Some(quiver));

        for (wear, next_wear) in [(99, 100), (100, 0)] {
            sim.inventory.slots[0] = Some(ItemStack::with_meta(HANDCANNON_LOADED, 2, wear));
            sim.step(use_item.clone()).unwrap();
            assert_eq!(
                sim.inventory.held(),
                Some(ItemStack::with_meta(HANDCANNON_UNLOADED, 1, next_wear))
            );
        }
    }
    {
        use entities::{MobSpecies, WorldEntityKind};

        let mut sim = Sim::new(flat()).unwrap();
        sim.player.position = DVec3::new(8.5, 7., 8.5);
        sim.entities.spawn_extended(
            WorldEntityKind::Mob(MobSpecies::Cow),
            DVec3::new(8.5, 7., 10.5),
            DVec3::ZERO,
        );
        sim.inventory.slots[0] = Some(ItemStack::new(TOOL_PICKAXE_IRON, 1));
        let attack = InputFrame {
            attack_held: true,
            pitch: Some(12.0),
            ..Default::default()
        };
        sim.step(attack.clone()).unwrap();
        assert_eq!(sim.inventory.held().unwrap().meta, 2);
        sim.step(attack).unwrap();
        assert_eq!(sim.inventory.held().unwrap().meta, 2);
    }
}

#[test]
fn dropped_items_and_falling_blocks() {
    {
        let mut sim = Sim::new(flat_area()).unwrap();
        sim.player.position = DVec3::new(1., 12., 1.);
        for (x, n, meta) in [(8., 6, 0), (8.5, 5, 0), (8., 2, 1), (12., 2, 0)] {
            sim.entities.spawn(
                EntityKind::Dropped(ItemStack::with_meta(FOOD_APPLE, n, meta)),
                DVec3::new(x, 12., 5.),
                DVec3::ZERO,
            );
        }
        sim.item_clumping = false;
        sim.step(Default::default()).unwrap();
        assert_eq!(sim.entities.render_states().count(), 4);
        sim.item_clumping = true;
        for _ in 0..25 {
            sim.step(Default::default()).unwrap();
        }
        let stacks: Vec<_> = sim
            .entities
            .render_states()
            .filter_map(|e| match e.kind {
                EntityKind::Dropped(s) => Some((s.count, s.meta)),
                _ => None,
            })
            .collect();
        assert_eq!(stacks, [(11, 0), (2, 1), (2, 0)]);
    }
    {
        let world = flat();
        let mut entities = entities::Entities::default();
        let y = (0..16)
            .rev()
            .find(|&y| world.block(p(8, y, 8)) != AIR)
            .unwrap() as f64
            + 1.;
        entities.spawn(
            EntityKind::Dropped(ItemStack::new(DIRT, 1)),
            DVec3::new(8.5, y + 2., 8.5),
            DVec3::ZERO,
        );
        let reg = registry();
        let mut inv = Inventory::default();
        let mut first_ground = None;
        for tick in 1..40 {
            entities.begin_tick();
            entities.tick(&world, DVec3::ZERO, &mut inv, &reg);
            let actor = entities.extended_entities().next().unwrap();
            if (actor.pose.position.y - (y + 0.125)).abs() < 1e-7 {
                first_ground.get_or_insert(tick);
            }
            if first_ground.is_some() {
                assert!((actor.pose.position.y - (y + 0.125)).abs() < 1e-7);
                assert_eq!(actor.velocity.y, 0.);
            }
            assert_eq!(
                entities.interpolated_states(0.25).next().unwrap().age_ticks,
                tick as f32 + 0.25
            );
        }
        assert!(first_ground.is_some());
    }
    {
        use bta_core::nbt::NbtTag as Tag;
        let mut sim = Sim::new(flat_area()).unwrap();
        let doubles = |values: [f64; 3]| Tag::List {
            elem_tag: 6,
            items: values.into_iter().map(Tag::Double).collect(),
        };
        let item = |lifetime: i32| {
            Tag::compound([
                ("id", Tag::String("minecraft:item".into())),
                ("Pos", doubles([12.5, 7., 12.5])),
                ("Lifetime", Tag::Int(lifetime)),
                (
                    "Item",
                    Tag::Compound(save_state::write_stack(ItemStack::new(STONE, 1))),
                ),
            ])
        };
        assert!(sim.entities.load(&item(-1)));
        assert!(sim.entities.load(&item(0)));
        for _ in 0..3 {
            sim.step(InputFrame::default()).unwrap();
        }
        let lifetimes: Vec<_> = sim.entities.records(None)[&ChunkPos::default()]
            .iter()
            .map(|t| t.get_int("Lifetime"))
            .collect();
        assert_eq!(lifetimes, [Some(-1)]);
    }
    {
        // SAVE-36: Java reads a missing `hasRemovedBlock` as true.
        use bta_core::nbt::NbtTag as Tag;
        let mut sim = Sim::new(flat_area()).unwrap();
        let doubles = |values: [f64; 3]| Tag::List {
            elem_tag: 6,
            items: values.into_iter().map(Tag::Double).collect(),
        };
        let falling = |x: f64, flag: Option<u8>| {
            let mut t = Tag::compound([
                ("id", Tag::String("minecraft:falling_block".into())),
                ("Pos", doubles([x, 12.5, 4.5])),
                ("Tile", Tag::Short(SAND as i16)),
            ]);
            if let (Tag::Compound(c), Some(v)) = (&mut t, flag) {
                c.insert("hasRemovedBlock".into(), Tag::Byte(v as i8));
            }
            t
        };
        sim.world.set_block(p(4, 12, 4), SAND, 0);
        sim.world.set_block(p(8, 12, 4), SAND, 0);
        assert!(sim.entities.load(&falling(4.5, None)));
        assert!(sim.entities.load(&falling(8.5, Some(0))));
        sim.step(InputFrame::default()).unwrap();
        assert_eq!(sim.world.block(p(4, 12, 4)), SAND);
        assert_ne!(sim.world.block(p(8, 12, 4)), SAND);
    }
    {
        use crate::entities::despawn_fade_alpha;
        assert_eq!(despawn_fade_alpha(9_000, 12_000, 0.9), 1.0);
        assert_eq!(despawn_fade_alpha(9_600, 12_000, 0.0), 1.0, "window start");
        assert_eq!(despawn_fade_alpha(5, -1, 0.5), 1.0, "negative lifetime");
        assert!((despawn_fade_alpha(9_610, 12_000, 0.5) - 0.223_341_6).abs() < 1e-5);
        assert!((despawn_fade_alpha(9_600, 12_000, 1.0) - 0.961_935).abs() < 1e-5);
        assert!((despawn_fade_alpha(100, 100, 0.0) - 0.008_513_45).abs() < 1e-6);
    }
}

#[test]
fn boat_and_vehicle_seat_physics() {
    // VEH-01: the second boat moves under the first boat's push, then
    // pushes both again. PLAYER-06: inherited velocity cannot move a rider.
    {
        use crate::entities::WorldEntityKind::Boat;
        let mut sim = Sim::new(flat()).unwrap();
        load_rings(&mut sim.world);
        let start = DVec3::new(5., 12., 5.);
        let first = sim.entities.spawn_extended(Boat, start, DVec3::ZERO);
        sim.entities
            .spawn_extended(Boat, start + DVec3::X, DVec3::ZERO);
        sim.mounted = Some(first);
        sim.player.position = start;
        sim.player.velocity = DVec3::X * 4.;
        sim.world.set_block(p(9, 12, 5), FIRE, 0);
        sim.step(Default::default()).unwrap();
        let boats: Vec<_> = sim
            .extended_entities()
            .filter(|e| e.pose.kind == Boat)
            .collect();
        assert!(boats[0].velocity.x < -0.05 && boats[1].velocity.x > 0.05);
        assert_eq!(boats[1].pose.position.x, 6.05);
        // PLAYER-06: positionRider keeps the motion produced during the
        // player's own tick. Pre-tick horizontal drift is gone.
        assert_eq!(sim.player.velocity, DVec3::new(0., -0.08 * 0.98, 0.));
        assert_eq!(sim.player.health, 20);
    }
    {
        use crate::entities::WorldEntityKind;
        for enabled in [false, true] {
            let mut sim = Sim::new(flat()).unwrap();
            sim.player.position = DVec3::new(4.5, 7.0, 4.5);
            let boat = sim.entities.spawn_extended(
                WorldEntityKind::Boat,
                DVec3::new(4.5, 8.6, 6.0),
                DVec3::ZERO,
            );
            sim.turn_with_vehicle = enabled;
            // PLAYER-06: the mount click must see the original eye, even
            // with enough lateral drift to miss the boat after movement.
            sim.player.velocity = DVec3::X * 2.;
            sim.step(InputFrame {
                yaw: Some(0.0),
                pitch: Some(0.0),
                use_pressed: true,
                ..Default::default()
            })
            .unwrap();
            assert_eq!(sim.mounted_entity(), Some(boat));
            sim.step(InputFrame {
                strafe: 1.0,
                ..Default::default()
            })
            .unwrap();
            let signed_yaw = |yaw: f32| (yaw + 180.0).rem_euclid(360.0) - 180.0;
            let turned = signed_yaw(sim.player.yaw);
            assert_eq!(turned < 0.0, enabled);
            sim.step(InputFrame::default()).unwrap();
            if enabled {
                assert!(
                    signed_yaw(sim.player.yaw) < turned,
                    "remaining turn is smoothed over later ticks"
                );
            } else {
                assert_eq!(sim.player.yaw, 0.0);
            }
        }
    }
    {
        use crate::entities::{MobKind, MobSpecies, WorldEntityKind};
        let mut sim = Sim::new(flat()).unwrap();
        let start = DVec3::new(7.5, 11.5, 8.5);
        for (kind, offset) in [
            (WorldEntityKind::Boat, DVec3::new(0.0, -0.8, 0.4)),
            (WorldEntityKind::Minecart, DVec3::new(0.0, -0.8, 0.0)),
            (
                WorldEntityKind::Mob(MobSpecies::Pig),
                DVec3::new(0.0, 0.174999982, 0.0),
            ),
        ] {
            let id = sim.entities.spawn_extended(kind, start, DVec3::ZERO);
            sim.entities.set_extra_yaw(id, 90.0);
            let (seat, _) = sim
                .entities
                .tick_vehicles(
                    &mut sim.world,
                    Some((id, sim.player.riding_height())),
                    &InputFrame::default(),
                    DVec3::ZERO,
                    &mut Vec::new(),
                )
                .unwrap();
            let pose = sim.extended_entities().find(|e| e.pose.id == id).unwrap();
            assert!(seat.distance(pose.pose.position + offset) < 1e-7);
        }
        let pig = sim
            .entities
            .spawn(EntityKind::Passive(MobKind::Pig), start, DVec3::ZERO);
        let (seat, _) = sim
            .entities
            .tick_vehicles(
                &mut sim.world,
                Some((pig, sim.player.riding_height())),
                &InputFrame::default(),
                DVec3::ZERO,
                &mut Vec::new(),
            )
            .unwrap();
        assert!(seat.distance(DVec3::new(7.5, 11.674999982, 8.5)) < 1e-7);
    }
    {
        use crate::entities::WorldEntityKind;
        for (scene, velocity, input, expected) in [
            (
                "air",
                DVec3::ZERO,
                Some(InputFrame {
                    forward: 1.0,
                    strafe: 1.0,
                    ..InputFrame::default()
                }),
                (DVec3::new(-0.00975, -0.04, 0.0), -5.0),
            ),
            (
                "air",
                DVec3::X * 0.2,
                None,
                (DVec3::new(0.2, -0.04, 0.0), -20.0),
            ),
            ("wet", DVec3::ZERO, None, (DVec3::Y * 0.007, 0.0)),
            ("mixed", DVec3::ZERO, None, (DVec3::Y * 0.007, 0.0)),
            (
                "flow",
                DVec3::ZERO,
                None,
                (DVec3::new(0.014, 0.007, 0.0), -20.0),
            ),
            (
                "flow",
                DVec3::ZERO,
                Some(InputFrame {
                    strafe: 1.0,
                    ..InputFrame::default()
                }),
                (DVec3::new(0.014, 0.007, 0.0), -4.9475),
            ),
        ] {
            let mut world = flat();
            for x in 3..14 {
                for z in 3..14 {
                    world.set_block(p(x, 10, z), STONE, 0);
                    match scene {
                        "flow" => world.set_block(p(x, 11, z), FLUID_WATER_FLOWING, (x - 3) as u8),
                        "mixed" if x == 9 => world.set_block(p(x, 11, z), FLUID_WATER_FLOWING, 1),
                        "wet" | "mixed" => world.set_block(p(x, 11, z), FLUID_WATER_STILL, 0),
                        _ => continue,
                    };
                }
            }
            let mut sim = Sim::new(world).unwrap();
            let y = match scene {
                "wet" => 11.9,
                "flow" | "mixed" => 11.5,
                _ => 15.5,
            };
            let start = DVec3::new(7.5, y, 8.5);
            let id = sim
                .entities
                .spawn_extended(WorldEntityKind::Boat, start, velocity);
            let rider = input.as_ref().map(|_| (id, sim.player.riding_height()));
            sim.entities.tick_vehicles(
                &mut sim.world,
                rider,
                &input.unwrap_or_default(),
                DVec3::ZERO,
                &mut Vec::new(),
            );
            let boat = sim.extended_entities().find(|e| e.pose.id == id).unwrap();
            let (delta, yaw) = expected;
            assert!(boat.pose.position.distance(start + delta) < 1e-7, "{scene}");
            assert!(
                boat.velocity.distance(delta * DVec3::new(0.99, 0.95, 0.99)) < 1e-7,
                "{scene}"
            );
            assert_eq!(boat.pose.yaw, yaw, "{scene}");
        }
    }
}

#[test]
fn wiki_boat_breaks_into_three_planks_and_two_sticks_on_cactus() {
    let mut sim = Sim::new(flat_area()).unwrap();
    sim.world.set_block(p(9, 6, 8), SAND, 0);
    sim.world.set_block(p(9, 7, 8), CACTUS, 0);
    let boat = sim.entities.spawn_extended(
        entities::WorldEntityKind::Boat,
        DVec3::new(8.3, 7.3, 8.5),
        DVec3::ZERO,
    );
    // A cactus hits for one each tick. The hull recovers one damage unit
    // per tick, so the fifth contact crosses the 40-unit threshold.
    for _ in 0..4 {
        sim.step(InputFrame::default()).unwrap();
        assert!(sim.entities.data_mut(boat).is_some());
    }
    sim.step(InputFrame::default()).unwrap();
    assert!(sim.entities.data_mut(boat).is_none());
    let mut drops = Vec::new();
    sim.entities.visit_dropped(|_, stack| {
        drops.extend(std::iter::repeat_n(stack.id, stack.count as usize));
    });
    drops.sort_unstable();
    assert_eq!(drops, [PLANKS_OAK, PLANKS_OAK, PLANKS_OAK, 16408, 16408]);
}
