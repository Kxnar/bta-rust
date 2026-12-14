use crate::{arena::Stream, gpu::buffer};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};
use wgpu::*;

#[repr(C)]
#[derive(Pod, Zeroable, Default, Debug, Clone, Copy)]
pub(crate) struct SectionGpuRecord {
    pub(crate) origin_blocks: [f32; 4],
    pub(crate) aabb_min: [f32; 4],
    pub(crate) aabb_max: [f32; 4],
    /// 0..7 = opaque packed directional buckets (indexed).
    pub(crate) bucket_offsets: [u32; 7],
    pub(crate) pad0: u32,
    pub(crate) bucket_counts: [u32; 7],
    pub(crate) pad1: u32,
    /// 0..7 = cutout packed directional buckets (indexed).
    pub(crate) cutout_offsets: [u32; 7],
    pub(crate) pad2: u32,
    pub(crate) cutout_counts: [u32; 7],
    pub(crate) pad3: u32,
    /// [custom_vtx_start, leaves_vtx_start, water_quad_start, custom_water_vtx_start]
    pub(crate) extra_offsets: [u32; 4],
    /// [custom_vtx_count, leaves_vtx_count, water_quad_count, custom_water_vtx_count]
    pub(crate) extra_counts: [u32; 4],
}

#[repr(C)]
#[derive(Pod, Zeroable, Default, Debug, Clone, Copy, PartialEq, Eq)]
struct CullParams {
    cap: u32,
    depth_w: u32,
    depth_h: u32,
    max_mip: u32,
    bootstrap: u32,
    pad: [u32; 3],
}

pub(crate) fn frustum_planes(view_projection: Mat4) -> [Vec4; 6] {
    let [x, y, z, w] = view_projection
        .transpose()
        .to_cols_array_2d()
        .map(Vec4::from);
    [w + x, w - x, w + y, w - y, z, w - z]
}
#[cfg(test)]
pub(crate) fn visible(planes: &[Vec4; 6], origin: Vec3, camera: Vec3, distance: f32) -> bool {
    let center = origin + 8.;
    let delta = ((camera - center).abs() - 8.).max(Vec3::ZERO);
    delta.length_squared() <= distance * distance
        && planes
            .iter()
            .all(|p| p.dot(center.extend(1.)) + 8. * p.truncate().abs().element_sum() >= 0.)
}
pub(crate) fn visible_aabb(
    planes: &[Vec4; 6],
    origin: Vec3,
    aabb_min: Vec3,
    aabb_max: Vec3,
    camera: Vec3,
    distance: f32,
) -> bool {
    let delta = ((camera - (origin + 8.)).abs() - 8.).max(Vec3::ZERO);
    if delta.length_squared() > distance * distance {
        return false;
    }
    let center = (aabb_min + aabb_max) * 0.5;
    let half = (aabb_max - aabb_min) * 0.5;
    planes
        .iter()
        .all(|p| p.dot(center.extend(1.)) + p.truncate().abs().dot(half) >= 0.)
}
pub(crate) fn bucket_visible(dir: usize, origin: Vec3, camera: Vec3) -> bool {
    let p = camera - origin;
    match dir {
        0 => p.y <= 16.,
        1 => p.y >= 0.,
        2 => p.z <= 16.,
        3 => p.z >= 0.,
        4 => p.x <= 16.,
        5 => p.x >= 0.,
        _ => true,
    }
}

/// Byte stride of `DrawIndexedIndirectArgs` (5 x u32) and `DrawIndirectArgs` (4 x u32).
pub(crate) const INDEXED_STRIDE: u64 = 20;
pub(crate) const DIRECT_STRIDE: u64 = 16;

struct HizPyramid {
    depth_w: u32,
    depth_h: u32,
    depth_key: (u64, bool),
    mip_count: u32,
    full_view: TextureView,
    mip0: (BindGroup, u32, u32),
    mips: Vec<(BindGroup, u32, u32)>,
}

pub(crate) struct Culler {
    cull_layout: BindGroupLayout,
    pipe_single: ComputePipeline,
    pipe_phase1: ComputePipeline,
    pipe_phase2: ComputePipeline,
    pipe_hiz_mip0: ComputePipeline,
    pipe_hiz_down1: ComputePipeline,
    pub(crate) indexed_args: Stream,
    pub(crate) direct_args: Stream,
    /// 12 x u32: [0]=p1_near, [1]=cutout_near, [2]=custom, [3]=leaves, [4]=water,
    /// [5]=custom_water, [6]=p2_opaque, [7]=p1_far, [8]=cutout_far
    pub(crate) counts: Buffer,
    pub(crate) visibility: Stream,
    params: Buffer,
    last_params: CullParams,
    pub(crate) cap: u32,
    hiz: Option<HizPyramid>,
    group: Option<BindGroup>,
}
impl Culler {
    pub(crate) fn new(d: &Device) -> Self {
        let cull_module = crate::shader!(d, "cull");
        let hiz_module = d.create_shader_module(ShaderModuleDescriptor {
            label: Some("hiz"),
            source: ShaderSource::Wgsl(include_str!("shaders/hiz.wgsl").into()),
        });
        let entry = |binding, ty| BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::COMPUTE,
            ty,
            count: None,
        };
        let buf = |ty| BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let cull_layout = d.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("cull bindings"),
            entries: &[
                entry(0, buf(BufferBindingType::Uniform)),
                entry(1, buf(BufferBindingType::Storage { read_only: true })),
                entry(2, buf(BufferBindingType::Storage { read_only: false })),
                entry(3, buf(BufferBindingType::Storage { read_only: false })),
                entry(4, buf(BufferBindingType::Storage { read_only: false })),
                entry(5, buf(BufferBindingType::Uniform)),
                entry(6, buf(BufferBindingType::Storage { read_only: false })),
                entry(
                    7,
                    BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: false },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
            ],
        });
        let cull_pl = d.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("cull layout"),
            bind_group_layouts: &[Some(&cull_layout)],
            immediate_size: 0,
        });
        let make_cull = |label, entry_point| {
            d.create_compute_pipeline(&ComputePipelineDescriptor {
                label: Some(label),
                layout: Some(&cull_pl),
                module: &cull_module,
                entry_point: Some(entry_point),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let make_hiz = |label, entry_point| {
            d.create_compute_pipeline(&ComputePipelineDescriptor {
                label: Some(label),
                layout: None,
                module: &hiz_module,
                entry_point: Some(entry_point),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Self {
            cull_layout,
            pipe_single: make_cull("section frustum and face culling", "cull"),
            pipe_phase1: make_cull("section hiz phase 1 culling", "cull_phase1"),
            pipe_phase2: make_cull("section hiz phase 2 culling", "cull_phase2"),
            pipe_hiz_mip0: make_hiz("hiz mip 0", "hiz_mip0"),
            pipe_hiz_down1: make_hiz("hiz downsample", "hiz_downsample"),
            indexed_args: Stream::new(
                d,
                "indexed indirect draws",
                BufferUsages::STORAGE | BufferUsages::INDIRECT,
            ),
            direct_args: Stream::new(
                d,
                "direct indirect draws",
                BufferUsages::STORAGE | BufferUsages::INDIRECT,
            ),
            counts: buffer(
                d,
                "indirect draw counts",
                12 * 4,
                BufferUsages::STORAGE | BufferUsages::INDIRECT | BufferUsages::COPY_DST,
            ),
            visibility: Stream::new(
                d,
                "section hiz visibility",
                BufferUsages::STORAGE | BufferUsages::COPY_DST,
            ),
            params: buffer(
                d,
                "cull params",
                size_of::<CullParams>() as u64,
                BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            ),
            last_params: CullParams::default(),
            cap: 0,
            hiz: None,
            group: None,
        }
    }
    fn ensure_hiz(
        &mut self,
        d: &Device,
        depth_view: &TextureView,
        depth_w: u32,
        depth_h: u32,
        depth_key: (u64, bool),
    ) -> bool {
        if self.hiz.as_ref().is_some_and(|h| {
            h.depth_w == depth_w && h.depth_h == depth_h && h.depth_key == depth_key
        }) {
            return false;
        }
        // Quarter-res mip 0 (4x4 depth reduction) cuts Hi-Z memory and build time by 4x.
        let w0 = depth_w.div_ceil(4).max(1).next_power_of_two();
        let h0 = depth_h.div_ceil(4).max(1).next_power_of_two();
        let mip_count = w0.max(h0).ilog2() + 1;
        let tex = d.create_texture(&TextureDescriptor {
            label: Some("hiz depth pyramid"),
            size: Extent3d {
                width: w0,
                height: h0,
                depth_or_array_layers: 1,
            },
            mip_level_count: mip_count,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::R32Float,
            usage: TextureUsages::STORAGE_BINDING | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let full_view = tex.create_view(&TextureViewDescriptor::default());
        let mip_views: Vec<TextureView> = (0..mip_count)
            .map(|level| {
                tex.create_view(&TextureViewDescriptor {
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let mip0_bg = d.create_bind_group(&BindGroupDescriptor {
            label: Some("hiz mip 0 bg"),
            layout: &self.pipe_hiz_mip0.get_bind_group_layout(0),
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(depth_view),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::TextureView(&mip_views[0]),
                },
            ],
        });
        let down1_layout = self.pipe_hiz_down1.get_bind_group_layout(0);
        let mut mips = Vec::with_capacity((mip_count - 1) as usize);
        let (mut mw, mut mh) = (w0, h0);
        for level in 1..mip_count as usize {
            mw = (mw >> 1).max(1);
            mh = (mh >> 1).max(1);
            let bg = d.create_bind_group(&BindGroupDescriptor {
                label: Some("hiz down1 bg"),
                layout: &down1_layout,
                entries: &[
                    BindGroupEntry {
                        binding: 2,
                        resource: BindingResource::TextureView(&mip_views[level - 1]),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::TextureView(&mip_views[level]),
                    },
                ],
            });
            mips.push((bg, mw.div_ceil(8), mh.div_ceil(8)));
        }
        self.hiz = Some(HizPyramid {
            depth_w,
            depth_h,
            depth_key,
            mip_count,
            full_view,
            mip0: (mip0_bg, w0.div_ceil(8), h0.div_ceil(8)),
            mips,
        });
        true
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare(
        &mut self,
        d: &Device,
        camera: &Buffer,
        records: &Buffer,
        depth_view: &TextureView,
        depth_w: u32,
        depth_h: u32,
        depth_key: (u64, bool),
        sections: u32,
        changed: bool,
    ) -> (bool, bool) {
        let hiz_rebuilt = self.ensure_hiz(d, depth_view, depth_w, depth_h, depth_key);
        let new_cap = sections.max(1).next_power_of_two().max(self.cap);
        let cap_changed = new_cap != self.cap;
        self.cap = new_cap;
        // 36 indexed ranges: 0..7 p1_near, 7..14 p1_far, 14..21 cutout_near, 21..28 cutout_far,
        // 28 water, 29..36 p2_opaque.
        let g1 = self
            .indexed_args
            .reserve(d, u64::from(new_cap) * 36 * INDEXED_STRIDE);
        // 3 direct ranges: 0 custom, 1 leaves, 2 custom_water.
        let g2 = self
            .direct_args
            .reserve(d, u64::from(new_cap) * 3 * DIRECT_STRIDE);
        let g3 = self.visibility.reserve(d, u64::from(new_cap) * 4);
        let rebuilt =
            g1 || g2 || g3 || cap_changed || hiz_rebuilt || changed || self.group.is_none();
        if rebuilt {
            let hiz_view = &self.hiz.as_ref().unwrap().full_view;
            self.group = Some(d.create_bind_group(&BindGroupDescriptor {
                label: Some("compute bindings"),
                layout: &self.cull_layout,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: camera.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: records.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 2,
                        resource: self.indexed_args.buf.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 3,
                        resource: self.direct_args.buf.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 4,
                        resource: self.counts.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 5,
                        resource: self.params.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 6,
                        resource: self.visibility.buf.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 7,
                        resource: BindingResource::TextureView(hiz_view),
                    },
                ],
            }));
        }
        (rebuilt, hiz_rebuilt)
    }
    pub(crate) fn update_params(&mut self, q: &Queue, bootstrap: bool) {
        let hiz = self.hiz.as_ref().unwrap();
        let next = CullParams {
            cap: self.cap,
            depth_w: hiz.depth_w,
            depth_h: hiz.depth_h,
            max_mip: hiz.mip_count.saturating_sub(1),
            bootstrap: u32::from(bootstrap),
            pad: [0; 3],
        };
        if next != self.last_params {
            q.write_buffer(&self.params, 0, bytemuck::bytes_of(&next));
            self.last_params = next;
        }
    }
    pub(crate) fn encode_single(&self, encoder: &mut CommandEncoder, n: u32) {
        if n == 0 {
            return;
        }
        encoder.clear_buffer(&self.counts, 0, None);
        let mut p = encoder.begin_compute_pass(&Default::default());
        p.set_pipeline(&self.pipe_single);
        p.set_bind_group(0, self.group.as_ref().unwrap(), &[]);
        p.dispatch_workgroups(n.div_ceil(64), 1, 1);
    }
    pub(crate) fn encode_phase1(&self, encoder: &mut CommandEncoder, n: u32, clear_vis: bool) {
        if n == 0 {
            return;
        }
        encoder.clear_buffer(&self.counts, 0, None);
        if clear_vis {
            encoder.clear_buffer(&self.visibility.buf, 0, None);
        }
        let mut p = encoder.begin_compute_pass(&Default::default());
        p.set_pipeline(&self.pipe_phase1);
        p.set_bind_group(0, self.group.as_ref().unwrap(), &[]);
        p.dispatch_workgroups(n.div_ceil(64), 1, 1);
    }
    pub(crate) fn encode_hiz(&self, encoder: &mut CommandEncoder) {
        let Some(hiz) = &self.hiz else { return };
        {
            let mut p = encoder.begin_compute_pass(&Default::default());
            p.set_pipeline(&self.pipe_hiz_mip0);
            p.set_bind_group(0, &hiz.mip0.0, &[]);
            p.dispatch_workgroups(hiz.mip0.1, hiz.mip0.2, 1);
        }
        for (bg, gx, gy) in &hiz.mips {
            let mut p = encoder.begin_compute_pass(&Default::default());
            p.set_pipeline(&self.pipe_hiz_down1);
            p.set_bind_group(0, bg, &[]);
            p.dispatch_workgroups(*gx, *gy, 1);
        }
    }
    pub(crate) fn encode_phase2(&self, encoder: &mut CommandEncoder, n: u32) {
        if n == 0 {
            return;
        }
        let mut p = encoder.begin_compute_pass(&Default::default());
        p.set_pipeline(&self.pipe_phase2);
        p.set_bind_group(0, self.group.as_ref().unwrap(), &[]);
        p.dispatch_workgroups(n.div_ceil(64), 1, 1);
    }
    #[inline]
    pub(crate) fn opaque_near_offset(&self) -> u64 {
        0
    }
    #[inline]
    pub(crate) fn opaque_far_offset(&self) -> u64 {
        u64::from(self.cap) * 7 * INDEXED_STRIDE
    }
    #[inline]
    pub(crate) fn cutout_near_offset(&self) -> u64 {
        u64::from(self.cap) * 14 * INDEXED_STRIDE
    }
    #[inline]
    pub(crate) fn cutout_far_offset(&self) -> u64 {
        u64::from(self.cap) * 21 * INDEXED_STRIDE
    }
    #[inline]
    pub(crate) fn water_offset(&self) -> u64 {
        u64::from(self.cap) * 28 * INDEXED_STRIDE
    }
    #[inline]
    pub(crate) fn p2_opaque_offset(&self) -> u64 {
        u64::from(self.cap) * 29 * INDEXED_STRIDE
    }
    #[inline]
    pub(crate) fn custom_offset(&self) -> u64 {
        0
    }
    #[inline]
    pub(crate) fn leaves_offset(&self) -> u64 {
        u64::from(self.cap) * DIRECT_STRIDE
    }
    #[inline]
    pub(crate) fn custom_water_offset(&self) -> u64 {
        u64::from(self.cap) * 2 * DIRECT_STRIDE
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frustum_and_bucket_signs() {
        {
            let m = Mat4::perspective_infinite_reverse_rh(1., 1., 0.1);
            let p = frustum_planes(m);
            assert_eq!(m.project_point3(Vec3::new(0., 0., -0.1)).z, 1.);
            assert!(m.project_point3(Vec3::new(0., 0., -1e7)).z < 1e-7);
            assert!(visible(&p, Vec3::new(-8., -8., -32.), Vec3::ZERO, 64.));
            assert!(!visible(&p, Vec3::splat(8.), Vec3::ZERO, 64.));
            assert!(!visible(&p, Vec3::new(80., 0., -32.), Vec3::ZERO, 200.));
            assert!(!visible(&p, Vec3::new(0., 0., -100.), Vec3::ZERO, 64.));
        }
        {
            for (dir, [axis, _, _]) in crate::mesh::AXES.into_iter().enumerate() {
                let mut p = Vec3::splat(8.);
                p[axis] = if dir % 2 == 0 { -1. } else { 17. };
                assert!(bucket_visible(dir, Vec3::ZERO, p));
                assert!(!bucket_visible(dir ^ 1, Vec3::ZERO, p));
            }
        }
    }
}
