//! F5 perspective cycling (`GameSettings.THIRD_PERSON_VIEW`) and the third-person
//! camera boom from `EntityCameraThirdPersonRear`.

use crate::app::View;
use bta_world::{World, physics};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CameraMode {
    #[default]
    FirstPerson,
    /// Camera behind the player, looking where the player looks.
    ThirdPersonBack,
    /// Camera in front of the player, looking back at the face.
    ThirdPersonFront,
}

impl CameraMode {
    /// F5 order: first person -> behind -> front -> first person.
    pub(crate) fn next(self) -> Self {
        match self {
            Self::FirstPerson => Self::ThirdPersonBack,
            Self::ThirdPersonBack => Self::ThirdPersonFront,
            Self::ThirdPersonFront => Self::FirstPerson,
        }
    }

    pub(crate) fn is_third_person(self) -> bool {
        self != Self::FirstPerson
    }
}

/// The client caches distance by partial tick for the lifetime of each camera.
#[derive(Default)]
pub(crate) struct CameraBoom {
    mode: CameraMode,
    partial: f32,
    distance: f64,
}

impl CameraBoom {
    pub(crate) fn view(
        &mut self,
        world: &World,
        mut view: View,
        mode: CameraMode,
        partial: f32,
    ) -> View {
        if self.mode != mode {
            *self = Self {
                mode,
                ..Default::default()
            };
        }
        match mode {
            CameraMode::FirstPerson => return view,
            CameraMode::ThirdPersonBack => {}
            CameraMode::ThirdPersonFront => {
                view.yaw += 180.;
                view.pitch = -view.pitch;
            }
        }
        let dir = physics::camera_direction(view.yaw, view.pitch);
        if partial != self.partial {
            self.partial = partial;
            let reach = 5. * dir.length();
            let hit = physics::raycast_colliders(world, view.eye, -dir, reach);
            self.distance = (hit.map_or(reach, |h| h.distance) - 0.5).max(0.);
        }
        view.eye -= dir * self.distance;
        view
    }
}

/// Standalone captures sample a new camera at the end of the tick.
pub(crate) fn camera_view(world: &World, view: View, mode: CameraMode) -> View {
    CameraBoom::default().view(world, view, mode, 1.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bta_world::{BlockPos, WorldType, ids};
    use glam::DVec3;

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
        let mut boom = CameraBoom::default();
        let back = CameraMode::ThirdPersonBack;
        assert_eq!(boom.view(&world, fp, back, 0.).eye, eye);
        // A flower has selection bounds but no camera collision.
        world.set_block(BlockPos { x: 8, y: 100, z: 6 }, 330, 0);
        assert_eq!(boom.view(&world, fp, back, 0.5).eye.z, 4.0);
        let v = camera_view(&world, fp, CameraMode::ThirdPersonBack);
        assert!((v.eye.z - (eye.z - 4.5)).abs() < 1e-6, "{v:?}");
        let f = camera_view(&world, fp, CameraMode::ThirdPersonFront);
        assert!((f.eye.z - (eye.z + 4.5)).abs() < 1e-6);
        assert_eq!(f.yaw, 180.0);
        // A wall two blocks behind the eye shortens the boom.
        for y in 98..103 {
            for x in 6..11 {
                world.set_block(BlockPos { x, y, z: 6 }, ids::STONE, 0);
            }
        }
        let v = camera_view(&world, fp, CameraMode::ThirdPersonBack);
        assert_eq!(v.eye.z, 7.5);
        assert_eq!(boom.view(&world, fp, back, 0.5).eye.z, 4.0);
        assert_eq!(boom.view(&world, fp, back, 1.).eye.z, 7.5);
    }
}
