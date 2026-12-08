@group(0) @binding(14) var celestial: texture_2d_array<f32>;
@group(0) @binding(4) var sky_sampler: sampler;

struct SkyVertex {
    @builtin(position) pos: vec4f,
    @location(0) ray: vec3f,
}

@vertex fn sky_vs(@builtin(vertex_index) i: u32) -> SkyVertex {
    let ndc = array(vec2f(-1,-1), vec2f(3,-1), vec2f(-1,3))[i];
    return SkyVertex(vec4f(ndc, 0., 1.), (g.inv_vp * vec4f(ndc, 0., 1.)).xyz);
}

@fragment fn sky_fs(i: SkyVertex) -> @location(0) vec4f {
    // Photo Mode orthographic projection fills sky with uniform fog color.
    if g.screen.w > 0.5 || g.post.z > 0.5 { return vec4f(g.fog.rgb, 1.); }
    // Intersect the view ray with RenderGlobal's camera-relative Y=16 sky plane.
    let distance = 16. / max(normalize(i.ray).y, 0.00001);
    let fog = clamp(distance / (0.8 * g.fog.w), 0., 1.);
    return vec4f(mix(g.sky_angle.rgb, g.fog.rgb, fog), 1.);
}

struct Celestial {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) kind: u32,
    @location(2) color: vec3f,
}

fn orbit(p: vec3f) -> vec4f {
    let a = g.sky_angle.w * 6.2831853;
    let rotated = vec3f(cos(a)*p.x - sin(a)*p.y, sin(a)*p.x + cos(a)*p.y, p.z);
    var clip = g.vp * vec4f(g.camera_distance.xyz + rotated, 1.);
    clip.z = 0.;
    return clip;
}

@vertex fn celestial_vs(@builtin(vertex_index) i: u32, @builtin(instance_index) kind: u32) -> Celestial {
    let moon = kind == 1u;
    // Reverse triangle winding for the moon so both sun (+100) and moon (-100) face inward.
    let vi = select(i, 5u - i, moon);
    let uv = array(vec2f(0,0), vec2f(1,0), vec2f(1,1), vec2f(1,1), vec2f(0,1), vec2f(0,0))[vi];
    let offset = (uv - 0.5) * select(60., 40., moon);
    let clip = orbit(vec3f(offset.x, select(100., -100., moon), offset.y));
    return Celestial(clip, vec2f(select(uv.x, 1.-uv.x, moon), uv.y), kind, vec3f(1.));
}

@vertex fn star_vs(@location(0) p: vec3f, @location(1) color: vec3f) -> Celestial {
    return Celestial(orbit(p), vec2f(0.), 2u, color);
}

@fragment fn celestial_fs(i: Celestial) -> @location(0) vec4f {
    if i.kind == 2u {
        return vec4f(i.color * g.clouds.w, g.clouds.w);
    }
    let tex = textureSampleLevel(celestial, sky_sampler, i.uv, i32(i.kind), 0.);
    // RenderGlobal.renderSky: 1 - rain strength fades the sun and moon.
    return vec4f(tex.rgb, tex.a * g.effects.x);
}

struct Horizon {
    @builtin(position) pos: vec4f,
    @location(0) color: vec4f,
}

@vertex fn sunrise_vs(@builtin(vertex_index) i: u32) -> Horizon {
    let corner = i % 3u;
    let angle = f32(i / 3u + select(0u, 1u, corner == 2u)) * 6.2831853 / 16.;
    let side = select(-1., 1., g.sky_angle.w > 0.5);
    var p = vec3f(100. * side, 0., 0.);
    var alpha = g.sunrise.a;
    if corner != 0u {
        p = vec3f(side * 120. * cos(angle), 40. * cos(angle) * alpha, 120. * sin(angle));
        alpha = 0.;
    }
    var clip = g.vp * vec4f(g.camera_distance.xyz + p, 1.);
    clip.z = 0.;
    return Horizon(clip, vec4f(g.sunrise.rgb, alpha));
}

@fragment fn sunrise_fs(i: Horizon) -> @location(0) vec4f {
    return i.color;
}

@group(0) @binding(18) var aurora_texture: texture_2d<f32>;
@group(0) @binding(6) var aurora_sampler: sampler;
struct AuroraVertex {
    @builtin(position) position:vec4f,
    @location(0) color:vec4f,
    @location(1) uv:vec2f,
}
@vertex fn aurora_vs(@location(0) p:vec3f,@location(1) old:vec3f,@location(2) color:vec4f,@location(3) prev:vec4f,@location(4) uv:vec2f)->AuroraVertex {
    let t = g.aurora.y;
    var clip=g.vp*vec4f(mix(old,p,t)+vec3f(g.camera_distance.x,0.,g.camera_distance.z),1.);
    clip.z=0.;
    return AuroraVertex(clip,mix(prev,color,t)*vec4f(1.,1.,1.,g.aurora.x),uv);
}
@fragment fn aurora_fs(v:AuroraVertex)->@location(0) vec4f {
    return textureSample(aurora_texture,aurora_sampler,v.uv)*v.color;
}
