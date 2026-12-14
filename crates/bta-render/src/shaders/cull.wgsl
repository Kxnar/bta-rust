struct DrawIndexedIndirectArgs {
    index_count: u32,
    instance_count: u32,
    first_index: u32,
    base_vertex: i32,
    first_instance: u32,
}

struct DrawIndirectArgs {
    vertex_count: u32,
    instance_count: u32,
    first_vertex: u32,
    first_instance: u32,
}

struct CullParams {
    cap: u32,
    depth_w: u32,
    depth_h: u32,
    max_mip: u32,
    bootstrap: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
}

@group(0) @binding(2) var<storage, read_write> indexed_args: array<DrawIndexedIndirectArgs>;
@group(0) @binding(3) var<storage, read_write> direct_args: array<DrawIndirectArgs>;
/// counts[0]=p1_near_opaque, [1]=cutout_near, [2]=custom, [3]=leaves, [4]=water,
/// [5]=custom_water, [6]=p2_opaque, [7]=p1_far_opaque, [8]=cutout_far
@group(0) @binding(4) var<storage, read_write> counts: array<atomic<u32>, 12>;
@group(0) @binding(5) var<uniform> params: CullParams;
/// bit 0: visible last frame; bit 1: drawn in phase 1 this frame.
@group(0) @binding(6) var<storage, read_write> visibility: array<u32>;
@group(0) @binding(7) var hiz_tex: texture_2d<f32>;

fn frustum_and_dist_visible(section: u32, ortho: bool) -> bool {
    let origin4 = sections[section].origin;
    if origin4.w < 0.5 { return false; }
    let origin = origin4.xyz;
    let bmin = sections[section].aabb_min.xyz;
    let bmax = sections[section].aabb_max.xyz;
    let center = (bmin + bmax) * 0.5;
    let half_ext = (bmax - bmin) * 0.5;
    let eye_rel = g.camera_distance.xyz - origin;
    // Distance check uses the canonical 16x16x16 section box for exact view distance parity.
    let delta = max(abs(eye_rel - 8.) - 8., vec3f(0.));
    var visible = ortho || dot(delta, delta) <= g.camera_distance.w * g.camera_distance.w;
    if !visible { return false; }

    let m = transpose(g.vp);
    let planes = array(m[3]+m[0], m[3]-m[0], m[3]+m[1], m[3]-m[1], m[2], m[3]-m[2]);
    for (var j = 0u; j < 6u; j++) {
        let p = planes[j];
        let radius = dot(abs(p.xyz), half_ext);
        visible = visible && (g.terrain.z < 0.5 || dot(p, vec4f(center, 1.)) + radius >= 0.);
    }
    return visible;
}

fn emit_opaque_buckets(section: u32, ortho: bool, base_slot: u32, count_idx: u32) {
    let eye_rel = g.camera_distance.xyz - sections[section].origin.xyz;
    let faces = array(ortho || eye_rel.y <= 16., ortho || eye_rel.y >= 0., ortho || eye_rel.z <= 16.,
                      ortho || eye_rel.z >= 0., ortho || eye_rel.x <= 16., ortho || eye_rel.x >= 0., true);
    var local_count = 0u;
    var mask = 0u;
    for (var bucket = 0u; bucket < 7u; bucket++) {
        if faces[bucket] && sections[section].counts[bucket] > 0u {
            mask |= 1u << bucket;
            local_count += 1u;
        }
    }
    if local_count > 0u {
        var slot = base_slot + atomicAdd(&counts[count_idx], local_count);
        for (var bucket = 0u; bucket < 7u; bucket++) {
            if (mask & (1u << bucket)) != 0u {
                let quads = sections[section].counts[bucket];
                indexed_args[slot] = DrawIndexedIndirectArgs(
                    quads * 6u, 1u, 0u, i32(sections[section].offsets[bucket] * 4u), section,
                );
                slot += 1u;
            }
        }
    }
}

fn emit_cutout_buckets(section: u32, ortho: bool, base_slot: u32, count_idx: u32) {
    let eye_rel = g.camera_distance.xyz - sections[section].origin.xyz;
    let faces = array(ortho || eye_rel.y <= 16., ortho || eye_rel.y >= 0., ortho || eye_rel.z <= 16.,
                      ortho || eye_rel.z >= 0., ortho || eye_rel.x <= 16., ortho || eye_rel.x >= 0., true);
    var local_count = 0u;
    var mask = 0u;
    for (var bucket = 0u; bucket < 7u; bucket++) {
        if faces[bucket] && sections[section].cutout_counts[bucket] > 0u {
            mask |= 1u << bucket;
            local_count += 1u;
        }
    }
    if local_count > 0u {
        var slot = base_slot + atomicAdd(&counts[count_idx], local_count);
        for (var bucket = 0u; bucket < 7u; bucket++) {
            if (mask & (1u << bucket)) != 0u {
                let quads = sections[section].cutout_counts[bucket];
                indexed_args[slot] = DrawIndexedIndirectArgs(
                    quads * 6u, 1u, 0u, i32(sections[section].cutout_offsets[bucket] * 4u), section,
                );
                slot += 1u;
            }
        }
    }
}

fn section_is_near(section: u32) -> bool {
    let delta = max(abs(g.camera_distance.xyz - (sections[section].origin.xyz + 8.)) - 8., vec3f(0.));
    let near_r = g.camera_distance.w * 0.45;
    return dot(delta, delta) <= near_r * near_r;
}

fn emit_secondary_passes(section: u32, ortho: bool, cap: u32) {
    if section_is_near(section) {
        emit_cutout_buckets(section, ortho, cap * 14u, 1u);
    } else {
        emit_cutout_buckets(section, ortho, cap * 21u, 8u);
    }
    let water_q = sections[section].extra_counts.z;
    if water_q > 0u {
        let slot = cap * 28u + atomicAdd(&counts[4], 1u);
        indexed_args[slot] = DrawIndexedIndirectArgs(
            water_q * 6u, 1u, 0u, i32(sections[section].extra_offsets.z * 4u), section,
        );
    }
    let custom_v = sections[section].extra_counts.x;
    if custom_v > 0u {
        let slot = atomicAdd(&counts[2], 1u);
        direct_args[slot] = DrawIndirectArgs(
            custom_v, 1u, sections[section].extra_offsets.x, section,
        );
    }
    let leaves_v = sections[section].extra_counts.y;
    if leaves_v > 0u {
        let slot = cap + atomicAdd(&counts[3], 1u);
        direct_args[slot] = DrawIndirectArgs(
            leaves_v, 1u, sections[section].extra_offsets.y, section,
        );
    }
    let cw_v = sections[section].extra_counts.w;
    if cw_v > 0u {
        let slot = cap * 2u + atomicAdd(&counts[5], 1u);
        direct_args[slot] = DrawIndirectArgs(
            cw_v, 1u, sections[section].extra_offsets.w, section,
        );
    }
}

/// Conservative quarter-res Hi-Z occlusion test in Reversed-Z (near=1, far=0, GreaterEqual).
/// Returns true only when every pixel of the projected tight AABB is strictly behind `hiz_tex`.
fn hiz_occluded(section: u32) -> bool {
    let bmin = sections[section].aabb_min.xyz;
    let bmax = sections[section].aabb_max.xyz;
    let eye = g.camera_distance.xyz;
    if all(eye >= bmin - 1.0) && all(eye <= bmax + 1.0) {
        return false;
    }
    var min_x = 1e9;
    var max_x = -1e9;
    var min_y = 1e9;
    var max_y = -1e9;
    var max_z = -1e9;
    for (var i = 0u; i < 8u; i++) {
        let corner = vec3f(
            select(bmin.x, bmax.x, (i & 1u) != 0u),
            select(bmin.y, bmax.y, (i & 2u) != 0u),
            select(bmin.z, bmax.z, (i & 4u) != 0u),
        );
        let clip = g.vp * vec4f(corner, 1.0);
        if clip.w <= 0.001 {
            return false;
        }
        let ndc = clip.xyz / clip.w;
        min_x = min(min_x, ndc.x);
        max_x = max(max_x, ndc.x);
        min_y = min(min_y, ndc.y);
        max_y = max(max_y, ndc.y);
        max_z = max(max_z, ndc.z);
    }
    if max_z <= 0.0 {
        return true;
    }
    if max_z >= 1.0 {
        return false;
    }
    min_x = clamp(min_x, -1.0, 1.0);
    max_x = clamp(max_x, -1.0, 1.0);
    min_y = clamp(min_y, -1.0, 1.0);
    max_y = clamp(max_y, -1.0, 1.0);
    let dw = f32(params.depth_w);
    let dh = f32(params.depth_h);
    let px0 = u32(clamp(floor((min_x * 0.5 + 0.5) * dw) - 1.0, 0.0, dw - 1.0));
    let px1 = u32(clamp(ceil((max_x * 0.5 + 0.5) * dw) + 1.0, 0.0, dw - 1.0));
    let py0 = u32(clamp(floor((0.5 - max_y * 0.5) * dh) - 1.0, 0.0, dh - 1.0));
    let py1 = u32(clamp(ceil((0.5 - min_y * 0.5) * dh) + 1.0, 0.0, dh - 1.0));

    // Quarter-res mip 0 covers 4x4 depth pixels -> shift starts at 2.
    var level = 0u;
    var shift = 2u;
    loop {
        if level >= params.max_mip {
            break;
        }
        let dx = (px1 >> shift) - (px0 >> shift);
        let dy = (py1 >> shift) - (py0 >> shift);
        if dx <= 1u && dy <= 1u {
            break;
        }
        level += 1u;
        shift += 1u;
    }
    let max_coord = vec2i(textureDimensions(hiz_tex, i32(level))) - vec2i(1, 1);
    let tx0 = min(i32(px0 >> shift), max_coord.x);
    let tx1 = min(i32(px1 >> shift), max_coord.x);
    let ty0 = min(i32(py0 >> shift), max_coord.y);
    let ty1 = min(i32(py1 >> shift), max_coord.y);
    let d00 = textureLoad(hiz_tex, vec2i(tx0, ty0), i32(level)).r;
    let d10 = textureLoad(hiz_tex, vec2i(tx1, ty0), i32(level)).r;
    let d01 = textureLoad(hiz_tex, vec2i(tx0, ty1), i32(level)).r;
    let d11 = textureLoad(hiz_tex, vec2i(tx1, ty1), i32(level)).r;
    let hiz_min = min(min(d00, d10), min(d01, d11));
    return max_z < hiz_min;
}

/// Phase 1 of exact 2-phase Hi-Z occlusion culling: draw previously visible (or near bootstrap)
/// solid opaque sections, binned front-to-back (near 25% before far 75%) for Early-Z.
@compute @workgroup_size(64)
fn cull_phase1(@builtin(global_invocation_id) id: vec3u) {
    let section = id.x;
    if section >= g.flags.x { return; }

    let prev = visibility[section] & 1u;
    let visible = frustum_and_dist_visible(section, false);
    if !visible {
        visibility[section] = 0u;
        return;
    }
    let delta = max(abs(g.camera_distance.xyz - (sections[section].origin.xyz + 8.)) - 8., vec3f(0.));
    let dist2 = dot(delta, delta);
    let in_p1 = (prev != 0u) || (params.bootstrap != 0u && dist2 <= 112.0 * 112.0);
    visibility[section] = prev | select(0u, 2u, in_p1);
    if in_p1 {
        let near_r = g.camera_distance.w * 0.45;
        if dist2 <= near_r * near_r {
            emit_opaque_buckets(section, false, 0u, 0u);
        } else {
            emit_opaque_buckets(section, false, params.cap * 7u, 7u);
        }
    }
}

/// Phase 2 of exact 2-phase Hi-Z occlusion culling: test every frustum-visible section against
/// the current-frame Hi-Z pyramid; draw disoccluded opaque sections + all secondary passes.
@compute @workgroup_size(64)
fn cull_phase2(@builtin(global_invocation_id) id: vec3u) {
    let section = id.x;
    if section >= g.flags.x { return; }

    let vis_state = visibility[section];
    let was_p1 = (vis_state & 2u) != 0u;
    if !frustum_and_dist_visible(section, false) || hiz_occluded(section) {
        visibility[section] = 0u;
        return;
    }
    visibility[section] = 1u;
    let cap = params.cap;
    if !was_p1 {
        emit_opaque_buckets(section, false, cap * 29u, 6u);
    }
    emit_secondary_passes(section, false, cap);
}

/// Single-pass frustum + face culling (used for ortho Photo Mode, disabled frustum culling,
/// or devices without MULTI_DRAW_INDIRECT_COUNT).
@compute @workgroup_size(64)
fn cull(@builtin(global_invocation_id) id: vec3u) {
    let section = id.x;
    if section >= g.flags.x { return; }

    let cap = params.cap;
    let ortho = g.post.z > 0.5;
    let visible = frustum_and_dist_visible(section, ortho);
    let compact = g.flags.y != 0u;

    if compact {
        if !visible { return; }
        if section_is_near(section) {
            emit_opaque_buckets(section, ortho, 0u, 0u);
        } else {
            emit_opaque_buckets(section, ortho, cap * 7u, 7u);
        }
        emit_secondary_passes(section, ortho, cap);
        return;
    }

    let eye_rel = g.camera_distance.xyz - sections[section].origin.xyz;
    let faces = array(ortho || eye_rel.y <= 16., ortho || eye_rel.y >= 0., ortho || eye_rel.z <= 16.,
                      ortho || eye_rel.z >= 0., ortho || eye_rel.x <= 16., ortho || eye_rel.x >= 0., true);
    for (var bucket = 0u; bucket < 7u; bucket++) {
        let quads = sections[section].counts[bucket];
        let draw = visible && faces[bucket] && quads > 0u;
        indexed_args[section * 7u + bucket] = DrawIndexedIndirectArgs(
            select(0u, quads * 6u, draw), 1u, 0u, i32(sections[section].offsets[bucket] * 4u), section,
        );
        let cquads = sections[section].cutout_counts[bucket];
        let cdraw = visible && faces[bucket] && cquads > 0u;
        indexed_args[cap * 14u + section * 7u + bucket] = DrawIndexedIndirectArgs(
            select(0u, cquads * 6u, cdraw), 1u, 0u, i32(sections[section].cutout_offsets[bucket] * 4u), section,
        );
    }
    let water_q = sections[section].extra_counts.z;
    indexed_args[cap * 28u + section] = DrawIndexedIndirectArgs(
        select(0u, water_q * 6u, visible && water_q > 0u), 1u, 0u, i32(sections[section].extra_offsets.z * 4u), section,
    );
    let custom_v = sections[section].extra_counts.x;
    direct_args[section] = DrawIndirectArgs(
        select(0u, custom_v, visible && custom_v > 0u), 1u, sections[section].extra_offsets.x, section,
    );
    let leaves_v = sections[section].extra_counts.y;
    direct_args[cap + section] = DrawIndirectArgs(
        select(0u, leaves_v, visible && leaves_v > 0u), 1u, sections[section].extra_offsets.y, section,
    );
    let cw_v = sections[section].extra_counts.w;
    direct_args[cap * 2u + section] = DrawIndirectArgs(
        select(0u, cw_v, visible && cw_v > 0u), 1u, sections[section].extra_offsets.w, section,
    );
}
