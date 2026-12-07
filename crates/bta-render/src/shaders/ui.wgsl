@group(0) @binding(3) var atlas: texture_2d_array<f32>;
@group(0) @binding(4) var samp: sampler;
@group(0) @binding(7) var bg: texture_2d<f32>;
@group(0) @binding(8) var font: texture_2d<f32>;

struct UiVertex {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
    @location(1) color: vec4f,
    @location(2) @interpolate(flat) kind: u32,
    @location(3) @interpolate(flat) layer: u32,
}

@vertex
fn ui_vs(@builtin(vertex_index) vi: u32, @location(0) rect: vec4f, @location(1) uv: vec4f,
         @location(2) color: vec4f, @location(3) kind: u32, @location(4) layer: u32) -> UiVertex {
    let corner = array(vec2f(0,0), vec2f(1,0), vec2f(1,1), vec2f(1,1), vec2f(0,1), vec2f(0,0))[vi];
    let pixel = (rect.xy + rect.zw * corner) / g.screen.xy;
    let clip = vec4f(pixel * vec2f(2., -2.) + vec2f(-1., 1.), 1., 1.);
    return UiVertex(clip, mix(uv.xy, uv.zw, corner), color, kind, layer);
}

@fragment fn ui_fs(i: UiVertex) -> @location(0) vec4f {
    var color = i.color;
    switch i.kind {
        case 1u: { color *= textureSampleLevel(bg, samp, i.uv, 0.); }
        case 2u: { color *= textureSampleLevel(font, samp, i.uv, 0.); }
        case 3u: { color *= textureSampleLevel(atlas, samp, i.uv, i32(i.layer), 0.); }
        default: {}
    }
    return display_color(color);
}
