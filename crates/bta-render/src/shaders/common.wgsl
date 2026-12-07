struct Globals {
    vp: mat4x4f,
    inv_vp: mat4x4f,
    camera_distance: vec4f,
    fog: vec4f,
    sky_angle: vec4f,
    screen: vec4f,
    flags: vec4u,
    sunrise: vec4f,
    clouds: vec4f,
    projection: mat4x4f,
    effects: vec4f,
}

struct Section {
    origin: vec4f,
    offsets: array<u32, 7>,
    counts: array<u32, 7>,
    total: u32,
    pad: u32,
}

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var<storage, read> sections: array<Section>;

fn display_color(color: vec4f) -> vec4f {
    if g.flags.z != 0u {
        let linear = select(color.rgb / 12.92, pow((color.rgb + 0.055) / 1.055, vec3f(2.4)),
                            color.rgb > vec3f(0.04045));
        return vec4f(linear, color.a);
    }
    return color;
}

fn radial_fog(d: f32) -> f32 {
    // FogManager: water EXP 0.1, lava EXP 2.0, Nether linear from the eye,
    // Overworld linear from fogEnd * 0.25 * weatherScale to fogEnd.
    let mode = u32(g.effects.y + 0.5);
    if mode == 1u { return 1. - exp(-0.1 * d); }
    if mode == 2u { return 1. - exp(-2. * d); }
    if mode == 3u { return clamp(d / g.fog.w, 0., 1.); }
    let start_frac = bitcast<f32>(g.flags.w);
    return clamp((d / g.fog.w - start_frac) / max(1. - start_frac, 0.0001), 0., 1.);
}
