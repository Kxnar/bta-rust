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
            line.chars()
                .take_while(|ch| {
                    units += ch.len_utf16();
                    units <= 15
                })
                .collect()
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
                crate::entities::local_owner(&self.world) == Some(owner)
            }
            // Older Rust single-player saves have no owner field.
            _ => tag.get_string("Owner").is_none_or(str::is_empty),
        }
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
        let held = self.inventory.held();
        let edit = match held.map(|s| s.id) {
            Some(16479) => {
                let color = 15 - (held.unwrap().meta as u8 & 15);
                if color == ink || !self.set_sign_field(p, "Color", Tag::Int(i32::from(color))) {
                    return false;
                }
                false
            }
            Some(16476) if unlocked && !glowing && !self.player.crouched => {
                if !self.set_sign_field(p, "Glowing", Tag::Byte(1)) {
                    return false;
                }
                self.award("light_sign");
                false
            }
            Some(16469) if unlocked && !self.player.crouched => {
                if !self.set_sign_field(p, "Locked", Tag::Byte(1)) {
                    return false;
                }
                false
            }
            Some(16538) => return false,
            _ if !self.player.crouched && self.sign_editable(p) => true,
            _ => return false,
        };
        if edit {
            self.sign_editor = Some(p);
        } else if !self.player.creative {
            self.inventory.take_one();
        }
        true
    }

    pub(super) fn place_sign(
        &mut self,
        hit: RaycastHit,
        stack: ItemStack,
        events: &mut Vec<SimEvent>,
    ) {
        if hit.face == Direction::Down {
            return;
        }
        let support = self.world.block(hit.pos);
        let pos = if self.world.blocks.is_replaceable(support) {
            hit.pos
        } else {
            hit.pos.offset(hit.face)
        };
        if !self.world.contains(pos)
            || !self.world.blocks.is_replaceable(self.world.block(pos))
            || !self
                .world
                .blocks
                .is_solid(self.world.block(pos.offset(hit.face.opposite())))
        {
            return;
        }
        let painted = stack.id == 16549;
        let (id, rotation) = if hit.face == Direction::Up {
            let rotation =
                (((self.player.yaw + 180.0) * 16.0 / 360.0 + 0.5).floor() as i32 & 15) as u8;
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
            if let Some(owner) = crate::entities::local_owner(&self.world)
                && let Some(Tag::Compound(mut fields)) = self.world.tile_tag(pos).cloned()
            {
                fields.insert("OwnerUUID_msb".into(), Tag::Long((owner >> 64) as i64));
                fields.insert("OwnerUUID_lsb".into(), Tag::Long(owner as i64));
                self.world.restore_tile(pos, Tag::Compound(fields));
            }
            if !self.player.creative {
                self.inventory.take_one();
            }
            self.sign_editor = Some(pos);
            events.push(SimEvent::BlockPlaced { pos, id });
        }
    }
}
