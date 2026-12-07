@group(0) @binding(3) var atlas: texture_2d_array<f32>;
@group(0) @binding(4) var samp: sampler;
@group(0) @binding(5) var lightmap: texture_2d<f32>;
@group(0) @binding(6) var linear_samp: sampler;
@group(0) @binding(9) var cmasks: texture_2d_array<f32>;
@group(0) @binding(13) var skins: texture_2d_array<f32>;

struct Overlay {
    @builtin(position) pos: vec4f,
    @location(0) color: vec4f,
    @location(1) uv: vec2f,
    @location(2) @interpolate(flat) layer: u32,
    @location(3) @interpolate(flat) flags: u32,
    @location(4) rel: vec3f,
}

fn overlay_position(p: vec4f, flags: u32) -> vec4f {
    if (flags & 1u) == 0u {
        return g.vp * p;
    }
    var clip = g.projection * p;
    // Reserve the near end of reversed Z for the hand while preserving its own depth.
    clip.z = 0.99 * clip.w + 0.01 * clip.z;
    return clip;
}

@vertex fn overlay_vs(@location(0) p: vec3f, @location(1) color: vec4f, @location(2) uv: vec2f,
                      @location(3) layer: u32, @location(4) flags: u32) -> Overlay {
    return Overlay(overlay_position(vec4f(p, 1.), flags), color, uv, layer, flags, p - g.camera_distance.xyz);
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
    let n = normalize((pose.transform * vec4f(normal, 0.)).xyz);
    let key = normalize(vec3f(0.2, 1., -0.7));
    let fill = normalize(vec3f(-0.2, 1., 0.7));
    let shade = min(1., 0.5 + 0.5 * (max(0., dot(n, key)) + max(0., dot(n, fill))));
    let flags = pose.flags.x | (u32(round(255. * shade)) << 16u);
    return Overlay(overlay_position(world, flags), vec4f(1.), uv, layer, flags, world.xyz - g.camera_distance.xyz);
}

@fragment fn overlay_fs(i: Overlay) -> @location(0) vec4f {
    if i.layer == 0xffffffffu {
        return display_color(i.color);
    }
    var tex: vec4f;
    if (i.flags & 2u) != 0u {
        tex = textureSampleLevel(skins, samp, i.uv, i32(i.layer), 0.);
    } else {
        tex = textureSampleLevel(atlas, samp, i.uv, i32(i.layer), 0.);
        let mask = textureSampleLevel(cmasks, samp, i.uv, i32(i.layer), 0.).r;
        tex = vec4f(tex.rgb * mix(vec3f(1.), i.color.rgb, mask), tex.a);
    }
    if tex.a < 0.1 { discard; }
    let uv = (vec2f(vec2u(i.flags >> 8u, i.flags >> 12u) & vec2u(15u)) + 0.5) / 16.;
    var rgb = tex.rgb * f32(i.flags >> 16u) / 255.;
    if (i.flags & 4u) == 0u {
        rgb *= textureSampleLevel(lightmap, linear_samp, uv, 0.).rgb;
    }
    if (i.flags & 1u) == 0u {
        rgb = mix(rgb, g.fog.rgb, radial_fog(length(i.rel)));
    }
    return display_color(vec4f(rgb, tex.a));
}
