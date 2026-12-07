struct DrawIndirectArgs {
    vertex_count: u32,
    instance_count: u32,
    first_vertex: u32,
    first_instance: u32,
}

@group(0) @binding(2) var<storage, read_write> args: array<DrawIndirectArgs>;
@group(0) @binding(3) var<storage, read_write> count: atomic<u32>;

@compute @workgroup_size(64)
fn cull(@builtin(global_invocation_id) id: vec3u) {
    let section = id.x;
    if section >= g.flags.x { return; }

    let ortho = g.post.z > 0.5;
    let origin = sections[section].origin.xyz;
    let center = origin + 8.;
    let eye = g.camera_distance.xyz - origin;
    let delta = max(abs(eye - 8.) - 8., vec3f(0.));
    var visible = ortho || dot(delta, delta) <= g.camera_distance.w * g.camera_distance.w;

    // WebGPU clips against 0 <= z <= w. Infinite reversed Z makes the
    // far plane degenerate, so use unnormalized planes for the AABB test.
    let m = transpose(g.vp);
    let planes = array(m[3]+m[0], m[3]-m[0], m[3]+m[1], m[3]-m[1], m[2], m[3]-m[2]);
    for (var j = 0u; j < 6u; j++) {
        let p = planes[j];
        let radius = dot(abs(p.xyz), vec3f(8.));
        visible = visible && dot(p, vec4f(center, 1.)) + radius >= 0.;
    }
    let faces = array(ortho || eye.y <= 16., ortho || eye.y >= 0., ortho || eye.z <= 16.,
                      ortho || eye.z >= 0., ortho || eye.x <= 16., ortho || eye.x >= 0., true);

    for (var bucket = 0u; bucket < 7u; bucket++) {
        let quads = sections[section].counts[bucket];
        let draw = visible && faces[bucket] && quads > 0u;
        var slot = section * 7u + bucket;
        if g.flags.y != 0u {
            if !draw { continue; }
            slot = atomicAdd(&count, 1u);
        }
        // Fixed-count MDI overwrites every slot, including newly invisible draws.
        // Both paths use the section ID directly; slot ordering is immaterial.
        args[slot] = DrawIndirectArgs(select(0u, quads * 6u, draw), 1u,
                                     sections[section].offsets[bucket] * 6u, section);
    }
}
