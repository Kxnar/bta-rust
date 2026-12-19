use crate::{atlas_gpu::AtlasGpu, mesh::CustomVertex, overlay::OverlayVertex, ui::Sprite};
use wgpu::*;
pub(crate) struct Pipelines {
    pub(crate) layout: BindGroupLayout,
    pub(crate) sky: RenderPipeline,
    pub(crate) display: RenderPipeline,
    pub(crate) photo: RenderPipeline,
    pub(crate) final_color: RenderPipeline,
    pub(crate) sunrise: RenderPipeline,
    pub(crate) celestial: RenderPipeline,
    pub(crate) stars: RenderPipeline,
    pub(crate) aurora: RenderPipeline,
    pub(crate) cloud: RenderPipeline,
    pub(crate) cloud_depth: RenderPipeline,
    pub(crate) solid: RenderPipeline,
    pub(crate) solid_cutout: RenderPipeline,
    pub(crate) water: RenderPipeline,
    pub(crate) water_depth: RenderPipeline,
    pub(crate) custom_water_depth: RenderPipeline,
    pub(crate) custom: RenderPipeline,
    pub(crate) leaves: RenderPipeline,
    pub(crate) custom_water: RenderPipeline,
    pub(crate) ui: RenderPipeline,
    pub(crate) ui_model: RenderPipeline,
    pub(crate) invert: RenderPipeline,
    pub(crate) lines: RenderPipeline,
    pub(crate) boxes: RenderPipeline,
    pub(crate) entity: RenderPipeline,
    pub(crate) entity_culled: RenderPipeline,
    /// Alpha-blended overlay quads (rain, shadows, particles, TNT flash).
    pub(crate) overlay_blend: RenderPipeline,
    /// Additive overlay quads (lightning, firefly glow).
    pub(crate) overlay_add: RenderPipeline,
    pub(crate) rubyglass: RenderPipeline,
    pub(crate) particles: RenderPipeline,
    /// Multiplicative block-breaking cracks.
    pub(crate) overlay_mul: RenderPipeline,
    /// Slimes: blended, with depth writes as in `MobRenderer.render`.
    pub(crate) entity_blend: RenderPipeline,
    pub(crate) entity_charged: RenderPipeline,
    pub(crate) spider_eyes: RenderPipeline,
    pub(crate) entity_tint: RenderPipeline,
}
#[derive(Clone, Copy)]
struct PipelineSpec<'a> {
    blend: Option<BlendState>,
    cull: Option<Face>,
    depth: CompareFunction,
    depth_write: bool,
    has_depth: bool,
    writes: ColorWrites,
    layout: Option<&'a PipelineLayout>,
}
impl Pipelines {
    pub(crate) fn new(d: &Device, format: TextureFormat) -> Self {
        use BindingType::*;
        let buf = |ty| Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let tex = |view_dimension| Texture {
            sample_type: TextureSampleType::Float { filterable: true },
            view_dimension,
            multisampled: false,
        };
        let storage = buf(BufferBindingType::Storage { read_only: true });
        let entries = [
            buf(BufferBindingType::Uniform),
            storage,
            storage,
            tex(TextureViewDimension::D2Array),
            Sampler(SamplerBindingType::Filtering),
            tex(TextureViewDimension::D2),
            Sampler(SamplerBindingType::Filtering),
            tex(TextureViewDimension::D2),
            tex(TextureViewDimension::D2Array),
            tex(TextureViewDimension::D2Array),
            tex(TextureViewDimension::D2Array),
            tex(TextureViewDimension::D2Array), // GUI sprites
            tex(TextureViewDimension::D2),      // title
            tex(TextureViewDimension::D2Array), // entity skins
            tex(TextureViewDimension::D2Array), // sun, moon
            storage,                            // entity bone transforms
            storage,                            // per-layer cmask/emiss fast-path flags
            tex(TextureViewDimension::D2Array), // misc effects (rain, cracks, particles)
            tex(TextureViewDimension::D2),      // aurora
        ]
        .into_iter()
        .enumerate()
        .map(|(i, ty)| BindGroupLayoutEntry {
            binding: i as u32,
            visibility: match i {
                0 | 12 | 13 => ShaderStages::VERTEX_FRAGMENT,
                1 | 2 | 15 | 16 => ShaderStages::VERTEX,
                _ => ShaderStages::FRAGMENT,
            },
            ty,
            count: None,
        })
        .collect::<Vec<_>>();
        let layout = d.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("scene resources"),
            entries: &entries,
        });
        let pl = d.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("scene layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let scene = PipelineSpec {
            layout: Some(&pl),
            blend: None,
            cull: None,
            depth: CompareFunction::GreaterEqual,
            depth_write: false,
            has_depth: true,
            writes: ColorWrites::ALL,
        };
        let opaque = PipelineSpec {
            depth_write: true,
            ..scene
        };
        let depth_only = PipelineSpec {
            writes: ColorWrites::empty(),
            ..opaque
        };
        let alpha = PipelineSpec {
            blend: Some(BlendState::ALPHA_BLENDING),
            ..scene
        };
        let screen = PipelineSpec {
            depth: CompareFunction::Always,
            ..scene
        };
        let blend = |src_factor, dst_factor| {
            Some(BlendState {
                color: BlendComponent {
                    src_factor,
                    dst_factor,
                    operation: BlendOperation::Add,
                },
                alpha: BlendComponent::OVER,
            })
        };
        let additive = PipelineSpec {
            blend: blend(BlendFactor::SrcAlpha, BlendFactor::One),
            ..scene
        };
        let make = |module: &ShaderModule,
                    vs: &str,
                    fs: &str,
                    spec: PipelineSpec,
                    topology: PrimitiveTopology,
                    buf: Option<VertexBufferLayout<'_>>| {
            let buffers = buf.map(Some).into_iter().collect::<Vec<_>>();
            d.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(vs),
                layout: spec.layout,
                vertex: VertexState {
                    module,
                    entry_point: Some(vs),
                    buffers: &buffers,
                    compilation_options: Default::default(),
                },
                fragment: Some(FragmentState {
                    module,
                    entry_point: Some(fs),
                    targets: &[Some(ColorTargetState {
                        format,
                        blend: spec.blend,
                        write_mask: spec.writes,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: PrimitiveState {
                    topology,
                    cull_mode: spec.cull,
                    ..Default::default()
                },
                depth_stencil: spec.has_depth.then_some(DepthStencilState {
                    format: TextureFormat::Depth32Float,
                    depth_write_enabled: Some(spec.depth_write),
                    depth_compare: Some(spec.depth),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let terrain = crate::shader!(d, "terrain");
        let sky_module = crate::shader!(d, "sky");
        let clouds = crate::shader!(d, "clouds");
        let ui_module = crate::shader!(d, "ui");
        let overlay = crate::shader!(d, "overlay");
        let display = crate::shader!(d, "display");
        let photo = d.create_shader_module(ShaderModuleDescriptor {
            label: Some("photo"),
            source: ShaderSource::Wgsl(include_str!("shaders/photo.wgsl").into()),
        });
        let tri = PrimitiveTopology::TriangleList;
        let vertices = |stride, mode, attributes| {
            Some(VertexBufferLayout {
                array_stride: stride,
                step_mode: mode,
                attributes,
            })
        };
        const CUSTOM_ATTR: [VertexAttribute; 5] =
            vertex_attr_array![0=>Float32x3,1=>Float32x2,2=>Uint32,3=>Uint32,4=>Uint32];
        let custom_layout = vertices(
            size_of::<CustomVertex>() as u64,
            VertexStepMode::Vertex,
            &CUSTOM_ATTR,
        );
        const OVERLAY_ATTR: [VertexAttribute; 5] =
            vertex_attr_array![0=>Float32x3,1=>Unorm8x4,2=>Float32x2,3=>Uint32,4=>Uint32];
        let overlay_layout = vertices(
            size_of::<OverlayVertex>() as u64,
            VertexStepMode::Vertex,
            &OVERLAY_ATTR,
        );
        const MODEL_ATTR: [VertexAttribute; 5] =
            vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x2,3=>Uint32,4=>Uint32];
        let model_layout = vertices(
            size_of::<crate::entities_gpu::ModelVertex>() as u64,
            VertexStepMode::Vertex,
            &MODEL_ATTR,
        );
        const UI_ATTR: [VertexAttribute; 7] = vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Unorm8x4,3=>Uint32,4=>Uint32,5=>Float32x2,6=>Float32x4];
        let ui_layout = vertices(
            size_of::<Sprite>() as u64,
            VertexStepMode::Instance,
            &UI_ATTR,
        );
        Self {
            layout,
            display: make(
                &display,
                "display_vs",
                "display_fs",
                PipelineSpec {
                    layout: None,
                    ..screen
                },
                tri,
                None,
            ),
            photo: make(
                &photo,
                "photo_vs",
                "photo_fs",
                PipelineSpec {
                    layout: None,
                    ..screen
                },
                tri,
                None,
            ),
            final_color: make(
                &display,
                "display_vs",
                "final_color_fs",
                PipelineSpec {
                    layout: None,
                    has_depth: false,
                    ..screen
                },
                tri,
                None,
            ),
            sky: make(&sky_module, "sky_vs", "sky_fs", scene, tri, None),
            sunrise: make(&sky_module, "sunrise_vs", "sunrise_fs", alpha, tri, None),
            celestial: make(
                &sky_module,
                "celestial_vs",
                "celestial_fs",
                PipelineSpec {
                    cull: Some(Face::Back),
                    ..additive
                },
                tri,
                None,
            ),
            aurora: make(
                &sky_module,
                "aurora_vs",
                "aurora_fs",
                alpha,
                tri,
                vertices(
                    64,
                    VertexStepMode::Vertex,
                    &wgpu::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x4,3=>Float32x4,4=>Float32x2],
                ),
            ),
            stars: make(
                &sky_module,
                "star_vs",
                "celestial_fs",
                additive,
                tri,
                vertices(
                    24,
                    VertexStepMode::Vertex,
                    &wgpu::vertex_attr_array![0=>Float32x3,1=>Float32x3],
                ),
            ),
            cloud_depth: make(
                &clouds,
                "cloud_vs",
                "cloud_depth",
                depth_only,
                tri,
                vertices(
                    12,
                    VertexStepMode::Instance,
                    &wgpu::vertex_attr_array![0=>Sint32x3],
                ),
            ),
            cloud: make(
                &clouds,
                "cloud_vs",
                "cloud_fs",
                alpha,
                tri,
                vertices(
                    12,
                    VertexStepMode::Instance,
                    &wgpu::vertex_attr_array![0=>Sint32x3],
                ),
            ),
            solid: make(
                &terrain,
                "packed",
                "solid_opaque",
                PipelineSpec {
                    cull: Some(Face::Back),
                    ..opaque
                },
                tri,
                None,
            ),
            solid_cutout: make(
                &terrain,
                "packed",
                "solid_cutout",
                PipelineSpec {
                    cull: Some(Face::Back),
                    ..opaque
                },
                tri,
                None,
            ),
            water_depth: make(
                &terrain,
                "packed",
                "transparent_depth",
                depth_only,
                tri,
                None,
            ),
            custom_water_depth: make(
                &terrain,
                "custom",
                "transparent_depth",
                depth_only,
                tri,
                custom_layout.clone(),
            ),
            water: make(&terrain, "packed", "transparent", alpha, tri, None),
            custom: make(
                &terrain,
                "custom",
                "solid_cutout",
                opaque,
                tri,
                custom_layout.clone(),
            ),
            leaves: make(
                &terrain,
                "custom",
                "solid_cutout",
                PipelineSpec {
                    cull: Some(Face::Back),
                    ..opaque
                },
                tri,
                custom_layout.clone(),
            ),
            custom_water: make(&terrain, "custom", "transparent", alpha, tri, custom_layout),
            ui: make(
                &ui_module,
                "ui_vs",
                "ui_fs",
                PipelineSpec {
                    depth: CompareFunction::Always,
                    ..alpha
                },
                tri,
                ui_layout.clone(),
            ),
            ui_model: make(
                &ui_module,
                "ui_vs",
                "ui_fs",
                PipelineSpec {
                    depth_write: true,
                    ..alpha
                },
                tri,
                ui_layout.clone(),
            ),
            invert: make(
                &ui_module,
                "ui_vs",
                "invert_fs",
                PipelineSpec {
                    blend: blend(BlendFactor::OneMinusDst, BlendFactor::OneMinusSrc),
                    ..screen
                },
                tri,
                ui_layout,
            ),
            lines: make(
                &overlay,
                "overlay_vs",
                "overlay_fs",
                alpha,
                PrimitiveTopology::LineList,
                overlay_layout.clone(),
            ),
            entity: make(
                &overlay,
                "entity_vs",
                "overlay_fs",
                opaque,
                tri,
                model_layout.clone(),
            ),
            entity_culled: make(
                &overlay,
                "entity_vs",
                "overlay_fs",
                PipelineSpec {
                    cull: Some(Face::Back),
                    ..opaque
                },
                tri,
                model_layout.clone(),
            ),
            entity_charged: make(
                &overlay,
                "charged_vs",
                "charged_fs",
                PipelineSpec {
                    blend: blend(BlendFactor::One, BlendFactor::One),
                    ..opaque
                },
                tri,
                model_layout.clone(),
            ),
            spider_eyes: make(
                &overlay,
                "entity_vs",
                "spider_eyes_fs",
                PipelineSpec {
                    depth_write: true,
                    ..alpha
                },
                tri,
                model_layout.clone(),
            ),
            entity_tint: make(
                &overlay,
                "entity_vs",
                "tint_fs",
                PipelineSpec {
                    depth: CompareFunction::Equal,
                    ..alpha
                },
                tri,
                model_layout.clone(),
            ),
            entity_blend: make(
                &overlay,
                "entity_vs",
                "overlay_blend_fs",
                PipelineSpec {
                    depth_write: true,
                    ..alpha
                },
                tri,
                model_layout,
            ),
            overlay_blend: make(
                &overlay,
                "overlay_vs",
                "overlay_blend_fs",
                alpha,
                tri,
                overlay_layout.clone(),
            ),
            // ParticleRubyglassLightning renders before the transparent pass,
            // with depth writes and back-face culling still enabled.
            particles: make(
                &overlay,
                "overlay_vs",
                "overlay_blend_fs",
                PipelineSpec {
                    depth: CompareFunction::Greater,
                    depth_write: true,
                    ..alpha
                },
                tri,
                overlay_layout.clone(),
            ),
            rubyglass: make(
                &overlay,
                "overlay_vs",
                "overlay_blend_fs",
                PipelineSpec {
                    cull: Some(Face::Back),
                    depth_write: true,
                    ..additive
                },
                tri,
                overlay_layout.clone(),
            ),
            overlay_add: make(
                &overlay,
                "overlay_vs",
                "overlay_blend_fs",
                additive,
                tri,
                overlay_layout.clone(),
            ),
            overlay_mul: make(
                &overlay,
                "overlay_vs",
                "overlay_mul_fs",
                PipelineSpec {
                    blend: blend(BlendFactor::Dst, BlendFactor::Src),
                    ..scene
                },
                tri,
                overlay_layout.clone(),
            ),
            boxes: make(
                &overlay,
                "overlay_vs",
                "overlay_fs",
                opaque,
                tri,
                overlay_layout,
            ),
        }
    }
    pub(crate) fn bind(
        &self,
        d: &Device,
        globals: &wgpu::Buffer,
        records: &wgpu::Buffer,
        quads: &wgpu::Buffer,
        a: &AtlasGpu,
        poses: &wgpu::Buffer,
    ) -> BindGroup {
        use BindingResource::{Sampler as S, TextureView as T};
        let resources = [
            globals.as_entire_binding(),
            records.as_entire_binding(),
            quads.as_entire_binding(),
            T(&a.atlas),
            S(&a.nearest),
            T(&a.light),
            S(&a.linear),
            T(&a.background),
            T(&a.font),
            T(&a.cmask),
            T(&a.emiss),
            T(&a.sprites),
            T(&a.backdrop),
            T(&a.skins),
            T(&a.celestial),
            poses.as_entire_binding(),
            a.layer_flags.as_entire_binding(),
            T(&a.misc),
            T(&a.aurora),
        ];
        let entries = resources
            .into_iter()
            .enumerate()
            .map(|(i, resource)| BindGroupEntry {
                binding: i as u32,
                resource,
            })
            .collect::<Vec<_>>();
        d.create_bind_group(&BindGroupDescriptor {
            label: Some("scene bindings"),
            layout: &self.layout,
            entries: &entries,
        })
    }
}
