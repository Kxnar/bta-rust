//! ParticleEngine.ENTITY_PARTICLE_TEXTURE
use super::*;
use bta_render::EntityAppearance;
use bta_world::{ItemStack, entities::EntityRenderState};

pub(super) enum Lit {
    Bolt {
        p: DVec3,
        face: Direction,
        seed: i64,
        age: u8,
    },
    Footstep {
        p: DVec3,
        age: u8,
    },
    Pickup {
        pose: EntityRenderState<ItemStack>,
        age: u8,
    },
}

impl ParticleSystem {
    pub(super) fn push_lit(&mut self, l: Lit) {
        if self.quality == ParticleQuality::None {
            return;
        }
        if self.lit.len() >= self.cap {
            let index = self.eviction_rng.next_int_bounded(self.lit.len() as i32);
            self.lit.remove(index as usize);
        }
        self.lit.push(l);
    }
    pub(crate) fn pickup(&mut self, pose: EntityRenderState<ItemStack>) {
        self.push_lit(Lit::Pickup { pose, age: 0 });
    }
    pub(crate) fn pickup_poses(
        &self,
        target: DVec3,
        partial: f32,
    ) -> impl Iterator<Item = EntityRenderState<EntityAppearance>> + '_ {
        self.lit.iter().filter_map(move |l| {
            let Lit::Pickup { pose, age } = l else {
                return None;
            };
            let mut state = pose.clone().map_kind(EntityAppearance::Dropped);
            let t = (f32::from(*age) + partial) / 3.;
            state.position = pose.position.lerp(target, f64::from(t * t));
            state.light_sample = state.position;
            Some(state)
        })
    }
    pub(super) fn tick_lit(&mut self) {
        self.lit.retain_mut(|l| match l {
            Lit::Bolt { age, seed, .. } => {
                *age += 1;
                *seed = self.rng.next_long();
                *age <= 2
            }
            Lit::Footstep { age, .. } => {
                *age += 1;
                *age < 200
            }
            Lit::Pickup { age, .. } => {
                *age += 1;
                *age < 3
            }
        });
    }
    pub(super) fn lit_particles(&self, partial: f32) -> impl Iterator<Item = Particle> + '_ {
        self.lit.iter().filter_map(move |l| match *l {
            Lit::Bolt { p, face, seed, age } => Some(Particle {
                kind: ParticleKind::Rubyglass { face, seed },
                pos: p,
                size: 0.125,
                age: f32::from(age) / 2.,
                color: [0.5, 0.15, 0.05, 0.3],
            }),
            Lit::Footstep { p, age } => {
                let t = (f32::from(age) + partial) / 200.;
                Some(Particle {
                    kind: ParticleKind::Footstep,
                    pos: p,
                    size: 0.125,
                    age: t,
                    color: [1., 1., 1., (2. - 2. * t * t).min(1.) * 0.2],
                })
            }
            Lit::Pickup { .. } => None,
        })
    }
}
