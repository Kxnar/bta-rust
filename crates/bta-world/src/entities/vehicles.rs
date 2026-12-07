use super::*;
use crate::{BlockPos, Direction, InputFrame, ids::*};

const TRACKS: [[(i8, i8, i8); 2]; 10] = [
    [(0, 0, -1), (0, 0, 1)],
    [(-1, 0, 0), (1, 0, 0)],
    [(-1, -1, 0), (1, 0, 0)],
    [(-1, 0, 0), (1, -1, 0)],
    [(0, 0, -1), (0, -1, 1)],
    [(0, -1, -1), (0, 0, 1)],
    [(0, 0, 1), (1, 0, 0)],
    [(0, 0, 1), (-1, 0, 0)],
    [(0, 0, -1), (-1, 0, 0)],
    [(0, 0, -1), (1, 0, 0)],
];
pub(crate) fn tile(p: DVec3) -> BlockPos {
    BlockPos {
        x: p.x.floor() as i32,
        y: p.y.floor() as i32,
        z: p.z.floor() as i32,
    }
}
impl Entity<WorldEntityKind> {
    fn boat(&mut self, w: &World, input: Option<&InputFrame>) {
        let bounds = self.ext_bounds();
        let mut water = 0.;
        for i in 0..5 {
            let y = bounds.min_y + (bounds.max_y - bounds.min_y) * (i as f64 + 0.5) / 5. - 0.125;
            if (bounds.min_x.floor() as i32..=bounds.max_x.floor() as i32).any(|x| {
                (bounds.min_z.floor() as i32..=bounds.max_z.floor() as i32).any(|z| {
                    matches!(
                        w.block(BlockPos {
                            x,
                            y: y.floor() as i32,
                            z
                        }),
                        FLUID_WATER_FLOWING | FLUID_WATER_STILL
                    )
                })
            }) {
                water += 0.2;
            }
        }
        if water < 1. {
            self.velocity.y += 0.04 * (water * 2. - 1.);
        } else {
            self.velocity.y = self.velocity.y.max(0.) + self.velocity.y.min(0.) * 0.5 + 0.007;
        }
        if let Some(input) = input {
            let speed = self.velocity.x.hypot(self.velocity.z);
            let yaw = f64::from(self.state.yaw).to_radians();
            let dir = DVec3::new(yaw.cos(), 0., yaw.sin());
            let old = self.velocity * DVec3::new(1., 0., 1.);
            let accel = dir * f64::from(input.forward.clamp(-1., 1.) * 0.0065);
            let angle = (old.dot(accel) / ((speed + 1e-11) * (accel.length() + 1e-11)))
                .clamp(-1., 1.)
                .acos();
            let v = (dir * speed * old.dot(dir).signum()
                + accel * (1. + angle / std::f64::consts::PI))
                .clamp_length_max(0.8);
            self.velocity.x = v.x;
            self.velocity.z = v.z;
            self.state.yaw += input.strafe * (3. + 2. * ((0.8 - speed * 1.5) / 0.8).max(0.) as f32);
        }
        if self.grounded {
            self.velocity *= 0.5;
        }
        let moved = move_body(w, bounds, self.velocity, self.grounded, 0.);
        self.state.position += moved.delta;
        self.grounded = moved.grounded;
        self.velocity = moved.delta * DVec3::new(0.99, 0.95, 0.99);
    }
    fn cart(&mut self, w: &World, rider: Option<DVec3>) {
        let mut p = tile(self.state.position);
        let below = p.offset(Direction::Down);
        if matches!(w.block(below), 540..=542) {
            p = below
        }
        let id = w.block(p);
        let meta = w.meta(p);
        if !(540..=542).contains(&id) {
            self.velocity.y -= 0.04;
            let movement = self
                .velocity
                .clamp(DVec3::new(-0.4, -10., -0.4), DVec3::new(0.4, 10., 0.4));
            let moved = move_body(w, self.ext_bounds(), movement, self.grounded, 0.);
            self.state.position += moved.delta;
            self.grounded = moved.grounded;
            self.velocity = moved.delta * if self.grounded { 0.5 } else { 0.95 };
            return;
        }
        let shape = if id == 540 { meta & 15 } else { meta & 7 };
        let Some(ends) = TRACKS.get(usize::from(shape)) else {
            return;
        };
        match shape {
            2 => self.velocity.x -= 0.0078125,
            3 => self.velocity.x += 0.0078125,
            4 => self.velocity.z += 0.0078125,
            5 => self.velocity.z -= 0.0078125,
            _ => {}
        }
        let origin = DVec3::new(p.x as f64 + 0.5, p.y as f64, p.z as f64 + 0.5);
        let [a, b] = ends.map(|(x, y, z)| {
            origin + DVec3::new(f64::from(x) * 0.5, f64::from(y), f64::from(z) * 0.5)
        });
        let line = (b - a) * DVec3::new(1., 0., 1.);
        let unit = line.normalize();
        let u = (self.state.position - a).dot(line) / line.length_squared();
        let mut speed = self.velocity.x.hypot(self.velocity.z)
            * if self.velocity.dot(unit) < 0. {
                -1.
            } else {
                1.
            };
        if id == 541 && meta & 8 == 0 {
            speed = if speed.abs() < 0.03 { 0. } else { speed * 0.5 };
        }
        self.velocity = unit * speed;
        if let Some(v) = rider
            && speed.abs() < 0.01
        {
            self.velocity += v * DVec3::new(0.05, 0., 0.05);
        }
        let shift = (self.velocity * if rider.is_some() { 0.75 } else { 1. })
            .clamp(DVec3::splat(-0.4), DVec3::splat(0.4));
        self.state.position = a + line * u + shift;
        self.state.position.y = origin.y
            + 0.5
            + if (2..=5).contains(&shape) {
                1. + (a.y - origin.y) + (b.y - a.y) * (u + shift.dot(line) / line.length_squared())
            } else {
                0.
            };
        self.velocity *= if rider.is_some() { 0.997 } else { 0.96 };
        if self.original.get("Type") == Some(&Tag::Int(2)) {
            let push = |k| match self.original.get(k) {
                Some(Tag::Double(v)) => *v,
                _ => 0.,
            };
            let v = DVec3::new(push("PushX"), 0., push("PushZ")).normalize_or_zero();
            if v != DVec3::ZERO {
                self.velocity = self.velocity * 0.8 + v * 0.04;
                if self.rng.next_int_bounded(4) == 0
                    && let Some(Tag::Int(fuel)) = self.original.get_mut("Fuel")
                {
                    *fuel = fuel.saturating_sub(1);
                    if *fuel < 0 {
                        self.original.remove("PushX");
                        self.original.remove("PushZ");
                    }
                }
            }
        }
        if id == 541 && meta & 8 != 0 {
            let v = self.velocity.length();
            if v > 0.01 {
                self.velocity += self.velocity / v * 0.06;
            } else if shape <= 1 {
                let d = if shape == 0 {
                    Direction::North
                } else {
                    Direction::West
                };
                if w.blocks.is_solid(w.block(p.offset(d))) {
                    self.velocity = unit * 0.02;
                } else if w.blocks.is_solid(w.block(p.offset(d.opposite()))) {
                    self.velocity = unit * (-0.02);
                }
            }
        }
        if self.velocity.length_squared() > 0.000001 {
            self.state.yaw = self.velocity.z.atan2(self.velocity.x).to_degrees() as f32;
        }
    }
}
impl Entities {
    pub(crate) fn tick_vehicles(
        &mut self,
        w: &World,
        rider: Option<u64>,
        input: &InputFrame,
        velocity: DVec3,
    ) -> Option<DVec3> {
        let mut seat = None;
        for e in &mut self.extra {
            if !w.has_chunk(crate::sim::column(e.state.position)) {
                continue;
            }
            let mounted = rider == Some(e.state.id);
            match e.state.kind {
                WorldEntityKind::Boat => e.boat(w, mounted.then_some(input)),
                WorldEntityKind::Minecart => e.cart(w, mounted.then_some(velocity)),
                _ => continue,
            }
            if mounted {
                seat = Some(e.state.position);
            }
        }
        if let Some(e) = self.list.iter().find(|e| rider == Some(e.state.id)) {
            seat = Some(e.state.position + DVec3::Y * 0.675);
        }
        seat
    }
}

impl Entities {
    pub(crate) fn cart_data(&self, id: u64) -> Option<&Compound> {
        self.extra
            .iter()
            .find(|e| {
                e.state.id == id
                    && e.state.kind == WorldEntityKind::Minecart
                    && e.original.get("Type") == Some(&Tag::Int(1))
            })
            .map(|e| &e.original)
    }
}

impl Entities {
    /// Set the facing of a simulated non-mob entity (paintings, vehicles).
    pub(crate) fn set_extra_yaw(&mut self, id: u64, yaw: f32) {
        if let Some(e) = self.extra.iter_mut().find(|e| e.state.id == id) {
            e.state.yaw = yaw;
            e.state.body_yaw = yaw;
            e.state.head_yaw = yaw;
        }
    }
    /// Wall boxes of every loaded painting (`EntityPainting.bb`).
    pub(crate) fn painting_boxes(&self) -> Vec<Aabb> {
        self.extra
            .iter()
            .filter(|e| e.state.kind == WorldEntityKind::Painting)
            .map(|e| {
                let art = crate::art::by_key(match e.original.get("Motive") {
                    Some(Tag::String(m)) => m,
                    _ => "Kebab",
                });
                let dir = (e.state.yaw / 90.0).round().rem_euclid(4.0) as u8;
                crate::sim::painting_box(e.state.position, dir, art)
            })
            .collect()
    }
    /// Offer every dropped item stack inside `area` to `take`, which returns how
    /// many items it accepted; fully taken item entities are removed.
    pub(crate) fn absorb_dropped(&mut self, area: Aabb, mut take: impl FnMut(ItemStack) -> u16) {
        for e in &mut self.list {
            let EntityKind::Dropped(stack) = &mut e.state.kind else {
                continue;
            };
            // Stacks carrying item data (named, charged, stateful) are not merged.
            if stack.count == 0
                || e.original
                    .get("Item")
                    .and_then(|t| t.get("Data"))
                    .is_some_and(|d| d.as_compound().is_some_and(|c| !c.is_empty()))
            {
                continue;
            }
            let p = e.state.position;
            let inside = p.x >= area.min_x
                && p.x <= area.max_x
                && p.y >= area.min_y
                && p.y <= area.max_y
                && p.z >= area.min_z
                && p.z <= area.max_z;
            if inside {
                let n = take(*stack).min(stack.count);
                stack.count -= n;
            }
        }
        self.list.retain(|e| {
            !matches!(
                e.state.kind,
                EntityKind::Dropped(ItemStack { count: 0, .. })
            )
        });
    }
    /// Replace a storage minecart's `Items`.
    pub(crate) fn set_cart_items(&mut self, id: u64, items: Tag) -> bool {
        match self.extra.iter_mut().find(|e| {
            e.state.id == id
                && e.state.kind == WorldEntityKind::Minecart
                && e.original.get("Type") == Some(&Tag::Int(1))
        }) {
            Some(e) => {
                e.original.insert("Items".into(), items);
                true
            }
            None => false,
        }
    }
    /// Position of a simulated entity.
    pub fn entity_position(&self, id: u64) -> Option<DVec3> {
        self.list
            .iter()
            .find(|e| e.state.id == id)
            .map(|e| e.state.position)
            .or_else(|| {
                self.hostiles
                    .iter()
                    .find(|e| e.state.id == id)
                    .map(|e| e.state.position)
            })
            .or_else(|| {
                self.extra
                    .iter()
                    .find(|e| e.state.id == id)
                    .map(|e| e.state.position)
            })
    }
}
