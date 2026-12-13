//! Entity-side state for `Entity.interact` and `Item.useOnEntity`.

use super::*;

/// Mutable access to one live actor's saved fields, random and pose.
pub(crate) struct ActorHandle<'a> {
    pub data: &'a mut Compound,
    pub rng: &'a mut JavaRandom,
    pub position: DVec3,
    pub hurt_ticks: u8,
    hearts_flash: &'a mut u8,
}
impl ActorHandle<'_> {
    pub(crate) fn health(&self) -> Option<i16> {
        match self.data.get("Health") {
            Some(Tag::Short(h)) => Some(*h),
            _ => None,
        }
    }
    /// `Mob.heal`.
    pub(crate) fn heal(&mut self, amount: i16, max: i16) {
        let Some(h) = self.health().filter(|h| *h > 0) else {
            return;
        };
        self.data.insert(
            "Health".into(),
            Tag::Short(h.saturating_add(amount).min(max)),
        );
        *self.hearts_flash = 10;
    }
}

impl Entities {
    pub(crate) fn first_passive_in(&self, pos: crate::BlockPos, kind: MobKind) -> Option<u64> {
        let area = Aabb {
            min_x: pos.x as f64,
            min_y: pos.y as f64,
            min_z: pos.z as f64,
            max_x: pos.x as f64 + 1.,
            max_y: pos.y as f64 + 1.,
            max_z: pos.z as f64 + 1.,
        };
        self.list
            .iter()
            .find(|e| e.state.kind == EntityKind::Passive(kind) && e.bounds().intersects(&area))
            .map(|e| e.state.id)
    }

    pub(crate) fn shear_sheep(&mut self, id: u64) -> bool {
        let Some(actor) = self.actor(id) else {
            return false;
        };
        if actor.data.get("Sheared") == Some(&Tag::Byte(1)) {
            return false;
        }
        actor.data.insert("Sheared".into(), Tag::Byte(1));
        let color = match actor.data.get("Color") {
            Some(&Tag::Byte(n)) => i16::from(n & 15),
            _ => 0,
        };
        let count = 2 + actor.rng.next_int_bounded(3);
        self.shear_drops(id, ItemStack::with_meta(110, 1, color), count);
        true
    }

    /// Health and `heartsFlashTime` of a live mob, for the vehicle health bar.
    pub(crate) fn health_flash(&self, id: u64) -> Option<(i32, u8)> {
        macro_rules! find {
            ($group:expr) => {
                if let Some(e) = $group.iter().find(|e| e.state.id == id) {
                    return match e.original.get("Health") {
                        Some(Tag::Short(h)) => Some((i32::from(*h), e.hearts_flash)),
                        _ => None,
                    };
                }
            };
        }
        find!(self.list);
        find!(self.hostiles);
        find!(self.extra);
        None
    }
    pub(crate) fn actor(&mut self, id: u64) -> Option<ActorHandle<'_>> {
        macro_rules! find {
            ($group:expr) => {
                if let Some(e) = $group.iter_mut().find(|e| e.state.id == id) {
                    return Some(ActorHandle {
                        data: &mut e.original,
                        rng: &mut e.rng,
                        position: e.state.position,
                        hurt_ticks: e.state.hurt_ticks,
                        hearts_flash: &mut e.hearts_flash,
                    });
                }
            };
        }
        find!(self.list);
        find!(self.hostiles);
        find!(self.extra);
        None
    }
    /// `Entity.dropItem(stack, 1.0f)` followed by the shear scatter that
    /// `MobSheep` and `MobChicken` add from the animal's random. `EntityItem`'s
    /// own `Math.random` spread is not reproducible, so only its fixed lift remains.
    pub(crate) fn shear_drops(&mut self, id: u64, stack: ItemStack, count: i32) {
        let Some(actor) = self.actor(id) else { return };
        let position = actor.position + DVec3::Y;
        let mut velocities = Vec::with_capacity(count.max(0) as usize);
        for _ in 0..count {
            let y = f64::from(actor.rng.next_float() * 0.05);
            let x = f64::from((actor.rng.next_float() - actor.rng.next_float()) * 0.1);
            let z = f64::from((actor.rng.next_float() - actor.rng.next_float()) * 0.1);
            velocities.push(DVec3::new(x, 0.2 + y, z));
        }
        for v in velocities {
            self.spawn(EntityKind::Dropped(stack), position, v);
        }
    }
    /// `ICapturable.onCaptured()` then `ItemJar.tryCaptureEntity`'s result item.
    /// A cluster's last firefly is removed without producing a lantern.
    pub(crate) fn capture_in_jar(&mut self, id: u64) -> Option<u16> {
        let i = self.extra.iter().position(|e| e.state.id == id)?;
        let e = &mut self.extra[i];
        match e.state.kind {
            WorldEntityKind::Mob(MobSpecies::Butterfly) => {
                let color = match e.original.get("Color") {
                    Some(Tag::Byte(c)) => *c,
                    _ => 0,
                };
                self.extra.remove(i);
                Some(16539 + (color.clamp(0, 3) as u16))
            }
            WorldEntityKind::Mob(MobSpecies::FireflyCluster) => {
                let count = match e.original.get("FireflyCount") {
                    Some(Tag::Int(n)) => *n,
                    _ => 0,
                } - 1;
                e.original.insert("FireflyCount".into(), Tag::Int(count));
                let color = match e.original.get("colour") {
                    Some(Tag::Byte(c)) => *c,
                    _ => 0,
                };
                if count == 0 {
                    self.extra.remove(i);
                }
                (count != 0).then_some(match color {
                    2 => 16521,
                    1 => 16522,
                    3 => 16523,
                    _ => 16520,
                })
            }
            _ => None,
        }
    }
}
