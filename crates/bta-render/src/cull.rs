use crate::{arena::Stream, gpu::buffer};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};
use wgpu::*;
#[repr(C)]
#[derive(Pod, Zeroable, Default, Debug, Clone, Copy)]
pub(crate) struct SectionGpuRecord {
    pub(crate) origin_blocks: [f32; 4],
    pub(crate) bucket_offsets: [u32; 7],
    pub(crate) bucket_counts: [u32; 7],
    pub(crate) total_quads: u32,
    pub(crate) pad: u32,
}
pub(crate) fn frustum_planes(view_projection: Mat4) -> [Vec4; 6] {
    let [x, y, z, w] = view_projection
        .transpose()
        .to_cols_array_2d()
        .map(Vec4::from);
    [w + x, w - x, w + y, w - y, z, w - z]
}
pub(crate) fn visible(planes: &[Vec4; 6], origin: Vec3, camera: Vec3, distance: f32) -> bool {
    let center = origin + 8.;
    let delta = ((camera - center).abs() - 8.).max(Vec3::ZERO);
    delta.length_squared() <= distance * distance
        && planes
            .iter()
            .all(|p| p.dot(center.extend(1.)) + 8. * p.truncate().abs().element_sum() >= 0.)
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
pub(crate) struct Culler {
    pipe: ComputePipeline,
    pub(crate) args: Stream,
    pub(crate) count: Buffer,
    group: Option<BindGroup>,
}
impl Culler {
    pub(crate) fn new(d: &Device) -> Self {
        let module = crate::shader!(d, "cull");
        Self {
            pipe: d.create_compute_pipeline(&ComputePipelineDescriptor {
                label: Some("section frustum and face culling"),
                layout: None,
                module: &module,
                entry_point: Some("cull"),
                compilation_options: Default::default(),
                cache: None,
            }),
            args: Stream::new(
                d,
                "indirect draws",
                BufferUsages::STORAGE | BufferUsages::INDIRECT,
            ),
            count: buffer(
                d,
                "indirect draw count",
                4,
                BufferUsages::STORAGE | BufferUsages::INDIRECT | BufferUsages::COPY_DST,
            ),
            group: None,
        }
    }
    pub(crate) fn prepare(
        &mut self,
        d: &Device,
        camera: &Buffer,
        records: &Buffer,
        sections: u32,
        changed: bool,
    ) -> bool {
        let grew = self.args.reserve(d, u64::from(sections) * 7 * 16);
        let rebuilt = grew || changed || self.group.is_none();
        if rebuilt {
            self.group = Some(
                d.create_bind_group(&BindGroupDescriptor {
                    label: Some("compute bindings"),
                    layout: &self.pipe.get_bind_group_layout(0),
                    entries: &[camera, records, &self.args.buf, &self.count]
                        .map(|b| b.as_entire_binding())
                        .into_iter()
                        .enumerate()
                        .map(|(i, resource)| BindGroupEntry {
                            binding: i as u32,
                            resource,
                        })
                        .collect::<Vec<_>>(),
                }),
            );
        }
        rebuilt
    }
    pub(crate) fn encode(&self, encoder: &mut CommandEncoder, n: u32) {
        if n == 0 {
            return;
        }
        encoder.clear_buffer(&self.count, 0, None);
        let mut p = encoder.begin_compute_pass(&Default::default());
        p.set_pipeline(&self.pipe);
        p.set_bind_group(0, self.group.as_ref().unwrap(), &[]);
        p.dispatch_workgroups(n.div_ceil(64), 1, 1);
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
