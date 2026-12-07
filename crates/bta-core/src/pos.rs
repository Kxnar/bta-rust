#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Ord, PartialOrd)]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Ord, PartialOrd)]
pub struct ChunkPos {
    pub x: i32,
    pub z: i32,
}
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Ord, PartialOrd)]
pub struct SectionPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl BlockPos {
    /// Block containing a position in continuous world coordinates.
    pub fn from_coords(pos: [f64; 3]) -> Self {
        let [x, y, z] = pos.map(|v| v.floor() as i32);
        Self { x, y, z }
    }

    pub fn chunk(self) -> ChunkPos {
        ChunkPos {
            x: self.x >> 4,
            z: self.z >> 4,
        }
    }
    pub fn section(self) -> SectionPos {
        SectionPos {
            x: self.x >> 4,
            y: self.y >> 4,
            z: self.z >> 4,
        }
    }
    pub fn offset(self, d: Direction) -> Self {
        let (x, y, z) = d.normal();
        Self {
            x: self.x.wrapping_add(x),
            y: self.y.wrapping_add(y),
            z: self.z.wrapping_add(z),
        }
    }
}
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Direction {
    Down = 0,
    Up,
    North,
    South,
    West,
    East,
}
impl Direction {
    pub const ALL: [Self; 6] = [
        Self::Down,
        Self::Up,
        Self::North,
        Self::South,
        Self::West,
        Self::East,
    ];
    pub const HORIZONTAL: [Self; 4] = [Self::North, Self::East, Self::South, Self::West];
    pub const fn opposite(self) -> Self {
        Self::ALL[(self as usize) ^ 1]
    }
    pub const fn is_horizontal(self) -> bool {
        self as u8 >= 2
    }
    pub const fn normal(self) -> (i32, i32, i32) {
        [
            (0, -1, 0),
            (0, 1, 0),
            (0, 0, -1),
            (0, 0, 1),
            (-1, 0, 0),
            (1, 0, 0),
        ][self as usize]
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min_x: f64,
    pub min_y: f64,
    pub min_z: f64,
    pub max_x: f64,
    pub max_y: f64,
    pub max_z: f64,
}
impl Aabb {
    pub fn intersects(&self, b: &Self) -> bool {
        self.max_x > b.min_x
            && self.min_x < b.max_x
            && self.max_y > b.min_y
            && self.min_y < b.max_y
            && self.max_z > b.min_z
            && self.min_z < b.max_z
    }
    pub fn offset(&self, x: f64, y: f64, z: f64) -> Self {
        Self {
            min_x: self.min_x + x,
            min_y: self.min_y + y,
            min_z: self.min_z + z,
            max_x: self.max_x + x,
            max_y: self.max_y + y,
            max_z: self.max_z + z,
        }
    }
    pub fn expand(&self, x: f64, y: f64, z: f64) -> Self {
        Self {
            min_x: self.min_x + x.min(0.),
            min_y: self.min_y + y.min(0.),
            min_z: self.min_z + z.min(0.),
            max_x: self.max_x + x.max(0.),
            max_y: self.max_y + y.max(0.),
            max_z: self.max_z + z.max(0.),
        }
    }
    pub(crate) fn clip_x_collide(&self, b: &Self, delta: f64) -> f64 {
        if b.max_y > self.min_y
            && b.min_y < self.max_y
            && b.max_z > self.min_z
            && b.min_z < self.max_z
        {
            if delta > 0. && b.max_x <= self.min_x {
                return delta.min(self.min_x - b.max_x);
            }
            if delta < 0. && b.min_x >= self.max_x {
                return delta.max(self.max_x - b.min_x);
            }
        }
        delta
    }
    pub(crate) fn clip_y_collide(&self, b: &Self, delta: f64) -> f64 {
        if b.max_x > self.min_x
            && b.min_x < self.max_x
            && b.max_z > self.min_z
            && b.min_z < self.max_z
        {
            if delta > 0. && b.max_y <= self.min_y {
                return delta.min(self.min_y - b.max_y);
            }
            if delta < 0. && b.min_y >= self.max_y {
                return delta.max(self.max_y - b.min_y);
            }
        }
        delta
    }
    pub(crate) fn clip_z_collide(&self, b: &Self, delta: f64) -> f64 {
        if b.max_x > self.min_x
            && b.min_x < self.max_x
            && b.max_y > self.min_y
            && b.min_y < self.max_y
        {
            if delta > 0. && b.max_z <= self.min_z {
                return delta.min(self.min_z - b.max_z);
            }
            if delta < 0. && b.min_z >= self.max_z {
                return delta.max(self.max_z - b.min_z);
            }
        }
        delta
    }
    pub fn clip_movement(&self, obstacles: &[Self], x: f64, y: f64, z: f64) -> (f64, f64, f64) {
        let y = obstacles.iter().fold(y, |d, o| o.clip_y_collide(self, d));
        let moved = self.offset(0., y, 0.);
        let x = obstacles.iter().fold(x, |d, o| o.clip_x_collide(&moved, d));
        let moved = moved.offset(x, 0., 0.);
        let z = obstacles.iter().fold(z, |d, o| o.clip_z_collide(&moved, d));
        (x, y, z)
    }
}

#[cfg(test)]
mod tests {
    use super::BlockPos;

    #[test]
    fn continuous_coordinates_floor_and_saturate() {
        assert_eq!(
            BlockPos::from_coords([-0.01, -16.0, 15.99]),
            BlockPos {
                x: -1,
                y: -16,
                z: 15
            }
        );
        assert_eq!(
            BlockPos::from_coords([f64::NEG_INFINITY, f64::INFINITY, f64::NAN]),
            BlockPos {
                x: i32::MIN,
                y: i32::MAX,
                z: 0
            }
        );
    }
}
