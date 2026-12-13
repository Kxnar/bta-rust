use super::*;
use bta_core::nbt::NbtTag as Tag;

impl Sim {
    pub fn take_sign_editor_request(&mut self) -> Option<BlockPos> {
        self.sign_editor.take()
    }

    pub fn sign_style(&self, p: BlockPos) -> (u8, u8, bool) {
        let tag = self.world.tile_tag(p);
        let ink = tag
            .and_then(|t| t.get_int("Color"))
            .and_then(|n| u8::try_from(n).ok());
        let picture = tag
            .and_then(|t| t.get_int("Picture"))
            .and_then(|n| u8::try_from(n).ok());
        let glowing = tag
            .and_then(|t| t.get_byte("Glowing"))
            .is_some_and(|n| n != 0);
        (
            ink.filter(|n| *n < 16).unwrap_or(15),
            picture.unwrap_or(0),
            glowing,
        )
    }

    pub fn finish_sign_edit(&mut self, p: BlockPos, lines: [String; 4], picture: u8) -> bool {
        if !self.sign_editable(p) {
            return false;
        }
        let lines = lines.map(|line| {
            let mut units = 0;
            let clipped: String = line
                .chars()
                .take_while(|ch| {
                    units += ch.len_utf16();
                    units <= 15
                })
                .collect();
            if self.player.creative() {
                clipped
            } else {
                strip_sign_colors(&clipped)
            }
        });
        self.set_sign_lines(p, lines)
            && self.set_sign_field(p, "Picture", Tag::Int(i32::from(picture)))
    }

    fn sign_editable(&self, p: BlockPos) -> bool {
        let Some(tag) = self.world.tile_tag(p) else {
            return false;
        };
        if !matches!(self.world.block(p), 710 | 711 | 713 | 714)
            || tag.get_byte("Locked").is_some_and(|n| n != 0)
        {
            return false;
        }
        match (tag.get_long("OwnerUUID_msb"), tag.get_long("OwnerUUID_lsb")) {
            (Some(hi), Some(lo)) => {
                let owner = (u128::from(hi as u64) << 64) | u128::from(lo as u64);
                self.sign_player_uuid() == owner
            }
            _ => false,
        }
    }

    fn sign_player_uuid(&self) -> u128 {
        crate::entities::local_owner(&self.world).unwrap_or_default()
    }

    pub(super) fn set_sign_ink(&mut self, pos: BlockPos, color: u8) -> bool {
        color != self.sign_style(pos).0
            && self.set_sign_field(pos, "Color", Tag::Int(i32::from(color)))
    }

    fn set_sign_field(&mut self, p: BlockPos, key: &str, value: Tag) -> bool {
        let Some(Tag::Compound(mut fields)) = self.world.tile_tag(p).cloned() else {
            return false;
        };
        fields.insert(key.into(), value);
        self.world.restore_tile(p, Tag::Compound(fields));
        true
    }

    pub(super) fn use_sign(&mut self, p: BlockPos) -> bool {
        if !matches!(self.world.block(p), 710 | 711 | 713 | 714) {
            return false;
        }
        let unlocked = self
            .world
            .tile_tag(p)
            .is_some_and(|t| t.get_byte("Locked").is_none_or(|n| n == 0));
        let (ink, _, glowing) = self.sign_style(p);
        let consumed = match self.inventory.held() {
            Some(ItemStack {
                id: 16479, meta, ..
            }) => {
                let color = 15 - (meta as u8 & 15);
                if color == ink || !self.set_sign_field(p, "Color", Tag::Int(i32::from(color))) {
                    return false;
                }
                1
            }
            Some(ItemStack { id: 16476, .. }) if unlocked && !glowing && !self.player.crouched => {
                if !self.set_sign_field(p, "Glowing", Tag::Byte(1)) {
                    return false;
                }
                self.award("light_sign");
                // BlockLogicSign decrements again after the initial consumeItem.
                2
            }
            Some(ItemStack { id: 16469, .. }) if unlocked && !self.player.crouched => {
                if !self.set_sign_field(p, "Locked", Tag::Byte(1)) {
                    return false;
                }
                1
            }
            Some(ItemStack { id: 16538, .. }) => return false,
            _ if !self.player.crouched && self.sign_editable(p) => {
                self.sign_editor = Some(p);
                return true;
            }
            _ => return false,
        };
        if !self.player.creative() {
            let slot = self.inventory.active_slot_index();
            inventory::consume(&mut self.inventory.slots[slot], consumed);
        }
        true
    }

    pub(super) fn flag_item_data(&self, p: BlockPos) -> Option<crate::ItemData> {
        let tile = self.world.container(p)?;
        let Tag::Compound(mut fields) = tile.encode(p, self.world.tile_tag(p)) else {
            return None;
        };
        fields.retain(|key, _| {
            matches!(
                key.as_str(),
                "Colors" | "Flip" | "Items" | "OwnerUUID_msb" | "OwnerUUID_lsb"
            )
        });
        Some(crate::ItemData::intern(
            [("FlagData".into(), Tag::Compound(fields))].into(),
        ))
    }

    pub(super) fn copy_flag(
        &mut self,
        pos: BlockPos,
        mut stack: ItemStack,
        events: &mut Vec<SimEvent>,
    ) -> bool {
        let data = stack.data.get();
        let flag = data.get("FlagData").and_then(Tag::as_compound);
        let Some(source) = self.flag_item_data(pos) else {
            return false;
        };
        let mut fields = flag.cloned().unwrap_or_default();
        if stack.flag_contents() == (true, true) {
            events.push(SimEvent::StatusMessage {
                key: "messages.flag.overwrite",
            });
            return false;
        }
        let source = source.get();
        if let Some(Tag::Compound(pattern)) = source.get("FlagData") {
            for key in ["Colors", "Flip"] {
                if let Some(value) = pattern.get(key) {
                    fields.insert(key.into(), value.clone());
                }
            }
        }
        let owner = self.sign_player_uuid();
        fields.insert("OwnerUUID_msb".into(), Tag::Long((owner >> 64) as i64));
        fields.insert("OwnerUUID_lsb".into(), Tag::Long(owner as i64));
        let mut updated = (*data).clone();
        updated.insert("FlagData".into(), Tag::Compound(fields));
        stack.data = crate::ItemData::intern(updated);
        let slot = self.inventory.active_slot_index();
        self.inventory.slots[slot] = Some(stack);
        events.push(SimEvent::StatusMessage {
            key: "messages.flag.copied",
        });
        true
    }

    pub(super) fn place_flag(
        &mut self,
        hit: RaycastHit,
        stack: ItemStack,
        events: &mut Vec<SimEvent>,
    ) {
        let data = stack.data.get();
        let flag = data.get("FlagData").and_then(Tag::as_compound);
        if hit.face == Direction::Down
            || !self
                .world
                .blocks
                .material_is_solid(self.world.block(hit.pos))
        {
            return;
        }
        let pos = if self.can_place_inside(hit.pos) {
            hit.pos
        } else {
            hit.pos.offset(hit.face)
        };
        if pos.y < 0
            || pos.y >= self.world.generator.world_type.height() as i32
            || !self.can_place_inside(pos)
            || !self.world.set_block(pos, 712, 0)
        {
            return;
        }
        if let Some(flag) = flag
            && let Some(Tag::Compound(mut tile)) = self.world.tile_tag(pos).cloned()
        {
            for key in ["Colors", "Flip", "Items", "OwnerUUID_msb", "OwnerUUID_lsb"] {
                if let Some(value) = flag.get(key) {
                    tile.insert(key.into(), value.clone());
                }
            }
            self.world.restore_tile(pos, Tag::Compound(tile));
        }
        if !self.player.creative() {
            self.inventory.take_one();
        }
        if flag.is_none_or(|tag| {
            !tag.contains_key("OwnerUUID_msb") || !tag.contains_key("OwnerUUID_lsb")
        }) {
            self.screen = Some(Screen::Chest(pos));
        }
        events.push(SimEvent::BlockPlaced { pos, id: 712 });
    }

    pub(super) fn place_sign(
        &mut self,
        hit: RaycastHit,
        stack: ItemStack,
        events: &mut Vec<SimEvent>,
    ) {
        if hit.face == Direction::Down
            || !self
                .world
                .blocks
                .material_is_solid(self.world.block(hit.pos))
        {
            return;
        }
        let pos = if self.can_place_inside(hit.pos) {
            hit.pos
        } else {
            hit.pos.offset(hit.face)
        };
        if !self.can_place_inside(pos) {
            return;
        }
        let painted = stack.id == 16549;
        let (id, rotation) = if hit.face == Direction::Up {
            let yaw = f64::from((self.player.yaw + 180.0) * 16.0 / 360.0);
            let rotation = ((yaw + 0.5).floor() as i32 & 15) as u8;
            (if painted { 713 } else { 710 }, rotation)
        } else {
            (if painted { 714 } else { 711 }, hit.face as u8)
        };
        let paint = if painted {
            (15 - (stack.meta as u8 & 15)) << 4
        } else {
            0
        };
        if self.world.set_block(pos, id, rotation | paint) {
            if !self.world.apply_item_tile_data(pos, stack)
                && let Some(Tag::Compound(mut fields)) = self.world.tile_tag(pos).cloned()
            {
                self.sign_editor = Some(pos);
                let owner = self.sign_player_uuid();
                fields.insert("OwnerUUID_msb".into(), Tag::Long((owner >> 64) as i64));
                fields.insert("OwnerUUID_lsb".into(), Tag::Long(owner as i64));
                self.world.restore_tile(pos, Tag::Compound(fields));
            }
            if !self.player.creative() {
                self.inventory.take_one();
            }
            events.push(SimEvent::BlockPlaced { pos, id });
        }
    }

    pub(super) fn check_sign_support(&mut self, pos: BlockPos, block: u16, meta: u8) {
        let mount = if matches!(block, 710 | 713) {
            Some(Direction::Down)
        } else {
            match meta & 15 {
                2 => Some(Direction::South),
                3 => Some(Direction::North),
                4 => Some(Direction::East),
                5 => Some(Direction::West),
                _ => None,
            }
        };
        if let Some(side) = mount {
            let anchor = pos.offset(side);
            if self.world.ensure_chunk(anchor.chunk()).is_err()
                || self
                    .world
                    .blocks
                    .material_is_solid(self.world.block(anchor))
            {
                return;
            }
        }
        let item = if matches!(block, 713 | 714) {
            ItemStack::with_meta(16549, 1, 15 - i16::from(meta >> 4))
        } else {
            ItemStack::new(16451, 1)
        };
        self.drop_mined_item(pos, item);
        self.world.set_block(pos, AIR, 0);
    }
}

/// Survival signs use the dyed ink color. Creative permits inline colors.
fn strip_sign_colors(line: &str) -> String {
    let mut chars = line.chars().peekable();
    let mut text = String::with_capacity(line.len());
    while let Some(ch) = chars.next() {
        if ch == '§' {
            match chars.peek().copied() {
                Some('0'..='9' | 'a'..='f') => {
                    chars.next();
                    continue;
                }
                Some('<') if chars.clone().any(|c| c == '>') => {
                    chars.by_ref().find(|&c| c == '>');
                    continue;
                }
                _ => {}
            }
        }
        text.push(ch);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_copy_painting_and_painted_block_bits() {
        {
            let mut sim = Sim::new(World::new(5, crate::WorldType::Flat)).unwrap();
            let base = BlockPos { x: 4, y: 100, z: 4 };
            sim.world.ensure_chunk(base.chunk()).unwrap();
            sim.player.set_creative(true);
            let source = base.offset(Direction::East);
            sim.world.set_block(base, STONE, 0);
            sim.world.set_block(source, 713, 0xe3);
            sim.set_sign_field(source, "Text1", Tag::String("Copied".into()));
            sim.set_sign_field(source, "Glowing", Tag::Byte(1));
            sim.pick_block(source, true);
            let stack = sim.inventory.held().unwrap();
            assert_eq!((stack.id, stack.meta), (16549, 1));
            sim.place_sign(
                RaycastHit {
                    pos: base,
                    face: Direction::Up,
                    distance: 1.,
                },
                stack,
                &mut vec![],
            );
            let dest = base.offset(Direction::Up);
            assert_eq!(sim.world.meta(dest) >> 4, 14);
            assert_eq!(
                sim.world.pick_tile_data(dest),
                sim.world.pick_tile_data(source)
            );
            assert_eq!(sim.sign_editor, None);
        }
        {
            let mut sim = Sim::new(World::new(5, crate::WorldType::Flat)).unwrap();
            let base = BlockPos { x: 4, y: 100, z: 4 };
            sim.world.ensure_chunk(base.chunk()).unwrap();
            assert!(sim.world.set_block(base, STONE, 0));
            let pos = base.offset(Direction::Up);
            let hit = |pos, face| RaycastHit {
                pos,
                face,
                distance: 1.,
            };
            let mut events = Vec::new();
            sim.inventory.slots[0] = Some(ItemStack::with_meta(16549, 1, 1));
            sim.use_block(hit(base, Direction::Up), &mut events);
            assert_eq!((sim.world.block(pos), sim.world.meta(pos) >> 4), (713, 14));
            assert_eq!(sim.take_sign_editor_request(), Some(pos));
            assert!(sim.inventory.held().is_none());

            let text = ["North".into(), String::new(), String::new(), String::new()];
            let colored = [
                "§cNorth".into(),
                String::new(),
                String::new(),
                String::new(),
            ];
            assert!(sim.finish_sign_edit(pos, colored, 4));
            sim.use_block(hit(pos, Direction::North), &mut events);
            assert_eq!(sim.take_sign_editor_request(), Some(pos));
            assert_eq!(sim.world.container(pos), Some(Container::Sign(text)));
            // BLOCK-61: a single dust lights the sign and clears the slot.
            for (item, meta, count) in [(16479, 1, 1), (16476, 0, 1), (16469, 0, 1)] {
                sim.inventory.slots[0] = Some(ItemStack::with_meta(item, count, meta));
                sim.use_block(hit(pos, Direction::North), &mut events);
                assert!(sim.inventory.held().is_none());
                assert_eq!(sim.take_sign_editor_request(), None);
            }
            assert_eq!(sim.sign_style(pos), (14, 4, true));
            sim.use_block(hit(pos, Direction::North), &mut events);
            assert_eq!(sim.take_sign_editor_request(), None);
            assert!(!sim.finish_sign_edit(pos, Default::default(), 0));
        }
        {
            let mut sim = Sim::new(World::new(5, crate::WorldType::Flat)).unwrap();
            let base = BlockPos { x: 4, y: 100, z: 4 };
            sim.world.ensure_chunk(base.chunk()).unwrap();
            for (x, id) in [154, 171, 472, 493, 573, 683].into_iter().enumerate() {
                let pos = BlockPos {
                    x: base.x + x as i32,
                    ..base
                };
                assert!(sim.world.set_block(pos, STONE, 0));
                let stack = ItemStack::with_meta(id, 1, 0xe0);
                sim.inventory.slots[0] = Some(stack);
                let hit = RaycastHit {
                    pos,
                    face: Direction::Up,
                    distance: 1.,
                };
                sim.place_held_block(hit, stack, &mut Vec::new());
                assert_eq!(sim.world.block(pos.offset(Direction::Up)), id);
                assert_eq!(
                    sim.world.meta(pos.offset(Direction::Up)) >> 4,
                    14,
                    "block {id}"
                );
            }
        }
    }
}
