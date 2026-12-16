//! Navigate a detached tag tree. Only Apply writes to the paused simulation.
use super::{
    Action, GuiState, Screen, Ui, WHITE,
    menu::{self, SlotRef},
    world_text::WorldText,
};
use bta_core::nbt::{NbtTag as Tag, parse_snbt_compound};
use bta_world::{
    ItemStack, Sim,
    sim::nbt_editor::{Target, item_snapshot},
};

#[derive(Debug)]
enum Source {
    World(Target),
    Slot(SlotRef, ItemStack),
}

#[derive(Debug)]
pub(super) struct Editor {
    source: Source,
    original: Tag,
    draft: Tag,
    path: Vec<(usize, String)>,
    scroll: usize,
    field: WorldText,
    adding: bool,
    error: bool,
}

fn child(t: &mut Tag, index: usize) -> Option<&mut Tag> {
    match t {
        Tag::Compound(c) => c.values_mut().nth(index),
        Tag::List { items, .. } => items.get_mut(index),
        _ => None,
    }
}

fn array_text<T: ToString>(values: &[T], preview: bool) -> String {
    if preview {
        return format!("{} entries", values.len());
    }
    values
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

fn array_values<T: std::str::FromStr>(text: &str) -> Option<Vec<T>> {
    if text.trim().is_empty() {
        return Some(Vec::new());
    }
    text.split(',').map(|s| s.trim().parse().ok()).collect()
}

fn scalar(t: &Tag, preview: bool) -> Option<(&'static str, String)> {
    Some(match t {
        Tag::Byte(v) => ("Byte", v.to_string()),
        Tag::Short(v) => ("Short", v.to_string()),
        Tag::Int(v) => ("Int", v.to_string()),
        Tag::Long(v) => ("Long", v.to_string()),
        Tag::Float(v) => ("Float", v.to_string()),
        Tag::Double(v) => ("Double", v.to_string()),
        Tag::String(v) => ("String", v.clone()),
        Tag::ByteArray(v) => ("Bytes (0-255)", array_text(v, preview)),
        Tag::ShortArray(v) => ("Shorts", array_text(v, preview)),
        Tag::LongArray(v) => ("Longs", array_text(v, preview)),
        Tag::DoubleArray(v) => ("Doubles", array_text(v, preview)),
        _ => return None,
    })
}

fn assign(t: &mut Tag, text: &str) -> Option<()> {
    *t = match t {
        Tag::Byte(_) => Tag::Byte(text.parse().ok()?),
        Tag::Short(_) => Tag::Short(text.parse().ok()?),
        Tag::Int(_) => Tag::Int(text.parse().ok()?),
        Tag::Long(_) => Tag::Long(text.parse().ok()?),
        Tag::Float(_) => Tag::Float(text.parse().ok().filter(|v: &f32| v.is_finite())?),
        Tag::Double(_) => Tag::Double(text.parse().ok().filter(|v: &f64| v.is_finite())?),
        Tag::String(_) => Tag::String(text.into()),
        Tag::ByteArray(_) => Tag::ByteArray(array_values(text)?),
        Tag::ShortArray(_) => Tag::ShortArray(array_values(text)?),
        Tag::LongArray(_) => Tag::LongArray(array_values(text)?),
        Tag::DoubleArray(_) => Tag::DoubleArray(
            array_values::<f64>(text)?
                .into_iter()
                .map(|n| n.is_finite().then_some(n))
                .collect::<Option<_>>()?,
        ),
        Tag::List { elem_tag, items } => {
            let mut parsed = parse_snbt_compound(&format!("{{v: [{text}]}}"))?;
            let Tag::List {
                elem_tag: kind,
                items: mut added,
            } = parsed.remove("v")?
            else {
                return None;
            };
            if !parsed.is_empty() || added.len() != 1 || (!items.is_empty() && *elem_tag != kind) {
                return None;
            }
            bta_core::nbt::write_named_root(std::io::sink(), "", &added[0]).ok()?;
            *elem_tag = kind;
            items.append(&mut added);
            return Some(());
        }
        Tag::Compound(fields) => {
            let mut added = parse_snbt_compound(&format!("{{{text}}}"))?;
            if added.len() != 1 || added.keys().any(|key| fields.contains_key(key)) {
                return None;
            }
            bta_core::nbt::write_named_root(std::io::sink(), "", added.values().next()?).ok()?;
            fields.append(&mut added);
            return Some(());
        }
        _ => return None,
    };
    Some(())
}

impl GuiState {
    pub(crate) fn open_item_nbt(&mut self, slot: SlotRef, stack: ItemStack) {
        self.open_nbt(Source::Slot(slot, stack), item_snapshot(stack));
    }
    pub(crate) fn open_world_nbt(&mut self, target: Target, tag: Tag) {
        self.open_nbt(Source::World(target), tag);
    }
    fn open_nbt(&mut self, source: Source, original: Tag) {
        self.nbt = Some(Editor {
            source,
            draft: original.clone(),
            original,
            path: vec![],
            scroll: 0,
            field: Default::default(),
            adding: false,
            error: false,
        });
        self.push(Screen::NbtEditor);
    }

    pub(crate) fn apply_nbt(&mut self, sim: &mut Sim) {
        let Some(e) = &mut self.nbt else { return };
        let ok = match e.source {
            Source::World(target) => sim.apply_nbt(target, &e.original, e.draft.clone()),
            Source::Slot(slot, old) => menu::apply_nbt(&mut self.menu, sim, slot, old, &e.draft),
        };
        if ok {
            self.pop();
        } else {
            e.error = true;
        }
    }

    pub(super) fn nbt_screen(&mut self, ui: &mut Ui<'_>, out: &mut Vec<Action>) {
        let tick = self.gui_tick();
        let Some(e) = &mut self.nbt else { return };
        let width = (ui.lw - 16.).min(320.);
        let cx = (ui.lw / 2.).floor();
        let x = cx - width / 2.;
        let bottom = ui.lh - 28.;
        ui.fill([x - 4., 4., width + 8., ui.lh - 8.], [0, 0, 0, 190]);
        let title = e.path.last().map_or("NBT Editor", |(_, name)| name);
        ui.centered(cx, 10., title, WHITE);
        let mut node = &mut e.draft;
        for (index, _) in &e.path {
            node = child(node, *index).expect("editor owns path");
        }
        let summary = scalar(node, true);
        let editing = e.adding || summary.is_some();
        if editing {
            for edit in &ui.input.text_edits {
                e.field.edit(edit, 4096, &mut self.chat);
            }
            let label = if matches!(node, Tag::List { .. }) {
                "New list entry (SNBT)"
            } else {
                summary.map_or("New tag (key: value)", |(ty, _)| ty)
            };
            ui.centered(cx, 36., label, WHITE);
            e.field.draw(ui, [x, 52., width, 20.], "", true, tick);
            if ui.button([cx, 80., width / 2., 20.], "Set", true) || ui.input.enter {
                e.error = assign(node, &e.field.value).is_none();
                if !e.error {
                    if !e.adding {
                        e.path.pop();
                    }
                    e.adding = false;
                }
            }
        } else {
            let visible = ((bottom - 42.) / 20.) as usize;
            let len = match node {
                Tag::Compound(c) => c.len(),
                Tag::List { items, .. } => items.len(),
                _ => 0,
            };
            if ui.input.scroll != 0. {
                e.scroll = e
                    .scroll
                    .saturating_add_signed((-ui.input.scroll.signum()) as isize);
            }
            e.scroll = e.scroll.min(len.saturating_sub(visible));
            let row_width = width - 22.;
            for i in e.scroll..(e.scroll + visible).min(len) {
                let name = match &*node {
                    Tag::Compound(c) => c.keys().nth(i).unwrap().clone(),
                    _ => format!("[{i}]"),
                };
                let value = child(node, i).unwrap();
                let leaf = scalar(value, true);
                let branch = matches!(value, Tag::Compound(_) | Tag::List { .. });
                let locked = e.path.is_empty()
                    && (name == "id"
                        || match e.source {
                            Source::Slot(..) => matches!(name.as_str(), "Expanded" | "Version"),
                            Source::World(Target::Tile(_)) => {
                                matches!(name.as_str(), "x" | "y" | "z")
                            }
                            Source::World(Target::Mob(_)) => name == "AABB",
                        });
                let mut label = match &leaf {
                    Some((ty, v)) => format!("{name} ({ty}) = {v}"),
                    None if branch => format!("{name}  >"),
                    None => format!("{name} (array)"),
                };
                label = label.chars().take((width / 4.) as usize).collect();
                while !label.is_empty() && ui.width(&label) > row_width - 12. {
                    label.pop();
                }
                let y = 24. + 20. * (i - e.scroll) as f32;
                if ui.button([x + row_width + 2., y, 20., 20.], "-", !locked) {
                    match node {
                        Tag::Compound(fields) => {
                            fields.remove(&name);
                        }
                        Tag::List { items, .. } => {
                            items.remove(i);
                        }
                        _ => unreachable!(),
                    }
                    e.error = false;
                    break;
                }
                if ui.button(
                    [x, y, row_width, 20.],
                    &label,
                    !locked && (branch || leaf.is_some()),
                ) {
                    e.path.push((i, name));
                    e.scroll = 0;
                    e.error = false;
                    e.field.set(
                        scalar(child(node, i).unwrap(), false).map_or_else(String::new, |(_, s)| s),
                    );
                    e.field.focus(tick);
                    break;
                }
            }
        }
        if e.error {
            ui.centered(
                cx,
                bottom - 12.,
                "Invalid value or changed target",
                [255, 96, 96, 255],
            );
        }
        let w = width / 3.;
        if ui.button([x, bottom, w, 20.], "Cancel", true) {
            self.pop();
            return;
        }
        if editing || !e.path.is_empty() {
            if ui.button([x + w, bottom, w, 20.], "Back", true) {
                if !e.adding {
                    e.path.pop();
                }
                e.adding = false;
                e.scroll = 0;
                e.error = false;
            }
        } else if ui.button([x + w, bottom, w, 20.], "Apply", true) {
            out.push(Action::ApplyNbt);
        }
        if !editing
            && matches!(node, Tag::Compound(_) | Tag::List { .. })
            && ui.button([x + w * 2., bottom, w, 20.], "+ Tag", true)
        {
            e.adding = true;
            e.field.set(String::new());
            e.field.focus(tick);
            e.error = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::{
        menu::{Button, MenuEvent, MenuOp},
        recipes::RecipeBook,
    };
    use bta_world::{Gamemode, World, WorldType, ids::NBT_WAND};

    #[test]
    fn nbt_wand_array_and_list_edits_are_atomic() {
        for mut tag in [
            Tag::ByteArray(vec![0, 255]),
            Tag::ShortArray(vec![-1, 3]),
            Tag::LongArray(vec![i64::MIN]),
            Tag::DoubleArray(vec![0.5]),
        ] {
            let old = tag.clone();
            assert!(assign(&mut tag, "2, bad").is_none());
            assert_eq!(tag, old);
            assign(&mut tag, &scalar(&old, false).unwrap().1).unwrap();
            assert_eq!(tag, old);
        }
        let mut list = Tag::List {
            elem_tag: 0,
            items: vec![],
        };
        assign(&mut list, "12").unwrap();
        assert!(assign(&mut list, "wrong").is_none());
        assert_eq!(
            list,
            Tag::List {
                elem_tag: 3,
                items: vec![Tag::Int(12)]
            }
        );
    }

    #[test]
    fn nbt_wand_inventory_cancel_apply_and_stale_slot() {
        let mut sim = Sim::new(World::new(1, WorldType::Empty)).unwrap();
        sim.player.gamemode = Gamemode::Creative;
        let mut gui = GuiState::default();
        gui.push(Screen::Inventory);
        let wand = ItemStack::new(NBT_WAND, 1);
        gui.menu.cursor = Some(wand);
        let stack = ItemStack::new(1, 4);
        sim.inventory.slots[9] = Some(stack);
        let slot = SlotRef::Inv(9);
        let book = RecipeBook::shared(&sim.registry);
        let events = menu::apply(
            &mut gui.menu,
            MenuOp::Click {
                slot,
                button: Button::Right,
                shift: false,
            },
            &mut sim,
            &book,
        );
        assert_eq!(events, [MenuEvent::Nbt(slot, stack)]);
        gui.open_item_nbt(slot, stack);
        assert!(gui.sim_paused());
        gui.pop();
        assert!(gui.nbt.is_none());
        assert_eq!(sim.inventory.slots[9], Some(stack));
        gui.open_item_nbt(slot, stack);
        let Tag::Compound(c) = &mut gui.nbt.as_mut().unwrap().draft else {
            panic!()
        };
        assert!(assign(c.get_mut("Count").unwrap(), "128").is_none());
        assign(c.get_mut("Count").unwrap(), "7").unwrap();
        assign(c.get_mut("Data").unwrap(), "overrideName: 1b").unwrap();
        assign(c.get_mut("Data").unwrap(), "name: Pip").unwrap();
        let draft = item_snapshot(stack);
        gui.apply_nbt(&mut sim);
        assert_eq!(gui.top(), Some(&Screen::Inventory));
        assert_eq!(gui.menu.cursor, Some(wand));
        let saved = item_snapshot(sim.inventory.slots[9].unwrap());
        assert_eq!(saved.get_byte("Count"), Some(7));
        assert_eq!(saved.get("Data").unwrap().get_string("name"), Some("Pip"));
        assert!(!menu::apply_nbt(
            &mut gui.menu,
            &mut sim,
            slot,
            stack,
            &draft
        ));
    }
}
