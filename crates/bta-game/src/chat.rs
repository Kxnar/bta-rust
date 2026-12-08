//! Chat `/` commands for singleplayer (`/time`, `/gamemode`, `/tp`, `/weather`, `/seed`,
//! `/give`, `/clear`, `/setblock`, `/summon`, `/kill`, `/gamerule`, `/spawn`, `/help`),
//! with Tab completion.
//!
//! Commands handled with client-side [`InputCommand`] queueing stay here so the live
//! loop can replay/record them cleanly; simulation-only world commands (`/setblock`,
//! `/summon`, `/kill`, `/gamerule`, `/spawn`) dispatch directly to [`Sim::execute_command`].

use bta_world::{InputCommand, ItemStack, Sim, Weather};

/// Result of running one chat line.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct CommandOutput {
    /// Chat lines to print (`§` colour codes allowed).
    pub(crate) lines: Vec<String>,
    /// Inputs queued for the next simulation tick.
    pub(crate) commands: Vec<InputCommand>,
}

impl CommandOutput {
    fn say(line: impl Into<String>) -> Self {
        Self {
            lines: vec![line.into()],
            commands: vec![],
        }
    }

    fn error(line: impl Into<String>) -> Self {
        Self::say(format!("§4{}", line.into()))
    }
}

pub(crate) const COMMANDS: &[(&str, &str)] = &[
    ("clear", "/clear - empties your inventory"),
    ("gamemode", "/gamemode <survival|creative>"),
    ("gamerule", "/gamerule <rule> [value]"),
    ("give", "/give <item> [count] [meta]"),
    ("help", "/help - lists commands"),
    ("kill", "/kill - kills the player"),
    ("seed", "/seed - shows the world seed"),
    ("setblock", "/setblock <x> <y> <z> <block> [meta]"),
    ("spawn", "/spawn - teleports to world spawn"),
    ("summon", "/summon <entity> [x y z]"),
    ("time", "/time <set|add> <value|day|noon|night|midnight>"),
    ("tp", "/tp <x> <y> <z> (~ for relative)"),
    ("weather", "/weather <clear|rain|snow|storm|fog> [seconds]"),
];

const TICKS_PER_DAY: i64 = 24000;

fn time_value(s: &str) -> Option<i64> {
    Some(match s {
        "day" => 1000,
        "noon" => 6000,
        "sunset" => 12000,
        "night" => 13000,
        "midnight" => 18000,
        "sunrise" => 23000,
        n => n.parse().ok()?,
    })
}

fn coord(s: &str, base: f64) -> Option<f64> {
    if let Some(rest) = s.strip_prefix('~') {
        Some(
            base + if rest.is_empty() {
                0.0
            } else {
                rest.parse().ok()?
            },
        )
    } else {
        s.parse().ok()
    }
}

/// Resolve `/give` item names: numeric ids, full namespace ids, or the path tail
/// (`diamond`, `block/stone`), plus translated names with spaces as `_`.
pub(crate) fn find_item(sim: &Sim, name: &str) -> Option<u16> {
    let reg = &sim.registry;
    if let Ok(id) = name.parse::<u16>() {
        return reg.items.iter().any(|i| i.id == id).then_some(id);
    }
    let n = name.to_ascii_lowercase();
    let n = n.strip_prefix("minecraft:").unwrap_or(&n);
    let tail = |ns: &str| ns.rsplit('/').next().unwrap_or(ns).to_string();
    reg.items
        .iter()
        .find(|i| {
            let ns = i
                .namespace_id
                .strip_prefix("minecraft:")
                .unwrap_or(&i.namespace_id);
            ns == n || tail(ns) == n
        })
        .map(|i| i.id)
        .or_else(|| {
            reg.blocks
                .iter()
                .find(|b| {
                    let ns = b
                        .namespace_id
                        .strip_prefix("minecraft:")
                        .unwrap_or(&b.namespace_id);
                    ns == n || tail(ns) == n
                })
                .map(|b| bta_world::inventory::block_item(reg, b.id))
        })
}

/// Run one chat line. Plain text (no `/`) is echoed as a `<player>` message.
pub(crate) fn execute(line: &str, player: &str, sim: &mut Sim) -> CommandOutput {
    let line = line.trim();
    let Some(cmd) = line.strip_prefix('/') else {
        return CommandOutput::say(format!("<{player}> {line}"));
    };
    let args: Vec<&str> = cmd.split_whitespace().collect();
    let Some(&name) = args.first() else {
        return CommandOutput::error("Unknown command. Try /help");
    };
    match name.to_ascii_lowercase().as_str() {
        "setblock" | "summon" | "kill" | "gamerule" | "spawn" => CommandOutput {
            lines: sim.execute_command(cmd),
            commands: vec![],
        },
        "help" | "?" => CommandOutput {
            lines: std::iter::once("§eAvailable commands:".to_string())
                .chain(COMMANDS.iter().map(|(_, h)| h.to_string()))
                .collect(),
            commands: vec![],
        },
        "seed" => CommandOutput::say(format!("Seed: {}", sim.world.generator.seed)),
        "clear" => {
            let n: u32 = sim
                .inventory
                .slots
                .iter()
                .flatten()
                .map(|s| u32::from(s.count))
                .sum();
            sim.inventory.slots = [None; 36];
            CommandOutput::say(format!(
                "Cleared the inventory of {player}, removing {n} items"
            ))
        }
        "time" => {
            let now = sim.seasons.time;
            match (
                args.get(1).copied(),
                args.get(2).and_then(|v| time_value(v)),
            ) {
                (Some("set"), Some(v)) => {
                    // Keep the day count, replace the time of day.
                    let t = now - now.rem_euclid(TICKS_PER_DAY) + v.rem_euclid(TICKS_PER_DAY);
                    let t = if v >= TICKS_PER_DAY { v } else { t };
                    CommandOutput {
                        lines: vec![format!("Set the time to {v}")],
                        commands: vec![InputCommand::SetTime(t)],
                    }
                }
                (Some("add"), Some(v)) => CommandOutput {
                    lines: vec![format!("Added {v} to the time")],
                    commands: vec![InputCommand::SetTime(now + v)],
                },
                (Some("query"), _) | (None, _) => CommandOutput::say(format!(
                    "The time is {} (day {})",
                    now.rem_euclid(TICKS_PER_DAY),
                    now / TICKS_PER_DAY
                )),
                _ => CommandOutput::error("Usage: /time <set|add> <value|day|noon|night|midnight>"),
            }
        }
        "gamemode" | "gm" => {
            let want = match args.get(1).map(|s| s.to_ascii_lowercase()) {
                Some(m) if matches!(m.as_str(), "0" | "s" | "survival") => false,
                Some(m) if matches!(m.as_str(), "1" | "c" | "creative") => true,
                None => !sim.player.creative,
                _ => return CommandOutput::error("Usage: /gamemode <survival|creative>"),
            };
            let label = if want { "Creative" } else { "Survival" };
            CommandOutput {
                lines: vec![format!("Set own game mode to {label} Mode")],
                commands: if want != sim.player.creative {
                    vec![InputCommand::ToggleGamemode]
                } else {
                    vec![]
                },
            }
        }
        "tp" | "teleport" => {
            let p = sim.player.position;
            let parsed = (args.len() == 4)
                .then(|| {
                    Some([
                        coord(args[1], p.x)?,
                        coord(args[2], p.y)?,
                        coord(args[3], p.z)?,
                    ])
                })
                .flatten();
            match parsed {
                Some(xyz) => CommandOutput {
                    lines: vec![format!(
                        "Teleported {player} to {:.1}, {:.1}, {:.1}",
                        xyz[0], xyz[1], xyz[2]
                    )],
                    commands: vec![InputCommand::Teleport(xyz)],
                },
                None => CommandOutput::error("Usage: /tp <x> <y> <z>"),
            }
        }
        "weather" => {
            let w = match args.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("clear") => Weather::Clear,
                Some("rain") => Weather::Rain,
                Some("snow") => Weather::Snow,
                Some("storm" | "thunder") => Weather::Storm,
                Some("fog") => Weather::Fog,
                _ => {
                    return CommandOutput::error(
                        "Usage: /weather <clear|rain|snow|storm|fog> [seconds]",
                    );
                }
            };
            let secs = args
                .get(2)
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(300);
            sim.weather_manager
                .override_weather(w, secs.max(1) * 20, 1.0);
            CommandOutput::say(format!("Changed the weather to {w:?}"))
        }
        "give" => {
            let Some(item) = args.get(1).and_then(|n| find_item(sim, n)) else {
                return CommandOutput::error(format!(
                    "Unknown item '{}'",
                    args.get(1).unwrap_or(&"")
                ));
            };
            let count = args
                .get(2)
                .and_then(|s| s.parse::<u16>().ok())
                .unwrap_or(1)
                .clamp(1, 64 * 36);
            let meta = args.get(3).and_then(|s| s.parse::<i16>().ok()).unwrap_or(0);
            let reg = sim.registry.clone();
            let mut left = count;
            while left > 0 {
                let n = left.min(64);
                let rest = sim.inventory.insert(
                    ItemStack {
                        id: item,
                        count: n,
                        meta,
                    },
                    &reg,
                );
                if rest > 0 {
                    crate::gui::menu::drop_stack(
                        sim,
                        ItemStack {
                            id: item,
                            count: rest,
                            meta,
                        },
                    );
                }
                left -= n;
            }
            let name = reg
                .items
                .iter()
                .find(|i| i.id == item)
                .map_or(item.to_string(), |i| i.namespace_id.clone());
            CommandOutput::say(format!("Gave {count} {name} to {player}"))
        }
        other => CommandOutput::error(format!("Unknown command '{other}'. Try /help")),
    }
}

/// Tab completion for the current chat text: returns the completed line, cycling
/// through matches with `index`.
pub(crate) fn complete(line: &str, index: usize, sim: Option<&Sim>) -> Option<String> {
    let cmd = line.strip_prefix('/')?;
    let parts: Vec<&str> = cmd.split(' ').collect();
    let candidates: Vec<String> = match parts.as_slice() {
        [partial] => COMMANDS
            .iter()
            .filter(|(c, _)| c.starts_with(partial))
            .map(|(c, _)| format!("/{c}"))
            .collect(),
        [c, partial] => {
            let opts: Vec<String> = match *c {
                "time" => ["set", "add", "query"].map(String::from).to_vec(),
                "gamemode" => ["survival", "creative"].map(String::from).to_vec(),
                "weather" => ["clear", "rain", "snow", "storm", "fog"]
                    .map(String::from)
                    .to_vec(),
                "give" => sim.map_or(vec![], |s| {
                    s.registry
                        .items
                        .iter()
                        .map(|i| {
                            i.namespace_id
                                .rsplit('/')
                                .next()
                                .unwrap_or(&i.namespace_id)
                                .to_string()
                        })
                        .collect()
                }),
                _ => vec![],
            };
            let mut v: Vec<String> = opts
                .into_iter()
                .filter(|o| o.starts_with(partial))
                .map(|o| format!("/{c} {o}"))
                .collect();
            v.sort();
            v.dedup();
            v
        }
        [c, "set", partial] if *c == "time" => ["day", "noon", "night", "midnight"]
            .iter()
            .filter(|o| o.starts_with(partial))
            .map(|o| format!("/time set {o}"))
            .collect(),
        _ => vec![],
    };
    if candidates.is_empty() {
        return None;
    }
    Some(candidates[index % candidates.len()].clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bta_world::{World, WorldType};

    #[test]
    fn commands_queue_inputs_and_report() {
        let mut sim = Sim::new(World::new(77, WorldType::Empty)).unwrap();
        sim.seasons.time = 24000 * 3 + 500;
        let out = execute("/time set night", "Steve", &mut sim);
        assert_eq!(out.commands, vec![InputCommand::SetTime(24000 * 3 + 13000)]);
        let out = execute("/tp ~ 100 ~5", "Steve", &mut sim);
        let p = sim.player.position;
        assert_eq!(
            out.commands,
            vec![InputCommand::Teleport([p.x, 100.0, p.z + 5.0])]
        );
        assert_eq!(execute("/seed", "Steve", &mut sim).lines, vec!["Seed: 77"]);
        assert_eq!(
            execute("hello", "Steve", &mut sim).lines,
            vec!["<Steve> hello"]
        );
        assert!(execute("/nope", "Steve", &mut sim).lines[0].starts_with("§4"));
        let out = execute("/gamemode creative", "Steve", &mut sim);
        assert_eq!(out.commands.len(), usize::from(!sim.player.creative));
        execute("/weather rain 10", "Steve", &mut sim);
        assert_eq!(sim.weather().current, Weather::Rain);
        assert_eq!(complete("/we", 0, None).as_deref(), Some("/weather"));
        assert_eq!(complete("/time s", 0, None).as_deref(), Some("/time set"));
        assert_eq!(
            complete("/time set mi", 0, None).as_deref(),
            Some("/time set midnight")
        );
    }
}
