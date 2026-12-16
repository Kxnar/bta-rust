use super::*;
use crate::entities::WorldEntityKind;
use crate::world::CommandBlock;
use bta_core::nbt::NbtTag as Tag;

const COMMANDS: &str = "/gamemode /time /weather /tp /give /setblock /seed /summon /kill /clear /gamerule /spawn /spawnpoint /heal /difficulty /score /fill /help";

pub enum FillMode {
    Replace,
    Filter(CommandBlock),
    Hollow,
    Outline,
    Destroy,
}
fn position(args: &[&str], base: DVec3) -> Option<DVec3> {
    let [x, y, z] = args else { return None };
    let coordinate = |text: &str, start: f64| match text.strip_prefix('~') {
        Some("") => Some(start),
        Some(n) => Some(start + n.parse::<f64>().ok()?),
        None => text.parse().ok(),
    };
    let p = DVec3::new(
        coordinate(x, base.x)?,
        coordinate(y, base.y)?,
        coordinate(z, base.z)?,
    );
    crate::save_state::in_world(p).then_some(p)
}

impl Sim {
    // ArgumentTypeVector3d and DoubleCoordinate use the sender's feet as origin.
    pub fn command_vector(&self, args: &[&str]) -> Option<[f64; 3]> {
        Self::command_vector_from(args, self.player.position)
    }

    pub fn command_vector_from(args: &[&str], p: DVec3) -> Option<[f64; 3]> {
        let [x, y, z] = args else { return None };
        let coordinate = |token: &str, base: f64, suffix: bool| {
            let delta = token.strip_prefix(['~', '#']);
            if delta == Some("") {
                return Some(base);
            }
            let mut number = delta.unwrap_or(token);
            if suffix {
                number = number.strip_suffix(['f', 'd']).unwrap_or(number);
            }
            if !number
                .bytes()
                .all(|c| c.is_ascii_digit() || matches!(c, b'.' | b'-'))
            {
                return None;
            }
            let value = number.parse::<f64>().ok()? + if delta.is_some() { base } else { 0. };
            value.is_finite().then_some(value)
        };
        Some([
            coordinate(x, p.x, true)?,
            coordinate(y, p.y, true)?,
            coordinate(z, p.z, false)?,
        ])
    }

    /// EntityDispatcher name key and English fallback, or NamespaceID.value().
    pub fn summon_name(key: &'static str) -> (&'static str, &'static str) {
        let id = key.strip_prefix("minecraft:").unwrap_or(key);
        match id {
            "pig" => ("guidebook.section.mob.pig.name", "Pig"),
            "sheep" => ("guidebook.section.mob.sheep.name", "Sheep"),
            "cow" => ("guidebook.section.mob.cow.name", "Cow"),
            "chicken" => ("guidebook.section.mob.chicken.name", "Chicken"),
            "deer" => ("guidebook.section.mob.deer.name", "Deer"),
            "squid" => ("guidebook.section.mob.squid.name", "Squid"),
            "wolf" => ("guidebook.section.mob.wolf.name", "Wolf"),
            "firefly_cluster" => ("guidebook.section.mob.firefly_cluster.name", "Firefly"),
            "butterfly" => ("guidebook.section.mob.butterfly.name", "Butterfly"),
            "zombie" => ("guidebook.section.mob.zombie.name", "Zombie"),
            "creeper" => ("guidebook.section.mob.creeper.name", "Creeper"),
            "skeleton" => ("guidebook.section.mob.skeleton.name", "Skeleton"),
            "spider" => ("guidebook.section.mob.spider.name", "Spider"),
            "slime" => ("guidebook.section.mob.slime.name", "Slime"),
            "ghast" => ("guidebook.section.mob.ghast.name", "Ghast"),
            "zombie_pigman" => ("guidebook.section.mob.zombie_pigman.name", "Zombie Pigman"),
            "snowman" => ("guidebook.section.mob.snowman.name", "Snowman"),
            "zombie_armored" => (
                "guidebook.section.mob.armored_zombie.name",
                "Armored Zombie",
            ),
            _ => ("", id),
        }
    }

    pub fn command_summon(
        &mut self,
        name: &str,
        args: &[&str],
    ) -> Result<(&'static str, Option<u8>), &'static str> {
        let k = WorldEntityKind::from_key(&name.to_ascii_lowercase()).ok_or("Invalid entity ID")?;
        let (xyz, amount) = match args {
            [xyz @ .., count] if xyz.len() == 3 => {
                let count = count
                    .parse::<u8>()
                    .ok()
                    .filter(|&n| n > 0 && !count.starts_with('+'))
                    .ok_or("Expected an amount from 1 to 255")?;
                (xyz, Some(count))
            }
            _ => (args, None),
        };
        let p = if xyz.is_empty() {
            self.player.position
        } else {
            DVec3::from_array(self.command_vector(xyz).ok_or("Invalid position")?)
        };
        if p.abs().max_element() >= 30_000_000. {
            return Err("Invalid position");
        }
        self.world
            .ensure_chunk(column(p))
            .map_err(|_| "Could not load chunk")?;
        for _ in 0..amount.unwrap_or(1) {
            let id = self.entities.spawn_extended(k, p, DVec3::ZERO);
            self.entities.spawn_init(&self.world, id);
        }
        Ok((k.key(), amount))
    }

    pub fn execute_command(&mut self, line: &str) -> Vec<String> {
        let words: Vec<_> = line
            .trim()
            .trim_start_matches('/')
            .split_whitespace()
            .collect();
        vec![self.run_command(&words).unwrap_or_else(|e| e.to_owned())]
    }
    fn run_command(&mut self, args: &[&str]) -> Result<String, &'static str> {
        match args {
            ["help"] => Ok(COMMANDS.into()),
            ["seed"] => Ok(self.world.generator.seed.to_string()),
            ["time"] | ["time", "query"] => Ok(self.seasons.time.to_string()),
            ["time", t] | ["time", "set", t] | ["time", "add", t] => {
                let n = match *t {
                    "day" => 1000,
                    "night" => 13000,
                    _ => t.parse().map_err(|_| "Invalid time")?,
                };
                self.seasons.time = if args.get(1) == Some(&"add") {
                    self.seasons
                        .time
                        .checked_add(n)
                        .ok_or("Time exceeds range")?
                } else {
                    n
                };
                Ok(self.seasons.time.to_string())
            }
            ["tp", xyz @ ..] => {
                let p = position(xyz, self.player.position).ok_or("Usage: /tp x y z")?;
                self.teleport(p)
            }
            // CommandSpawn uses the world spawn, never the player's bed.
            ["spawn"] => {
                let p = self
                    .world_spawn_teleport_position()
                    .ok_or("Could not load chunk")?;
                self.teleport(p.into())
            }
            ["spawn", "get"] => {
                let BlockPos { x, y, z } = self.world_spawn_position();
                Ok(format!(
                    "The world's spawn point is located at {x}, {y}, {z}"
                ))
            }
            ["spawnpoint", xyz @ ..] => {
                let v = if xyz.is_empty() {
                    self.player.position
                } else {
                    position(xyz, self.player.position).ok_or("Invalid position")?
                }
                .floor()
                .as_ivec3();
                if !(0..self.world.generator.world_type.height() as i32).contains(&v.y) {
                    return Err("Y outside world");
                }
                self.bed_spawn = Some(BlockPos {
                    x: v.x,
                    y: v.y,
                    z: v.z,
                });
                Ok(format!("Spawn point {} {} {}", v.x, v.y, v.z))
            }
            ["heal", target, amount] => {
                let n = self
                    .command_heal(target, amount.parse().map_err(|_| "Invalid health")?)
                    .ok_or("Invalid heal target or amount")?;
                Ok(format!("Healed {n} entities"))
            }
            ["heal", rest @ ..] if rest.len() <= 1 => {
                let hp = rest
                    .first()
                    .map_or(Ok(20), |s| s.parse::<i32>())
                    .map_err(|_| "Invalid health")?;
                if !(0..=32768).contains(&hp) {
                    return Err("Expected a positive health amount");
                }
                self.command_heal_local(hp);
                Ok(format!("Health {}", self.player.health))
            }
            ["score"] => Ok(self.player.score.to_string()),
            ["score", action, n] => {
                let n = n.parse::<i32>().map_err(|_| "Invalid score")?;
                self.player.score = match *action {
                    "set" => n,
                    "add" => self
                        .player
                        .score
                        .checked_add(n)
                        .ok_or("Score exceeds range")?,
                    _ => return Err("Expected set or add"),
                };
                Ok(self.player.score.to_string())
            }
            ["difficulty", rest @ ..] if rest.len() <= 1 => {
                if let Some(v) = rest.first() {
                    if self
                        .world
                        .storage
                        .as_ref()
                        .is_some_and(|s| s.level.difficulty_lock)
                    {
                        return Err("Difficulty is locked");
                    }
                    self.world.difficulty = match *v {
                        "0" | "peaceful" => 0,
                        "1" | "easy" => 1,
                        "2" | "normal" => 2,
                        "3" | "hard" => 3,
                        _ => return Err("Unknown difficulty"),
                    };
                    if let Some(store) = &mut self.world.storage {
                        store.level.difficulty = self.world.difficulty;
                    }
                }
                Ok(self.world.difficulty.to_string())
            }
            ["fill", x, y, z, x2, y2, z2, block, rest @ ..] if rest.len() <= 1 => {
                let pos = |xyz: &[&str]| {
                    position(xyz, self.player.position)
                        .map(|v| v.floor().as_ivec3())
                        .ok_or("Invalid position")
                };
                let a = pos(&[x, y, z])?;
                let b = pos(&[x2, y2, z2])?;
                let lo = a.min(b);
                let hi = a.max(b);
                if lo.y < 0 || hi.y >= self.world.generator.world_type.height() as i32 {
                    return Err("Y outside world");
                }
                let d = (hi - lo + 1).as_i64vec3();
                if d.x.saturating_mul(d.y).saturating_mul(d.z) > 32768 {
                    return Err("Fill exceeds 32768 blocks");
                }
                let id = self.lookup_id(block, true).ok_or("Unknown block")?;
                let meta = rest
                    .first()
                    .map_or(Ok(0), |v| v.parse::<u8>())
                    .map_err(|_| "Invalid metadata")?;
                self.world
                    .ensure_chunks(
                        (lo.x >> 4..=hi.x >> 4)
                            .flat_map(|x| (lo.z >> 4..=hi.z >> 4).map(move |z| ChunkPos { x, z })),
                    )
                    .map_err(|_| "Could not load chunks")?;
                let mut changed = 0;
                for y in lo.y..=hi.y {
                    for z in lo.z..=hi.z {
                        for x in lo.x..=hi.x {
                            changed +=
                                usize::from(self.world.set_block(BlockPos { x, y, z }, id, meta));
                        }
                    }
                }
                Ok(format!("Filled {changed} blocks"))
            }
            ["gamemode", mode] => {
                let mode = crate::Gamemode::from_argument(mode).ok_or("Invalid game mode")?;
                self.player.gamemode = mode;
                if !mode.has_player_flight() {
                    self.player.flying = false;
                }
                Ok(format!(
                    "Gamemode {}",
                    mode.id().rsplit('/').next().unwrap()
                ))
            }
            ["weather", name, rest @ ..] if rest.len() <= 1 => {
                let weather = match *name {
                    "clear" => Weather::Clear,
                    "rain" => Weather::Rain,
                    "snow" => Weather::Snow,
                    "storm" | "thunder" => Weather::Storm,
                    "fog" => Weather::Fog,
                    "blood_rain" => Weather::BloodRain,
                    _ => return Err("Unknown weather"),
                };
                let duration = rest
                    .first()
                    .map_or(Ok(6000), |v| v.parse::<i64>())
                    .map_err(|_| "Invalid duration")?;
                if duration <= 0 {
                    return Err("Duration must be positive");
                }
                self.weather_manager.override_weather(weather, duration, 1.);
                Ok(format!("Weather {name}"))
            }
            ["give", name, rest @ ..] if rest.len() <= 2 => {
                let id = self.lookup_id(name, false).ok_or("Unknown item")?;
                let count = rest
                    .first()
                    .map_or(Ok(1), |s| s.parse())
                    .map_err(|_| "Invalid count")?;
                let meta = rest
                    .get(1)
                    .map_or(Ok(0), |s| s.parse())
                    .map_err(|_| "Invalid metadata")?;
                if count == 0 || id == 0 {
                    return Err("Expected a positive item count");
                }
                let n = self
                    .inventory
                    .insert(ItemStack::with_meta(id, count, meta), &self.registry);
                Ok(format!("Added {} items", count - n))
            }
            ["place" | "gen" | "generate", feature, xyz @ ..] => {
                let pos = position(xyz, self.player.position).ok_or("Invalid position")?;
                let p = BlockPos::from_coords(pos.to_array());
                self.world.place_hanging_dungeon(feature, p)?;
                Ok(format!("Placed {feature} at {} {} {}", p.x, p.y, p.z))
            }
            ["setblock", x, y, z, name, rest @ ..] if rest.len() <= 1 => {
                let v = position(&[x, y, z], self.player.position)
                    .ok_or("Invalid position")?
                    .floor()
                    .as_ivec3();
                let p = BlockPos {
                    x: v.x,
                    y: v.y,
                    z: v.z,
                };
                if !(0..self.world.generator.world_type.height() as i32).contains(&p.y) {
                    return Err("Y outside world");
                }
                let id = self.lookup_id(name, true).ok_or("Unknown block")?;
                let m = rest
                    .first()
                    .map_or(Ok(0), |s| s.parse::<u8>())
                    .map_err(|_| "Invalid metadata")?;
                self.world
                    .ensure_chunk(p.chunk())
                    .map_err(|_| "Could not load chunk")?;
                self.world.set_block(p, id, m);
                Ok(format!("Block {} at {} {} {}", id, p.x, p.y, p.z))
            }
            ["summon", name, args @ ..] => {
                let (key, amount) = self.command_summon(name, args)?;
                Ok(match amount {
                    Some(n) => format!("Summoned {n} entities"),
                    None => format!("Summoned {}", Self::summon_name(key).1),
                })
            }
            ["kill"] | ["kill", "@s" | "@a" | "@p" | "@r"] => {
                if !self.player.dead {
                    self.player.health = 0;
                    self.player.dead = true;
                    self.on_death();
                    self.player.death_message = Some("messages.death.player.generic");
                }
                Ok("Player killed".into())
            }
            ["clear"] => {
                self.clear_inventory(None);
                Ok("Inventory cleared".into())
            }
            ["gamerule" | "gr", name, rest @ ..] if rest.len() <= 1 => {
                let name = if *name == "mobGriefing" {
                    "doMobGriefing"
                } else {
                    name
                };
                let shown = self.command_game_rule_value(name, rest.first().copied())?;
                Ok(if rest.is_empty() {
                    format!("Game rule {name} is set to {shown}")
                } else {
                    format!("Set game rule {name} to {shown}")
                })
            }
            _ => Err("Unknown command or invalid arguments. Use /help."),
        }
    }
    /// Clear inventory and armor slots, counting the slots that were occupied.
    pub fn clear_inventory(&mut self, filter: Option<ItemStack>) -> usize {
        let mut count = 0;
        for slot in self
            .inventory
            .slots
            .iter_mut()
            .chain(&mut self.player.armor)
        {
            if slot.is_some_and(|item| {
                filter.is_none_or(|filter| filter.id == item.id && filter.meta == item.meta)
            }) {
                *slot = None;
                count += 1;
            }
        }
        self.player.refresh_armor();
        count
    }
    pub fn world_spawn_position(&self) -> BlockPos {
        self.world.storage.as_ref().map_or_else(
            || BlockPos::from_coords(self.spawn_position.to_array()).offset(Direction::Down),
            |storage| BlockPos {
                x: storage.level.spawn_x,
                y: storage.level.spawn_y,
                z: storage.level.spawn_z,
            },
        )
    }

    pub fn set_world_spawn_position(&mut self, pos: BlockPos) {
        if let Some(storage) = &mut self.world.storage {
            storage.level.spawn_x = pos.x;
            storage.level.spawn_y = pos.y;
            storage.level.spawn_z = pos.z;
        }
        self.spawn_position = DVec3::new(
            f64::from(pos.x) + 0.5,
            f64::from(pos.y) + 1.,
            f64::from(pos.z) + 0.5,
        );
    }

    pub fn fill_blocks(
        &mut self,
        from: BlockPos,
        to: BlockPos,
        block: CommandBlock,
        mode: FillMode,
    ) -> Result<usize, &'static str> {
        let [lx, ly, lz] = [from.x.min(to.x), from.y.min(to.y), from.z.min(to.z)];
        let [hx, hy, hz] = [from.x.max(to.x), from.y.max(to.y), from.z.max(to.z)];
        let [dx, dy, dz] = [lx.abs_diff(hx), ly.abs_diff(hy), lz.abs_diff(hz)];
        if (dx as f32 * dy as f32 * dz as f32) as i32 > 32768 {
            return Err("The volume is too large");
        }
        if !(-32_000_000..=32_000_000).contains(&lx)
            || !(-32_000_000..=32_000_000).contains(&hx)
            || !(-32_000_000..=32_000_000).contains(&lz)
            || !(-32_000_000..=32_000_000).contains(&hz)
        {
            return Err("Position outside the world");
        }
        let bottom = ly.max(0);
        let top = hy.min(255);
        // BTA compares out-of-world cells as air and counts changes even though
        // writes fail. Only visit cells where the writes can have an effect.
        let rows = |low, high| (i64::from(high) - i64::from(low) + 1).max(0) as usize;
        let outside_rows = rows(ly, hy) - rows(bottom, top);
        let empty = Default::default();
        let mut changed = 0;
        if outside_rows > 0
            && (!block.matches_state(AIR, 0) || !World::command_tiles_equal(&block.data, &empty))
        {
            let width = dx as usize + 1;
            let depth = dz as usize + 1;
            changed = match &mode {
                FillMode::Filter(filter)
                    if !filter.matches_state(AIR, 0)
                        || !World::command_tiles_equal(&filter.data, &empty) =>
                {
                    0
                }
                FillMode::Hollow | FillMode::Outline => {
                    let end_rows = if ly == hy {
                        1
                    } else {
                        usize::from(!(0..=255).contains(&ly))
                            + usize::from(!(0..=255).contains(&hy))
                    };
                    let perimeter =
                        width * depth - width.saturating_sub(2) * depth.saturating_sub(2);
                    end_rows * width * depth + (outside_rows - end_rows) * perimeter
                }
                _ => outside_rows * width * depth,
            };
        }
        if bottom > top {
            return Ok(changed);
        }
        self.world
            .ensure_chunks(
                (lx >> 4..=hx >> 4)
                    .flat_map(|x| (lz >> 4..=hz >> 4).map(move |z| ChunkPos { x, z })),
            )
            .map_err(|_| "Could not load chunks")?;
        let air = CommandBlock {
            id: AIR,
            metadata: 0,
            data: Default::default(),
        };
        for x in lx..=hx {
            for y in bottom..=top {
                for z in lz..=hz {
                    let pos = BlockPos { x, y, z };
                    let id = self.world.block(pos);
                    let metadata = self.world.meta(pos);
                    let border = x == lx || x == hx || y == ly || y == hy || z == lz || z == hz;
                    if matches!(mode, FillMode::Outline) && !border {
                        continue;
                    }
                    let hollow = matches!(mode, FillMode::Hollow) && !border;
                    let current_data = self.world.command_tile_data(pos);
                    let (count_matches, write_matches) = match &mode {
                        FillMode::Filter(filter) => {
                            if !filter.matches_state(id, metadata) {
                                continue;
                            }
                            let equal = World::command_tiles_equal(&current_data, &filter.data);
                            // BTA uses different tile predicates for its count and write.
                            (
                                filter.data.is_empty() || equal,
                                !filter.data.is_empty() || equal,
                            )
                        }
                        _ => (true, true),
                    };
                    let next = if hollow { &air } else { &block };
                    let differs = if hollow {
                        id != AIR
                    } else {
                        !next.matches_state(id, metadata)
                            || !World::command_tiles_equal(&current_data, &next.data)
                    };
                    if differs && count_matches {
                        changed += 1;
                        if id != AIR && (hollow || matches!(mode, FillMode::Destroy)) {
                            inventory::world_break_drops(
                                &self.registry,
                                id,
                                metadata,
                                &mut self.drop_rng,
                            );
                        }
                    }
                    if write_matches {
                        self.world.set_command_block(
                            pos,
                            next.id,
                            next.metadata as u8,
                            next.data.clone(),
                        );
                    }
                }
            }
        }
        Ok(changed)
    }

    pub fn command_heal(&mut self, target: &str, amount: i32) -> Option<usize> {
        if !(0..=32768).contains(&amount) {
            return None;
        }
        match target {
            "@a" | "@s" | "@p" | "@r" => Some(usize::from(self.command_heal_local(amount))),
            "@e" => Some(
                usize::from(self.command_heal_local(amount))
                    + self.entities.heal_mobs(None, amount)?,
            ),
            _ => self
                .entities
                .heal_mobs(Some(target.strip_prefix("entity.")?.parse().ok()?), amount),
        }
    }
    /// `/heal` sets health directly and does not start the ordinary healing flash.
    pub fn command_heal_local(&mut self, amount: i32) -> bool {
        if !(0..=32768).contains(&amount) || self.player.death_ticks().is_some_and(|n| n > 20) {
            return false;
        }
        let before = self.player.health;
        self.player.health = before.wrapping_add(amount).clamp(0, 20);
        if self.player.health > 0 && self.player.dead {
            self.player.revive();
            self.death_processed = false;
        }
        self.player.health != before
    }
    pub fn world_spawn_teleport_position(&mut self) -> Option<[f64; 3]> {
        let p = self.world_spawn_position();
        self.world.ensure_chunk(p.chunk()).ok()?;
        let y = (1..256)
            .rev()
            .find(|&y| {
                let block = self.world.block(BlockPos { y, ..p });
                self.world.blocks.material_blocks_motion(block)
                    || self.world.blocks.is_liquid(block)
            })
            .map_or(-1, |y| y + 1);
        Some([f64::from(p.x) + 0.5, f64::from(y), f64::from(p.z) + 0.5])
    }
    pub fn command_game_rule_value(
        &mut self,
        name: &str,
        value: Option<&str>,
    ) -> Result<String, &'static str> {
        let default = match name {
            "keepInventory" | "allowSprinting" | "treecapitator" | "dwarfMode"
            | "doInstantHealing" => Tag::Byte(0),
            "allowSleeping"
            | "doNightmares"
            | "doSeasonalGrowth"
            | "doMobGriefing"
            | "doExplosionGriefing"
            | "doWeatherCycle"
            | "doDaylightCycle"
            | "doFireBurn"
            | "doLightningBurn"
            | "doMobSpawning" => Tag::Byte(1),
            "randomTickSpeed" => Tag::Int(4),
            "itemDespawnDelay" => Tag::Int(600),
            "playerItemDespawnDelay" => Tag::Int(720),
            "fireSpread" => Tag::String("all".into()),
            _ => return Err("Unknown game rule"),
        };
        let tag = if let Some(value) = value {
            let parsed = match default {
                Tag::Byte(_) => match value {
                    "true" => Tag::Byte(1),
                    "false" => Tag::Byte(0),
                    _ => return Err("Expected true or false"),
                },
                Tag::Int(default) => {
                    Tag::Int(value.trim_matches(['"', '\'']).parse().unwrap_or(default))
                }
                Tag::String(_) => {
                    let lower = value.trim_matches(['"', '\'']).to_ascii_lowercase();
                    if !matches!(lower.as_str(), "all" | "foliage" | "none") {
                        return Err("Expected all, foliage, or none");
                    }
                    Tag::String(lower)
                }
                _ => unreachable!(),
            };
            self.game_rules.insert(name.into(), parsed.clone());
            if let Some(storage) = &mut self.world.storage {
                storage.level.game_rules.insert(name.into(), parsed.clone());
            }
            parsed
        } else if matches!(default, Tag::String(_))
            && self.rule_tag(name).is_none()
            && let Some(Tag::Byte(enabled)) = self.rule_tag("doFireSpread")
        {
            Tag::String(if *enabled == 0 { "none" } else { "all" }.into())
        } else {
            self.rule_tag(name)
                .filter(|tag| std::mem::discriminant(*tag) == std::mem::discriminant(&default))
                .cloned()
                .unwrap_or(default)
        };
        let shown = match tag {
            Tag::Byte(v) => (v != 0).to_string(),
            Tag::Int(v) => v.to_string(),
            Tag::String(v) => v.to_ascii_uppercase(),
            _ => unreachable!(),
        };
        Ok(shown)
    }

    pub(super) fn rule_tag(&self, name: &str) -> Option<&Tag> {
        self.game_rules
            .get(name)
            .or_else(|| self.world.storage.as_ref()?.level.game_rules.get(name))
            .or_else(|| {
                (name == "doMobGriefing")
                    .then(|| self.rule_tag("mobGriefing"))
                    .flatten()
            })
    }
    pub(super) fn rule_or(&self, name: &str, default: bool) -> bool {
        let name = if name == "mobGriefing" {
            "doMobGriefing"
        } else {
            name
        };
        match self.rule_tag(name) {
            Some(Tag::Byte(value)) => *value != 0,
            _ => default,
        }
    }
    pub(super) fn rule_integer(&self, name: &str, default: i32) -> i32 {
        match self.rule_tag(name) {
            Some(Tag::Int(value)) => *value,
            _ => default,
        }
    }
    pub fn allows_sprinting(&self) -> bool {
        self.rule_or("allowSprinting", false) && !self.player.flying
    }
    fn teleport(&mut self, p: DVec3) -> Result<String, &'static str> {
        self.world
            .ensure_chunk(column(p))
            .map_err(|_| "Could not load chunk")?;
        self.command(InputCommand::Teleport(p.to_array()))
            .map_err(|_| "Could not load chunk")?;
        Ok(format!("Position {} {} {}", p.x, p.y, p.z))
    }
    fn lookup_id(&self, name: &str, block: bool) -> Option<u16> {
        let key = name.strip_prefix("minecraft:").unwrap_or(name);
        let numeric = key.parse::<u16>().ok();
        let matches = |id: u16, registered: &str| {
            numeric == Some(id)
                || registered.strip_prefix("minecraft:").is_some_and(|k| {
                    k == key || k.split_once('/').is_some_and(|(_, suffix)| suffix == key)
                })
        };
        if block {
            if key == "air" || key == "block/air" || numeric == Some(0) {
                return Some(0);
            }
            self.registry
                .blocks
                .iter()
                .find(|b| matches(b.id, &b.namespace_id))
                .map(|b| b.id)
                .or_else(|| {
                    self.registry
                        .items
                        .iter()
                        .find(|i| i.block_id.is_some() && matches(i.id, &i.namespace_id))
                        .and_then(|i| i.block_id)
                })
                .or_else(|| numeric.filter(|n| self.world.blocks.palette.contains(n)))
        } else {
            self.registry
                .items
                .iter()
                .find(|i| matches(i.id, &i.namespace_id))
                .map(|i| i.id)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // CMD-07: CommandSummon only accepts amount after all three coordinates.
    #[test]
    fn summon_and_drop_stack_commands() {
        {
            let mut sim = Sim::new(World::new(17, WorldType::Empty)).unwrap();
            for suffix in ["3", "1 8 2 0", "1 8 2 256", "1 8 2 +2", "1 8 2 3 extra"] {
                let command = format!("summon pig {suffix}");
                let words: Vec<_> = command.split_whitespace().collect();
                assert!(sim.run_command(&words).is_err());
            }
            assert_eq!(sim.entities.positions().count(), 0);
            for amount in [1, 3, 255] {
                assert_eq!(
                    sim.execute_command(&format!("/summon Minecraft:Pig 1 8 2 {amount}")),
                    [format!("Summoned {amount} entities")]
                );
            }
            assert_eq!(sim.entities.positions().count(), 259);
            assert!(
                sim.entities
                    .positions()
                    .all(|p| p == DVec3::new(1., 8., 2.))
            );
        }
        {
            let mut sim = Sim::new(World::new(17, WorldType::Empty)).unwrap();
            let index = sim.inventory.active_slot_index();
            let item = ItemStack::new(1, 9);
            sim.inventory.slots[index] = Some(item);
            sim.command(InputCommand::DropStack).unwrap();
            assert!(sim.inventory.slots[index].is_none());
            assert!(
                sim.entities
                    .render_states()
                    .any(|entity| entity.kind == crate::entities::EntityKind::Dropped(item))
            );
        }
    }
}
