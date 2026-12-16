@group(0) @binding(2) var<storage, read> quads: array<vec4u>;
@group(0) @binding(3) var atlas: texture_2d_array<f32>;
@group(0) @binding(4) var pixel_sampler: sampler;
@group(0) @binding(5) var lightmap: texture_2d<f32>;
@group(0) @binding(6) var light_sampler: sampler;

@group(0) @binding(9) var cmasks: texture_2d_array<f32>;
@group(0) @binding(10) var emiss_masks: texture_2d_array<f32>;
@group(0) @binding(16) var<storage, read> layer_flags: array<u32>;

const AO_TABLE = array<f32, 16>(
    1.0, 0.75, 0.5, 0.25, 0.0,
    0.8, 0.6, 0.55, 0.4, 0.35, 0.3, 0.2, 0.15, 0.1, 0.05, 0.0,
);

struct Vertex {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
    @location(1) light: vec2f,
    @location(2) @interpolate(flat) color: vec3f,
    @location(6) shade: f32,
    @location(7) directional: f32,
    @location(3) rel: vec3f,
    @location(4) @interpolate(flat) layer: u32,
    // Mask modes, reverse UV, native width/height minus one, packed fluid side.
    @location(5) @interpolate(flat) flags: u32,
}

fn vertex(local: vec3f, section: u32, uv: vec2f, layer: u32, light: u32,
          tint: u32, shade: f32, reverse_uv: u32) -> Vertex {
    let world = sections[section].origin.xyz + local;
    let light_uv = (vec2f(f32(light & 15u), f32((light >> 4u) & 15u)) + 0.5) / 16.;
    let lf = layer_flags[layer];
    let cmode = lf & 3u;
    let rgb = select(
        vec3f(1.0),
        vec3f(vec3u(tint >> 16u, tint >> 8u, tint) & vec3u(255u)) / 255.,
        cmode != 0u,
    );
    let flags = (lf & ~16u) | ((reverse_uv & 1u) << 4u);
    return Vertex(g.vp * vec4f(world, 1.), uv, light_uv, rgb, shade, shade,
                  world - g.camera_distance.xyz, layer, flags);
}

@vertex
fn packed(@builtin(vertex_index) vi: u32, @builtin(instance_index) section: u32) -> Vertex {
    let q = quads[vi >> 2u];
    let dir = (q.x >> 27u) & 7u;
    let raw = vi & 3u;
    let flip_winding = dir == 1u || dir == 2u || dir == 5u;
    let c = select(raw, (4u - raw) & 3u, flip_winding);
    let corner = (c + ((q.x >> 30u) & 1u)) & 3u;
    let corners = array(vec2f(0,0), vec2f(1,0), vec2f(1,1), vec2f(0,1));
    // Wet pumice shares the lava sprite but uses ordinary model UVs.
    let fluid_uv = (q.y & 256u) != 0u;
    let size = vec2f(vec2u((q.y & 255u) + 1u, (q.y >> 9u) & 511u)) / 16.;
    let offset = corners[corner] * size;
    let block_aligned = (q.x >> 31u) != 0u;
    var p: vec3f;
    var ao_idx: u32;
    if block_aligned {
        p = vec3f(vec3u(q.x, q.x >> 5u, q.x >> 10u) & vec3u(31u));
        let hi = (q.x >> (15u + 2u * corner)) & 3u;
        let lo = (q.w >> (2u * corner)) & 3u;
        ao_idx = (hi << 2u) | lo;
    } else {
        p = vec3f(vec3u(q.x, q.x >> 9u, q.x >> 18u) & vec3u(511u)) / 16.;
        ao_idx = (q.w >> (2u * corner)) & 3u;
    }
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
    let layer = q.y >> 18u;
    if dir == 1u && fluid_uv {
        uv = vec2f(p.z, -p.x);
    }
    // BlockModelFluid offsets side geometry after UVs are determined.
    // Packed positions only store sixteenths. Match the sloped path in fluids.rs.
    if dir >= 2u && fluid_uv {
        let end = select(-0.0001, 0.0001, corners[corner].x == 1.);
        let inset = select(0.0001, -0.0001, (dir & 1u) != 0u);
        p += select(vec3f(inset, 0., end), vec3f(end, 0., inset), dir < 4u);
    }
    let directional = array(0.5, 1., 0.782958, 0.782958, 0.580845, 0.580845)[dir];
    let ao = AO_TABLE[ao_idx];
    var result = vertex(p, section, uv, layer, q.z >> (8u * corner),
                        q.w >> 8u, directional * ao, 0u);
    result.directional = directional;
    if dir >= 2u && fluid_uv {
        result.flags |= 0x80000000u;
    }
    return result;
}

@vertex
fn custom(@location(0) pos: vec3f, @location(1) uv: vec2f, @location(2) layer: u32,
          @location(3) light_shade: u32, @location(4) tint: u32,
          @builtin(instance_index) section: u32) -> Vertex {
    let shade = f32((light_shade >> 8u) & 255u) / 255.;
    return vertex(pos, section, uv, layer, light_shade, tint, shade, light_shade >> 16u);
}

fn terrain_lod(uv: vec2f, flags: u32) -> f32 {
    if g.terrain.x > 0. {
        // Derivatives must see the continuous coordinates across greedy-quad tile seams.
        let native = (vec2u(flags >> 5u, flags >> 18u) & vec2u(8191u)) + vec2u(1u);
        let size = vec2f(native) * select(1., 0.5, (flags >> 31u) != 0u);
        let dx = dpdx(uv) * size;
        let dy = dpdy(uv) * size;
        return clamp(0.5 * log2(max(dot(dx, dx), dot(dy, dy))), 0., g.terrain.x);
    }
    return 0.;
}

// BlockModelCrossedSquares supplies fresh left-to-right UVs on the reverse face.
fn terrain_uv(i: Vertex, front: bool) -> vec2f {
    // Java BlockModelFluid maps each side into the upper-left sprite quadrant.
    if (i.flags >> 31u) != 0u {
        return fract(vec2f(-i.uv.x, i.uv.y)) * 0.5;
    }
    return vec2f(select(-i.uv.x, i.uv.x, front || (i.flags & 16u) == 0u), i.uv.y);
}

fn shade_terrain(i: Vertex, fuv: vec2f, lod: f32, tex: vec4f, blend: bool) -> vec4f {
    var tinted = tex.rgb;
    if (i.flags & 3u) == 2u {
        let mask = textureSampleLevel(cmasks, pixel_sampler, fuv, i32(i.layer), lod).r;
        tinted *= mix(vec3f(1.), i.color, mask);
    } else {
        tinted *= i.color;
    }
    // terrain.fsh raises the block light coordinate and removes AO. The
    // normal-based Light from terrain.vsh still multiplies emissive texels.
    let emode = (i.flags >> 2u) & 3u;
    var emiss = select(0., 1., emode == 1u);
    if emode == 2u {
        emiss = textureSampleLevel(emiss_masks, pixel_sampler, fuv, i32(i.layer), lod).r;
    }
    let light_uv = vec2f(max(i.light.x, emiss), i.light.y);
    let light = textureSampleLevel(lightmap, light_sampler, light_uv, 0.0).rgb;
    let lit = light * mix(i.shade, i.directional, emiss);
    let fog = radial_fog(length(i.rel));
    let rgb = mix(tinted * lit, g.fog.rgb, fog);
    return vec4f(rgb, select(1., tex.a, blend));
}

// Pure opaque terrain: NO `discard`, unlocking full hardware Early-Z and Hi-Z on RADV.
@fragment fn solid_opaque(i: Vertex) -> @location(0) vec4f {
    let lod = terrain_lod(i.uv, i.flags);
    let fuv = terrain_uv(i, true);
    let tex = textureSampleLevel(atlas, pixel_sampler, fuv, i32(i.layer), lod);
    return shade_terrain(i, fuv, lod, tex, false);
}

@fragment fn solid_cutout(i: Vertex, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let fuv = terrain_uv(i, front);
    let lod = terrain_lod(i.uv, i.flags);
    let tex = textureSampleLevel(atlas, pixel_sampler, fuv, i32(i.layer), lod);
    if tex.a < 0.5 { discard; }
    return shade_terrain(i, fuv, lod, tex, false);
}

@fragment fn transparent(i: Vertex, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let fuv = terrain_uv(i, front);
    let lod = terrain_lod(i.uv, i.flags);
    let tex = textureSampleLevel(atlas, pixel_sampler, fuv, i32(i.layer), lod);
    if tex.a <= 0.004 { discard; }
    return shade_terrain(i, fuv, lod, tex, true);
}

// BTA transparencyDepthCheck establishes the nearest visible translucent surface.
@fragment fn transparent_depth(i: Vertex, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let lod = terrain_lod(i.uv, i.flags);
    let alpha = textureSampleLevel(atlas, pixel_sampler, terrain_uv(i, front), i32(i.layer), lod).a;
    if alpha <= 0.004 { discard; }
    return vec4f(0.);
}
