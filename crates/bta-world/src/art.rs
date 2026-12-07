//! BTA 8.0.1 `ArtType` (painting motives) in `ArtType.<clinit>` order.
//!
//! The index is the byte the player's selected art is synched as (`PacketSetPaintingArt`);
//! [`ArtType::key`] is the `Motive` string saved on `EntityPainting`.

/// Every BTA painting shares this artist.
pub const ARTIST: &str = "Kristoffer Zetterstrand";

/// `minecraft:item/painting`.
pub(crate) const PAINTING_ITEM: u16 = 16449;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArtType {
    /// `Motive` key (e.g. `SkullAndRoses`).
    pub(crate) key: &'static str,
    /// English display title.
    pub title: &'static str,
    /// Texture suffix: `minecraft:art/<suffix>` (`textures/art/<suffix>.png`).
    pub suffix: &'static str,
    /// Size in source units (16 per block).
    pub width: u8,
    pub height: u8,
}

impl ArtType {
    /// Size in blocks.
    pub fn blocks(&self) -> (u8, u8) {
        (self.width / 16, self.height / 16)
    }
}

const fn art(
    key: &'static str,
    title: &'static str,
    suffix: &'static str,
    width: u8,
    height: u8,
) -> ArtType {
    ArtType {
        key,
        title,
        suffix,
        width,
        height,
    }
}

/// `ArtType.values()`.
pub const ART: [ArtType; 36] = [
    art("Kebab", "Kebab med tre pepperoni", "kebab", 16, 16),
    art("Aztec", "de_aztec", "aztec", 16, 16),
    art("Alban", "Albanian", "alban", 16, 16),
    art("Aztec2", "de_aztec", "aztec2", 16, 16),
    art("Bomb", "Target successfully bombed", "bomb", 16, 16),
    art("Plant", "Paradistrad", "plant", 16, 16),
    art("Wasteland", "Wasteland", "wasteland", 16, 16),
    art("Geology", "Geology", "geology", 16, 16),
    art("CactusBird", "Cactus Bird", "cactus_bird", 16, 16),
    art("Pool", "The pool", "pool", 32, 16),
    art("Courbet", "Bonjour monsieur Courbet", "courbet", 32, 16),
    art("Sea", "Seaside", "sea", 32, 16),
    art("Sunset", "sunset_dense", "sunset", 32, 16),
    art("Creebet", "Seaside (Creebet)", "creebet", 32, 16),
    art("Allegory", "Allegory", "allegory", 32, 16),
    art("Wanderer", "Wanderer", "wanderer", 16, 32),
    art("Graham", "Graham", "graham", 16, 32),
    art("Monologue", "Monologue", "monologue", 16, 32),
    art("Match", "Match", "match", 32, 32),
    art("Bust", "Bust", "bust", 32, 32),
    art("Stage", "The stage is set", "stage", 32, 32),
    art("Void", "The Void", "void", 32, 32),
    art(
        "SkullAndRoses",
        "Moonlight Installation",
        "skull_and_roses",
        32,
        32,
    ),
    art("Fighters", "Fighters", "fighters", 64, 32),
    art("TheBull", "The Bull", "the_bull", 64, 32),
    art("Dresses", "Dresses", "dresses", 48, 48),
    art("TheBlanket", "The Blanket", "the_blanket", 48, 48),
    art("DodFagel", "Dod Fagel", "dod_fagel", 48, 48),
    art("Skeleton", "Mortal Coil", "skeleton", 64, 48),
    art("DonkeyKong", "Kong", "donkey_kong", 64, 48),
    art(
        "DeathAndTheMaiden",
        "Death and the Maiden",
        "death_and_the_maiden",
        64,
        48,
    ),
    art("TheBox", "The Box", "the_box", 48, 64),
    art(
        "TheGoldenApple",
        "The Golden Apple",
        "the_golden_apple",
        48,
        64,
    ),
    art("Pointer", "Pointer", "pointer", 64, 64),
    art("Pigscene", "Pigscene", "pigscene", 64, 64),
    art("BurningSkull", "Skull on Fire", "burning_skull", 64, 64),
];

/// `ArtType.map` lookup by `Motive` key or texture suffix (with or without a
/// `minecraft:` prefix); unknown keys fall back to `Kebab` like `EntityPainting`.
pub fn by_key(key: &str) -> &'static ArtType {
    index_of(key).map_or(&ART[0], |i| &ART[i])
}

/// Index of a `Motive` key or texture suffix in [`ART`].
pub(crate) fn index_of(key: &str) -> Option<usize> {
    let k = key.rsplit(':').next().unwrap_or(key);
    ART.iter()
        .position(|a| a.key.eq_ignore_ascii_case(k) || a.suffix == k)
}

/// `ArtType` at a (wrapped) index.
pub fn get(index: usize) -> &'static ArtType {
    &ART[index % ART.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thirty_six_arts_in_java_order() {
        assert_eq!(ART.len(), 36);
        assert_eq!(ART[0].key, "Kebab");
        assert_eq!(ART[22].title, "Moonlight Installation");
        assert_eq!(ART[35].suffix, "burning_skull");
        assert_eq!(by_key("SkullAndRoses").blocks(), (2, 2));
        assert_eq!(by_key("minecraft:donkey_kong").blocks(), (4, 3));
        assert_eq!(by_key("nonsense").key, "Kebab");
        assert_eq!(index_of("Pointer"), Some(33));
        let mut keys: Vec<_> = ART.iter().map(|a| a.key).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), 36);
        assert!(
            ART.iter()
                .all(|a| a.width % 16 == 0 && a.height % 16 == 0 && a.width <= 64)
        );
    }
}
