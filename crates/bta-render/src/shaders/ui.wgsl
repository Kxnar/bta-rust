@group(0) @binding(3) var atlas: texture_2d_array<f32>;
@group(0) @binding(4) var samp: sampler;
@group(0) @binding(7) var bg: texture_2d<f32>;
@group(0) @binding(8) var font: texture_2d_array<f32>;
@group(0) @binding(11) var sprites: texture_2d_array<f32>;
@group(0) @binding(12) var backdrop: texture_2d<f32>;
@group(0) @binding(6) var linear_sampler: sampler;

@group(0) @binding(9) var cmasks:texture_2d_array<f32>;
@group(0) @binding(17) var misc: texture_2d_array<f32>;
struct UiVertex {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
    @location(1) color: vec4f,
    @location(4) @interpolate(flat) region:vec4f,
    @location(2) @interpolate(flat) kind: u32,
    @location(3) @interpolate(flat) layer: u32,
}

@vertex
fn ui_vs(@builtin(vertex_index) vi: u32, @location(0) rect: vec4f, @location(1) uv: vec4f,
         @location(2) color: vec4f, @location(3) kind: u32, @location(4) layer: u32, @location(5) repeat:vec2f) -> UiVertex {
    let corner = array(vec2f(0,0), vec2f(1,0), vec2f(1,1), vec2f(1,1), vec2f(0,1), vec2f(0,0))[vi];
    var p = corner;
    switch kind {
        // Exact BTA ItemModelBlock.renderGui: Rx(30°) * Ry(225°) * S(0.625).
        // A = 0.625 * sqrt(2)/2 = 0.44194174, B = A/2 = 0.22097087, H = 0.625 * cos(30°) = 0.54126588.
        case 7u: {p=vec2f(0.5+0.44194174*(1.-corner.x-corner.y),0.22936706+0.22097087*(corner.x-corner.y));}
        case 8u: {p=vec2f(0.05805826+0.44194174*corner.x,0.22936706+0.22097087*corner.x+0.54126588*corner.y);}
        case 9u: {p=vec2f(0.5+0.44194174*corner.x,0.45033793-0.22097087*corner.x+0.54126588*corner.y);}
        default: {}
    }
    var tex_uv=mix(uv.xy,uv.zw,corner);
    if kind==5u {
        let dims=vec2f(textureDimensions(backdrop));
        let ratio=(rect.z/rect.w)/(dims.x/dims.y);
        tex_uv=0.5+(tex_uv-0.5)*min(vec2f(ratio,1./ratio),vec2f(1.));
    }
    var pixel = (rect.xy + rect.zw * p) / g.screen.xy;
    switch kind {
        case 14u: {
            let off = vec2f(-0.44194174 * (corner.x * rect.z + corner.y * rect.w),
                            0.22097087 * (corner.x * rect.z - corner.y * rect.w));
            pixel = (rect.xy + off) / g.screen.xy;
        }
        case 15u: {
            let off = vec2f(0.44194174 * corner.x * rect.z,
                            0.22097087 * corner.x * rect.z + 0.54126588 * corner.y * rect.w);
            pixel = (rect.xy + off) / g.screen.xy;
        }
        case 16u: {
            let off = vec2f(0.44194174 * corner.x * rect.z,
                            -0.22097087 * corner.x * rect.z + 0.54126588 * corner.y * rect.w);
            pixel = (rect.xy + off) / g.screen.xy;
        }
        default: {}
    }
    let clip = vec4f(pixel * vec2f(2., -2.) + vec2f(-1., 1.), 1., 1.);
    if kind==11u {tex_uv=corner*repeat;}
    return UiVertex(clip, tex_uv, color, uv, kind, layer);
}

@fragment fn ui_fs(i: UiVertex) -> @location(0) vec4f {
    var color = i.color;
    switch i.kind {
        case 1u: { color *= textureSampleLevel(bg, samp, i.uv, 0.); }
        case 2u: { color *= textureSampleLevel(font, samp, i.uv, i32(i.layer), 0.); }
        case 4u: {color *= textureSampleLevel(sprites,samp,i.uv,i32(i.layer),0.);}
        case 5u, 10u: {color *= textureSampleLevel(backdrop,linear_sampler,i.uv,0.);}
        case 11u: {color *= textureSampleLevel(sprites,samp,mix(i.region.xy,i.region.zw,fract(i.uv)),i32(i.layer),0.);}
        case 7u,8u,9u: {
            let tex=textureSampleLevel(atlas,samp,i.uv,i32(i.layer),0.);
            let mask=textureSampleLevel(cmasks,samp,i.uv,i32(i.layer),0.).r;
            // Exact Lighting.enableInventoryLight shading for +Y top, +X left, -Z right.
            let shade=array(1.,0.6657,0.4625)[i.kind-7u];
            color=vec4f(tex.rgb*mix(vec3f(1.),color.rgb,mask)*shade,color.a*tex.a);
        }
        case 14u,15u,16u: {
            let tex=textureSampleLevel(atlas,samp,i.uv,i32(i.layer),0.);
            let mask=textureSampleLevel(cmasks,samp,i.uv,i32(i.layer),0.).r;
            let shade=array(1.,0.6657,0.4625)[i.kind-14u];
            color=vec4f(tex.rgb*mix(vec3f(1.),color.rgb,mask)*shade,color.a*tex.a);
        }
        case 3u: { color *= textureSampleLevel(atlas, samp, i.uv, i32(i.layer), 0.); }
        case 12u: { color *= textureSampleLevel(misc, samp, fract(i.uv), i32(i.layer), 0.); }
        // Vignette: glBlendFunc(GL_ZERO, GL_ONE_MINUS_SRC_COLOR) == black at alpha tex * strength.
        case 13u: { color = vec4f(0., 0., 0., textureSampleLevel(misc, linear_sampler, i.uv, i32(i.layer), 0.).r * color.a); }
        default: {}
    }
    return display_color(color);
}

@fragment fn invert_fs(i:UiVertex)->@location(0) vec4f {
    let tex=textureSampleLevel(sprites,samp,i.uv,i32(i.layer),0.);
    if tex.a<0.5 {discard;}
    return display_color(tex);
}
