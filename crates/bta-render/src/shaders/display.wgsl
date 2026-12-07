// BTA shaders/post/base.fsh processes the composited world before the HUD.
@group(0) @binding(2) var world_color: texture_2d<f32>;

@vertex fn display_vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let p = array(vec2f(-1., -1.), vec2f(3., -1.), vec2f(-1., 3.))[index];
    return vec4f(p, 0., 1.);
}

@fragment fn display_fs(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let color = textureLoad(world_color, vec2i(position.xy), 0);
    let rgb = cb_correction(color.rgb, (g.flags.z >> 2u) & 7u);
    return target_color(vec4f(pow(max(rgb, vec3f(0.)), vec3f(g.post.x)), 1.));
}
