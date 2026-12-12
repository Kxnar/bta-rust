use super::*;
use crate::entities::WorldEntityKind;
use bta_core::nbt::NbtTag as Tag;

const COMMANDS: &str = "/gamemode /time /weather /tp /give /setblock /seed /summon /kill /clear /gamerule /spawn /spawnpoint /heal /difficulty /score /fill /help";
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
    (p.is_finite() && p.abs().max_element() < 30_000_000.).then_some(p)
}
impl Sim {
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
            ["spawn"] => self.teleport(self.respawn_position()),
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
            ["heal", rest @ ..] if rest.len() <= 1 => {
                let hp = rest
                    .first()
                    .map_or(Ok(20), |s| s.parse::<i32>())
                    .map_err(|_| "Invalid health")?;
                if hp <= 0 {
                    return Err("Expected a positive health amount");
                }
                self.player.heal(hp);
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
                let creative = match *mode {
                    "0" | "survival" | "s" => false,
                    "1" | "creative" | "c" => true,
                    _ => return Err("Expected survival or creative"),
                };
                self.player.creative = creative;
                if !creative {
                    self.player.flying = false;
                }
                Ok(format!(
                    "Gamemode {}",
                    if creative { "creative" } else { "survival" }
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
                    .insert(ItemStack { id, count, meta }, &self.registry);
                Ok(format!("Added {} items", count - n))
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
            ["summon", name, xyz @ ..] => {
                let k = WorldEntityKind::from_key(name).ok_or("Unknown entity")?;
                let p = if xyz.is_empty() {
                    self.player.position
                } else {
                    position(xyz, self.player.position).ok_or("Invalid position")?
                };
                self.world
                    .ensure_chunk(column(p))
                    .map_err(|_| "Could not load chunk")?;
                let id = self.entities.spawn_extended(k, p, DVec3::ZERO);
                self.entities.spawn_init(&self.world, id);
                Ok(format!("Summoned {} ({id})", k.key()))
            }
            ["kill"] => {
                self.player.health = 0;
                self.player.dead = true;
                self.on_death();
                Ok("Player killed".into())
            }
            ["clear"] => {
                self.inventory.slots.fill(None);
                self.player.armor.fill(None);
                self.player.refresh_armor();
                Ok("Inventory cleared".into())
            }
            ["gamerule", name, rest @ ..] if rest.len() <= 1 => {
                let default = match *name {
                    "keepInventory" | "doInstantHealing" | "treecapitator" | "allowSprinting" => {
                        false
                    }
                    "allowSleeping"
                    | "mobGriefing"
                    | "doWeatherCycle"
                    | "doDaylightCycle"
                    | "doMobSpawning"
                    | "doMobGriefing"
                    | "doExplosionGriefing" => true,
                    _ => return Err("Unknown game rule"),
                };
                if let Some(value) = rest.first() {
                    let enabled = match *value {
                        "true" => true,
                        "false" => false,
                        _ => return Err("Expected true or false"),
                    };
                    self.game_rules
                        .insert((*name).into(), Tag::Byte(i8::from(enabled)));
                    if let Some(store) = &mut self.world.storage {
                        store
                            .level
                            .game_rules
                            .insert((*name).into(), Tag::Byte(i8::from(enabled)));
                    }
                }
                Ok(format!("{name} {}", self.rule_or(name, default)))
            }
            _ => Err("Unknown command or invalid arguments. Use /help."),
        }
    }
    /// A `GameRuleInteger`, saved as an int.
    pub(super) fn rule_int(&self, name: &str, default: i32) -> i32 {
        match self
            .game_rules
            .get(name)
            .or_else(|| self.world.storage.as_ref()?.level.game_rules.get(name))
        {
            Some(Tag::Int(n)) => *n,
            _ => default,
        }
    }
    /// `playerItemDespawnDelay` (seconds) in ticks.
    pub(super) fn player_item_lifetime(&self) -> u32 {
        self.rule_int("playerItemDespawnDelay", 720).max(0) as u32 * 20
    }
    pub(super) fn rule_or(&self, name: &str, default: bool) -> bool {
        self.game_rules
            .get(name)
            .or_else(|| self.world.storage.as_ref()?.level.game_rules.get(name))
            .map_or(default, |t| t == &Tag::Byte(1))
    }
    fn teleport(&mut self, p: DVec3) -> Result<String, &'static str> {
        self.world
            .ensure_chunk(column(p))
            .map_err(|_| "Could not load chunk")?;
        self.command(InputCommand::Teleport(p.to_array()));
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
