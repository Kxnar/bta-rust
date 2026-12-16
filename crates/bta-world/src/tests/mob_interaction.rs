//! `Entity.interact` and `Item.useOnEntity` against Java 8.0.1.

use super::*;
use crate::entities::{MobSpecies, WorldEntityKind};
use bta_core::nbt::NbtTag as Tag;

const SHEARS: u16 = 16487;
const JAR: u16 = 16519;

fn sim_with_shears() -> Sim {
    let mut reg = registry();
    reg.items.push(ItemDef {
        max_damage: 238,
        max_stack_size: 1,
        is_block_item: false,
        block_id: None,
        ..item(SHEARS, "minecraft:item/tool_shears")
    });
    let mut s = Sim::with_registry(flat(), Arc::new(reg)).unwrap();
    s.player.position = DVec3::new(3.5, 7., 3.5);
    s
}
fn mob(s: &mut Sim, species: MobSpecies, at: DVec3) -> (u64, WorldEntityKind) {
    let k = WorldEntityKind::Mob(species);
    (s.entities.spawn_extended(k, at, DVec3::ZERO), k)
}
fn data(s: &mut Sim, id: u64, key: &str) -> Option<Tag> {
    s.entities.data_mut(id).and_then(|d| d.get(key).cloned())
}
fn drops(s: &Sim) -> Vec<ItemStack> {
    s.entities
        .render_states()
        .filter_map(|e| match e.kind {
            EntityKind::Dropped(stack) => Some(stack),
            _ => None,
        })
        .collect()
}

// ANIMAL-22: InventoryEdges' four cow cases, including the color-only label.
#[test]
fn mob_labels_shearing_dyeing_and_taming() {
    {
        let mut s = sim_with_shears();
        let (id, k) = mob(&mut s, MobSpecies::Cow, DVec3::new(5.5, 4., 5.5));
        for (named, colored) in [(0, 0), (0, 1), (1, 1), (1, 0)] {
            let mut label = ItemStack::new(16518, 1);
            label.data = crate::ItemData::intern(
                [
                    ("overrideName".into(), Tag::Byte(named)),
                    (
                        "name".into(),
                        Tag::String("A name with more than thirty-two characters".into()),
                    ),
                    ("overrideColor".into(), Tag::Byte(colored)),
                    ("color".into(), Tag::Byte(12)),
                ]
                .into(),
            );
            s.inventory.slots[0] = Some(label);
            assert!(!s.use_actor(id, k));
            assert_eq!(s.inventory.held(), Some(label));
            assert_eq!(
                s.entities
                    .capped_mobs()
                    .filter(|k| *k == MobSpecies::Cow)
                    .count(),
                usize::from(named == 0)
            );
            let visible = s.entities.named_mobs(1.).next().map(|(n, c, ..)| (n, c));
            assert_eq!(
                visible,
                (named != 0).then_some(("A name with more than thirty-two", colored as u8 * 12))
            );
        }
    }
    {
        let mut s = sim_with_shears();
        let (id, k) = mob(&mut s, MobSpecies::Pig, DVec3::new(5.5, 4., 5.5));
        s.entities
            .data_mut(id)
            .unwrap()
            .insert("Saddle".into(), Tag::Byte(1));
        let mut label = ItemStack::new(16518, 1);
        label.data = crate::ItemData::intern(
            [
                ("overrideName".into(), Tag::Byte(1)),
                ("name".into(), Tag::String("🐷".repeat(17))),
            ]
            .into(),
        );
        s.inventory.slots[0] = Some(label);
        assert!(s.use_actor(id, k));
        assert_eq!(s.mounted_entity(), Some(id));
        assert_eq!(
            data(&mut s, id, "Nickname"),
            Some(Tag::String("🐷".repeat(16)))
        );
    }
    {
        let mut s = sim_with_shears();
        let (id, k) = mob(&mut s, MobSpecies::Sheep, DVec3::new(5.5, 4., 5.5));
        s.entities
            .data_mut(id)
            .unwrap()
            .insert("Color".into(), Tag::Byte(14));
        let mut rng = s.entities.actor(id).unwrap().rng.clone();
        let expected = 2 + rng.next_int_bounded(3);
        s.inventory.slots[0] = Some(ItemStack::new(SHEARS, 1));
        assert!(s.use_actor(id, k));
        assert_eq!(data(&mut s, id, "Sheared"), Some(Tag::Byte(1)));
        let wool = drops(&s);
        assert_eq!(wool.len(), expected as usize);
        assert!(wool.iter().all(|w| *w == ItemStack::with_meta(110, 1, 14)));
        assert_eq!(s.inventory.held().unwrap().meta, 1);
        // Sheared sheep ignore further shearing.
        assert!(!s.use_actor(id, k));
    }
    {
        let mut s = sim_with_shears();
        let (id, k) = mob(&mut s, MobSpecies::Sheep, DVec3::new(5.5, 4., 5.5));
        s.entities
            .data_mut(id)
            .unwrap()
            .insert("Color".into(), Tag::Byte(0));
        // Bone meal (meta 15) is white, which the sheep already is.
        s.inventory.slots[0] = Some(ItemStack::with_meta(ids::DYE, 2, 15));
        assert!(!s.use_actor(id, k));
        assert_eq!(s.inventory.held().unwrap().count, 2);
        // Rose red (meta 1) turns it red (14).
        s.inventory.slots[0] = Some(ItemStack::with_meta(ids::DYE, 2, 1));
        assert!(s.use_actor(id, k));
        assert_eq!(data(&mut s, id, "Color"), Some(Tag::Byte(14)));
        assert_eq!(s.inventory.held().unwrap().count, 1);
    }
    {
        let mut s = sim_with_shears();
        let (id, k) = mob(&mut s, MobSpecies::Chicken, DVec3::new(5.5, 4., 5.5));
        let mut rng = s.entities.actor(id).unwrap().rng.clone();
        let expected = 1 + rng.next_int_bounded(2);
        s.inventory.slots[0] = Some(ItemStack::new(SHEARS, 1));
        assert!(s.use_actor(id, k));
        let feathers = drops(&s);
        assert_eq!(feathers.len(), expected as usize);
        assert!(feathers.iter().all(|f| *f == ItemStack::new(16416, 1)));
        assert_eq!(data(&mut s, id, "Health"), Some(Tag::Short(3)));
        assert_eq!(s.inventory.held().unwrap().meta, 1);
        // The hurt chicken can't be plucked again until it recovers.
        assert!(!s.use_actor(id, k));
    }
    {
        let mut s = sim_with_shears();
        let (id, k) = mob(&mut s, MobSpecies::Pig, DVec3::new(5.5, 4., 5.5));
        s.entities
            .data_mut(id)
            .unwrap()
            .insert("Health".into(), Tag::Short(5));
        s.inventory.slots[0] = Some(ItemStack::new(340, 2));
        assert!(s.use_actor(id, k));
        assert_eq!(data(&mut s, id, "Health"), Some(Tag::Short(9)));
        assert_eq!(s.inventory.held().unwrap().count, 1);
        assert!(s.entities.sounds.iter().any(|e| e.key == "random.bite"));

        s.inventory.slots[0] = Some(ItemStack::new(16457, 1));
        assert!(s.use_actor(id, k));
        assert_eq!(data(&mut s, id, "Saddle"), Some(Tag::Byte(1)));
        assert!(s.inventory.held().is_none());
        s.player.crouched = true;
        assert!(s.use_actor(id, k));
        assert_eq!(data(&mut s, id, "Saddle"), Some(Tag::Byte(0)));
        assert_eq!(s.inventory.slots[0], Some(ItemStack::new(16457, 1)));
    }
    {
        let mut s = sim_with_shears();
        let (id, k) = mob(&mut s, MobSpecies::Wolf, DVec3::new(5.5, 4., 5.5));
        let wolf = s.entities.data_mut(id).unwrap();
        wolf.insert("BtaRustTamed".into(), Tag::Byte(1));
        wolf.insert("Sitting".into(), Tag::Byte(1));
        wolf.insert(
            "HeldItem".into(),
            Tag::Compound(save_state::write_stack(ItemStack::new(18395, 1))),
        );
        s.inventory.slots[0] = Some(ItemStack::new(16558, 1));
        assert!(s.use_actor(id, k));
        let armor = data(&mut s, id, "Armor").and_then(|t| save_state::stack(&t));
        assert_eq!(armor, Some(ItemStack::new(16558, 1)));
        assert!(s.inventory.slots[0].is_none());

        // A sitting wolf hands over its item instead of standing up.
        assert!(s.use_actor(id, k));
        assert_eq!(s.inventory.slots[0], Some(ItemStack::new(18395, 1)));
        assert_eq!(data(&mut s, id, "HeldItem"), None);
        assert_eq!(data(&mut s, id, "Sitting"), Some(Tag::Byte(1)));

        s.inventory.slots[0] = None;
        s.player.crouched = true;
        assert!(s.use_actor(id, k));
        assert_eq!(data(&mut s, id, "Armor"), None);
        assert_eq!(drops(&s), vec![ItemStack::new(16558, 1)]);
    }
}

// ANIMAL-06: jars capture butterflies and take fireflies from a cluster.
#[test]
fn jars_minecart_push_and_pigman_aggro() {
    {
        let mut s = sim_with_shears();
        let (fly, k) = mob(&mut s, MobSpecies::Butterfly, DVec3::new(5.5, 5., 5.5));
        s.entities
            .data_mut(fly)
            .unwrap()
            .insert("Color".into(), Tag::Byte(2));
        s.inventory.slots[0] = Some(ItemStack::new(JAR, 3));
        assert!(s.use_actor(fly, k));
        assert!(s.entities.data_mut(fly).is_none());
        assert_eq!(s.inventory.slots[0], Some(ItemStack::new(JAR, 2)));
        assert_eq!(s.inventory.slots[1], Some(ItemStack::new(16541, 1)));

        let (cluster, k) = mob(&mut s, MobSpecies::FireflyCluster, DVec3::new(5.5, 5., 5.5));
        let d = s.entities.data_mut(cluster).unwrap();
        d.insert("FireflyCount".into(), Tag::Int(2));
        d.insert("colour".into(), Tag::Byte(1));
        assert!(s.use_actor(cluster, k));
        assert_eq!(data(&mut s, cluster, "FireflyCount"), Some(Tag::Int(1)));
        assert_eq!(s.inventory.slots[2], Some(ItemStack::new(16522, 1)));
        // The cluster's last firefly escapes: the cluster goes, the jar stays empty.
        assert!(!s.use_actor(cluster, k));
        assert!(s.entities.data_mut(cluster).is_none());
        assert_eq!(s.inventory.slots[0], Some(ItemStack::new(JAR, 1)));
    }
    {
        let mut s = sim_with_shears();
        s.player.pitch = 0.;
        s.player.yaw = 0.;
        let eye = s.player.eye();
        let at = eye + s.player.look() * 2. - DVec3::Y * 0.1;
        let (fly, _) = mob(&mut s, MobSpecies::Butterfly, at);
        assert_eq!(
            s.entities
                .target_entity(eye, s.player.look(), 4., None, None, 1.),
            None
        );
        assert_eq!(
            s.entities
                .target_entity(eye, s.player.look(), 4., Some(16519), None, 1.)
                .map(|t| t.0),
            Some(fly)
        );
        let before = data(&mut s, fly, "Health");
        for kind in [
            crate::entities::DamageType::Combat,
            crate::entities::DamageType::Fall,
        ] {
            s.entities.hurt_actor_with(
                fly,
                MobSpecies::Butterfly,
                crate::entities::Hurt::environment(1, Some(kind)),
            );
        }
        assert_eq!(data(&mut s, fly, "Health"), before);
    }
    {
        let mut s = sim_with_shears();
        let id = s.entities.spawn_extended(
            WorldEntityKind::Minecart,
            DVec3::new(6.5, 4., 3.5),
            DVec3::ZERO,
        );
        s.entities
            .data_mut(id)
            .unwrap()
            .insert("Type".into(), Tag::Int(2));
        // RAIL-07: refueling a legacy cart must retain its short Fuel value.
        s.entities
            .data_mut(id)
            .unwrap()
            .insert("Fuel".into(), Tag::Short(73));
        s.inventory.slots[0] = Some(ItemStack::new(1, 1));
        s.player.yaw = 90.;
        assert!(s.use_actor(id, WorldEntityKind::Minecart));
        assert_eq!(data(&mut s, id, "Fuel"), Some(Tag::Int(1273)));
        assert_eq!(data(&mut s, id, "PushX"), Some(Tag::Double(3.)));
        assert_eq!(data(&mut s, id, "PushZ"), Some(Tag::Double(0.)));
    }
    {
        let mut s = sim_with_shears();
        let victim_at = DVec3::new(40.5, 4., 3.5);
        let (victim, k) = mob(&mut s, MobSpecies::ZombiePigman, victim_at);
        let (near, _) = mob(&mut s, MobSpecies::ZombiePigman, victim_at + DVec3::X * 30.);
        let (far, _) = mob(&mut s, MobSpecies::ZombiePigman, victim_at - DVec3::X * 34.);
        s.entities.hurt_actor_with(
            victim,
            MobSpecies::ZombiePigman,
            crate::entities::Hurt::environment(4, Some(crate::entities::DamageType::Fire)),
        );
        assert_eq!(data(&mut s, victim, "Anger"), None);
        assert_eq!(data(&mut s, victim, "Health"), Some(Tag::Short(20)));

        let mut expect = |id| {
            let mut r = s.entities.actor(id).unwrap().rng.clone();
            Tag::Short(400 + r.next_int_bounded(400) as i16)
        };
        let (want_victim, want_near) = (expect(victim), expect(near));
        s.attack_actor(victim, k);
        assert_eq!(data(&mut s, victim, "Anger"), Some(want_victim));
        assert_eq!(data(&mut s, near, "Anger"), Some(want_near));
        assert_eq!(data(&mut s, far, "Anger"), None);
    }
}

#[test]
fn shears_wear_out_on_the_last_sheep() {
    for (id, durability) in [(SHEARS, 384), (16528, 4608)] {
        let mut sim = Sim::new(flat()).unwrap();
        sim.inventory.slots[0] = Some(ItemStack::with_meta(id, 1, durability - 1));
        for x in [5., 7.] {
            let (sheep, kind) = mob(&mut sim, MobSpecies::Sheep, DVec3::new(x, 4., 5.));
            assert!(sim.use_actor(sheep, kind));
            assert_eq!(data(&mut sim, sheep, "Sheared"), Some(Tag::Byte(1)));
            if x == 5. {
                assert_eq!(sim.inventory.held().unwrap().meta, durability);
            }
        }
        assert!(sim.inventory.held().is_none());
    }
}
