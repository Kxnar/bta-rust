use crate::{atlas_gpu::AtlasGpu, mesh::CustomVertex, overlay::OverlayVertex, ui::Sprite};
use wgpu::*;
pub(crate) struct Pipelines {
    pub layout: BindGroupLayout,
    pub sky: RenderPipeline,
    pub solid: RenderPipeline,
    pub water: RenderPipeline,
    pub custom: RenderPipeline,
    pub custom_water: RenderPipeline,
    pub ui: RenderPipeline,
    pub lines: RenderPipeline,
    pub boxes: RenderPipeline,
}
impl Pipelines {
    pub fn new(d: &Device, format: TextureFormat) -> Self {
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
            tex(TextureViewDimension::D2),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, ty)| BindGroupLayoutEntry {
            binding: i as u32,
            visibility: match i {
                0 => ShaderStages::VERTEX_FRAGMENT,
                1 | 2 => ShaderStages::VERTEX,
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
        let make = |module: &ShaderModule,
                    vs: &str,
                    fs: &str,
                    blend: bool,
                    test: bool,
                    write: bool,
                    topology: PrimitiveTopology,
                    buf: Option<VertexBufferLayout<'_>>| {
            let buffers = buf.map(Some).into_iter().collect::<Vec<_>>();
            d.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(vs),
                layout: Some(&pl),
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
                        blend: blend.then_some(BlendState::ALPHA_BLENDING),
                        write_mask: ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: PrimitiveState {
                    topology,
                    ..Default::default()
                },
                depth_stencil: Some(DepthStencilState {
                    format: TextureFormat::Depth32Float,
                    depth_write_enabled: Some(write),
                    depth_compare: Some(if test {
                        CompareFunction::GreaterEqual
                    } else {
                        CompareFunction::Always
                    }),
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
        let ui_module = crate::shader!(d, "ui");
        let overlay = crate::shader!(d, "overlay");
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
        const UI_ATTR: [VertexAttribute; 5] =
            vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Unorm8x4,3=>Uint32,4=>Uint32];
        let ui_layout = vertices(
            size_of::<Sprite>() as u64,
            VertexStepMode::Instance,
            &UI_ATTR,
        );
        Self {
            layout,
            sky: make(
                &sky_module,
                "sky_vs",
                "sky_fs",
                false,
                false,
                false,
                tri,
                None,
            ),
            solid: make(&terrain, "packed", "solid", false, true, true, tri, None),
            water: make(
                &terrain,
                "packed",
                "transparent",
                true,
                true,
                false,
                tri,
                None,
            ),
            custom: make(
                &terrain,
                "custom",
                "solid",
                false,
                true,
                true,
                tri,
                custom_layout.clone(),
            ),
            custom_water: make(
                &terrain,
                "custom",
                "transparent",
                true,
                true,
                false,
                tri,
                custom_layout,
            ),
            ui: make(
                &ui_module, "ui_vs", "ui_fs", true, false, false, tri, ui_layout,
            ),
            lines: make(
                &overlay,
                "overlay_vs",
                "overlay_fs",
                false,
                true,
                false,
                PrimitiveTopology::LineList,
                overlay_layout.clone(),
            ),
            boxes: make(
                &overlay,
                "overlay_vs",
                "overlay_fs",
                false,
                true,
                true,
                tri,
                overlay_layout,
            ),
        }
    }
    pub fn bind(
        &self,
        d: &Device,
        globals: &wgpu::Buffer,
        records: &wgpu::Buffer,
        quads: &wgpu::Buffer,
        a: &AtlasGpu,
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
