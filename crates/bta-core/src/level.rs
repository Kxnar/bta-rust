use crate::nbt::{Compound, NbtTag as Tag, invalid, read_gzip_file};
use std::{io, path::Path};
fn data(root: &Tag) -> io::Result<&Tag> {
    root.get("Data")
        .filter(|t| t.as_compound().is_some())
        .ok_or_else(|| invalid("missing Data compound"))
}
fn read_backup<T>(dir: &Path, name: &str, decode: fn(&Tag) -> io::Result<T>) -> io::Result<T> {
    let read = |p| read_gzip_file(p).and_then(|(_, tag)| decode(&tag));
    read(dir.join(name)).or_else(|primary| {
        read(dir.join(format!("{name}_old")))
            .map_err(|old| io::Error::new(old.kind(), format!("{name}: {primary}; backup: {old}")))
    })
}
#[derive(Clone, Debug, PartialEq)]
pub struct LevelData {
    pub random_seed: i64,
    pub time: i64,
    pub total_time: i64,
    pub(crate) size_on_disk: i64,
    pub last_played: i64,
    pub spawn_x: i32,
    pub spawn_y: i32,
    pub spawn_z: i32,
    pub version: i32,
    pub difficulty: i32,
    pub cheats_enabled: bool,
    pub difficulty_lock: bool,
    pub level_name: String,
    pub last_player_uuid: Option<String>,
    pub game_rules: Compound,
    pub spawn_config: Compound,
    pub player: Option<Compound>,
    pub(crate) raw_extra_tags: Compound,
}
impl LevelData {
    pub fn from_world_dir(dir: impl AsRef<Path>) -> io::Result<Self> {
        read_backup(dir.as_ref(), "level.dat", Self::from_nbt)
    }
    pub fn from_nbt(root: &Tag) -> io::Result<Self> {
        let t = data(root)?;
        let time = t.get_long("Time").unwrap_or(0);
        let mut extra = t.as_compound().unwrap().clone();
        for key in [
            "RandomSeed",
            "Time",
            "TotalTime",
            "SizeOnDisk",
            "LastPlayed",
            "SpawnX",
            "SpawnY",
            "SpawnZ",
            "version",
            "Difficulty",
            "CheatsEnabled",
            "DifficultyLock",
            "LevelName",
            "LastPlayerUUID",
            "GameRules",
            "SpawnConfig",
            "Player",
        ] {
            extra.remove(key);
        }
        Ok(Self {
            random_seed: t.get_long("RandomSeed").unwrap_or_default(),
            time,
            total_time: t.get_long("TotalTime").unwrap_or(time),
            size_on_disk: t.get_long("SizeOnDisk").unwrap_or_default(),
            last_played: t.get_long("LastPlayed").unwrap_or_default(),
            spawn_x: t.get_int("SpawnX").unwrap_or_default(),
            spawn_y: t.get_int("SpawnY").unwrap_or_default(),
            spawn_z: t.get_int("SpawnZ").unwrap_or_default(),
            version: t.get_int("version").unwrap_or(crate::BTA_SAVE_VERSION),
            // LevelData.setDifficulty(int, true) clamps to the four
            // difficulties, ignoring Difficulty Lock (SAVE-46).
            difficulty: t.get_int("Difficulty").unwrap_or(2).clamp(0, 3),
            cheats_enabled: t.get_byte("CheatsEnabled").unwrap_or(0) != 0,
            difficulty_lock: t.get_byte("DifficultyLock").unwrap_or(0) != 0,
            level_name: t.get_string("LevelName").unwrap_or_default().into(),
            last_player_uuid: t.get_string("LastPlayerUUID").map(str::to_owned),
            game_rules: game_rules(t.get_compound("GameRules")),
            spawn_config: spawn_config(t.get_compound("SpawnConfig")),
            player: t.get_compound("Player").cloned(),
            raw_extra_tags: extra,
        })
    }
    pub fn to_nbt(&self) -> Tag {
        let mut c = self.raw_extra_tags.clone();
        for (k, v) in [
            ("RandomSeed", Tag::Long(self.random_seed)),
            ("Time", Tag::Long(self.time)),
            ("TotalTime", Tag::Long(self.total_time)),
            ("SizeOnDisk", Tag::Long(self.size_on_disk)),
            ("LastPlayed", Tag::Long(self.last_played)),
            ("SpawnX", Tag::Int(self.spawn_x)),
            ("SpawnY", Tag::Int(self.spawn_y)),
            ("SpawnZ", Tag::Int(self.spawn_z)),
            ("version", Tag::Int(self.version)),
            ("Difficulty", Tag::Int(self.difficulty)),
            ("CheatsEnabled", Tag::Byte(self.cheats_enabled.into())),
            ("DifficultyLock", Tag::Byte(self.difficulty_lock.into())),
            ("LevelName", Tag::String(self.level_name.clone())),
            ("GameRules", Tag::Compound(self.game_rules.clone())),
            ("SpawnConfig", Tag::Compound(self.spawn_config.clone())),
        ] {
            c.insert(k.into(), v);
        }
        if let Some(v) = &self.last_player_uuid {
            c.insert("LastPlayerUUID".into(), Tag::String(v.clone()));
        }
        if let Some(v) = &self.player {
            c.insert("Player".into(), Tag::Compound(v.clone()));
        }
        Tag::compound([("Data", Tag::Compound(c))])
    }
}
/// `GameRuleCollection.applyLegacyConversions`: without a `fireSpread` rule, the
/// old `doFireSpread` switch sets both fire rules (SAVE-47).
fn game_rules(saved: Option<&Compound>) -> Compound {
    let mut rules = saved.cloned().unwrap_or_default();
    if let Some(legacy) = rules.remove("doFireSpread")
        && !rules.contains_key("fireSpread")
    {
        let on = !matches!(legacy, Tag::Byte(0));
        let spread = if on { "all" } else { "none" };
        rules.insert("fireSpread".into(), Tag::String(spread.into()));
        rules.insert("doFireBurn".into(), Tag::Byte(on.into()));
    }
    rules
}
/// `SpawnerConfig.readFromTag` and `writeToTag`: a tag without a category flag
/// turns that category off (WORLD-26), while a world without the tag keeps the
/// defaults. Java never writes an empty tag. Earlier bta-rust builds did, with
/// spawning on, so an empty one also means the defaults.
fn spawn_config(saved: Option<&Compound>) -> Compound {
    let mut config = saved.cloned().unwrap_or_default();
    let default = Tag::Byte(config.is_empty().into());
    for key in ["passive", "hostile"] {
        config.entry(key.into()).or_insert_with(|| default.clone());
    }
    config
        .entry("overrides".into())
        .or_insert_with(|| Tag::Compound(Compound::default()));
    config
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Weather {
    pub current_id: i32,
    pub next_id: i32,
    pub duration: i64,
    pub intensity: f32,
    pub power: f32,
}
#[derive(Clone, Debug, PartialEq)]
pub struct DimensionData {
    pub world_type: String,
    pub(crate) dimension_settings: Compound,
    pub weather: Weather,
    pub(crate) raw_extra_tags: Compound,
}
impl DimensionData {
    pub fn from_world_dir(dir: impl AsRef<Path>, id: i32) -> io::Result<Self> {
        read_backup(
            &dir.as_ref().join("dimensions").join(id.to_string()),
            "dimension.dat",
            Self::from_nbt,
        )
    }
    pub fn from_nbt(root: &Tag) -> io::Result<Self> {
        let t = data(root)?;
        let w = t.get("Weather").unwrap_or(&Tag::End);
        let mut extra = t.as_compound().unwrap().clone();
        for k in ["WorldType", "DimensionSettings", "Weather"] {
            extra.remove(k);
        }
        Ok(Self {
            world_type: t.get_string("WorldType").unwrap_or_default().into(),
            dimension_settings: t
                .get_compound("DimensionSettings")
                .cloned()
                .unwrap_or_default(),
            weather: Weather {
                current_id: w.get_int("CurrentID").unwrap_or_default(),
                next_id: w.get_int("NextID").unwrap_or_default(),
                duration: w.get_long("Duration").unwrap_or_default(),
                intensity: w.get_float("Intensity").unwrap_or_default(),
                power: w.get_float("Power").unwrap_or_default(),
            },
            raw_extra_tags: extra,
        })
    }
    pub fn to_nbt(&self) -> Tag {
        let mut c = self.raw_extra_tags.clone();
        let w = &self.weather;
        c.insert("WorldType".into(), Tag::String(self.world_type.clone()));
        c.insert(
            "DimensionSettings".into(),
            Tag::Compound(self.dimension_settings.clone()),
        );
        c.insert(
            "Weather".into(),
            Tag::compound([
                ("CurrentID", Tag::Int(w.current_id)),
                ("NextID", Tag::Int(w.next_id)),
                ("Duration", Tag::Long(w.duration)),
                ("Intensity", Tag::Float(w.intensity)),
                ("Power", Tag::Float(w.power)),
            ]),
        );
        Tag::compound([("Data", Tag::Compound(c))])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// SAVE-46: imported difficulty is clamped to Peaceful..Hard.
    #[test]
    fn saved_difficulty_is_clamped() {
        for (saved, loaded) in [(-5, 0), (0, 0), (3, 3), (4, 3), (i32::MAX, 3)] {
            let root = Tag::compound([(
                "Data",
                Tag::compound([
                    ("Difficulty", Tag::Int(saved)),
                    ("DifficultyLock", Tag::Byte(1)),
                ]),
            )]);
            assert_eq!(LevelData::from_nbt(&root).unwrap().difficulty, loaded);
        }
    }
}
