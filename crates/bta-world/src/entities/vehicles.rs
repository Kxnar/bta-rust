use super::*;
use crate::{BlockPos, Direction, InputFrame, SimEvent, ids::*};

const ITEM_MINECART: u16 = 16456;
const ITEM_BOAT: u16 = 16461;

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

fn water_data(world: &World, p: BlockPos) -> Option<u8> {
    matches!(world.block(p), FLUID_WATER_FLOWING | FLUID_WATER_STILL).then(|| world.meta(p) & 15)
}

fn water_cells(bounds: Aabb) -> impl Iterator<Item = BlockPos> {
    let min = BlockPos::from_coords([bounds.min_x, bounds.min_y, bounds.min_z]);
    let max = BlockPos::from_coords([bounds.max_x, bounds.max_y, bounds.max_z]);
    (min.x..=max.x).flat_map(move |x| {
        (min.y..=max.y).flat_map(move |y| (min.z..=max.z).map(move |z| BlockPos { x, y, z }))
    })
}

fn water_depth(data: u8) -> u8 {
    if data < 8 { data } else { 0 }
}

fn water_corner_height(world: &World, corner: BlockPos) -> f32 {
    let mut depth = 0.0;
    let mut samples = 0;
    for (x, z) in [(0, 0), (-1, 0), (0, -1), (-1, -1)] {
        let p = BlockPos {
            x: corner.x + x,
            z: corner.z + z,
            ..corner
        };
        if water_data(world, p.offset(Direction::Up)).is_some() {
            return 1.0;
        }
        if let Some(data) = water_data(world, p) {
            let height = f32::from(water_depth(data) + 1) / 8.0;
            let weight = if data == 0 || data >= 8 { 11 } else { 1 };
            depth += height * weight as f32;
            samples += weight;
        } else if !world.blocks.material_is_solid(world.block(p)) {
            depth += 1.0;
            samples += 1;
        }
    }
    (1.0 - depth / samples as f32).max(0.015)
}

fn boat_current(world: &World, bounds: Aabb) -> DVec3 {
    let body = Aabb {
        min_x: bounds.min_x + 0.001,
        min_y: bounds.min_y + 0.001,
        min_z: bounds.min_z + 0.001,
        max_x: bounds.max_x - 0.001,
        max_y: bounds.max_y - 0.001,
        max_z: bounds.max_z - 0.001,
    };
    let min_chunk = BlockPos::from_coords([body.min_x, body.min_y, body.min_z]).chunk();
    let max_chunk = BlockPos::from_coords([body.max_x + 1.0, body.max_y, body.max_z + 1.0]).chunk();
    if (min_chunk.x..=max_chunk.x)
        .any(|x| (min_chunk.z..=max_chunk.z).any(|z| !world.has_chunk(ChunkPos { x, z })))
    {
        return DVec3::ZERO;
    }
    let mut current = DVec3::ZERO;
    for p in water_cells(body) {
        let Some(data) = water_data(world, p) else {
            continue;
        };
        let corners = [
            p,
            p.offset(Direction::South),
            p.offset(Direction::South).offset(Direction::East),
            p.offset(Direction::East),
        ];
        let height = corners
            .into_iter()
            .map(|corner| water_corner_height(world, corner))
            .sum::<f32>()
            / 4.0;
        let [x, y, z] = [p.x, p.y, p.z].map(f64::from);
        let water = Aabb {
            min_x: x,
            min_y: y,
            min_z: z,
            max_x: x + 1.0,
            max_y: y + f64::from(height).max(0.2),
            max_z: z + 1.0,
        };
        if !body.intersects(&water) {
            continue;
        }
        let depth = i32::from(water_depth(data));
        let mut flow = DVec3::ZERO;
        for dir in Direction::HORIZONTAL {
            let q = p.offset(dir);
            let neighbor = water_data(world, q).map(|data| i32::from(water_depth(data)));
            let neighbor = neighbor.or_else(|| {
                if world.blocks.material_blocks_motion(world.block(q)) {
                    return None;
                }
                water_data(world, q.offset(Direction::Down))
                    .map(|data| i32::from(water_depth(data)) + 8)
            });
            if let Some(neighbor) = neighbor {
                let direction = DVec3::new(f64::from(q.x - p.x), 0.0, f64::from(q.z - p.z));
                flow += direction * f64::from(neighbor - depth);
            }
        }
        // Java's normalization of a zero cell flow makes the accumulated
        // vector non-finite, so the base tick applies no current.
        if flow == DVec3::ZERO {
            return DVec3::ZERO;
        }
        current += flow.normalize();
    }
    current.normalize_or_zero() * 0.014
}

fn wrap_yaw(yaw: f32) -> f32 {
    let wrapped = yaw.rem_euclid(360.0);
    if wrapped < 180.0 {
        wrapped
    } else {
        wrapped - 360.0
    }
}

impl Entity<WorldEntityKind> {
    fn boat(&mut self, w: &World, input: Option<&InputFrame>) {
        let bounds = self.ext_bounds();
        self.state.yaw %= 360.0;
        self.velocity += boat_current(w, bounds);
        let mut water = 0.;
        for i in 0..5 {
            let section_y =
                |i| bounds.min_y + (bounds.max_y - bounds.min_y) * f64::from(i) / 5.0 - 0.125;
            let section = Aabb {
                min_y: section_y(i),
                max_y: section_y(i + 1),
                ..bounds
            };
            if water_cells(section).any(|p| {
                water_data(w, p).is_some_and(|depth| {
                    f64::from(p.y) + 1.0 - f64::from(water_depth(depth)) / 8.0 >= section.min_y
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
        let mut horizontal = self.velocity.with_y(0.0);
        if let Some(input) = input {
            let yaw = f64::from(self.state.yaw).to_radians();
            let dir = DVec3::new(yaw.cos(), 0., yaw.sin());
            let speed = horizontal.x.hypot(horizontal.z);
            // Preserve the speed while aligning motion to the closer heading.
            let motion_angle = horizontal.x.atan2(horizontal.z);
            let boat_angle = f64::from(self.state.yaw + 90.0).to_radians();
            let backwards = (motion_angle + boat_angle).cos() < 0.0;
            horizontal = dir * if backwards { speed } else { -speed };
            let thrust = (-f64::from(input.forward) * 0.0065) as f32;
            let accel = dir * f64::from(thrust);
            let angle =
                (horizontal.dot(accel) / ((speed + 1e-11) * (accel.length() + 1e-11))).acos();
            horizontal += accel * (1. + angle / std::f64::consts::PI);
            self.state.yaw -=
                (f64::from(input.strafe) * (3. + 2. * ((0.8 - speed * 1.5) / 0.8).max(0.))) as f32;
        }
        self.velocity = horizontal.clamp_length_max(0.8).with_y(self.velocity.y);
        if self.grounded {
            self.velocity *= 0.5;
        }
        if input.is_none() && self.velocity.x.hypot(self.velocity.z) > 0.001 {
            let heading = self.velocity.z.atan2(self.velocity.x).to_degrees() as f32 + 180.0;
            let turn = wrap_yaw(heading - self.state.yaw).clamp(-20.0, 20.0);
            self.state.yaw = wrap_yaw(self.state.yaw + turn);
        }
        let moved = move_body(w, bounds, self.velocity, self.grounded, 0.);
        self.state.position += moved.delta;
        self.grounded = moved.grounded;
        for axis in 0..3 {
            if moved.delta[axis] != self.velocity[axis] {
                self.velocity[axis] = 0.0;
            }
        }
        self.velocity *= DVec3::new(0.99, 0.95, 0.99);
    }
    fn cart(
        &mut self,
        w: &World,
        rider: Option<DVec3>,
        before: &mut [Self],
        after: &mut [Self],
        smoke: &mut Vec<DVec3>,
    ) {
        // EntityMinecart.tick restores xo/yo/zo after both motion iterations.
        // Keep begin_tick's snapshot so the cart interpolates with its rider.
        let yaw = self.state.yaw;
        for _ in 0..2 {
            let start = self.state.position;
            let did_furnace_push = self.cart_iteration(w, rider);
            let back = start - self.state.position;
            if back.x.hypot(back.z) > 0.001 {
                let angle = back.z.atan2(back.x).to_degrees() as f32;
                self.state.yaw = angle + if self.cart_flipped { 180. } else { 0. };
            }
            if !(-170.0..170.0).contains(&wrap_yaw(self.state.yaw - yaw)) {
                self.cart_flipped = !self.cart_flipped;
                self.state.yaw += 180.;
            }
            self.state.yaw = wrap_yaw(self.state.yaw);
            let search = self.ext_bounds().expand(0.2, 0., 0.2);
            for other in before.iter_mut().chain(after.iter_mut()) {
                if other.state.kind == WorldEntityKind::Minecart
                    && other.ext_bounds().intersects(&search)
                {
                    self.push_cart(other);
                }
            }
            // EntityMinecart.motionIteration burns fuel and emits smoke after
            // cart collisions, including when Fuel is missing or already zero.
            if did_furnace_push && self.rng.next_int_bounded(4) == 0 {
                let fuel = self.cart_fuel().wrapping_sub(1);
                self.original.insert("Fuel".into(), Tag::Int(fuel));
                if fuel < 0 {
                    self.original.remove("PushX");
                    self.original.remove("PushZ");
                }
                smoke.push(self.state.position + DVec3::Y * 0.8);
            }
        }
    }

    fn cart_fuel(&self) -> i32 {
        match self.original.get("Fuel") {
            Some(Tag::Int(n)) => *n,
            Some(Tag::Short(n)) => i32::from(*n),
            _ => 0,
        }
    }

    /// EntityMinecart.push is called by the moving actor, separately from
    /// the cart-to-cart collisions in each rail iteration.
    fn push_actor(&mut self, position: DVec3, velocity: &mut DVec3, can_mount: bool) -> bool {
        let mount = can_mount
            && !matches!(self.original.get("Type"),Some(Tag::Int(t)) if *t!=0)
            && self.velocity.with_y(0.).length_squared() > 0.01;
        let delta = (position - self.state.position).with_y(0.);
        let distance_squared = delta.length_squared();
        if distance_squared >= 1e-4 {
            let distance = distance_squared.sqrt();
            let force = delta / distance * (1. / distance).min(1.) * 0.05;
            self.velocity -= force;
            *velocity += force / 4.;
        }
        mount
    }

    // EntityMinecart.motionIteration calls the neighboring cart's push method.
    fn push_cart(&mut self, other: &mut Self) {
        let offset = (self.state.position - other.state.position).with_y(0.);
        let distance = offset.length();
        if distance < 0.01 {
            return;
        }
        let impulse = offset / distance * (1. / distance).min(1.) * 0.05;
        let a = self.velocity.with_y(0.);
        let b = other.velocity.with_y(0.);
        let furnace = |cart: &Self| cart.original.get("Type") == Some(&Tag::Int(2));
        let (left, right) = match (furnace(self), furnace(other)) {
            (true, false) => (a * 0.7, b * 0.2 + a - impulse),
            (false, true) => (a * 0.2 + b + impulse, b * 0.7),
            _ => {
                let mean = (a + b) * 0.5;
                (a * 0.2 + mean + impulse, b * 0.2 + mean - impulse)
            }
        };
        self.velocity = left.with_y(self.velocity.y);
        other.velocity = right.with_y(other.velocity.y);
    }

    fn cart_iteration(&mut self, w: &World, rider: Option<DVec3>) -> bool {
        let Some((p, shape)) = rail_at(w, self.state.position) else {
            self.velocity.y -= 0.04;
            self.velocity.x = self.velocity.x.clamp(-0.4, 0.4);
            self.velocity.z = self.velocity.z.clamp(-0.4, 0.4);
            if self.grounded {
                self.velocity *= 0.5;
            }
            self.cart_move(w, self.velocity);
            if !self.grounded {
                self.velocity *= 0.95;
            }
            return false;
        };
        let id = w.block(p);
        let meta = w.meta(p);
        let ends = TRACKS[usize::from(shape)];
        let old_height = rail_height(p, shape, self.state.position);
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
        let length = line.length();
        let u = (self.state.position - a).dot(line) / line.length_squared();
        let mut speed = self.velocity.x.hypot(self.velocity.z)
            * if self.velocity.dot(line) < 0. {
                -1.
            } else {
                1.
            };
        if id == 541 && meta & 8 == 0 {
            speed = if speed.abs() < 0.03 { 0. } else { speed * 0.5 };
        }
        self.velocity = line * speed / length;
        if let Some(v) = rider
            && self.velocity.x.hypot(self.velocity.z) < f64::from(0.01_f32)
        {
            self.velocity += v * DVec3::new(0.05, 0., 0.05);
        }
        let shift = (self.velocity * if rider.is_some() { 0.75 } else { 1. })
            .clamp(DVec3::splat(-0.4), DVec3::splat(0.4));
        self.state.position = a + line * u;
        self.state.position.y = origin.y + f64::from(0.35f32) + f64::from((2..=5).contains(&shape));
        self.cart_move(w, shift);
        let cell = BlockPos::from_coords(self.state.position.to_array());
        for (x, y, z) in ends {
            if y != 0 && cell.x - p.x == i32::from(x) && cell.z - p.z == i32::from(z) {
                self.state.position.y += f64::from(y);
            }
        }
        let furnace = self.original.get("Type") == Some(&Tag::Int(2));
        let drive = if furnace {
            if let Some(&Tag::Short(fuel)) = self.original.get("Fuel") {
                self.original
                    .insert("Fuel".into(), Tag::Int(i32::from(fuel)));
            }
            let push = |k| match self.original.get(k) {
                Some(Tag::Double(v)) => *v,
                _ => 0.,
            };
            DVec3::new(push("PushX"), 0., push("PushZ"))
        } else {
            DVec3::ZERO
        };
        let has_push = drive.length() > 0.01;
        if rider.is_some() {
            self.velocity *= 0.997;
        } else {
            if has_push {
                self.velocity = self.velocity * 0.8 + drive.normalize() * 0.04;
            } else if furnace {
                self.velocity *= 0.9;
            }
            self.velocity *= 0.96;
        }
        if let Some((next, direction)) = rail_at(w, self.state.position) {
            let height = rail_height(next, direction, self.state.position);
            let speed = self.velocity.length();
            if speed > 0. {
                self.velocity = self.velocity / speed * (speed + (old_height - height) * 0.05);
            }
            self.state.position.y = height;
        }
        if cell.x != p.x || cell.z != p.z {
            self.velocity = self.velocity.length()
                * DVec3::new(f64::from(cell.x - p.x), 0., f64::from(cell.z - p.z));
        }
        // RAIL-06: passengers suppress propulsion and fuel use, but the
        // push axis still follows the cart after a segment change.
        if has_push && self.velocity.length() > 0.001 {
            self.original
                .insert("PushX".into(), Tag::Double(self.velocity.x));
            self.original
                .insert("PushZ".into(), Tag::Double(self.velocity.z));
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
                // RAIL-04: BlockLogic.canBoostMinecarts needs a normal cube.
                // A wall starts only the rail axis, preserving lateral rider input.
                let axis = if shape == 0 {
                    &mut self.velocity.z
                } else {
                    &mut self.velocity.x
                };
                if crate::redstone::normal_cube(w, p.offset(d)) {
                    *axis = 0.02;
                } else if crate::redstone::normal_cube(w, p.offset(d.opposite())) {
                    *axis = -0.02;
                }
            }
        }
        has_push && rider.is_none()
    }

    fn cart_move(&mut self, w: &World, movement: DVec3) {
        let bounds = self.ext_bounds();
        // Entity.move recovers the center from the translated bounds. Adding
        // delta directly can select the wrong rail on the next half-tick.
        let center = |delta: DVec3| {
            let moved = bounds.offset(delta.x, delta.y, delta.z);
            DVec3::new(
                (moved.min_x + moved.max_x) * 0.5,
                moved.min_y + f64::from(0.35_f32),
                (moved.min_z + moved.max_z) * 0.5,
            )
        };
        // World.getCubes returns an empty list if the sweep, including the
        // extra high-side cell, reaches a chunk that is not loaded.
        let sweep = bounds.expand(movement.x, movement.y, movement.z);
        let chunks = |lo: f64, hi: f64| (lo.floor() as i32 >> 4)..=((hi + 1.).floor() as i32 >> 4);
        if chunks(sweep.min_x, sweep.max_x).any(|x| {
            chunks(sweep.min_z, sweep.max_z).any(|z| !w.has_chunk(crate::ChunkPos { x, z }))
        }) {
            self.state.position = center(movement);
            self.grounded = false;
            return;
        }
        let moved = move_body(w, bounds, movement, self.grounded, 0.);
        self.state.position = center(moved.delta);
        self.grounded = moved.grounded;
        for axis in 0..3 {
            if movement[axis] != moved.delta[axis] {
                self.velocity[axis] = 0.;
            }
        }
    }
}

fn rail_at(w: &World, position: DVec3) -> Option<(BlockPos, u8)> {
    let p = BlockPos::from_coords(position.to_array());
    let rail = [p.offset(Direction::Down), p]
        .into_iter()
        .find(|&q| matches!(w.block(q), 540..=542))?;
    let shape = w.meta(rail) & if w.block(rail) == 540 { 15 } else { 7 };
    (shape < 10).then_some((rail, shape))
}

/// `EntityMinecart.getPos`: the point of the rail under `at` that a cart is drawn on.
fn rail_point(w: &World, at: DVec3) -> Option<DVec3> {
    let (p, shape) = rail_at(w, at)?;
    let cell = DVec3::new(f64::from(p.x), f64::from(p.y), f64::from(p.z));
    let [a, b] = TRACKS[usize::from(shape)]
        .map(|(x, y, z)| cell + 0.5 + DVec3::new(x.into(), y.into(), z.into()) * 0.5);
    let mut line = b - a;
    line.y *= 2.;
    let along = if line.x == 0. {
        at.z - cell.z
    } else if line.z == 0. {
        at.x - cell.x
    } else {
        ((at.x - a.x) * line.x + (at.z - a.z) * line.z) * 2.
    };
    let mut point = a + line * along;
    if line.y < 0. {
        point.y += 1.;
    } else if line.y > 0. {
        point.y += 0.5;
    }
    Some(point)
}

/// `EntityMinecart.getPosOffs`: [`rail_point`] a step along the rail's direction.
fn rail_point_ahead(w: &World, at: DVec3, step: f64) -> Option<DVec3> {
    let (p, shape) = rail_at(w, at)?;
    let [a, b] = TRACKS[usize::from(shape)];
    let direction = DVec3::new(f64::from(b.0 - a.0), 0., f64::from(b.2 - a.2)).normalize();
    let mut ahead = at + direction * step;
    ahead.y = f64::from(p.y) + f64::from((2..=5).contains(&shape));
    rail_point(w, ahead)
}

/// MODEL-05: where and how `EntityRendererMinecart` and `EntityRendererBoat` draw a vehicle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VehiclePose {
    pub position: DVec3,
    /// Degrees.
    pub yaw: f32,
    /// Degrees of climb along the rail.
    pub pitch: f32,
    /// Degrees of sideways rocking after a hit.
    pub rock: f32,
    /// The cart moves against its drawn direction, which turns its cargo around.
    pub flipped: bool,
}

impl Entity<WorldEntityKind> {
    pub(super) fn vehicle_pose(&self, w: &World, partial: f32) -> Option<VehiclePose> {
        let cart = self.state.kind == WorldEntityKind::Minecart;
        if !cart && self.state.kind != WorldEntityKind::Boat {
            return None;
        }
        let state = self.interpolated(partial);
        let hit = f32::from(self.vehicle_hit) - partial;
        let damage = (self.vehicle_damage as f32 - partial).max(0.);
        let mut pose = VehiclePose {
            position: state.position,
            yaw: state.yaw,
            pitch: 0.,
            rock: if hit > 0. {
                let direction = if self.vehicle_rock { -1. } else { 1. };
                hit.sin() * hit * damage / 10. * direction
            } else {
                0.
            },
            flipped: false,
        };
        if cart && let Some(rail) = rail_point(w, state.position) {
            let ahead = rail_point_ahead(w, state.position, 0.3).unwrap_or(rail);
            let behind = rail_point_ahead(w, state.position, -0.3).unwrap_or(rail);
            pose.position = rail.with_y((ahead.y + behind.y) / 2.);
            let back = (behind - ahead).normalize_or_zero();
            if back != DVec3::ZERO {
                pose.yaw = back.z.atan2(back.x).to_degrees() as f32;
                pose.pitch = (back.y.atan() * 73.) as f32;
            }
            pose.flipped = back.dot(self.velocity) < 0.;
        }
        Some(pose)
    }
}

fn rail_height(p: BlockPos, shape: u8, at: DVec3) -> f64 {
    let x = at.x - f64::from(p.x);
    let z = at.z - f64::from(p.z);
    f64::from(p.y)
        + 0.5
        + match shape {
            2 => x,
            3 => 1. - x,
            4 => 1. - z,
            5 => z,
            _ => 0.,
        }
}
impl Entities {
    pub(crate) fn cart_occupied(&self, id: u64) -> bool {
        self.cart_passengers.contains_key(&id)
    }

    pub(crate) fn cart_contacts(&mut self, player: &mut crate::Player, mount: Option<u64>) {
        if !self
            .extra
            .iter()
            .any(|e| e.state.kind == WorldEntityKind::Minecart)
        {
            self.cart_passengers.clear();
            return;
        }
        // Entity IDs are local to the currently loaded world.
        self.cart_passengers.retain(|cart, passenger| {
            mount != Some(*cart)
                && mount != Some(*passenger)
                && self.extra.iter().any(|e| e.state.id == *cart)
        });
        for index in 0..self.extra.len() {
            if self.extra[index].state.kind != WorldEntityKind::Minecart {
                continue;
            }
            let (before, rest) = self.extra.split_at_mut(index);
            let (cart, after) = rest.split_first_mut().unwrap();
            let id = cart.state.id;
            let passenger = self.cart_passengers.get(&id).copied();
            let mut found = false;
            let mut occupied = passenger.is_some() || mount == Some(id);
            let area = cart
                .ext_bounds()
                .expand(-0.2, 0., -0.2)
                .expand(0.2, 0., 0.2);
            if !player.dead
                && player.gamemode.can_interact()
                && mount != Some(id)
                && area.intersects(&player.bounds())
            {
                cart.push_actor(player.position, &mut player.velocity, false);
            }
            let mut contact = |actor: u64, bounds: Aabb, pos: &mut DVec3, velocity: &mut DVec3| {
                if passenger == Some(actor) {
                    found = true;
                    *pos = cart.state.position - DVec3::Y * 0.3;
                    *velocity = DVec3::ZERO;
                    return;
                }
                if !area.intersects(&bounds) {
                    return;
                }
                let free = !occupied
                    && mount != Some(actor)
                    && !self.cart_passengers.values().any(|&p| p == actor);
                if cart.push_actor(*pos, velocity, free) {
                    self.cart_passengers.insert(id, actor);
                    occupied = true;
                }
            };
            for e in &mut self.list {
                if matches!(e.state.kind, EntityKind::Passive(_)) && !e.dying() {
                    contact(
                        e.state.id,
                        e.bounds(),
                        &mut e.state.position,
                        &mut e.velocity,
                    );
                }
            }
            for e in &mut self.hostiles {
                if !e.dying() && e.jockey.is_none() {
                    contact(
                        e.state.id,
                        e.bounds(),
                        &mut e.state.position,
                        &mut e.velocity,
                    );
                }
            }
            for e in before.iter_mut().chain(after) {
                if let WorldEntityKind::Mob(species) = e.state.kind
                    && !matches!(species, MobSpecies::Butterfly | MobSpecies::FireflyCluster)
                    && !e.dying()
                {
                    contact(
                        e.state.id,
                        e.ext_bounds(),
                        &mut e.state.position,
                        &mut e.velocity,
                    );
                }
            }
            if passenger.is_some() && !found {
                self.cart_passengers.remove(&id);
            }
        }
    }

    /// The vehicle pose of each [`Entities::interpolated_extras`] entry, in its order.
    pub fn vehicle_poses<'a>(
        &'a self,
        world: &'a World,
        partial: f32,
    ) -> impl Iterator<Item = Option<VehiclePose>> + 'a {
        self.extra
            .iter()
            .map(move |e| e.vehicle_pose(world, partial))
    }

    pub(crate) fn tick_vehicles(
        &mut self,
        w: &mut World,
        rider: Option<(u64, f64)>,
        input: &InputFrame,
        velocity: DVec3,
        events: &mut Vec<SimEvent>,
    ) -> Option<(DVec3, f32)> {
        let (rider, riding_height) = rider.unzip();
        let riding_height = riding_height.unwrap_or_default();
        const VEHICLE_RIDE_HEIGHT: f64 = -0.3;
        const PIG_RIDE_HEIGHT: f64 = 0.9_f32 as f64 * 0.75;
        let pig_seat = |position| (position + DVec3::Y * (PIG_RIDE_HEIGHT + riding_height), 0.0);
        let mut seat = None;
        self.boat_indices.clear();
        for index in 0..self.extra.len() {
            if self.extra[index].state.kind == WorldEntityKind::Boat && self.boat_indices.is_empty()
            {
                self.boat_indices.extend(
                    (index..self.extra.len())
                        .filter(|&i| self.extra[i].state.kind == WorldEntityKind::Boat),
                );
            }
            let (before, rest) = self.extra.split_at_mut(index);
            let (e, after) = rest.split_first_mut().unwrap();
            if e.asleep || !w.has_chunk(crate::sim::column(e.state.position)) {
                continue;
            }
            let mounted = rider == Some(e.state.id);
            let previous_yaw = e.state.yaw;
            if matches!(
                e.state.kind,
                WorldEntityKind::Boat | WorldEntityKind::Minecart
            ) {
                e.vehicle_damage = (e.vehicle_damage - 1).max(0);
                e.vehicle_hit = e.vehicle_hit.saturating_sub(1);
            }
            match e.state.kind {
                WorldEntityKind::Boat => {
                    e.boat(w, mounted.then_some(input));
                    let hull = e.ext_bounds();
                    // EntityBoat.tick pushes each overlapping neighbour after
                    // drag. The later boat receives the impulse before travel.
                    for &other in &self.boat_indices {
                        if index == other {
                            continue;
                        }
                        let boat = if other < index {
                            &mut before[other]
                        } else {
                            &mut after[other - index - 1]
                        };
                        let push = super::pushing::impulse(
                            hull,
                            boat.ext_bounds(),
                            boat.state.position - e.state.position,
                        );
                        e.velocity -= push;
                        boat.velocity += push;
                    }
                    let collision = Aabb {
                        min_x: hull.min_x + 0.001,
                        min_y: hull.min_y + 0.001,
                        min_z: hull.min_z + 0.001,
                        max_x: hull.max_x - 0.001,
                        max_y: hull.max_y - 0.001,
                        max_z: hull.max_z - 0.001,
                    };
                    if water_cells(collision).all(|pos| w.has_chunk(pos.chunk())) {
                        for pos in water_cells(collision) {
                            if w.block(pos) == ALGAE && w.set_block(pos, AIR, 0) {
                                events.push(SimEvent::BlockBroken { pos, id: ALGAE });
                            }
                        }
                    }
                }
                WorldEntityKind::Minecart => {
                    let rider_velocity = if mounted {
                        self.cart_passengers.remove(&e.state.id);
                        Some(velocity)
                    } else {
                        self.cart_passengers
                            .contains_key(&e.state.id)
                            .then_some(DVec3::ZERO)
                    };
                    e.cart(w, rider_velocity, before, after, &mut self.cart_smoke);
                }
                WorldEntityKind::Mob(MobSpecies::Pig) if mounted => {
                    seat = Some(pig_seat(e.state.position));
                    continue;
                }
                _ => continue,
            }
            if mounted {
                let mut position =
                    e.state.position + DVec3::Y * (VEHICLE_RIDE_HEIGHT + riding_height);
                if e.state.kind == WorldEntityKind::Boat {
                    let (sin, cos) = f64::from(e.state.yaw).to_radians().sin_cos();
                    position += DVec3::new(cos, 0.0, sin) * 0.4;
                }
                seat = Some((position, e.state.yaw - previous_yaw));
            }
        }
        if let Some(e) = self.list.iter().find(|e| rider == Some(e.state.id)) {
            seat = Some(pig_seat(e.state.position));
        }
        seat
    }
}

pub(crate) enum VehicleHit {
    Player { creative: bool },
    Environment,
}

impl Entities {
    pub(crate) fn hurt_vehicle(
        &mut self,
        world: &World,
        id: u64,
        damage: i32,
        source: VehicleHit,
        lifetime: i32,
        rng: &mut JavaRandom,
    ) -> Option<DVec3> {
        use WorldEntityKind::{Boat, Minecart};
        let index = self
            .extra
            .iter()
            .position(|e| e.state.id == id && matches!(e.state.kind, Boat | Minecart))?;
        let creative = matches!(source, VehicleHit::Player { creative: true });
        let vehicle = &mut self.extra[index];
        vehicle.vehicle_rock = !vehicle.vehicle_rock;
        vehicle.vehicle_hit = 10;
        if !creative {
            vehicle.vehicle_damage = vehicle
                .vehicle_damage
                .saturating_add(damage.saturating_mul(10));
            if vehicle.vehicle_damage <= 40 {
                return None;
            }
        }

        self.cart_passengers.remove(&id);
        let mut vehicle = self.extra.remove(index);
        let pos = vehicle.state.position;
        let throw = |rng: &mut JavaRandom| {
            let sideways = |rng: &mut JavaRandom| f64::from((rng.next_double() * 0.2 - 0.1) as f32);
            DVec3::new(sideways(rng), 0.2, sideways(rng))
        };
        let mut drop_part = |stack| self.spawn_item(stack, pos, throw(rng), lifetime, false);
        if vehicle.state.kind == Boat {
            match source {
                VehicleHit::Environment => {
                    // EntityBoat.hurt drops each piece separately for non-player damage.
                    for id in [PLANKS_OAK, PLANKS_OAK, PLANKS_OAK, 16408, 16408] {
                        drop_part(ItemStack::new(id, 1));
                    }
                }
                VehicleHit::Player { creative: false } => drop_part(ItemStack::new(ITEM_BOAT, 1)),
                VehicleHit::Player { creative: true } => {}
            }
            if let Some(flag) = vehicle.original.remove("Flag")
                && let Some(stack) = crate::save_state::stack(&flag)
            {
                drop_part(stack);
            }
            return Some(DVec3::new(pos.x, vehicle.ext_bounds().max_y + 0.1, pos.z));
        }

        let mode = vehicle.original.get("Type");
        if !creative {
            drop_part(ItemStack::new(ITEM_MINECART, 1));
            match mode {
                Some(Tag::Int(1)) => {
                    let meta = match vehicle.original.get("TypeMeta") {
                        Some(Tag::Int(value)) => *value,
                        _ => 0,
                    };
                    if meta & 1 != 0 {
                        drop_part(ItemStack::with_meta(683, 1, (meta & 0xf0) as i16));
                    } else {
                        drop_part(ItemStack::new(CHEST_PLANKS_OAK, 1));
                    }
                }
                Some(Tag::Int(2)) => drop_part(ItemStack::new(FURNACE_STONE_IDLE, 1)),
                _ => {}
            }
        }
        if mode == Some(&Tag::Int(1))
            && let Some(Tag::List { items, .. }) = vehicle.original.remove("Items")
        {
            let mut slots = [const { None }; 27];
            for tag in items {
                let slot = tag.get_byte("Slot").unwrap_or(0) as u8 as usize;
                if let Some(entry) = slots.get_mut(slot) {
                    *entry = Some(tag);
                }
            }
            for tag in slots.into_iter().flatten() {
                if let Some(stack) = crate::save_state::stack(&tag) {
                    let mut scatter =
                        || f64::from(vehicle.rng.next_float() * 0.7f32) + f64::from(0.15f32);
                    let origin = pos + DVec3::new(scatter(), scatter(), scatter());
                    self.spawn_item(stack, origin, throw(rng) * 0.5, lifetime, false);
                    let drop = self.list.last_mut().unwrap();
                    drop.pickup_delay = 0;
                }
            }
        }
        Some(Self::cart_exit(world, pos))
    }

    /// EntityMinecart.ejectRider tests two normal cubes per candidate.
    pub(crate) fn cart_exit(world: &World, pos: DVec3) -> DVec3 {
        let tile = BlockPos::from_coords(pos.to_array());
        let free = |pos| {
            !crate::redstone::normal_cube(world, pos)
                && !crate::redstone::normal_cube(world, pos.offset(Direction::Up))
        };
        let exit = [
            Direction::West,
            Direction::East,
            Direction::North,
            Direction::South,
        ]
        .into_iter()
        .map(|side| tile.offset(side))
        .find(|&pos| free(pos))
        .unwrap_or_else(|| tile.offset(Direction::Up));
        DVec3::new(
            f64::from(exit.x) + 0.5,
            f64::from(exit.y),
            f64::from(exit.z) + 0.5,
        )
    }

    pub(crate) fn rider_stats(&self, id: u64) -> Option<(WorldEntityKind, bool, bool)> {
        self.extra
            .iter()
            .find(|e| e.state.id == id)
            .map(|e| (e.state.kind, e.grounded, e.was_in_water == Some(true)))
            .or_else(|| {
                self.list
                    .iter()
                    .find(|e| e.state.id == id && e.state.kind == EntityKind::Passive(MobKind::Pig))
                    .map(|e| {
                        (
                            WorldEntityKind::Mob(MobSpecies::Pig),
                            e.grounded,
                            e.was_in_water == Some(true),
                        )
                    })
            })
    }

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
    pub(crate) fn painting_boxes(&self) -> Vec<(u64, Aabb)> {
        self.extra
            .iter()
            .filter(|e| e.state.kind == WorldEntityKind::Painting)
            .map(|e| (e.state.id, e.ext_bounds()))
            .collect()
    }
    /// Offer every dropped item stack inside `area` to `take`, which returns how
    /// many items it accepted; fully taken item entities are removed.
    pub(crate) fn absorb_dropped(&mut self, area: Aabb, mut take: impl FnMut(ItemStack) -> u16) {
        for e in &mut self.list {
            if !area.intersects(&e.bounds()) || e.basket_pickup_delay != 0 {
                continue;
            }
            if let EntityKind::Dropped(stack) = &mut e.state.kind {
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

#[cfg(test)]
mod damage_tests {
    use super::*;
    use crate::{ChunkPos, WorldType};

    #[test]
    fn minecart_returns_to_station_or_loops_by_junction_orientation() {
        // Pinned 8.0.1 EntityMinecart.tick. The return track meets a straight
        // north-south rail sideways. With zero dot product the EXITS order
        // gives +Z for both layouts, even when that leads out of the loop.
        for station_south in [false, true] {
            let mut world = World::new(1, WorldType::Empty);
            world.ensure_chunk(ChunkPos::default()).unwrap();
            let z_at = |z| if station_south { 13 - z } else { z };
            for z in 1..=14 {
                world.set_block(BlockPos { x: 5, y: 9, z }, STONE, 0);
            }
            for (x, z, shape) in [
                (5, 4, 0),
                (5, 5, 0),
                (5, 6, 0),
                (5, 7, 0),
                (5, 8, 0),
                (5, 9, 9),
                (6, 9, 1),
                (7, 9, 8),
                (7, 8, 0),
                (7, 7, 0),
                (7, 6, 7),
                (6, 6, 1),
                (4, 6, 1),
                (3, 6, 1),
            ] {
                let p = BlockPos {
                    x,
                    y: 10,
                    z: z_at(z),
                };
                world.set_block(p.offset(Direction::Down), STONE, 0);
                let meta = match (station_south, shape) {
                    (true, 9) => 6,
                    (true, 8) => 7,
                    (true, 7) => 8,
                    _ => shape,
                };
                if (x, z) == (5, 8) {
                    world.set_block(p, 541, 8);
                } else {
                    world.set_block(p, 540, meta);
                }
            }
            let mut entities = Entities::default();
            let speed = if station_south { -0.2 } else { 0.2 };
            entities.spawn_extended(
                WorldEntityKind::Minecart,
                DVec3::new(5.5, 10.5, f64::from(z_at(4)) + 0.5),
                DVec3::Z * speed,
            );
            let cart = &mut entities.extra[0];
            for tick in 1..=400 {
                cart.cart(&world, None, &mut [], &mut [], &mut Vec::new());
                let (x, y, z, vz) = match (station_south, tick) {
                    (_, 32) => (
                        5.5,
                        10.5,
                        f64::from(z_at(6)) + 0.623512567884141,
                        0.11857206516877494,
                    ),
                    (true, 400) => (5.5, 10.349999994039536, 10.055019931861738, 0.),
                    (false, 400) => (7.5, 10.5, 7.341941094379148, -0.21147375407002858),
                    _ => continue,
                };
                assert!(
                    cart.state.position.abs_diff_eq(DVec3::new(x, y, z), 1e-12),
                    "tick {tick}: {:?}",
                    cart.state.position
                );
                assert!(cart.velocity.abs_diff_eq(DVec3::Z * vz, 1e-12));
            }
        }
    }

    #[test]
    fn minecart_station_entry_and_rider_launch() {
        // One complete Java tick, including the second rail lookup after movement.
        let mut world = World::new(1, WorldType::Empty);
        world.ensure_chunk(ChunkPos::default()).unwrap();
        for x in 4..=9 {
            world.set_block(BlockPos { x, y: 9, z: 5 }, STONE, 0);
            world.set_block(BlockPos { x, y: 10, z: 5 }, 540, 1);
        }
        world.set_block(BlockPos { x: 3, y: 10, z: 5 }, STONE, 0);
        for (x, speed, rider, rail, meta, expected_x, expected_v) in [
            (
                7.75,
                0.24999999999999953,
                None,
                8,
                1,
                8.12,
                0.11519999999999977,
            ),
            (
                7.75,
                0.24999999999999953,
                None,
                8,
                9,
                8.24,
                0.29039999999999955,
            ),
            (
                4.5,
                0.0099999999,
                Some(DVec3::X * 0.12),
                8,
                1,
                4.5194774998502245,
                0.0159220899005991,
            ),
            (
                4.5,
                0.,
                Some(DVec3::Z * 0.1),
                4,
                9,
                4.515458921423001,
                0.08055005954497517,
            ),
        ] {
            world.set_block(
                BlockPos {
                    x: rail,
                    y: 10,
                    z: 5,
                },
                541,
                meta,
            );
            let mut entities = Entities::default();
            entities.spawn_extended(
                WorldEntityKind::Minecart,
                DVec3::new(x, 10.5, 5.5),
                DVec3::X * speed,
            );
            let cart = &mut entities.extra[0];
            cart.cart(&world, rider, &mut [], &mut [], &mut Vec::new());
            assert!(
                (cart.state.position.x - expected_x).abs() < 1e-12,
                "{:?}",
                cart.state.position
            );
            assert!(cart.velocity.abs_diff_eq(DVec3::X * expected_v, 1e-12));
        }
    }

    #[test]
    fn minecart_mounting_pushing_and_furnace_pairs() {
        {
            // Pinned EntityMinecart.push(cow): mount result and both X velocities.
            let mut hash = 0xcbf29ce484222325u64;
            for kind in 0..=2 {
                for speed in [0., 0.099, 0.1, 0.101, 0.4] {
                    for offset in [0., 0.005, 0.25, -0.5, 1.1] {
                        let mut cart = Entity::new(
                            1,
                            WorldEntityKind::Minecart,
                            DVec3::ZERO,
                            DVec3::X * speed,
                        );
                        cart.original.insert("Type".into(), Tag::Int(kind));
                        let mut velocity = DVec3::ZERO;
                        let mounted = cart.push_actor(DVec3::X * offset, &mut velocity, true);
                        for n in [
                            i64::from(mounted),
                            (cart.velocity.x * 1e10).round() as i64,
                            (velocity.x * 1e10).round() as i64,
                        ] {
                            hash = (hash ^ n as u64).wrapping_mul(0x100000001b3);
                        }
                    }
                }
            }
            assert_eq!(hash, 0x7af6cdd6215cc7fd);
        }
        {
            let mut world = World::new(845231, WorldType::Empty);
            world.ensure_chunk(ChunkPos::default()).unwrap();
            for x in 0..16 {
                world.set_block(BlockPos { x, y: 9, z: 8 }, STONE, 0);
                world.set_block(BlockPos { x, y: 10, z: 8 }, 540, 1);
            }
            let mut player = crate::Player::new(DVec3::new(4., 10., 4.));
            let mut entities = Entities::default();
            let cart = entities.spawn_extended(
                WorldEntityKind::Minecart,
                DVec3::new(8., 10.35, 8.5),
                DVec3::X * 0.25,
            );
            let cow = entities.spawn_extended(
                WorldEntityKind::Mob(MobSpecies::Cow),
                DVec3::new(8.25, 10., 8.5),
                DVec3::ZERO,
            );
            entities.cart_contacts(&mut player, None);
            assert_eq!(entities.cart_passengers.get(&cart), Some(&cow));
            for x in [
                8.29955,
                8.597305395950,
                8.893276939323,
                9.187475317179,
                9.479911152554,
            ] {
                entities.tick_vehicles(
                    &mut world,
                    None,
                    &InputFrame::default(),
                    DVec3::ZERO,
                    &mut vec![],
                );
                entities.cart_contacts(&mut player, None);
                let pos = entities.entity_position(cow).unwrap();
                assert!((pos - DVec3::new(x, 10.2, 8.5)).length() < 1e-10, "{pos:?}");
            }
            entities.hurt_vehicle(
                &world,
                cart,
                5,
                VehicleHit::Player { creative: true },
                600,
                &mut JavaRandom::new(0),
            );
            assert!(!entities.cart_occupied(cart));
            assert!(entities.entity_position(cow).is_some());
        }
        {
            let mut player = crate::Player::new(DVec3::new(8., 10., 8.));
            let mut entities = Entities::default();
            let cart = entities.spawn_extended(
                WorldEntityKind::Minecart,
                DVec3::new(8., 10.35, 8.),
                DVec3::X * 0.4,
            );
            for offset in [-0.25, 0.25] {
                entities.spawn_extended(
                    WorldEntityKind::Mob(MobSpecies::Pig),
                    DVec3::new(8. + offset, 10., 8.),
                    DVec3::ZERO,
                );
            }
            entities.cart_contacts(&mut player, Some(cart));
            assert!(!entities.cart_occupied(cart));
            assert!(entities.list[0].velocity.x < 0. && entities.list[1].velocity.x > 0.);
            entities.cart_contacts(&mut player, None);
            assert_eq!(
                entities.cart_passengers.get(&cart),
                Some(&entities.list[0].state.id)
            );
        }
        {
            for (a, b, vx, wx) in [
                (0, 0, 0.045, 0.111),
                (0, 2, -0.04, -0.014),
                (2, 0, 0.105, 0.196),
                (2, 2, 0.045, 0.111),
            ] {
                let mut entities = Entities::default();
                for (kind, x, speed) in [(a, 6.5, 0.15), (b, 7.5, -0.02)] {
                    let id = entities.spawn_extended(
                        WorldEntityKind::Minecart,
                        DVec3::new(x, 11.5, 8.5),
                        DVec3::X * speed,
                    );
                    entities
                        .data_mut(id)
                        .unwrap()
                        .insert("Type".into(), Tag::Int(kind));
                }
                let (cart, others) = entities.extra.split_first_mut().unwrap();
                cart.push_cart(&mut others[0]);
                assert!((cart.velocity.x - vx).abs() < 1e-12);
                assert!((others[0].velocity.x - wx).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn minecart_rail_physics_and_vehicle_damage() {
        // MODEL-05: `EntityMinecart.getPos`/`getPosOffs` and the hit rocking of both vehicles.
        {
            let mut world = World::new(1, WorldType::Empty);
            world.ensure_chunk(ChunkPos::default()).unwrap();
            for (x, shape) in [(4, 1), (8, 2)] {
                world.set_block(BlockPos { x, y: 10, z: 8 }, 540, shape);
            }
            let mut entities = Entities::default();
            let mut cart = |x, velocity| {
                let at = DVec3::new(x, 10.35, 8.7);
                entities.spawn_extended(WorldEntityKind::Minecart, at, velocity)
            };
            cart(4.5, DVec3::X * 0.1);
            cart(8.5, DVec3::X * -0.1);
            let hit = cart(12.5, DVec3::ZERO);
            let poses = |entities: &Entities| -> Vec<VehiclePose> {
                entities.vehicle_poses(&world, 0.25).flatten().collect()
            };
            let [flat, slope, loose] = poses(&entities)[..] else {
                panic!("three vehicles");
            };
            assert!(flat.position.abs_diff_eq(DVec3::new(4.5, 10.5, 8.5), 1e-9));
            assert_eq!((flat.yaw.abs(), flat.pitch, flat.flipped), (180., 0., true));
            assert!(slope.position.abs_diff_eq(DVec3::new(8.5, 11., 8.5), 1e-9));
            assert!((slope.pitch + 44.93).abs() < 0.01, "{slope:?}");
            assert!(!slope.flipped);
            // Without a rail the cart keeps its own position and yaw.
            assert_eq!(loose.position, DVec3::new(12.5, 10.35, 8.7));
            assert_eq!((loose.pitch, loose.rock), (0., 0.));

            let mut rng = JavaRandom::new(0);
            entities.hurt_vehicle(
                &world,
                hit,
                1,
                VehicleHit::Player { creative: false },
                600,
                &mut rng,
            );
            let rock = 9.75_f32.sin() * 9.75 * 9.75 / 10.;
            assert_eq!(poses(&entities)[2].rock, -rock);
            entities.hurt_vehicle(
                &world,
                hit,
                1,
                VehicleHit::Player { creative: false },
                600,
                &mut rng,
            );
            assert!(
                poses(&entities)[2].rock * rock > 0.,
                "each hit flips the direction"
            );

            // EntityMinecart.ejectRider, including head obstructions and the fallback.
            let pos = DVec3::new(6.85, 11.5, 8.65);
            for (x, z, y) in [(5, 8, 12), (7, 8, 11), (6, 7, 12), (6, 9, 11)] {
                assert_eq!(
                    Entities::cart_exit(&world, pos),
                    DVec3::new(f64::from(x) + 0.5, 11., f64::from(z) + 0.5)
                );
                world.set_block(BlockPos { x, y, z }, STONE, 0);
            }
            assert_eq!(Entities::cart_exit(&world, pos), DVec3::new(6.5, 12., 8.5));
        }

        {
            let mut world = World::new(845231, WorldType::Empty);
            world.ensure_chunk(ChunkPos::default()).unwrap();
            let rail = |x, z| BlockPos { x, y: 11, z };
            for (meta, x, speed) in [(1, 6.611, 0.03456), (9, 6.854, 0.25584)] {
                world.set_block(rail(6, 8), 541, meta);
                let mut entities = Entities::default();
                entities.spawn_extended(
                    WorldEntityKind::Minecart,
                    DVec3::new(6.5, 11.5, 8.5),
                    DVec3::X * 0.15,
                );
                let cart = &mut entities.extra[0];
                cart.cart(&world, None, &mut [], &mut [], &mut Vec::new());
                assert!((cart.state.position.x - x).abs() < 1e-7);
                assert!((cart.velocity.x - speed).abs() < 1e-7);
            }
            // RAIL-04: stopped carts need a normal cube at the rail end.
            for (end, speed) in [(STAIRS_COBBLE_STONE, 0.), (80, 0.), (STONE, 0.02)] {
                world.set_block(rail(5, 8), end, 0);
                let mut entities = Entities::default();
                entities.spawn_extended(
                    WorldEntityKind::Minecart,
                    DVec3::new(6.5, 11.5, 8.5),
                    DVec3::ZERO,
                );
                let cart = &mut entities.extra[0];
                cart.cart_iteration(&world, None);
                assert_eq!(cart.velocity.x, speed);
            }
            // RAIL-06/07: rider drag still updates a legacy furnace cart's push axis.
            world.set_block(rail(8, 8), 540, 1);
            let mut entities = Entities::default();
            entities.spawn_extended(
                WorldEntityKind::Minecart,
                DVec3::new(8.5, 11.5, 8.5),
                DVec3::X * 0.15,
            );
            let cart = &mut entities.extra[0];
            cart.original.insert("Type".into(), Tag::Int(2));
            cart.original.insert("PushZ".into(), Tag::Double(1.));
            cart.original.insert("Fuel".into(), Tag::Short(73));
            cart.cart_iteration(&world, Some(DVec3::ZERO));
            assert_eq!(cart.velocity.x, 0.15 * 0.997);
            assert_eq!(cart.original["PushX"], Tag::Double(cart.velocity.x));
            assert_eq!(cart.original["PushZ"], Tag::Double(0.));
            assert_eq!(cart.original["Fuel"], Tag::Int(73));
            world.set_block(rail(9, 8), 540, 7);
            world.set_block(rail(9, 9), 540, 0);
            for (furnace, x, z, speed) in [
                (false, 9.577888, 9.077888, 0.1082084),
                (true, 9.5, 9.258081, 0.1611164),
            ] {
                let mut entities = Entities::default();
                entities.spawn_extended(
                    WorldEntityKind::Minecart,
                    DVec3::new(8.8, 11.5, 8.5),
                    DVec3::X * 0.15,
                );
                let cart = &mut entities.extra[0];
                if furnace {
                    cart.original.insert("Type".into(), Tag::Int(2));
                    cart.original.insert("PushX".into(), Tag::Double(1.));
                    cart.original.insert("Fuel".into(), Tag::Short(1600));
                }
                for _ in 0..4 {
                    cart.cart(&world, None, &mut [], &mut [], &mut Vec::new());
                }
                assert!(cart.state.position.distance(DVec3::new(x, 11.5, z)) < 1e-6);
                assert!(cart.velocity.distance(DVec3::Z * speed) < 1e-6);
                if furnace {
                    assert_eq!(cart.original["PushZ"], Tag::Double(cart.velocity.z));
                    assert!(matches!(cart.original["Fuel"], Tag::Int(_)));
                }
            }

            // EntityMinecart.tick with a passenger, sampled at partial ticks.
            for x in 6..=8 {
                world.set_block(rail(x, 8), 540, 1);
            }
            let mut entities = Entities::default();
            let mut start = 6.85;
            entities.spawn_extended(
                WorldEntityKind::Minecart,
                DVec3::new(start, 11.5, 8.5),
                DVec3::X * 0.15,
            );
            for end in [
                7.0746625,
                7.297979046962499,
                7.519957704492148,
                7.740606487884534,
                7.959933364415619,
            ] {
                entities.begin_tick();
                let cart = &mut entities.extra[0];
                cart.cart(&world, Some(DVec3::ZERO), &mut [], &mut [], &mut Vec::new());
                for t in [0., 0.25, 0.5, 0.75, 1.] {
                    let pose = cart.vehicle_pose(&world, t).unwrap();
                    assert!(
                        (pose.position.x - (start + (end - start) * f64::from(t))).abs() < 1e-9
                    );
                }
                start = end;
            }
        }
        {
            let mut world = World::new(887, WorldType::Empty);
            world.ensure_chunk(ChunkPos::default()).unwrap();
            let input = InputFrame::default();
            let position = DVec3::new(8.5, 10., 8.5);
            for mode in -2..=3 {
                for creative in [false, true] {
                    for damage in [1, 4, 5] {
                        for gap in [0, 4, 12] {
                            let mut entities = Entities::default();
                            let kind = if mode < 0 {
                                WorldEntityKind::Boat
                            } else {
                                WorldEntityKind::Minecart
                            };
                            let id = entities.spawn_extended(kind, position, DVec3::ZERO);
                            let e = entities.data_mut(id).unwrap();
                            if mode == -2 {
                                let flag = Compound::from([
                                    ("id".into(), Tag::Short(16526)),
                                    ("Count".into(), Tag::Byte(1)),
                                    ("Damage".into(), Tag::Short(0)),
                                    (
                                        "Data".into(),
                                        Tag::Compound(Compound::from([(
                                            "Audit".into(),
                                            Tag::Int(37),
                                        )])),
                                    ),
                                ]);
                                e.insert("Flag".into(), Tag::Compound(flag));
                            }
                            if mode >= 0 {
                                e.insert("Type".into(), Tag::Int(if mode == 3 { 1 } else { mode }));
                                if mode == 3 {
                                    e.insert("TypeMeta".into(), Tag::Int(0xa1));
                                }
                                if matches!(mode, 1 | 3) {
                                    let cargo = Compound::from([
                                        ("Slot".into(), Tag::Byte(2)),
                                        ("id".into(), Tag::Short(1)),
                                        ("Count".into(), Tag::Byte(7)),
                                        ("Damage".into(), Tag::Short(0)),
                                        (
                                            "Data".into(),
                                            Tag::Compound(Compound::from([(
                                                "Audit".into(),
                                                Tag::Int(73),
                                            )])),
                                        ),
                                    ]);
                                    e.insert(
                                        "Items".into(),
                                        Tag::List {
                                            elem_tag: 10,
                                            items: vec![Tag::Compound(cargo)],
                                        },
                                    );
                                }
                            }
                            let mut rng = JavaRandom::new(887);
                            let mut hits = 0;
                            while entities.entity_position(id).is_some() && hits < 12 {
                                entities.hurt_vehicle(
                                    &world,
                                    id,
                                    damage,
                                    VehicleHit::Player { creative },
                                    600,
                                    &mut rng,
                                );
                                hits += 1;
                                if entities.entity_position(id).is_some() {
                                    for _ in 0..gap {
                                        entities.tick_vehicles(
                                            &mut world,
                                            None,
                                            &input,
                                            DVec3::ZERO,
                                            &mut Vec::new(),
                                        );
                                        let e = &mut entities.extra[0];
                                        e.state.position = position;
                                        e.velocity = DVec3::ZERO;
                                    }
                                }
                            }
                            let mut drops = entities
                                .list
                                .iter()
                                .filter_map(|item| {
                                    let EntityKind::Dropped(stack) = item.state.kind else {
                                        return None;
                                    };
                                    let audit = stack
                                        .item_data()
                                        .get("Audit")
                                        .and_then(|x| match x {
                                            Tag::Int(v) => Some(*v),
                                            _ => None,
                                        })
                                        .unwrap_or(0);
                                    Some(format!(
                                        "{}:{}:{}:{audit}",
                                        stack.id, stack.meta, stack.count
                                    ))
                                })
                                .collect::<Vec<_>>();
                            drops.sort();
                            let alive = entities.entity_position(id).is_some();
                            println!(
                                "vehicle-case {mode} {creative} {damage} {gap} {hits} {alive} {}",
                                drops.join(",")
                            );
                            let expected_break = if creative {
                                1
                            } else {
                                (1..=12)
                                    .find(|&n| 10 * damage * n - gap * (n - 1) > 40)
                                    .unwrap_or(13)
                            };
                            assert_eq!(hits, expected_break.min(12));
                            assert_eq!(alive, expected_break > 12);
                            if !alive && matches!(mode, 1 | 3) {
                                assert!(drops.iter().any(|item| item == "1:0:7:73"));
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn minecart_java_motion_fuel_and_smoke() {
        // Pinned 8.0.1 EntityMinecart traces from a disposable WorldClient.
        let close = |a: f64, b: f64| (a - b).abs() < 1e-12;
        let tick = |world: &World, cart: &mut Entity<WorldEntityKind>| {
            cart.cart(world, None, &mut [], &mut [], &mut Vec::new());
        };
        {
            let mut world = World::new(1, WorldType::Empty);
            world.ensure_chunk(ChunkPos::default()).unwrap();
            for x in 0..16 {
                world.set_block(BlockPos { x, y: 9, z: 8 }, STONE, 0);
            }
            for x in 2..=13 {
                world.set_block(BlockPos { x, y: 10, z: 8 }, 540, 1);
            }
            let mut entities = Entities::default();
            entities.spawn_extended(
                WorldEntityKind::Minecart,
                DVec3::new(4.5, 10.5, 8.5),
                DVec3::X * 0.2,
            );
            for (x, xd) in [
                (4.892, 0.18432),
                (5.2532672, 0.169869312),
                (5.58621105152, 0.1565515579392),
                (5.893052105080832, 0.14427791579676666),
            ] {
                tick(&world, &mut entities.extra[0]);
                let cart = &entities.extra[0];
                assert!(close(cart.state.position.x, x), "{:?}", cart.state.position);
                assert!(close(cart.velocity.x, xd), "{}", cart.velocity.x);
                assert!(close(cart.state.position.y, 10.5));
            }
        }
        {
            let mut world = World::new(1, WorldType::Empty);
            world.ensure_chunk(ChunkPos::default()).unwrap();
            for x in 0..16 {
                world.set_block(BlockPos { x, y: 9, z: 8 }, STONE, 0);
            }
            world.set_block(BlockPos { x: 6, y: 10, z: 8 }, 540, 1);
            world.set_block(BlockPos { x: 7, y: 10, z: 8 }, 540, 2);
            world.set_block(BlockPos { x: 8, y: 11, z: 8 }, STONE, 0);
            world.set_block(BlockPos { x: 8, y: 12, z: 8 }, 540, 1);
            let mut entities = Entities::default();
            entities.spawn_extended(
                WorldEntityKind::Minecart,
                DVec3::new(6.5, 10.5, 8.5),
                DVec3::X * 0.2,
            );
            for (x, y, xd) in [
                (6.892, 10.5, 0.18432),
                (7.2416387, 10.7416387, 0.150440017),
                (7.50624475747, 11.00624475747, 0.11100047182769994),
                (7.502187490463257, 11.002187490463257, -0.007890625),
                (7.462811709213257, 10.962811709213257, -0.023909382812499973),
            ] {
                tick(&world, &mut entities.extra[0]);
                let cart = &entities.extra[0];
                assert!(close(cart.state.position.x, x), "{:?}", cart.state.position);
                assert!(close(cart.state.position.y, y), "{:?}", cart.state.position);
                assert!(close(cart.velocity.x, xd), "{}", cart.velocity.x);
            }
        }
        {
            let mut world = World::new(1, WorldType::Empty);
            world.ensure_chunk(ChunkPos::default()).unwrap();
            for x in 0..16 {
                world.set_block(BlockPos { x, y: 9, z: 8 }, STONE, 0);
            }
            for x in 2..=13 {
                world.set_block(BlockPos { x, y: 10, z: 8 }, 540, 1);
            }
            let mut entities = Entities::default();
            entities.spawn_extended(
                WorldEntityKind::Minecart,
                DVec3::new(4.5, 10.5, 8.5),
                DVec3::ZERO,
            );
            let cart = &mut entities.extra[0];
            cart.original.insert("Type".into(), Tag::Int(2));
            cart.original.insert("PushX".into(), Tag::Double(1.));
            // Missing Fuel defaults to zero. Seed 12345 burns on iteration six.
            cart.rng = JavaRandom::new(12345);
            let mut smoke = Vec::new();
            for _ in 0..3 {
                cart.cart(&world, None, &mut [], &mut [], &mut smoke);
            }
            assert_eq!(smoke.len(), 1);
            assert!(smoke[0].distance(DVec3::new(4.926060826175078, 11.3, 8.5)) < 1e-12);
            assert_eq!(cart.original.get("Fuel"), Some(&Tag::Int(-1)));
            assert!(!cart.original.contains_key("PushX"));
            assert!(!cart.original.contains_key("PushZ"));
            let coast = cart.velocity.x;
            tick(&world, cart);
            assert!(cart.velocity.x < coast);

            // Seed zero burns on iteration three, before the second move of tick two.
            cart.state.position = DVec3::new(4.5, 10.5, 8.5);
            cart.velocity = DVec3::ZERO;
            cart.rng = JavaRandom::new(0);
            cart.original.insert("Fuel".into(), Tag::Int(1200));
            cart.original.insert("PushX".into(), Tag::Double(1.));
            smoke.clear();
            for _ in 0..2 {
                cart.cart(&world, None, &mut [], &mut [], &mut smoke);
            }
            assert_eq!(cart.original.get("Fuel"), Some(&Tag::Int(1199)));
            assert_eq!(smoke.len(), 1);
            assert!(smoke[0].distance(DVec3::new(4.6062912, 11.3, 8.5)) < 1e-12);
            assert!(close(cart.state.position.x, 4.6968316416));
        }
    }
}
