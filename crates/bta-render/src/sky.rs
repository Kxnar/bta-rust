use crate::RenderFrameInput;
use glam::Vec3;
pub(crate) fn colors(f: &RenderFrameInput) -> ([f32; 3], [f32; 3]) {
    if f.underwater {
        return ([0.04, 0.12, 0.24], [0.04, 0.12, 0.24]);
    }
    let sky = Vec3::from(f.season.sky_rgb([0.43, 0.64, 1.], f.partial_tick))
        .max(Vec3::new(0.018, 0.024, 0.065));
    (f.season.fog_rgb(f.partial_tick), sky.to_array())
}
