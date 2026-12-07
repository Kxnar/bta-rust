//! Shared codecs for entity/player NBT. Keep unknown compound fields on update.
use crate::{Aabb, Inventory, ItemStack, Player};
use bta_core::nbt::{Compound, NbtTag as Tag};
use glam::DVec3;

pub(crate) fn vector(t: &Tag, key: &str) -> Option<DVec3> {
    let values = t.get_list(key)?;
    if values.len() != 3 {
        return None;
    }
    let mut xyz = [0.; 3];
    for (i, v) in values.iter().enumerate() {
        let Tag::Double(n) = v else { return None };
        xyz[i] = *n;
    }
    let v = DVec3::from(xyz);
    v.is_finite().then_some(v)
}
pub(crate) fn rotation(t: &Tag) -> [f32; 2] {
    if let Some([Tag::Float(y), Tag::Float(p)]) = t.get_list("Rotation")
        && y.is_finite()
        && p.is_finite()
    {
        [*y, *p]
    } else {
        [0.; 2]
    }
}
fn doubles(v: &[f64]) -> Tag {
    Tag::List {
        elem_tag: 6,
        items: v.iter().copied().map(Tag::Double).collect(),
    }
}
pub(crate) fn write_motion(
    fields: &mut Compound,
    p: DVec3,
    velocity: DVec3,
    rotation: [f32; 2],
    ground: bool,
    b: Aabb,
) {
    for (key, value) in [
        ("Pos", doubles(&p.to_array())),
        ("Motion", doubles(&velocity.to_array())),
        (
            "Rotation",
            Tag::List {
                elem_tag: 5,
                items: rotation.map(Tag::Float).to_vec(),
            },
        ),
        ("OnGround", Tag::Byte(ground.into())),
        (
            "AABB",
            doubles(&[b.min_x, b.min_y, b.min_z, b.max_x, b.max_y, b.max_z]),
        ),
    ] {
        fields.insert(key.into(), value);
    }
}
pub(crate) fn stack(t: &Tag) -> Option<ItemStack> {
    let id = t.get_short("id")? as u16;
    let count = t.get_byte("Count")?;
    if count <= 0 {
        return None;
    }
    let mut stack = ItemStack {
        id,
        count: count as u16,
        meta: t.get_short("Damage").unwrap_or(0),
    };
    if id == crate::ids::PAINTBRUSH {
        let color = t
            .get("Data")
            .and_then(|v| v.get_int("Color"))
            .filter(|v| *v >= 0)
            .map(|v| v as u8);
        stack.set_brush_color(color);
    }
    if stack.bucket_capacity() > 0
        && let Some(data) = t.get("Data")
        && let Some(state) = data
            .get_string("State")
            .and_then(crate::bucket::BucketContent::from_key)
    {
        stack.bucket_fill(
            state,
            data.get_int("Charges").unwrap_or(0).clamp(0, 255) as u8,
        );
    }
    Some(stack)
}
pub(crate) fn write_stack(s: ItemStack, original: Option<&Tag>) -> Compound {
    let mut fields = original
        .filter(|t| {
            t.get_short("id") == Some(s.id as i16)
                && (s.id == crate::ids::PAINTBRUSH
                    || s.bucket_capacity() > 0
                    || t.get_short("Damage").unwrap_or(0) == s.meta)
        })
        .and_then(Tag::as_compound)
        .cloned()
        .unwrap_or_default();
    let mut damage = s.meta;
    if s.id == crate::ids::PAINTBRUSH {
        damage = s.meta & 127;
        let mut data = fields
            .remove("Data")
            .and_then(|v| v.as_compound().cloned())
            .unwrap_or_default();
        if let Some(color) = s.brush_color() {
            data.insert("Color".into(), Tag::Int(color.into()));
        } else {
            data.remove("Color");
        }
        if !data.is_empty() {
            fields.insert("Data".into(), Tag::Compound(data));
        }
    }
    if s.bucket_capacity() > 0 {
        let mut data = fields
            .remove("Data")
            .and_then(|v| v.as_compound().cloned())
            .unwrap_or_default();
        if let Some((state, charges)) = s.bucket_contents() {
            data.insert("State".into(), Tag::String(state.key().into()));
            data.insert("Charges".into(), Tag::Int(i32::from(charges)));
            damage = 0;
        } else if data.get("State").is_some_and(
            |v| matches!(v,Tag::String(k) if crate::bucket::BucketContent::from_key(k).is_some()),
        ) {
            data.remove("State");
            data.remove("Charges");
        }
        if !data.is_empty() {
            fields.insert("Data".into(), Tag::Compound(data));
        }
    }
    for (key, v) in [
        ("id", Tag::Short(s.id as i16)),
        ("Damage", Tag::Short(damage)),
        ("Count", Tag::Byte(s.count.clamp(1, 127) as i8)),
        ("Expanded", Tag::Byte(1)),
        ("Version", Tag::Int(19135)),
    ] {
        fields.insert(key.into(), v);
    }
    fields
}
pub(crate) fn read_player(t: &Tag, player: &mut Player, inv: &mut Inventory) {
    player.held_object = t.get("HeldObject").and_then(crate::HeldObject::decode);
    if t.get_byte("Sleeping") == Some(1) {
        player.sleep_pos = t
            .get_int("SleepX")
            .zip(t.get_int("SleepY"))
            .zip(t.get_int("SleepZ"))
            .map(|((x, y), z)| crate::BlockPos { x, y, z });
        player.sleeping = player.sleep_pos.is_some();
        player.sleep_ticks = t.get_short("SleepTimer").unwrap_or(0).clamp(0, 99) as u16;
    }
    player.score = t.get_int("Score").unwrap_or(0);
    player.fire_ticks = t.get_short("Fire").unwrap_or(0).max(0) as u16;
    if let Some(p) = vector(t, "Pos")
        && p.abs().max_element() < 30_000_000.
    {
        player.position = p;
    }
    player.velocity = vector(t, "Motion")
        .unwrap_or_default()
        .clamp(DVec3::splat(-10.), DVec3::splat(10.));
    [player.yaw, player.pitch] = rotation(t);
    player.health = i32::from(t.get_short("Health").unwrap_or(20)).clamp(0, 20);
    player.dead = player.health == 0;
    player.air_supply = i32::from(t.get_short("Air").unwrap_or(300)).clamp(-19, 300);
    if let Some(Tag::Float(v)) = t.get("FallDistance")
        && v.is_finite()
    {
        player.fall_distance = f64::from(v.max(0.));
    }
    player.grounded = t.get_byte("OnGround") == Some(1);
    player.crouched = t.get_byte("Sneaking") == Some(1);
    player.creative = t.get_string("Gamemode") == Some("minecraft:gamemode/creative");
    player.flying = player.creative && t.get_byte("Noclip") == Some(1);
    let offset = hotbar_offset(t);
    inv.hotbar_offset = offset as u8;
    inv.select((t.get_int("CurrentItem").unwrap_or(0).rem_euclid(36) - offset).rem_euclid(9) as u8);
    for item in t.get_list("Inventory").unwrap_or_default() {
        if let Some(i) = item.get_byte("Slot")
            && (0..36).contains(&i)
        {
            inv.slots[i as usize] = stack(item);
        } else if let Some(slot @ 100..=103) = item.get_byte("Slot") {
            player.armor[(slot - 100) as usize] = stack(item);
        }
    }
    player.refresh_armor();
}
fn hotbar_offset(t: &Tag) -> i32 {
    t.get_int("HotbarOffset").unwrap_or(0).clamp(0, 27) / 9 * 9
}
pub(crate) fn write_player(old: &Tag, p: &Player, inv: &Inventory) -> Tag {
    let mut fields = old.as_compound().cloned().unwrap_or_default();
    if let Some(held) = &p.held_object {
        fields.insert("HeldObject".into(), held.encode());
    } else if old
        .get("HeldObject")
        .and_then(crate::HeldObject::decode)
        .is_some()
    {
        fields.remove("HeldObject");
    }
    let offset = i32::from(inv.hotbar_offset);
    write_motion(
        &mut fields,
        p.position,
        p.velocity,
        [p.yaw, p.pitch],
        p.grounded,
        p.bounds(),
    );
    let previous = old.get_list("Inventory").unwrap_or_default();
    let mut items: Vec<_> = previous
        .iter()
        .filter(|t| !matches!(t.get_byte("Slot"), Some(0..36 | 100..=103)))
        .cloned()
        .collect();
    for (i, s) in inv.slots.iter().enumerate() {
        let Some(s) = s else { continue };
        let slot = i as i8;
        let mut v = write_stack(
            *s,
            previous.iter().find(|t| t.get_byte("Slot") == Some(slot)),
        );
        v.insert("Slot".into(), Tag::Byte(slot));
        items.push(Tag::Compound(v));
    }
    for (i, stack) in p.armor.iter().enumerate() {
        if let Some(stack) = stack {
            let slot = 100 + i as i8;
            let old = previous.iter().find(|t| {
                t.get_byte("Slot") == Some(slot) && t.get_short("id") == Some(stack.id as i16)
            });
            let mut fields = old.and_then(Tag::as_compound).cloned().unwrap_or_default();
            fields.extend(write_stack(*stack, None));
            fields.insert("Slot".into(), Tag::Byte(slot));
            items.push(Tag::Compound(fields));
        }
    }
    for (k, t) in [
        (
            "Inventory",
            Tag::List {
                elem_tag: 10,
                items,
            },
        ),
        ("CurrentItem", Tag::Int(i32::from(inv.selected) + offset)),
        ("HotbarOffset", Tag::Int(offset)),
        (
            "Gamemode",
            Tag::String(format!(
                "minecraft:gamemode/{}",
                if p.creative { "creative" } else { "survival" }
            )),
        ),
        ("Noclip", Tag::Byte(p.flying.into())),
        ("Sneaking", Tag::Byte(p.crouched.into())),
    ] {
        fields.insert(k.into(), t);
    }
    fields.insert("Sleeping".into(), Tag::Byte(p.sleeping.into()));
    fields.insert("SleepTimer".into(), Tag::Short(p.sleep_ticks as i16));
    for (i, key) in ["SleepX", "SleepY", "SleepZ"].into_iter().enumerate() {
        if let Some(pos) = p.sleep_pos {
            fields.insert(key.into(), Tag::Int([pos.x, pos.y, pos.z][i]));
        } else {
            fields.remove(key);
        }
    }
    fields.insert("Score".into(), Tag::Int(p.score));
    fields.insert("Health".into(), Tag::Short(p.health as i16));
    fields.insert(
        "Fire".into(),
        Tag::Short(p.fire_ticks.min(i16::MAX as u16) as i16),
    );
    fields.insert("FallDistance".into(), Tag::Float(p.fall_distance as f32));
    fields.insert("Air".into(), Tag::Short(p.air_supply as i16));
    fields.entry("Format".into()).or_insert(Tag::Int(1));
    Tag::Compound(fields)
}
