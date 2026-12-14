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
/// `Entity.load`: each saved `Motion` component whose float magnitude exceeds
/// ten is zeroed, not clamped (SAVE-08).
pub(crate) fn motion(t: &Tag) -> DVec3 {
    vector(t, "Motion")
        .unwrap_or_default()
        .to_array()
        .map(|v| {
            if f64::from((v as f32).abs()) > 10. {
                0.
            } else {
                v
            }
        })
        .into()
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
    let count = t.get_byte("Count")?;
    if count <= 0 {
        return None;
    }
    let (id, damage, data) = crate::legacy_items::read(t)?;
    Some(ItemStack::from_item_data(
        id,
        count as u16,
        damage,
        data.as_deref(),
    ))
}
/// `ItemStack.writeToNBT`: a fresh compound with the stack's own `Data`.
pub(crate) fn write_stack(s: ItemStack) -> Compound {
    let mut fields = Compound::new();
    for (key, v) in [
        ("id", Tag::Short(s.id as i16)),
        ("Count", Tag::Byte(s.count.clamp(1, 127) as i8)),
        ("Damage", Tag::Short(s.native_damage())),
        ("Expanded", Tag::Byte(1)),
        ("Version", Tag::Int(19135)),
    ] {
        fields.insert(key.into(), v);
    }
    let data = s.item_data();
    if !data.is_empty() {
        fields.insert("Data".into(), Tag::Compound(data));
    }
    fields
}
/// A position whose column can hold blocks. Java has no limit of its own on an
/// entity's position, and height is only bounded here to keep it a block position.
pub(crate) fn in_world(p: DVec3) -> bool {
    let limit = f64::from(crate::world::MAX_BLOCK);
    p.is_finite() && p.x.abs() <= limit && p.z.abs() <= limit && p.y.abs() < 1e9
}
pub(crate) fn read_player(t: &Tag, player: &mut Player, inv: &mut Inventory) {
    player.held_object = t.get("HeldObject").and_then(crate::HeldObject::decode);
    // The world wakes the player once it is loaded (SAVE-03).
    player.sleeping = t.get_byte("Sleeping").unwrap_or(0) != 0;
    player.score = t.get_int("Score").unwrap_or(0);
    player.restore_fire(t.get_short("Fire").unwrap_or(0));
    player.hurt_time = t.get_short("HurtTime").unwrap_or(0).clamp(0, 10) as u8;
    player.death_time = t.get_short("DeathTime").unwrap_or(0).clamp(0, 21) as u8;
    if let Some(p) = vector(t, "Pos")
        && in_world(p)
    {
        player.position = p;
    }
    player.velocity = motion(t);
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
    // Player.readAdditionalSaveData: a registry key, or a legacy integer id
    // (SAVE-13); anything unresolved is Survival.
    player.gamemode = match t.get("Gamemode") {
        Some(Tag::String(id)) => crate::Gamemode::from_id(id),
        Some(Tag::Int(id)) => crate::Gamemode::from_legacy(*id),
        _ => None,
    }
    .unwrap_or_default();
    player.flying = player.gamemode.has_player_flight() && t.get_byte("Noclip").unwrap_or(0) != 0;
    let offset = hotbar_offset(t);
    inv.hotbar_offset = offset as u8;
    inv.select((t.get_int("CurrentItem").unwrap_or(0).rem_euclid(36) - offset).rem_euclid(9) as u8);
    // ContainerInventory.load clears both arrays and skips null stacks, so
    // an empty duplicate leaves the previous stack in that slot intact.
    inv.slots.fill(None);
    player.armor.fill(None);
    for item in t.get_list("Inventory").unwrap_or_default() {
        let Some(s) = stack(item) else { continue };
        match item.get_byte("Slot").unwrap_or_default() as u8 {
            i @ 0..36 => inv.slots[usize::from(i)] = Some(s),
            i @ 100..=103 => player.armor[usize::from(i - 100)] = Some(s),
            _ => {}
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
    let mut items = Vec::new();
    for (i, s) in inv.slots.iter().enumerate() {
        let Some(s) = s else { continue };
        let slot = i as i8;
        let mut v = write_stack(*s);
        v.insert("Slot".into(), Tag::Byte(slot));
        items.push(Tag::Compound(v));
    }
    for (i, stack) in p.armor.iter().enumerate() {
        if let Some(stack) = stack {
            let slot = 100 + i as i8;
            let mut fields = write_stack(*stack);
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
        ("Gamemode", Tag::String(p.gamemode.id().into())),
        ("Noclip", Tag::Byte(p.flying.into())),
        ("Sneaking", Tag::Byte(p.crouched.into())),
    ] {
        fields.insert(k.into(), t);
    }
    fields.insert("Sleeping".into(), Tag::Byte(p.sleeping.into()));
    fields.insert("SleepTimer".into(), Tag::Short(p.sleep_ticks as i16));
    for key in ["SleepX", "SleepY", "SleepZ"] {
        fields.remove(key);
    }
    fields.insert("Score".into(), Tag::Int(p.score));
    fields.insert("Health".into(), Tag::Short(p.health as i16));
    fields.insert("HurtTime".into(), Tag::Short(p.hurt_time.into()));
    fields.insert("DeathTime".into(), Tag::Short(p.death_time.into()));
    fields.insert("Fire".into(), Tag::Short(p.saved_fire()));
    fields.insert("FallDistance".into(), Tag::Float(p.fall_distance as f32));
    fields.insert("Air".into(), Tag::Short(p.air_supply as i16));
    fields.entry("Format".into()).or_insert(Tag::Int(1));
    Tag::Compound(fields)
}
