use crate::{Aabb, BlockPos, World, input::InputFrame, physics};
use glam::DVec3;
#[derive(Clone, Debug)]
pub struct Player {
    pub position: DVec3,
    pub velocity: DVec3,
    pub yaw: f32,
    pub pitch: f32,
    pub grounded: bool,
    pub crouched: bool,
    pub creative: bool,
    pub flying: bool,
}
impl Player {
    pub fn new(position: DVec3) -> Self {
        Self {
            position,
            velocity: DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            grounded: false,
            crouched: false,
            creative: false,
            flying: false,
        }
    }
    pub fn bounds(&self) -> Aabb {
        let p = self.position;
        Aabb {
            min_x: p.x - 0.3,
            max_x: p.x + 0.3,
            min_y: p.y,
            max_y: p.y + if self.crouched { 1.5 } else { 1.8 },
            min_z: p.z - 0.3,
            max_z: p.z + 0.3,
        }
    }
    pub fn eye(&self) -> DVec3 {
        self.position + DVec3::Y * if self.crouched { 1.32 } else { 1.62 }
    }
    pub fn look(&self) -> DVec3 {
        let (sy, cy) = f64::from(self.yaw).to_radians().sin_cos();
        let (sp, cp) = f64::from(self.pitch).to_radians().sin_cos();
        DVec3::new(-sy * cp, -sp, cy * cp)
    }
    pub fn reach(&self) -> f64 {
        if self.creative { 6. } else { 4.5 }
    }
    pub fn tick(&mut self, w: &World, input: &InputFrame) {
        self.yaw = (input.yaw.unwrap_or(self.yaw) + input.look_delta[0]).rem_euclid(360.);
        self.pitch = (input.pitch.unwrap_or(self.pitch) + input.look_delta[1]).clamp(-90., 90.);
        let mut standing = self.bounds();
        standing.max_y = standing.min_y + 1.8;
        self.crouched = input.sneak && !self.flying
            || self.crouched && !physics::obstacles(w, standing).is_empty();
        let p = self.position;
        let block_at = |dy: f64| BlockPos {
            x: p.x.floor() as i32,
            y: (p.y + dy).floor() as i32,
            z: p.z.floor() as i32,
        };
        let fluid = w.block(block_at(0.1));
        let wet = w.blocks.is_liquid(fluid);
        let friction: f32 = if self.grounded {
            0.91 * w.blocks.friction(w.block(block_at(-0.01)))
        } else {
            0.91
        };
        let speed = if self.flying {
            0.3
        } else if wet {
            0.02
        } else if self.grounded {
            0.1 * (0.1627714 / (friction * friction * friction))
        } else {
            0.02
        };
        let speed = if input.sprint && !self.crouched && !wet && !self.flying {
            speed * 1.3
        } else {
            speed
        };
        let scale = if self.crouched { 0.3 * 0.98 } else { 0.98 };
        let (s, f) = (
            input.strafe.clamp(-1., 1.) * scale,
            input.forward.clamp(-1., 1.) * scale,
        );
        let len = (s * s + f * f).sqrt();
        let angle = self.yaw * std::f32::consts::PI / 180.;
        let (sin, cos) = (
            crate::math::trig(angle, false),
            crate::math::trig(angle, true),
        );
        if len >= 0.01 {
            let factor = speed / len.max(1.);
            let (s, f) = (s * factor, f * factor);
            self.velocity.x += f64::from(s * cos - f * sin);
            self.velocity.z += f64::from(f * cos + s * sin);
        }
        if self.flying {
            self.velocity.y +=
                f64::from((i32::from(input.jump) - i32::from(input.sneak)) as f32 * 0.3375);
            self.position += self.velocity;
            self.velocity *= DVec3::new(0.705, 0.5, 0.705);
            self.grounded = false;
            return;
        }
        if input.jump {
            if wet {
                self.velocity.y += 0.04;
            } else if self.grounded {
                self.velocity.y = 0.42;
                if input.sprint {
                    self.velocity.x -= f64::from(sin * 0.2);
                    self.velocity.z += f64::from(cos * 0.2);
                }
            }
        }
        if self.grounded && self.crouched {
            let body = self.bounds();
            for axes in [(true, false), (false, true), (true, true)] {
                let mut x = if axes.0 { self.velocity.x } else { 0. };
                let mut z = if axes.1 { self.velocity.z } else { 0. };
                while (!axes.0 || x != 0.)
                    && (!axes.1 || z != 0.)
                    && physics::obstacles(w, body.offset(x, -1., z)).is_empty()
                {
                    x = x.signum() * (x.abs() - 0.05).max(0.);
                    z = z.signum() * (z.abs() - 0.05).max(0.);
                }
                if axes.0 {
                    self.velocity.x = x;
                }
                if axes.1 {
                    self.velocity.z = z;
                }
            }
        }
        let movement = physics::move_body(w, self.bounds(), self.velocity, self.grounded, 0.5);
        self.position += movement.delta;
        self.grounded = movement.grounded;
        for i in 0..3 {
            if movement.delta[i] != self.velocity[i] {
                self.velocity[i] = 0.;
            }
        }
        if wet {
            self.velocity *= if matches!(
                fluid,
                crate::ids::FLUID_LAVA_STILL | crate::ids::FLUID_LAVA_FLOWING
            ) {
                0.5
            } else {
                0.8
            };
            self.velocity.y -= 0.02;
        } else {
            self.velocity.x *= f64::from(friction);
            self.velocity.z *= f64::from(friction);
            self.velocity.y = (self.velocity.y - 0.08) * 0.98;
        }
    }
}
