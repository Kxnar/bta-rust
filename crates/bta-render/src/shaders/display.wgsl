// BTA shaders/post/post.fsh processes the world before the interface.
@group(0) @binding(2) var world_color: texture_2d<f32>;
@group(0) @binding(3) var world_depth: texture_depth_2d;
@group(0) @binding(4) var world_sampler: sampler;

const EDGE_LUMA = vec3f(0.299, 0.587, 0.114);

fn color_at(pixel: vec2f, size: vec2i) -> vec3f {
    return display_rgb(textureSampleLevel(world_color, world_sampler, pixel / vec2f(size), 0.0).rgb);
}

fn display_rgb(rgb: vec3f) -> vec3f {
    if (g.flags.z & 1u) != 0u {
        return select(rgb * 12.92, 1.055 * pow(rgb, vec3f(1. / 2.4)) - 0.055,
                      rgb > vec3f(0.0031308));
    }
    return rgb;
}

fn load_color(pixel: vec2i) -> vec3f {
    return display_rgb(textureLoad(world_color, pixel, 0).rgb);
}

fn edge_filter(pixel: vec2f, size: vec2i) -> vec3f {
    let nw = dot(color_at(pixel + vec2f(-0.5, -0.5), size), EDGE_LUMA);
    let ne = dot(color_at(pixel + vec2f( 0.5, -0.5), size), EDGE_LUMA);
    let sw = dot(color_at(pixel + vec2f(-0.5,  0.5), size), EDGE_LUMA);
    let se = dot(color_at(pixel + vec2f( 0.5,  0.5), size), EDGE_LUMA);
    let mid = dot(color_at(pixel, size), EDGE_LUMA);
    let limit = max((nw + ne + sw + se) / 32.0, 1.0 / 128.0);
    let gradient = vec2f(sw + se - nw - ne, nw + sw - ne - se);
    let direction = clamp(gradient / (min(abs(gradient.x), abs(gradient.y)) + limit), vec2f(-8), vec2f(8));
    let inner = (color_at(pixel - direction / 6.0, size) + color_at(pixel + direction / 6.0, size)) * 0.5;
    let outer = inner * 0.5
        + (color_at(pixel - direction * 0.5, size) + color_at(pixel + direction * 0.5, size)) * 0.25;
    let luminance = dot(outer, EDGE_LUMA);
    let bounds = vec2f(min(mid, min(min(nw, ne), min(sw, se))), max(mid, max(max(nw, ne), max(sw, se))));
    return select(outer, inner, luminance < bounds.x || luminance > bounds.y);
}

fn bloom_at(pixel: vec2f, size: vec2i, level: i32) -> vec3f {
    let count = 7 * level;
    let center = vec2f(f32(count - 1) * 0.5);
    let spacing = f32(10 * (3 - level));
    var glow = vec3f(0.0);
    var total = 0.0;
    for (var y = 0; y < count; y++) {
        for (var x = 0; x < count; x++) {
            let offset = vec2f(f32(x), f32(y)) - center;
            let weight = 1.33 - length(offset) / center.x;
            let c = color_at(pixel + offset * spacing, size);
            let linear = (exp2(c) - vec3f(1.0) - c * 0.693147) * 3.258891;
            glow += linear * weight;
            total += weight;
        }
    }
    let amount = f32(level);
    return glow / total * (1.0 - 0.1 * amount) * (0.15 * amount);
}

fn haze_offset(pixel: vec2f, size: vec2i, strength: f32, time: f32) -> vec2f {
    let depth = textureLoad(world_depth, clamp(vec2i(pixel), vec2i(0), size - 1), 0);
    let fade = clamp((pow(1.0 - depth, 500.0) - 0.16) * 2.0, 0.0, 1.0) * strength;
    let uv = pixel / vec2f(size);
    let y = 1.0 - uv.y;
    let waves = vec2f(sin(y * 65.0 - time * 10.0) + sin(y * 250.0 - time * 14.0),
                      -2.0 * sin(uv.x * 50.0 + time * 5.0));
    return waves * (fade * 0.0001) * vec2f(size);
}

@vertex fn display_vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let p = array(vec2f(-1., -1.), vec2f(3., -1.), vec2f(-1., 3.))[index];
    return vec4f(p, 0., 1.);
}

@fragment fn display_fs(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let size = vec2i(textureDimensions(world_color));
    var source = position.xy / g.screen.xy * vec2f(size);
    if g.grade_channels.w > 0.0 {
        source += haze_offset(source, size, g.grade_channels.w, g.screen_filters.z);
    }
    var color: vec3f;
    if g.screen_filters.x > 0.0 {
        color = edge_filter(source, size);
    } else if g.grade_channels.w > 0.0 || any(vec2f(size) > g.screen.xy) {
        color = color_at(source, size);
    } else {
        color = load_color(clamp(vec2i(source), vec2i(0), size - 1));
    }
    if g.screen_filters.y > 0.0 {
        color += bloom_at(source, size, i32(g.screen_filters.y));
    }
    if any(g.color_grade != vec4f(0.0)) || any(g.grade_channels.xyz != vec3f(0.0)) {
        color += vec3f(g.color_grade.x);
        color = vec3f(0.5) + (1.0 + g.color_grade.y) * (color - vec3f(0.5));
        color *= 1.0 + g.color_grade.z;
        let gray = vec3f(dot(color, vec3f(0.2126, 0.7152, 0.0722)));
        color = mix(gray, color, 1.0 + g.color_grade.w);
        color *= vec3f(1.0) + g.grade_channels.xyz;
    }
    return target_color(vec4f(color, 1.));
}

// BTA shaders/post/base.fsh runs after the world and interface are composited.
@fragment fn final_color_fs(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let rgb = cb_correction(load_color(vec2i(position.xy)), (g.flags.z >> 2u) & 7u);
    return target_color(vec4f(pow(max(rgb, vec3f(0.)), vec3f(g.post.x)), 1.));
}
