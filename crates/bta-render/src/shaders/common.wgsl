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
    /// x: display gamma exponent (1.5 - GAMMA), y: colorblind mode (0..4),
    /// z: ortho camera flag (1.0 in Photo Mode), w: rainbow alpha (0..1).
    post: vec4f,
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

fn cb_correction(tex: vec3f, mode: u32) -> vec3f {
    if mode < 1u || mode > 4u { return tex; }
    if mode == 4u {
        return vec3f((tex.r + tex.g + tex.b) / 3.0);
    }
    let L = 17.8824 * tex.r + 43.5161 * tex.g + 4.11935 * tex.b;
    let M = 3.45565 * tex.r + 27.1554 * tex.g + 3.86714 * tex.b;
    let S = 0.0299566 * tex.r + 0.184309 * tex.g + 1.46709 * tex.b;
    var l = L;
    var m = M;
    var s = S;
    if mode == 1u {
        l = 2.02344 * M - 2.52581 * S;
    } else if mode == 2u {
        m = 0.494207 * L + 1.24827 * S;
    } else if mode == 3u {
        s = -0.395913 * L + 0.801109 * M;
    }
    let err = vec3f(
        0.0809444479 * l - 0.130504409 * m + 0.116721066 * s,
        -0.0102485335 * l + 0.0540193266 * m - 0.113614708 * s,
        -0.000365296938 * l - 0.00412161469 * m + 0.693511405 * s,
    );
    let diff = tex - err;
    return clamp(tex + vec3f(0.0, diff.r * 0.7 + diff.g, diff.r * 0.7 + diff.b), vec3f(0.0), vec3f(1.0));
}

fn display_color(color: vec4f) -> vec4f {
    // Fast scalar skip when stock display settings are active (non-sRGB target,
    // gamma == 0.5, ColorblindMode::None): avoids colorblind/gamma/sRGB ALU work.
    if g.flags.z == 0u {
        return color;
    }
    var rgb = color.rgb;
    let cb = (g.flags.z >> 2u) & 7u;
    if cb != 0u {
        rgb = cb_correction(rgb, cb);
    }
    if (g.flags.z & 2u) != 0u {
        rgb = pow(max(rgb, vec3f(0.0)), vec3f(g.post.x));
    }
    if (g.flags.z & 1u) != 0u {
        let linear = select(rgb / 12.92, pow((rgb + 0.055) / 1.055, vec3f(2.4)),
                            rgb > vec3f(0.04045));
        return vec4f(linear, color.a);
    }
    return vec4f(rgb, color.a);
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
