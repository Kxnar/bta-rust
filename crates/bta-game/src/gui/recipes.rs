//! Client recipe book over the prepared registry: the 690 BTA 8.0.1 recipes split into
//! the guidebook categories (Crafting 594 / Furnace 27 / Blast Furnace 60 / Trommel 9),
//! grid matching for the 2x2 and 3x3 crafting screens, furnace/blast furnace smelting
//! lookups and fuel values. Guidebook searches use the grouped catalog.
//!
//! Matching is pre-filtered by each recipe's possible ingredient ids so a grid change
//! costs a handful of exact checks instead of 594.

use bta_core::registry::{RecipeDef, RecipeIngredient, RegistryBundle};
use bta_world::{
    ItemStack,
    inventory::{block_item, craft_label, is_label_recipe, resolve},
};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Category {
    Crafting,
    Furnace,
    Blast,
    Trommel,
}

impl Category {
    pub(crate) fn of(recipe_type: &str) -> Option<Self> {
        Some(match recipe_type {
            "minecraft:smelting" => Self::Furnace,
            "minecraft:smelting/blast" => Self::Blast,
            "minecraft:trommeling" => Self::Trommel,
            t if t.starts_with("minecraft:crafting/") || t.starts_with("procedural:") => {
                Self::Crafting
            }
            _ => return None,
        })
    }
}

/// What a recipe needs in one input position: the accepted stacks (first is shown).
#[derive(Clone, Debug, Default)]
pub(crate) struct Choice {
    pub(crate) options: Vec<ItemStack>,
}

impl Choice {
    fn has_item(&self, id: u16) -> bool {
        self.options.iter().any(|o| o.id == id)
    }

    fn accepts(&self, s: ItemStack) -> Option<u16> {
        self.options
            .iter()
            .find(|o| o.id == s.id && (o.meta < 0 || o.meta == s.meta) && s.count >= o.count)
            .map(|o| o.count.max(1))
    }

    /// The option shown in guide slots, cycling through alternatives once a second.
    pub(crate) fn shown(&self, tick: u64) -> Option<ItemStack> {
        if self.options.is_empty() {
            return None;
        }
        let mut s = self.options[(tick / 20) as usize % self.options.len()];
        s.meta = s.meta.max(0);
        Some(s)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct WeightedOutput {
    pub(crate) stack: ItemStack,
    pub(crate) meta_range: Option<[i16; 2]>,
    pub(crate) min: u16,
    pub(crate) max: u16,
}

#[derive(Clone, Debug)]
pub(crate) struct Entry {
    pub(crate) recipe_type: String,
    pub(crate) category: Category,
    /// Shaped recipes: 3x3 layout (row-major) of the pattern; shapeless: inputs in order.
    pub(crate) grid: [Option<Choice>; 9],
    pub(crate) shaped: bool,
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) inputs: Vec<Choice>,
    pub(crate) output: Option<ItemStack>,
    pub(crate) weighted: Vec<WeightedOutput>,
    pub(crate) acid_conversion: bool,
    dye_encoding: DyeEncoding,
    consumes_container: bool,
    /// Every item id any input accepts (fast rejection).
    ids: HashSet<u16>,
}

#[derive(Clone, Copy, Debug)]
enum DyeEncoding {
    Block,
    UpperBlock,
    Item,
}

impl DyeEncoding {
    fn for_recipe(name: &str) -> Self {
        // The prepared 8.0.1 registry omits useUpperMeta and useItemMeta.
        match name {
            "minecraft:workbench/buttons_planks_dyeing"
            | "minecraft:workbench/chests_dyeing"
            | "minecraft:workbench/fence_gates_planks_dyeing"
            | "minecraft:workbench/pressureplates_planks_dyeing"
            | "minecraft:workbench/slabs_planks_dyeing"
            | "minecraft:workbench/stairs_planks_dyeing"
            | "minecraft:workbench/trapdoor_planks_dyeing" => Self::UpperBlock,
            "minecraft:workbench/doors_dyeing" | "minecraft:workbench/signs_dyeing" => Self::Item,
            _ => Self::Block,
        }
    }

    fn encode(self, dye_meta: i16) -> i16 {
        let dye = dye_meta & 15;
        match self {
            Self::Block => 15 - dye,
            Self::UpperBlock => (15 - dye) << 4,
            Self::Item => dye,
        }
    }
}

impl Entry {
    pub(crate) fn guide_dye_meta(&self, meta: i16) -> i16 {
        self.dye_encoding.encode(meta)
    }
    /// Number of non-empty grid cells a match needs.
    pub(crate) fn cells(&self) -> usize {
        if self.shaped {
            self.grid.iter().flatten().count()
        } else {
            self.inputs.len()
        }
    }

    fn matches_cell_count(&self, filled: usize) -> bool {
        match self.recipe_type.as_str() {
            "minecraft:crafting/dyeing"
            | "minecraft:crafting/undyeing"
            | "minecraft:crafting/repairable" => filled >= 2,
            kind if is_label_recipe(kind) => filled == 2,
            _ => self.cells() == filled,
        }
    }
}

pub(crate) struct RecipeBook {
    pub(crate) entries: Vec<Entry>,
    by_category: HashMap<Category, Vec<usize>>,
    max_damage: HashMap<u16, u16>,
}

fn choice(reg: &RegistryBundle, ing: &RecipeIngredient) -> Choice {
    let mut options = vec![];
    if let Some(s) = &ing.stack {
        options.extend(resolve(reg, s));
    } else if let Some(g) = &ing.group
        && let Some(list) = reg.item_groups.get(g.trim_start_matches('#'))
    {
        let stacks = list.iter().filter_map(|s| resolve(reg, s));
        match g.trim_start_matches('#').strip_suffix("_buckets") {
            Some(
                state @ ("minecraft:acid" | "minecraft:icecream" | "minecraft:lava"
                | "minecraft:milk" | "minecraft:water"),
            ) => {
                options.extend(
                    stacks.flat_map(|stack| {
                        (1..=3).filter_map(move |n| stack.filled_bucket(state, n))
                    }),
                );
            }
            _ => options.extend(stacks),
        }
    }
    Choice { options }
}

impl RecipeBook {
    pub(crate) fn build(reg: &RegistryBundle) -> Self {
        let dye = reg
            .items
            .iter()
            .find(|i| i.namespace_id == "minecraft:item/dye")
            .map(|i| i.id);
        let wet_sponge = reg
            .blocks
            .iter()
            .find(|b| b.namespace_id == "minecraft:block/sponge_wet")
            .map(|b| block_item(reg, b.id));
        let mut entries = vec![];
        for r in &reg.recipes {
            let Some(category) = Category::of(&r.recipe_type) else {
                continue;
            };
            entries.push(Self::entry(reg, r, category, dye, wet_sponge));
        }
        let mut by_category: HashMap<Category, Vec<usize>> = HashMap::new();
        for (i, e) in entries.iter().enumerate() {
            by_category.entry(e.category).or_default().push(i);
        }
        Self {
            entries,
            by_category,
            max_damage: reg
                .items
                .iter()
                .filter(|item| item.max_damage > 0)
                .map(|item| (item.id, item.max_damage))
                .collect(),
        }
    }

    fn entry(
        reg: &RegistryBundle,
        r: &RecipeDef,
        category: Category,
        dye: Option<u16>,
        wet_sponge: Option<u16>,
    ) -> Entry {
        let mut grid: [Option<Choice>; 9] = Default::default();
        let mut inputs = vec![];
        let shaped = !r.pattern.is_empty();
        let bucket_transform = bta_world::inventory::bucket_transform(r);
        let (mut width, mut height) = (0, 0);
        if shaped {
            height = r.pattern.len().min(3);
            for (y, row) in r.pattern.iter().take(3).enumerate() {
                width = width.max(row.chars().count().min(3));
                for (x, c) in row.chars().take(3).enumerate() {
                    if c == ' ' {
                        continue;
                    }
                    if let Some(ing) = r.symbols.get(&c.to_string()) {
                        let mut ch = choice(reg, ing);
                        if c == 'X'
                            && let Some((state, charges, _)) = &bucket_transform
                        {
                            ch.options = ch
                                .options
                                .into_iter()
                                .flat_map(|stack| {
                                    charges
                                        .clone()
                                        .filter_map(move |n| stack.filled_bucket(state, n))
                                })
                                .collect();
                        }
                        inputs.push(ch.clone());
                        grid[y * 3 + x] = Some(ch);
                    }
                }
            }
        } else {
            inputs = r.inputs.iter().map(|i| choice(reg, i)).collect();
            if r.recipe_type == "minecraft:crafting/dyeing"
                && let Some(d) = dye
            {
                inputs.push(Choice {
                    options: (0..16).map(|m| ItemStack::with_meta(d, 1, m)).collect(),
                });
            }
            if r.recipe_type == "minecraft:crafting/undyeing"
                && let Some(id) = wet_sponge
            {
                inputs.push(Choice {
                    options: vec![ItemStack::new(id, 1)],
                });
            }
            for (i, c) in inputs.iter().take(9).enumerate() {
                grid[i] = Some(c.clone());
            }
        }
        let ids = inputs
            .iter()
            .flat_map(|c| c.options.iter().map(|o| o.id))
            .collect();
        let mut output = r.output.as_ref().and_then(|s| resolve(reg, s));
        if let Some((_, _, charges)) = bucket_transform.as_ref() {
            output = output.and_then(|stack| stack.filled_bucket("minecraft:icecream", *charges));
        }
        if output.is_none() && r.recipe_type == "minecraft:crafting/repairable" {
            output = inputs.first().and_then(|c| c.options.first().copied());
        }
        Entry {
            recipe_type: r.recipe_type.clone(),
            category,
            grid,
            shaped,
            width,
            height,
            inputs,
            output,
            weighted: r
                .weighted_outputs
                .iter()
                .filter_map(|w| {
                    Some(WeightedOutput {
                        stack: resolve(reg, &w.stack)?,
                        meta_range: w.meta_range,
                        min: w.min_yield,
                        max: w.max_yield,
                    })
                })
                .collect(),
            dye_encoding: DyeEncoding::for_recipe(&r.name),
            consumes_container: bucket_transform.is_some(),
            acid_conversion: r.name.starts_with("minecraft:workbench/acid_conversion_"),
            ids,
        }
    }

    /// The process-wide book for this registry (rebuilt if a different registry shows up).
    pub(crate) fn shared(reg: &RegistryBundle) -> Arc<RecipeBook> {
        static BOOK: Mutex<Option<(usize, usize, Arc<RecipeBook>)>> = Mutex::new(None);
        let key = (reg.recipes.as_ptr() as usize, reg.recipes.len());
        let mut g = BOOK.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((p, n, b)) = &*g
            && (*p, *n) == key
        {
            return b.clone();
        }
        let b = Arc::new(Self::build(reg));
        *g = Some((key.0, key.1, b.clone()));
        b
    }

    pub(crate) fn category(&self, c: Category) -> &[usize] {
        self.by_category.get(&c).map_or(&[], Vec::as_slice)
    }

    /// The crafting recipe a 3x3 grid (row-major; a 2x2 grid uses cells 0,1,3,4)
    /// currently forms, with its output.
    pub(crate) fn match_grid(&self, grid: &[Option<ItemStack>; 9]) -> Option<(usize, ItemStack)> {
        let filled = grid.iter().flatten().count();
        if filled >= 2
            && let Some(out) = bta_world::sim::maps::duplicate_result(grid)
        {
            let index = self
                .category(Category::Crafting)
                .iter()
                .copied()
                .find(|&i| self.entries[i].recipe_type == "procedural:RecipeEntryMapDuplication")?;
            return Some((index, out));
        }
        if filled == 0 {
            return None;
        }
        for &i in self.category(Category::Crafting) {
            let e = &self.entries[i];
            if !e.matches_cell_count(filled)
                || (!is_label_recipe(&e.recipe_type)
                    && !grid.iter().flatten().all(|s| e.ids.contains(&s.id)))
            {
                continue;
            }
            if let Some(out) = self.try_entry(e, grid) {
                return Some((i, out.0));
            }
        }
        None
    }

    /// Consume one craft of `index` from `grid`, returning the result.
    pub(crate) fn craft(
        &self,
        index: usize,
        grid: &mut [Option<ItemStack>; 9],
    ) -> Option<ItemStack> {
        let e = self.entries.get(index)?;
        if e.recipe_type == "procedural:RecipeEntryMapDuplication" {
            return bta_world::sim::maps::duplicate(grid);
        }
        if !e.matches_cell_count(grid.iter().flatten().count()) {
            return None;
        }
        let (out, next) = self.try_entry(e, grid)?;
        *grid = next;
        Some(out)
    }

    fn try_entry(
        &self,
        e: &Entry,
        grid: &[Option<ItemStack>; 9],
    ) -> Option<(ItemStack, [Option<ItemStack>; 9])> {
        if is_label_recipe(&e.recipe_type) {
            let mut next = *grid;
            let out = craft_label(&e.recipe_type, &mut next)?;
            return Some((out, next));
        }
        let mut out = e.output?;
        if e.shaped {
            for dy in 0..=3 - e.height {
                for dx in 0..=3 - e.width {
                    for mirror in [false, true] {
                        if let Some(next) = shaped_at(e, grid, dx, dy, mirror) {
                            return Some((out, restore_containers(e, grid, next)));
                        }
                    }
                }
            }
            return None;
        }
        match e.recipe_type.as_str() {
            "minecraft:crafting/dyeing" | "minecraft:crafting/undyeing" => {
                let [material, catalyst] = e.inputs.as_slice() else {
                    return None;
                };
                let dyeing = e.recipe_type == "minecraft:crafting/dyeing";
                let (i, count) = batch(grid, catalyst, material)?;
                out.count = count;
                if dyeing {
                    out.meta = e.dye_encoding.encode(grid[i]?.meta);
                }
                let mut next = *grid;
                for (slot, stack) in next.iter_mut().enumerate() {
                    if dyeing || slot != i {
                        take(stack, 1);
                    }
                }
                return Some((out, next));
            }
            "minecraft:crafting/repairable" => {
                let [armor, repair_material] = e.inputs.as_slice() else {
                    return None;
                };
                let (i, count) = batch(grid, armor, repair_material)?;
                out = grid[i]?;
                let max_damage = i32::from(*self.max_damage.get(&out.id)?);
                if i32::from(out.meta) <= max_damage {
                    out.meta =
                        (i32::from(out.meta) - (max_damage / 8) * i32::from(count)).max(0) as i16;
                }
                return Some((out, consume_and_reset(grid)));
            }
            "minecraft:crafting/scrap" => {
                let stack = *grid.iter().flatten().next()?;
                if !e.inputs.first()?.has_item(stack.id) {
                    return None;
                }
                let max_damage = f32::from(*self.max_damage.get(&stack.id)?);
                // Stock chainmail recipes all have maxYield = 4.
                let yield_count = (max_damage - f32::from(stack.meta)) / max_damage * 3.0 + 1.0;
                if yield_count < 1.0 {
                    return None;
                }
                out.count = yield_count as u16;
                return Some((out, consume_and_reset(grid)));
            }
            "minecraft:crafting/uses_tool" => {
                let [material, tool] = e.inputs.as_slice() else {
                    return None;
                };
                let (i, 1) = batch(grid, tool, material)? else {
                    return None;
                };
                let stack = grid[i]?;
                let wear = stack.meta.checked_add(1);
                let mut next = consume_and_reset(grid);
                next[i] = wear
                    .filter(|&meta| {
                        i32::from(meta) <= i32::from(*self.max_damage.get(&stack.id).unwrap_or(&0))
                    })
                    .map(|meta| ItemStack { meta, ..stack });
                return Some((out, next));
            }
            _ => {}
        }
        let mut next = *grid;
        let mut used = [false; 9];
        assign(&e.inputs, 0, &mut next, &mut used).then(|| (out, restore_containers(e, grid, next)))
    }

    /// Smelting result of `input` in a furnace (`Furnace`) or blast furnace (`Blast`):
    /// (items consumed, output).
    pub(crate) fn smelt(&self, c: Category, input: ItemStack) -> Option<(u16, ItemStack)> {
        self.category(c).iter().find_map(|&i| {
            let e = &self.entries[i];
            let n = e
                .inputs
                .iter()
                .find_map(|ingredient| ingredient.accepts(input))?;
            Some((n, e.output?))
        })
    }

    /// Trommel loot table for `input`.
    #[cfg(test)]
    fn trommel(&self, input: ItemStack) -> Option<&Entry> {
        self.category(Category::Trommel).iter().find_map(|&i| {
            let e = &self.entries[i];
            e.inputs.first()?.accepts(input).map(|_| e)
        })
    }
}

fn take(slot: &mut Option<ItemStack>, n: u16) {
    if let Some(s) = slot {
        s.count = s.count.saturating_sub(n);
        if s.count == 0 {
            *slot = None;
        }
    }
}

/// One catalyst slot and one or more material slots, regardless of stack size.
fn batch(
    grid: &[Option<ItemStack>; 9],
    catalyst: &Choice,
    material: &Choice,
) -> Option<(usize, u16)> {
    let mut catalyst_slot = None;
    let mut material_count = 0;
    for (i, stack) in grid
        .iter()
        .enumerate()
        .filter_map(|(i, s)| s.map(|s| (i, s)))
    {
        if catalyst.has_item(stack.id) {
            if catalyst_slot.replace(i).is_some() {
                return None;
            }
        } else {
            material.accepts(stack)?;
            material_count += 1;
        }
    }
    Some((catalyst_slot?, material_count)).filter(|&(_, count)| count > 0)
}

fn consume_and_reset(grid: &[Option<ItemStack>; 9]) -> [Option<ItemStack>; 9] {
    grid.map(|slot| {
        let s = slot?;
        (s.count > 1).then(|| ItemStack::new(s.id, s.count - 1))
    })
}

fn restore_containers(
    e: &Entry,
    grid: &[Option<ItemStack>; 9],
    mut next: [Option<ItemStack>; 9],
) -> [Option<ItemStack>; 9] {
    if !e.consumes_container {
        for (before, after) in grid.iter().zip(&mut next) {
            if let Some(bucket) = before.and_then(ItemStack::bucket_crafting_remainder) {
                *after = Some(bucket);
            }
        }
    }
    next
}

fn shaped_at(
    e: &Entry,
    grid: &[Option<ItemStack>; 9],
    dx: usize,
    dy: usize,
    mirror: bool,
) -> Option<[Option<ItemStack>; 9]> {
    let mut next = *grid;
    let mut covered = [false; 9];
    for y in 0..e.height {
        for x in 0..e.width {
            let src = if mirror { e.width - 1 - x } else { x };
            let Some(c) = &e.grid[y * 3 + src] else {
                continue;
            };
            let ix = (y + dy) * 3 + x + dx;
            let n = grid[ix].and_then(|s| c.accepts(s))?;
            take(&mut next[ix], n);
            covered[ix] = true;
        }
    }
    // Anything outside the pattern must be empty.
    (0..9)
        .all(|i| covered[i] || grid[i].is_none())
        .then_some(next)
}

/// Backtracking assignment of shapeless inputs to distinct occupied cells.
fn assign(
    inputs: &[Choice],
    k: usize,
    grid: &mut [Option<ItemStack>; 9],
    used: &mut [bool; 9],
) -> bool {
    let Some(c) = inputs.get(k) else {
        return true;
    };
    for i in 0..9 {
        if used[i] {
            continue;
        }
        let Some(n) = grid[i].and_then(|s| c.accepts(s)) else {
            continue;
        };
        let before = grid[i];
        take(&mut grid[i], n);
        used[i] = true;
        if assign(inputs, k + 1, grid, used) {
            return true;
        }
        used[i] = false;
        grid[i] = before;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use bta_core::registry::{ItemDef, ItemStackSpec};
    use std::collections::BTreeMap;
    #[test]
    fn prepared_workbench_ingredients_and_container_returns() {
        use bta_world::{Sim, World, WorldType};
        let Some(dir) = bta_assets::paths::current_cache_dir(&bta_assets::paths::version_root())
        else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(dir.join("registry.json")) else {
            return;
        };
        let reg: Arc<RegistryBundle> = Arc::new(serde_json::from_str(&text).unwrap());
        let book = RecipeBook::build(&reg);
        let mut sim = Sim::with_registry(World::new(42, WorldType::Flat), reg.clone()).unwrap();
        let mut tested = 0;
        for &index in book.category(Category::Crafting) {
            let entry = &book.entries[index];
            if entry.recipe_type.starts_with("procedural:") {
                continue;
            }
            let name = &reg.recipes[index].name;
            let sample = entry.grid.each_ref().map(|cell| cell.as_ref()?.shown(0));
            for (slot, choice) in entry.grid.iter().enumerate() {
                let Some(choice) = choice else { continue };
                assert!(!choice.options.is_empty(), "{name}");
                for &option in &choice.options {
                    let mut grid = sample;
                    grid[slot] = Some(ItemStack {
                        meta: option.meta.max(0),
                        ..option
                    });
                    let before = grid;
                    let result = book
                        .craft(index, &mut grid)
                        .unwrap_or_else(|| panic!("{name} {before:?}"));
                    assert!(result.count > 0, "{name}");
                    if matches!(
                        entry.recipe_type.as_str(),
                        "minecraft:crafting/shaped" | "minecraft:crafting/shapeless"
                    ) {
                        assert_eq!(Some(result), entry.output, "{name}");
                        for (ingredient, remaining) in before.iter().zip(grid) {
                            let expected = if entry.consumes_container {
                                None
                            } else {
                                ingredient.and_then(ItemStack::bucket_crafting_remainder)
                            };
                            assert_eq!(remaining, expected, "{name}");
                        }
                    }
                    if option.bucket_crafting_remainder().is_some() {
                        let mut workbench = before;
                        assert_eq!(sim.craft_3x3(&mut workbench), Some(result), "{name}");
                        assert_eq!(workbench, grid, "{name}");
                        let mut empty = before;
                        empty[slot] = Some(ItemStack::new(option.id, 1));
                        assert_eq!(sim.craft_3x3(&mut empty), None, "{name}");
                    }
                    tested += 1;
                }
            }
        }
        assert!(tested > 1000);
    }

    #[test]
    fn workbench_clones_maps_with_shared_identity() {
        use bta_core::nbt::NbtTag as Tag;
        use bta_world::ItemData;
        let mut reg = RegistryBundle::default();

        reg.recipes.push(RecipeDef {
            name: "minecraft:workbench/map_duplication".into(),
            recipe_type: "procedural:RecipeEntryMapDuplication".into(),
            pattern: vec![],
            symbols: BTreeMap::new(),
            inputs: vec![],
            output: None,
            weighted_outputs: vec![],
        });
        let book = RecipeBook::build(&reg);
        let mut grid = [None; 9];
        let mut map = ItemStack::with_meta(16486, 2, 42);
        map.data = ItemData::intern(
            [
                ("initialized".into(), Tag::Byte(1)),
                ("scale".into(), Tag::Byte(2)),
            ]
            .into(),
        );
        grid[0] = Some(map);
        grid[4] = Some(map);
        grid[8] = Some(ItemStack::new(16486, 5));
        assert!(book.match_grid(&grid).is_none());
        grid[4] = Some(ItemStack::new(16486, 1));
        let (index, preview) = book.match_grid(&grid).unwrap();
        assert_eq!(preview, ItemStack { count: 3, ..map });
        assert_eq!(book.craft(index, &mut grid), Some(preview));
        assert_eq!(grid[0], Some(ItemStack { count: 1, ..map }));
        assert_eq!(grid[4], None);
        assert_eq!(grid[8], Some(ItemStack::new(16486, 4)));

        grid[0] = None;
        grid[1] = grid[8];
        assert!(book.match_grid(&grid).is_none());
    }

    fn item(id: u16, ns: &str) -> ItemDef {
        ItemDef {
            id,
            namespace_id: ns.into(),
            translation_key: ns.into(),
            max_stack_size: 64,
            max_damage: 0,
            has_subtypes: false,
            is_block_item: false,
            block_id: None,
            icon_texture: None,
        }
    }

    fn spec(id: &str, amount: u16) -> ItemStackSpec {
        ItemStackSpec {
            id: id.into(),
            amount,
            meta: 0,
        }
    }

    fn ing(id: &str) -> RecipeIngredient {
        RecipeIngredient {
            stack: Some(spec(id, 1)),
            group: None,
        }
    }

    fn registry() -> RegistryBundle {
        let mut reg = RegistryBundle {
            items: vec![
                item(1, "minecraft:item/plank"),
                item(2, "minecraft:item/stick"),
                item(3, "minecraft:item/ore"),
                item(4, "minecraft:item/ingot"),
                item(5, "minecraft:item/coal"),
            ],
            ..Default::default()
        };
        let mut symbols = BTreeMap::new();
        symbols.insert("#".to_string(), ing("minecraft:item/plank"));
        reg.recipes.push(RecipeDef {
            name: "sticks".into(),
            recipe_type: "minecraft:crafting/shaped".into(),
            pattern: vec!["#".into(), "#".into()],
            symbols,
            inputs: vec![],
            output: Some(spec("minecraft:item/stick", 4)),
            weighted_outputs: vec![],
        });
        reg.recipes.push(RecipeDef {
            name: "smelt".into(),
            recipe_type: "minecraft:smelting".into(),
            pattern: vec![],
            symbols: BTreeMap::new(),
            inputs: vec![ing("minecraft:item/ore")],
            output: Some(spec("minecraft:item/ingot", 1)),
            weighted_outputs: vec![],
        });
        reg.recipes.push(RecipeDef {
            name: "mix".into(),
            recipe_type: "minecraft:crafting/shapeless".into(),
            pattern: vec![],
            symbols: BTreeMap::new(),
            inputs: vec![ing("minecraft:item/coal"), ing("minecraft:item/stick")],
            output: Some(spec("minecraft:item/ore", 1)),
            weighted_outputs: vec![],
        });
        reg
    }

    #[test]
    fn recipe_matching_and_registry_categories() {
        {
            let reg = registry();
            let book = RecipeBook::build(&reg);
            assert_eq!(book.category(Category::Crafting).len(), 2);
            assert_eq!(book.category(Category::Furnace).len(), 1);
            let mut grid = [None; 9];
            grid[2] = Some(ItemStack::new(1, 3));
            grid[5] = Some(ItemStack::new(1, 1));
            let (i, out) = book.match_grid(&grid).expect("sticks");
            assert_eq!((out.id, out.count), (2, 4));
            assert_eq!(book.craft(i, &mut grid), Some(ItemStack::new(2, 4)));
            assert_eq!(grid[2], Some(ItemStack::new(1, 2)));
            assert_eq!(grid[5], None);
            // A stray item breaks the shape.
            let mut grid = [None; 9];
            grid[0] = Some(ItemStack::new(1, 1));
            grid[3] = Some(ItemStack::new(1, 1));
            grid[8] = Some(ItemStack::new(5, 1));
            assert!(book.match_grid(&grid).is_none());
            // Shapeless in any order.
            let mut grid = [None; 9];
            grid[7] = Some(ItemStack::new(2, 1));
            grid[1] = Some(ItemStack::new(5, 1));
            assert_eq!(book.match_grid(&grid).map(|m| m.1.id), Some(3));
            assert_eq!(
                book.smelt(Category::Furnace, ItemStack::new(3, 1))
                    .map(|s| s.1.id),
                Some(4)
            );
            assert_eq!(
                book.entries
                    .iter()
                    .filter(|e| e.output.is_some_and(|s| s.id == 4))
                    .count(),
                1
            );
            assert_eq!(
                book.entries.iter().filter(|e| e.ids.contains(&1)).count(),
                1
            );
            assert_eq!(
                bta_world::inventory::Furnace::fuel_ticks(&reg, ItemStack::new(5, 1)),
                1600
            );
        }
        {
            let Some(dir) =
                bta_assets::paths::current_cache_dir(&bta_assets::paths::version_root())
            else {
                return;
            };
            let Ok(text) = std::fs::read_to_string(dir.join("registry.json")) else {
                return;
            };
            let reg: RegistryBundle = serde_json::from_str(&text).unwrap();
            let book = RecipeBook::build(&reg);
            let counts: Vec<usize> = [
                Category::Crafting,
                Category::Furnace,
                Category::Blast,
                Category::Trommel,
            ]
            .iter()
            .map(|&c| book.category(c).len())
            .collect();
            assert_eq!(counts, [594, 27, 60, 9]);
            assert_eq!(book.entries.len(), 690);
            // One oak log anywhere in a 2x2 grid makes planks.
            let log = reg
                .blocks
                .iter()
                .find(|b| b.namespace_id == "minecraft:block/log_oak")
                .map(|b| block_item(&reg, b.id))
                .unwrap();
            let mut grid = [None; 9];
            grid[4] = Some(ItemStack::new(log, 1));
            let (_, out) = book.match_grid(&grid).expect("planks");
            assert_eq!(out.count, 4);
            assert!(
                book.trommel(
                    book.entries[book.category(Category::Trommel)[0]].inputs[0].options[0]
                )
                .is_some()
            );
        }
    }
}
