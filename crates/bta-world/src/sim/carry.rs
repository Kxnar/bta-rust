use super::*;
use bta_core::nbt::NbtTag as Tag;

impl Sim {
    pub(super) fn pickup_tile(&mut self, p: BlockPos) -> bool {
        if self.player.held_object.is_some() {
            return false;
        }
        let block = self.world.block(p);
        let data = self.world.meta(p);
        let meta = match block {
            BASKET => data,
            680..=683 => data & 0xf0,
            DISPENSER | ACTIVATOR | 660..=663 | 670..=671 => data & !7 | Direction::North as u8,
            _ => return false,
        };
        let entity = self
            .world
            .tile_tag(p)
            .cloned()
            .or_else(|| self.world.container(p).map(|c| c.encode(p, None)));
        if (680..=683).contains(&block) {
            self.split_chest(p);
        }
        self.world.set_block(p, AIR, 0);
        self.player.held_object = Some(HeldObject {
            block,
            meta,
            entity,
        });
        true
    }

    pub(super) fn place_held_object(&mut self, p: BlockPos, face: Direction) -> Option<u16> {
        let held = self.player.held_object.as_ref()?;
        if !self.world.contains(p) || !self.world.blocks.is_replaceable(self.world.block(p)) {
            return None;
        }
        let block = held.block;
        let rotation = ((self.player.yaw / 90.).round() as i32).rem_euclid(4) as u8;
        let meta = match block {
            680..=683 => held.meta & 0xf0 | rotation,
            ACTIVATOR | DISPENSER => self.placement_face(face, rotation) as u8,
            660..=663 | 670..=671 => [2, 5, 3, 4][usize::from(rotation)],
            _ => held.meta,
        };
        if !self.world.set_block(p, block, meta) {
            return None;
        }
        if let Some(tile) = self.player.held_object.take()?.entity {
            self.world.restore_tile(p, tile);
        }
        if (680..=683).contains(&block) {
            self.join_chest(p, block, meta, None);
        }
        Some(block)
    }

    pub(super) fn drop_held_object(&mut self) {
        if self.player.held_object.is_none() {
            return;
        }
        let center = BlockPos::from_coords(self.player.eye().to_array());
        let mut last = center;
        for y in center.y - 1..=center.y + 1 {
            for x in center.x - 1..=center.x + 1 {
                for z in center.z - 1..=center.z + 1 {
                    last = BlockPos { x, y, z };
                    if self.place_held_object(last, Direction::Up).is_some() {
                        return;
                    }
                }
            }
        }
        let held = self.player.held_object.take().unwrap();
        if let Some(tile) = &held.entity {
            if held.block == BASKET {
                // TileEntity.tryPlace updates tilePos even on its last failed attempt.
                self.spill_basket(last, tile);
            } else {
                for item in tile.get_list("Items").unwrap_or_default() {
                    if let Some(stack) = save_state::stack(item) {
                        self.spawn_tagged_stack(stack, item, self.player.eye(), DVec3::Y * 0.1);
                    }
                }
            }
        }
        let block = match held.block {
            660..=663 | 670..=671 => held.block & !1,
            id => id,
        };
        self.drop_stack(
            ItemStack::with_meta(
                if block == BASKET {
                    BASKET_ITEM
                } else {
                    block_item(&self.registry, block)
                },
                1,
                if block == 683 {
                    i16::from(held.meta & 0xf0)
                } else {
                    0
                },
            ),
            self.player.eye(),
            DVec3::Y * 0.1,
        );
    }

    pub(super) fn transfer_cart_chest(&mut self, id: u64) -> bool {
        let Some(data) = self.entities.data_mut(id) else {
            return false;
        };
        match data.get("Type") {
            Some(Tag::Int(1))
                if self.player.held_object.is_none() && self.inventory.held().is_none() =>
            {
                let meta = match data.get("TypeMeta") {
                    Some(Tag::Int(m)) => *m as u8,
                    _ => 0,
                };
                let mut tile = Container::Chest([None; 27]).encode(BlockPos::default(), None);
                if let (Tag::Compound(fields), Some(items)) = (&mut tile, data.remove("Items")) {
                    fields.insert("Items".into(), items);
                }
                self.player.held_object = Some(HeldObject {
                    block: if meta & 1 == 0 { 682 } else { 683 },
                    meta: meta & 0xf0,
                    entity: Some(tile),
                });
                data.insert("Type".into(), Tag::Int(0));
                data.insert("TypeMeta".into(), Tag::Int(0));
                if self.cart_screen == Some(id) {
                    self.cart_screen = None;
                    self.screen = None;
                }
            }
            None | Some(Tag::Int(0)) if self.mounted != Some(id) => {
                let Some(held) = &self.player.held_object else {
                    return false;
                };
                if !(680..=683).contains(&held.block) {
                    return false;
                }
                let Some(tile) = held.entity.as_ref() else {
                    return false;
                };
                if !matches!(tile.get_string("id"), Some("minecraft:chest" | "Chest")) {
                    return false;
                }
                if let Some(items) = tile.get("Items") {
                    data.insert("Items".into(), items.clone());
                } else {
                    data.remove("Items");
                }
                data.insert("Type".into(), Tag::Int(1));
                let meta = held.meta & 0xf0 | u8::from(held.block == 683);
                data.insert("TypeMeta".into(), Tag::Int(meta.into()));
                self.player.held_object = None;
            }
            _ => return false,
        }
        true
    }

    pub(super) fn tick_held_object(&mut self) {
        let Some(mut held) = self.player.held_object.take() else {
            return;
        };
        if let Some(tile) = &mut held.entity {
            match held.block {
                BASKET => {
                    let origin = self.player.position - DVec3::new(0.5, 0., 0.5);
                    self.collect_basket(tile, origin);
                }
                660..=663 | 670..=671 => {
                    if let Some(mut machine) = Container::decode(tile) {
                        let active = match &mut machine {
                            Container::Furnace(f) => {
                                f.tick(&self.registry);
                                f.burn_ticks > 0
                            }
                            Container::BlastFurnace(f) => {
                                f.tick(&self.registry);
                                f.burn_ticks > 0
                            }
                            Container::Trommel(t) => {
                                if let Some(out) = t.tick(&self.registry, &mut self.drop_rng) {
                                    self.drop_stack(out, self.player.position, DVec3::ZERO);
                                }
                                t.burn_ticks > 0
                            }
                            _ => false,
                        };
                        held.block = held.block & !1 | u16::from(active);
                        *tile = machine
                            .encode(containers::position(tile).unwrap_or_default(), Some(tile));
                    }
                }
                500 | 501 => {
                    let seen = self.held_sensor_sees(held.meta);
                    if seen && held.block == 500 {
                        // Java plays it at the position left in the carried tile.
                        let at = containers::position(tile).unwrap_or_default();
                        self.sounds.push((at, "tile.sensor_block.sense"));
                    }
                    held.block = 500 + u16::from(seen);
                }
                _ => {}
            }
        }
        self.player.held_object = Some(held);
    }

    pub(super) fn spawn_tagged_stack(
        &mut self,
        stack: ItemStack,
        tag: &Tag,
        pos: DVec3,
        velocity: DVec3,
    ) {
        let id = self
            .entities
            .spawn(EntityKind::Dropped(stack), pos, velocity);
        // Keep foreign fields, but store the migrated stack: a tag without the
        // version marks would be converted again on the next load.
        let mut item = tag.as_compound().cloned().unwrap_or_default();
        item.extend(save_state::write_stack(stack));
        self.entities
            .data_mut(id)
            .unwrap()
            .insert("Item".into(), Tag::Compound(item));
    }
}
