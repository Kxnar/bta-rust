//! State that older clients or Java saved, read and continued as Java does.

use super::*;
use crate::{
    entities::{self, Entities, MobSpecies, WorldEntityKind},
    machines::{BlastFurnace, Trommel},
};
use bta_core::nbt::{Compound, NbtTag as Tag};

/// SAVE-24: furnace counters are signed. A negative burn time neither counts down
/// nor refuels, and a cook time saved at its limit steps past it.
#[test]
fn legacy_save_import_migrations() {
    {
        let mut reg = registry();
        reg.recipes.push(RecipeDef {
            name: "smelt".into(),
            recipe_type: "minecraft:smelting".into(),
            pattern: vec![],
            symbols: Default::default(),
            inputs: vec![exact("log")],
            output: Some(spec("plank", 1)),
            weighted_outputs: vec![],
        });
        let load = |burn: i16, cook: i16| {
            let saved = Container::Furnace(Furnace {
                input: Some(ItemStack::new(LOG_OAK, 2)),
                fuel: Some(ItemStack::new(1, 3)),
                burn_ticks: burn,
                cook_ticks: cook,
                max_burn_ticks: 1600,
                output: None,
            })
            .encode(p(0, 0, 0), None);
            let Some(Container::Furnace(f)) = Container::decode(&saved) else {
                panic!("furnace")
            };
            f
        };
        let mut f = load(-5, -10);
        assert_eq!((f.burn_ticks, f.cook_ticks), (-5, -10));
        f.tick(&reg);
        assert_eq!((f.burn_ticks, f.cook_ticks), (-5, 0));
        assert_eq!(f.fuel, Some(ItemStack::new(1, 3)));
        let mut f = load(50, 200);
        f.tick(&reg);
        assert_eq!((f.burn_ticks, f.cook_ticks, f.output), (49, 201, None));
        let mut f = load(50, 199);
        f.tick(&reg);
        assert_eq!((f.cook_ticks, f.output.map(|s| s.count)), (0, Some(1)));
        for c in [
            Container::BlastFurnace(BlastFurnace {
                burn_ticks: -7,
                ..Default::default()
            }),
            Container::Trommel(Trommel {
                burn_ticks: -7,
                ..Default::default()
            }),
        ] {
            assert_eq!(Container::decode(&c.encode(p(0, 0, 0), None)), Some(c));
        }
    }
    {
        let chest = |n| {
            Container::Chest(std::array::from_fn(|i| {
                (i == 0).then(|| ItemStack::new(STONE, n))
            }))
        };
        // A wall to the north turns a single chest south; one to the east turns it west.
        for (wall, facing) in [
            (Direction::North, 2),
            (Direction::East, 3),
            (Direction::South, 0),
            (Direction::West, 1),
        ] {
            let mut s = Sim::with_registry(flat(), Arc::new(registry())).unwrap();
            let pos = p(5, 8, 5);
            s.world.set_block(pos, 680, 0);
            s.world.set_container(pos, chest(3));
            s.world.set_block(pos.offset(wall), STONE, 0);
            assert!(s.open_tile_entity(pos));
            assert_eq!((s.world.block(pos), s.world.meta(pos)), (682, facing));
            assert_eq!(s.world.container(pos), Some(chest(3)));
        }
        // The used chest, its partner, a wall in front of the default side.
        for (other, walled, facing, half, swapped) in [
            (Direction::North, false, 1, 1, true),
            (Direction::North, true, 3, 2, false),
            (Direction::South, false, 1, 2, true),
            (Direction::East, false, 2, 1, false),
            (Direction::West, false, 2, 2, false),
            (Direction::West, true, 0, 1, true),
        ] {
            let mut s = Sim::with_registry(flat(), Arc::new(registry())).unwrap();
            let a = p(5, 8, 5);
            let b = a.offset(other);
            for (q, id, n) in [(a, 681, 3), (b, 680, 4)] {
                s.world.set_block(q, id, 5);
                s.world.set_container(q, chest(n));
            }
            if walled {
                let front = match other {
                    Direction::North | Direction::South => Direction::East,
                    _ => Direction::South,
                };
                s.world.set_block(b.offset(front), STONE, 0);
            }
            assert!(s.open_tile_entity(a));
            let meta = |half: u8| half << 2 | facing;
            // The painted chest keeps its colour in the high bits.
            assert_eq!(
                (s.world.block(a), s.world.meta(a)),
                (683, 0x50 | meta(half))
            );
            assert_eq!((s.world.block(b), s.world.meta(b)), (682, meta(3 - half)));
            let (mine, theirs) = if swapped { (4, 3) } else { (3, 4) };
            assert_eq!(s.world.container(a), Some(chest(mine)));
            assert_eq!(s.world.container(b), Some(chest(theirs)));
            assert_eq!(s.container_slots(a).len(), 54);
        }
    }
    {
        let mut s = Sim::with_registry(flat(), Arc::new(registry())).unwrap();
        s.player.position = DVec3::new(4.5, 7., 4.5);
        let east = Direction::ALL
            .iter()
            .position(|&d| d == Direction::East)
            .unwrap() as u8;
        s.player.held_object = Some(crate::HeldObject {
            block: 501,
            meta: east,
            entity: Some(Tag::compound([(
                "id",
                Tag::String("minecraft:sensor".into()),
            )])),
        });
        let block = |s: &mut Sim| {
            s.step(Default::default()).unwrap();
            s.player.held_object.as_ref().unwrap().block
        };
        // The player does not count.
        assert_eq!(block(&mut s), 500);
        let cart = s.entities.spawn_extended(
            WorldEntityKind::Minecart,
            DVec3::new(7.5, 7.5, 5.),
            DVec3::ZERO,
        );
        assert_eq!(block(&mut s), 501);
        // An opaque block between them hides it.
        for z in 4..=5 {
            s.world.set_block(p(6, 7, z), STONE, 0);
        }
        assert!(s.entities.actor_bounds(cart).is_some());
        assert_eq!(block(&mut s), 500);
    }
    {
        let armor = |tag: Tag| {
            let out = reload(&saved("minecraft:wolf", [("Armor", tag)]));
            out.get("Armor").and_then(crate::save_state::stack)
        };
        for (name, chest, body) in [
            ("cloth", 16427, 16556),
            ("chain", 16431, 16557),
            ("iron", 16435, 16558),
            ("diamond", 16439, 16559),
            ("gold", 16443, 16560),
            ("steel", 16490, 16561),
        ] {
            let expected = Some(ItemStack::new(body, 1));
            let name = format!("minecraft:{name}");
            assert_eq!(armor(Tag::String(name)), expected);
            let worn = crate::save_state::write_stack(ItemStack::with_meta(chest, 1, 40));
            assert_eq!(armor(Tag::Compound(worn)), expected);
        }
        assert_eq!(armor(Tag::String(String::new())), None);
        let current = ItemStack::with_meta(16558, 1, 12);
        let tag = Tag::Compound(crate::save_state::write_stack(current));
        assert_eq!(armor(tag), Some(current));
    }
    {
        for id in ["minecraft:arrow", "minecraft:fireball"] {
            let out = reload(&saved(id, [("BtaRustOwner", Tag::Long(0))]));
            assert_eq!(out.get("BtaRustOwner"), None);
        }
    }
    {
        let world = flat();
        let env = entities::MobEnv {
            sky_darkness: 11,
            weather: crate::Weather::Clear,
            weather_power: 0.,
            has_sky: true,
            nether: false,
        };
        for mob in [MobSpecies::Cow, MobSpecies::Zombie, MobSpecies::Wolf] {
            let mut e = Entities::default();
            assert!(e.load(&saved(
                mob.key(),
                [
                    ("Health", Tag::Short(20)),
                    ("Fire", Tag::Short(95)),
                    ("Air", Tag::Short(12)),
                    ("FallDistance", Tag::Float(1.5)),
                ],
            )));
            for _ in 0..3 {
                e.living_tick(&world, &env);
            }
            let out = e.records(None).into_values().flatten().next().unwrap();
            assert_eq!(out.get_short("Fire"), Some(92), "{mob:?}");
            assert_eq!(out.get_short("Air"), Some(300), "{mob:?}");
            assert_eq!(out.get_float("FallDistance"), Some(1.5), "{mob:?}");
        }
    }
    {
        let chest = Container::Chest(std::array::from_fn(|i| {
            (i == 4).then(|| ItemStack::new(STONE, 9))
        }));
        let moving = |id: i32, data: i32, tile: Option<Tag>| {
            let mut fields = Compound::from([
                ("id".into(), Tag::String("minecraft:piston_moving".into())),
                ("blockId".into(), Tag::Int(id)),
                ("blockData".into(), Tag::Int(data)),
                ("facing".into(), Tag::Int(5)),
                ("lifetime".into(), Tag::Int(1)),
                ("extending".into(), Tag::Byte(1)),
            ]);
            fields.extend(tile.map(|t| ("tileEntity".into(), t)));
            Tag::Compound(fields)
        };
        let (a, b) = (p(3, 9, 3), p(5, 9, 3));
        let mut w = flat();
        for (q, tag) in [
            (a, moving(682, 3, Some(chest.encode(p(2, 9, 3), None)))),
            (b, moving(LOG_OAK.into(), 1, None)),
        ] {
            w.set_block(q, 523, 0);
            w.restore_tile(q, tag);
        }
        let saved = w.chunk_data(a.chunk()).unwrap();
        let mut w = World::new(12345, WorldType::Flat);
        w.insert_chunk(saved, false);
        let mut s = Sim::with_registry(w, Arc::new(registry())).unwrap();
        s.step(Default::default()).unwrap();
        assert_eq!(s.world.block(a), 523);
        assert_eq!(s.world.tile_tag(a).unwrap().get_int("lifetime"), Some(2));
        s.step(Default::default()).unwrap();
        assert_eq!((s.world.block(a), s.world.meta(a)), (682, 3));
        assert_eq!(s.world.container(a), Some(chest));
        assert_eq!((s.world.block(b), s.world.meta(b)), (LOG_OAK, 1));
        assert!(s.world.tile_tag(b).is_none());
    }
}

fn saved(id: &str, fields: impl IntoIterator<Item = (&'static str, Tag)>) -> Tag {
    let doubles = |v: [f64; 3]| Tag::List {
        elem_tag: 6,
        items: v.map(Tag::Double).to_vec(),
    };
    let mut data = Compound::from([
        ("id".into(), Tag::String(id.into())),
        ("Pos".into(), doubles([4.5, 7., 4.5])),
        ("Motion".into(), doubles([0.; 3])),
    ]);
    data.extend(fields.into_iter().map(|(k, v)| (k.into(), v)));
    Tag::Compound(data)
}
fn reload(tag: &Tag) -> Tag {
    let mut e = Entities::default();
    assert!(e.load(tag));
    e.records(None).into_values().flatten().next().unwrap()
}
