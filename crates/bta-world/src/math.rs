//! Lookup-table trigonometry used by MathHelper in BTA.
pub(crate) fn trig(angle: f32, cos: bool) -> f32 {
    let index = ((angle * 10430.38 + if cos { 16384. } else { 0. }) as i32) & 65535;
    (f64::from(index) * std::f64::consts::TAU / 65536.).sin() as f32
}
