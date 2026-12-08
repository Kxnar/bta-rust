//! Chat `/` commands for singleplayer (`/time`, `/gamemode`, `/tp`, `/weather`, `/seed`,
//! `/give`, `/clear`, `/setblock`, `/summon`, `/kill`, `/gamerule`, `/spawn`, `/help`),
//! with Tab completion.
//!
//! Commands handled with client-side [`InputCommand`] queueing stay here so the live
//! loop can replay/record them cleanly. Simulator commands dispatch through
//! [`Sim::execute_command`].

use bta_world::{
    BlockPos, FillMode, InputCommand, ItemStack, Sim, Weather,
    seasons::{SEASON_TICKS, SeasonConfig},
    world::CommandBlock,
};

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
    ("achievement", "/achievement <grant|revoke> <achievement|*>"),
    ("biome", "/biome get <x> <y> <z>"),
    ("clear", "/clear [player] [item]"),
    ("fill", "/fill <first> <second> <block> [mode]"),
    ("gamemode", "/gamemode <survival|creative>"),
    ("gamerule", "/gamerule <rule> [value]"),
    ("give", "/give <player> <item> [amount]"),
    ("heal", "/heal <entity> <amount>"),
    ("help", "/help - lists commands"),
    ("kill", "/kill - kills the player"),
    ("message", "/message <targets> <message>"),
    ("say", "/say <message>"),
    ("seed", "/seed - shows the world seed"),
    ("setblock", "/setblock <x> <y> <z> <block>[metadata]"),
    ("setworldspawn", "/setworldspawn <x> <y> <z>"),
    ("spawn", "/spawn [get|player]"),
    ("summon", "/summon <entity> [x y z]"),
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

fn time_command(args: &[&str], sim: &Sim) -> CommandOutput {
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
            return CommandOutput::say(format!("The time is {value}"));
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
        lines: vec![format!("Set the time to {time}")],
        commands: vec![InputCommand::SetTime(time)],
    }
}

fn weather_command(args: &[&str], sim: &mut Sim) -> CommandOutput {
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
    sim.weather_manager
        .override_from_command(weather, duration, power);
    CommandOutput::say(format!("Set the weather to weather.{key}.name"))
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
    Some(ItemStack {
        id: item.id,
        count: 1,
        meta: i16::try_from(meta).ok()?,
    })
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

fn setblock_command(args: &[&str], sim: &mut Sim) -> CommandOutput {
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
    CommandOutput::say(format!("Changed the block at {x}, {y}, {z}"))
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

fn set_world_spawn(args: &[&str], sim: &mut Sim) -> CommandOutput {
    let [x, y, z] = args else {
        return CommandOutput::error("Usage: /setworldspawn <x> <y> <z>");
    };
    let Some(pos @ BlockPos { x, y, z }) = command_block_pos([x, y, z], sim) else {
        return CommandOutput::error("Invalid block position");
    };
    sim.set_world_spawn_position(pos);
    CommandOutput::say(format!("Set world spawn point to {x}, {y}, {z}"))
}

fn fill_command(args: &[&str], sim: &mut Sim) -> CommandOutput {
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
        Ok(1) => CommandOutput::say("Filled 1 block"),
        Ok(n) => CommandOutput::say(format!("Filled {n} blocks")),
        Err(e) => CommandOutput::error(e),
    }
}

fn testfor_block(args: &[&str], sim: &mut Sim) -> CommandOutput {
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
        "The two blocks are equal"
    } else {
        "The two blocks are not equal"
    })
}

fn biome_command(args: &[&str], sim: &mut Sim) -> CommandOutput {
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
        Some(key) => CommandOutput::say(format!("The biome at position {x}, {y}, {z} is {key}")),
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

fn clear_command(args: &[&str], player: &str, sim: &mut Sim) -> CommandOutput {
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
        0 => CommandOutput::error("No items were cleared"),
        1 => CommandOutput::say("1 item slot cleared"),
        _ => CommandOutput::say(format!("{slots} item slots cleared")),
    }
}

fn give_command(args: &[&str], player: &str, sim: &mut Sim) -> CommandOutput {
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
    CommandOutput::say(format!("Gave {player} {amount} * [{name}]"))
}

fn spawn_command(args: &[&str], player: &str, sim: &mut Sim) -> CommandOutput {
    let BlockPos { x, y, z } = sim.world_spawn_position();
    if args == ["get"] {
        return CommandOutput::say(format!(
            "The world's spawn point is located at {x}, {y}, {z}"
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
        lines: vec!["Teleported yourself to the world's spawn point".to_owned()],
        commands: vec![InputCommand::Teleport(position)],
    }
}

fn ordinary_command(command: &str) -> bool {
    matches!(
        command,
        "help" | "?" | "message" | "msg" | "whisper" | "tell"
    )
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
        commands: Vec::new(),
    }
}

fn achievement_command(
    rest: &str,
    player: &str,
    sim: &mut Sim,
    translate: impl Fn(&str) -> String,
) -> CommandOutput {
    let Some(args) = command_arguments(rest) else {
        return CommandOutput::error("Usage: /achievement <grant|revoke> <achievement|*>");
    };
    let (grant, name, surplus) = match args.as_slice() {
        ["grant", name, surplus @ ..] => (true, *name, surplus),
        ["revoke", name, surplus @ ..] => (false, *name, surplus),
        _ => return CommandOutput::error("Usage: /achievement <grant|revoke> <achievement|*>"),
    };
    let verb = if grant { "Granted" } else { "Revoked" };
    let relation = if grant { "to" } else { "from" };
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
        return CommandOutput::say(format!("{verb} all achievements {relation} §+{player}§-"));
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
    let label = translate(&def.name_key);
    if !sim.command_achievement(Some(&key), grant) {
        return CommandOutput::error("Player already has achievement");
    }
    CommandOutput::say(format!(
        "{verb} achievement §5[{}]§r {relation} §+{player}§-",
        label.trim()
    ))
}

pub(crate) fn execute_in_world(
    line: &str,
    player: &str,
    sim: &mut Sim,
    admin: bool,
    translate: impl Fn(&str) -> String,
) -> CommandOutput {
    if let Some(cmd) = line.strip_prefix('/') {
        let (command, rest) = cmd.split_once(' ').unwrap_or((cmd, ""));
        if matches!(command, "help" | "?") {
            return help_command(rest, admin);
        }
        if !admin && !ordinary_command(command) {
            return CommandOutput::error("Unknown command or insufficient permissions");
        }
        if command == "achievement" {
            return achievement_command(rest, player, sim, translate);
        }
    }
    execute(line, player, sim)
}

/// Run one chat line. Plain text (no `/`) is echoed as a `<player>` message.
pub(crate) fn execute(line: &str, player: &str, sim: &mut Sim) -> CommandOutput {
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
                format!("§8§oYou whisper to {player}: {message}"),
                format!("§8§o{player} whispers to you: {message}"),
            ],
            commands: Vec::new(),
        };
    }
    let Some(args) = command_arguments(cmd) else {
        return CommandOutput::error("Invalid command arguments");
    };
    match args[0] {
        "summon" | "kill" | "gamerule" | "gr" => CommandOutput {
            lines: sim.execute_command(cmd),
            commands: vec![],
        },
        "help" | "?" => help_command(cmd.split_once(' ').map_or("", |(_, query)| query), true),
        "seed" if args.len() == 1 => {
            CommandOutput::say(format!("Seed: {}", sim.world.generator.seed))
        }
        "clear" => clear_command(&args[1..], player, sim),
        "fill" => fill_command(&args[1..], sim),
        "biome" => biome_command(&args[1..], sim),
        "testfor" if args.get(1) == Some(&"block") => testfor_block(&args[2..], sim),
        "heal" => {
            let [_, target, amount] = args.as_slice() else {
                return CommandOutput::error("Usage: /heal <entity> <amount>");
            };
            let Ok(amount) = amount.parse::<i32>() else {
                return CommandOutput::error("Invalid amount");
            };
            if amount < 0 || !targets_local_player(target, player) {
                return CommandOutput::error("Usage: /heal <entity> <amount>");
            }
            CommandOutput::say(if sim.command_heal_local(amount) {
                "Healed 1 entity"
            } else {
                "Healed 0 entities"
            })
        }
        "say" => CommandOutput::error("Usage: /say <message>"),
        "setblock" => setblock_command(&args[1..], sim),
        "setworldspawn" | "setspawn" => set_world_spawn(&args[1..], sim),
        "spawn" => spawn_command(&args[1..], player, sim),
        "time" => time_command(&args[1..], sim),
        "gamemode" => {
            let mode = match args.as_slice() {
                [_, mode] => *mode,
                [_, mode, target] if targets_local_player(target, player) => *mode,
                _ => return CommandOutput::error("Usage: /gamemode <mode> [players]"),
            };
            let want = match mode {
                "0"
                | "survival"
                | "gamemode/survival"
                | "minecraft:survival"
                | "minecraft:gamemode/survival" => false,
                "1"
                | "creative"
                | "gamemode/creative"
                | "minecraft:creative"
                | "minecraft:gamemode/creative" => true,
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
        "weather" | "w" => weather_command(&args[1..], sim),
        "give" => give_command(&args[1..], player, sim),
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

pub(crate) fn completions(line: &str, sim: Option<&Sim>) -> Vec<String> {
    let Some(cmd) = line.strip_prefix('/') else {
        return Vec::new();
    };
    let parts: Vec<&str> = cmd.split(' ').collect();
    match parts.as_slice() {
        [partial] => COMMANDS
            .iter()
            .filter(|(c, _)| c.starts_with(partial))
            .map(|(c, _)| format!("/{c}"))
            .collect(),
        [c, partial] => {
            let opts: Vec<String> = match *c {
                "time" => ["set", "add", "query"].map(String::from).to_vec(),
                "gamemode" => ["survival", "creative"].map(String::from).to_vec(),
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
                "give" | "clear" => ["@a", "@p", "@r", "@s"].map(String::from).to_vec(),
                "spawn" => ["@a", "@p", "@r", "@s", "get"].map(String::from).to_vec(),
                "biome" => vec!["get".into()],
                "testfor" => vec!["block".into()],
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
        execute("/weather weather.overworld.rain 10s", "Steve", &mut sim);
        assert_eq!(sim.weather().current, Weather::Rain);
        assert_eq!(complete("/we", 0, None).as_deref(), Some("/weather"));
        assert_eq!(complete("/time s", 0, None).as_deref(), Some("/time set"));
        assert_eq!(
            complete("/time set mi", 0, None).as_deref(),
            Some("/time set midnight")
        );
    }

    #[test]
    fn say_consumes_greedy_text_and_heal_updates_raw_health() {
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
            [InputCommand::ToggleGamemode]
        );
    }

    #[test]
    fn time_commands_match_pinned_tick_arithmetic_and_suggestions() {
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
            assert!(output.lines[0].starts_with("§4"), "{command}");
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

    #[test]
    fn registered_weather_and_typed_arguments_match_pinned_command() {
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
        assert!(execute("/weather rain 1", "Steve", &mut sim).lines[0].starts_with("§4"));
        assert_eq!(sim.weather().current, Weather::BloodRain);
        assert!(complete("/weather r", 0, Some(&sim)).is_none());
    }

    #[test]
    fn give_and_clear_use_named_targets_and_metadata_and_include_armor_slots() {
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
            assert!(execute(invalid, "Steve", &mut sim).lines[0].starts_with("§4"));
        }
        assert!(sim.inventory.slots.iter().all(Option::is_none));
        assert!(
            !execute("/give @p item/test[ 2 ] 70", "Steve", &mut sim).lines[0].starts_with("§4")
        );
        sim.player.armor[3] = Some(ItemStack {
            id: 24000,
            count: 1,
            meta: 2,
        });
        sim.player.armor[0] = Some(ItemStack {
            id: 24000,
            count: 1,
            meta: 1,
        });
        assert_eq!(
            execute("/clear Alex", "Steve", &mut sim).lines,
            ["§4No matching player"]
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
            ["§4No items were cleared"]
        );
    }

    #[test]
    fn setblock_uses_build_bounds_and_does_not_load_remote_chunks() {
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
            execute("/setblock 80 64 80 block/air", "Steve", &mut sim).lines[0].starts_with("§4")
        );
        let far = BlockPos {
            x: 80,
            y: 64,
            z: 80,
        };
        assert!(!sim.world.has_chunk(far.chunk()));
    }

    fn block_command_fixture() -> Sim {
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

    #[test]
    fn fill_and_testfor_follow_pinned_tile_comparison() {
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
            assert!(!out.lines[0].starts_with("§4"));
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
            assert!(!execute(&command, "Steve", &mut sim).lines[0].starts_with("§4"));
            if point == q {
                assert_eq!(sim.world.command_blocks_equal(p, q), nested_x == 1);
            }
        }
    }

    #[test]
    fn fill_places_at_heights_above_terrain_generation() {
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

    #[test]
    fn setblock_applies_pinned_metadata_and_tile_compounds() {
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
                !result.lines[0].starts_with("§4"),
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
            Some(ItemStack {
                id: 1,
                count: 3,
                meta: 2
            })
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
