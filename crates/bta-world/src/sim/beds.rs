//! Beds, waking and respawning: `BlockLogicBed`, `Player.sleepInBedAt`,
//! `Player.wakeUpPlayer` and `Minecraft.respawn`.

use super::*;
use crate::WorldType;

const BED: u16 = 610;
const OCCUPIED: u8 = 4;
const HEAD: u8 = 8;

/// `WorldType.getRespawnLocation` is empty for these types.
const fn keeps_spawn_column(kind: WorldType) -> bool {
    matches!(
        kind,
        WorldType::Debug
            | WorldType::Empty
            | WorldType::Flat
            | WorldType::OverworldSkyblock
            | WorldType::OverworldIndev
    )
}

impl Sim {
    pub fn sleep_at(&mut self, p: BlockPos) {
        let m = self.world.meta(p);
        let dir = crate::redstone::repeater_input(m);
        let (head, foot) = if m & HEAD == 0 {
            (p.offset(dir), p)
        } else {
            (p, p.offset(dir.opposite()))
        };
        if self.world.block(head) != BED || self.world.block(foot) != BED {
            return;
        }
        if self.world.generator.world_type.is_nether() {
            self.world.set_block(head, AIR, 0);
            self.world.set_block(foot, AIR, 0);
            self.award("sleep_nether");
            // BlockLogicBed: a flaming blast with no exploder.
            let blast = crate::entities::Blast {
                source: crate::entities::BlastSource::World,
                flaming: true,
            };
            self.explode_from(effects::center(p), 5., blast);
            return;
        }
        // BlockLogicBed.onInteracted: the bit counts only while somebody sleeps
        // in this bed; otherwise it is cleared and the use goes on (WORLD-42).
        let data = self.world.meta(head);
        if data & OCCUPIED != 0 {
            if self.player.sleeping && self.player.sleep_pos == Some(head) {
                self.feedback.push("This bed is occupied.".into());
                return;
            }
            self.world.set_block(head, BED, data & !OCCUPIED);
        }
        // Player.sleepInBedAt.
        let corner = DVec3::new(head.x.into(), head.y.into(), head.z.into());
        if self.player.dead
            || self.player.sleeping
            || (self.player.position - corner).abs().max_element() > 3.
        {
            return;
        }
        if self.player.sleep_pos != Some(head) && self.bed_spawn != Some(head) {
            self.feedback.push("Respawn point set.".into());
            self.bed_spawn = Some(head);
        }
        if !self.rule_or("allowSleeping", true) {
            self.feedback.push("Sleeping is disabled.".into());
            return;
        }
        if self.sky_darkness(0.) < 4 && self.weather().current != Weather::Storm {
            self.feedback
                .push("You can only sleep at night or during thunderstorms.".into());
            return;
        }
        let center = effects::center(head);
        if self.entities.extended_entities().any(|e| {
            matches!(e.pose.kind,entities::WorldEntityKind::Mob(k) if (k as u8)<30)
                && (e.pose.position - center)
                    .abs()
                    .cmple(DVec3::new(8., 5., 8.))
                    .all()
        }) {
            self.feedback.push("It's not safe to sleep here.".into());
            return;
        }
        // Player.setPlayerSleeping: lie down towards the head of the bed (WORLD-22).
        self.dismount();
        let (x, z) = match data & 3 {
            0 => (0.5, 0.9),
            1 => (0.1, 0.5),
            2 => (0.5, 0.1),
            _ => (0.9, 0.5),
        };
        self.player.sleeping = true;
        self.player.sleep_ticks = 0;
        self.player.sleep_pos = Some(head);
        self.player.position = corner + DVec3::new(x, 0.9375, z);
        self.player.velocity = DVec3::ZERO;
        self.world
            .set_block(head, BED, self.world.meta(head) | OCCUPIED);
    }

    pub fn drain_feedback(&mut self) -> Vec<String> {
        std::mem::take(&mut self.feedback)
    }

    /// `BlockLogicBed.getNearestEmptyTilePos`: the first standing place around
    /// the head, then around the foot, at the bed's own height (WORLD-21).
    fn bed_exit(&self, head: BlockPos) -> Option<BlockPos> {
        let toward_head = crate::redstone::repeater_input(self.world.meta(head));
        [head, head.offset(toward_head.opposite())]
            .into_iter()
            .find_map(|c| {
                (c.x - 1..=c.x + 1)
                    .flat_map(|x| (c.z - 1..=c.z + 1).map(move |z| BlockPos { x, y: c.y, z }))
                    .find(|&q| {
                        crate::redstone::normal_cube(&self.world, q.offset(Direction::Down))
                            && self.world.block(q) == AIR
                            && self.world.block(q.offset(Direction::Up)) == AIR
                    })
            })
    }

    /// `Player.wakeUpPlayer(true, true)`. The bed stays recorded, as in Java:
    /// using the same bed again does not report a new respawn point.
    pub fn wake_up(&mut self) {
        if !self.player.sleeping {
            return;
        }
        self.player.sleeping = false;
        self.player.sleep_ticks = 0;
        let Some(head) = self.player.sleep_pos else {
            return;
        };
        if self.world.block(head) != BED {
            return;
        }
        self.world
            .set_block(head, BED, self.world.meta(head) & !OCCUPIED);
        let exit = self
            .bed_exit(head)
            .unwrap_or_else(|| head.offset(Direction::Up));
        self.player.position = standing_at(exit, 0.1);
    }

    /// `Player.readAdditionalSaveData` wakes a player saved in bed, taking the
    /// cell they lie in as the bed (SAVE-03).
    pub(super) fn wake_loaded_player(&mut self) -> io::Result<()> {
        if !self.player.sleeping {
            return Ok(());
        }
        let bed = BlockPos::from_coords(self.player.position.to_array());
        self.ensure_bed_chunks(bed)?;
        self.player.sleep_pos = Some(bed);
        self.wake_up();
        Ok(())
    }

    fn ensure_bed_chunks(&mut self, bed: BlockPos) -> io::Result<()> {
        self.world
            .ensure_chunks([(-3, -3), (3, -3), (-3, 3), (3, 3), (0, 0)].map(|(x, z)| {
                BlockPos {
                    x: bed.x + x,
                    y: bed.y,
                    z: bed.z + z,
                }
                .chunk()
            }))
    }

    pub(super) fn tick_sleep(&mut self) {
        let Some(head) = self.player.sleep_pos.filter(|_| self.player.sleeping) else {
            return;
        };
        if self.world.block(head) != BED || self.player.dead {
            self.wake_up();
            return;
        }
        self.player.sleep_ticks = self.player.sleep_ticks.saturating_add(1);
        // Player.onLivingUpdate: daylight wakes a sleeper unless it is storming.
        if self.sky_darkness(0.) < 4 && self.weather().current != Weather::Storm {
            self.wake_up();
            return;
        }
        if self.player.sleep_ticks < 100 {
            return;
        }
        let tomorrow = self.seasons.time.saturating_add(24000);
        let sunrise = 6000 - (24000. * self.seasons.day_length()) as i64 / 2;
        self.seasons.time = tomorrow - tomorrow % 24000 + sunrise + 1000;
        self.wake_up();
        // World.wakeUpAllPlayers clears weather that makes rain particles.
        if matches!(
            self.weather().current,
            Weather::Rain | Weather::Storm | Weather::BloodRain
        ) {
            let clear = Weather::default_for(self.world.generator.world_type);
            self.weather_manager
                .override_from_command(clear, None, None);
        }
    }

    /// `Minecraft.respawn`.
    pub(super) fn respawn(&mut self) -> io::Result<()> {
        // A dimension without respawning sends the player home first (WORLD-39).
        if self.dimension == 1
            && self.world.generator.world_type.is_nether()
            && self.world.storage.is_some()
        {
            let p = self.player.position;
            let position = DVec3::new(p.x * 8., p.y, p.z * 8.);
            self.record_dimension_transition(position);
            self.travel_to(portal::PortalDestination {
                dimension: 0,
                position,
            })?;
        }
        // Player.getValidBedSpawnCoordinates.
        let mut bed_exit = None;
        if let Some(bed) = self.bed_spawn {
            self.ensure_bed_chunks(bed)?;
            if self.world.block(bed) == BED {
                bed_exit = self.bed_exit(bed);
            }
            if bed_exit.is_none() {
                self.bed_spawn = None;
                self.feedback
                    .push("Your home bed was missing or obstructed.".into());
            }
        }
        self.find_respawn_column()?;
        let old = std::mem::replace(&mut self.player, Player::new(self.spawn_position));
        self.player.flight_speed = old.flight_speed;
        // Minecraft.respawn carries the game mode over (WORLD-40).
        self.player.gamemode = old.gamemode;
        if self.rule("keepInventory") {
            self.player.armor = old.armor;
            self.player.refresh_armor();
        }
        if let Some(exit) = bed_exit {
            self.player.position = standing_at(exit, f64::from(0.1f32));
        } else {
            self.player.yaw = 180.;
            self.world.ensure_chunk(column(self.spawn_position))?;
            self.raise_player();
        }
        self.death_processed = false;
        self.screen = None;
        self.mining = None;
        let at = column(self.player.position);
        self.world.ensure_chunks((-1..=1).flat_map(|z| {
            (-1..=1).map(move |x| ChunkPos {
                x: at.x + x,
                z: at.z + z,
            })
        }))?;
        self.sync_chunk_entities();
        Ok(())
    }

    /// `Entity.resetPos`: climb until the body is clear of collision boxes.
    pub(super) fn raise_player(&mut self) {
        while self.player.position.y > 0.
            && !physics::obstacles(&self.world, self.player.bounds()).is_empty()
        {
            self.player.position.y += 1.;
        }
    }

    /// `WorldType.getRespawnLocation`: wander from the saved spawn to a column
    /// with a block there, and save it as the world spawn (WORLD-20).
    fn find_respawn_column(&mut self) -> io::Result<()> {
        let kind = self.world.generator.world_type;
        if keeps_spawn_column(kind) {
            return Ok(());
        }
        let saved = self.world_spawn_position();
        let mut spawn = saved;
        if spawn.y <= 0 {
            spawn.y = kind.ocean_y() as i32;
        }
        // Java loops forever over a void; give up and keep the saved column.
        for _ in 0..4096 {
            self.world.ensure_chunk(spawn.chunk())?;
            // World.getTopBlock: air at the spawn height leaves the block below.
            if self.world.block(spawn) != AIR
                || self.world.block(spawn.offset(Direction::Down)) != AIR
            {
                if spawn != saved {
                    self.set_world_spawn_position(spawn);
                }
                return Ok(());
            }
            let rng = &mut self.drop_rng;
            let mut step = || rng.next_int_bounded(8) - rng.next_int_bounded(8);
            spawn.x += step();
            spawn.z += step();
        }
        Ok(())
    }

    /// `Player.onLivingUpdate` forgets a death point the player comes back to.
    pub(super) fn tick_last_death(&mut self) {
        if !self.player.dead
            && let Some(p) = self.last_death
            && self
                .player
                .position
                .distance(DVec3::new(p.x.into(), p.y.into(), p.z.into()))
                < 8.
        {
            self.last_death = None;
        }
    }
}

fn standing_at(p: BlockPos, rise: f64) -> DVec3 {
    DVec3::new(
        f64::from(p.x) + 0.5,
        f64::from(p.y) + rise,
        f64::from(p.z) + 0.5,
    )
}
