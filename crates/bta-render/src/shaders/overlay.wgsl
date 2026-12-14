@group(0) @binding(3) var atlas: texture_2d_array<f32>;
@group(0) @binding(4) var samp: sampler;
@group(0) @binding(5) var lightmap: texture_2d<f32>;
@group(0) @binding(6) var linear_samp: sampler;
@group(0) @binding(8) var font: texture_2d_array<f32>;
@group(0) @binding(9) var cmasks: texture_2d_array<f32>;
@group(0) @binding(13) var skins: texture_2d_array<f32>;
@group(0) @binding(17) var misc: texture_2d_array<f32>;

// Flag bits shared with the overlay and entities_gpu modules.
const HAND: u32 = 1u;
const SKIN: u32 = 2u;
const FULLBRIGHT: u32 = 4u;
const MISC: u32 = 8u;
const FONT: u32 = 16u;
const SCREEN: u32 = 32u;
const SOLID: u32 = 64u;
const NO_FOG: u32 = 128u;
const BASKET_FILL: u32 = 1u << 24u;
const FLAG_CLOTH: u32 = 1u << 25u;

struct Overlay {
    // Invariant, so the equal-depth tint pass meets the surface it covers.
    @builtin(position) @invariant pos: vec4f,
    @location(0) color: vec4f,
    @location(1) uv: vec2f,
    @location(2) @interpolate(flat) layer: u32,
    @location(3) @interpolate(flat) flags: u32,
    @location(4) rel: vec3f,
    @location(5) @interpolate(flat) skin_tint: vec3f,
}

fn overlay_position(p: vec4f, flags: u32) -> vec4f {
    if (flags & SCREEN) != 0u {
        // GUI pixel space, y down; depth only orders the preview against itself.
        return vec4f(p.x / g.screen.x * 2. - 1., 1. - p.y / g.screen.y * 2.,
                     clamp(0.5 - p.z / 4096., 0., 1.), 1.);
    }
    if (flags & HAND) == 0u {
        return g.vp * p;
    }
    return g.projection * p;
}

@vertex fn overlay_vs(@location(0) p: vec3f, @location(1) color: vec4f, @location(2) uv: vec2f,
                      @location(3) layer: u32, @location(4) flags: u32) -> Overlay {
    return Overlay(overlay_position(vec4f(p, 1.), flags), color, uv, layer, flags, p - g.camera_distance.xyz, vec3f(1.));
}

struct BonePose {
    transform: mat4x4f,
    flags: vec4u,
}
@group(0) @binding(15) var<storage, read> poses: array<BonePose>;

@vertex fn entity_vs(@location(0) local: vec3f, @location(1) normal: vec3f, @location(2) uv: vec2f,
                     @location(3) layer: u32, @location(4) bone: u32, @builtin(instance_index) base: u32) -> Overlay {
    let pose = poses[base + bone];
    let world = pose.transform * vec4f(local, 1.);
    var n = normalize((pose.transform * vec4f(normal, 0.)).xyz);
    if (pose.flags.x & SCREEN) != 0u {
        // Undo the preview root's GUI mirroring of Y and depth.
        n = vec3f(n.x, -n.yz);
    }
    let key = normalize(vec3f(0.2, 1., -0.7));
    let fill = normalize(vec3f(-0.2, 1., 0.7));
    let shade = min(1., 0.5 + 0.5 * (max(0., dot(n, key)) + max(0., dot(n, fill))));
    let flags = (pose.flags.x & 0xffffu) | (u32(round(255. * shade)) << 16u);
    let tint = unpack4x8unorm(pose.flags.y);
    let skin_tint = unpack4x8unorm(pose.flags.z).rgb * bitcast<f32>(pose.flags.w);
    return Overlay(overlay_position(world, flags), tint, uv, layer, flags, world.xyz - g.camera_distance.xyz, skin_tint);
}

// `MobRendererCreeper` layer 1: no directional light, half brightness, UVs scrolled by
// `flags.y` and wrapped inside the skin's own area (`flags.z` packs its size).
@vertex fn charged_vs(@location(0) local: vec3f, @location(1) normal: vec3f, @location(2) uv: vec2f,
                      @location(3) layer: u32, @location(4) bone: u32, @builtin(instance_index) base: u32) -> Overlay {
    let pose = poses[base + bone];
    let world = pose.transform * vec4f(local, 1.);
    let size = vec2f(vec2u(pose.flags.z & 0xffffu, pose.flags.z >> 16u)) / vec2f(textureDimensions(skins));
    let flags = (pose.flags.x & 0xffffu) | 0xff0000u;
    return Overlay(overlay_position(world, flags), vec4f(0.), uv / size + bitcast<f32>(pose.flags.y), layer, flags,
                   world.xyz - g.camera_distance.xyz, vec3f(size, 0.));
}

@fragment fn charged_fs(i: Overlay) -> @location(0) vec4f {
    let tex = textureSampleLevel(skins, samp, fract(i.uv) * i.skin_tint.xy, i32(i.layer), 0.);
    if tex.a < 0.1 { discard; }
    let uv = (vec2f(vec2u(i.flags >> 8u, i.flags >> 12u) & vec2u(15u)) + 0.5) / 16.;
    let rgb = tex.rgb * 0.5 * textureSampleLevel(lightmap, linear_samp, uv, 0.).rgb;
    return vec4f(mix(rgb, g.fog.rgb, radial_fog(length(i.rel))), 1.);
}

// `Shaders.COLOR_WORLD` in `MobRenderer`'s hurt and overlay-color passes.
@fragment fn tint_fs(i: Overlay) -> @location(0) vec4f {
    return vec4f(mix(i.color.rgb, g.fog.rgb, radial_fog(length(i.rel))), i.color.a);
}

fn shade_overlay(i: Overlay, blend: bool) -> vec4f {
    if i.layer == 0xffffffffu {
        return i.color;
    }
    if (i.flags & FLAG_CLOTH) != 0u {
        // Select the original 24x16 texel before sampling the rescaled misc layer.
        let cell = clamp(floor(i.uv), vec2f(0.), vec2f(23., 15.));
        if ((i.layer >> 8u) & (1u << u32(cell.x))) == 0u { discard; }
        let st = (cell + 0.5) / vec2f(24., 16.);
        let base = textureSampleLevel(misc, samp, st, i32(i.layer & 255u), 0.);
        let lm = (vec2f(vec2u(i.flags >> 8u, i.flags >> 12u) & vec2u(15u)) + 0.5) / 16.;
        let light = textureSampleLevel(lightmap, linear_samp, lm, 0.).rgb;
        let shade = f32((i.flags >> 16u) & 255u) / 255.;
        let fog = radial_fog(length(i.rel));
        // TileEntityRendererFlag blends two entity.fsh results with
        // ONE_MINUS_SRC_COLOR, SRC_COLOR, after both passes receive light and fog.
        let dst = mix(base.rgb * light * shade, g.fog.rgb, fog);
        let src = mix(i.color.rgb * light * shade, g.fog.rgb, fog);
        return vec4f(src * (vec3f(1.) - src) + dst * src, 1.);
    }
    var tex: vec4f;
    var overlay = vec4f(0.);
    if (i.flags & BASKET_FILL) != 0u {
        tex = textureSampleLevel(atlas, samp, i.uv, i32(i.layer), 0.);
    } else if (i.flags & SKIN) != 0u {
        tex = textureSampleLevel(skins, samp, i.uv, i32(i.layer), 0.) * vec4f(i.skin_tint, 1.);
        overlay = i.color;
    } else if (i.flags & MISC) != 0u {
        tex = textureSampleLevel(misc, samp, fract(i.uv), i32(i.layer), 0.) * i.color;
    } else if (i.flags & FONT) != 0u {
        tex = textureSampleLevel(font, samp, i.uv, i32(i.layer), 0.) * i.color;
    } else {
        tex = textureSampleLevel(atlas, samp, i.uv, i32(i.layer), 0.);
        let mask = textureSampleLevel(cmasks, samp, i.uv, i32(i.layer), 0.).r;
        if (i.flags & SOLID) != 0u {
            tex = vec4f(i.color.rgb, tex.a * i.color.a);
        } else {
            tex = vec4f(tex.rgb * mix(vec3f(1.), i.color.rgb, mask), tex.a * i.color.a);
        }
    }
    if blend {
        if tex.a <= 0.004 { discard; }
    } else if tex.a < 0.1 {
        discard;
    }
    let uv = (vec2f(vec2u(i.flags >> 8u, i.flags >> 12u) & vec2u(15u)) + 0.5) / 16.;
    var rgb = tex.rgb;
    if (i.flags & BASKET_FILL) != 0u {
        let light_uv = (i.color.rg * 15. + 0.5) / 16.;
        rgb *= i.color.b * textureSampleLevel(lightmap, linear_samp, light_uv, 0.).rgb;
    } else if (i.flags & SOLID) == 0u {
        rgb *= f32((i.flags >> 16u) & 255u) / 255.;
        if (i.flags & FULLBRIGHT) == 0u {
            rgb *= textureSampleLevel(lightmap, linear_samp, uv, 0.).rgb;
        }
    }
    // RenderLiving hurt/TNT flash colour, applied over the lit texel.
    rgb = mix(rgb, overlay.rgb, overlay.a);
    if (i.flags & (HAND | SCREEN | NO_FOG)) == 0u {
        rgb = mix(rgb, g.fog.rgb, radial_fog(length(i.rel)));
    }
    if (i.flags & SCREEN) != 0u { return target_color(vec4f(rgb, tex.a)); }
    return vec4f(rgb, tex.a);
}

// Layer 1 keeps directional shading and uses the (15,15) lightmap texel.
// The pose multiplier carries the unquantized alpha instead of an RGB tint.
@fragment fn spider_eyes_fs(i: Overlay) -> @location(0) vec4f {
    var eye = i;
    eye.skin_tint = vec3f(1.);
    let lit = shade_overlay(eye, false);
    let alpha = lit.a * i.skin_tint.r;
    if alpha < 0.1 { discard; }
    return vec4f(lit.rgb, alpha);
}

@fragment fn overlay_fs(i: Overlay) -> @location(0) vec4f {
    return shade_overlay(i, false);
}

@fragment fn overlay_blend_fs(i: Overlay) -> @location(0) vec4f {
    return shade_overlay(i, true);
}

// RenderGlobal.drawBlockBreaking: glBlendFunc(GL_DST_COLOR, GL_SRC_COLOR).
@fragment fn overlay_mul_fs(i: Overlay) -> @location(0) vec4f {
    let tex = textureSampleLevel(misc, samp, fract(i.uv), i32(i.layer), 0.);
    if tex.a < 0.1 { discard; }
    let fog = radial_fog(length(i.rel));
    return vec4f(mix(tex.rgb, vec3f(0.5), fog), 1.);
}
