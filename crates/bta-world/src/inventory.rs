use crate::ids::{BONESHALE, COBWEB};
use bta_core::registry::{ItemStackSpec, RecipeDef, RecipeIngredient, RegistryBundle};
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ItemStack {
    pub id: u16,
    pub count: u16,
    pub meta: i16,
    /// The stack's opaque `Data` compound (SAVE-01). Bucket contents and the
    /// paintbrush colour are decoded into `meta` and are not part of it.
    #[serde(skip)]
    pub data: crate::ItemData,
}
impl ItemStack {
    /// Keep the Java dye tag alongside durability in the compact runtime stack.
    pub fn set_brush_color(&mut self, item_color: Option<u8>) {
        if self.id == crate::ids::PAINTBRUSH {
            self.meta = (self.meta & 127) | item_color.map_or(0, |v| (i16::from(v & 15) + 1) << 7);
        }
    }
    /// `ItemPaintBrush.onInventoryInteract` (ITEM-07) with a dye on the cursor:
    /// a different colour is replaced by eight fresh uses, the same colour adds
    /// eight (up to the brush's 64), and one dye is used up either way.
    /// Returns whether a dye was applied.
    pub fn apply_dye_to_brush(&mut self, dye: &mut ItemStack) -> bool {
        const MAX_DAMAGE: i16 = 64;
        const USES_PER_DYE: i16 = 8;
        if self.id != crate::ids::PAINTBRUSH || dye.id != crate::ids::DYE || dye.count == 0 {
            return false;
        }
        let color = (dye.meta & 15) as u8;
        let remaining = MAX_DAMAGE - (self.meta & 127);
        let damage = if self.brush_color() != Some(color) {
            self.set_brush_color(Some(color));
            MAX_DAMAGE - USES_PER_DYE
        } else if remaining < MAX_DAMAGE {
            MAX_DAMAGE - (remaining + USES_PER_DYE).min(MAX_DAMAGE)
        } else {
            return false;
        };
        self.meta = (self.meta & !127) | damage;
        dye.count -= 1;
        true
    }
    pub fn brush_color(self) -> Option<u8> {
        let encoded = self.meta >> 7;
        (self.id == crate::ids::PAINTBRUSH && (1..=16).contains(&encoded))
            .then(|| (encoded - 1) as u8)
    }
    /// ItemFlag checks for painted pixels and inserted dyes separately.
    pub fn flag_contents(self) -> (bool, bool) {
        use bta_core::nbt::NbtTag as Tag;
        if self.id != 16526 {
            return (false, false);
        }
        let data = self.data.get();
        let Some(Tag::Compound(flag)) = data.get("FlagData") else {
            return (false, false);
        };
        let drawn = matches!(flag.get("Colors"), Some(Tag::ByteArray(bytes)) if bytes.iter().any(|&v| v != 0));
        let dyes = matches!(flag.get("Items"), Some(Tag::List {items,..}) if !items.is_empty());
        (drawn, dyes)
    }

    /// Native item stack limit, including ItemBucket's single filled bucket limit.
    pub fn max_stack_size(self, reg: &RegistryBundle) -> u16 {
        if self.bucket_contents().is_some() {
            1
        } else {
            maximum(reg, self.id)
        }
    }

    pub fn new(id: u16, count: u16) -> Self {
        Self::with_meta(id, count, 0)
    }

    /// A stack with the item's default (empty) `Data` compound.
    pub const fn with_meta(id: u16, count: u16, meta: i16) -> Self {
        Self {
            id,
            count,
            meta,
            data: crate::ItemData::NONE,
        }
    }

    /// `ItemStack.canStackWith` for a non-null stack: same item, metadata and
    /// `Data` compound.
    pub fn can_stack_with(self, other: Self) -> bool {
        self.id == other.id && self.meta == other.meta && self.data == other.data
    }
}
pub fn block_item(reg: &RegistryBundle, block: u16) -> u16 {
    if block == crate::ids::OVERLAY_PEBBLES {
        return crate::ids::AMMO_PEBBLE;
    }
    reg.items
        .iter()
        .find(|i| i.block_id == Some(block))
        .map_or(block, |i| i.id)
}
pub(crate) fn placed_block(reg: &RegistryBundle, id: u16) -> Option<u16> {
    if let Some(bottom) = match id {
        crate::ids::SUGARCANE_ITEM => Some(crate::ids::SUGARCANE),
        crate::ids::BASKET_ITEM => Some(crate::ids::BASKET),
        crate::ids::DUST_REDSTONE => Some(crate::ids::REDSTONE_WIRE),
        16451 => Some(710),
        16543..=16548 => Some(1010 + (id - 16543) * 2),
        16571..=16574 => Some(1075 + (id - 16571) * 2),
        16483 => Some(610),
        16531 => Some(611),
        16484 => Some(crate::ids::REPEATER_IDLE),
        16524 => Some(512),
        crate::ids::DOOR_OAK => Some(590),
        16458 => Some(592),
        16532 => Some(594),
        16533 => Some(596),
        16537 => Some(598),
        _ => None,
    } {
        return Some(bottom);
    }
    if id == crate::ids::FOOD_CAKE {
        return Some(crate::ids::CAKE);
    }
    if id == crate::ids::FOOD_PUMPKIN_PIE {
        return Some(crate::ids::PUMPKIN_PIE);
    }
    reg.items
        .iter()
        .find(|i| i.id == id)
        .map_or_else(|| Some(id), |i| i.block_id)
}
/// Resolve a recipe stack by item name, then by the block's item form.
pub fn resolve(reg: &RegistryBundle, s: &ItemStackSpec) -> Option<ItemStack> {
    let id = reg
        .items
        .iter()
        .find(|i| i.namespace_id == s.id)
        .map(|i| i.id)
        .or_else(|| {
            reg.blocks
                .iter()
                .find(|b| b.namespace_id == s.id)
                .map(|b| block_item(reg, b.id))
        })?;
    Some(ItemStack::with_meta(id, s.amount, s.meta))
}
pub(crate) fn required(
    reg: &RegistryBundle,
    ingredient: &RecipeIngredient,
    item: ItemStack,
) -> Option<u16> {
    let amount = |s: &ItemStackSpec, item: ItemStack| {
        let stack = resolve(reg, s)?;
        (stack.id == item.id
            && (stack.meta < 0 || stack.meta == item.meta)
            && stack.count > 0
            && item.count >= stack.count)
            .then_some(stack.count)
    };
    if let Some(s) = &ingredient.stack {
        return amount(s, item);
    }
    let group = ingredient.group.as_ref()?.trim_start_matches('#');
    let mut item = item;
    if let Some(state) = group.strip_suffix("_buckets") {
        let (content, _) = item.bucket_contents()?;
        if content.key() != state {
            return None;
        }
        item.meta = 0;
    }
    reg.item_groups
        .get(group)?
        .iter()
        .find_map(|s| amount(s, item))
}
pub(crate) fn maximum(reg: &RegistryBundle, id: u16) -> u16 {
    reg.items
        .iter()
        .find(|i| i.id == id)
        .map_or_else(|| default_maximum(id), |i| i.max_stack_size.max(1))
}
pub(crate) fn default_maximum(id: u16) -> u16 {
    match id {
        crate::ids::FOOD_CAKE
        | crate::ids::FOOD_PUMPKIN_PIE
        | crate::ids::FISHING_ROD
        | crate::ids::SPAWNER_WAND
        | 16456 | 16470 | 16471 // Minecarts
        | 16483 // Bed
        | 16518 | 16526 // Label and flag
        | 18384..=18395 // Records
        | 16457 // Saddle
        | 16461 // Boat
        | crate::ids::PAINTBRUSH
        | crate::ids::TOOL_BOW
        | crate::ids::ICE_SKATES
        | 16387
        | 16529
        | 16556..=16561
        | crate::ids::QUIVER
        | crate::ids::QUIVER_GOLD
        | crate::ids::HANDCANNON_LOADED
        | crate::ids::HANDCANNON_UNLOADED => 1,
        _ if mining_tool(id).is_some() || armor_properties(id).is_some() => 1,
        16472 | 16505 => 16, // Chicken eggs and explosive charges
        _ => food_properties(id).map_or(64, |v| v.2),
    }
}
pub(crate) fn put(slot: &mut Option<ItemStack>, item: &mut ItemStack, limit: u16) {
    if item.count == 0 {
        return;
    }
    let old = slot.get_or_insert(ItemStack { count: 0, ..*item });
    if old.can_stack_with(*item) {
        let n = limit.saturating_sub(old.count).min(item.count);
        old.count += n;
        item.count -= n;
    }
}
pub(crate) fn consume(slot: &mut Option<ItemStack>, n: u16) {
    if let Some(s) = slot {
        // Java lets the raw count go negative and then clears the slot.
        s.count = s.count.saturating_sub(n);
        if s.count == 0 {
            *slot = None;
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inventory {
    pub slots: [Option<ItemStack>; 36],
    pub selected: u8,
    pub hotbar_offset: u8,
}
impl Default for Inventory {
    fn default() -> Self {
        Self {
            slots: [None; 36],
            selected: 0,
            hotbar_offset: 0,
        }
    }
}
impl Inventory {
    pub fn hotbar(&self) -> &[Option<ItemStack>] {
        let start = self.hotbar_offset as usize / 9 % 4 * 9;
        &self.slots[start..start + 9]
    }
    pub fn active_slot_index(&self) -> usize {
        (usize::from(self.hotbar_offset) + usize::from(self.selected)) % 36
    }
    pub fn cycle_hotbar_row(&mut self, reverse: bool) {
        self.hotbar_offset = (self.hotbar_offset % 36 + if reverse { 27 } else { 9 }) % 36;
    }
    pub fn select(&mut self, index: u8) {
        if index < 9 {
            self.selected = index
        }
    }
    pub fn held(&self) -> Option<ItemStack> {
        self.slots.get(self.active_slot_index()).copied().flatten()
    }
    pub fn take_one(&mut self) -> Option<ItemStack> {
        let mut item = self.held()?;
        let i = self.active_slot_index();
        consume(&mut self.slots[i], 1);
        item.count = 1;
        Some(item)
    }
    /// Returns the uninserted remainder, allowing partial pickup without losing items.
    pub fn insert(&mut self, mut item: ItemStack, reg: &RegistryBundle) -> u16 {
        let limit = item.max_stack_size(reg);
        for slot in self.slots.iter_mut().filter(|s| s.is_some()) {
            put(slot, &mut item, limit);
        }
        for slot in self.slots.iter_mut().filter(|s| s.is_none()) {
            put(slot, &mut item, limit);
        }
        item.count
    }
    pub(crate) fn craft(&mut self, name: &str, reg: &RegistryBundle) -> bool {
        let Some(r) = reg.recipes.iter().find(|r| r.name == name) else {
            return false;
        };
        let Some(output) = craft_output(reg, r) else {
            return false;
        };
        let Some(mut inputs) = ingredients(r) else {
            return false;
        };
        // Try scarce ingredients first, so a failed recipe does not enumerate all
        // permutations of interchangeable stacks before noticing a missing input.
        inputs.sort_by_cached_key(|ing| {
            self.slots
                .iter()
                .flatten()
                .filter(|s| craft_amount(reg, r, ing, **s).is_some())
                .count()
        });
        let mut next = self.clone();
        if !allocate(reg, r, &inputs, &mut next.slots, false, 0) || next.insert(output, reg) > 0 {
            return false;
        }
        *self = next;
        true
    }
}
/// The exporter flattens the original bucket State, Charges and consumeContainers tags.
pub fn bucket_transform(r: &RecipeDef) -> Option<(&'static str, std::ops::RangeInclusive<u8>, u8)> {
    match r.name.as_str() {
        "minecraft:workbench/icecream_bucket_iron_from_milk"
        | "minecraft:workbench/icecream_bucket_steel_from_milk" => {
            Some(("minecraft:milk", 1..=3, 1))
        }
        "minecraft:workbench/icecream_bucket_steel_upgrade_1_to_2" => {
            Some(("minecraft:icecream", 1..=1, 2))
        }
        "minecraft:workbench/icecream_bucket_steel_upgrade_2_to_3" => {
            Some(("minecraft:icecream", 2..=2, 3))
        }
        _ => None,
    }
}

fn craft_output(reg: &RegistryBundle, r: &RecipeDef) -> Option<ItemStack> {
    let output = resolve(reg, r.output.as_ref()?)?;
    match bucket_transform(r) {
        Some((_, _, charges)) => output.filled_bucket("minecraft:icecream", charges),
        None => Some(output),
    }
}

fn craft_amount(
    reg: &RegistryBundle,
    r: &RecipeDef,
    ing: &RecipeIngredient,
    mut item: ItemStack,
) -> Option<u16> {
    if item.bucket_capacity() != 0
        && let Some((state, range, _)) = bucket_transform(r)
    {
        let (content, charges) = item.bucket_contents()?;
        if state != content.key() || !range.contains(&charges) {
            return None;
        }
        item.meta = 0;
    }
    required(reg, ing, item)
}

fn use_ingredient(r: &RecipeDef, slot: &mut Option<ItemStack>, amount: u16) {
    if let Some(rest) = slot.and_then(ItemStack::bucket_crafting_remainder)
        && bucket_transform(r).is_none()
    {
        *slot = Some(rest);
    } else {
        consume(slot, amount);
    }
}

fn ingredients(r: &RecipeDef) -> Option<Vec<&RecipeIngredient>> {
    let kind = r.recipe_type.rsplit('/').next()?;
    let inputs = match kind {
        "shaped" => r
            .pattern
            .iter()
            .flat_map(|row| row.chars())
            .filter(|&s| s != ' ')
            .map(|s| r.symbols.get(&s.to_string()))
            .collect::<Option<Vec<_>>>()?,
        "shapeless" => r.inputs.iter().collect(),
        _ => return None,
    };
    (!inputs.is_empty() && inputs.len() <= 9).then_some(inputs)
}
/// Backtrack on group ingredients so an exact ingredient can claim its only matching slot.
fn allocate(
    reg: &RegistryBundle,
    r: &RecipeDef,
    inputs: &[&RecipeIngredient],
    slots: &mut [Option<ItemStack>],
    distinct: bool,
    used: u64,
) -> bool {
    let Some((first, rest)) = inputs.split_first() else {
        return true;
    };
    for i in 0..slots.len() {
        if used & (1 << i) != 0 && (distinct || slots[i].is_some_and(|s| s.bucket_capacity() != 0))
        {
            continue;
        }
        let Some(item) = slots[i] else { continue };
        let Some(n) = craft_amount(reg, r, first, item) else {
            continue;
        };
        use_ingredient(r, &mut slots[i], n);
        if allocate(reg, r, rest, slots, distinct, used | 1 << i) {
            return true;
        }
        slots[i] = Some(item);
    }
    false
}

pub fn is_label_recipe(kind: &str) -> bool {
    matches!(
        kind,
        "procedural:RecipeEntryLabel" | "procedural:RecipeEntryLabelDye"
    )
}

/// RecipeEntryLabel and RecipeEntryLabelDye have no static inputs or output.
/// A colored label names the dye itself instead of being recolored.
pub fn craft_label(kind: &str, grid: &mut [Option<ItemStack>; 9]) -> Option<ItemStack> {
    use bta_core::nbt::NbtTag as Tag;
    const LABEL: u16 = 16518;
    let mut slots = grid
        .iter()
        .enumerate()
        .filter_map(|(i, s)| s.map(|s| (i, s)));
    let (first, second) = (slots.next()?, slots.next()?);
    let ((i, label), (j, target)) = match (first.1.id, second.1.id) {
        (LABEL, LABEL) => return None,
        (LABEL, _) => (first, second),
        (_, LABEL) => (second, first),
        _ => return None,
    };
    if slots.next().is_some() || label.count == 0 || target.count == 0 {
        return None;
    }
    let tags = label.data.get();
    let Tag::String(name) = tags.get("name")? else {
        return None;
    };
    if tags.get("overrideName") != Some(&Tag::Byte(1)) || name.is_empty() {
        return None;
    }
    let color =
        |data: &bta_core::nbt::Compound| match (data.get("overrideColor"), data.get("color")) {
            (Some(Tag::Byte(1)), Some(Tag::Byte(c))) => Some(*c),
            _ => None,
        };
    let dyeing = target.id == crate::ids::DYE && color(&tags).is_none();
    let mut out = match (kind, dyeing) {
        ("procedural:RecipeEntryLabelDye", true) => label,
        ("procedural:RecipeEntryLabel", false) => target,
        _ => return None,
    };
    let mut data = (*out.data.get()).clone();
    if dyeing {
        data.insert("overrideColor".into(), Tag::Byte(1));
        data.insert("color".into(), Tag::Byte(15 - (target.meta & 15) as i8));
        consume(&mut grid[i], 1);
    } else {
        if data.get("overrideName") == Some(&Tag::Byte(1))
            && data.get("name") == tags.get("name")
            && color(&data) == color(&tags)
        {
            return None;
        }
        data.insert("overrideName".into(), Tag::Byte(1));
        data.insert("name".into(), Tag::String(name.clone()));
        if let Some(c) = color(&tags) {
            data.insert("overrideColor".into(), Tag::Byte(1));
            data.insert("color".into(), Tag::Byte(c));
        }
    }
    consume(&mut grid[j], 1);
    out.count = 1;
    out.data = crate::ItemData::intern(data);
    Some(out)
}

pub(crate) fn craft_grid(
    reg: &RegistryBundle,
    r: &RecipeDef,
    grid: &mut [Option<ItemStack>; 9],
) -> Option<ItemStack> {
    if is_label_recipe(&r.recipe_type) {
        return craft_label(&r.recipe_type, grid);
    }
    let output = craft_output(reg, r)?;
    let inputs = ingredients(r)?;
    if grid.iter().flatten().count() != inputs.len() {
        return None;
    }
    if r.recipe_type.ends_with("shapeless") {
        let mut next = *grid;
        if !allocate(reg, r, &inputs, &mut next, true, 0) {
            return None;
        }
        *grid = next;
        return Some(output);
    }
    let rows: Vec<Vec<char>> = r.pattern.iter().map(|s| s.chars().collect()).collect();
    let width = rows.iter().map(Vec::len).max()?;
    if width > 3 || rows.len() > 3 {
        return None;
    }
    for dy in 0..=3 - rows.len() {
        for dx in 0..=3 - width {
            for mirror in [false, true] {
                let mut next = *grid;
                let mut matched = true;
                for (y, row) in rows.iter().enumerate() {
                    for (x, &symbol) in row.iter().enumerate() {
                        if symbol == ' ' {
                            continue;
                        }
                        let ix = dx + if mirror { width - 1 - x } else { x } + 3 * (y + dy);
                        let ing = r.symbols.get(&symbol.to_string())?;
                        if let Some(n) = next[ix].and_then(|i| craft_amount(reg, r, ing, i)) {
                            use_ingredient(r, &mut next[ix], n);
                        } else {
                            matched = false;
                            break;
                        }
                    }
                }
                if matched {
                    *grid = next;
                    return Some(output);
                }
            }
        }
    }
    None
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Furnace {
    pub input: Option<ItemStack>,
    pub fuel: Option<ItemStack>,
    pub output: Option<ItemStack>,
    /// Signed like Java's saved shorts: a negative burn time never refuels.
    pub burn_ticks: i16,
    pub cook_ticks: i16,
    pub max_burn_ticks: i16,
}
impl Furnace {
    pub fn tick(&mut self, reg: &RegistryBundle) {
        self.burn_ticks -= i16::from(self.burn_ticks > 0);
        let recipe = self.input.and_then(|item| {
            reg.recipes
                .iter()
                .filter(|r| {
                    r.recipe_type == "minecraft:smelting"
                        || r.recipe_type == "minecraft:furnace"
                        || r.recipe_type == "furnace"
                })
                .find_map(|r| {
                    let n = required(reg, r.inputs.first()?, item)?;
                    let out = resolve(reg, r.output.as_ref()?)?;
                    let limit = maximum(reg, out.id);
                    (out.count <= limit
                        && self.output.is_none_or(|s| {
                            s.id == out.id && s.meta == out.meta && s.count <= limit - out.count
                        }))
                    .then_some((n, out))
                })
        });
        let Some((n, out)) = recipe else {
            self.cook_ticks = 0;
            return;
        };
        if self.burn_ticks == 0 && self.fuel.is_some() {
            self.burn_ticks = ignite_fuel(reg, &mut self.fuel) as i16;
            self.max_burn_ticks = self.burn_ticks;
        }
        if self.burn_ticks <= 0 {
            self.cook_ticks = 0;
            return;
        }
        self.cook_ticks = self.cook_ticks.wrapping_add(1);
        if self.cook_ticks == 200 {
            consume(&mut self.input, n);
            finish_smelt(&mut self.output, out);
            self.cook_ticks = 0;
        }
    }
}

/// Both furnaces check isItemEqual (id and metadata) before cooking. Java
/// increments the existing stack in place, preserving its custom Data.
pub(crate) fn finish_smelt(slot: &mut Option<ItemStack>, result: ItemStack) {
    if let Some(stored) = slot {
        stored.count += result.count;
    } else {
        *slot = Some(result);
    }
}

pub(crate) fn ignite_fuel(reg: &RegistryBundle, slot: &mut Option<ItemStack>) -> u16 {
    let Some(stack) = slot else { return 0 };
    let ticks = Furnace::fuel_ticks(reg, *stack);
    if let Some((crate::bucket::BucketContent::Lava, n)) = stack.bucket_contents() {
        stack.bucket_fill(crate::bucket::BucketContent::Lava, n - 1);
    } else if ticks > 0 {
        consume(slot, 1);
    }
    ticks
}

impl Furnace {
    /// Burn time of a stack, including the native charge on a filled bucket.
    pub fn fuel_ticks(reg: &RegistryBundle, stack: ItemStack) -> u16 {
        if matches!(
            stack.bucket_contents(),
            Some((crate::bucket::BucketContent::Lava, _))
        ) {
            12800
        } else {
            fuel_ticks(reg, stack.id)
        }
    }
}
pub(crate) fn fuel_ticks(reg: &RegistryBundle, id: u16) -> u16 {
    if let Some(props) = reg.item_props(id) {
        return props.fuel_ticks.clamp(0, i32::from(u16::MAX)) as u16;
    }
    // Registries from before the property exporter used item names for fuel.
    match reg
        .items
        .iter()
        .find(|i| i.id == id)
        .map(|i| i.namespace_id.as_str())
    {
        Some("minecraft:item/coal" | "minecraft:item/charcoal") => 1600,
        Some(key) if key.contains("planks") || key.contains("/log_") => 300,
        _ => 0,
    }
}

/// Core workbench and furnace recipes for use before the prepared registry is available.
pub(crate) fn fallback_registry() -> RegistryBundle {
    use crate::ids::*;
    use bta_core::registry::ItemDef;
    let mut r = RegistryBundle::default();
    for (id, key, block) in [
        (LOG_OAK, "block/log_oak", true),
        (PLANKS_OAK, "block/planks_oak", true),
        (WORKBENCH, "block/workbench", true),
        (COBBLE_STONE, "block/cobble_stone", true),
        (STONE, "block/stone", true),
        (16391, "item/coal", false),
    ] {
        r.items.push(ItemDef {
            id,
            namespace_id: format!("minecraft:{key}"),
            translation_key: String::new(),
            max_stack_size: 64,
            max_damage: 0,
            has_subtypes: false,
            is_block_item: block,
            block_id: block.then_some(id),
            icon_texture: None,
        });
    }
    for (id, ticks) in [
        (COAL, 1600),
        (PLANKS_OAK, 300),
        (LOG_OAK, 300),
        (WORKBENCH, 300),
    ] {
        let props = r.item_properties.entry(id).or_default();
        props.fuel_ticks = ticks;
        props.attack_damage = 1;
    }
    for (id, damage) in [
        (TOOL_BOW, 384),
        (HANDCANNON_LOADED, 100),
        (HANDCANNON_UNLOADED, 100),
        (16387, 192),  // Iron fire striker
        (16529, 4608), // Steel fire striker
    ] {
        let props = r.item_properties.entry(id).or_default();
        props.max_damage = damage;
        props.attack_damage = 1;
    }
    r.item_properties.entry(TOOL_BOW).or_default().fuel_ticks = 300;
    // ItemTool and ItemToolSword use different damage formulas. Diamond
    // overrides its material damage to four while retaining mining level three.
    for id in TOOL_SHOVEL_IRON..=16528 {
        let Some(tool) = mining_tool(id) else {
            continue;
        };
        let props = r.item_properties.entry(id).or_default();
        props.max_damage = i32::from(tool.durability);
        props.mining_speed = tool.efficiency;
        let bonus = if matches!(id, 16404..=TOOL_AXE_DIAMOND | 16421) {
            4
        } else {
            tool.level
        };
        props.attack_damage = match tool.kind {
            ToolKind::Sword => 4 + 2 * bonus,
            ToolKind::Axe | ToolKind::Hoe => 3 + bonus,
            ToolKind::Pickaxe => 2 + bonus,
            ToolKind::Shovel => 1 + bonus,
            ToolKind::Shears => 1,
        };
        if tool.level == 0 {
            props.fuel_ticks = 500;
        }
    }
    let stack = |key: &str, amount| ItemStackSpec {
        id: format!("minecraft:block/{key}"),
        amount,
        meta: 0,
    };
    let ingredient = |s| RecipeIngredient {
        stack: Some(s),
        group: None,
    };
    r.item_groups
        .insert("minecraft:planks".into(), vec![stack("planks_oak", 1)]);
    for (name, kind, input, output, count) in [
        (
            "workbench/oak_log_to_wooden_planks",
            "crafting/shapeless",
            "log_oak",
            "planks_oak",
            4,
        ),
        (
            "furnace/cobble_stone_to_stone",
            "smelting",
            "cobble_stone",
            "stone",
            1,
        ),
        (
            "workbench/workbench",
            "crafting/shaped",
            "planks_oak",
            "workbench",
            1,
        ),
    ] {
        let mut recipe = RecipeDef {
            name: format!("minecraft:{name}"),
            recipe_type: format!("minecraft:{kind}"),
            inputs: vec![],
            symbols: Default::default(),
            pattern: vec![],
            weighted_outputs: vec![],
            output: Some(stack(output, count)),
        };
        if kind == "crafting/shaped" {
            recipe.pattern = vec!["##".into(), "##".into()];
            recipe.symbols.insert(
                "#".into(),
                RecipeIngredient {
                    stack: None,
                    group: Some("minecraft:planks".into()),
                },
            );
        } else {
            recipe.inputs.push(ingredient(stack(input, 1)));
        }
        r.recipes.push(recipe);
    }
    r
}
pub(crate) fn transfer(
    source: &mut Option<ItemStack>,
    dest: &mut Option<ItemStack>,
    reg: &RegistryBundle,
) -> bool {
    let Some(mut item) = *source else {
        return false;
    };
    let before = item.count;
    let limit = item.max_stack_size(reg);
    put(dest, &mut item, limit);
    if item.count == before {
        return false;
    }
    *source = (item.count > 0).then_some(item);
    true
}

/// Whole, hand-eaten foods: hit points, ticks per hit point, maximum stack.
pub fn food_properties(id: u16) -> Option<(i32, u8, u16)> {
    use crate::ids::*;
    Some(match id {
        FOOD_APPLE => (4, 8, 8),
        FOOD_BREAD | FOOD_FISH_COOKED => (5, 12, 8),
        FOOD_PORKCHOP_RAW | FOOD_VENISON_RAW => (3, 16, 4),
        FOOD_PORKCHOP_COOKED => (8, 16, 4),
        FOOD_FISH_RAW => (2, 12, 8),
        FOOD_COOKIE => (1, 0, 16),
        FOOD_STEW_MUSHROOM => (10, 16, 1),
        FOOD_APPLE_GOLD => (42, 0, 1),
        FOOD_CHERRY => (2, 2, 2),
        FOOD_VENISON_COOKED => (12, 8, 4),
        _ => return None,
    })
}
pub(crate) fn food_healing(id: u16) -> i32 {
    food_properties(id).map_or(0, |v| v.0)
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolKind {
    Pickaxe,
    Shovel,
    Axe,
    Hoe,
    Sword,
    Shears,
}
#[derive(Clone, Copy)]
struct Tool {
    kind: ToolKind,
    level: i32,
    efficiency: f32,
    silk: bool,
    durability: i16,
}
fn mining_tool(id: u16) -> Option<Tool> {
    use crate::ids::*;
    // The three primary tools are registered consecutively for each material.
    let (first, level, efficiency, durability) = match id {
        16396..=TOOL_AXE_WOOD | 16418 => (TOOL_SHOVEL_WOOD, 0, 2., 64),
        16400..=TOOL_AXE_STONE | 16419 => (TOOL_SHOVEL_STONE, 1, 4., 128),
        16395 | TOOL_SHOVEL_IRON..=TOOL_AXE_IRON | 16420 | 16487 => (TOOL_SHOVEL_IRON, 2, 6., 384),
        16411..=TOOL_AXE_GOLD | 16422 => (TOOL_SHOVEL_GOLD, 2, 7., 384),
        16404..=TOOL_AXE_DIAMOND | 16421 => (TOOL_SHOVEL_DIAMOND, 3, 14., 1536),
        16493..=TOOL_AXE_STEEL | 16497 | 16528 => (TOOL_SHOVEL_STEEL, 3, 7., 4608),
        _ => return None,
    };
    let kind = match id {
        16395 | 16396 | 16400 | 16404 | 16411 | 16493 => ToolKind::Sword,
        16418..=16422 | 16497 => ToolKind::Hoe,
        16487 | 16528 => ToolKind::Shears,
        _ => [ToolKind::Shovel, ToolKind::Pickaxe, ToolKind::Axe][(id - first) as usize],
    };
    Some(Tool {
        kind,
        level,
        efficiency,
        silk: first == TOOL_SHOVEL_GOLD,
        durability,
    })
}

pub(crate) fn prevents_attack_interaction(id: u16) -> bool {
    mining_tool(id).is_some_and(|tool| {
        matches!(
            tool.kind,
            ToolKind::Pickaxe | ToolKind::Shovel | ToolKind::Axe | ToolKind::Hoe
        )
    })
}

pub(crate) fn tool_has_silk_touch(id: u16) -> bool {
    mining_tool(id).is_some_and(|tool| tool.silk)
}

pub(crate) fn attack_tool_wear(id: u16) -> Option<(i16, i32)> {
    let tool = mining_tool(id)?;
    let wear = match tool.kind {
        ToolKind::Sword => 1,
        ToolKind::Pickaxe | ToolKind::Shovel | ToolKind::Axe | ToolKind::Hoe => 2,
        ToolKind::Shears => return None,
    };
    Some((wear, i32::from(tool.durability)))
}

/// Player.getAcidMeltDamage and ItemStack.damageItem. Return a broken item ID.
pub(crate) fn corrode(slot: &mut Option<ItemStack>, tier: u8, durability: i32) -> Option<u16> {
    let stack = slot.as_mut()?;
    if durability <= 0 {
        return None;
    }
    let base = (f64::from(durability).sqrt() / 10.).ceil() as f32;
    let progress = f32::from(tier - 1) / 9.;
    let curve = (f64::from(progress) * f64::from(progress)) as f32;
    let wear = (base * (1. + curve * 5.)).ceil() as i32;
    let damage = i32::from(stack.meta) + wear;
    if damage <= durability {
        stack.meta = damage as i16;
        return None;
    }
    let id = stack.id;
    stack.meta = 0;
    consume(slot, 1);
    Some(id)
}

pub(crate) fn corrode_tool(
    slot: &mut Option<ItemStack>,
    tier: u8,
    reg: &RegistryBundle,
) -> Option<u16> {
    let id = slot.as_ref()?.id;
    let tool = mining_tool(id)?;
    let durability = reg
        .item_props(id)
        .map_or(i32::from(tool.durability), |p| p.max_damage);
    corrode(slot, tier, durability)
}

fn can_shear(reg: &RegistryBundle, block: u16) -> bool {
    reg.block_props(block).map_or(
        matches!(block, 110 | 230..=231 | 290..=300 | 320..=324 | 330..=335 | COBWEB | 721 | 750 | 825 | 891 | 910 | 1030..=1031),
        |p| p.tags.iter().any(|tag| matches!(tag.as_str(), "SHEARS_DO_SILK_TOUCH" | "MINEABLE_BY_SHEARS")),
    )
}
impl Inventory {
    pub(crate) fn hoe_seed_drop(&self, block: u16, rng: &mut bta_core::rng::JavaRandom) -> bool {
        matches!(block, crate::ids::TALLGRASS | crate::ids::TALLGRASS_FERN)
            && self
                .held()
                .and_then(|s| mining_tool(s.id))
                .is_some_and(|t| t.kind == ToolKind::Hoe)
            && rng.next_int_bounded(4) == 0
    }

    pub(crate) fn wear_tool(
        &mut self,
        hardness: f32,
        block: u16,
        hoe_seed: bool,
        reg: &RegistryBundle,
    ) -> ToolWear {
        let mut result = ToolWear::default();
        let i = self.active_slot_index();
        let Some(Some(s)) = self.slots.get_mut(i) else {
            return result;
        };
        let Some(tool) = mining_tool(s.id) else {
            return result;
        };
        result.used = Some(s.id);
        let ordinary_wear = hardness > 0. || tool.silk;
        let wear = match tool.kind {
            ToolKind::Sword => 2 * i16::from(ordinary_wear),
            ToolKind::Shears => i16::from(can_shear(reg, block)),
            ToolKind::Hoe => i16::from(ordinary_wear) + i16::from(hoe_seed),
            _ => i16::from(ordinary_wear),
        };
        if wear == 0 {
            return result;
        }
        s.meta = s.meta.saturating_add(wear);
        if i32::from(s.meta)
            > reg
                .item_props(s.id)
                .map_or(i32::from(tool.durability), |p| p.max_damage)
        {
            s.meta = 0;
            result.broken = Some(s.id);
            self.take_one();
        }
        result
    }
}
/// What `Inventory::wear_tool` did to the held tool (STAT-21).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ToolWear {
    /// `Item.onBlockDestroyed` returned true for this tool.
    pub used: Option<u16>,
    /// The tool wore out and was removed.
    pub broken: Option<u16>,
}
fn fallback_harvestable(block: u16, tool: Option<Tool>) -> bool {
    use crate::block_props::effective_tool;
    if matches!(block, 190..=192 | 500..=501 | 825 | 870..=873 | 920..=923) {
        return true;
    }
    if matches!(block, 720 | 723 | 740..=741) {
        return tool.is_some_and(|t| t.kind == ToolKind::Shovel);
    }
    if effective_tool(block) != Some(ToolKind::Pickaxe) {
        return true;
    }
    let level = match block {
        crate::ids::OBSIDIAN => 3,
        // ItemToolPickaxe.miningLevels omits permafrost ore variants in 8.0.1.
        360..=363 | 380..=383 | 431 | 433 => 1,
        370..=373 | 390..=393 | 400..=403 | 410..=413 | 420..=422 | 432 | 434..=435 | 437 => 2,
        _ => 0,
    };
    tool.is_some_and(|t| t.kind == ToolKind::Pickaxe && t.level >= level)
}
/// The survival mining result at full footing. The caller applies water and air
/// penalties to tool speed only when the block is harvestable.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MiningProperties {
    pub harvestable: bool,
    pub speed: f32,
    pub silk_touch: bool,
}
impl MiningProperties {
    pub fn for_block(reg: &RegistryBundle, block: u16, held: Option<ItemStack>) -> Self {
        let tool = held.and_then(|s| mining_tool(s.id));
        let props = reg.block_props(block);
        let effective = tool.is_some_and(|t| {
            props.map_or_else(
                || match t.kind {
                    ToolKind::Hoe => matches!(block, 290..=300 | 721 | 750),
                    ToolKind::Sword => matches!(block, 290..=300 | COBWEB | 721),
                    ToolKind::Shears => {
                        matches!(block, 110 | 230..=231 | 290..=300 | COBWEB | 721 | 750 | 891 | 910)
                    }
                    _ => Some(t.kind) == crate::block_props::effective_tool(block),
                },
                |p| {
                    p.tags.iter().any(|tag| {
                        tag == match t.kind {
                            ToolKind::Pickaxe => "MINEABLE_BY_PICKAXE",
                            ToolKind::Axe => "MINEABLE_BY_AXE",
                            ToolKind::Shovel => "MINEABLE_BY_SHOVEL",
                            ToolKind::Hoe => "MINEABLE_BY_HOE",
                            ToolKind::Sword => "MINEABLE_BY_SWORD",
                            ToolKind::Shears => "MINEABLE_BY_SHEARS",
                        }
                    })
                },
            )
        });
        let material = reg
            .blocks
            .iter()
            .find(|b| b.id == block)
            .map(|b| b.material.as_str());
        let harvestable = match (material, props) {
            (Some(mat), Some(p)) => {
                !matches!(
                    mat,
                    "stone"
                        | "basalt"
                        | "limestone"
                        | "granite"
                        | "permafrost"
                        | "marble"
                        | "slate"
                        | "netherrack"
                        | "gloomstone"
                        | "metal"
                        | "diamond"
                        | "iron"
                        | "gold"
                        | "lapis"
                        | "olivine"
                        | "quartz"
                        | "steel"
                        | "top_snow"
                        | "snow"
                        | "top_ash"
                        | "ash"
                        | "web"
                        | "moss"
                ) || tool.is_some_and(|t| {
                    if t.kind == ToolKind::Pickaxe && p.mining_level.is_some() {
                        Some(t.level) >= p.mining_level
                    } else {
                        effective
                    }
                })
            }
            _ if block == COBWEB => effective,
            _ => fallback_harvestable(block, tool),
        };
        let speed = match tool {
            Some(t) if t.kind == ToolKind::Sword => {
                if block == COBWEB {
                    15.
                } else {
                    1.5
                }
            }
            Some(t) if t.kind == ToolKind::Shears => match block {
                290..=300 | COBWEB => 15.,
                _ if effective => 10.,
                _ => 1.,
            },
            Some(t) if effective => held
                .and_then(|s| reg.item_props(s.id))
                .map_or(t.efficiency, |p| p.mining_speed),
            _ => 1.,
        };
        Self {
            harvestable,
            speed,
            silk_touch: tool.is_some_and(|t| {
                t.silk && harvestable || t.kind == ToolKind::Shears && can_shear(reg, block)
            }),
        }
    }
    pub(crate) fn block_progress(
        self,
        block: u16,
        data: u8,
        face: bta_core::pos::Direction,
        hardness: f32,
        penalty: f32,
    ) -> f32 {
        if block != BONESHALE {
            return self.progress(hardness, penalty);
        }
        // Java maps invalid rotation values 6 and 7 to the bottom side.
        let rotation = data & 7;
        let direction = if rotation < 6 { rotation } else { 0 };
        let hardness = if direction == face as u8 {
            hardness
        } else {
            hardness * 66.6
        };
        if self.harvestable {
            self.speed / penalty / hardness / 30.
        } else {
            1. / hardness / 30.
        }
    }
    pub fn progress(self, hardness: f32, penalty: f32) -> f32 {
        if hardness < 0. {
            0.
        } else if hardness == 0. {
            1.
        } else if self.harvestable {
            self.speed / penalty / hardness / 30.
        } else {
            1. / hardness / 100.
        }
    }
}
pub(crate) fn harvest_drop(
    reg: &RegistryBundle,
    block: u16,
    data: u8,
    held: Option<ItemStack>,
    rng: &mut bta_core::rng::JavaRandom,
) -> Option<ItemStack> {
    use crate::ids::*;
    let props = MiningProperties::for_block(reg, block, held);
    // BlockLogicGrowthRubyglass.onHarvest overrides the generic plant material.
    if block == 825
        && !props.silk_touch
        && !held
            .and_then(|s| mining_tool(s.id))
            .is_some_and(|tool| matches!(tool.kind, ToolKind::Pickaxe | ToolKind::Shears))
    {
        return None;
    }
    if !props.harvestable
        && !props.silk_touch
        && !matches!(block, 631..=632 | BLOCK_SNOW | 820 | 850..=853)
    {
        return None;
    }
    block_drop(reg, block, data, props.silk_touch, rng)
}

pub(crate) fn world_break_drops(
    reg: &RegistryBundle,
    block: u16,
    data: u8,
    rng: &mut bta_core::rng::JavaRandom,
) -> [Option<ItemStack>; 2] {
    use crate::ids::*;
    if matches!(block, 1060 | 1061) {
        return boulder_drops(block, rng);
    }
    let drop = match block {
        AIR | LAYER_SNOW | 830..=831 => None,
        472 => Some(ItemStack::with_meta(
            block_item(reg, block),
            1,
            i16::from(data & 0xf0),
        )),
        870..=873 => Some(ItemStack::new(16520 + block - 870, 1)),
        874 => Some(ItemStack::new(16519, 1)),
        920..=923 => Some(ItemStack::new(16539 + block - 920, 1)),
        _ => block_drop(reg, block, data, false, rng),
    };
    [
        drop,
        (block == 690 && data == 7).then(|| ItemStack::new(16424, 1)),
    ]
}

pub(crate) fn mined_drops(
    reg: &RegistryBundle,
    block: u16,
    data: u8,
    held: Option<ItemStack>,
    rng: &mut bta_core::rng::JavaRandom,
) -> [Option<ItemStack>; 2] {
    if matches!(block, 1060 | 1061) {
        let props = MiningProperties::for_block(reg, block, held);
        if props.silk_touch {
            return [Some(ItemStack::new(block, 1)), None];
        }
        if props.harvestable {
            return boulder_drops(block, rng);
        }
        return [None, None];
    }
    [harvest_drop(reg, block, data, held, rng), None]
}

fn boulder_drops(block: u16, rng: &mut bta_core::rng::JavaRandom) -> [Option<ItemStack>; 2] {
    let pebbles = 1 + rng.next_int_bounded(2) as u16;
    let bonus = if block == 1060 { 16488 } else { 16567 };
    [
        Some(ItemStack::new(crate::ids::AMMO_PEBBLE, pebbles)),
        (rng.next_int_bounded(4) == 0).then_some(ItemStack::new(bonus, 1)),
    ]
}

pub(crate) fn block_drop(
    reg: &RegistryBundle,
    block: u16,
    data: u8,
    silk_touch: bool,
    rng: &mut bta_core::rng::JavaRandom,
) -> Option<ItemStack> {
    use crate::ids::*;
    let mut count = 1;
    let mut meta = 0;
    let id = match block {
        FIRE | FIRE_COLD | FIRE_SULFURIC => return None,
        SUGARCANE => SUGARCANE_ITEM,
        DEADBUSH if !silk_touch => {
            count = rng.next_int_bounded(3) as u16;
            if count == 0 {
                return None;
            }
            16408 // stick
        }
        TALLGRASS | TALLGRASS_FERN | SPINIFEX | ALGAE => {
            if !silk_touch {
                return None;
            }
            block
        }
        81 => {
            meta = i16::from(data & 15);
            block
        }
        91 | 472 | 493 | 573 | 683 => {
            meta = i16::from(data & 0xf0);
            block
        }
        51 | 110 | MUD | MUD_BAKED => {
            meta = i16::from(data);
            block
        }
        522 | 525 => *[520, 521, 524].get(usize::from((data >> 3) & 3))?,
        111 => 16534,
        REDSTONE_WIRE => DUST_REDSTONE,
        REDSTONE_TORCH_IDLE => REDSTONE_TORCH_ACTIVE,
        501 => 500,
        512 => 16524,
        REPEATER_ACTIVE | REPEATER_IDLE => 16484,
        594..=595 => {
            meta = 15 - i16::from(data >> 4);
            16532
        }
        590..=593 | 596..=599 => {
            [DOOR_OAK, 16458, 16532, 16533, 16537][usize::from((block - 590) / 2)]
        }
        610 => 16483,
        611 => 16531,
        631..=632 => 631,
        MOB_SPAWNER | 641 => {
            if !silk_touch {
                return None;
            }
            641
        }
        FURNACE_STONE_ACTIVE => FURNACE_STONE_IDLE,
        FURNACE_BLAST_ACTIVE => FURNACE_BLAST_IDLE,
        TROMMEL_ACTIVE => TROMMEL_IDLE,
        680..=681 => CHEST_PLANKS_OAK,
        690 => {
            count = if data == 7 {
                1 + rng.next_int_bounded(3) as u16
            } else {
                1
            };
            SEEDS_WHEAT
        }
        691 => 16530,
        710..=711 => 16451,
        712 => 16526,
        713..=714 => {
            meta = 15 - i16::from(data >> 4);
            16549
        }
        330..=335 => {
            if silk_touch {
                meta = i16::from(data & 0x60);
            } else {
                count = u16::from((data & 0x60) >> 5) + 1;
            }
            block
        }
        LAYER_SNOW => {
            count = u16::from(data & 7) + 1;
            if silk_touch { block } else { AMMO_SNOWBALL }
        }
        721 if silk_touch => {
            count = u16::from(data & 127) + 1;
            block
        }
        721 => return None,
        825 if data & 0x18 == 8 => {
            count = 2;
            block
        }
        722 => {
            count = u16::from(data) + 1;
            block
        }
        723 if silk_touch => {
            count = u16::from(data) + 1;
            block
        }
        723 => return None,
        870..=873 if silk_touch => 16520 + (block - 870),
        920..=923 if silk_touch => 16539 + (block - 920),
        870..=873 | 920..=923 => return None,
        CAKE if data == 0 => FOOD_CAKE,
        PUMPKIN_PIE if data == 0 => FOOD_PUMPKIN_PIE,
        CAKE | PUMPKIN_PIE => return None,
        850..=853 => {
            meta = i16::from(data);
            850
        }
        1041 => 1040,
        1030 if !silk_touch => {
            return (rng.next_int_bounded(4) == 0).then_some(ItemStack::new(16480, 1));
        }
        ICE | 1031 if !silk_touch => return None,
        1010..=1021 => 16543 + (block - 1010) / 2,
        1075..=1082 => 16571 + (block - 1075) / 2,
        OVERLAY_PEBBLES => {
            count = u16::from(data) + 1;
            AMMO_PEBBLE
        }
        BASKET => BASKET_ITEM,
        _ if crate::block_props::is_slab(block) => {
            count = if data & 3 == 1 { 2 } else { 1 };
            meta = i16::from(data & 0xf0);
            block
        }
        _ if crate::block_props::is_stairs(block) => {
            meta = i16::from(data & 0xf0);
            block
        }
        390..=394 | 400..=404 if silk_touch => crate::redstone::unlit_ore_id(block),
        _ if silk_touch => block,
        700 if data & 15 != 0 => MUD,
        700 => DIRT,
        STONE => COBBLE_STONE,
        BASALT => 12,
        LIMESTONE => 13,
        GRANITE => 14,
        PERMAFROST => 15,
        803 => 800,
        1032 => 1033,
        GRASS | 201 | 210 => DIRT,
        GRASS_SCORCHED => DIRT_SCORCHED,
        GRAVEL if rng.next_int_bounded(10) == 0 => 16446,
        COBWEB => 16415,
        420..=422 => 16488,
        826 => 16555,
        BLOCK_CLAY | 820 | 1098 => {
            count = 4;
            match block {
                BLOCK_CLAY => 16465,
                820 => 16476,
                _ => 16567,
            }
        }
        BLOCK_SNOW => {
            count = 4;
            AMMO_SNOWBALL
        }
        350..=354 => COAL,
        360..=364 => ORE_RAW_IRON,
        370..=374 => ORE_RAW_GOLD,
        380..=384 => {
            count = 4 + rng.next_int_bounded(5) as u16;
            meta = 4;
            DYE
        }
        390..=394 | 400..=404 => {
            count = 4 + rng.next_int_bounded(2) as u16;
            DUST_REDSTONE
        }
        410..=414 => DIAMOND,
        297 if data >> 4 > 0 => {
            count = 1 + rng.next_int_bounded(2) as u16;
            16515
        }
        297 => return None,
        298 if data >> 4 > 1 => {
            meta = 3;
            count = u16::from((data >> 4).div_ceil(2));
            DYE
        }
        290..=300 if rng.next_int_bounded(20) == 0 => {
            [310, 311, 312, 313, 314, 315, 316, 314, 317, 318, 319][usize::from(block - 290)]
        }
        GLASS | 191 | 290..=300 => return None,
        _ => block,
    };
    Some(ItemStack::with_meta(
        if id < 16384 { block_item(reg, id) } else { id },
        count,
        meta,
    ))
}

pub(crate) fn pick_block_stack(registry: &RegistryBundle, id: u16, meta: u8) -> Option<ItemStack> {
    use crate::ids::*;
    let item = match id {
        AIR | FLUID_WATER_FLOWING | FLUID_WATER_STILL | FLUID_LAVA_FLOWING | FLUID_LAVA_STILL
        | FLUID_ACID_FLOWING | FLUID_ACID_STILL | FIRE | FIRE_COLD | FIRE_SULFURIC
        | PORTAL_NETHER | 831 | MOB_SPAWNER | 523 => return None,
        330..=335 => ItemStack::new(id, 1),
        874 => ItemStack::new(16519, 1),
        CAKE => ItemStack::new(FOOD_CAKE, 1),
        PUMPKIN_PIE => ItemStack::new(FOOD_PUMPKIN_PIE, 1),
        _ => block_drop(
            registry,
            id,
            meta,
            true,
            &mut bta_core::rng::JavaRandom::new(0),
        )?,
    };
    Some(ItemStack { count: 1, ..item })
}

pub(crate) fn ticks_per_heal(id: u16) -> u8 {
    food_properties(id).map_or(0, |v| v.1)
}

pub struct ArmorPiece {
    pub(crate) slot: usize,
    pub weight: f32,
    pub durability: i16,
    /// Damage fractions prevented by a full suit, for combat, falls, fire and blasts.
    pub resist: [f32; 4],
}
pub fn armor_properties(id: u16) -> Option<ArmorPiece> {
    let (first, base, resist) = match id {
        16426..=16429 => (16426, 180., [0.20, 1.20, 0.20, 0.20]),
        16430..=16433 => (16430, 240., [1.20, 0.35, 0.35, 0.35]),
        16434..=16437 => (16434, 200., [0.45; 4]),
        16438..=16441 => (16438, 800., [0.66, 0.66, 1.24, 0.66]),
        16442..=16445 => (16442, 120., [0.70; 4]),
        16489..=16492 => (16489, 1200., [0.55, 0.55, 0.55, 1.5]),
        _ => return None,
    };
    let slot = usize::from(id - first);
    Some(ArmorPiece {
        slot,
        resist,
        weight: [3., 8., 6., 3.][slot] / 20.,
        durability: (base * [0.91f32, 1., 0.97, 0.94][slot]) as i16,
    })
}
