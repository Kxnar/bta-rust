//! Air-use requests for the label editor and creative spawner wand.
use super::*;
use bta_core::nbt::NbtTag as Tag;

const LABEL: u16 = 16518;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemEditor {
    Label { slot: usize, color: u8 },
    Wand { slot: usize },
    Spawner { pos: BlockPos },
    Nbt(nbt_editor::Target),
    WrongMode,
}

impl Sim {
    pub(super) fn request_item_editor(&mut self) -> bool {
        let Some(held) = self.inventory.held() else {
            return false;
        };
        let slot = self.inventory.active_slot_index();
        self.item_editor = Some(match held.id {
            LABEL => {
                let data = held.data.get();
                if matches!(data.get("overrideName"),Some(Tag::Byte(n)) if *n!=0) {
                    return false;
                }
                let color = match (data.get("overrideColor"), data.get("color")) {
                    (Some(Tag::Byte(n)), Some(Tag::Byte(c))) if *n != 0 => *c as u8,
                    _ => 0,
                };
                ItemEditor::Label { slot, color }
            }
            SPAWNER_WAND if self.player.creative() => ItemEditor::Wand { slot },
            SPAWNER_WAND => ItemEditor::WrongMode,
            _ => return false,
        });
        true
    }

    pub fn take_item_editor(&mut self) -> Option<ItemEditor> {
        self.item_editor.take()
    }

    pub fn finish_label(&mut self, slot: usize, name: &str) {
        let Some(Some(stack)) = self.inventory.slots.get_mut(slot) else {
            return;
        };
        if stack.id != LABEL {
            return;
        }
        let mut tags = (*stack.data.get()).clone();
        let mut text = String::new();
        let mut chars = name.chars().take(16).peekable();
        while let Some(ch) = chars.next() {
            if ch == '§' && !self.player.creative() {
                if matches!(chars.peek(), Some('0'..='9' | 'a'..='f')) {
                    chars.next();
                    continue;
                }
                if chars.peek() == Some(&'<') && chars.clone().any(|c| c == '>') {
                    chars.find(|&c| c == '>');
                    continue;
                }
            }
            text.push(ch);
        }
        if text.is_empty() {
            tags.remove("overrideName");
            tags.remove("name");
        } else {
            tags.insert("overrideName".into(), Tag::Byte(1));
            tags.insert("name".into(), Tag::String(text));
        }
        stack.data = ItemData::intern(tags);
    }

    pub fn set_spawner_mob(&mut self, pos: BlockPos, entity_id: String) {
        if self.player.creative()
            && self.world.block(pos) == MOB_SPAWNER
            && let Some(Container::MobSpawner { delay, .. }) = self.world.container(pos)
        {
            self.world
                .set_container(pos, Container::MobSpawner { entity_id, delay });
        }
    }

    pub fn set_wand_mob(&mut self, slot: usize, key: String) {
        if !self.player.creative() {
            return;
        }
        let Some(Some(stack)) = self.inventory.slots.get_mut(slot) else {
            return;
        };
        if stack.id != SPAWNER_WAND {
            return;
        }
        let mut tags = (*stack.data.get()).clone();
        tags.insert("monster".into(), Tag::String(key));
        stack.data = ItemData::intern(tags);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wiki_wand_label_is_visible_on_each_summoned_mob() {
        let mut sim = Sim::new(World::new(112, WorldType::Empty)).unwrap();
        let pos = BlockPos { x: 8, y: 10, z: 8 };
        sim.world.set_block(pos, STONE, 0);
        sim.player.gamemode = Gamemode::Creative;
        let mut wand = ItemStack::new(SPAWNER_WAND, 1);
        wand.data = ItemData::intern(
            [
                ("overrideName".into(), Tag::Byte(1)),
                ("name".into(), Tag::String("Pip".into())),
                ("overrideColor".into(), Tag::Byte(1)),
                ("color".into(), Tag::Byte(7)),
            ]
            .into(),
        );
        sim.inventory.slots[0] = Some(wand);
        for face in [Direction::Up, Direction::East] {
            assert!(sim.use_block(
                RaycastHit {
                    pos,
                    face,
                    distance: 1.
                },
                &mut vec![]
            ));
        }
        let labels: Vec<_> = sim
            .entities
            .named_mobs(1.)
            .map(|(name, color, ..)| (name, color))
            .collect();
        assert_eq!(labels, [("Pip", 7); 2]);
        assert_eq!(sim.inventory.held(), Some(wand));
    }

    #[test]
    fn label_and_spawner_wand_editors() {
        {
            let mut s = Sim::new(World::new(13, WorldType::Empty)).unwrap();
            let mut label = ItemStack::new(LABEL, 1);
            label.data = ItemData::intern(
                [
                    ("overrideColor".into(), Tag::Byte(1)),
                    ("color".into(), Tag::Byte(7)),
                ]
                .into(),
            );
            s.inventory.slots[0] = Some(label);
            assert!(s.use_held_item());
            assert_eq!(
                s.take_item_editor(),
                Some(ItemEditor::Label { slot: 0, color: 7 })
            );
            assert_eq!(s.take_item_editor(), None);
            s.finish_label(0, "§aBlue sheep");
            let tags = s.inventory.held().unwrap().data.get();
            assert_eq!(tags.get("name"), Some(&Tag::String("Blue sheep".into())));
            assert_eq!(tags.get("color"), Some(&Tag::Byte(7)));
            assert!(!s.request_item_editor());
        }
        {
            let mut s = Sim::new(World::new(13, WorldType::Empty)).unwrap();
            s.inventory.slots[0] = Some(ItemStack::new(SPAWNER_WAND, 1));
            assert!(s.use_held_item());
            assert_eq!(s.take_item_editor(), Some(ItemEditor::WrongMode));
            s.player.gamemode = Gamemode::Creative;
            assert!(s.use_held_item());
            assert_eq!(s.take_item_editor(), Some(ItemEditor::Wand { slot: 0 }));
            s.set_wand_mob(0, "minecraft:deer".into());
            assert_eq!(
                s.inventory.held().unwrap().data.get().get("monster"),
                Some(&Tag::String("minecraft:deer".into()))
            );
        }
        {
            let mut sim = Sim::new(World::new(112, WorldType::Empty)).unwrap();
            let p = BlockPos { x: 8, y: 10, z: 8 };
            sim.world.ensure_chunk(p.chunk()).unwrap();
            sim.world.set_block(p, STONE, 0);
            sim.player.gamemode = Gamemode::Creative;
            sim.inventory.slots[0] = Some(ItemStack::new(SPAWNER_WAND, 1));
            sim.set_wand_mob(0, "minecraft:deer".into());
            for (face, at) in [
                (Direction::Down, [8.5, 10., 8.5]),
                (Direction::Up, [8.5, 11., 8.5]),
                (Direction::North, [8.5, 10.5, 8.]),
                (Direction::South, [8.5, 10.5, 9.]),
                (Direction::West, [8., 10.5, 8.5]),
                (Direction::East, [9., 10.5, 8.5]),
            ] {
                let hit = RaycastHit {
                    pos: p,
                    face,
                    distance: 1.,
                };
                assert!(sim.use_block(hit, &mut vec![]));
                assert_eq!(sim.take_item_editor(), None);
                let actor = sim.extended_entities().last().unwrap();
                assert_eq!(
                    actor.pose.kind,
                    entities::WorldEntityKind::Mob(entities::MobSpecies::Deer)
                );
                assert_eq!(actor.pose.position, DVec3::from_array(at));
            }
        }
    }
}
