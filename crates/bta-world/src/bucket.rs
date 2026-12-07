//! BTA stores bucket contents in the stack's Data compound. Inside the compact
//! ItemStack the high byte carries the state and the low byte the charge count.
use crate::ItemStack;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i16)]
pub(crate) enum BucketContent {
    Water = 1,
    Lava = 2,
    Milk = 3,
    Acid = 4,
}
impl BucketContent {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Water => "minecraft:water",
            Self::Lava => "minecraft:lava",
            Self::Milk => "minecraft:milk",
            Self::Acid => "minecraft:acid",
        }
    }
    pub(crate) fn from_key(key: &str) -> Option<Self> {
        [Self::Water, Self::Lava, Self::Milk, Self::Acid]
            .into_iter()
            .find(|v| v.key() == key)
    }
}
impl ItemStack {
    pub(crate) fn bucket_capacity(self) -> u8 {
        match self.id {
            16562 => 1,
            16563 => 3,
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
