@group(0) @binding(2) var<storage, read> quads: array<vec4u>;
@group(0) @binding(3) var atlas: texture_2d_array<f32>;
@group(0) @binding(4) var pixel_sampler: sampler;
@group(0) @binding(5) var lightmap: texture_2d<f32>;
@group(0) @binding(6) var light_sampler: sampler;

@group(0) @binding(9) var cmasks: texture_2d_array<f32>;
@group(0) @binding(10) var emiss_masks: texture_2d_array<f32>;
@group(0) @binding(16) var<storage, read> layer_flags: array<u32>;
struct Vertex {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
    @location(1) light: vec2f,
    @location(2) color: vec3f,
    @location(6) shade: f32,
    @location(3) rel: vec3f,
    @location(4) @interpolate(flat) layer: u32,
    @location(5) @interpolate(flat) cutout: u32,
}

fn vertex(local: vec3f, section: u32, uv: vec2f, layer: u32, light: u32,
          tint: u32, shade: f32, cutout: u32) -> Vertex {
    let world = sections[section].origin.xyz + local;
    let light_uv = (vec2f(f32(light & 15u), f32((light >> 4u) & 15u)) + 0.5) / 16.;
    let rgb = vec3f(vec3u(tint >> 16u, tint >> 8u, tint) & vec3u(255u)) / 255.;
    return Vertex(g.vp * vec4f(world, 1.), uv, light_uv, rgb, shade,
                  world - g.camera_distance.xyz, layer, cutout);
}

@vertex
fn packed(@builtin(vertex_index) vi: u32, @builtin(instance_index) section: u32) -> Vertex {
    let q = quads[vi / 6u];
    let dir = (q.x >> 27u) & 7u;
    let pattern = array(0u, 1u, 2u, 2u, 3u, 0u);
    let index = select(vi % 6u, 5u - vi % 6u, dir == 1u || dir == 2u || dir == 5u);
    let corner = (pattern[index] + ((q.x >> 30u) & 1u)) % 4u;
    let corners = array(vec2f(0,0), vec2f(1,0), vec2f(1,1), vec2f(0,1));
    let size = vec2f(vec2u(q.y, q.y >> 9u) & vec2u(511u)) / 16.;
    let offset = corners[corner] * size;
    var p = vec3f(vec3u(q.x, q.x >> 9u, q.x >> 18u) & vec3u(511u)) / 16.;
    var uv: vec2f;
    if dir < 2u {
        p += vec3f(offset.x, 0, offset.y);
        uv = vec2f(p.x, select(-p.z, p.z, dir == 1u));
    } else if dir < 4u {
        p += vec3f(offset.x, offset.y, 0);
        uv = vec2f(select(p.x, -p.x, dir == 2u), -p.y);
    } else {
        p += vec3f(0, offset.y, offset.x);
        uv = vec2f(select(p.z, -p.z, dir == 5u), -p.y);
    }
    if dir == 1u && (layer_flags[q.y >> 18u] & 16u) != 0u {
        uv = vec2f(p.z, -p.x);
    }
    let directional = array(0.5, 1., 0.782958, 0.782958, 0.580845, 0.580845)[dir];
    let ao = array(1., 0.75, 0.5, 0.25)[(q.w >> (2u * corner)) & 3u];
    return vertex(p, section, uv, q.y >> 18u, q.z >> (8u * corner),
                  q.w >> 8u, directional * ao, q.x >> 31u);
}

@vertex
fn custom(@location(0) pos: vec3f, @location(1) uv: vec2f, @location(2) layer: u32,
          @location(3) light_shade: u32, @location(4) tint: u32,
          @builtin(instance_index) section: u32) -> Vertex {
    let shade = f32((light_shade >> 8u) & 255u) / 255.;
    return vertex(pos, section, uv, layer, light_shade, tint, shade, 1u | ((light_shade >> 16u) << 1u));
}

fn terrain_lod(uv: vec2f) -> f32 {
    var lod = 0.;
    if g.terrain.x > 0. {
        // Derivatives must see the continuous coordinates across greedy-quad tile seams.
        let dx = dpdx(uv * 16.);
        let dy = dpdy(uv * 16.);
        lod = clamp(0.5 * log2(max(dot(dx, dx), dot(dy, dy))), 0., g.terrain.x);
    }
    return lod;
}

// BlockModelCrossedSquares supplies fresh left-to-right UVs on the reverse face.
fn terrain_uv(i: Vertex, front: bool) -> vec2f {
    return fract(vec2f(select(-i.uv.x, i.uv.x, front || (i.cutout & 2u) == 0u), i.uv.y));
}

fn terrain(i: Vertex, blend: bool, front: bool) -> vec4f {
    let fuv = terrain_uv(i, front);
    let lod = terrain_lod(i.uv);
    let tex = textureSampleLevel(atlas, pixel_sampler, fuv, i32(i.layer), lod);
    if blend && tex.a <= 0.004 { discard; }
    if !blend && i.cutout != 0u && tex.a < 0.5 { discard; }
    let light = textureSample(lightmap, light_sampler, i.light).rgb;
    let lf = layer_flags[i.layer];
    let cmode = lf & 3u;
    var tinted = tex.rgb;
    if cmode == 1u {
        tinted *= i.color;
    } else if cmode == 2u {
        let mask = textureSampleLevel(cmasks, pixel_sampler, fuv, i32(i.layer), lod).r;
        tinted *= mix(vec3f(1.), i.color, mask);
    }
    let emode = (lf >> 2u) & 3u;
    var lit = light * i.shade;
    if emode == 1u {
        lit = vec3f(1.);
    } else if emode == 2u {
        let emiss = textureSampleLevel(emiss_masks, pixel_sampler, fuv, i32(i.layer), lod).r;
        lit = mix(lit, vec3f(1.), emiss);
    }
    let fog = radial_fog(length(i.rel));
    let rgb = mix(tinted * lit, g.fog.rgb, fog);
    return vec4f(rgb, select(1., tex.a, blend));
}

@fragment fn solid(i: Vertex, @builtin(front_facing) front: bool) -> @location(0) vec4f { return terrain(i, false, front); }
@fragment fn transparent(i: Vertex, @builtin(front_facing) front: bool) -> @location(0) vec4f { return terrain(i, true, front); }

// BTA transparencyDepthCheck establishes the nearest visible translucent surface.
@fragment fn transparent_depth(i: Vertex, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let lod = terrain_lod(i.uv);
    let alpha = textureSampleLevel(atlas, pixel_sampler, terrain_uv(i, front), i32(i.layer), lod).a;
    if alpha <= 0.004 { discard; }
    return vec4f(0.);
}
