use super::blocks::{FULL, block_face_support};
use super::*;

const LEAF_LAYER: u16 = 721;
const SLATE_LAYER: u16 = 722;
const ASH_LAYER: u16 = 723;
const PERMANENT: u8 = 128;

impl Sim {
    pub(super) fn thin_leaf_layer(&mut self, pos: BlockPos) {
        let data = self.world.meta(pos);
        if data & PERMANENT == 0 && self.drop_rng.next_int_bounded(2) == 0 {
            if data == 0 {
                self.world.set_block(pos, AIR, 0);
            } else {
                self.world.set_block(pos, LEAF_LAYER, data - 1);
            }
        }
    }

    pub(super) fn place_layer_item(
        &mut self,
        hit: RaycastHit,
        stack: ItemStack,
        id: u16,
        events: &mut Vec<SimEvent>,
    ) -> bool {
        let (full, depth_mask, first_data) = match id {
            LAYER_SNOW => (BLOCK_SNOW, 7, PERMANENT),
            LEAF_LAYER => (LEAVES_OAK, 15, PERMANENT),
            SLATE_LAYER => (6, u8::MAX, 0),
            ASH_LAYER => (741, u8::MAX, 0),
            _ => return false,
        };
        if stack.count == 0 {
            return true;
        }

        let mut pos = hit.pos;
        let mut y_hit =
            self.player.eye().y + self.player.look().y * hit.distance - f64::from(pos.y);
        let can_stack = |pos, y_hit: f64| {
            self.world.block(pos) == id
                && y_hit - f64::from(u16::from(self.world.meta(pos) & depth_mask) + 1) * 0.125
                    > -1.0 / 4096.0
        };
        if !can_stack(pos, y_hit) && (!self.can_place_inside(pos) || self.world.block(pos) == id) {
            pos = pos.offset(hit.face);
            y_hit -= f64::from(hit.face.normal().1);
        }
        let (placed, meta) = if can_stack(pos, y_hit) {
            let data = self.world.meta(pos) | first_data;
            if data & depth_mask < 6 {
                (id, data + 1)
            } else {
                (full, if id == LEAF_LAYER { data & !15 } else { 0 })
            }
        } else {
            if !self.can_place_inside(pos) || !has_layer_support(&self.world, pos, id) {
                return true;
            }
            let depth = (self.world.meta(pos) & 7).min(6);
            let height = match id {
                LEAF_LAYER => 0.,
                LAYER_SNOW => f64::from(depth) / 8.,
                _ => f64::from(depth + 1) / 8.,
            };
            let min = DVec3::new(f64::from(pos.x), f64::from(pos.y), f64::from(pos.z));
            if id != LEAF_LAYER {
                let bounds = Aabb {
                    min_x: min.x,
                    min_y: min.y,
                    min_z: min.z,
                    max_x: min.x + 1.,
                    max_y: min.y + height,
                    max_z: min.z + 1.,
                };
                if bounds.intersects(&self.player.bounds())
                    || self.entities.blocks_placement(&bounds)
                {
                    return true;
                }
            }
            (id, first_data)
        };
        if self.world.set_block(pos, placed, meta) {
            if !self.player.creative() {
                self.inventory.take_one();
            }
            events.push(SimEvent::BlockPlaced { pos, id: placed });
        }
        true
    }
}

pub(super) fn has_layer_support(world: &World, pos: BlockPos, id: u16) -> bool {
    id == SLATE_LAYER
        || block_face_support(world, pos.offset(Direction::Down), Direction::Up) == FULL
}
