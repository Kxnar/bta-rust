struct Cloud {
    @builtin(position) clip: vec4f,
    @location(0) rel_xz: vec2f,
    @location(1) @interpolate(flat) color: vec3f,
}

fn cloud_color(shade: f32) -> vec3f {
    let day = clamp(cos(g.sky_angle.w * 6.2831853) * 2. + 0.5, 0., 1.);
    let daylight = mix(vec3f(0.1, 0.1, 0.15), vec3f(1.), day);
    var cloud = mix(daylight, g.sunrise.rgb, 0.5 * g.sunrise.a) * shade;
    // World.getCloudColor: precipitation greys the clouds (k = 1 - rain * 0.95).
    let rain = g.effects.z;
    let gray = dot(cloud, vec3f(0.3, 0.59, 0.11)) * 0.6;
    return mix(vec3f(gray), cloud, 1. - rain * 0.95);
}

@vertex fn cloud_vs(@builtin(vertex_index) index: u32, @location(0) face: vec3i) -> Cloud {
    let eye = g.camera_distance.xyz;
    // Cull cloud top faces when below the cloud layer, and bottom faces when above it.
    if (face.z == 1 && eye.y < g.clouds.z - 0.1) || (face.z == 0 && eye.y > g.clouds.z + 4.1) {
        return Cloud(vec4f(0.0, 0.0, 0.0, 0.0), vec2f(0.0), vec3f(0.0));
    }
    let uv = array(vec2f(0,0), vec2f(1,0), vec2f(1,1), vec2f(1,1), vec2f(0,1), vec2f(0,0))[index];
    let side = f32(face.z % 2);
    var corner = vec3f(uv.x, side, uv.y);
    if face.z >= 4 {
        corner = vec3f(side, uv.y, uv.x);
    } else if face.z >= 2 {
        corner = vec3f(uv.x, uv.y, side);
    }
    if face.z == 6 {
        let cell = g.terrain.y;
        let p = vec3f((f32(face.x) + uv.x) * cell - g.clouds.x, g.clouds.z,
                      (f32(face.y) + uv.y) * cell - g.clouds.y);
        return Cloud(g.vp * vec4f(p, 1.), p.xz - eye.xz, cloud_color(1.));
    }
    let origin = vec3f(f32(face.x) * 12. - g.clouds.x, g.clouds.z, f32(face.y) * 12. - g.clouds.y);
    let p = origin + corner * vec3f(12., 4., 12.);
    let shade = array(0.7, 1., 0.8, 0.8, 0.9, 0.9)[face.z];
    return Cloud(g.vp * vec4f(p, 1.), p.xz - eye.xz, cloud_color(shade));
}

@fragment fn cloud_fs(i: Cloud) -> @location(0) vec4f {
    // Clouds fade over the full render distance; weather only thins the terrain fog.
    let fade = clamp((length(i.rel_xz) / g.effects.w - 0.25) / 1.25, 0., 1.);
    return vec4f(i.color, 0.8 * (1. - fade));
}

@fragment fn cloud_depth() -> @location(0) vec4f {
    return vec4f(0.);
}
