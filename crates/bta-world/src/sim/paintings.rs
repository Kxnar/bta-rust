//! `ItemPainting` / `EntityPainting`: the player's selected `ArtType`, the picker
//! request from using a painting in the air, and wall placement with `canStay`.
use super::*;
use crate::art::{self, ArtType, PAINTING_ITEM};
use crate::entities::WorldEntityKind;
use bta_core::nbt::{Compound, NbtTag as Tag};

/// `EntityPainting` wall offset from the clicked block's centre.
const WALL_OFFSET: f64 = 0.53_f32 as f64;

/// `EntityPainting.getOffset`: 32/64-unit spans are shifted half a block.
fn span_offset(units: u8) -> f64 {
    if matches!(units, 32 | 64) { 0.5 } else { 0.0 }
}

/// Painting direction for a lateral clicked face (`N=0, W=1, S=2, E=3`).
pub(crate) fn painting_direction(face: Direction) -> Option<u8> {
    match face {
        Direction::North => Some(0),
        Direction::West => Some(1),
        Direction::South => Some(2),
        Direction::East => Some(3),
        _ => None,
    }
}

/// `EntityPainting.setDirection`: the centre of a painting hung on `block`'s face.
pub(crate) fn painting_position(block: BlockPos, dir: u8, art: &ArtType) -> DVec3 {
    let (mut x, mut y, mut z) = (0.5, 0.5, 0.5);
    match dir {
        0 => z -= WALL_OFFSET,
        1 => x -= WALL_OFFSET,
        2 => z += WALL_OFFSET,
        _ => x += WALL_OFFSET,
    }
    let w = span_offset(art.width);
    match dir {
        0 => x -= w,
        1 => z += w,
        2 => x += w,
        _ => z -= w,
    }
    y += span_offset(art.height);
    DVec3::new(
        f64::from(block.x) + x,
        f64::from(block.y) + y,
        f64::from(block.z) + z,
    )
}

/// The thin wall box of a painting centred at `p`.
pub(crate) fn painting_box(p: DVec3, dir: u8, art: &ArtType) -> Aabb {
    let (hw, hh, t) = (
        f64::from(art.width) / 32.0,
        f64::from(art.height) / 32.0,
        0.5 / 32.0 + f64::from(0.01_f32),
    );
    let (hx, hz) = if dir.is_multiple_of(2) {
        (hw, t)
    } else {
        (t, hw)
    };
    Aabb {
        min_x: p.x - hx,
        max_x: p.x + hx,
        min_y: p.y - hh,
        max_y: p.y + hh,
        min_z: p.z - hz,
        max_z: p.z + hz,
    }
}

pub(crate) fn painting_has_wall(world: &World, p: DVec3, dir: u8, art: &ArtType) -> bool {
    let bounds = painting_box(p, dir, art);
    let (width, height) = art.blocks();
    let normal = painting_normal(dir);
    let along = if dir.is_multiple_of(2) {
        DVec3::X
    } else {
        DVec3::Z
    };
    for x in 0..width {
        for y in 0..height {
            let cell = p
                + along * (f64::from(x) - f64::from(width - 1) / 2.0)
                + DVec3::Y * (f64::from(y) - f64::from(height - 1) / 2.0);
            let front = BlockPos::from_coords(cell.to_array());
            let back = BlockPos::from_coords((cell - normal * 0.5).to_array());
            if !world.blocks.material_is_solid(world.block(back)) {
                return false;
            }
            if world.blocks.is_opaque(world.block(front)) {
                let mut intersects = false;
                physics::visit_collision_boxes(world, front, |shape| {
                    intersects |= shape.intersects(&bounds);
                });
                if intersects {
                    return false;
                }
            }
        }
    }
    true
}

pub(crate) fn painting_normal(dir: u8) -> DVec3 {
    match dir {
        0 => DVec3::NEG_Z,
        1 => DVec3::NEG_X,
        2 => DVec3::Z,
        _ => DVec3::X,
    }
}

/// EntityPainting.addBorder registrations (item, metadata, texture stem).
pub const PAINTING_BORDERS: [(u16, i16, &str); 9] = [
    (16393, 0, "border_iron"),
    (16394, 0, "border_gold"),
    (16498, 0, "border_steel"),
    (16479, 4, "border_lapis"),
    (DIAMOND, 0, "border_diamond"),
    (DUST_REDSTONE, 0, "border_redstone"),
    (16513, 0, "border_olivine"),
    (16512, 0, "border_quartz"),
    (16555, 0, "border_rubyglass"),
];

fn border_texture(stack: ItemStack) -> Option<&'static str> {
    PAINTING_BORDERS
        .into_iter()
        .find_map(|(id, meta, name)| (stack.id == id && stack.meta == meta).then_some(name))
}

pub fn painting_border_texture(data: &Compound) -> Option<&'static str> {
    painting_border(data).and_then(border_texture)
}

pub(crate) fn painting_border(data: &Compound) -> Option<ItemStack> {
    if data.get("itemExists") != Some(&Tag::Byte(1)) {
        return None;
    }
    let Some(Tag::Int(id)) = data.get("itemID") else {
        return None;
    };
    let meta = match data.get("itemMeta") {
        Some(Tag::Int(meta)) => i16::from(*meta as u8),
        _ => 0,
    };
    (*id != 0).then_some(ItemStack::with_meta(*id as u16, 1, meta))
}

impl Sim {
    /// The `ArtType` the next placed painting uses.
    pub(crate) fn painting_art(&self) -> &'static ArtType {
        art::get(usize::from(self.selected_painting_art))
    }
    /// `PlayerController.setPaintingArt` (`ScreenPaintingPicker` selection).
    pub fn set_painting_art(&mut self, index: usize) {
        self.selected_painting_art = (index % art::ART.len()) as u8;
    }
    /// True once after using a painting in the air (open `ScreenPaintingPicker`).
    pub fn take_painting_picker_request(&mut self) -> bool {
        std::mem::take(&mut self.painting_picker)
    }
    /// `ItemPainting.onUse`: not sneaking, a held painting opens the picker.
    pub(super) fn painting_picker_use(&mut self) -> bool {
        if self.player.crouched || self.inventory.held().map(|s| s.id) != Some(PAINTING_ITEM) {
            return false;
        }
        self.painting_picker = true;
        true
    }
    /// `EntityPainting.canStay` for a painting at `p` facing `dir`.
    pub(crate) fn painting_can_stay(&self, p: DVec3, dir: u8, art: &ArtType) -> bool {
        let bb = painting_box(p, dir, art);
        painting_has_wall(&self.world, p, dir, art)
            && !self
                .entities
                .painting_boxes()
                .iter()
                .any(|(_, other)| other.intersects(&bb))
    }
    /// `ItemPainting.onUseOnBlock`: hang the selected art on a lateral face.
    pub(super) fn place_painting(&mut self, hit: RaycastHit) -> bool {
        if self.inventory.held().map(|s| s.id) != Some(PAINTING_ITEM) {
            return false;
        }
        let Some(dir) = painting_direction(hit.face) else {
            return false;
        };
        let art = self.painting_art();
        let pos = painting_position(hit.pos, dir, art);
        if !self.painting_can_stay(pos, dir, art) {
            return false;
        }
        let id = self
            .entities
            .spawn_extended(WorldEntityKind::Painting, pos, DVec3::ZERO);
        let yaw = f32::from(dir) * 90.0;
        self.entities.set_extra_yaw(id, yaw);
        if let Some(data) = self.entities.data_mut(id) {
            data.insert("Motive".into(), Tag::String(art.key.into()));
            data.insert("Dir".into(), Tag::Byte(dir as i8));
            data.insert("TileX".into(), Tag::Int(hit.pos.x));
            data.insert("TileY".into(), Tag::Int(hit.pos.y));
            data.insert("TileZ".into(), Tag::Int(hit.pos.z));
        }
        if !self.player.creative() {
            self.inventory.take_one();
        }
        true
    }

    pub(super) fn use_painting(&mut self, id: u64) -> bool {
        let held = self.inventory.held();
        if held.is_some_and(|stack| border_texture(stack).is_none()) {
            return false;
        }
        let Some(data) = self.entities.data_mut(id) else {
            return false;
        };
        let old = painting_border(data);
        if held.is_none() && old.is_none() {
            return false;
        }
        data.insert("itemExists".into(), Tag::Byte(i8::from(held.is_some())));
        if let Some(stack) = held {
            data.insert("itemID".into(), Tag::Int(i32::from(stack.id)));
            data.insert("itemMeta".into(), Tag::Int(i32::from(stack.meta)));
            if !self.player.creative() {
                self.inventory.take_one();
            }
        } else {
            data.remove("itemID");
            data.remove("itemMeta");
        }
        if !self.player.creative()
            && let Some(old) = old
            && self.inventory.insert(old, &self.registry) != 0
            && held.is_some()
        {
            self.throw_player_stack(old);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Sim, BlockPos, u64) {
        let mut sim = Sim::new(World::new(555, WorldType::Flat)).unwrap();
        let wall = BlockPos { x: 8, y: 14, z: 8 };
        sim.world.set_block(wall, STONE, 0);
        sim.inventory.slots[0] = Some(ItemStack::new(PAINTING_ITEM, 1));
        assert!(sim.place_painting(RaycastHit {
            pos: wall,
            face: Direction::North,
            distance: 2.0
        }));
        let id = sim
            .extended_entities()
            .find(|entity| entity.pose.kind == WorldEntityKind::Painting)
            .unwrap()
            .pose
            .id;
        (sim, wall, id)
    }

    fn painting_drops(sim: &Sim) -> Vec<ItemStack> {
        sim.entities
            .render_states()
            .filter_map(|entity| match entity.kind {
                EntityKind::Dropped(item) => Some(item),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn painting_support_and_border_replacement() {
        let mut data = Compound::new();
        data.insert("itemExists".into(), Tag::Byte(1));
        for (id, meta, name) in PAINTING_BORDERS {
            data.insert("itemID".into(), Tag::Int(id.into()));
            data.insert("itemMeta".into(), Tag::Int(meta.into()));
            assert_eq!(painting_border_texture(&data), Some(name));
        }
        data.insert("itemID".into(), Tag::Int(16479));
        assert_eq!(painting_border_texture(&data), None);
        data.insert("itemMeta".into(), Tag::Int(260));
        assert_eq!(painting_border_texture(&data), Some("border_lapis"));
        data.insert("itemExists".into(), Tag::Byte(0));
        assert_eq!(painting_border_texture(&data), None);
        {
            let (mut sim, wall, _) = fixture();
            sim.world.set_block(wall, AIR, 0);
            for _ in 0..100 {
                sim.entities.tick_extra(
                    &mut sim.world,
                    &mut sim.player,
                    &Default::default(),
                    false,
                );
            }
            assert!(
                sim.extended_entities()
                    .any(|entity| entity.pose.kind == WorldEntityKind::Painting)
            );
            sim.entities
                .tick_extra(&mut sim.world, &mut sim.player, &Default::default(), false);
            assert!(
                !sim.extended_entities()
                    .any(|entity| entity.pose.kind == WorldEntityKind::Painting)
            );
            assert_eq!(painting_drops(&sim), [ItemStack::new(PAINTING_ITEM, 1)]);
        }
        {
            let (mut sim, _, id) = fixture();
            let kind = WorldEntityKind::Painting;
            sim.inventory.slots[0] = Some(ItemStack::new(STONE, 1));
            assert!(!sim.use_actor(id, kind));
            let iron = ItemStack::new(16393, 1);
            let gold = ItemStack::new(16394, 1);
            sim.inventory.slots[0] = Some(iron);
            assert!(sim.use_actor(id, kind));
            assert!(sim.inventory.held().is_none());
            sim.inventory.slots[0] = Some(gold);
            assert!(sim.use_actor(id, kind));
            assert_eq!(sim.inventory.held(), Some(iron));
            sim.inventory.slots[0] = None;
            assert!(sim.use_actor(id, kind));
            assert_eq!(sim.inventory.held(), Some(gold));
            assert!(sim.use_actor(id, kind));
            sim.attack_actor(id, kind);
            assert_eq!(
                painting_drops(&sim),
                [ItemStack::new(PAINTING_ITEM, 1), gold]
            );
            let (mut sim, _, id) = fixture();
            sim.player.gamemode = crate::player::Gamemode::Creative;
            sim.inventory.slots[0] = Some(gold);
            assert!(sim.use_actor(id, kind));
            assert_eq!(sim.inventory.held(), Some(gold));
            sim.attack_actor(id, kind);
            assert!(painting_drops(&sim).is_empty());
        }
        {
            let (mut sim, _, id) = fixture();
            let kind = WorldEntityKind::Painting;
            sim.inventory.slots[0] = Some(ItemStack::new(16393, 1));
            assert!(sim.use_actor(id, kind));
            sim.inventory.slots.fill(Some(ItemStack::new(STONE, 64)));
            sim.inventory.slots[0] = Some(ItemStack::new(16394, 2));
            assert!(sim.use_actor(id, kind));
            assert_eq!(sim.inventory.held(), Some(ItemStack::new(16394, 1)));
            assert_eq!(painting_drops(&sim), [ItemStack::new(16393, 1)]);
        }
    }
}
