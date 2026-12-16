//! WEATHER-05: `EntityLightning`, the weather entity behind a strike.
use super::*;
use crate::entities::{DamageType, Hurt, MobSpecies, WorldEntityKind};
use bta_core::rng::JavaRandom;

struct Bolt {
    at: BlockPos,
    life: i32,
    flashes: i32,
    /// Shape of the drawn bolt; each new flash picks another.
    seed: i64,
    rng: JavaRandom,
}

/// A bolt shown this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VisibleBolt {
    pub at: BlockPos,
    pub seed: i64,
}

/// `World.weatherEffects` and `World.lightningFlicker`.
pub(super) struct Lightning {
    bolts: Vec<Bolt>,
    pub(super) flicker: u8,
    /// Bolts that thundered this tick.
    strikes: Vec<BlockPos>,
    /// Java seeds each entity's random from the clock.
    seeds: JavaRandom,
}

impl Lightning {
    pub(super) fn new(seed: i64) -> Self {
        Self {
            bolts: Vec::new(),
            flicker: 0,
            strikes: Vec::new(),
            seeds: JavaRandom::new(seed ^ 0x11647),
        }
    }
    /// The bolts belong to the world the player leaves.
    pub(super) fn clear(&mut self) {
        self.bolts.clear();
        self.strikes.clear();
        self.flicker = 0;
    }
    #[cfg(test)]
    pub(super) fn bolts_done(&self) -> bool {
        self.bolts.is_empty()
    }
    /// `World.addWeatherEffect(new EntityLightning(...))`. The bolt first acts on the
    /// next tick; `spawnInit` and its spawn fires only run for summoned bolts.
    pub(super) fn strike(&mut self, at: BlockPos) {
        let mut rng = JavaRandom::new(self.seeds.next_long());
        let seed = rng.next_long();
        let flashes = rng.next_int_bounded(3) + 1;
        self.bolts.push(Bolt {
            at,
            life: 2,
            flashes,
            seed,
            rng,
        });
    }
}

impl Sim {
    /// The bolts Java draws: those with `life >= 0`.
    pub fn lightning_bolts(&self) -> impl Iterator<Item = VisibleBolt> + '_ {
        self.lightning
            .bolts
            .iter()
            .filter(|bolt| bolt.life >= 0)
            .map(|bolt| VisibleBolt {
                at: bolt.at,
                seed: bolt.seed,
            })
    }
    /// Where bolts thundered this tick.
    pub fn lightning_strikes(&self) -> &[BlockPos] {
        &self.lightning.strikes
    }

    pub(super) fn tick_lightning(&mut self) {
        self.lightning.flicker = self.lightning.flicker.saturating_sub(1);
        self.lightning.strikes.clear();
        for mut bolt in std::mem::take(&mut self.lightning.bolts) {
            if bolt.life == 2 {
                self.lightning.strikes.push(bolt.at);
                self.entities.whine_wolves();
            }
            bolt.life -= 1;
            if bolt.life < 0 {
                if bolt.flashes == 0 {
                    continue;
                }
                if bolt.life < -bolt.rng.next_int_bounded(10) {
                    bolt.flashes -= 1;
                    bolt.life = 1;
                    bolt.seed = bolt.rng.next_long();
                    self.lightning_fire(bolt.at);
                }
            }
            if bolt.life >= 0 {
                self.lightning_hits(bolt.at);
                self.lightning.flicker = 2;
            }
            self.lightning.bolts.push(bolt);
        }
    }

    fn lightning_fire(&mut self, at: BlockPos) {
        let loaded = || {
            ((at.x - 10) >> 4..=(at.x + 10) >> 4).all(|x| {
                ((at.z - 10) >> 4..=(at.z + 10) >> 4)
                    .all(|z| self.world.has_chunk(ChunkPos { x, z }))
            })
        };
        if self.rule_or("doLightningBurn", true)
            && loaded()
            && self.world.contains(at)
            && self.world.block(at) == AIR
            && self.can_fire_stay(at)
        {
            self.world.set_block(at, FIRE, 0);
        }
    }

    /// `Entity.thunderHit` for everything around the bolt.
    fn lightning_hits(&mut self, at: BlockPos) {
        let (x, y, z) = (f64::from(at.x), f64::from(at.y), f64::from(at.z));
        let area = Aabb {
            min_x: x - 3.,
            min_y: y - 3.,
            min_z: z - 3.,
            max_x: x + 3.,
            max_y: y + 9.,
            max_z: z + 3.,
        };
        if !self.player.dead && area.intersects(&self.player.bounds()) {
            self.player.thunder_hit(&self.world);
        }
        for (id, kind) in self.entities.within(&area) {
            match kind {
                WorldEntityKind::Mob(MobSpecies::Pig) => {
                    let pigman = self.entities.strike_pig(id);
                    if self.mounted == Some(id) {
                        self.mounted = pigman;
                    }
                }
                WorldEntityKind::Mob(species) => {
                    if !species.fire_immune() {
                        self.entities.hurt_actor_with(
                            id,
                            species,
                            Hurt::environment(5, Some(DamageType::Fire)),
                        );
                    }
                    self.entities.thunder_burn(id);
                    if species == MobSpecies::Creeper
                        && let Some(data) = self.entities.data_mut(id)
                    {
                        data.insert("powered".into(), bta_core::nbt::NbtTag::Byte(1));
                    }
                }
                // `EntityItem` has five health.
                WorldEntityKind::Dropped(stack) => {
                    if !fire_proof(stack.id) {
                        self.entities.discard_item(id);
                    }
                }
                WorldEntityKind::Boat | WorldEntityKind::Minecart => {
                    let lifetime = self.rule_integer("itemDespawnDelay", 600);
                    if let Some(exit) = self.entities.hurt_vehicle(
                        &self.world,
                        id,
                        5,
                        entities::VehicleHit::Environment,
                        lifetime,
                        &mut self.drop_rng,
                    ) && self.mounted == Some(id)
                    {
                        self.dismount();
                        self.player.position = exit;
                    }
                }
                WorldEntityKind::Painting => self.entities.break_painting(id, true),
                _ => {}
            }
        }
    }
}

/// `ItemTags.IS_FIRE_PROOF`.
fn fire_proof(id: u16) -> bool {
    matches!(id, 16392 | 16404..=16407 | 16421 | 16438..=16441)
}
