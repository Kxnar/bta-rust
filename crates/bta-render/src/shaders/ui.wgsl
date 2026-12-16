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
    @location(5) @interpolate(flat) shade: f32,
}

@vertex
fn ui_vs(@builtin(vertex_index) vi: u32, @location(0) rect: vec4f, @location(1) uv: vec4f,
         @location(2) color: vec4f, @location(3) kind: u32, @location(4) layer: u32,
         @location(5) repeat: vec2f, @location(6) model: vec4f) -> UiVertex {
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
    var depth = 1.;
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
        case 17u, 18u: {
            pixel = (rect.xy + rect.zw * corner.x + repeat * corner.y) / g.screen.xy;
            depth = model.y + dot(model.zw, corner);
            tex_uv = mix(uv.xy, uv.zw, select(corner, corner.yx, kind == 18u));
        }
        case 19u: {
            let margin = corner * 3. - 1.;
            let italic = (u32(model.x) & 1u) != 0u;
            let slope = select(0., 1. - 2. * corner.y, italic);
            let offset = (margin + vec2f(slope, 0.)) * repeat.x;
            pixel = (rect.xy + rect.zw * corner + offset) / g.screen.xy;
            tex_uv += margin / 128.;
        }
        default: {}
    }
    let clip = vec4f(pixel * vec2f(2., -2.) + vec2f(-1., 1.), depth, 1.);
    if kind==11u {tex_uv=corner*repeat;}
    return UiVertex(clip, tex_uv, color, uv, kind, layer, model.x);
}

fn glyph_sample(i: UiVertex, uv: vec2f, style: u32) -> vec4f {
    let region = i.region;
    let within = all(uv > region.xy) && all(uv < region.zw);
    var ink = vec4f(0.);
    if within {
        ink = i.color * textureSampleLevel(font, samp, uv, i32(i.layer), 0.);
    }
    if (style & 8u) != 0u {
        for (var t = 1; t <= 2; t++) {
            let sample_uv = uv - vec2f(f32(t) / 256., 0.);
            if ink.a < 0.9999 && all(sample_uv > region.xy) && all(sample_uv < region.zw) {
                ink = i.color * textureSampleLevel(font, samp, sample_uv, i32(i.layer), 0.);
            }
        }
    }
    let center = (region.y + region.w) * 0.5;
    let underline = (style & 2u) != 0u && uv.y > region.w && uv.y < region.w + 1. / 128.;
    let strike = (style & 4u) != 0u && uv.y > center - 1. / 128. && uv.y < center;
    if underline || strike { ink = i.color; }
    return ink;
}

fn styled_glyph(i: UiVertex) -> vec4f {
    let style = u32(i.shade);
    let ink = glyph_sample(i, i.uv, style);
    if ink.a >= 0.1 { return ink; }
    let shade = vec4f(i.color.rgb * 0.25, i.color.a);
    if (style & 32u) != 0u {
        for (var y = -2; y <= 2; y++) {
            for (var x = -2; x <= 2; x++) {
                let point = i.uv + vec2f(f32(x), f32(y)) / 256.;
                if glyph_sample(i, point, style).a > 0.1 { return shade; }
            }
        }
    } else if (style & 128u) != 0u {
        if glyph_sample(i, i.uv - vec2f(1. / 128.), style).a > 0.1 { return shade; }
    }
    return vec4f(0.);
}

@fragment fn ui_fs(i: UiVertex) -> @location(0) vec4f {
    var color = i.color;
    switch i.kind {
        case 1u: { color *= textureSampleLevel(bg, samp, i.uv, 0.); }
        case 2u: { color *= textureSampleLevel(font, samp, i.uv, i32(i.layer), 0.); }
        case 19u: { color = styled_glyph(i); }
        case 20u: { color.a *= max(0., 1. - i.uv.x - i.uv.y); }
        case 4u: {color *= textureSampleLevel(sprites,samp,i.uv,i32(i.layer),0.);}
        case 5u: {
            // MainMenuBackground.drawImage multiplies the renderer's 0.6 tint
            // by the tessellator's 0.75 tint, packed as a byte (191).
            color *= textureSampleLevel(backdrop, linear_sampler, i.uv, 0.)
                * vec4f(vec3f(0.6 * (191. / 255.)), 1.);
        }
        case 10u: {color *= textureSampleLevel(backdrop,linear_sampler,i.uv,0.);}
        case 11u: {color *= textureSampleLevel(sprites,samp,mix(i.region.xy,i.region.zw,fract(i.uv)),i32(i.layer),0.);}
        case 7u,8u,9u: {
            let tex=textureSampleLevel(atlas,samp,i.uv,i32(i.layer),0.);
            let mask=textureSampleLevel(cmasks,samp,i.uv,i32(i.layer),0.).r;
            // Exact Lighting.enableInventoryLight shading for +Y top, +X left, -Z right.
            let shade=array(1.,0.6657,0.4625)[i.kind-7u];
            color=vec4f(tex.rgb*mix(vec3f(1.),color.rgb,mask)*shade*i.shade,color.a*tex.a);
        }
        case 14u,15u,16u: {
            let tex=textureSampleLevel(atlas,samp,i.uv,i32(i.layer),0.);
            let mask=textureSampleLevel(cmasks,samp,i.uv,i32(i.layer),0.).r;
            let shade=array(1.,0.6657,0.4625)[i.kind-14u];
            color=vec4f(tex.rgb*mix(vec3f(1.),color.rgb,mask)*shade*i.shade,color.a*tex.a);
        }
        case 17u,18u: {
            let tex = textureSampleLevel(atlas, samp, i.uv, i32(i.layer), 0.);
            let mask = textureSampleLevel(cmasks, samp, i.uv, i32(i.layer), 0.).r;
            let alpha = tex.a * color.a;
            if alpha < 0.1 { discard; }
            color = vec4f(tex.rgb * mix(vec3f(1.), color.rgb, mask) * i.shade, alpha);
        }
        case 3u: { color *= textureSampleLevel(atlas, samp, i.uv, i32(i.layer), 0.); }
        case 12u: { color *= textureSampleLevel(misc, samp, fract(i.uv), i32(i.layer), 0.); }
        // Vignette: glBlendFunc(GL_ZERO, GL_ONE_MINUS_SRC_COLOR) == black at alpha tex * strength.
        case 13u: { color = vec4f(0., 0., 0., textureSampleLevel(misc, linear_sampler, i.uv, i32(i.layer), 0.).r * color.a); }
        default: {}
    }
    return target_color(color);
}

@fragment fn invert_fs(i:UiVertex)->@location(0) vec4f {
    let tex=textureSampleLevel(sprites,samp,i.uv,i32(i.layer),0.);
    if tex.a<0.5 {discard;}
    return target_color(tex);
}
