//! Machine inventories use the native slot ordering used by BTA tile NBT.
use crate::inventory::{ItemStack, consume, ignite_fuel, maximum, put, required, resolve};
use bta_core::{
    registry::{RecipeDef, RegistryBundle, WeightedOutputSpec},
    rng::JavaRandom,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlastFurnace {
    /// Left ingredient, right ingredient, fuel, result.
    pub slots: [Option<ItemStack>; 4],
    pub burn_ticks: i16,
    pub max_burn_ticks: i16,
    pub cook_ticks: i16,
}

impl BlastFurnace {
    pub fn fuel_ticks(id: u16) -> u16 {
        match id {
            436 => 12800,        // block of nethercoal
            439 | 16488 => 1600, // block of olivine, nethercoal
            16513 => 200,        // olivine
            _ => 0,
        }
    }
    fn recipe(&self, reg: &RegistryBundle) -> Option<ItemStack> {
        let [a, b, _, stored] = self.slots;
        let r = reg.blast_furnace_recipes.iter().find(|r| {
            [[a, b], [b, a]].into_iter().any(|pair| {
                pair.iter().flatten().count() == r.inputs.len()
                    && r.inputs
                        .iter()
                        .zip(pair)
                        .all(|(ing, s)| s.and_then(|s| required(reg, ing, s)).is_some())
            })
        })?;
        let out = resolve(reg, r.output.as_ref()?)?;
        let limit = maximum(reg, out.id);
        (out.count <= limit
            && stored.is_none_or(|s| {
                s.id == out.id && s.meta == out.meta && s.count <= limit - out.count
            }))
        .then_some(out)
    }
    pub fn tick(&mut self, reg: &RegistryBundle) {
        self.burn_ticks -= i16::from(self.burn_ticks > 0);
        let Some(mut item) = self.recipe(reg) else {
            self.cook_ticks = 0;
            return;
        };
        if self.burn_ticks == 0
            && let Some(fuel) = self.slots[2]
        {
            self.burn_ticks = Self::fuel_ticks(fuel.id) as i16;
            self.max_burn_ticks = self.burn_ticks;
            if self.burn_ticks > 0 {
                consume(&mut self.slots[2], 1);
            }
        }
        if self.burn_ticks <= 0 {
            self.cook_ticks = 0;
            return;
        }
        self.cook_ticks = self.cook_ticks.wrapping_add(1);
        if self.cook_ticks == 100 {
            self.cook_ticks = 0;
            consume(&mut self.slots[0], 1);
            consume(&mut self.slots[1], 1);
            let limit = maximum(reg, item.id);
            put(&mut self.slots[3], &mut item, limit);
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Trommel {
    /// Four sieve inputs followed by the fuel slot.
    pub slots: [Option<ItemStack>; 5],
    pub burn_ticks: i16,
    pub max_burn_ticks: i16,
    pub cook_ticks: i16,
    pub next_input: u8,
}
impl Trommel {
    fn recipe(&self, reg: &RegistryBundle) -> Option<usize> {
        let s = self.slots[usize::from(self.next_input)]?;
        reg.trommel_recipes
            .iter()
            .position(|r| r.inputs.first().and_then(|i| required(reg, i, s)).is_some())
    }
    pub fn tick(&mut self, reg: &RegistryBundle, rng: &mut JavaRandom) -> Option<ItemStack> {
        let recipe = &reg.trommel_recipes[self.advance(reg)?];
        let index = select_loot(recipe, rng)?;
        roll_loot(reg, &recipe.weighted_outputs[index], rng)
    }

    pub(crate) fn advance(&mut self, reg: &RegistryBundle) -> Option<usize> {
        self.burn_ticks -= i16::from(self.burn_ticks > 0);
        self.next_input %= 4;
        if self.recipe(reg).is_none() {
            self.next_input = (self.next_input + 1) % 4;
        }
        let Some(r) = self.recipe(reg) else {
            self.cook_ticks = 0;
            return None;
        };
        if self.burn_ticks == 0 {
            self.burn_ticks = ignite_fuel(reg, &mut self.slots[4]) as i16;
            self.max_burn_ticks = self.burn_ticks;
        }
        if self.burn_ticks <= 0 {
            self.cook_ticks = 0;
            return None;
        }
        self.cook_ticks = self.cook_ticks.saturating_add(1);
        if self.cook_ticks < 50 {
            return None;
        }
        self.cook_ticks = 0;
        consume(&mut self.slots[usize::from(self.next_input)], 1);
        self.next_input = (self.next_input + 1) % 4;
        Some(r)
    }
}

fn select_loot(r: &RecipeDef, rng: &mut JavaRandom) -> Option<usize> {
    let total: f64 = r.weighted_outputs.iter().map(|e| e.weight).sum();
    let threshold = rng.next_double() * total;
    let mut cumulative = 0.;
    r.weighted_outputs.iter().position(|e| {
        cumulative += e.weight;
        cumulative >= threshold
    })
}

fn roll_loot(
    reg: &RegistryBundle,
    loot: &WeightedOutputSpec,
    rng: &mut JavaRandom,
) -> Option<ItemStack> {
    let mut out = resolve(reg, &loot.stack)?;
    out.count = loot.min_yield;
    if loot.max_yield > loot.min_yield {
        out.count += rng.next_int_bounded(i32::from(loot.max_yield - loot.min_yield) + 1) as u16;
    }
    if let Some([min, max]) = loot.meta_range.filter(|[min, max]| max >= min) {
        out.meta =
            (i32::from(min) + rng.next_int_bounded(i32::from(max) - i32::from(min) + 1)) as i16;
    }
    (out.count > 0).then_some(out)
}

/// A WeightedRandomBag shares one selector across machines and each entry
/// owns a separate generator for yield and metadata.
pub(crate) struct MachineRandom {
    seeds: JavaRandom,
    streams: std::collections::BTreeMap<(usize, Option<usize>), JavaRandom>,
    tiles: std::collections::BTreeMap<Option<(i32, crate::BlockPos)>, JavaRandom>,
}

impl MachineRandom {
    pub(crate) fn new(seed: i64) -> Self {
        Self {
            seeds: JavaRandom::new(seed),
            streams: Default::default(),
            tiles: Default::default(),
        }
    }
    pub(crate) fn roll(&mut self, reg: &RegistryBundle, index: usize) -> Option<ItemStack> {
        let recipe = &reg.trommel_recipes[index];
        let selector = self
            .streams
            .entry((index, None))
            .or_insert_with(|| JavaRandom::new(self.seeds.next_long()));
        let entry = select_loot(recipe, selector)?;
        let yield_rng = self
            .streams
            .entry((index, Some(entry)))
            .or_insert_with(|| JavaRandom::new(self.seeds.next_long()));
        roll_loot(reg, &recipe.weighted_outputs[entry], yield_rng)
    }
    pub(crate) fn remove_tile(&mut self, key: (i32, crate::BlockPos)) {
        self.tiles.remove(&Some(key));
    }
    pub(crate) fn tile(&mut self, key: Option<(i32, crate::BlockPos)>) -> &mut JavaRandom {
        self.tiles
            .entry(key)
            .or_insert_with(|| JavaRandom::new(self.seeds.next_long()))
    }
}
