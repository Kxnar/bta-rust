//! CommandMobSpawning and SpawnerConfig (8.0.1).
use super::{CommandOutput, Messages};
use bta_core::nbt::NbtTag as Tag;
use bta_world::Sim;

// /mobspawning list walks EntityDispatcher.idToEntryMap.keySet(), including
// non-mobs. The prepared registry is sorted and loses this order.
const ENTITIES: [&str; 39] = [
    "minecraft:arrow_flaming",
    "minecraft:primed_tnt",
    "minecraft:skeleton",
    "minecraft:giant",
    "minecraft:butterfly",
    "minecraft:zombie_pigman",
    "minecraft:scorpion",
    "minecraft:squid",
    "minecraft:ghast",
    "minecraft:zombie_armored",
    "minecraft:pebble",
    "minecraft:egg",
    "minecraft:cow",
    "minecraft:boat",
    "minecraft:arrow",
    "minecraft:arrow_purple",
    "minecraft:spider",
    "minecraft:lightning",
    "minecraft:mob",
    "minecraft:creeper",
    "minecraft:slime",
    "minecraft:player",
    "minecraft:deer",
    "minecraft:fireball",
    "minecraft:pig",
    "minecraft:sheep",
    "minecraft:human",
    "minecraft:firefly_cluster",
    "minecraft:snowman",
    "minecraft:chicken",
    "minecraft:falling_block",
    "minecraft:arrow_golden",
    "minecraft:zombie",
    "minecraft:snowball",
    "minecraft:cannonball",
    "minecraft:wolf",
    "minecraft:minecart",
    "minecraft:item",
    "minecraft:painting",
];

// Brigadier prints the ten UTF-16 units preceding the error cursor.
fn syntax(reason: &str, prefix: &str) -> CommandOutput {
    let units: Vec<_> = prefix.encode_utf16().collect();
    let tail = String::from_utf16_lossy(&units[units.len().saturating_sub(10)..]);
    CommandOutput::say(format!(
        "§e{reason} at position {}: ...{tail}<--[HERE]",
        units.len()
    ))
}

pub(super) fn execute(args: &[&str], sim: &mut Sim, msg: Messages<'_>) -> CommandOutput {
    let Some(store) = sim.world.storage.as_mut() else {
        return CommandOutput::default();
    };
    let config = &mut store.level.spawn_config;
    let incorrect = "Incorrect argument for command";
    if let ["list", rest @ ..] = args {
        if !rest.is_empty() {
            return syntax(incorrect, "mobspawning list ");
        }
        let overrides = config.get("overrides").and_then(Tag::as_compound);
        let mut result = CommandOutput::default();
        for id in ENTITIES {
            let enabled = overrides.and_then(|map| map.get(id)) != Some(&Tag::Byte(0));
            result.lines.push(format!("{id} : {enabled}"));
        }
        let passive = config.get("passive") != Some(&Tag::Byte(0));
        let hostile = store.level.difficulty != 0 && config.get("hostile") != Some(&Tag::Byte(0));
        result.lines.push(format!("Passive Spawning : {passive}"));
        result.lines.push(format!("Hostile Spawning : {hostile}"));
        return result;
    }

    let (key, rest, prefix) = match args {
        ["passive" | "hostile", rest @ ..] => (args[0], rest, format!("mobspawning {}", args[0])),
        ["set", entity, rest @ ..] => {
            let name = entity.split(['[', '{']).next().unwrap_or_default();
            let Some(id) = ENTITIES.into_iter().find(|id| {
                id.eq_ignore_ascii_case(name)
                    || id
                        .strip_prefix("minecraft:")
                        .is_some_and(|short| short.eq_ignore_ascii_case(name))
            }) else {
                let error = msg.text(
                    "command.argument_types.entity_summon.invalid_entity",
                    "Invalid entity ID",
                    &[],
                );
                return CommandOutput::say(format!("§e{error}"));
            };
            let prefix = format!("mobspawning set {name}");
            if name.len() != entity.len() {
                return syntax(
                    "Expected whitespace to end one argument, but found trailing data",
                    &prefix,
                );
            }
            (id, rest, prefix)
        }
        [] => return syntax("Unknown command", "mobspawning"),
        ["set"] => return syntax("Unknown command", "mobspawning set"),
        _ => return syntax(incorrect, "mobspawning "),
    };
    let Some((raw, extra)) = rest.split_first() else {
        return syntax("Unknown command", &prefix);
    };
    let Ok(value) = raw.parse::<bool>() else {
        return syntax(
            &format!("Invalid bool, expected true or false but found '{raw}'"),
            &format!("{prefix} "),
        );
    };
    if !extra.is_empty() {
        return syntax(incorrect, &format!("{prefix} {raw} "));
    }

    // SpawnerConfig.writeToTag always emits both categories and the overrides
    // compound. Explicit true overrides must persist just like false ones.
    config.entry("passive".into()).or_insert(Tag::Byte(1));
    config.entry("hostile".into()).or_insert(Tag::Byte(1));
    let overrides = config
        .entry("overrides".into())
        .or_insert_with(|| Tag::Compound(Default::default()));
    let byte = Tag::Byte(i8::from(value));
    let line = if matches!(key, "hostile" | "passive") {
        config.insert(key.into(), byte);
        let fallback = if key == "passive" {
            "Passive spawning set to %s"
        } else {
            "Hostile spawning set to %s"
        };
        msg.text(
            &format!("command.commands.mobspawning.{key}"),
            fallback,
            &[&value],
        )
    } else {
        if !matches!(overrides, Tag::Compound(_)) {
            *overrides = Tag::Compound(Default::default());
        }
        if let Tag::Compound(map) = overrides {
            map.insert(key.into(), byte);
        }
        msg.text(
            "command.commands.mobspawning.set",
            "Set %s to %s",
            &[&key, &value],
        )
    };
    CommandOutput::say(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bta_world::{World, WorldStorage, WorldType};

    #[test]
    fn mobspawning_uses_dispatcher_order_and_saves_overrides() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("bta-mobspawning-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let result = (|| -> std::io::Result<()> {
            let mut sim = Sim::new(World::new(1, WorldType::Empty))?;
            sim.world.storage = Some(WorldStorage::create(&dir, "test", 1, WorldType::Empty)?);
            sim.world.storage.as_mut().unwrap().level.difficulty = 0;
            let mut run = |args: &[&str]| execute(args, &mut sim, Messages(None)).lines;
            assert_eq!(
                run(&["set", "CoW", "false"]),
                ["Set minecraft:cow to false"]
            );
            assert_eq!(
                run(&["set", "minecraft:snowman", "true"]),
                ["Set minecraft:snowman to true"]
            );
            assert_eq!(
                run(&["set", "item", "false"]),
                ["Set minecraft:item to false"]
            );
            assert_eq!(
                run(&["passive", "false"]),
                ["Passive spawning set to false"]
            );
            assert_eq!(run(&["hostile", "true"]), ["Hostile spawning set to true"]);
            assert_eq!(run(&["set", "invalid", "true"]), ["§eInvalid entity ID"]);
            assert_eq!(
                run(&["passive", "TRUE"]),
                [
                    "§eInvalid bool, expected true or false but found 'TRUE' at position 20: ...g passive <--[HERE]"
                ]
            );
            assert_eq!(
                run(&["set", "cow", "true", "extra"]),
                ["§eIncorrect argument for command at position 25: ... cow true <--[HERE]"]
            );
            let list = run(&["list"]);
            assert_eq!(list.len(), 41);
            assert_eq!(list[0], "minecraft:arrow_flaming : true");
            assert_eq!(list[12], "minecraft:cow : false");
            assert_eq!(list[37], "minecraft:item : false");
            assert_eq!(list[39], "Passive Spawning : false");
            assert_eq!(list[40], "Hostile Spawning : false");
            sim.world.storage.as_ref().unwrap().save_metadata()?;
            let stored = WorldStorage::open(&dir)?.level.spawn_config;
            assert_eq!(stored["hostile"], Tag::Byte(1));
            assert_eq!(stored["passive"], Tag::Byte(0));
            let map = stored["overrides"].as_compound().unwrap();
            assert_eq!(map["minecraft:snowman"], Tag::Byte(1));
            assert_eq!(map["minecraft:cow"], Tag::Byte(0));
            Ok(())
        })();
        std::fs::remove_dir_all(dir)?;
        result
    }
}
