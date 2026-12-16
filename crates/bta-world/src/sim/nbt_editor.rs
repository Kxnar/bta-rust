//! ItemWandNBT. Snapshot after the interaction tick, then compare before applying.
use super::*;
use crate::{ids::NBT_WAND, save_state};
use bta_core::nbt::{NbtTag as Tag, write_named_root};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Mob(u64),
    Tile(BlockPos),
}

impl Sim {
    pub(super) fn request_nbt(&mut self, target: Target) -> bool {
        if !self.inventory.held().is_some_and(|s| s.id == NBT_WAND)
            || !self.player.creative()
            || self.nbt_snapshot(target).is_none()
        {
            return false;
        }
        self.item_editor = Some(ItemEditor::Nbt(target));
        true
    }

    pub fn nbt_snapshot(&self, target: Target) -> Option<Tag> {
        match target {
            Target::Mob(id) => self.entities.mob_tag(id),
            Target::Tile(pos) => self.world.tile_tag(pos).cloned(),
        }
    }

    pub fn apply_nbt(&mut self, target: Target, original: &Tag, draft: Tag) -> bool {
        if !self.player.creative()
            || !self.inventory.held().is_some_and(|s| s.id == NBT_WAND)
            || self.nbt_snapshot(target).as_ref() != Some(original)
            || !valid(original, &draft)
        {
            return false;
        }
        match target {
            Target::Tile(pos) => {
                if ["x", "y", "z"]
                    .iter()
                    .any(|key| original.get(key) != draft.get(key))
                {
                    return false;
                }
                self.world.restore_tile(pos, draft);
                true
            }
            Target::Mob(id) => self.entities.edit_mob(id, &draft),
        }
    }
}

fn valid(original: &Tag, draft: &Tag) -> bool {
    original.get("id").is_some()
        && original.get("id") == draft.get("id")
        && draft.as_compound().is_some()
        && write_named_root(std::io::sink(), "", draft).is_ok()
}

pub fn item_snapshot(stack: ItemStack) -> Tag {
    let mut fields = save_state::write_stack(stack);
    fields
        .entry("Data".into())
        .or_insert_with(|| Tag::Compound(Default::default()));
    Tag::Compound(fields)
}

pub fn edited_item(stack: ItemStack, draft: &Tag) -> Option<ItemStack> {
    let original = item_snapshot(stack);
    if !valid(&original, draft)
        || draft.get_compound("Data").is_none()
        || ["Expanded", "Version"]
            .iter()
            .any(|k| original.get(k) != draft.get(k))
    {
        return None;
    }
    let edited = save_state::stack(draft)?;
    (edited.id == stack.id && item_snapshot(edited) == *draft).then_some(edited)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entities::{MobSpecies, WorldEntityKind};

    fn setup() -> Sim {
        let mut sim = Sim::new(World::new(112, WorldType::Empty)).unwrap();
        sim.player.gamemode = Gamemode::Creative;
        sim.inventory.slots[0] = Some(ItemStack::new(NBT_WAND, 1));
        sim
    }

    #[test]
    fn nbt_wand_wiki_801_insects_and_other_mob_stores() {
        let mut sim = setup();
        for species in [
            MobSpecies::Butterfly,
            MobSpecies::FireflyCluster,
            MobSpecies::Pig,
            MobSpecies::Creeper,
        ] {
            let kind = WorldEntityKind::Mob(species);
            let id = sim
                .entities
                .spawn_extended(kind, DVec3::new(8., 10., 8.), DVec3::ZERO);
            assert!(sim.use_actor(id, kind));
            let target = Target::Mob(id);
            assert_eq!(sim.take_item_editor(), Some(ItemEditor::Nbt(target)));
            let old = sim.nbt_snapshot(target).unwrap();
            let Tag::Compound(mut data) = old.clone() else {
                panic!()
            };
            data.insert("Nickname".into(), Tag::String("Pip".into()));
            assert!(sim.apply_nbt(target, &old, Tag::Compound(data)));
            assert!(!sim.apply_nbt(target, &old, old.clone()));
            let saved = sim.nbt_snapshot(target).unwrap();
            let mut loaded = Entities::default();
            assert!(loaded.load(&saved));
            assert_eq!(
                loaded.mob_tag(1).unwrap().get_string("Nickname"),
                Some("Pip")
            );
        }
    }

    #[test]
    fn nbt_wand_tile_cancel_reject_and_apply() {
        let mut sim = setup();
        let pos = BlockPos { x: 8, y: 10, z: 8 };
        sim.world.set_block(pos, MOB_SPAWNER, 0);
        sim.player.crouched = true;
        assert!(sim.use_block(
            RaycastHit {
                pos,
                face: Direction::Up,
                distance: 1.
            },
            &mut vec![]
        ));
        let target = Target::Tile(pos);
        assert_eq!(sim.take_item_editor(), Some(ItemEditor::Nbt(target)));
        let old = sim.nbt_snapshot(target).unwrap();
        let Tag::Compound(mut data) = old.clone() else {
            panic!()
        };
        data.insert("x".into(), Tag::Int(12));
        assert!(!sim.apply_nbt(target, &old, Tag::Compound(data.clone())));
        assert_eq!(sim.nbt_snapshot(target).as_ref(), Some(&old));
        data.insert("x".into(), Tag::Int(pos.x));
        data.insert("Delay".into(), Tag::Short(39));
        assert!(sim.apply_nbt(target, &old, Tag::Compound(data)));
        assert!(matches!(
            sim.world.container(pos),
            Some(Container::MobSpawner { delay: 39, .. })
        ));
    }
}
