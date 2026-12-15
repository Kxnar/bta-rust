//! Player portal transit: `Player.handlePortal`, `PlayerLocal`'s portal charge,
//! `Minecraft.usePortal` and `PortalHandler.teleportEntity`.

use super::*;
use crate::portal::{self, PortalDestination};

/// Materials whose `Material.isSolid()` is false in BTA 8.0.1.
const NON_SOLID_MATERIALS: [&str; 10] = [
    "air",
    "water",
    "lava",
    "plant",
    "fire",
    "decoration",
    "top_snow",
    "top_ash",
    "portal",
    "acid",
];

/// Blocks overlapped by `Entity.checkInsideTiles` (the box inset by 0.001).
fn inside_tiles(b: Aabb) -> impl Iterator<Item = BlockPos> {
    let lo = |v: f64| (v + 0.001).floor() as i32;
    let hi = |v: f64| (v - 0.001).floor() as i32;
    let (x0, y0, z0) = (lo(b.min_x), lo(b.min_y), lo(b.min_z));
    let (x1, y1, z1) = (hi(b.max_x), hi(b.max_y), hi(b.max_z));
    (x0..=x1).flat_map(move |x| {
        (y0..=y1).flat_map(move |y| (z0..=z1).map(move |z| BlockPos { x, y, z }))
    })
}

impl Sim {
    /// `PlayerLocal.onLivingUpdate`'s portal charge, using the contact recorded
    /// on the previous tick, followed by this tick's `checkInsideTiles` contact.
    /// Creative and Spectator travel on the first charged tick.
    pub(super) fn tick_portal(&mut self) {
        self.prev_time_in_portal = self.time_in_portal;
        self.portal_charging = self.in_portal;
        if self.in_portal {
            self.time_in_portal += 0.0125;
            if self.time_in_portal >= 1.0 || self.player.gamemode.has_instant_portal_travel() {
                self.time_in_portal = 1.0;
                self.portal_cooldown = 10;
                // BlockLogicPortal.targetDimension is the Nether: from there, go home.
                self.portal_request = Some(if self.dimension == 1 { 0 } else { 1 });
            }
            self.in_portal = false;
        } else {
            if self.time_in_portal > 0.0 {
                self.time_in_portal -= 0.05;
            }
            if self.time_in_portal < 0.0 {
                self.time_in_portal = 0.0;
            }
        }
        self.portal_cooldown = self.portal_cooldown.saturating_sub(1);
        if self.player.dead {
            return;
        }
        // BlockLogicPortal.onEntityCollision -> Player.handlePortal.
        let touched = inside_tiles(self.player.bounds())
            .filter(|&p| self.world.block(p) == PORTAL_NETHER)
            .last();
        if let Some(p) = touched {
            if self.portal_cooldown > 0 {
                self.portal_cooldown = 10;
            } else {
                self.portal_color = portal::color_from_meta(self.world.meta(p));
                self.in_portal = true;
            }
        }
    }

    /// True on ticks where standing in a portal advanced the charge
    /// (`PlayerLocal` then closes any open container screen).
    pub fn portal_charging(&self) -> bool {
        self.portal_charging
    }

    /// The charge finished and `use_portal` should run this tick.
    pub fn portal_travel_requested(&self) -> bool {
        self.portal_request.is_some()
    }

    /// `BlockLogicPortal.onEntityCollision` for dropped dye: recolour the
    /// portal and consume one dye when the colour differs.
    pub(super) fn recolor_portals_with_dye(&mut self) {
        let world = &mut self.world;
        self.entities.visit_dropped(|bounds, item| {
            if item.id != DYE {
                return;
            }
            for p in inside_tiles(bounds) {
                if item.count == 0 {
                    return;
                }
                if world.block(p) != PORTAL_NETHER {
                    continue;
                }
                let color = portal::color_from_dye_item(item.meta as u16);
                if portal::color_from_meta(world.meta(p)) != color {
                    world.set_portal_color(p, color);
                    item.count -= 1;
                }
            }
        });
    }

    /// `Minecraft.usePortal` followed by `PortalHandler.teleportEntity`.
    /// Returns false when no travel was requested.
    pub fn use_portal(&mut self) -> io::Result<bool> {
        let Some(dimension) = self.portal_request.take() else {
            return Ok(false);
        };
        let from = self.world.generator.world_type;
        let scale = if dimension == 1 { 0.125 } else { 8.0 };
        // `moveTo(x, y, z)` receives the eye-level `y`, so Java raises the feet
        // by `heightOffset` before the destination search.
        // Minecraft.usePortal removes a ridden pig from the old world and
        // remounts it at the player's arrival.
        let mount = self
            .mounted
            .filter(|&id| self.entities.is_pig(id))
            .and_then(|id| self.entities.take_record(id));
        if mount.is_some() {
            self.mounted = None;
        }
        let p = self.player.position;
        let feet = DVec3::new(p.x * scale, p.y + portal::PLAYER_HEIGHT_OFFSET, p.z * scale);
        self.record_dimension_transition(feet);
        self.switch_dimension(
            PortalDestination {
                dimension,
                position: feet,
            },
            false,
        )?;
        let to = self.world.generator.world_type;
        let scaled_y = portal::scaled_portal_y(from, to, feet.y);
        let color = Some(self.portal_color);
        let mut exit = self
            .world
            .find_portal_exit(feet.x, feet.z, scaled_y, color)?;
        if exit.is_none() {
            let orientation = self.portal_rng.next_int_bounded(4);
            let solid = self.material_solid_table();
            let table = self.world.blocks.clone();
            self.world
                .generate_portal(
                    feet.x,
                    feet.z,
                    scaled_y,
                    color,
                    orientation,
                    |id| match solid.get(usize::from(id)) {
                        Some(&Some(s)) => s,
                        _ => table.is_solid(id),
                    },
                )?;
            exit = self
                .world
                .find_portal_exit_resident(feet.x, feet.z, scaled_y, color)?;
        }
        if let Some(exit) = exit {
            self.player.position = exit;
            self.player.pitch = 0.0;
            self.player.velocity = DVec3::ZERO;
            self.player.fall_distance = 0.0;
        }
        self.world.ensure_chunk(column(self.player.position))?;
        self.sync_chunk_entities();
        if let Some(record) = mount {
            // `mount.moveTo(player.x, player.y, player.z)`: Java's player `y` is
            // at eye level and a pig's height offset is zero.
            let at = self.player.position + DVec3::Y * portal::PLAYER_HEIGHT_OFFSET;
            self.mounted = self.entities.load_at(&record, at);
        }
        self.save_dirty_chunks()?;
        Ok(true)
    }

    fn material_solid_table(&self) -> Vec<Option<bool>> {
        let max = self.registry.blocks.iter().map(|b| b.id).max().unwrap_or(0);
        let mut table = vec![None; usize::from(max) + 1];
        for b in &self.registry.blocks {
            let material = b.material.to_ascii_lowercase();
            table[usize::from(b.id)] = Some(!NON_SOLID_MATERIALS.contains(&material.as_str()));
        }
        table
    }
}
