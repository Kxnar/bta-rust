//! BTA stores bucket contents in the stack's Data compound. Inside the compact
//! ItemStack the high byte carries the state and the low byte the charge count.
use crate::ItemStack;
use crate::ids::{BUCKET_IRON, BUCKET_STEEL};
use bta_core::nbt::{Compound, NbtTag as Tag};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i16)]
pub(crate) enum BucketContent {
    Water = 1,
    Lava = 2,
    Milk = 3,
    Acid = 4,
    IceCream = 5,
}
impl BucketContent {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Water => "minecraft:water",
            Self::Lava => "minecraft:lava",
            Self::Milk => "minecraft:milk",
            Self::Acid => "minecraft:acid",
            Self::IceCream => "minecraft:icecream",
        }
    }
    /// `ItemBucket.getStateName(id).replace("_", "")`: the language-key and
    /// texture suffix of the state.
    pub(crate) fn name(self) -> &'static str {
        &self.key()["minecraft:".len()..]
    }
    pub(crate) const ALL: [Self; 5] = [
        Self::Water,
        Self::Lava,
        Self::Milk,
        Self::Acid,
        Self::IceCream,
    ];
    pub(crate) fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.key() == key)
    }
}
impl ItemStack {
    pub(crate) fn bucket_capacity(self) -> u8 {
        match self.id {
            BUCKET_IRON => 1,
            BUCKET_STEEL => 3,
            _ => 0,
        }
    }
    pub(crate) fn bucket_contents(self) -> Option<(BucketContent, u8)> {
        let capacity = self.bucket_capacity();
        let charges = (self.meta & 255) as u8;
        if charges == 0 || charges > capacity {
            return None;
        }
        let state = match self.meta >> 8 {
            1 => BucketContent::Water,
            2 => BucketContent::Lava,
            3 => BucketContent::Milk,
            4 => BucketContent::Acid,
            5 => BucketContent::IceCream,
            _ => return None,
        };
        Some((state, charges))
    }
    pub(crate) fn bucket_fill(&mut self, content: BucketContent, charges: u8) {
        self.meta = if charges == 0 {
            0
        } else {
            (content as i16) << 8 | i16::from(charges.min(self.bucket_capacity()))
        };
    }
}

/// `ItemModelBucketIron` / `ItemModelBucketSteel` texture folders.
fn bucket_icon_prefix(id: u16) -> Option<&'static str> {
    match id {
        16562 => Some("bucket_iron"),
        16563 => Some("bucket_steel"),
        _ => None,
    }
}

impl ItemStack {
    /// The runtime stack for a native item compound's `id`, `Count`, `Damage`
    /// and `Data` tag: bucket `State`/`Charges` and paintbrush `Color` live in
    /// the compact metadata so the stack keeps its identity through every copy.
    pub fn from_item_data(id: u16, count: u16, damage: i16, data: Option<&Tag>) -> Self {
        let mut stack = Self {
            id,
            count,
            meta: damage,
        };
        if id == crate::ids::PAINTBRUSH {
            let color = data
                .and_then(|v| v.get_int("Color"))
                .filter(|v| *v >= 0)
                .map(|v| v as u8);
            stack.set_brush_color(color);
        }
        if stack.bucket_capacity() > 0
            && let Some(data) = data
            && let Some(state) = data.get_string("State").and_then(BucketContent::from_key)
        {
            stack.bucket_fill(
                state,
                data.get_int("Charges").unwrap_or(0).clamp(0, 255) as u8,
            );
        }
        stack
    }

    /// A `CreativeMenuContents` entry as the stack the palette hands out,
    /// decoding its exported item `Data` compound.
    pub fn from_creative_entry(def: &bta_core::registry::CreativeItemDef) -> Self {
        let data = (!def.nbt.is_empty())
            .then(|| bta_core::nbt::read_named_root(def.nbt.as_slice()).ok())
            .flatten()
            .map(|(_, t)| t);
        Self::from_item_data(def.id, u16::from(def.count.max(1)), def.meta, data.as_ref())
    }

    /// `ItemStack.getData()` as far as the compact stack carries it: the bucket
    /// `State`/`Charges` and paintbrush `Color` (empty for untagged stacks).
    pub fn item_data(self) -> Compound {
        let mut data = Compound::new();
        if let Some((state, charges)) = self.bucket_contents() {
            data.insert("State".into(), Tag::String(state.key().into()));
            data.insert("Charges".into(), Tag::Int(i32::from(charges)));
        }
        if let Some(color) = self.brush_color() {
            data.insert("Color".into(), Tag::Int(color.into()));
        }
        data
    }

    /// `ItemStack.getMetadata()`: the native `Damage`, without the bucket state
    /// or paintbrush colour the compact metadata also carries.
    pub fn native_damage(self) -> i16 {
        if self.bucket_capacity() > 0 && self.bucket_contents().is_some() {
            0
        } else if self.id == crate::ids::PAINTBRUSH {
            self.meta & 127
        } else {
            self.meta
        }
    }

    /// `Item.getLanguageKey(stack)` suffix: `ItemBucket` appends `.<state>`
    /// to its key while it holds anything.
    pub fn language_key_suffix(self) -> Option<&'static str> {
        self.bucket_contents().map(|(state, _)| state.name())
    }

    /// `ItemModelBucket.getIcon`: `item/<bucket>/<state>_<charges>` for a filled
    /// bucket (the overworld texture state; the Nether `waterboiling` swap is
    /// world-dependent and not resolved here).
    pub fn icon_variant(self) -> Option<String> {
        let prefix = bucket_icon_prefix(self.id)?;
        let (state, charges) = self.bucket_contents()?;
        Some(format!("{prefix}/{}_{charges}", state.name()))
    }

    /// Build a filled variant of a bucket ingredient using its recipe state key.
    pub fn filled_bucket(mut self, state: &str, charges: u8) -> Option<Self> {
        if charges == 0 || charges > self.bucket_capacity() {
            return None;
        }
        self.bucket_fill(BucketContent::from_key(state)?, charges);
        Some(self)
    }

    /// A crafting ingredient consumes one charge and leaves the bucket in its slot.
    pub fn bucket_crafting_remainder(mut self) -> Option<Self> {
        let (state, charges) = self.bucket_contents()?;
        self.bucket_fill(state, charges - 1);
        self.count = 1;
        Some(self)
    }

    /// Every filled bucket stack with its [`Self::icon_variant`], for atlas setup.
    pub fn bucket_icon_variants() -> Vec<(Self, String)> {
        let mut out = Vec::new();
        for id in [16562, 16563] {
            let base = Self {
                id,
                count: 1,
                meta: 0,
            };
            for state in BucketContent::ALL {
                for charges in 1..=base.bucket_capacity() {
                    let mut s = base;
                    s.bucket_fill(state, charges);
                    if let Some(icon) = s.icon_variant() {
                        out.push((s, icon));
                    }
                }
            }
        }
        out
    }
}
