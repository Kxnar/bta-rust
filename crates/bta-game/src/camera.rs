//! F5 perspective cycling (`GameSettings.THIRD_PERSON_VIEW`) and the third-person
//! camera boom from `WorldRenderer.orientCamera`.

use crate::app::{View, look_vector};
use bta_world::{World, physics};
use glam::DVec3;

/// BTA's `thirdPersonDistance` (4 blocks behind or in front of the eye).
pub const BOOM_DISTANCE: f64 = 4.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CameraMode {
    #[default]
    FirstPerson,
    /// Camera behind the player, looking where the player looks.
    ThirdPersonBack,
    /// Camera in front of the player, looking back at the face.
    ThirdPersonFront,
}

impl CameraMode {
    /// F5 order: first person -> behind -> front -> first person.
    pub fn next(self) -> Self {
        match self {
            Self::FirstPerson => Self::ThirdPersonBack,
            Self::ThirdPersonBack => Self::ThirdPersonFront,
            Self::ThirdPersonFront => Self::FirstPerson,
        }
    }

    pub fn is_third_person(self) -> bool {
        self != Self::FirstPerson
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::FirstPerson => "First Person",
            Self::ThirdPersonBack => "Third Person (Back)",
            Self::ThirdPersonFront => "Third Person (Front)",
        }
    }
}

/// How far the boom can extend before hitting a block: like `orientCamera`, eight
/// rays from the eye offset by +-0.1 on each axis, keeping the shortest hit.
pub fn boom_length(world: &World, eye: DVec3, dir: DVec3, max: f64) -> f64 {
    let mut best = max;
    for i in 0..8 {
        let off = DVec3::new(
            if i & 1 == 0 { -0.1 } else { 0.1 },
            if i & 2 == 0 { -0.1 } else { 0.1 },
            if i & 4 == 0 { -0.1 } else { 0.1 },
        );
        if let Some(hit) = physics::raycast_block(world, eye + off, dir, max) {
            best = best.min(hit.distance);
        }
    }
    best.max(0.0)
}

/// The rendered camera for `mode`, given the first-person eye view.
pub fn camera_view(world: &World, first_person: View, mode: CameraMode) -> View {
    let look = look_vector(first_person.yaw, first_person.pitch).as_dvec3();
    match mode {
        CameraMode::FirstPerson => first_person,
        CameraMode::ThirdPersonBack => {
            let d = boom_length(world, first_person.eye, -look, BOOM_DISTANCE);
            View {
                eye: first_person.eye - look * d,
                ..first_person
            }
        }
        CameraMode::ThirdPersonFront => {
            let d = boom_length(world, first_person.eye, look, BOOM_DISTANCE);
            View {
                eye: first_person.eye + look * d,
                yaw: (first_person.yaw + 180.0).rem_euclid(360.0),
                pitch: -first_person.pitch,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bta_world::{BlockPos, WorldType, ids};

    #[test]
    fn f5_cycles_and_boom_clips_into_walls() {
        assert_eq!(CameraMode::FirstPerson.next(), CameraMode::ThirdPersonBack);
        assert_eq!(
            CameraMode::ThirdPersonBack.next(),
            CameraMode::ThirdPersonFront
        );
        assert_eq!(CameraMode::ThirdPersonFront.next(), CameraMode::FirstPerson);
        assert!(!CameraMode::FirstPerson.is_third_person());

        let mut world = World::new(3, WorldType::Empty);
        world
            .ensure_chunk(bta_world::ChunkPos { x: 0, z: 0 })
            .unwrap();
        let eye = DVec3::new(8.5, 100.5, 8.5);
        let fp = View {
            eye,
            yaw: 0.0,
            pitch: 0.0,
        };
        // Open air: the full 4-block boom, behind (-Z when facing +Z).
        let v = camera_view(&world, fp, CameraMode::ThirdPersonBack);
        assert!((v.eye.z - (eye.z - BOOM_DISTANCE)).abs() < 1e-6, "{v:?}");
        let f = camera_view(&world, fp, CameraMode::ThirdPersonFront);
        assert!((f.eye.z - (eye.z + BOOM_DISTANCE)).abs() < 1e-6);
        assert_eq!(f.yaw, 180.0);
        // A wall two blocks behind the eye shortens the boom.
        for y in 98..103 {
            for x in 6..11 {
                world.set_block(BlockPos { x, y, z: 6 }, ids::STONE, 0);
            }
        }
        let v = camera_view(&world, fp, CameraMode::ThirdPersonBack);
        assert!(v.eye.z > 7.0 && v.eye.z < eye.z, "{v:?}");
    }
}
