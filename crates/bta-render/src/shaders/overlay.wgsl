@group(0) @binding(3) var atlas: texture_2d_array<f32>;
@group(0) @binding(4) var samp: sampler;

struct Overlay {
    @builtin(position) pos: vec4f,
    @location(0) color: vec4f,
    @location(1) uv: vec2f,
    @location(2) @interpolate(flat) layer: u32,
}

@vertex
fn overlay_vs(@location(0) p: vec3f, @location(1) color: vec4f, @location(2) uv: vec2f,
              @location(3) layer: u32, @location(4) held: u32) -> Overlay {
    var clip = g.vp * vec4f(p, 1.);
    if held != 0u {
        clip = vec4f(0.68 + p.x * g.screen.y / g.screen.x, -0.70 + p.y, 0.95 + p.z * 0.01, 1.);
    }
    return Overlay(clip, color, uv, layer);
}

@fragment fn overlay_fs(i: Overlay) -> @location(0) vec4f {
    var color = i.color;
    if i.layer != 0xffffffffu {
        color *= textureSampleLevel(atlas, samp, i.uv, i32(i.layer), 0.);
    }
    if color.a < 0.5 { discard; }
    return display_color(color);
}
