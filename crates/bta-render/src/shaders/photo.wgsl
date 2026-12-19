// BTA 8.0.1 shaders/photo/*/post/post.fsh. Runs on the world image before the HUD.
// Depth is converted from reversed-Z to Java window depth (0 near, 1 far).

struct Photo {
    shader: u32,
    intensity: f32,
    srgb: u32,
    /// `RenderScale.useLinearFiltering`: 1x/2x/4x sample depth with GL_LINEAR.
    linear_depth: u32,
    window: vec2f,
    _pad2: vec2f,
}

@group(0) @binding(0) var<uniform> photo: Photo;
@group(0) @binding(1) var colortex0: texture_2d<f32>;
@group(0) @binding(2) var depthtex0: texture_depth_2d;
@group(0) @binding(3) var photo_sampler: sampler;

fn display_rgb(rgb: vec3f) -> vec3f {
    if photo.srgb != 0u {
        return select(rgb * 12.92, 1.055 * pow(rgb, vec3f(1. / 2.4)) - 0.055,
                      rgb > vec3f(0.0031308));
    }
    return rgb;
}

fn target_color(rgb: vec3f) -> vec4f {
    if photo.srgb != 0u {
        let linear = select(rgb / 12.92, pow((rgb + 0.055) / 1.055, vec3f(2.4)),
                            rgb > vec3f(0.04045));
        return vec4f(linear, 1.0);
    }
    return vec4f(rgb, 1.0);
}

fn color_uv(uv: vec2f) -> vec3f {
    return display_rgb(textureSampleLevel(colortex0, photo_sampler, uv, 0.0).rgb);
}

fn reversed_depth_at(pixel: vec2i, size: vec2i) -> f32 {
    return textureLoad(depthtex0, clamp(pixel, vec2i(0), size - 1), 0);
}

fn java_depth_uv(uv: vec2f) -> f32 {
    let size = vec2i(textureDimensions(depthtex0));
    if photo.linear_depth == 0u {
        let pixel = clamp(vec2i(uv * vec2f(size)), vec2i(0), size - 1);
        return 1.0 - reversed_depth_at(pixel, size);
    }
    // Match `texture(depthtex0, uv)` with GL_LINEAR and GL_CLAMP_TO_EDGE.
    let coord = uv * vec2f(size) - 0.5;
    let base = vec2i(floor(coord));
    let f = fract(coord);
    let d00 = 1.0 - reversed_depth_at(base, size);
    let d10 = 1.0 - reversed_depth_at(base + vec2i(1, 0), size);
    let d01 = 1.0 - reversed_depth_at(base + vec2i(0, 1), size);
    let d11 = 1.0 - reversed_depth_at(base + vec2i(1, 1), size);
    return mix(mix(d00, d10, f.x), mix(d01, d11, f.x), f.y);
}

fn java_depth_at(tex_coords: vec2f, offset: vec2f) -> f32 {
    return java_depth_uv(tex_coords + offset);
}

fn get_blur(tex_coords: vec2f, q: i32) -> vec3f {
    var blur = vec3f(0.0);
    let qh = f32(q) / 2.0 - 0.5;
    var all_strengths = 0.0;
    let pixel = 1.0 / photo.window;
    for (var i = 0; i < q; i++) {
        for (var j = 0; j < q; j++) {
            let strength = 1.0 - sin(length(vec2f(f32(i) - qh, f32(j) - qh)) / qh);
            blur += color_uv(tex_coords + vec2f(f32(i) - qh, f32(j) - qh) * pixel) * strength;
            all_strengths += strength;
        }
    }
    return blur / all_strengths;
}

fn tiltshift_blur(tex_coords: vec2f, r: f32) -> vec3f {
    // Java `getBlur(0)` divides by `pow(0, 1.975)` and yields NaN. Odd windows
    // put a pixel on the exact center, where `blurFactor * 15` is 0.
    if r <= 0.0 {
        return color_uv(tex_coords);
    }
    let rr = r * r;
    let w0 = 0.3780 / pow(r, 1.975);
    var col = vec3f(0.0);
    let dx = 1.0 / photo.window.x;
    let dy = 1.0 / photo.window.y;
    var x = -r;
    var px = tex_coords.x + x * dx;
    loop {
        if x > r {
            break;
        }
        let xx = x * x;
        var y = -r;
        var py = tex_coords.y + y * dy;
        loop {
            if y > r {
                break;
            }
            let yy = y * y;
            if xx + yy <= rr {
                let w = w0 * exp((-xx - yy) / (2.0 * rr));
                col += color_uv(vec2f(px, py)) * w;
            }
            y += 1.0;
            py += dy;
        }
        x += 1.0;
        px += dx;
    }
    return col;
}

fn outline_factor(tex_coords: vec2f) -> f32 {
    let size = 4.0 * photo.intensity;
    var outline = 0.0;
    outline += clamp(java_depth_uv(tex_coords) - java_depth_at(tex_coords, vec2f(size / photo.window.x, 0.0)), 0.0, 1.0);
    outline += clamp(java_depth_uv(tex_coords) - java_depth_at(tex_coords, vec2f(-size / photo.window.x, 0.0)), 0.0, 1.0);
    outline += clamp(java_depth_uv(tex_coords) - java_depth_at(tex_coords, vec2f(0.0, size / photo.window.y)), 0.0, 1.0);
    outline += clamp(java_depth_uv(tex_coords) - java_depth_at(tex_coords, vec2f(0.0, -size / photo.window.y)), 0.0, 1.0);
    return 1.0 - clamp(outline * 512.0, 0.0, 1.0);
}

fn to_sepia(color_in: vec3f) -> vec3f {
    var color = color_in;
    color.r = color.r * 0.393 + color.g * 0.769 + color.b * 0.189;
    color.g = color.r * 0.349 + color.g * 0.686 + color.b * 0.168;
    color.b = color.r * 0.272 + color.g * 0.534 + color.b * 0.131;
    return color;
}

@vertex fn photo_vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let p = array(vec2f(-1., -1.), vec2f(3., -1.), vec2f(-1., 3.))[index];
    return vec4f(p, 0., 1.);
}

@fragment fn photo_fs(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let tex_coords = position.xy / photo.window;
    var color = color_uv(tex_coords);
    let intensity = photo.intensity;
    switch photo.shader {
        case 1u: { // BLUR
            let blur_factor = clamp(distance(tex_coords, vec2f(0.5)), 0.0, 1.0);
            let q = i32(16.0 * intensity);
            if q > 1 {
                color = mix(color, get_blur(tex_coords, q), blur_factor);
            }
        }
        case 2u: { // SILHOUETTE
            var depth = java_depth_uv(tex_coords);
            depth = (depth - 0.45) * 10.0;
            color = mix(color, vec3f(depth), intensity);
        }
        case 3u: { // VIGNETTE
            var vignette = length(tex_coords - vec2f(0.5)) * intensity;
            vignette = clamp((vignette - 0.3) * 3.0, 0.0, 1.0);
            color = mix(color, vec3f(0.0), vignette);
        }
        case 4u: { // TILTSHIFT
            let blur_factor = clamp(distance(tex_coords, vec2f(0.5)) * 4.0 * intensity, 0.0, 1.0);
            if intensity != 0.0 {
                color = mix(color, tiltshift_blur(tex_coords, blur_factor * 15.0), blur_factor);
            }
        }
        case 5u: { // OUTLINE
            color *= outline_factor(tex_coords);
        }
        case 6u: { // OUTLINE2
            color = vec3f(outline_factor(tex_coords));
        }
        case 7u: { // EERIE
            let grayscale = (color.r + color.g + color.b) / 3.0;
            color = mix(color, vec3f(grayscale), 0.5 * intensity);
            var vignette = length(tex_coords - vec2f(0.5));
            vignette = clamp((vignette - 0.4) * 3.0, 0.0, 1.0);
            color = mix(color, vec3f(0.0), vignette);
        }
        case 8u: { // SEPIA
            color = mix(color, to_sepia(color), intensity);
        }
        case 9u: { // INVERTED
            color = mix(color, vec3f(1.0) - color, intensity);
        }
        case 10u: { // DISTANTBLUR
            var depth = java_depth_uv(tex_coords);
            depth = (depth - (0.45 + 0.1 * (1.0 - intensity))) * 20.0;
            color = mix(color, get_blur(tex_coords, 12), clamp(depth, 0.0, 1.0));
        }
        default: {}
    }
    return target_color(color);
}
