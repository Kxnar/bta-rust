struct SkyVertex {
    @builtin(position) pos: vec4f,
    @location(0) ray: vec3f,
}

@vertex fn sky_vs(@builtin(vertex_index) i: u32) -> SkyVertex {
    let ndc = array(vec2f(-1,-1), vec2f(3,-1), vec2f(-1,3))[i];
    // At depth zero the inverse infinite projection produces a direction (w=0).
    return SkyVertex(vec4f(ndc, 0., 1.), (g.inv_vp * vec4f(ndc, 0., 1.)).xyz);
}

@fragment fn sky_fs(i: SkyVertex) -> @location(0) vec4f {
    if g.screen.w > 0.5 { return display_color(vec4f(g.fog.rgb, 1.)); }
    let ray = normalize(i.ray);
    let angle = g.sky_angle.w * 6.2831853;
    let sun = vec3f(sin(angle), cos(angle), 0.);
    var color = mix(g.fog.rgb, g.sky_angle.rgb, smoothstep(-0.03, 0.7, ray.y));

    let dusk = (1. - smoothstep(0., 0.45, abs(sun.y))) * pow(abs(dot(ray, sun)), 5.)
               * (1. - smoothstep(0., 0.4, abs(ray.y)));
    color = mix(color, vec3f(1., 0.45, 0.20), dusk * 0.86);

    if ray.y > 0.03 {
        let plane = (128. - g.camera_distance.y) / ray.y;
        let cell = floor((g.camera_distance.xz + ray.xz * plane + vec2f(g.screen.z, 0.)) / 12.);
        let noise = fract(sin(dot(cell, vec2f(12.9898, 78.233))) * 43758.5453);
        if plane > 0. && noise > 0.73 {
            let cloud = vec3f(0.85, 0.88, 0.92) * max(0.12, g.sky_angle.b);
            color = mix(color, cloud, 0.55 * smoothstep(0.03, 0.16, ray.y));
        }
    }

    let tangent = vec3f(sun.y, -sun.x, 0.);
    if max(abs(dot(ray, tangent)), abs(ray.z)) < 0.045 {
        color = select(vec3f(0.77, 0.82, 0.93), vec3f(1., 0.96, 0.75), dot(ray, sun) > 0.);
    }
    return display_color(vec4f(color, 1.));
}
