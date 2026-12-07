//! `ItemPainting` / `EntityPainting`: the player's selected `ArtType`, the picker
//! request from using a painting in the air, and wall placement with `canStay`.
use super::*;
use crate::art::{self, ArtType, PAINTING_ITEM};
use crate::entities::WorldEntityKind;
use bta_core::nbt::NbtTag as Tag;

/// `EntityPainting` wall offset from the clicked block's centre.
const WALL_OFFSET: f64 = 0.53;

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
        1.0 / 32.0,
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
        let (wb, hb) = art.blocks();
        let normal = match dir {
            0 => DVec3::NEG_Z,
            1 => DVec3::NEG_X,
            2 => DVec3::Z,
            _ => DVec3::X,
        };
        let along = if dir.is_multiple_of(2) {
            DVec3::X
        } else {
            DVec3::Z
        };
        let floor = |v: DVec3| BlockPos {
            x: v.x.floor() as i32,
            y: v.y.floor() as i32,
            z: v.z.floor() as i32,
        };
        for i in 0..wb {
            for j in 0..hb {
                let cell = p
                    + along * (f64::from(i) - f64::from(wb - 1) / 2.0)
                    + DVec3::Y * (f64::from(j) - f64::from(hb - 1) / 2.0);
                let front = floor(cell);
                let back = floor(cell - normal * 0.5);
                let blocks = &self.world.blocks;
                if !blocks.is_solid(self.world.block(back))
                    || blocks.is_collidable(self.world.block(front))
                {
                    return false;
                }
            }
        }
        !self
            .entities
            .painting_boxes()
            .iter()
            .any(|o| o.intersects(&bb))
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
        if !self.player.creative {
            self.inventory.take_one();
        }
        true
    }
}
