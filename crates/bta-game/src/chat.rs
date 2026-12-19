//! Chat `/` commands for singleplayer (`/time`, `/gamemode`, `/tp`, `/weather`, `/seed`,
//! `/give`, `/clear`, `/setblock`, `/summon`, `/kill`, `/gamerule`, `/spawn`, `/help`),
//! with Tab completion.
//!
//! Commands handled with client-side [`InputCommand`] queueing stay here so the live
//! loop can replay/record them cleanly. Simulator commands dispatch through
//! [`Sim::execute_command`].

mod chunk;
mod clone_blocks;
mod dimension;
mod mobspawning;
mod particle;
mod sound;

use bta_world::{
    BlockPos, FillMode, InputCommand, ItemStack, Sim, Weather,
    seasons::{SEASON_TICKS, SeasonConfig},
    world::CommandBlock,
};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum CommandEffect {
    CopySeed(i64),
    KeepChatOpen,
    DimensionChanged,
    Particle {
        name: &'static str,
        position: glam::DVec3,
        motion: glam::DVec3,
        data: i32,
        distance: f64,
        all_entities: bool,
    },
    PlaySound {
        event: String,
        category: bta_audio::SoundCategory,
        position: [f32; 3],
        volume: f32,
        pitch: f32,
    },
}

/// Result of running one chat line.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct CommandOutput {
    /// Chat lines to print (`§` colour codes allowed).
    pub(crate) lines: Vec<String>,
    pub(crate) effect: Option<CommandEffect>,
    /// Inputs queued for the next simulation tick.
    pub(crate) commands: Vec<InputCommand>,
}

impl CommandOutput {
    fn say(line: impl Into<String>) -> Self {
        Self {
            lines: vec![line.into()],
            effect: None,
            commands: vec![],
        }
    }

    fn error(line: impl Into<String>) -> Self {
        Self::say(format!("§e{}", line.into()))
    }
}

/// Language.translateKeyAndFormat uses String.format. The command templates
/// use string fields, including indexed fields for languages with reordered arguments.
fn substitute(template: &str, args: &[&dyn std::fmt::Display]) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let mut rest = template;
    let mut next = 0;
    while let Some((literal, field)) = rest.split_once('%') {
        out.push_str(literal);
        rest = field;
        if let Some(tail) = field.strip_prefix('%') {
            out.push('%');
            rest = tail;
            continue;
        }
        let mut directive = field;
        let index = if let Some((digits, after)) = field.split_once('$')
            && let Ok(n) = digits.parse::<usize>()
            && n > 0
        {
            directive = after;
            n - 1
        } else {
            next
        };
        if let Some(tail) = directive.strip_prefix('s')
            && let Some(arg) = args.get(index)
        {
            let _ = write!(out, "{arg}");
            if directive == field {
                next += 1;
            }
            rest = tail;
        } else {
            out.push('%');
        }
    }
    out.push_str(rest);
    out
}

#[derive(Clone, Copy)]
struct Messages<'a>(Option<&'a bta_assets::PreparedAssets>);
impl Messages<'_> {
    fn text(self, key: &str, fallback: &str, args: &[&dyn std::fmt::Display]) -> String {
        let template = self.0.and_then(|a| a.lang.get(key)).unwrap_or(fallback);
        substitute(template, args)
    }
}

// CommandManager roots, including aliases, in Brigadier suggestion order.
const ROOTS: &[&str] = &[
    "achievement",
    "biome",
    "chunk",
    "clear",
    "clone",
    "damage",
    "fill",
    "gamemode",
    "gamerule",
    "gen",
    "generate",
    "give",
    "gr",
    "heal",
    "help",
    "kill",
    "message",
    "mobspawning",
    "msg",
    "particle",
    "place",
    "playsound",
    "say",
    "seed",
    "setblock",
    "setspawn",
    "setworldspawn",
    "spawn",
    "structure",
    "summon",
    "teleport",
    "tell",
    "tellraw",
    "testfor",
    "time",
    "tp",
    "w",
    "weather",
    "whisper",
];

// Roots whose first child can only be a literal.
fn literal_children(root: &str) -> Option<&'static [&'static str]> {
    Some(match root {
        "achievement" => &["grant", "revoke"],
        "biome" => &["get", "locate", "set"],
        "chunk" => &["reset"],
        "mobspawning" => &["hostile", "list", "passive", "set"],
        "structure" => &["load", "save"],
        "testfor" => &["block", "entity"],
        "time" => &["add", "query", "set"],
        "seed" => &[],
        _ => return None,
    })
}

fn root_error(cmd: &str, admin: bool) -> Option<CommandOutput> {
    let mut words = cmd.split(' ');
    let root = words.next()?;
    if !known_root(root, admin) {
        return Some(syntax_error(cmd, 0, "Unknown command"));
    }
    if let Some(child) = words.next() {
        if literal_children(root).is_some_and(|names| !names.contains(&child)) {
            return Some(syntax_error(
                cmd,
                root.len() + 1,
                "Incorrect argument for command",
            ));
        }
        if root == "time"
            && child == "query"
            && let Some(kind) = words.next()
            && !matches!(kind, "day" | "daytime" | "gametime")
        {
            return Some(syntax_error(cmd, 11, "Incorrect argument for command"));
        }
    } else if !matches!(root, "clear" | "help" | "kill" | "seed" | "spawn") {
        return Some(syntax_error(cmd, root.len(), "Unknown command"));
    }
    None
}

fn syntax_error(cmd: &str, cursor: usize, message: &str) -> CommandOutput {
    syntax(message, &cmd[..cursor])
}

// Brigadier prints the ten UTF-16 units preceding the error cursor.
fn syntax(reason: &str, prefix: &str) -> CommandOutput {
    let units: Vec<_> = prefix.encode_utf16().collect();
    let tail = String::from_utf16_lossy(&units[units.len().saturating_sub(10)..]);
    let dots = if units.len() > 10 { "..." } else { "" };
    CommandOutput::error(format!(
        "{reason} at position {}: {dots}{tail}<--[HERE]",
        units.len()
    ))
}

pub(crate) const COMMANDS: &[(&str, &str)] = &[
    ("achievement", "/achievement <grant|revoke> <achievement|*>"),
    ("biome", "/biome get <x> <y> <z>"),
    ("chunk", "/chunk reset <position>"),
    ("clear", "/clear [player] [item]"),
    (
        "clone",
        "/clone <begin> <end> <destination> [filter] [mode]",
    ),
    ("fill", "/fill <first> <second> <block> [mode]"),
    ("gamemode", "/gamemode <gamemode> [targets]"),
    ("gamerule", "/gamerule <rule> [value]"),
    ("give", "/give <player> <item> [amount]"),
    ("heal", "/heal <entity> <amount>"),
    ("help", "/help - lists commands"),
    ("kill", "/kill [<entities>]"),
    ("message", "/message <targets> <message>"),
    ("say", "/say <message>"),
    ("mobspawning", "/mobspawning (list|set|passive|hostile)"),
    (
        "playsound",
        "/playsound <soundId> <type> [<position>|<target>]",
    ),
    ("seed", "/seed - shows the world seed"),
    ("place", "/place <feature> <position>"),
    ("setblock", "/setblock <x> <y> <z> <block>[metadata]"),
    ("setworldspawn", "/setworldspawn <x> <y> <z>"),
    ("spawn", "/spawn [get|player]"),
    ("summon", "/summon <entity> [<position> [<amount>]]"),
    ("tellraw", "/tellraw <targets> <message>"),
    ("testfor", "/testfor block <block|position> <position>"),
    ("time", "/time <set|add|query>"),
    ("tp", "/tp <x> <y> <z> (~ for relative)"),
    ("weather", "/weather <clear|weather> [duration] [power]"),
];

const TICKS_PER_DAY: i64 = 24000;
const DAY_TIMES: [(&str, i64); 4] = [
    ("day", 1000),
    ("midnight", 18000),
    ("night", 13000),
    ("noon", 6000),
];
const SEASONS: [&str; 4] = [
    "overworld.spring",
    "overworld.summer",
    "overworld.fall",
    "overworld.winter",
];
const OTHER_SEASONS: [&str; 5] = [
    "null",
    "overworld.hell",
    "overworld.winter.endless",
    "drift.gold",
    "drift.silver",
];
const WEATHER_NAMES: [(&str, Weather); 9] = [
    ("overworld.clear", Weather::Clear),
    ("overworld.rain", Weather::Rain),
    ("overworld.snow", Weather::Snow),
    ("overworld.storm", Weather::Storm),
    ("overworld.fog", Weather::Fog),
    ("overworld.hell.clear", Weather::HellClear),
    ("overworld.woods.clear", Weather::WoodsClear),
    ("overworld.winter.snow", Weather::WinterSnow),
    ("overworld.rain.blood", Weather::BloodRain),
];

fn numeric_char(c: char) -> bool {
    c.is_ascii_digit() || matches!(c, '.' | '-')
}

fn decimal(text: &str) -> Option<f32> {
    if !text.chars().all(numeric_char) {
        return None;
    }
    text.parse().ok()
}

fn unquoted_token(token: &str) -> &str {
    if let Some(rest) = token.strip_prefix('"') {
        rest.strip_suffix('"').unwrap_or(token)
    } else if let Some(rest) = token.strip_prefix('\'') {
        rest.strip_suffix('\'').unwrap_or(token)
    } else {
        token
    }
}

fn time_value(text: &str) -> Option<i32> {
    let units_at = text.find(|c| !numeric_char(c)).unwrap_or(text.len());
    let (number, units) = text.split_at(units_at);
    let multiplier = match units {
        "d" => 24_000.0,
        "s" => 20.0,
        "t" | "" => 1.0,
        _ => return None,
    };
    let ticks = decimal(number)? * multiplier;
    // Java Math.round(float) rounds ties toward positive infinity and clamps to int.
    Some((f64::from(ticks) + 0.5).floor() as i32)
}

fn seasons_cycle(sim: &Sim) -> bool {
    sim.world.generator.world_type.season_config() == SeasonConfig::Cycle
}

fn season_time(sim: &Sim, name: &str, day: Option<&str>) -> Option<i64> {
    if !seasons_cycle(sim) {
        return None;
    }
    let name = unquoted_token(name);
    let index = SEASONS
        .iter()
        .position(|season| season.eq_ignore_ascii_case(name))
        .or_else(|| {
            OTHER_SEASONS
                .iter()
                .any(|season| season.eq_ignore_ascii_case(name))
                .then_some(SEASONS.len())
        })?;
    let day = match day {
        None => 0,
        Some(value) if !value.starts_with('+') => value.parse::<i32>().ok()?,
        _ => return None,
    };
    let now = sim.seasons.time;
    let year_start = now - now % (SEASON_TICKS * SEASONS.len() as i64);
    let offset =
        (index as i32 * SEASON_TICKS as i32).wrapping_add(day.wrapping_mul(TICKS_PER_DAY as i32));
    Some(year_start.wrapping_add(i64::from(offset)))
}

fn time_command(args: &[&str], sim: &Sim, msg: Messages<'_>) -> CommandOutput {
    let now = sim.seasons.time;
    let modulo = i64::from(i32::MAX);
    let next = match args {
        ["query", query] => {
            let value = match *query {
                "daytime" => now % TICKS_PER_DAY,
                "gametime" => now % modulo,
                "day" => (now / TICKS_PER_DAY) % modulo,
                _ => return CommandOutput::error("Usage: /time query <daytime|gametime|day>"),
            };
            return CommandOutput::say(msg.text(
                "command.commands.time.query",
                "The time is %s",
                &[&value],
            ));
        }
        ["set", value] => DAY_TIMES
            .iter()
            .find(|(name, _)| name == value)
            .map(|(_, time)| (now - now % TICKS_PER_DAY).wrapping_add(*time))
            .or_else(|| time_value(value).map(i64::from))
            .or_else(|| season_time(sim, value, None)),
        ["set", season, day] => season_time(sim, season, Some(day)),
        ["add", value] => time_value(value).map(|ticks| now.wrapping_add(i64::from(ticks))),
        _ => None,
    };
    let Some(time) = next else {
        return CommandOutput::error("Usage: /time <set|add|query>");
    };
    CommandOutput {
        lines: vec![msg.text("command.commands.time.set", "Set the time to %s", &[&time])],
        effect: None,
        commands: vec![InputCommand::SetTime(time)],
    }
}

fn weather_command(args: &[&str], sim: &mut Sim, msg: Messages<'_>) -> CommandOutput {
    let [name, arguments @ ..] = args else {
        return CommandOutput::error("Usage: /weather <clear|weather> [duration] [power]");
    };
    let weather = if *name == "clear" && arguments.is_empty() {
        Some(WEATHER_NAMES[0])
    } else {
        let name = unquoted_token(name);
        let name = name.strip_prefix("weather.").unwrap_or(name);
        WEATHER_NAMES.iter().copied().find(|(key, _)| *key == name)
    };
    let Some((key, weather)) = weather else {
        return CommandOutput::error("Invalid weather");
    };
    let (duration, power) = match arguments {
        [] => (None, None),
        [duration] => {
            let Some(duration) = time_value(duration) else {
                return CommandOutput::error("Invalid weather duration");
            };
            (Some(i64::from(duration)), None)
        }
        [duration, power] => {
            let (Some(duration), Some(power)) = (
                time_value(duration),
                decimal(power).filter(|value| value.is_finite()),
            ) else {
                return CommandOutput::error("Invalid weather duration or power");
            };
            (Some(i64::from(duration)), Some(power))
        }
        _ => return CommandOutput::error("Usage: /weather <clear|weather> [duration] [power]"),
    };
    sim.override_weather(weather, duration, power);
    CommandOutput::say(msg.text(
        "command.commands.weather.success",
        "Set the weather to %s",
        &[&msg.text(
            &format!("weather.{key}.name"),
            &format!("weather.{key}.name"),
            &[],
        )],
    ))
}

fn block_or_item_argument(value: &str) -> Option<(&str, i32)> {
    let value = value.strip_suffix("{}").unwrap_or(value);
    let (name, meta) = match value.split_once('[') {
        Some((name, metadata)) => {
            let text = metadata.strip_suffix(']')?.trim();
            let meta = text.parse::<i32>().ok()?;
            if text.starts_with('+') || meta < 0 {
                return None;
            }
            (name, meta)
        }
        None => (value, 0),
    };
    Some((name, meta))
}

fn matches_namespace(registered: &str, name: &str) -> bool {
    if name.contains(':') {
        registered.eq_ignore_ascii_case(name)
    } else {
        registered
            .strip_prefix("minecraft:")
            .is_some_and(|key| key.eq_ignore_ascii_case(name))
    }
}

fn matches_key(registered: &str, argument: &str) -> bool {
    registered == argument
        || registered
            .split_once(':')
            .or_else(|| registered.split_once('.'))
            .is_some_and(|(_, short)| short == argument)
}

fn item_argument(sim: &Sim, value: &str) -> Option<ItemStack> {
    let (name, meta) = block_or_item_argument(value)?;
    let item = sim
        .registry
        .items
        .iter()
        .find(|item| matches_namespace(&item.namespace_id, name))?;
    Some(ItemStack::with_meta(item.id, 1, i16::try_from(meta).ok()?))
}

fn integer_coordinate(value: &str, origin: f64, allow_type_suffix: bool) -> Option<i32> {
    let value = if allow_type_suffix {
        value.strip_suffix(['f', 'd']).unwrap_or(value)
    } else {
        value
    };
    let parse = |text: &str| {
        if text.starts_with('+') {
            None
        } else {
            text.parse::<i32>().ok()
        }
    };
    if let Some(offset) = value.strip_prefix(['~', '#']) {
        let offset = if offset.is_empty() { 0 } else { parse(offset)? };
        Some((origin.floor() as i32).wrapping_add(offset))
    } else {
        parse(value)
    }
}

fn setblock_command(args: &[&str], sim: &mut Sim, msg: Messages<'_>) -> CommandOutput {
    let [x, y, z, input] = args else {
        return CommandOutput::error("Usage: /setblock <x> <y> <z> <block>[metadata]");
    };
    let Some(pos @ BlockPos { x, y, z }) = command_block_pos([x, y, z], sim) else {
        return CommandOutput::error("Invalid block position");
    };
    let (block, attributes) = match input.find('{') {
        Some(start) => {
            let (block, text) = input.split_at(start);
            let Some(attributes) = bta_core::nbt::parse_snbt_compound(text) else {
                return CommandOutput::error("Invalid block data");
            };
            (block, attributes)
        }
        None => (*input, Default::default()),
    };
    let Some((id, meta)) = command_block(block, sim) else {
        return CommandOutput::error("Invalid block");
    };
    if !(-32_000_000..=32_000_000).contains(&x)
        || !(-32_000_000..=32_000_000).contains(&z)
        || !sim.world.set_command_block(pos, id, meta, attributes)
    {
        return CommandOutput::error("Could not set the block");
    }
    CommandOutput::say(msg.text(
        "command.commands.setblock.success",
        "Changed the block at %s, %s, %s",
        &[&x, &y, &z],
    ))
}

fn command_block_pos([x, y, z]: [&str; 3], sim: &Sim) -> Option<BlockPos> {
    let p = sim.player.position;
    Some(BlockPos {
        x: integer_coordinate(x, p.x, true)?,
        y: integer_coordinate(y, p.y, true)?,
        z: integer_coordinate(z, p.z, false)?,
    })
}

fn command_block(input: &str, sim: &Sim) -> Option<(u16, u8)> {
    let block = command_block_argument(input, sim)?;
    Some((block.id, block.metadata as u8))
}

fn command_block_argument(input: &str, sim: &Sim) -> Option<CommandBlock> {
    let (input, data) = match input.find('{') {
        Some(start) => {
            let (block, text) = input.split_at(start);
            (block, bta_core::nbt::parse_snbt_compound(text)?)
        }
        None => (input, Default::default()),
    };
    let (name, meta) = block_or_item_argument(input)?;
    let id = if matches_namespace("minecraft:block/air", name) {
        0
    } else {
        sim.registry
            .blocks
            .iter()
            .find(|b| matches_namespace(&b.namespace_id, name))?
            .id
    };
    Some(CommandBlock {
        id,
        metadata: meta,
        data,
    })
}

fn set_world_spawn(args: &[&str], sim: &mut Sim, msg: Messages<'_>) -> CommandOutput {
    let [x, y, z] = args else {
        return CommandOutput::error("Usage: /setworldspawn <x> <y> <z>");
    };
    let Some(pos @ BlockPos { x, y, z }) = command_block_pos([x, y, z], sim) else {
        return CommandOutput::error("Invalid block position");
    };
    sim.set_world_spawn_position(pos);
    CommandOutput::say(msg.text(
        "command.commands.setspawn.success",
        "Set world spawn point to %s, %s, %s",
        &[&x, &y, &z],
    ))
}

fn fill_command(args: &[&str], sim: &mut Sim, msg: Messages<'_>) -> CommandOutput {
    let [x, y, z, x2, y2, z2, input, rest @ ..] = args else {
        return CommandOutput::error("Usage: /fill <first> <second> <block> [mode]");
    };
    let (Some(from), Some(to)) = (
        command_block_pos([x, y, z], sim),
        command_block_pos([x2, y2, z2], sim),
    ) else {
        return CommandOutput::error("Invalid block position");
    };
    let Some(block) = command_block_argument(input, sim) else {
        return CommandOutput::error("Invalid block");
    };
    let mode = match rest {
        [] | ["replace"] => FillMode::Replace,
        ["replace", filter] => {
            let Some(filter) = command_block_argument(filter, sim) else {
                return CommandOutput::error("Invalid block filter");
            };
            FillMode::Filter(filter)
        }
        ["keep"] => FillMode::Filter(CommandBlock {
            id: 0,
            metadata: 0,
            data: Default::default(),
        }),
        ["hollow"] => FillMode::Hollow,
        ["outline"] => FillMode::Outline,
        ["destroy"] => FillMode::Destroy,
        _ => return CommandOutput::error("Invalid fill mode"),
    };
    match sim.fill_blocks(from, to, block, mode) {
        Ok(1) => CommandOutput::say(msg.text(
            "command.commands.fill.success_single",
            "Filled %s block",
            &[&1],
        )),
        Ok(n) => CommandOutput::say(msg.text(
            "command.commands.fill.success_multiple",
            "Filled %s blocks",
            &[&n],
        )),
        Err(e) => CommandOutput::error(e),
    }
}

fn testfor_block(args: &[&str], sim: &mut Sim, msg: Messages<'_>) -> CommandOutput {
    let matches = match args {
        [name, x, y, z] => {
            let (Some(block), Some(pos)) = (
                command_block_argument(name, sim),
                command_block_pos([x, y, z], sim),
            ) else {
                return CommandOutput::error("Invalid block or position");
            };
            if sim.world.ensure_chunk(pos.chunk()).is_err() {
                return CommandOutput::error("Could not load chunk");
            }
            // The Java literal path compares the tag objects by identity.
            block.matches_state(sim.world.block(pos), sim.world.meta(pos)) && block.data.is_empty()
        }
        [x, y, z, x2, y2, z2] => {
            let (Some(a), Some(b)) = (
                command_block_pos([x, y, z], sim),
                command_block_pos([x2, y2, z2], sim),
            ) else {
                return CommandOutput::error("Invalid block position");
            };
            if sim.world.ensure_chunks([a.chunk(), b.chunk()]).is_err() {
                return CommandOutput::error("Could not load chunks");
            }
            sim.world.command_blocks_equal(a, b)
        }
        _ => return CommandOutput::error("Usage: /testfor block <block|position> <position>"),
    };
    CommandOutput::say(if matches {
        msg.text(
            "command.commands.testfor.block.success",
            "The two blocks are equal",
            &[],
        )
    } else {
        msg.text(
            "command.commands.testfor.block.failure",
            "The two blocks are not equal",
            &[],
        )
    })
}

fn biome_command(args: &[&str], sim: &mut Sim, msg: Messages<'_>) -> CommandOutput {
    if let ["set", name] = args {
        let Some(biome) = sim
            .registry
            .biomes
            .iter()
            .find(|def| matches_key(&def.registry_key, name))
        else {
            return CommandOutput::error("Invalid biome ID");
        };
        let key = biome.registry_key.clone();
        let message = biome.translation_key.clone();
        let pos = BlockPos::from_coords(sim.player.position.to_array());
        return if sim.world.set_command_chunk_biome(pos.chunk(), &key) {
            CommandOutput::say(message)
        } else {
            CommandOutput::error("Could not set chunk biome")
        };
    }
    let ["get", x, y, z] = args else {
        return CommandOutput::error("Usage: /biome <set|get>");
    };
    let Some(pos @ BlockPos { x, y, z }) = command_block_pos([x, y, z], sim) else {
        return CommandOutput::error("Invalid block position");
    };
    match sim.world.command_biome_at(pos) {
        Some(key) => CommandOutput::say(msg.text(
            "command.commands.biome.get.success",
            "The biome at position %s, %s, %s is %s",
            &[&x, &y, &z, &key],
        )),
        None => CommandOutput::error("No biome at this position"),
    }
}

fn command_arguments(text: &str) -> Option<Vec<&str>> {
    let mut arguments = Vec::new();
    let mut open = Vec::new();
    let mut quote = None;
    let mut escaped = false;
    let mut start = 0;
    for (index, c) in text.char_indices() {
        if let Some(delimiter) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == delimiter {
                quote = None;
            }
        } else {
            match c {
                '"' | '\'' => quote = Some(c),
                '[' => open.push(']'),
                '{' => open.push('}'),
                ']' | '}' if open.pop() != Some(c) => return None,
                ' ' if open.is_empty() => {
                    if start == index {
                        return None;
                    }
                    arguments.push(&text[start..index]);
                    start = index + 1;
                }
                c if c.is_whitespace() && open.is_empty() => return None,
                _ => {}
            }
        }
    }
    if start == text.len() || !open.is_empty() || quote.is_some() {
        return None;
    }
    arguments.push(&text[start..]);
    Some(arguments)
}

fn targets_local_player(target: &str, player: &str) -> bool {
    matches!(target, "@s" | "@p" | "@a" | "@r") || unquoted_token(target) == player
}

fn clear_command(args: &[&str], player: &str, sim: &mut Sim, msg: Messages<'_>) -> CommandOutput {
    let filter = match args {
        [] => None,
        [target] if targets_local_player(target, player) => None,
        [target, item] if targets_local_player(target, player) => {
            let Some(stack) = item_argument(sim, item) else {
                return CommandOutput::error("Invalid item");
            };
            Some(stack)
        }
        [_] | [_, _] => return CommandOutput::error("No matching player"),
        _ => return CommandOutput::error("Usage: /clear [player] [item]"),
    };
    let slots = sim.clear_inventory(filter);
    match slots {
        0 => CommandOutput::error(msg.text(
            "command.commands.clear.exception_failure",
            "No items were cleared",
            &[],
        )),
        1 => CommandOutput::say(msg.text(
            "command.commands.clear.success_single_item_single_entity",
            "%s item slot cleared",
            &[&slots],
        )),
        _ => CommandOutput::say(msg.text(
            "command.commands.clear.success_multiple_items_single_entity",
            "%s item slots cleared",
            &[&slots],
        )),
    }
}

fn give_command(args: &[&str], player: &str, sim: &mut Sim, msg: Messages<'_>) -> CommandOutput {
    let (target, item, amount) = match args {
        [target, item] => (*target, *item, 1),
        [target, item, count] => {
            let amount = count
                .parse::<u16>()
                .ok()
                .filter(|value| !count.starts_with('+') && (1..=6400).contains(value));
            let Some(amount) = amount else {
                return CommandOutput::error("Expected an amount from 1 to 6400");
            };
            (*target, *item, amount)
        }
        _ => return CommandOutput::error("Usage: /give <player> <item> [amount]"),
    };
    if !targets_local_player(target, player) {
        return CommandOutput::error("No matching player");
    }
    let Some(item) = item_argument(sim, item) else {
        return CommandOutput::error("Invalid item");
    };
    let mut left = amount;
    while left > 0 {
        let count = left.min(64);
        let rest = sim
            .inventory
            .insert(ItemStack { count, ..item }, &sim.registry);
        if rest > 0 {
            crate::gui::menu::drop_stack(
                sim,
                ItemStack {
                    count: rest,
                    ..item
                },
            );
        }
        left -= count;
    }
    let name = sim
        .registry
        .items
        .iter()
        .find(|def| def.id == item.id)
        .map_or("item", |def| def.namespace_id.as_str());
    CommandOutput::say(
        msg.text(
            "command.commands.give.success_single_entity",
            "Gave %s %s * [%s§r]",
            &[
                &format!("§+{player}§-"),
                &amount,
                &msg.0
                    .map_or_else(|| name.to_string(), |a| crate::gui::stack_name(a, item)),
            ],
        ),
    )
}

fn spawn_command(args: &[&str], player: &str, sim: &mut Sim, msg: Messages<'_>) -> CommandOutput {
    let BlockPos { x, y, z } = sim.world_spawn_position();
    if args == ["get"] {
        return CommandOutput::say(msg.text(
            "command.commands.spawn.get",
            "The world's spawn point is located at %s, %s, %s",
            &[&x, &y, &z],
        ));
    }
    if !args.is_empty() && !matches!(args, [target] if targets_local_player(target, player)) {
        return CommandOutput::error("Usage: /spawn [get|player]");
    }
    if sim.world.generator.world_type.is_nether() {
        return CommandOutput::error("Cross-dimension spawn teleport is unavailable");
    }
    let Some(position) = sim.world_spawn_teleport_position() else {
        return CommandOutput::error("Could not load world spawn");
    };
    CommandOutput {
        lines: vec![msg.text(
            "command.commands.spawn.success",
            "Teleported yourself to the world's spawn point",
            &[],
        )],
        effect: None,
        commands: vec![InputCommand::Teleport(position)],
    }
}

fn ordinary_command(command: &str) -> bool {
    matches!(command, "help" | "message" | "msg" | "whisper" | "tell")
}

const PUBLIC_HELP: [&str; 5] = [
    "/message <targets> <message>",
    "/msg -> message",
    "/whisper -> message",
    "/tell -> message",
    "/help [<command>]",
];

const RULE_ARGUMENTS: &[(&str, &str)] = &[
    ("allowSleeping", "value"),
    ("allowSprinting", "value"),
    ("doDaylightCycle", "value"),
    ("doExplosionGriefing", "value"),
    ("doFireBurn", "value"),
    ("doInstantHealing", "value"),
    ("doLightningBurn", "value"),
    ("doMobGriefing", "value"),
    ("doNightmares", "value"),
    ("doSeasonalGrowth", "value"),
    ("doWeatherCycle", "value"),
    ("dwarfMode", "value"),
    ("fireSpread", "value"),
    ("itemDespawnDelay", "seconds"),
    ("keepInventory", "value"),
    ("playerItemDespawnDelay", "seconds"),
    ("randomTickSpeed", "value"),
    ("treecapitator", "value"),
];

const SELECTORS: [&str; 5] = ["@a", "@e", "@p", "@r", "@s"];
const BOOL_VALUES: [&str; 2] = ["false", "true"];
const FIRE_SPREAD_VALUES: [&str; 3] = ["all", "foliage", "none"];
const FILL_MODES: [&str; 5] = ["destroy", "hollow", "keep", "outline", "replace"];
const CLONE_FILTERS: [&str; 3] = ["filtered", "masked", "replace"];
const CLONE_MOVE_MODES: [&str; 3] = ["force", "move", "normal"];
const DAMAGE_TYPES: [&str; 6] = [
    "damagetype.blast",
    "damagetype.combat",
    "damagetype.drown",
    "damagetype.fall",
    "damagetype.fire",
    "damagetype.generic",
];
const DIMENSIONS: [&str; 3] = ["drift", "nether", "overworld"];
// CommandHelper.init registers WorldFeature simple names without the prefix.
const WORLD_FEATURES: [&str; 53] = [
    "Algae",
    "Cactus",
    "CherryTreeFancy",
    "Clay",
    "DeadBush",
    "Dungeon",
    "Fire",
    "Flowers",
    "Glowstone",
    "GrassPatch",
    "HangingDungeonBasalt",
    "HangingDungeonGloomstone",
    "HangingDungeonNetherrack",
    "HangingDungeonSlate",
    "Labyrinth",
    "Lake",
    "Liquid",
    "Meadow",
    "MudPatch",
    "NetherSpring",
    "Ore",
    "Permaice",
    "Pumice",
    "Pumpkin",
    "RichScorchedDirt",
    "SpinifexPatch",
    "Sponge",
    "SpoonerTree",
    "SpoonerTreeBamboo",
    "SpoonerTreeCone",
    "SpoonerTreeMangrove",
    "SpoonerTreeNormal",
    "SpoonerTreePalm",
    "SpoonerTreeProcedural",
    "SpoonerTreeRainforest",
    "SpoonerTreeRound",
    "SpoonerTreeStick",
    "SugarCane",
    "SugarCaneTall",
    "TallGrass",
    "Tree",
    "TreeCaatinga",
    "TreeCherry",
    "TreeEucalyptus",
    "TreeFancy",
    "TreeFancyRainforest",
    "TreePalm",
    "TreeShapeSwamp",
    "TreeShrub",
    "TreeTaigaBushy",
    "TreeTaigaTall",
    "TreeTall",
    "TreeThorn",
];

fn ascii_prefix(candidate: &str, partial: &str) -> bool {
    candidate
        .get(..partial.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(partial))
}

fn prefix_matches(candidate: &str, partial: &str) -> bool {
    ascii_prefix(candidate, partial) && candidate != partial
}

// CommandHelper.getStringToSuggest: full id, then the segment after ':' or '.'.
fn namespaced_suggestion<'a>(full: &'a str, partial: &str) -> Option<&'a str> {
    if ascii_prefix(full, partial) {
        return Some(full);
    }
    let short = if let Some((_, short)) = full.split_once(':') {
        short
    } else {
        full.split_once('.')?.1
    };
    ascii_prefix(short, partial).then_some(short)
}

fn is_clone_coord(token: &str) -> bool {
    integer_coordinate(token, 0.0, false).is_some()
}

fn clone_argument_suggestions(line: &str, parts: &[&str], sim: Option<&Sim>) -> Vec<String> {
    let ["clone", rest @ ..] = parts else {
        return Vec::new();
    };
    let Some((partial, mut args)) = rest.split_last() else {
        return Vec::new();
    };
    if args.is_empty() {
        return complete_partial(line, partial, ["from"]);
    }
    if args[0] == "from" {
        if args.len() == 1 {
            return complete_partial(line, partial, DIMENSIONS);
        }
        args = &args[2..];
    }
    if args.len() < 6 {
        return Vec::new();
    }
    if !args[..6].iter().copied().all(is_clone_coord) {
        return Vec::new();
    }
    args = &args[6..];
    if args.is_empty() {
        return complete_partial(line, partial, ["to"]);
    }
    if args[0] == "to" {
        if args.len() == 1 {
            return complete_partial(line, partial, DIMENSIONS);
        }
        args = &args[2..];
    }
    if args.len() < 3 {
        return Vec::new();
    }
    if !args[..3].iter().copied().all(is_clone_coord) {
        return Vec::new();
    }
    match &args[3..] {
        [] => complete_partial(line, partial, CLONE_FILTERS),
        ["replace" | "masked"] => complete_partial(line, partial, CLONE_MOVE_MODES),
        ["filtered"] => block_id_suggestions(line, partial, sim),
        ["filtered", _] => complete_partial(line, partial, CLONE_MOVE_MODES),
        _ => Vec::new(),
    }
}

fn block_id_suggestions(line: &str, partial: &str, sim: Option<&Sim>) -> Vec<String> {
    sim.map_or_else(Vec::new, |sim| {
        complete_namespaced(
            line,
            partial,
            sim.registry
                .blocks
                .iter()
                .map(|def| def.namespace_id.as_str()),
        )
    })
}

fn complete_partial(
    line: &str,
    partial: &str,
    options: impl IntoIterator<Item = impl AsRef<str>>,
) -> Vec<String> {
    let head = line.rsplit_once(' ').map_or(line, |(head, _)| head);
    let mut names: Vec<String> = options
        .into_iter()
        .filter(|option| prefix_matches(option.as_ref(), partial))
        .map(|option| format!("{head} {}", option.as_ref()))
        .collect();
    names.sort();
    names.dedup();
    names
}

fn complete_namespaced<'a>(
    line: &str,
    partial: &str,
    ids: impl IntoIterator<Item = &'a str>,
) -> Vec<String> {
    let head = line.rsplit_once(' ').map_or(line, |(head, _)| head);
    let mut names: Vec<String> = ids
        .into_iter()
        .filter_map(|id| namespaced_suggestion(id, partial))
        .filter(|id| *id != partial)
        .map(|id| format!("{head} {id}"))
        .collect();
    names.sort();
    names.dedup();
    names
}

fn game_rule_values(name: &str) -> &'static [&'static str] {
    match name {
        "fireSpread" => &FIRE_SPREAD_VALUES,
        "randomTickSpeed" | "itemDespawnDelay" | "playerItemDespawnDelay" => &[],
        _ if RULE_ARGUMENTS.iter().any(|&(key, _)| key == name) => &BOOL_VALUES,
        _ => &[],
    }
}

fn entity_id_suggestions(line: &str, partial: &str) -> Vec<String> {
    complete_namespaced(line, partial, mobspawning::ENTITIES)
}

fn admin_help() -> Vec<String> {
    let mut lines = [
        "/achievement (grant|revoke)",
        "/clear [<players>]",
        "/kill [<entities>]",
        "/seed",
        "/setblock <position> <block>",
        "/summon <entity> [<position>]",
        "/teleport (<dimension>|<position>|<entity>)",
        "/tp -> teleport",
    ]
    .map(str::to_owned)
    .to_vec();
    lines.extend(PUBLIC_HELP[..4].iter().map(|line| (*line).to_owned()));
    lines.extend(
        [
            "/setworldspawn <position>",
            "/setspawn -> setworldspawn",
            "/time (query|set|add)",
            "/gamemode <gamemode> [<targets>]",
            "/weather (clear|<weather>)",
            "/w -> weather",
            "/spawn [<players>|get]",
            "/place <feature> <position>",
            "/generate -> place",
            "/gen -> place",
            PUBLIC_HELP[4],
            "/chunk reset <position>",
            "/give <target> <item> [<amount>]",
        ]
        .map(str::to_owned),
    );
    let rules = RULE_ARGUMENTS
        .iter()
        .map(|&(name, _)| name)
        .collect::<Vec<_>>();
    lines.push(format!("/gamerule ({})", rules.join("|")));
    lines.extend(
        [
            "/gr -> gamerule",
            "/fill <first> <second> <block> [replace|hollow|outline|keep|destroy]",
            "/clone (<begin>|from)",
            "/biome (set|get|locate)",
            "/say <message>",
            "/tellraw <targets> <message>",
            "/testfor (entity|block)",
            "/damage <entities> <type> <amount>",
            "/heal <entities> <amount>",
            "/mobspawning (list|set|passive|hostile)",
            "/playsound <soundId> <type> [<position>|<target>]",
            "/particle <particleId> [<position>|<target>]",
            "/structure (save|load)",
        ]
        .map(str::to_owned),
    );
    lines
}

fn help_command(query: &str, admin: bool) -> CommandOutput {
    let query = query.trim();
    let command = query.split(' ').next().unwrap_or_default();
    if query.is_empty() {
        let lines = if admin {
            admin_help()
        } else {
            PUBLIC_HELP.map(str::to_owned).to_vec()
        };
        return CommandOutput {
            lines,
            effect: None,
            commands: Vec::new(),
        };
    }
    if !admin && !ordinary_command(command) {
        return CommandOutput::error("Unknown command or insufficient permissions");
    }
    let suggestions: &[&str] = match query {
        "seed" => &[],
        "time" => &[
            "/time query (daytime|gametime|day)",
            "/time set (<time>|day|noon|night|midnight|<season>)",
            "/time add <time>",
        ],
        "time set" => &[
            "/time set <time>",
            "/time set day",
            "/time set noon",
            "/time set night",
            "/time set midnight",
            "/time set <season> [<day>]",
        ],
        "weather" => &["/weather clear", "/weather <weather> [<duration>]"],
        "gamerule" => {
            return CommandOutput {
                lines: RULE_ARGUMENTS
                    .iter()
                    .map(|&(name, argument)| format!("/gamerule {name} [<{argument}>]"))
                    .collect(),
                effect: None,
                commands: Vec::new(),
            };
        }
        "give" => &["/give <target> <item> [<amount>]"],
        "setblock" => &["/setblock <position> <block>"],
        "fill" => &["/fill <first> <second> <block> [replace|hollow|outline|keep|destroy]"],
        "spawn" => &["/spawn [<players>]", "/spawn [get]"],
        "biome" => &[
            "/biome set <biome>",
            "/biome get <position>",
            "/biome locate <biome>",
        ],
        command => {
            if let Some((_, syntax)) = COMMANDS.iter().find(|&(name, _)| *name == command) {
                return CommandOutput::say(*syntax);
            }
            return CommandOutput::error("Unknown command or insufficient permissions");
        }
    };
    CommandOutput {
        lines: suggestions.iter().map(|s| (*s).to_owned()).collect(),
        effect: None,
        commands: Vec::new(),
    }
}

fn achievement_command(
    rest: &str,
    player: &str,
    sim: &mut Sim,
    msg: Messages<'_>,
) -> CommandOutput {
    let Some(args) = command_arguments(rest) else {
        return CommandOutput::error("Usage: /achievement <grant|revoke> <achievement|*>");
    };
    let (grant, name, surplus) = match args.as_slice() {
        ["grant", name, surplus @ ..] => (true, *name, surplus),
        ["revoke", name, surplus @ ..] => (false, *name, surplus),
        _ => return CommandOutput::error("Usage: /achievement <grant|revoke> <achievement|*>"),
    };
    let target = format!("§+{player}§-");
    let bad_suffix = || {
        let at = rest.len() - surplus.join(" ").len();
        let cursor = "achievement ".len() + rest[..at].encode_utf16().count();
        let mut context: Vec<_> = rest[..at].chars().rev().take(10).collect();
        context.reverse();
        let context: String = context.into_iter().collect();
        CommandOutput::error(format!(
            "Incorrect argument for command at position {cursor}: ...{context}<--[HERE]"
        ))
    };
    if name == "*" {
        if !surplus.is_empty() {
            return bad_suffix();
        }
        sim.command_achievement(None, grant);
        return CommandOutput::say(if grant {
            msg.text(
                "command.commands.achievement.grant.all.success_single_entity",
                "Granted all achievements to %s",
                &[&target],
            )
        } else {
            msg.text(
                "command.commands.achievement.revoke.all.success_single_entity",
                "Revoked all achievements from %s",
                &[&target],
            )
        });
    }
    let Some(def) = sim
        .registry
        .achievements
        .iter()
        .find(|def| matches_key(&def.name_key, unquoted_token(name)))
    else {
        return CommandOutput::error("Invalid achievement ID");
    };
    if !surplus.is_empty() {
        return bad_suffix();
    }
    let key = def.key.clone();
    let label = msg.text(&def.name_key, &def.name_key, &[]);
    if !sim.command_achievement(Some(&key), grant) {
        return CommandOutput::error("Player already has achievement");
    }
    CommandOutput::say(if grant {
        msg.text(
            "command.commands.achievement.grant.success_single_entity",
            "Granted achievement §5[%s]§r to %s",
            &[&label.trim(), &target],
        )
    } else {
        msg.text(
            "command.commands.achievement.revoke.success_single_entity",
            "Revoked achievement §5[%s]§r from %s",
            &[&label.trim(), &target],
        )
    })
}

pub(crate) fn execute_in_world(
    line: &str,
    player: &str,
    sim: &mut Sim,
    admin: bool,
    assets: &bta_assets::PreparedAssets,
) -> CommandOutput {
    let msg = Messages(Some(assets));
    if let Some(cmd) = line.strip_prefix('/') {
        let (command, rest) = cmd.split_once(' ').unwrap_or((cmd, ""));
        if let Some(error) = root_error(cmd, admin) {
            return error;
        }
        if command == "help" {
            return help_command(rest, admin);
        }
        if command == "achievement" {
            return achievement_command(rest, player, sim, msg);
        }
    }
    run(line, player, sim, msg)
}

/// Run one chat line. Plain text (no `/`) is echoed as a `<player>` message.
#[cfg(test)]
fn execute(line: &str, player: &str, sim: &mut Sim) -> CommandOutput {
    if let Some(error) = line.strip_prefix('/').and_then(|cmd| root_error(cmd, true)) {
        return error;
    }
    run(line, player, sim, Messages(None))
}

fn run(line: &str, player: &str, sim: &mut Sim, msg: Messages<'_>) -> CommandOutput {
    let Some(cmd) = line.strip_prefix('/') else {
        return CommandOutput::say(format!("<{player}> {}", line.trim()));
    };
    if let Some(message) = cmd.strip_prefix("say ")
        && !message.is_empty()
    {
        return CommandOutput::say(format!("[{player}§r] {message}"));
    }
    if let Some((head, rest)) = cmd.split_once(' ')
        && matches!(head, "message" | "msg" | "tell" | "whisper" | "tellraw")
    {
        let Some((target, message)) = rest.split_once(' ').filter(|(_, m)| !m.is_empty()) else {
            return CommandOutput::error("Expected a target and message");
        };
        if !targets_local_player(target, player) {
            return CommandOutput::error("No matching player");
        }
        if head == "tellraw" {
            return CommandOutput::say(message);
        }
        return CommandOutput {
            lines: vec![
                format!(
                    "§8§o{}",
                    msg.text(
                        "command.commands.message.outgoing",
                        "You whisper to %s: %s",
                        &[&player, &message]
                    )
                ),
                format!(
                    "§8§o{}",
                    msg.text(
                        "command.commands.message.incoming",
                        "%s whispers to you: %s",
                        &[&player, &message]
                    )
                ),
            ],
            effect: None,
            commands: Vec::new(),
        };
    }
    if cmd == "chunk" || cmd.starts_with("chunk ") {
        return chunk::execute(&cmd.split(' ').skip(1).collect::<Vec<_>>(), sim, msg);
    }
    let Some(args) = command_arguments(cmd) else {
        return CommandOutput::error("Invalid command arguments");
    };
    match args[0] {
        "kill" => {
            match &args[1..] {
                [] => {}
                [target] if targets_local_player(target, player) => {}
                _ => {
                    return CommandOutput::error(msg.text(
                        "command.commands.kill.exception_failure",
                        "No entity was killed",
                        &[],
                    ));
                }
            }
            sim.execute_command("kill");
            CommandOutput::say(msg.text(
                "command.commands.kill.single_entity",
                "Killed %s",
                &[&format!("§+{player}§-")],
            ))
        }
        "gamerule" | "gr" if matches!(args.len(), 2 | 3) => {
            let name = args[1];
            if !RULE_ARGUMENTS.iter().any(|&(key, _)| key == name) {
                return CommandOutput::error("Unknown game rule");
            }
            let value = args.get(2).copied();
            match sim.command_game_rule_value(name, value) {
                Ok(shown) => CommandOutput::say(if value.is_some() {
                    msg.text(
                        "command.commands.gamerule.set",
                        "Set game rule %s to %s",
                        &[&name, &shown],
                    )
                } else {
                    msg.text(
                        "command.commands.gamerule.get",
                        "Game rule %s is set to %s",
                        &[&name, &shown],
                    )
                }),
                Err(error) => CommandOutput::error(error),
            }
        }
        "summon" => match sim.command_summon(args[1], &args[2..]) {
            Ok((_, Some(n))) => CommandOutput::say(msg.text(
                "command.commands.summon.success_multiple_entities",
                "Summoned %s entities",
                &[&n],
            )),
            Ok((key, None)) => {
                let (lang, fallback) = Sim::summon_name(key);
                let name = msg.text(lang, fallback, &[]);
                CommandOutput::say(msg.text(
                    "command.commands.summon.success_single_entity",
                    "Summoned %s",
                    &[&format!("§+{name}§-")],
                ))
            }
            Err("Invalid entity ID") => CommandOutput::error(msg.text(
                "command.argument_types.entity_summon.invalid_entity",
                "Invalid entity ID",
                &[],
            )),
            Err("Expected an amount from 1 to 255") => {
                let count = args[5];
                let cursor = cmd.len() - count.len();
                let number = &count[..count.find(|c| !numeric_char(c)).unwrap_or(count.len())];
                let reason = match number.parse::<i32>() {
                    _ if number.is_empty() => "Expected integer".into(),
                    Ok(n) if n < 1 => format!("Integer must not be less than 1, found {n}"),
                    Ok(n) if n > 255 => format!("Integer must not be more than 255, found {n}"),
                    Ok(_) => {
                        return syntax_error(
                            cmd,
                            cursor + number.len(),
                            "Expected whitespace to end one argument, but found trailing data",
                        );
                    }
                    Err(_) => format!("Invalid integer '{number}'"),
                };
                syntax_error(cmd, cursor, &reason)
            }
            Err(err) => CommandOutput::error(err),
        },
        "gamerule" | "gr" | "place" | "gen" | "generate" => CommandOutput {
            lines: sim.execute_command(cmd),
            effect: None,
            commands: vec![],
        },
        "help" => help_command(cmd.split_once(' ').map_or("", |(_, query)| query), true),
        "seed" if args.len() == 1 => {
            let seed = sim.world.generator.seed;
            let mut out = CommandOutput::say(msg.text(
                "command.commands.seed.success",
                "Seed: §5[%s]§r",
                &[&seed],
            ));
            out.effect = Some(CommandEffect::CopySeed(seed));
            out
        }

        "clone" => clone_blocks::execute(&args[1..], sim, msg),
        "mobspawning" => mobspawning::execute(&args[1..], sim, msg),
        "particle" => particle::execute(&args[1..], player, sim, msg),
        "playsound" => sound::execute(&args[1..], player, sim, msg),
        "clear" => clear_command(&args[1..], player, sim, msg),
        "fill" => fill_command(&args[1..], sim, msg),
        "biome" => biome_command(&args[1..], sim, msg),
        "testfor" if args.get(1) == Some(&"block") => testfor_block(&args[2..], sim, msg),
        "heal" => {
            let [_, target, amount] = args.as_slice() else {
                return CommandOutput::error("Usage: /heal <entity> <amount>");
            };
            let Ok(amount) = amount.parse::<i32>() else {
                return CommandOutput::error("Invalid amount");
            };
            let selector = if targets_local_player(target, player) {
                "@s"
            } else {
                target
            };
            let Some(count) = sim.command_heal(selector, amount) else {
                return CommandOutput::error("Usage: /heal <entity> <amount>");
            };
            CommandOutput::say(if count == 1 {
                msg.text(
                    "command.commands.heal.success_single",
                    "Healed %s entity",
                    &[&1],
                )
            } else {
                msg.text(
                    "command.commands.heal.success_multiple",
                    "Healed %s entities",
                    &[&count],
                )
            })
        }
        "say" => CommandOutput::error("Usage: /say <message>"),
        "setblock" => setblock_command(&args[1..], sim, msg),
        "setworldspawn" | "setspawn" => set_world_spawn(&args[1..], sim, msg),
        "spawn" => spawn_command(&args[1..], player, sim, msg),
        "time" => time_command(&args[1..], sim, msg),
        "gamemode" => {
            let mode = match args.as_slice() {
                [_, mode] => *mode,
                [_, mode, target] if targets_local_player(target, player) => *mode,
                _ => return CommandOutput::error("Usage: /gamemode <mode> [players]"),
            };
            let Some(mode) = bta_world::Gamemode::from_argument(mode) else {
                return CommandOutput::error(msg.text(
                    "command.argument_types.game_mode.invalid_game_mode",
                    "Invalid game mode",
                    &[],
                ));
            };
            let label = msg.text(
                &format!("{}.name", mode.language_key()),
                &format!("{mode:?}"),
                &[],
            );
            CommandOutput {
                lines: vec![msg.text(
                    "command.commands.gamemode.success_self",
                    "Set own game mode to %s",
                    &[&label],
                )],
                commands: vec![InputCommand::SetGamemode(mode)],
                effect: None,
            }
        }
        "tp" | "teleport" => {
            if let Some(result) = dimension::execute(&args[1..], player, sim, msg) {
                return result;
            }
            let position = match &args[1..] {
                [source, target]
                    if targets_local_player(source, player)
                        && *target != "@a"
                        && targets_local_player(target, player) =>
                {
                    return CommandOutput {
                        lines: vec![msg.text(
                            "command.commands.teleport.entity.success_single_entity",
                            "Teleported %s to %s",
                            &[&format!("§+{player}§-"), &format!("§+{player}§-")],
                        )],
                        effect: None,
                        commands: vec![InputCommand::Teleport(sim.player.position.to_array())],
                    };
                }
                [source, xyz @ ..] if xyz.len() == 3 && targets_local_player(source, player) => xyz,
                xyz => xyz,
            };
            let Some(xyz) = sim.command_vector(position) else {
                return CommandOutput::error("Usage: /tp [entity] <x> <y> <z>");
            };
            CommandOutput {
                lines: vec![msg.text(
                    "command.commands.teleport.location.success_single_entity",
                    "Teleported %s to %s, %s, %s",
                    &[
                        &format!("§+{player}§-"),
                        &format!("{:?}", xyz[0]),
                        &format!("{:?}", xyz[1]),
                        &format!("{:?}", xyz[2]),
                    ],
                )],
                effect: None,
                commands: vec![InputCommand::Teleport(xyz)],
            }
        }
        "weather" | "w" => weather_command(&args[1..], sim, msg),
        "give" => give_command(&args[1..], player, sim, msg),
        other => CommandOutput::error(format!("Unknown command '{other}'. Try /help")),
    }
}

/// Tab completion for the current chat text: returns the completed line, cycling
/// through matches with `index`.
#[cfg(test)]
pub(crate) fn complete(line: &str, index: isize, sim: Option<&Sim>) -> Option<String> {
    let candidates = completions(line, sim);
    let index = index.rem_euclid(candidates.len().max(1) as isize);
    candidates.into_iter().nth(index as usize)
}

fn has_admin(sim: Option<&Sim>) -> bool {
    sim.and_then(|s| s.world.storage.as_ref())
        .is_none_or(|s| s.level.cheats_enabled)
}

fn known_root(root: &str, admin: bool) -> bool {
    ROOTS.contains(&root) && (admin || ordinary_command(root))
}

// ScreenChat parses with the slash in the reader, unlike submitted commands.
pub(crate) fn input_style(input: &str, sim: Option<&Sim>) -> Option<(usize, char)> {
    let cmd = input.strip_prefix('/')?;
    let (root, rest) = cmd.split_once(' ').unwrap_or((cmd, ""));
    if !known_root(root, has_admin(sim)) {
        return Some((1, 'e'));
    }
    let start = root.len() + 2;
    let arg = rest.split(' ').next()?;
    if arg.is_empty() {
        return None;
    }
    let valid = match root {
        "summon" => mobspawning::ENTITIES.iter().any(|id| {
            id.eq_ignore_ascii_case(arg)
                || id
                    .strip_prefix("minecraft:")
                    .is_some_and(|short| short.eq_ignore_ascii_case(arg))
        }),
        "gamemode" => bta_world::Gamemode::from_argument(arg).is_some(),
        "say" => true,
        _ => {
            return literal_children(root)
                .filter(|names| !names.contains(&arg))
                .map(|_| (start, 'e'));
        }
    };
    Some((start, if valid { '3' } else { 'e' }))
}

pub(crate) fn unknown_input(input: &str, sim: Option<&Sim>) -> Option<String> {
    let root = input.strip_prefix('/')?.split(' ').next()?;
    if root.is_empty() || known_root(root, has_admin(sim)) {
        return None;
    }
    syntax("Unknown command", "/").lines.pop()
}

pub(crate) fn completions(line: &str, sim: Option<&Sim>) -> Vec<String> {
    let Some(cmd) = line.strip_prefix('/') else {
        return Vec::new();
    };
    let parts: Vec<&str> = cmd.split(' ').collect();
    let admin = has_admin(sim);
    if parts.len() > 1 && !known_root(parts[0], admin) {
        return Vec::new();
    }
    match parts.as_slice() {
        ["particle", partial] => particle::IDS
            .iter()
            .filter(|key| {
                key.to_ascii_lowercase()
                    .starts_with(&partial.to_ascii_lowercase())
            })
            .map(|key| format!("/particle {key}"))
            .collect(),
        ["playsound", _, partial] => complete_partial(
            line,
            partial,
            sound::CATEGORIES
                .into_iter()
                .map(|(key, _)| key.to_ascii_uppercase()),
        ),
        ["playsound", _, _, partial] => complete_partial(line, partial, SELECTORS),
        ["mobspawning", "hostile" | "passive", partial] | ["mobspawning", "set", _, partial] => {
            ["false", "true"]
                .into_iter()
                .filter(|s| s.starts_with(partial))
                .map(|v| format!("{} {v}", line.rsplit_once(' ').unwrap().0))
                .collect()
        }
        [partial] => {
            let prefix = partial.to_ascii_lowercase();
            ROOTS
                .iter()
                .filter(|&&name| {
                    (admin || ordinary_command(name))
                        && name.starts_with(&prefix)
                        && name != *partial
                })
                .map(|name| format!("/{name}"))
                .collect()
        }
        ["summon", partial] => entity_id_suggestions(line, partial),
        ["gamerule" | "gr", partial] => {
            complete_partial(line, partial, RULE_ARGUMENTS.iter().map(|&(name, _)| name))
        }
        ["gamerule" | "gr", rule, partial] => {
            complete_partial(line, partial, game_rule_values(rule))
        }
        ["mobspawning", "set", partial] => entity_id_suggestions(line, partial),
        ["gamemode", _, partial] | ["particle", _, partial] | ["testfor", "entity", partial] => {
            complete_partial(line, partial, SELECTORS)
        }
        ["damage", _, partial] => complete_namespaced(line, partial, DAMAGE_TYPES),
        ["place" | "gen" | "generate", partial] => complete_partial(line, partial, WORLD_FEATURES),
        ["clone", ..] => clone_argument_suggestions(line, parts.as_slice(), sim),
        ["fill", _, _, _, _, _, _, _, partial] => complete_partial(line, partial, FILL_MODES),
        ["achievement", "grant" | "revoke", partial] => {
            let mut names = complete_partial(line, partial, ["*"]);
            if let Some(sim) = sim {
                names.extend(complete_namespaced(
                    line,
                    partial,
                    sim.registry
                        .achievements
                        .iter()
                        .map(|def| def.name_key.as_str()),
                ));
                names.sort();
                names.dedup();
            }
            names
        }
        ["biome", "set" | "locate", partial] => sim.map_or_else(Vec::new, |sim| {
            complete_namespaced(
                line,
                partial,
                sim.registry
                    .biomes
                    .iter()
                    .map(|def| def.registry_key.as_str()),
            )
        }),
        ["setblock", _, _, _, partial]
        | ["fill", _, _, _, _, _, _, partial]
        | ["testfor", "block", partial]
        | ["fill", _, _, _, _, _, _, _, "replace", partial] => {
            block_id_suggestions(line, partial, sim)
        }
        [c, partial] => {
            let opts: Vec<String> = match *c {
                "clone" => vec!["from".into()],
                "gamemode" => ["survival", "creative", "hardcore", "adventure", "spectator"]
                    .map(String::from)
                    .to_vec(),
                "weather" | "w" => {
                    let prefix = partial.to_ascii_lowercase();
                    let mut names: Vec<_> = WEATHER_NAMES
                        .iter()
                        .filter_map(|(short, _)| {
                            let full = format!("weather.{short}");
                            if full.starts_with(&prefix) {
                                Some(full)
                            } else {
                                short.starts_with(&prefix).then(|| (*short).to_owned())
                            }
                        })
                        .map(|name| format!("/{c} {name}"))
                        .collect();
                    if "clear".starts_with(&prefix) {
                        names.push(format!("/{c} clear"));
                    }
                    names.sort();
                    return names;
                }
                "teleport" | "tp" => SELECTORS
                    .into_iter()
                    .chain(DIMENSIONS)
                    .map(String::from)
                    .collect(),
                "give" | "clear" | "kill" | "damage" | "heal" | "message" | "msg" | "whisper"
                | "tell" | "tellraw" => SELECTORS.map(String::from).to_vec(),
                "spawn" => ["@a", "@e", "@p", "@r", "@s", "get"]
                    .map(String::from)
                    .to_vec(),
                root => literal_children(root)
                    .unwrap_or_default()
                    .iter()
                    .map(|s| (*s).to_owned())
                    .collect(),
            };
            let mut v: Vec<String> = opts
                .into_iter()
                .filter(|o| o.starts_with(&partial.to_ascii_lowercase()) && o != partial)
                .map(|o| format!("/{c} {o}"))
                .collect();
            v.sort();
            v.dedup();
            v
        }
        ["time", mode @ ("set" | "add"), partial] => {
            let mut options = Vec::new();
            if *mode == "set" {
                options.extend(
                    DAY_TIMES
                        .iter()
                        .filter(|(name, _)| name.starts_with(partial))
                        .map(|(name, _)| format!("/time set {name}")),
                );
                if sim.is_none_or(seasons_cycle) {
                    options.extend(SEASONS.map(|name| format!("/time set {name}")));
                }
            }
            let split = partial.find(|c| !numeric_char(c)).unwrap_or(partial.len());
            let (number, suffix) = partial.split_at(split);
            if decimal(number).is_some() {
                options.extend(
                    ["d", "s", "t"]
                        .iter()
                        .filter(|unit| unit.starts_with(suffix))
                        .map(|unit| format!("/time {mode} {number}{unit}")),
                );
            }
            options.sort();
            options
        }
        ["time", "query", partial] => ["day", "daytime", "gametime"]
            .into_iter()
            .filter(|query| query.starts_with(partial))
            .map(|query| format!("/time query {query}"))
            .collect(),
        [command @ ("give" | "clear"), player, partial] => {
            let prefix = partial.to_ascii_lowercase();
            let mut names = Vec::new();
            if let Some(sim) = sim {
                for item in &sim.registry.items {
                    if item.namespace_id.starts_with(&prefix) {
                        names.push(format!("/{command} {player} {}", item.namespace_id));
                    } else if let Some(short) = item.namespace_id.strip_prefix("minecraft:")
                        && short.starts_with(&prefix)
                    {
                        names.push(format!("/{command} {player} {short}"));
                    }
                }
            }
            names.sort();
            names.dedup();
            names
        }
        _ => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bta_world::{World, WorldType};

    #[test]
    fn gamerule_tab_completion_matches_java() {
        let keys = [
            "/gamerule allowSleeping",
            "/gamerule allowSprinting",
            "/gamerule doDaylightCycle",
            "/gamerule doExplosionGriefing",
            "/gamerule doFireBurn",
            "/gamerule doInstantHealing",
            "/gamerule doLightningBurn",
            "/gamerule doMobGriefing",
            "/gamerule doNightmares",
            "/gamerule doSeasonalGrowth",
            "/gamerule doWeatherCycle",
            "/gamerule dwarfMode",
            "/gamerule fireSpread",
            "/gamerule itemDespawnDelay",
            "/gamerule keepInventory",
            "/gamerule playerItemDespawnDelay",
            "/gamerule randomTickSpeed",
            "/gamerule treecapitator",
        ];
        assert_eq!(completions("/gamerule ", None), keys);
        assert_eq!(
            completions("/gamerule do", None),
            [
                "/gamerule doDaylightCycle",
                "/gamerule doExplosionGriefing",
                "/gamerule doFireBurn",
                "/gamerule doInstantHealing",
                "/gamerule doLightningBurn",
                "/gamerule doMobGriefing",
                "/gamerule doNightmares",
                "/gamerule doSeasonalGrowth",
                "/gamerule doWeatherCycle",
            ]
        );
        assert_eq!(
            completions("/gamerule doD", None),
            ["/gamerule doDaylightCycle"]
        );
        assert_eq!(
            completions("/gr ", None),
            keys.map(|line| line.replacen("/gamerule", "/gr", 1))
        );
        assert_eq!(
            completions("/gamerule doDaylightCycle ", None),
            [
                "/gamerule doDaylightCycle false",
                "/gamerule doDaylightCycle true"
            ]
        );
        assert_eq!(
            completions("/gamerule keepInventory t", None),
            ["/gamerule keepInventory true"]
        );
        assert_eq!(
            completions("/gamerule fireSpread ", None),
            [
                "/gamerule fireSpread all",
                "/gamerule fireSpread foliage",
                "/gamerule fireSpread none",
            ]
        );
        assert_eq!(
            completions("/gr fireSpread F", None),
            ["/gr fireSpread foliage"]
        );
        assert!(completions("/gamerule randomTickSpeed ", None).is_empty());
        assert_eq!(
            complete("/gamerule ", 0, None).as_deref(),
            Some("/gamerule allowSleeping")
        );
        assert_eq!(
            complete("/gamerule ", 1, None).as_deref(),
            Some("/gamerule allowSprinting")
        );
        assert_eq!(
            complete("/gamerule do", 0, None).as_deref(),
            Some("/gamerule doDaylightCycle")
        );
        assert_eq!(
            completions("/mobspawning set ", None)
                .iter()
                .take(2)
                .cloned()
                .collect::<Vec<_>>(),
            [
                "/mobspawning set minecraft:arrow",
                "/mobspawning set minecraft:arrow_flaming"
            ]
        );
        assert_eq!(
            completions("/playsound random.click ", None),
            [
                "/playsound random.click CAVE_SOUNDS",
                "/playsound random.click ENTITY_SOUNDS",
                "/playsound random.click GUI_SOUNDS",
                "/playsound random.click MUSIC",
                "/playsound random.click WEATHER_SOUNDS",
                "/playsound random.click WORLD_SOUNDS",
            ]
        );
        assert_eq!(
            completions("/gamemode creative ", None),
            [
                "/gamemode creative @a",
                "/gamemode creative @e",
                "/gamemode creative @p",
                "/gamemode creative @r",
                "/gamemode creative @s",
            ]
        );
        assert_eq!(
            completions("/damage @s ", None),
            [
                "/damage @s damagetype.blast",
                "/damage @s damagetype.combat",
                "/damage @s damagetype.drown",
                "/damage @s damagetype.fall",
                "/damage @s damagetype.fire",
                "/damage @s damagetype.generic",
            ]
        );
        assert_eq!(completions("/place Ca", None), ["/place Cactus"]);
        assert_eq!(
            completions("/fill 0 0 0 1 1 1 block/stone ", None),
            [
                "/fill 0 0 0 1 1 1 block/stone destroy",
                "/fill 0 0 0 1 1 1 block/stone hollow",
                "/fill 0 0 0 1 1 1 block/stone keep",
                "/fill 0 0 0 1 1 1 block/stone outline",
                "/fill 0 0 0 1 1 1 block/stone replace",
            ]
        );
        assert_eq!(
            completions("/gamerule Do", None),
            [
                "/gamerule doDaylightCycle",
                "/gamerule doExplosionGriefing",
                "/gamerule doFireBurn",
                "/gamerule doInstantHealing",
                "/gamerule doLightningBurn",
                "/gamerule doMobGriefing",
                "/gamerule doNightmares",
                "/gamerule doSeasonalGrowth",
                "/gamerule doWeatherCycle",
            ]
        );
        assert_eq!(
            completions("/playsound random.click m", None),
            ["/playsound random.click MUSIC"]
        );
        assert_eq!(
            completions("/playsound random.click music", None),
            ["/playsound random.click MUSIC"]
        );
        assert!(completions("/playsound random.click MUSIC", None).is_empty());
        assert_eq!(
            completions("/particle flame @", None),
            [
                "/particle flame @a",
                "/particle flame @e",
                "/particle flame @p",
                "/particle flame @r",
                "/particle flame @s",
            ]
        );
        assert_eq!(completions("/damage @s b", None), ["/damage @s blast"]);
        assert_eq!(
            completions("/damage @s damagetype.b", None),
            ["/damage @s damagetype.blast"]
        );
        assert!(completions("/damage @s blast", None).is_empty());
        assert_eq!(completions("/summon PIG", None), ["/summon pig"]);
        assert_eq!(completions("/clone ", None), ["/clone from"]);
        assert_eq!(
            completions("/clone from ", None),
            [
                "/clone from drift",
                "/clone from nether",
                "/clone from overworld"
            ]
        );
        assert_eq!(
            completions("/clone 0 0 0 1 1 1 ", None),
            ["/clone 0 0 0 1 1 1 to"]
        );
        assert_eq!(
            completions("/clone 0 0 0 1 1 1 2 2 2 ", None),
            [
                "/clone 0 0 0 1 1 1 2 2 2 filtered",
                "/clone 0 0 0 1 1 1 2 2 2 masked",
                "/clone 0 0 0 1 1 1 2 2 2 replace",
            ]
        );
        assert_eq!(
            completions("/clone 0 0 0 1 1 1 2 2 2 replace ", None),
            [
                "/clone 0 0 0 1 1 1 2 2 2 replace force",
                "/clone 0 0 0 1 1 1 2 2 2 replace move",
                "/clone 0 0 0 1 1 1 2 2 2 replace normal",
            ]
        );
        assert_eq!(
            completions("/clone ~ ~ ~ ~ ~ ~ ~ ~ ~ ", None),
            [
                "/clone ~ ~ ~ ~ ~ ~ ~ ~ ~ filtered",
                "/clone ~ ~ ~ ~ ~ ~ ~ ~ ~ masked",
                "/clone ~ ~ ~ ~ ~ ~ ~ ~ ~ replace",
            ]
        );
        assert!(completions("/clone foo1 bar2 baz3 qux4 a5 b6 c7 d8 e9 ", None).is_empty());
        assert!(completions("/clone to ", None).is_empty());
        assert_eq!(
            completions("/clone 0 0 0 1 1 1 to o", None),
            ["/clone 0 0 0 1 1 1 to overworld"]
        );
        assert_eq!(
            completions("/achievement grant ", None),
            ["/achievement grant *"]
        );

        use bta_assets::paths;
        if let Some(dir) = paths::current_cache_dir(&paths::version_root())
            && let Ok(data) = std::fs::read(dir.join(paths::REGISTRY_JSON))
        {
            let registry = std::sync::Arc::new(
                serde_json::from_slice::<bta_core::registry::RegistryBundle>(&data).unwrap(),
            );
            let sim = Sim::with_registry(World::new(1, WorldType::Empty), registry).unwrap();
            let achievements = completions("/achievement grant acquire", Some(&sim));
            assert_eq!(achievements, ["/achievement grant acquireIron"]);
            assert!(
                completions("/achievement grant ", Some(&sim))
                    .iter()
                    .any(|line| line == "/achievement grant achievement.acquireIron")
            );
            assert_eq!(
                completions("/biome set minecraft:overworld.p", Some(&sim)),
                ["/biome set minecraft:overworld.plains"]
            );
            assert!(
                completions("/setblock 0 0 0 block/st", Some(&sim))
                    .iter()
                    .any(|line| line == "/setblock 0 0 0 block/stone")
            );
            assert!(
                completions("/clone 0 0 0 1 1 1 2 2 2 filtered block/st", Some(&sim))
                    .iter()
                    .any(|line| line == "/clone 0 0 0 1 1 1 2 2 2 filtered block/stone")
            );
        }
    }

    // CMD-04 and CMD-07: singleplayer selectors resolve before mutating the world.
    #[test]
    fn commands_player_mode_time_weather_and_items() {
        {
            let mut sim = Sim::new(World::new(77, WorldType::Empty)).unwrap();
            assert_eq!(
                completions("/particle ruby", None),
                ["/particle rubyglassLightning"]
            );
            for &name in particle::IDS {
                let input = format!("/particle {name} ~ ~ ~ 0 1 0 3 40");
                let output = execute(&input, "Steve", &mut sim);
                assert!(
                    matches!(output.effect,Some(CommandEffect::Particle{name:id,data:3,..}) if id==name),
                    "{input}: {output:?}"
                );
            }
        }
        {
            let mut sim = Sim::new(World::new(77, WorldType::Empty)).unwrap();
            assert_eq!(
                &completions("/", None)[..10],
                &[
                    "/achievement",
                    "/biome",
                    "/chunk",
                    "/clear",
                    "/clone",
                    "/damage",
                    "/fill",
                    "/gamemode",
                    "/gamerule",
                    "/gen"
                ]
            );
            assert_eq!(input_style("/summon pig", None), Some((8, '3')));
            assert_eq!(
                unknown_input("/nope", None).as_deref(),
                Some("§eUnknown command at position 1: /<--[HERE]")
            );
            assert_eq!(completions("/summon pi", None), ["/summon pig"]);
            for (line, expected) in [
                ("/summon pig", "Summoned §+Pig§-"),
                ("/summon minecraft:pig ~ ~ ~ 1", "Summoned 1 entities"),
                ("/summon nonsense", "§eInvalid entity ID"),
                (
                    "/summon pig ~ ~ ~ 0",
                    "§eInteger must not be less than 1, found 0 at position 17: ...pig ~ ~ ~ <--[HERE]",
                ),
                (
                    "/summon pig ~ ~ ~ +1",
                    "§eExpected integer at position 17: ...pig ~ ~ ~ <--[HERE]",
                ),
                (
                    "/seed x",
                    "§eIncorrect argument for command at position 5: seed <--[HERE]",
                ),
                (
                    "/time query bad",
                    "§eIncorrect argument for command at position 11: ...ime query <--[HERE]",
                ),
                ("/", "§eUnknown command at position 0: <--[HERE]"),
                ("/nope", "§eUnknown command at position 0: <--[HERE]"),
                (
                    "/summon",
                    "§eUnknown command at position 6: summon<--[HERE]",
                ),
            ] {
                assert_eq!(execute(line, "Steve", &mut sim).lines, [expected], "{line}");
            }
            let p = sim.player.position;
            assert_eq!(
                execute("/tp @a #1d 80f ~", "Steve", &mut sim).commands,
                [InputCommand::Teleport([p.x + 1., 80., p.z])]
            );
            assert_eq!(
                execute("/teleport Steve @s", "Steve", &mut sim).commands,
                [InputCommand::Teleport(p.to_array())]
            );
            for bad in [
                "/tp Alex ~ ~ ~",
                "/tp @s @a",
                "/tp @s NaN 1 2",
                "/kill Alex",
                "/kill @s extra",
            ] {
                let out = execute(bad, "Steve", &mut sim);
                assert!(out.commands.is_empty());
                assert!(out.lines[0].starts_with("§e"));
                assert!(!sim.player.dead);
            }
            assert_eq!(
                execute("/kill @p", "Steve", &mut sim).lines,
                ["Killed §+Steve§-"]
            );
            assert!(sim.player.dead);
        }
        {
            use bta_world::Gamemode::*;
            let mut sim = Sim::new(World::new(77, WorldType::Empty)).unwrap();
            for (legacy, mode) in [Survival, Creative, Hardcore, Adventure, Spectator]
                .into_iter()
                .enumerate()
            {
                let path = mode.id().trim_start_matches("minecraft:");
                let short = path.trim_start_matches("gamemode/");
                for spelling in [
                    legacy.to_string(),
                    short.into(),
                    path.into(),
                    format!("minecraft:{short}"),
                    mode.id().into(),
                ] {
                    let out = execute(&format!("/gamemode {spelling}"), "Steve", &mut sim);
                    assert_eq!(out.commands, [InputCommand::SetGamemode(mode)]);
                    assert_eq!(out.lines, [format!("Set own game mode to {mode:?}")]);
                }
            }
            for bad in ["-1", "5", "Creative", "other:creative"] {
                assert!(
                    execute(&format!("/gamemode {bad}"), "Steve", &mut sim)
                        .commands
                        .is_empty()
                );
            }
        }
        {
            assert_eq!(
                substitute("%2$s %% %1$s %s", &[&"name%s", &"2"]),
                "2 % name%s name%s"
            );
            let Some(mut assets) =
                crate::launcher::load_assets_if_prepared(&bta_assets::paths::version_root())
                    .unwrap()
            else {
                return;
            };
            let dir = crate::scenario::TempDir::new("command-lang").unwrap();
            std::fs::write(dir.path().join("test.lang"),"guidebook.section.mob.pig.name=Cerdo\ncommand.commands.summon.success_single_entity=Invocado %s\ncommand.commands.seed.success=Semilla %s\ncommand.commands.gamerule.set=%2$s → %1$s\ncommand.commands.clear.exception_failure=Nada\ngamemode.adventure.name=Aventura\ncommand.commands.gamemode.success_self=Modo %s\n").unwrap();
            assets.lang = bta_assets::Lang::load_dir(dir.path()).unwrap();
            let mut sim = Sim::new(World::new(-77, WorldType::Empty)).unwrap();
            let mut call =
                |cmd: &str, admin| execute_in_world(cmd, "Steve", &mut sim, admin, &assets);
            assert_eq!(call("/seed", false).effect, None);
            assert_eq!(call("/summon pig", true).lines, ["Invocado §+Cerdo§-"]);
            let out = call("/seed", true);
            assert_eq!(out.lines, ["Semilla -77"]);
            assert_eq!(out.effect, Some(CommandEffect::CopySeed(-77)));
            assert_eq!(
                call("/gamerule keepInventory true", true).lines,
                ["true → keepInventory"]
            );
            assert_eq!(call("/gamemode 3", true).lines, ["Modo Aventura"]);
            call("/clear", true);
            assert_eq!(call("/clear", true).lines, ["§eNada"]);
        }
        {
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
            assert_eq!(
                execute("/seed", "Steve", &mut sim).lines,
                vec!["Seed: §5[77]§r"]
            );
            assert_eq!(
                execute("hello", "Steve", &mut sim).lines,
                vec!["<Steve> hello"]
            );
            assert!(execute("/nope", "Steve", &mut sim).lines[0].starts_with("§e"));
            let out = execute("/gamemode creative", "Steve", &mut sim);
            assert_eq!(
                out.commands,
                [InputCommand::SetGamemode(bta_world::Gamemode::Creative)]
            );
            execute("/weather weather.overworld.rain 10s", "Steve", &mut sim);
            assert_eq!(sim.weather().current, Weather::Rain);
            assert_eq!(complete("/we", 0, None).as_deref(), Some("/weather"));
            assert_eq!(complete("/time s", 0, None).as_deref(), Some("/time set"));
            assert_eq!(
                complete("/time set mi", 0, None).as_deref(),
                Some("/time set midnight")
            );
        }
        {
            let mut sim = Sim::new(World::new(77, WorldType::Empty)).unwrap();
            assert_eq!(
                execute("/say hello  [world", "Steve", &mut sim).lines,
                ["[Steve§r] hello  [world"]
            );
            sim.player.health = 0;
            sim.player.dead = true;
            assert_eq!(
                execute("/heal @s 3", "Steve", &mut sim).lines,
                ["Healed 1 entity"]
            );
            assert_eq!(sim.player.health, 3);
            assert!(!sim.player.dead);
            assert!(execute("/gamemode", "Steve", &mut sim).commands.is_empty());
            assert_eq!(
                execute("/gamemode minecraft:creative @s", "Steve", &mut sim).commands,
                [InputCommand::SetGamemode(bta_world::Gamemode::Creative)]
            );
        }
        {
            let mut sim = Sim::new(World::new(77, WorldType::OverworldDefault)).unwrap();
            sim.seasons.time = 72_500;
            for (command, expected) in [
                ("/time set 1", 1),
                ("/time set -1.5", -1),
                ("/time set 1.25d", 30_000),
                ("/time set 2147483648", 2_147_483_647),
                ("/time set night", 85_000),
                ("/time set overworld.winter 3", 1_080_000),
                ("/time add 2s", 72_540),
            ] {
                let output = execute(command, "Steve", &mut sim);
                assert_eq!(
                    output.commands,
                    [InputCommand::SetTime(expected)],
                    "{command}"
                );
                assert_eq!(output.lines, [format!("Set the time to {expected}")]);
            }
            for (kind, expected) in [("daytime", 500), ("day", 3), ("gametime", 72_500)] {
                let output = execute(&format!("/time query {kind}"), "Steve", &mut sim);
                assert_eq!(output.lines, [format!("The time is {expected}")]);
            }
            for command in [
                "/time query",
                "/time set sunset",
                "/time add night",
                "/time set 1x",
                "/time set  100",
                "/time\tset\tnight",
                "/TIME set 1",
                "/seed extra",
                "/SEED",
            ] {
                let output = execute(command, "Steve", &mut sim);
                assert!(output.commands.is_empty());
                assert!(output.lines[0].starts_with("§e"), "{command}");
            }
            assert_eq!(
                complete("/time set 1.", 0, Some(&sim)).as_deref(),
                Some("/time set 1.d")
            );
            assert_eq!(
                complete("/time query ", 0, Some(&sim)).as_deref(),
                Some("/time query day")
            );
        }
        {
            let mut sim = Sim::new(World::new(77, WorldType::OverworldDefault)).unwrap();
            let output = execute("/weather weather.overworld.rain 1s 0.5", "Steve", &mut sim);
            assert_eq!(
                output.lines,
                ["Set the weather to weather.overworld.rain.name"]
            );
            let weather = sim.weather();
            assert_eq!(weather.current, Weather::Rain);
            assert_eq!(weather.duration, 20);
            assert_eq!(weather.power, 0.5);
            execute("/w overworld.rain.blood 12t 2", "Steve", &mut sim);
            assert_eq!(sim.weather().current, Weather::BloodRain);
            assert_eq!(sim.weather().duration, 12);
            assert_eq!(sim.weather().power, 1.0);
            assert!(execute("/weather rain 1", "Steve", &mut sim).lines[0].starts_with("§e"));
            assert_eq!(sim.weather().current, Weather::BloodRain);
            assert!(complete("/weather r", 0, Some(&sim)).is_none());
        }
        {
            let mut sim = Sim::new(World::new(77, WorldType::Empty)).unwrap();
            let mut registry = (*sim.registry).clone();
            registry.items.push(bta_core::registry::ItemDef {
                id: 24000,
                namespace_id: "minecraft:item/test".into(),
                translation_key: "item.test".into(),
                max_stack_size: 64,
                max_damage: 0,
                has_subtypes: true,
                is_block_item: false,
                block_id: None,
                icon_texture: None,
            });
            sim.registry = registry.into();
            for invalid in [
                "/give item/test 3",
                "/give Alex item/test 3",
                "/give Steve item/test[+] 3",
                "/give Steve item/test 6401",
            ] {
                assert!(execute(invalid, "Steve", &mut sim).lines[0].starts_with("§e"));
            }
            assert!(sim.inventory.slots.iter().all(Option::is_none));
            assert!(
                !execute("/give @p item/test[ 2 ] 70", "Steve", &mut sim).lines[0]
                    .starts_with("§e")
            );
            sim.player.armor[3] = Some(ItemStack::with_meta(24000, 1, 2));
            sim.player.armor[0] = Some(ItemStack::with_meta(24000, 1, 1));
            assert_eq!(
                execute("/clear Alex", "Steve", &mut sim).lines,
                ["§eNo matching player"]
            );
            assert_eq!(
                execute("/clear @s minecraft:item/test[2]", "Steve", &mut sim).lines,
                ["3 item slots cleared"]
            );
            assert!(sim.inventory.slots.iter().all(Option::is_none));
            assert_eq!(sim.player.armor[3], None);
            assert!(sim.player.armor[0].is_some());
            assert_eq!(
                execute("/clear", "Steve", &mut sim).lines,
                ["1 item slot cleared"]
            );
            assert_eq!(
                execute("/clear", "Steve", &mut sim).lines,
                ["§eNo items were cleared"]
            );
        }
    }

    #[test]
    fn commands_setblock_fill_and_testfor() {
        {
            let mut sim = Sim::new(World::new(77, WorldType::OverworldDefault)).unwrap();
            let loaded = BlockPos { x: 8, y: 180, z: 8 };
            sim.world.set_block(loaded, 1, 0);
            assert_eq!(sim.world.block(loaded), 1);
            assert_eq!(
                execute("/setblock 8 180 8 minecraft:block/air", "Steve", &mut sim).lines,
                ["Changed the block at 8, 180, 8"]
            );
            assert_eq!(sim.world.block(loaded), 0);
            assert!(
                execute("/setblock 80 64 80 block/air", "Steve", &mut sim).lines[0]
                    .starts_with("§e")
            );
            let far = BlockPos {
                x: 80,
                y: 64,
                z: 80,
            };
            assert!(!sim.world.has_chunk(far.chunk()));
        }
        {
            let mut sim = block_command_fixture();
            let p = BlockPos { x: 8, y: 14, z: 8 };
            let q = BlockPos { x: 9, ..p };
            let sign = "block/sign_post_planks_oak";
            let ink = "{Text1:'ink'}";
            let full = "{id:'minecraft:sign',Text1:'ink',Text2:'',Text3:'',Text4:'',Color:15,Picture:0,Glowing:0b,Locked:0b,x:99}";
            for (command, expected, id, meta) in [
                (
                    format!("/fill 8 14 8 9 14 8 {sign}{ink}"),
                    "Filled 2 blocks",
                    710,
                    0,
                ),
                (
                    "/testfor block 8 14 8 9 14 8".into(),
                    "The two blocks are equal",
                    710,
                    0,
                ),
                (
                    format!("/setblock 9 14 8 {sign}{{Text1:'ink',Glowing:true}}"),
                    "Changed the block at 9, 14, 8",
                    710,
                    0,
                ),
                (
                    "/testfor block 8 14 8 9 14 8".into(),
                    "The two blocks are not equal",
                    710,
                    0,
                ),
                (
                    format!("/testfor block {sign} 8 14 8"),
                    "The two blocks are equal",
                    710,
                    0,
                ),
                (
                    format!("/testfor block {sign}{{}} 8 14 8"),
                    "The two blocks are equal",
                    710,
                    0,
                ),
                (
                    format!("/testfor block {sign}{ink} 8 14 8"),
                    "The two blocks are not equal",
                    710,
                    0,
                ),
                (
                    format!("/testfor block {sign}{full} 8 14 8"),
                    "The two blocks are not equal",
                    710,
                    0,
                ),
                (
                    format!("/fill 8 14 8 8 14 8 {sign}{ink}"),
                    "Filled 1 block",
                    710,
                    0,
                ),
                (
                    format!("/fill 8 14 8 8 14 8 {sign}{full}"),
                    "Filled 0 blocks",
                    710,
                    0,
                ),
                (
                    format!("/fill 8 14 8 8 14 8 block/stone replace {sign}"),
                    "Filled 1 block",
                    710,
                    0,
                ),
                (
                    format!("/fill 8 14 8 8 14 8 block/stone replace {sign}{{Text1:'wrong'}}"),
                    "Filled 0 blocks",
                    1,
                    0,
                ),
                (
                    format!("/setblock 8 14 8 {sign}{ink}"),
                    "Changed the block at 8, 14, 8",
                    710,
                    0,
                ),
                (
                    format!("/fill 8 14 8 8 14 8 block/stone replace {sign}{full}"),
                    "Filled 1 block",
                    1,
                    0,
                ),
                (
                    "/fill 8 14 8 8 14 8 block/stone[256]".into(),
                    "Filled 1 block",
                    1,
                    0,
                ),
                (
                    "/testfor block block/stone[256] 8 14 8".into(),
                    "The two blocks are not equal",
                    1,
                    0,
                ),
                (
                    "/fill 8 14 8 8 14 8 block/log_oak replace block/stone[256]".into(),
                    "Filled 0 blocks",
                    1,
                    0,
                ),
            ] {
                assert_eq!(
                    execute(&command, "Steve", &mut sim).lines,
                    [expected],
                    "{command}"
                );
                assert_eq!(
                    (sim.world.block(p), sim.world.meta(p)),
                    (id, meta),
                    "{command}"
                );
            }
            assert!(
                matches!(sim.world.container(q), Some(bta_world::containers::Container::Sign(lines)) if lines[0] == "ink")
            );
            for (point, damage) in [(p, 2), (q, 2), (q, 5)] {
                let out = execute(
                    &format!(
                        "/setblock {} 14 8 block/chest_planks_oak{{Items:[{{Slot:0b,id:1s,Count:3b,Damage:{damage}s}}]}}",
                        point.x
                    ),
                    "Steve",
                    &mut sim,
                );
                assert!(!out.lines[0].starts_with("§e"));
                if point == q {
                    let expected = if damage == 2 {
                        "The two blocks are equal"
                    } else {
                        "The two blocks are not equal"
                    };
                    assert_eq!(
                        execute("/testfor block 8 14 8 9 14 8", "Steve", &mut sim).lines,
                        [expected]
                    );
                }
            }
            for (point, nested_x, other) in [(p, 1, 9), (q, 1, 10), (q, 2, 10)] {
                let command = format!(
                    "/setblock {} 14 8 block/chest_planks_oak{{Items:[{{Slot:0b,id:1s,Count:3b,Damage:2s,Data:{{x:{nested_x}}},Other:{other}}}]}}",
                    point.x
                );
                assert!(!execute(&command, "Steve", &mut sim).lines[0].starts_with("§e"));
                if point == q {
                    assert_eq!(sim.world.command_blocks_equal(p, q), nested_x == 1);
                }
            }
        }
        {
            let mut sim = block_command_fixture();
            for (y, expected) in [(-1, 0), (179, 1), (255, 1), (256, 0)] {
                let command = format!("/fill 8 {y} 8 9 {y} 8 block/stone");
                assert_eq!(
                    execute(&command, "Steve", &mut sim).lines,
                    ["Filled 2 blocks"]
                );
                assert_eq!(sim.world.block(BlockPos { x: 9, y, z: 8 }), expected);
            }
            let outline = execute(
                "/fill 20 253 20 22 257 22 block/stone outline",
                "Steve",
                &mut sim,
            );
            assert_eq!(outline.lines, ["Filled 42 blocks"]);
            assert_eq!(
                sim.world.block(BlockPos {
                    x: 21,
                    y: 255,
                    z: 21
                }),
                0
            );
            assert_eq!(
                sim.world.block(BlockPos {
                    x: 22,
                    y: 255,
                    z: 21
                }),
                1
            );
        }
        {
            use bta_world::containers::Container;
            let mut sim = block_command_fixture();
            let pos = BlockPos { x: 8, y: 14, z: 8 };
            for (suffix, expected) in [
                ("minecraft:block/log_oak[1]", Some((280, 1))),
                ("block/log_oak[ 256 ]", Some((280, 0))),
                ("block/log_oak[2147483647]", Some((280, 255))),
                ("block/log_oak[-1]", None),
                ("block/log_oak[+1]", None),
                ("1", None),
                ("block/log_oak 1", None),
                ("block/stone{x:[1,2b]}", Some((1, 0))),
                ("block/stone{x:[B;]}", Some((1, 0))),
                ("block/stone{x:[B]}", None),
                ("block/stone{x:[D;1.5,2d]}", Some((1, 0))),
                ("block/stone{x:[L;1l]}", None),
                (r#"block/sign_post_planks_oak{Text1:'bad\q'}"#, None),
                ("block/stone {}", None),
                ("block/stone{} junk", None),
            ] {
                let before = (sim.world.block(pos), sim.world.meta(pos));
                let result = execute(&format!("/setblock 8 14 8 {suffix}"), "Steve", &mut sim);
                assert_eq!(
                    !result.lines[0].starts_with("§e"),
                    expected.is_some(),
                    "{suffix}"
                );
                assert_eq!(
                    (sim.world.block(pos), sim.world.meta(pos)),
                    expected.unwrap_or(before)
                );
            }
            let output = execute(
                r#"/setblock 8 14 8 block/sign_post_planks_oak[3]{Text1:"hello  world",Text2:'quote\'s',Text3:'01234567890123456789',Text4:"123",Color:10,Picture:4,Glowing:true,Locked:1b,x:100,id:'minecraft:chest'}"#,
                "Steve",
                &mut sim,
            );
            assert_eq!(output.lines, ["Changed the block at 8, 14, 8"]);
            assert_eq!(
                sim.world.container(pos),
                Some(Container::Sign(
                    ["hello  world", "quote's", "012345678901234", ""].map(str::to_owned)
                ))
            );
            assert_eq!(sim.sign_style(pos), (10, 4, true));
            let (_, _, tile) = sim
                .world
                .tile_entities_with_data()
                .find(|(p, _, _)| *p == pos)
                .unwrap();
            assert_eq!(tile.get_string("id"), Some("minecraft:sign"));
            assert_eq!(tile.get_int("x"), Some(8));
            assert_eq!(tile.get_byte("Locked"), Some(1));

            execute(
                "/setblock 8 14 8 block/sign_post_planks_oak[3]{Text1:'next',OwnerUUID_msb:123l,OwnerUUID_lsb:456l}",
                "Steve",
                &mut sim,
            );
            execute(
                "/setblock 8 14 8 block/sign_post_planks_oak[3]",
                "Steve",
                &mut sim,
            );
            assert_eq!(
                sim.world.container(pos),
                Some(Container::Sign(Default::default()))
            );
            assert_eq!(sim.sign_style(pos), (15, 0, false));
            let (_, _, tile) = sim
                .world
                .tile_entities_with_data()
                .find(|(p, _, _)| *p == pos)
                .unwrap();
            assert_eq!(tile.get_long("OwnerUUID_msb"), None);

            execute(
                "/setblock 8 14 8 block/sign_post_planks_oak{OwnerUUID_msb:123l,OwnerUUID_lsb:456l}",
                "Steve",
                &mut sim,
            );
            execute(
                "/setblock 8 14 8 block/sign_post_planks_oak{Text1:'same tile'}",
                "Steve",
                &mut sim,
            );
            let (_, _, tile) = sim
                .world
                .tile_entities_with_data()
                .find(|(p, _, _)| *p == pos)
                .unwrap();
            assert_eq!(tile.get_long("OwnerUUID_msb"), Some(123));
            assert_eq!(tile.get_string("Text1"), Some("same tile"));

            execute(
                "/setblock 8 14 8 block/chest_planks_oak{Items:[{Slot:0b,id:1s,Count:3b,Damage:2s}]}",
                "Steve",
                &mut sim,
            );
            assert_eq!(
                sim.world.container(pos).unwrap().slots()[0],
                Some(ItemStack::with_meta(1, 3, 2))
            );
            execute("/setblock 8 14 8 block/chest_planks_oak", "Steve", &mut sim);
            assert!(
                sim.world
                    .container(pos)
                    .unwrap()
                    .slots()
                    .iter()
                    .all(Option::is_none)
            );
        }
    }

    pub(super) fn block_command_fixture() -> Sim {
        use bta_core::registry::{BlockDef, RegistryBundle};
        use std::sync::Arc;

        let blocks = [
            (1, "stone"),
            (280, "log_oak"),
            (682, "chest_planks_oak"),
            (710, "sign_post_planks_oak"),
        ]
        .map(|(id, name)| BlockDef {
            id,
            namespace_id: format!("minecraft:block/{name}"),
            translation_key: String::new(),
            hardness: 1.,
            blast_resistance: 1.,
            light_block: 15,
            light_emission: 0,
            material: "wood".into(),
            material_color: 0,
            is_solid_render: true,
            is_cube_shaped: true,
            is_collidable: true,
            is_translucent: false,
            is_liquid: false,
            is_replaceable: false,
            friction: 0.6,
            render_layer: 0,
            bounds: [0., 0., 0., 1., 1., 1.],
            particle_texture: None,
            tint_source: "none".into(),
        });
        let registry = Arc::new(RegistryBundle {
            blocks: blocks.into(),
            ..Default::default()
        });
        Sim::with_registry(World::new(555, WorldType::Empty), registry).unwrap()
    }
}
