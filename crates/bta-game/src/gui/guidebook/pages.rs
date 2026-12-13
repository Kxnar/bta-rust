//! RecipePageCrafting, RecipePageSmelting, RecipePageBlastSmelting and RecipePageTrommel.
use super::super::{
    GuiContext, GuiState, Ui,
    recipes::{Category, Choice, RecipeBook},
    stack_name,
    widgets::centered_left,
};
use super::search::Query;
use bta_core::rng::JavaRandom;
use bta_world::ItemStack;
use std::{collections::HashMap, time::SystemTime};

#[derive(Clone, Debug, Default)]
pub(super) struct Cycles {
    tick: Option<u64>,
    counters: HashMap<Category, u8>,
    trommel: u8,
    visible: Vec<(Category, usize)>,
    pages: HashMap<usize, Cycle>,
    query: String,
    previous: Vec<(Category, usize)>,
}

#[derive(Clone, Copy, Debug)]
struct Cycle {
    seed: i64,
    frame: usize,
    loot: usize,
}

impl Cycles {
    // ScreenGuidebook ticks left then right. The counters are static per Java
    // page class, but only the page that crosses a threshold advances its slots.
    pub(super) fn begin_frame(&mut self, tick: u64) {
        let elapsed = tick.saturating_sub(self.tick.replace(tick).unwrap_or(tick));
        for _ in 0..elapsed {
            if self.visible.is_empty() {
                break;
            }
            for &(category, id) in &self.visible {
                let page = self.pages.get_mut(&id).unwrap();
                let counter = self.counters.entry(category).or_default();
                *counter += 1;
                if *counter > 20 {
                    *counter = 0;
                    page.frame += 1;
                }
                if category == Category::Trommel {
                    self.trommel += 1;
                    if self.trommel > 25 {
                        self.trommel = 0;
                        page.loot += 1;
                    }
                }
            }
        }
        std::mem::swap(&mut self.previous, &mut self.visible);
        self.visible.clear();
    }

    fn page(&mut self, category: Category, id: usize, query: &str) -> Cycle {
        if self.query != query {
            self.query = query.to_owned();
            self.pages.clear();
            self.visible.clear();
        }
        if category == Category::Crafting && !self.previous.contains(&(category, id)) {
            self.pages.remove(&id);
        }
        self.visible.push((category, id));
        *self.pages.entry(id).or_insert_with(|| Cycle {
            seed: SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as i64,
            frame: 0,
            loot: 0,
        })
    }
}

fn member(choice: &Choice, cursor: usize) -> Option<ItemStack> {
    let mut item = *choice
        .options
        .get(cursor.checked_rem(choice.options.len())?)?;
    item.meta = item.meta.max(0);
    Some(item)
}

// SlotGuidebook.applySearchFilter retains the original group if no member matches.
fn ingredient(
    choice: &Choice,
    query: Option<&Query>,
    ctx: &GuiContext<'_>,
    rng: &mut JavaRandom,
    frame: usize,
) -> Option<ItemStack> {
    if choice.options.len() < 2 {
        return member(choice, 0);
    }
    let matches = query
        .map(|q| {
            choice
                .options
                .iter()
                .copied()
                .filter(|&s| q.matches_name(&stack_name(ctx.assets, s)))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let len = if matches.is_empty() {
        choice.options.len()
    } else {
        matches.len()
    };
    let cursor = rng.next_int_bounded(len as i32) as usize + frame;
    matches
        .get(cursor % len)
        .copied()
        .or_else(|| member(choice, cursor))
}

fn random_for_frame(seed: i64, frame: usize) -> JavaRandom {
    let mut random = JavaRandom::new(seed.wrapping_add(frame as i64));
    JavaRandom::new(random.next_long())
}

fn procedural(
    ctx: &GuiContext<'_>,
    kind: &str,
    grid: &mut [Option<ItemStack>; 9],
    frame: usize,
    random: &mut JavaRandom,
) -> Option<ItemStack> {
    use bta_core::nbt::{Compound, NbtTag};
    use bta_world::{ItemData, inventory::block_item};
    // DisplayAdapterMapDuplication and the two label adapters supply their
    // own default stacks. The registry has no symbols for these recipes.
    const MAP: u16 = 16486;
    const LABEL: u16 = 16518;
    const DYE: u16 = 16479;
    const NAMES: [&str; 12] = [
        "Useless",
        "Bob",
        "Steve",
        "Adam",
        "Lucas",
        "George",
        "Ferdinand",
        "Hemingway",
        "Greg",
        "Brian",
        "Fells",
        "Herobrine",
    ];
    if kind == "procedural:RecipeEntryMapDuplication" {
        grid[0] = Some(ItemStack::with_meta(MAP, 1, 1));
        grid[1] = Some(ItemStack::new(MAP, 1));
        return Some(ItemStack::with_meta(MAP, 2, 1));
    }
    let dye = kind == "procedural:RecipeEntryLabelDye";
    if !dye && kind != "procedural:RecipeEntryLabel" {
        return None;
    }
    let mut label = ItemStack::new(LABEL, 1);
    let mut tags = Compound::new();
    if frame > 0 {
        let name = NAMES[random.next_int_bounded(NAMES.len() as i32) as usize];
        tags.insert("overrideName".into(), NbtTag::Byte(1));
        tags.insert("name".into(), NbtTag::String(name.into()));
        label.data = ItemData::intern(tags.clone());
    }
    grid[0] = Some(label);
    let mut output = if dye {
        let color = if frame == 0 {
            0
        } else {
            random.next_int_bounded(16) as i16
        };
        grid[1] = Some(ItemStack::with_meta(DYE, 1, color));
        if frame > 0 {
            tags.insert("overrideColor".into(), NbtTag::Byte(1));
            tags.insert("color".into(), NbtTag::Byte(15 - color as i8));
        }
        label
    } else {
        let selected = if frame == 0 {
            0
        } else {
            random.next_int_bounded(100) as usize
        };
        let reg = &ctx.assets.registry;
        let id = if selected < 50 {
            let mut blocks: Vec<_> = reg
                .blocks
                .iter()
                .map(|b| b.id)
                .filter(|&id| id > 0)
                .collect();
            blocks.sort_unstable();
            block_item(reg, *blocks.get(selected)?)
        } else {
            let mut items: Vec<_> = reg
                .items
                .iter()
                .map(|i| i.id)
                .filter(|&id| id > 16384)
                .collect();
            items.sort_unstable();
            *items.get(selected - 50)?
        };
        grid[1] = Some(ItemStack::new(id, 1));
        grid[1]?
    };
    output.data = ItemData::intern(tags);
    Some(output)
}

impl GuiState {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn recipe_page(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        [x, y]: [f32; 2],
        book: &RecipeBook,
        rows: &[Vec<usize>],
        _tick: u64,
        hover: &mut Option<(ItemStack, Option<String>)>,
    ) {
        let Some(&first) = rows.first().and_then(|row| row.first()) else {
            let text = ctx
                .assets
                .lang
                .translate("guidebook.section.search.error.no_recipes");
            ui.text_flat(
                centered_left(x + 79., ui.width(text)),
                y + 110.,
                text,
                [128, 128, 128, 255],
            );
            return;
        };
        let raw = self.guide.search.query();
        let cycle = self
            .guide
            .cycles
            .page(book.entries[first].category, first, raw);
        let query = (!raw.is_empty()).then(|| Query::parse(raw));
        for (row, group) in rows.iter().enumerate() {
            let mut rng = JavaRandom::new(cycle.seed ^ row as i64);
            let frame = cycle.frame;
            let variant = (rng.next_int_bounded(group.len() as i32) as usize + frame) % group.len();
            let index = group[variant];
            let e = &book.entries[index];
            let row = row as f32;
            let arrow = [234., 0., 22., 15.];
            match e.category {
                Category::Crafting => {
                    let y = y + 64. * row;
                    ui.sheet("guidebook", arrow, x + 88., y + 31.);
                    let kind = e.recipe_type.as_str();
                    let dye = kind == "minecraft:crafting/dyeing";
                    let ring = dye || kind == "minecraft:crafting/undyeing";
                    let repair = kind == "minecraft:crafting/repairable";
                    let scrap = kind == "minecraft:crafting/scrap";
                    let large = ring
                        || if e.shaped {
                            e.width > 2 || e.height > 2
                        } else {
                            e.inputs.len() > 4
                        };
                    let (size, left, top) = if large { (3, 33., 13.) } else { (2, 45., 22.) };
                    let nested = rng.next_int_bounded(4096) as usize + frame;
                    let mut random = random_for_frame(rng.next_long(), frame);
                    let mut grid = [None; 9];
                    let mut choices = [None; 9];
                    for cell in 0..size * size {
                        let choice = if ring {
                            e.inputs.get(usize::from(cell == 4))
                        } else if repair {
                            e.inputs.get(usize::from(cell != 0))
                        } else if e.shaped {
                            e.grid[cell / size * 3 + cell % size].as_ref()
                        } else {
                            e.inputs.get(cell)
                        };
                        let Some(choice) = choice else { continue };
                        choices[cell] = Some(choice);
                        // GroupCursor shares the nested member index across every
                        // symbol. Ordinary SlotGuidebook instances start independently.
                        grid[cell] = if group.len() > 1 {
                            member(choice, nested)
                        } else {
                            ingredient(choice, query.as_ref(), ctx, &mut rng, frame)
                        };
                        if let Some(item) = &mut grid[cell] {
                            item.count = 1;
                        }
                    }
                    let mut output = e.output;
                    if ring && let Some(out) = &mut output {
                        out.count = 8;
                        if dye && let Some(center) = &mut grid[4] {
                            center.meta = if frame == 0 {
                                26
                            } else {
                                random.next_int_bounded(16) as i16
                            };
                            out.meta = if frame == 0 {
                                26
                            } else {
                                e.guide_dye_meta(center.meta)
                            };
                        }
                    }
                    if frame > 0 && (repair || scrap || kind == "minecraft:crafting/uses_tool") {
                        let slot = usize::from(kind == "minecraft:crafting/uses_tool");
                        if let Some(item) = &mut grid[slot]
                            && let Some(def) = ctx
                                .assets
                                .registry
                                .items
                                .iter()
                                .find(|d| d.id == item.id && d.max_damage > 0)
                        {
                            if repair {
                                random = random_for_frame(cycle.seed ^ row as i64, (frame - 1) / 3);
                            }
                            item.meta = random.next_int_bounded(def.max_damage as i32) as i16;
                        }
                        if repair {
                            let skip = JavaRandom::new(cycle.seed.wrapping_add(frame as i64))
                                .next_int_bounded(3)
                                as usize;
                            grid[1..1 + skip].fill(None);
                        }
                        if repair || scrap {
                            let mut preview = grid;
                            output = book.craft(index, &mut preview);
                        }
                    }
                    if kind.starts_with("procedural:") {
                        output = procedural(ctx, kind, &mut grid, frame, &mut random);
                    }
                    for cell in 0..size * size {
                        let pos = [
                            x + left + 18. * (cell % size) as f32,
                            y + top + 18. * (cell / size) as f32,
                        ];
                        self.guide_slot(ui, ctx, pos, grid[cell], hover, choices[cell]);
                    }
                    self.guide_slot(ui, ctx, [x + 113., y + 31.], output, hover, None);
                }
                Category::Furnace | Category::Blast => {
                    let y = y + 16. + 32. * row;
                    ui.sheet("guidebook", arrow, x + 71., y);
                    let count = if e.category == Category::Blast { 2 } else { 1 };
                    for i in 0..count {
                        let input = e.inputs.get(i);
                        let shown = input.and_then(|c| ingredient(c, None, ctx, &mut rng, frame));
                        self.guide_slot(
                            ui,
                            ctx,
                            [x + 47. - 20. * (count - 1 - i) as f32, y],
                            shown,
                            hover,
                            input,
                        );
                    }
                    self.guide_slot(ui, ctx, [x + 103., y], e.output, hover, None);
                }
                Category::Trommel => {
                    let y = y + 29. + 64. * row;
                    ui.sheet("guidebook", arrow, x + 44., y);
                    let last = e.weighted.len().saturating_sub(1);
                    let batch = if last > 8 {
                        cycle.loot % (1 + (last as f32 / 9.).round() as usize)
                    } else {
                        0
                    };
                    let mut loot =
                        random_for_frame(rng.next_long(), if last > 8 { cycle.loot } else { 0 });
                    for i in 0..9 {
                        let shown = e.weighted.get(batch * 9 + i).map(|w| {
                            let mut item = w.stack;
                            item.count = w.min;
                            if w.max > w.min {
                                item.count +=
                                    loot.next_int_bounded(i32::from(w.max - w.min) + 1) as u16;
                            }
                            if let Some([min, max]) = w.meta_range.filter(|[min, max]| max >= min) {
                                item.meta = (i32::from(min)
                                    + loot.next_int_bounded(i32::from(max) - i32::from(min) + 1))
                                    as i16;
                            }
                            item
                        });
                        self.guide_slot(
                            ui,
                            ctx,
                            [
                                x + 81. + 20. * (i % 3) as f32,
                                y - 20. + 20. * (i / 3) as f32,
                            ],
                            shown,
                            hover,
                            None,
                        );
                    }
                    let input = e.inputs.first();
                    self.guide_slot(
                        ui,
                        ctx,
                        [x + 19., y],
                        input.and_then(|c| ingredient(c, None, ctx, &mut rng, frame)),
                        hover,
                        input,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guidebook_page_and_trommel_clocks() {
        {
            let mut cycles = Cycles::default();
            let mut spread = |tick| {
                cycles.begin_frame(tick);
                [1, 2].map(|id| cycles.page(Category::Crafting, id, "").frame)
            };
            assert_eq!(spread(0), [0, 0]);
            assert_eq!(spread(10), [0, 0]);
            assert_eq!(spread(11), [1, 0]);
            assert_eq!(spread(21), [1, 1]);
        }
        {
            let mut cycles = Cycles::default();
            let mut page = |tick| {
                cycles.begin_frame(tick);
                let page = cycles.page(Category::Trommel, 1, "");
                (page.frame, page.loot)
            };
            assert_eq!(page(0), (0, 0));
            assert_eq!(page(25), (1, 0));
            assert_eq!(page(26), (1, 1));
        }
    }
}
