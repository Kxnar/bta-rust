//! Pose the prepared Bedrock geometry in its authored pixel coordinates.
use crate::mesh::{AXES, CORNERS};
use bta_assets::{CubeUv, EntityGeoLibrary, entity_geo::ENTITY_TEXTURES};
use bta_world::entities::EntityRenderState;
use glam::{Mat4, Vec3};
pub(crate) fn pivot_rotation(p: Vec3, angles: Vec3) -> Mat4 {
    Mat4::from_translation(p)
        * Mat4::from_euler(glam::EulerRot::ZYX, angles.z, angles.y, angles.x)
        * Mat4::from_translation(-p)
}
// Bedrock authors rotations in a left-handed coordinate system.
fn bedrock_angles(r: [f32; 3]) -> Vec3 {
    Vec3::new(-r[0].to_radians(), -r[1].to_radians(), r[2].to_radians())
}
fn bone_pose<K>(bone: &bta_assets::EntityBone, e: Option<&EntityRenderState<K>>) -> Mat4 {
    let mut angles = bedrock_angles(bone.rotation);
    if let Some(e) = e {
        if bone.name == "head" {
            angles.y -= (e.head_yaw - e.body_yaw).to_radians();
            angles.x -= e.head_pitch.to_radians();
        }
        let phase = (e.limb_swing * 0.6662).cos() * 1.4 * e.limb_swing_amount;
        angles.x += match bone.name.as_str() {
            "leg0" | "leg3" | "leg4" | "leg7" | "rightLeg" | "leftArm" | "legRight" => phase,
            "leg1" | "leg2" | "leg5" | "leg6" | "leftLeg" | "rightArm" | "legLeft" => -phase,
            _ => 0.,
        };
    }
    pivot_rotation(bone.pivot.into(), angles)
}
/// Box UVs are unfolded in source texels. The top and bottom lie above the four sides.
fn face_uv(uv: &CubeUv, size: [f32; 3], dir: usize, mirror: bool) -> Option<[[f32; 2]; 4]> {
    let [w, h, d] = size;
    let face = if mirror && dir >= 4 { 9 - dir } else { dir };
    let (u, v, du, dv) = match uv {
        CubeUv::Box([u, v]) => {
            let [x, y, s, t] = [
                [d + w, 0., w, d],
                [d, 0., w, d],
                [d, d, w, h],
                [2. * d + w, d, w, h],
                [0., d, d, h],
                [d + w, d, d, h],
            ][face];
            (u + x, v + y, s, t)
        }
        CubeUv::PerFace(faces) => {
            let f = faces.get(["down", "up", "north", "south", "west", "east"][face])?;
            (f.uv[0], f.uv[1], f.uv_size[0], f.uv_size[1])
        }
    };
    Some(CORNERS.map(|[x, y]| {
        let flip = matches!(dir, 3 | 4) ^ mirror;
        [
            u + du * (if flip { 1 - x } else { x }) as f32,
            v + dv * (if dir == 1 { y } else { 1 - y }) as f32,
        ]
    }))
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct ModelVertex {
    pos: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    layer: u32,
    bone: u32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct BonePose {
    transform: Mat4,
    flags: [u32; 4],
}

/// Explicit pose input for the spider geometry, which has no native HostileKind yet.
#[derive(Clone, Copy, Debug)]
pub struct Spider;

pub(crate) struct Models {
    meshes: std::collections::BTreeMap<&'static str, std::ops::Range<u32>>,
    vertices: crate::arena::Stream,
    pub poses: crate::arena::Stream,
    transforms: Vec<BonePose>,
    draws: Vec<(std::ops::Range<u32>, u32)>,
    hand_start: usize,
}
impl Models {
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, geo: &EntityGeoLibrary) -> Self {
        let w = geo
            .textures
            .values()
            .map(|t| t.width)
            .max()
            .unwrap_or(1)
            .max(1) as f32;
        let h = geo
            .textures
            .values()
            .map(|t| t.height)
            .max()
            .unwrap_or(1)
            .max(1) as f32;
        let mut data = Vec::new();
        let mut meshes = std::collections::BTreeMap::new();
        for (layer, (key, _)) in ENTITY_TEXTURES.iter().enumerate() {
            let name = match *key {
                "player" => "player.base.steve.arms",
                "sheep_wool" => "sheep.wool",
                other => other,
            };
            let (Some(model), Some(texture)) = (geo.model(name), geo.texture(key)) else {
                continue;
            };
            let sx = texture.width as f32 / (model.texture_width.max(1) as f32 * w);
            let sy = texture.height as f32 / (model.texture_height.max(1) as f32 * h);
            let start = data.len() as u32;
            for (id, bone) in model.bones.iter().enumerate() {
                if *key == "player" && !matches!(bone.name.as_str(), "rightArm" | "rightSleeve") {
                    continue;
                }
                for cube in &bone.cubes {
                    let inflate = cube.inflate + bone.inflate;
                    let lo = Vec3::from(cube.origin) - inflate;
                    let size = Vec3::from(cube.size) + 2. * inflate;
                    let rot = cube.rotation.map_or(Mat4::IDENTITY, |r| {
                        pivot_rotation(cube.pivot.unwrap_or(bone.pivot).into(), bedrock_angles(r))
                    });
                    let world = rot;
                    for (dir, [axis, u, v]) in AXES.into_iter().enumerate() {
                        let Some(uv) =
                            face_uv(&cube.uv, cube.size, dir, cube.mirror.unwrap_or(bone.mirror))
                        else {
                            continue;
                        };
                        let points = CORNERS.map(|[a, b]| {
                            let mut p = lo;
                            p[axis] += size[axis] * (dir % 2) as f32;
                            p[u] += size[u] * a as f32;
                            p[v] += size[v] * b as f32;
                            world.transform_point3(p)
                        });
                        let normal = world
                            .transform_vector3(
                                Vec3::AXES[axis] * (if dir % 2 == 1 { 1. } else { -1. }),
                            )
                            .normalize_or_zero();
                        for i in crate::mesh::TRI {
                            data.push(ModelVertex {
                                pos: points[i].to_array(),
                                normal: normal.to_array(),
                                uv: [uv[i][0] * sx, uv[i][1] * sy],
                                layer: layer as u32,
                                bone: id as u32,
                            });
                        }
                    }
                }
            }
            meshes.insert(name, start..data.len() as u32);
        }
        let mut vertices =
            crate::arena::Stream::new(d, "entity model vertices", wgpu::BufferUsages::VERTEX);
        vertices.write(d, q, &data);
        Self {
            meshes,
            vertices,
            poses: crate::arena::Stream::new(d, "entity bone poses", wgpu::BufferUsages::STORAGE),
            transforms: Vec::new(),
            draws: Vec::new(),
            hand_start: 0,
        }
    }
    fn pose<K>(
        &mut self,
        geo: &EntityGeoLibrary,
        name: &str,
        root: Mat4,
        e: Option<&EntityRenderState<K>>,
        light: u8,
        hand: bool,
    ) {
        let (Some(range), Some(model)) = (self.meshes.get(name), geo.model(name)) else {
            return;
        };
        self.draws
            .push((range.clone(), self.transforms.len() as u32));
        for bone in &model.bones {
            let mut transform = bone_pose(bone, e);
            let mut parent = bone.parent.as_deref();
            for _ in 0..model.bones.len() {
                let Some(b) = parent.and_then(|n| model.bone(n)) else {
                    break;
                };
                transform = bone_pose(b, e) * transform;
                parent = b.parent.as_deref();
            }
            self.transforms.push(BonePose {
                transform: root * transform,
                flags: [2 | u32::from(hand) | (u32::from(light) << 8), 0, 0, 0],
            });
        }
    }
    fn mob<K>(
        &mut self,
        geo: &EntityGeoLibrary,
        name: &str,
        e: &EntityRenderState<K>,
        sample_light: &impl Fn(Vec3) -> u8,
    ) {
        let p = e.position.as_vec3();
        let light = sample_light(p + Vec3::Y * 0.5);
        let root = Mat4::from_translation(p)
            * Mat4::from_rotation_y(std::f32::consts::PI - e.body_yaw.to_radians())
            * Mat4::from_scale(Vec3::splat(1. / 16.));
        self.pose(geo, name, root, Some(e), light, false);
        if name == "sheep" {
            self.pose(geo, "sheep.wool", root, Some(e), light, false);
        }
    }
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        geo: &EntityGeoLibrary,
        frame: &crate::RenderFrameInput,
        d: &crate::FrameDetails,
        sample_light: &impl Fn(Vec3) -> u8,
    ) -> bool {
        use bta_world::entities::{EntityKind, HostileKind, MobKind};
        self.draws.clear();
        self.transforms.clear();
        for e in &frame.entities {
            if let EntityKind::Passive(kind) = e.kind {
                self.mob(
                    geo,
                    match kind {
                        MobKind::Pig => "pig",
                        MobKind::Sheep => "sheep",
                        MobKind::Cow => "cow",
                        MobKind::Chicken => "chicken",
                    },
                    e,
                    sample_light,
                );
            }
        }
        for e in &d.hostiles {
            self.mob(
                geo,
                match e.kind {
                    HostileKind::Zombie => "zombie",
                    HostileKind::Skeleton => "skeleton",
                    HostileKind::Creeper => "creeper",
                },
                e,
                sample_light,
            );
        }
        for e in &d.spiders {
            self.mob(geo, "spider", e, sample_light);
        }
        self.hand_start = self.draws.len();
        if d.show_hand && d.held_item_id.is_none() && frame.held_layer.is_none() {
            let light = sample_light(frame.camera_pos.as_vec3());
            self.pose::<EntityKind>(
                geo,
                "player.base.steve.arms",
                crate::overlay::hand_pose(d, true),
                None,
                light,
                true,
            );
        }
        self.poses.write(device, queue, &self.transforms)
    }
    pub fn draw(&self, pass: &mut wgpu::RenderPass, pipeline: &wgpu::RenderPipeline, hand: bool) {
        let draws = if hand {
            &self.draws[self.hand_start..]
        } else {
            &self.draws[..self.hand_start]
        };
        if draws.is_empty() {
            return;
        }
        pass.set_pipeline(pipeline);
        pass.set_vertex_buffer(0, self.vertices.buf.slice(..));
        for (range, base) in draws {
            pass.draw(range.clone(), *base..*base + 1);
        }
    }
}
