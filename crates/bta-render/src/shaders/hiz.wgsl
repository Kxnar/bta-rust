@group(0) @binding(0) var src_depth: texture_depth_2d;
@group(0) @binding(1) var dst_hiz: texture_storage_2d<r32float, write>;
@group(0) @binding(2) var src_hiz: texture_2d<f32>;

/// Quarter-resolution mip 0: reduces 4x4 full-res Depth32Float texels per output texel.
/// Out-of-bounds padded pixels use 1.0 (the identity of `min` in [0, 1]) so coarser
/// power-of-two mips take the exact minimum of in-bounds depth pixels without poisoning.
@compute @workgroup_size(8, 8)
fn hiz_mip0(@builtin(global_invocation_id) id: vec3u) {
    let dst_dim = textureDimensions(dst_hiz);
    if id.x >= dst_dim.x || id.y >= dst_dim.y {
        return;
    }
    let src_dim = textureDimensions(src_depth);
    let base = id.xy * 4u;
    if base.x >= src_dim.x || base.y >= src_dim.y {
        textureStore(dst_hiz, vec2i(id.xy), vec4f(1.0, 0.0, 0.0, 0.0));
        return;
    }
    var d = 1.0;
    for (var dy = 0u; dy < 4u; dy++) {
        let py = base.y + dy;
        if py >= src_dim.y {
            break;
        }
        for (var dx = 0u; dx < 4u; dx++) {
            let px = base.x + dx;
            if px >= src_dim.x {
                break;
            }
            d = min(d, textureLoad(src_depth, vec2i(i32(px), i32(py)), 0));
        }
    }
    textureStore(dst_hiz, vec2i(id.xy), vec4f(d, 0.0, 0.0, 0.0));
}

@compute @workgroup_size(8, 8)
fn hiz_downsample(@builtin(global_invocation_id) id: vec3u) {
    let dst_dim = textureDimensions(dst_hiz);
    if id.x >= dst_dim.x || id.y >= dst_dim.y {
        return;
    }
    let max_src = vec2i(textureDimensions(src_hiz)) - vec2i(1, 1);
    let base = vec2i(id.xy * 2u);
    let p00 = min(base, max_src);
    let p10 = min(base + vec2i(1, 0), max_src);
    let p01 = min(base + vec2i(0, 1), max_src);
    let p11 = min(base + vec2i(1, 1), max_src);
    let d00 = textureLoad(src_hiz, p00, 0).r;
    let d10 = textureLoad(src_hiz, p10, 0).r;
    let d01 = textureLoad(src_hiz, p01, 0).r;
    let d11 = textureLoad(src_hiz, p11, 0).r;
    let d = min(min(d00, d10), min(d01, d11));
    textureStore(dst_hiz, vec2i(id.xy), vec4f(d, 0.0, 0.0, 0.0));
}
