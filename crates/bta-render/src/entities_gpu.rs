//! Pose the prepared Bedrock geometry in its authored pixel coordinates.
//!
//! Every BTA 8.0.1 `.geo.json` model shares one vertex buffer and one skin
//! texture array. A frame writes one [`BonePose`] per bone per instance, so an
//! entity costs a single draw call regardless of its bone count.
use crate::{
    extra::{ArmorMaterial, ExtraEntity, PlayerModel, RenderExtraState, TileEntityKind},
    mesh::{AXES, CORNERS},
};
use bta_assets::{CubeUv, EntityGeoLibrary, PreparedAssets, RgbaImage};
use bta_world::entities::EntityRenderState;
use glam::{Mat4, Vec3};
use std::{collections::BTreeMap, f32::consts::PI, ops::Range};

pub(crate) fn pivot_rotation(p: Vec3, angles: Vec3) -> Mat4 {
    Mat4::from_translation(p)
        * Mat4::from_euler(glam::EulerRot::ZYX, angles.z, angles.y, angles.x)
        * Mat4::from_translation(-p)
}
// Bedrock authors rotations in a left-handed coordinate system.
fn bedrock_angles(r: [f32; 3]) -> Vec3 {
    Vec3::new(-r[0].to_radians(), -r[1].to_radians(), r[2].to_radians())
}

/// Skin key and texture path below `textures/`. The order is the skin layer index.
pub(crate) const SKINS: &[(&str, &str)] = &[
    ("player", "entity/char/0.png"),
    ("pig", "entity/pig/0.png"),
    ("sheep", "entity/sheep/0.png"),
    ("sheep_wool", "entity/sheep/wool_overlay.png"),
    ("cow", "entity/cow/0.png"),
    ("chicken", "entity/chicken/0.png"),
    ("zombie", "entity/zombie/0.png"),
    ("skeleton", "entity/skeleton/0.png"),
    ("creeper", "entity/creeper/0.png"),
    ("spider", "entity/spider/0.png"),
    ("slime", "entity/slime/0.png"),
    ("squid", "entity/squid/0.png"),
    ("ghast", "entity/ghast/0.png"),
    ("ghast_fire", "entity/ghast_fire/0.png"),
    ("wolf", "entity/wolf/0.png"),
    ("wolf_tame", "entity/wolf_tame/0.png"),
    ("wolf_angry", "entity/wolf_angry/0.png"),
    ("pigzombie", "entity/pigzombie/0.png"),
    ("zombie_armored", "entity/zombie_armored/0.png"),
    ("pigman", "entity/pigman/0.png"),
    ("scorpion", "entity/scorpion/0.png"),
    ("snowman", "entity/snowman/0.png"),
    ("deer", "entity/deer/0.png"),
    ("boat", "entity/boat.png"),
    ("minecart", "entity/cart.png"),
    ("sign", "entity/sign.png"),
    ("arrows", "entity/arrows.png"),
    ("armor_cloth_1", "armor/cloth_1.png"),
    ("armor_cloth_2", "armor/cloth_2.png"),
    ("armor_chain_1", "armor/chain_1.png"),
    ("armor_chain_2", "armor/chain_2.png"),
    ("armor_iron_1", "armor/iron_1.png"),
    ("armor_iron_2", "armor/iron_2.png"),
    ("armor_gold_1", "armor/gold_1.png"),
    ("armor_gold_2", "armor/gold_2.png"),
    ("armor_diamond_1", "armor/diamond_1.png"),
    ("armor_diamond_2", "armor/diamond_2.png"),
    ("armor_steel_1", "armor/steel_1.png"),
    ("armor_steel_2", "armor/steel_2.png"),
    ("butterfly_blue_0", "entity/butterfly/blue/0_0.png"),
    ("butterfly_blue_1", "entity/butterfly/blue/0_1.png"),
    ("butterfly_orange_0", "entity/butterfly/orange/0_0.png"),
    ("butterfly_orange_1", "entity/butterfly/orange/0_1.png"),
    ("butterfly_pink_0", "entity/butterfly/pink/0_0.png"),
    ("butterfly_pink_1", "entity/butterfly/pink/0_1.png"),
    ("butterfly_silver_0", "entity/butterfly/silver/0_0.png"),
    ("butterfly_silver_1", "entity/butterfly/silver/0_1.png"),
];

/// Entity skins, loaded once and shared by the texture array and the UV scale.
pub(crate) struct SkinSet {
    pub(crate) images: Vec<RgbaImage>,
    pub width: u32,
    pub height: u32,
}
impl SkinSet {
    pub(crate) fn load(assets: &PreparedAssets) -> Self {
        fn geo_key(key: &str) -> Option<&str> {
            match key {
                "sheep_wool" => Some("sheep_wool"),
                k if bta_assets::entity_geo::ENTITY_TEXTURES
                    .iter()
                    .any(|(name, _)| *name == k) =>
                {
                    Some(k)
                }
                _ => None,
            }
        }
        let images: Vec<RgbaImage> = SKINS
            .iter()
            .map(|(key, path)| {
                geo_key(key)
                    .and_then(|k| assets.entity_geo.texture(k).cloned())
                    .or_else(|| assets.load_texture(path).ok())
                    .unwrap_or_default()
            })
            .collect();
        let width = images.iter().map(|i| i.width).max().unwrap_or(1).max(1);
        let height = images.iter().map(|i| i.height).max().unwrap_or(1).max(1);
        Self {
            images,
            width,
            height,
        }
    }
    pub(crate) fn layer(key: &str) -> Option<u32> {
        SKINS.iter().position(|(k, _)| *k == key).map(|i| i as u32)
    }
}

/// Animation inputs shared by every bone of one instance.
#[derive(Clone, Copy, Default)]
struct Anim {
    head_yaw: f32,
    head_pitch: f32,
    limb_swing: f32,
    limb_amount: f32,
    age: f32,
    swing: f32,
    kind: AnimKind,
}
#[derive(Clone, Copy, Default, PartialEq)]
enum AnimKind {
    #[default]
    Generic,
    /// Biped arms swing with amplitude 1, `zombie` holds them forward.
    Biped {
        zombie: bool,
        sneaking: bool,
    },
    Spider,
    Squid {
        tentacle: f32,
    },
    Ghast,
    Wolf {
        sitting: bool,
        tail: f32,
    },
    Chicken,
    Static,
}

fn bone_angles(name: &str, base: Vec3, a: &Anim) -> (Vec3, Vec3) {
    let mut angles = base;
    let mut offset = Vec3::ZERO;
    if a.kind == AnimKind::Static {
        return (angles, offset);
    }
    let ls = a.limb_swing * 0.6662;
    let amount = a.limb_amount;
    if name == "head" && !matches!(a.kind, AnimKind::Ghast | AnimKind::Squid { .. }) {
        angles.y -= a.head_yaw;
        angles.x -= a.head_pitch;
    }
    match a.kind {
        AnimKind::Biped { zombie, sneaking } => {
            let leg = ls.cos() * 1.4 * amount;
            let arm = ls.cos() * amount;
            match name {
                "rightLeg" | "rightPant" | "rightLegging" | "rightBoot" | "rightSock" => {
                    angles.x += leg
                }
                "leftLeg" | "leftPant" | "leftLegging" | "leftBoot" | "leftSock" => angles.x -= leg,
                "rightArm" | "rightSleeve" | "rightArmArmor" => {
                    if zombie {
                        angles.x += PI / 2. - a.swing * 1.2;
                    } else {
                        angles.x -= arm;
                        // ModelBiped.onGround: the punch swing raises the right arm.
                        let s = (a.swing.sqrt() * PI).sin();
                        angles.x += s * 1.2;
                    }
                }
                "leftArm" | "leftSleeve" | "leftArmArmor" => {
                    if zombie {
                        angles.x += PI / 2.;
                    } else {
                        angles.x += arm;
                    }
                }
                "body" | "torso" | "jacket" | "chest" if sneaking => angles.x -= 0.5,
                _ => {}
            }
            if sneaking && name.contains("Leg") {
                offset.z += 4.;
            }
        }
        AnimKind::Spider => {
            // ModelSpider swing deltas; the rest pose lives in the geometry.
            let idx = name
                .strip_prefix("leg")
                .and_then(|n| n.parse::<usize>().ok());
            if let Some(i) = idx {
                let pair = i / 2;
                let phase = [0., PI, PI / 2., 3. * PI / 2.][pair.min(3)];
                let y = -((ls * 2. + phase).cos() * 0.4) * amount;
                let z = ((ls + phase).sin() * 0.4).abs() * amount;
                let sign = if i % 2 == 0 { 1. } else { -1. };
                angles.y += sign * y;
                angles.z += sign * z;
            }
        }
        AnimKind::Squid { tentacle } => {
            if name.starts_with("tentacle") {
                angles.x -= tentacle;
            }
        }
        AnimKind::Ghast => {
            if let Some(i) = name
                .strip_prefix("tentacles_")
                .and_then(|n| n.parse::<f32>().ok())
            {
                angles.x -= 0.2 * (a.age * 0.3 + i).sin() + 0.4;
            }
        }
        AnimKind::Wolf { sitting, tail } => {
            let leg = ls.cos() * 1.4 * amount;
            match name {
                "leg0" | "leg3" if !sitting => angles.x += leg,
                "leg1" | "leg2" if !sitting => angles.x -= leg,
                "leg0" | "leg1" => {
                    angles.x -= 3. * PI / 2.;
                    offset += Vec3::new(0., -2., -3.);
                }
                "leg2" | "leg3" => {
                    angles.x -= 0.15 * PI;
                    offset.y -= 1.;
                }
                "upperBody" if sitting => {
                    angles.x -= PI / 5.;
                    offset.y -= 1.;
                }
                "body" if sitting => {
                    angles.x -= PI / 4.;
                    offset += Vec3::new(0., -2., 0.);
                }
                "tail" => {
                    angles.x -= tail;
                    if sitting {
                        offset += Vec3::new(0., -5., -2.);
                    }
                }
                _ => {}
            }
        }
        AnimKind::Chicken => match name {
            "leg0" => angles.x += ls.cos() * 1.4 * amount,
            "leg1" => angles.x -= ls.cos() * 1.4 * amount,
            "wing0" => angles.z -= a.age.sin() * 0.0,
            _ => {}
        },
        AnimKind::Generic => {
            let phase = ls.cos() * 1.4 * amount;
            angles.x += match name {
                "leg0" | "leg3" | "leg4" | "leg7" | "rightLeg" | "leftArm" | "legRight" => phase,
                "leg1" | "leg2" | "leg5" | "leg6" | "leftLeg" | "rightArm" | "legLeft" => -phase,
                _ => 0.,
            };
            if let Some(i) = name
                .strip_prefix("tail")
                .and_then(|n| n.parse::<f32>().ok())
            {
                // Scorpion tail sways gently.
                angles.x -= (a.age * 0.1 + i).sin() * 0.05;
            }
        }
        AnimKind::Static => {}
    }
    (angles, offset)
}

fn bone_pose(bone: &bta_assets::EntityBone, a: Option<&Anim>) -> Mat4 {
    let base = bedrock_angles(bone.rotation);
    let (angles, offset) = a.map_or((base, Vec3::ZERO), |a| bone_angles(&bone.name, base, a));
    Mat4::from_translation(offset) * pivot_rotation(bone.pivot.into(), angles)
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
    /// x: pose flags | light << 8; y: RGBA8 overlay colour (alpha = weight).
    flags: [u32; 4],
}

/// Explicit pose input for the spider geometry, which has no native HostileKind yet.
#[derive(Clone, Copy, Debug)]
pub struct Spider;

/// Which pass draws an instance.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Group {
    Opaque,
    Translucent,
    Hand,
    Preview,
}

/// Preview placement in GUI pixels (feet position and pixels per block).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PreviewSpec {
    pub(crate) feet: [f32; 2],
    pub(crate) scale: f32,
    pub(crate) mouse: [f32; 2],
}

const FLAG_SKIN: u32 = 2;
const FLAG_HAND: u32 = 1;
/// Pose transforms map straight to GUI pixels (inventory preview).
const FLAG_SCREEN: u32 = 32;

struct MeshDef {
    key: String,
    model: &'static str,
    skin: &'static str,
    bones: Option<&'static [&'static str]>,
    /// Keep cubes with this edge length only (`Some(true)`) or drop them (`Some(false)`).
    outer_cube: Option<bool>,
    inflate: f32,
}

fn mesh_defs() -> Vec<MeshDef> {
    let def = |key: &str, model: &'static str, skin: &'static str| MeshDef {
        key: key.into(),
        model,
        skin,
        bones: None,
        outer_cube: None,
        inflate: 0.,
    };
    let mut v = vec![
        def("pig", "pig", "pig"),
        def("sheep", "sheep.sheared", "sheep"),
        def("sheep.wool", "sheep.wool", "sheep_wool"),
        def("cow", "cow", "cow"),
        def("chicken", "chicken", "chicken"),
        def("zombie", "zombie", "zombie"),
        def("skeleton", "skeleton", "skeleton"),
        def("creeper", "creeper", "creeper"),
        def("spider", "spider", "spider"),
        MeshDef {
            bones: Some(&["rightArm", "rightSleeve"]),
            ..def("player.base.steve.arms", "player.base.steve.arms", "player")
        },
        MeshDef {
            bones: Some(&[
                "waist",
                "body",
                "torso",
                "jacket",
                "rightArm",
                "rightSleeve",
                "leftArm",
                "leftSleeve",
                "head",
                "hat",
                "rightLeg",
                "leftLeg",
                "rightPant",
                "leftPant",
            ]),
            ..def("player", "player.base.steve", "player")
        },
        MeshDef {
            outer_cube: Some(false),
            ..def("slime.inner", "slime", "slime")
        },
        MeshDef {
            outer_cube: Some(true),
            ..def("slime.outer", "slime", "slime")
        },
        def("squid", "squid", "squid"),
        def("ghast", "ghast", "ghast"),
        def("ghast.fire", "ghast", "ghast_fire"),
        def("wolf", "wolf", "wolf"),
        def("wolf.tame", "wolf", "wolf_tame"),
        def("wolf.angry", "wolf", "wolf_angry"),
        def("zombie.pig", "zombie.pig", "pigzombie"),
        def("zombie.armored", "zombie", "zombie_armored"),
        def("pigman", "pigman", "pigman"),
        def("scorpion", "scorpion", "scorpion"),
        def("snowman", "humanoid", "snowman"),
        def("deer", "deer", "deer"),
        def("boat", "boat", "boat"),
        def("minecart", "minecart", "minecart"),
        def("sign.post", "sign.post", "sign"),
        def("sign.wall", "sign.wall", "sign"),
    ];
    for m in ArmorMaterial::ALL {
        let stem = m.texture_stem();
        for (piece, model, layer, inflate) in [
            ("helmet", "humanoid.armor.helmet", 1, 1.),
            ("chestplate", "humanoid.armor.chestplate", 1, 1.),
            ("leggings", "humanoid.armor.leggings", 2, 0.5),
            ("boots", "humanoid.armor.boots", 1, 1.),
        ] {
            let skin = SKINS
                .iter()
                .find(|(k, _)| *k == format!("armor_{stem}_{layer}"))
                .map_or("player", |(k, _)| k);
            v.push(MeshDef {
                inflate,
                ..def(&armor_key(m, piece), model, skin)
            });
        }
    }
    v
}
fn armor_key(m: ArmorMaterial, piece: &str) -> String {
    format!("armor.{}.{piece}", m.texture_stem())
}

pub(crate) struct Models {
    meshes: BTreeMap<String, (Range<u32>, &'static str)>,
    vertices: crate::arena::Stream,
    pub(crate) poses: crate::arena::Stream,
    transforms: Vec<BonePose>,
    draws: Vec<(Range<u32>, u32, Group)>,
    arrow: Range<u32>,
    butterfly_wings: [[Range<u32>; 2]; 8],
}

#[allow(clippy::too_many_arguments)]
fn push_box(
    data: &mut Vec<ModelVertex>,
    lo: Vec3,
    size: Vec3,
    world: Mat4,
    uv: &CubeUv,
    tex_size: [f32; 3],
    mirror: bool,
    scale: [f32; 2],
    layer: u32,
    bone: u32,
) {
    for (dir, [axis, u, v]) in AXES.into_iter().enumerate() {
        let Some(uvs) = face_uv(uv, tex_size, dir, mirror) else {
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
            .transform_vector3(Vec3::AXES[axis] * (if dir % 2 == 1 { 1. } else { -1. }))
            .normalize_or_zero();
        for i in crate::mesh::TRI {
            data.push(ModelVertex {
                pos: points[i].to_array(),
                normal: normal.to_array(),
                uv: [uvs[i][0] * scale[0], uvs[i][1] * scale[1]],
                layer,
                bone,
            });
        }
    }
}

/// `EntityRendererArrow`: two crossed shaft quads plus the fletching square.
fn arrow_mesh(data: &mut Vec<ModelVertex>, skins: &SkinSet) {
    let Some(layer) = SkinSet::layer("arrows") else {
        return;
    };
    let img = &skins.images[layer as usize];
    let (su, sv) = (
        img.width as f32 / skins.width as f32,
        img.height as f32 / skins.height as f32,
    );
    let rows = (img.height / img.width.max(1)).max(1) as f32;
    let uv = |u: f32, v: f32| [u * su, v / rows * sv];
    let mut quad = |p: [Vec3; 4], t: [[f32; 2]; 4], n: Vec3| {
        for i in crate::mesh::TRI {
            data.push(ModelVertex {
                pos: p[i].to_array(),
                normal: n.to_array(),
                uv: t[i],
                layer,
                bone: 0,
            });
        }
    };
    let (b0, b1) = (5. / 16., 10. / 16.);
    for x in [-7f32, 7.] {
        quad(
            [
                Vec3::new(x, -2., -2.),
                Vec3::new(x, -2., 2.),
                Vec3::new(x, 2., 2.),
                Vec3::new(x, 2., -2.),
            ],
            [uv(0., b0), uv(5. / 16., b0), uv(5. / 16., b1), uv(0., b1)],
            Vec3::X,
        );
    }
    for j in 0..4 {
        let r = Mat4::from_rotation_x(j as f32 * PI / 2. + PI / 4.);
        let p = [
            Vec3::new(-8., -2., 0.),
            Vec3::new(8., -2., 0.),
            Vec3::new(8., 2., 0.),
            Vec3::new(-8., 2., 0.),
        ]
        .map(|p| r.transform_point3(p));
        quad(
            p,
            [uv(0., 0.), uv(1., 0.), uv(1., 5. / 16.), uv(0., 5. / 16.)],
            r.transform_vector3(Vec3::Z),
        );
    }
}

impl Models {
    pub(crate) fn new(
        d: &wgpu::Device,
        q: &wgpu::Queue,
        geo: &EntityGeoLibrary,
        skins: &SkinSet,
    ) -> Self {
        let (w, h) = (skins.width as f32, skins.height as f32);
        let mut data = Vec::new();
        let mut meshes = BTreeMap::new();
        for def in mesh_defs() {
            let (Some(model), Some(layer)) = (geo.model(def.model), SkinSet::layer(def.skin))
            else {
                continue;
            };
            let texture = &skins.images[layer as usize];
            if texture.width == 0 {
                continue;
            }
            let sx = texture.width as f32 / (model.texture_width.max(1) as f32 * w);
            let sy = texture.height as f32 / (model.texture_height.max(1) as f32 * h);
            let start = data.len() as u32;
            for (id, bone) in model.bones.iter().enumerate() {
                if def.bones.is_some_and(|b| !b.contains(&bone.name.as_str())) {
                    continue;
                }
                for cube in &bone.cubes {
                    if let Some(outer) = def.outer_cube
                        && (cube.size[0] >= 8.) != outer
                    {
                        continue;
                    }
                    let inflate = cube.inflate + bone.inflate + def.inflate;
                    let lo = Vec3::from(cube.origin) - inflate;
                    let size = Vec3::from(cube.size) + 2. * inflate;
                    let rot = cube.rotation.map_or(Mat4::IDENTITY, |r| {
                        pivot_rotation(cube.pivot.unwrap_or(bone.pivot).into(), bedrock_angles(r))
                    });
                    push_box(
                        &mut data,
                        lo,
                        size,
                        rot,
                        &cube.uv,
                        cube.size,
                        cube.mirror.unwrap_or(bone.mirror),
                        [sx, sy],
                        layer,
                        id as u32,
                    );
                }
            }
            meshes.insert(def.key, (start..data.len() as u32, def.model));
        }
        let arrow_start = data.len() as u32;
        arrow_mesh(&mut data, skins);
        let arrow = arrow_start..data.len() as u32;
        let butterfly_wings = std::array::from_fn(|skin| {
            let key = [
                "butterfly_blue_0",
                "butterfly_blue_1",
                "butterfly_orange_0",
                "butterfly_orange_1",
                "butterfly_pink_0",
                "butterfly_pink_1",
                "butterfly_silver_0",
                "butterfly_silver_1",
            ][skin];
            let layer = SkinSet::layer(key).unwrap();
            let image = &skins.images[layer as usize];
            std::array::from_fn(|wing| {
                let start = data.len() as u32;
                let x0 = (wing as f32 - 1.) * 0.5;
                for i in crate::mesh::TRI {
                    let [u, v] = crate::mesh::CORNERS[i];
                    let x = x0 + u as f32 * 0.5;
                    data.push(ModelVertex {
                        pos: [x, 0., v as f32 - 0.5],
                        normal: Vec3::Y.to_array(),
                        uv: [
                            (x + 0.5) * image.width as f32 / w,
                            (1. - v as f32) * image.height as f32 / h,
                        ],
                        layer,
                        bone: 0,
                    });
                }
                start..data.len() as u32
            })
        });
        let mut vertices =
            crate::arena::Stream::new(d, "entity model vertices", wgpu::BufferUsages::VERTEX);
        vertices.write(d, q, &data);
        Self {
            meshes,
            vertices,
            poses: crate::arena::Stream::new(d, "entity bone poses", wgpu::BufferUsages::STORAGE),
            transforms: Vec::new(),
            draws: Vec::new(),
            arrow,
            butterfly_wings,
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn pose(
        &mut self,
        geo: &EntityGeoLibrary,
        name: &str,
        root: Mat4,
        anim: Option<&Anim>,
        light: u8,
        flags: u32,
        overlay: [u8; 4],
        group: Group,
    ) {
        let Some((range, model_id)) = self.meshes.get(name).cloned() else {
            return;
        };
        let Some(model) = geo.model(model_id) else {
            return;
        };
        self.draws
            .push((range, self.transforms.len() as u32, group));
        let pose_flags = [
            FLAG_SKIN | flags | (u32::from(light) << 8),
            u32::from_le_bytes(overlay),
            0,
            0,
        ];
        for bone in &model.bones {
            let mut transform = bone_pose(bone, anim);
            let mut parent = bone.parent.as_deref();
            for _ in 0..model.bones.len() {
                let Some(b) = parent.and_then(|n| model.bone(n)) else {
                    break;
                };
                transform = bone_pose(b, anim) * transform;
                parent = b.parent.as_deref();
            }
            self.transforms.push(BonePose {
                transform: root * transform,
                flags: pose_flags,
            });
        }
    }
    fn single(&mut self, range: Range<u32>, root: Mat4, light: u8, flags: u32, group: Group) {
        if range.is_empty() {
            return;
        }
        self.draws
            .push((range, self.transforms.len() as u32, group));
        self.transforms.push(BonePose {
            transform: root,
            flags: [FLAG_SKIN | flags | (u32::from(light) << 8), 0, 0, 0],
        });
    }
    fn anim_of<K>(e: &EntityRenderState<K>, kind: AnimKind, age: f32) -> Anim {
        Anim {
            head_yaw: (e.head_yaw - e.body_yaw).to_radians(),
            head_pitch: e.head_pitch.to_radians(),
            limb_swing: e.limb_swing,
            limb_amount: e.limb_swing_amount,
            age,
            swing: 0.,
            kind,
        }
    }
    /// Root transform: feet position, `180 - bodyYaw`, 1/16 block per model pixel.
    fn root(p: Vec3, yaw: f32, scale: f32) -> Mat4 {
        Mat4::from_translation(p)
            * Mat4::from_rotation_y(PI - yaw.to_radians())
            * Mat4::from_scale(Vec3::splat(scale / 16.))
    }
    fn hurt_overlay(hurt_ticks: u8) -> [u8; 4] {
        // RenderLiving: red at 0.4 alpha while hurtTime > 0.
        if hurt_ticks > 0 {
            [255, 0, 0, 102]
        } else {
            [0; 4]
        }
    }
    fn mob<K>(
        &mut self,
        geo: &EntityGeoLibrary,
        name: &str,
        e: &EntityRenderState<K>,
        kind: AnimKind,
        sample_light: &impl Fn(Vec3) -> u8,
    ) {
        let p = e.position.as_vec3();
        let light = sample_light(p + Vec3::Y * 0.5);
        let root = Self::root(p, e.body_yaw, 1.);
        let anim = Self::anim_of(e, kind, e.limb_swing);
        let overlay = Self::hurt_overlay(e.hurt_ticks);
        self.pose(
            geo,
            name,
            root,
            Some(&anim),
            light,
            0,
            overlay,
            Group::Opaque,
        );
        if name == "sheep" {
            self.pose(
                geo,
                "sheep.wool",
                root,
                Some(&anim),
                light,
                0,
                overlay,
                Group::Opaque,
            );
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn player(
        &mut self,
        geo: &EntityGeoLibrary,
        p: &PlayerModel,
        root: Mat4,
        light: u8,
        flags: u32,
        group: Group,
    ) {
        let anim = Anim {
            head_yaw: (p.head_yaw - p.body_yaw).to_radians(),
            head_pitch: p.head_pitch.to_radians(),
            limb_swing: p.limb_swing,
            limb_amount: p.limb_swing_amount,
            age: 0.,
            swing: p.swing_progress,
            kind: AnimKind::Biped {
                zombie: false,
                sneaking: p.sneaking,
            },
        };
        let overlay = Self::hurt_overlay(p.hurt_ticks);
        self.pose(
            geo,
            "player",
            root,
            Some(&anim),
            light,
            flags,
            overlay,
            group,
        );
        for (slot, piece) in ["helmet", "chestplate", "leggings", "boots"]
            .into_iter()
            .enumerate()
        {
            if let Some(m) = p.armor[slot] {
                self.pose(
                    geo,
                    &armor_key(m, piece),
                    root,
                    Some(&anim),
                    light,
                    flags,
                    overlay,
                    group,
                );
            }
        }
    }
    fn extra_entity(
        &mut self,
        geo: &EntityGeoLibrary,
        e: &EntityRenderState<ExtraEntity>,
        sample_light: &impl Fn(Vec3) -> u8,
    ) {
        let p = e.position.as_vec3();
        let light = sample_light(p + Vec3::Y * 0.5);
        let overlay = Self::hurt_overlay(e.hurt_ticks);
        let age = e.limb_swing;
        let biped = AnimKind::Biped {
            zombie: false,
            sneaking: false,
        };
        let simple = |s: &mut Self, name: &str, kind| s.mob(geo, name, e, kind, sample_light);
        match &e.kind {
            ExtraEntity::Slime { size, squish } => {
                // MobRendererSlime.preRenderCallback.
                let s = f32::from((*size).max(1));
                let f2 = squish / (s * 0.5 + 1.);
                let f3 = 1. / (f2 + 1.);
                let root = Mat4::from_translation(p)
                    * Mat4::from_rotation_y(PI - e.body_yaw.to_radians())
                    * Mat4::from_scale(Vec3::new(f3 * s, s / f3, f3 * s) / 16.);
                let anim = Anim {
                    kind: AnimKind::Static,
                    ..Default::default()
                };
                self.pose(
                    geo,
                    "slime.inner",
                    root,
                    Some(&anim),
                    light,
                    0,
                    overlay,
                    Group::Opaque,
                );
                self.pose(
                    geo,
                    "slime.outer",
                    root,
                    Some(&anim),
                    light,
                    0,
                    overlay,
                    Group::Translucent,
                );
            }
            ExtraEntity::Spider => simple(self, "spider", AnimKind::Spider),
            ExtraEntity::Squid {
                tentacle_angle,
                body_pitch,
            } => {
                // MobRendererSquid: rotate about the body centre by the swim pitch.
                let root = Mat4::from_translation(p + Vec3::Y * 0.5)
                    * Mat4::from_rotation_y(PI - e.body_yaw.to_radians())
                    * Mat4::from_rotation_x(body_pitch.to_radians())
                    * Mat4::from_translation(Vec3::Y * -1.2)
                    * Mat4::from_scale(Vec3::splat(1. / 16.))
                    * Mat4::from_translation(Vec3::Y * 24.);
                let anim = Anim {
                    kind: AnimKind::Squid {
                        tentacle: *tentacle_angle,
                    },
                    ..Self::anim_of(e, AnimKind::Static, age)
                };
                self.pose(
                    geo,
                    "squid",
                    root,
                    Some(&anim),
                    light,
                    0,
                    overlay,
                    Group::Opaque,
                );
            }
            ExtraEntity::Ghast {
                attacking,
                age_ticks,
            } => {
                // MobRendererGhast scales the 16px body by 4.5.
                let root = Self::root(p + Vec3::Y * 0.5, e.body_yaw, 4.5);
                let anim = Anim {
                    age: *age_ticks,
                    kind: AnimKind::Ghast,
                    ..Default::default()
                };
                let name = if *attacking { "ghast.fire" } else { "ghast" };
                self.pose(
                    geo,
                    name,
                    root,
                    Some(&anim),
                    light,
                    0,
                    overlay,
                    Group::Opaque,
                );
            }
            ExtraEntity::ZombiePigman => simple(
                self,
                "zombie.pig",
                AnimKind::Biped {
                    zombie: true,
                    sneaking: false,
                },
            ),
            ExtraEntity::ArmoredZombie => simple(
                self,
                "zombie.armored",
                AnimKind::Biped {
                    zombie: true,
                    sneaking: false,
                },
            ),
            ExtraEntity::Pigman => simple(self, "pigman", biped),
            ExtraEntity::Scorpion => simple(self, "scorpion", AnimKind::Generic),
            ExtraEntity::Snowman => simple(self, "snowman", biped),
            ExtraEntity::Deer => simple(self, "deer", AnimKind::Generic),
            ExtraEntity::Wolf {
                tamed,
                angry,
                sitting,
                tail_angle,
            } => {
                let name = if *angry {
                    "wolf.angry"
                } else if *tamed {
                    "wolf.tame"
                } else {
                    "wolf"
                };
                simple(
                    self,
                    name,
                    AnimKind::Wolf {
                        sitting: *sitting,
                        tail: *tail_angle,
                    },
                );
            }
            ExtraEntity::Boat => {
                let root = Self::root(p, e.yaw + 90., 1.);
                self.pose(geo, "boat", root, None, light, 0, overlay, Group::Opaque);
            }
            ExtraEntity::Minecart => {
                let root = Self::root(p + Vec3::Y * 0.375, e.yaw + 90., 1.);
                self.pose(
                    geo,
                    "minecart",
                    root,
                    None,
                    light,
                    0,
                    overlay,
                    Group::Opaque,
                );
            }
            ExtraEntity::Butterfly {
                color,
                variant,
                scale,
                wing_phase,
            } => {
                let skin = usize::from((*color).min(3)) * 2 + usize::from(*variant & 1);
                let root = Mat4::from_translation(p + Vec3::Y * 0.25)
                    * Mat4::from_scale(Vec3::splat(*scale))
                    * Mat4::from_rotation_y(e.yaw.to_radians())
                    * Mat4::from_rotation_x(-22.5_f32.to_radians());
                let flap = ((wing_phase.sin() + 1.) * 22.5 + 5.).to_radians();
                for (range, angle) in self.butterfly_wings[skin]
                    .clone()
                    .into_iter()
                    .zip([-flap, flap])
                {
                    self.single(
                        range,
                        root * Mat4::from_rotation_z(angle),
                        light,
                        0,
                        Group::Opaque,
                    );
                }
            }
            ExtraEntity::Arrow { pitch, shake } => {
                let wobble = -(shake * 3.).sin() * shake;
                let root = Mat4::from_translation(p)
                    * Mat4::from_rotation_y((e.yaw - 90.).to_radians())
                    * Mat4::from_rotation_z(pitch.to_radians())
                    * Mat4::from_rotation_x(wobble.to_radians())
                    * Mat4::from_scale(Vec3::splat(0.05625))
                    * Mat4::from_translation(Vec3::new(-4., 0., 0.));
                self.single(self.arrow.clone(), root, light, 0, Group::Opaque);
            }
            ExtraEntity::Player(model) => {
                // EntityRendererPlayer scales the model by 15/16.
                let root = Self::root(p, model.body_yaw, 0.9375);
                self.player(geo, model, root, light, 0, Group::Opaque);
            }
            // Block-based and billboard entities are emitted by the overlay builder.
            ExtraEntity::FireflyCluster { .. }
            | ExtraEntity::FallingBlock { .. }
            | ExtraEntity::PrimedTnt { .. }
            | ExtraEntity::Projectile { .. }
            | ExtraEntity::Painting { .. }
            | ExtraEntity::FishingBobber { .. }
            | ExtraEntity::Cannonball { .. } => {}
        }
    }
    fn tile_entities(
        &mut self,
        geo: &EntityGeoLibrary,
        extra: &RenderExtraState,
        sample_light: &impl Fn(Vec3) -> u8,
        spin: f32,
    ) {
        for te in &extra.tile_entities {
            let base = Vec3::new(te.pos.x as f32, te.pos.y as f32, te.pos.z as f32);
            let light = sample_light(base + 0.5);
            match &te.kind {
                TileEntityKind::Sign { wall, rotation, .. } => {
                    let root = sign_root(base, *wall, *rotation);
                    let name = if *wall { "sign.wall" } else { "sign.post" };
                    let anim = Anim {
                        kind: AnimKind::Static,
                        ..Default::default()
                    };
                    self.pose(
                        geo,
                        name,
                        root,
                        Some(&anim),
                        light,
                        0,
                        [0; 4],
                        Group::Opaque,
                    );
                }
                TileEntityKind::MobSpawner { mob, rotation } => {
                    // TileEntityRendererMobSpawner: 0.4375 scale, -30 deg tilt, spinning.
                    let angle = rotation + spin * 10.;
                    let root = Mat4::from_translation(base + Vec3::new(0.5, 0.4, 0.5))
                        * Mat4::from_rotation_y(angle.to_radians())
                        * Mat4::from_rotation_x((-30f32).to_radians())
                        * Mat4::from_translation(Vec3::Y * -0.4)
                        * Mat4::from_scale(Vec3::splat(0.4375 / 16.));
                    let anim = Anim {
                        kind: AnimKind::Static,
                        ..Default::default()
                    };
                    let name = if self.meshes.contains_key(mob.as_str()) {
                        mob.as_str()
                    } else {
                        "pig"
                    }
                    .to_owned();
                    self.pose(
                        geo,
                        &name,
                        root,
                        Some(&anim),
                        0xff,
                        0,
                        [0; 4],
                        Group::Opaque,
                    );
                }
                TileEntityKind::Chest { .. } | TileEntityKind::Flag { .. } => {}
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        geo: &EntityGeoLibrary,
        frame: &crate::RenderFrameInput,
        d: &crate::FrameDetails,
        extra: &RenderExtraState,
        previews: &[PreviewSpec],
        sample_light: &impl Fn(Vec3) -> u8,
    ) -> bool {
        use bta_world::entities::{EntityKind, HostileKind, MobKind};
        self.draws.clear();
        self.transforms.clear();
        for e in &frame.entities {
            if let EntityKind::Passive(kind) = e.kind {
                let (name, anim) = match kind {
                    MobKind::Pig => ("pig", AnimKind::Generic),
                    MobKind::Sheep => ("sheep", AnimKind::Generic),
                    MobKind::Cow => ("cow", AnimKind::Generic),
                    MobKind::Chicken => ("chicken", AnimKind::Chicken),
                };
                self.mob(geo, name, e, anim, sample_light);
            }
        }
        for e in &d.hostiles {
            let (name, anim) = match e.kind {
                HostileKind::Zombie => (
                    "zombie",
                    AnimKind::Biped {
                        zombie: true,
                        sneaking: false,
                    },
                ),
                HostileKind::Skeleton => (
                    "skeleton",
                    AnimKind::Biped {
                        zombie: false,
                        sneaking: false,
                    },
                ),
                HostileKind::Creeper => ("creeper", AnimKind::Generic),
            };
            self.mob(geo, name, e, anim, sample_light);
        }
        for e in &d.spiders {
            self.mob(geo, "spider", e, AnimKind::Spider, sample_light);
        }
        for e in &extra.entities {
            self.extra_entity(geo, e, sample_light);
        }
        if let Some(p) = &extra.third_person_player {
            let pos = p.position.as_vec3();
            let light = sample_light(pos + Vec3::Y * 0.5);
            let mut root = Self::root(pos, p.body_yaw, 0.9375);
            if p.sneaking {
                root *= Mat4::from_translation(Vec3::Y * -2.);
            }
            self.player(geo, p, root, light, 0, Group::Opaque);
        }
        let spin = (frame.season.time.rem_euclid(360 * 20) as f32 + frame.partial_tick) % 3600.;
        self.tile_entities(geo, extra, sample_light, spin);
        if d.show_hand
            && extra.photo_ortho.is_none()
            && d.held_item_id.is_none()
            && frame.held_layer.is_none()
        {
            let light = sample_light(frame.camera_pos.as_vec3());
            self.pose(
                geo,
                "player.base.steve.arms",
                crate::overlay::hand_pose(d, true),
                None,
                light,
                FLAG_HAND,
                [0; 4],
                Group::Hand,
            );
        }
        let default_player = PlayerModel::default();
        for spec in previews {
            let p = extra.preview_player.as_ref().unwrap_or(&default_player);
            // ScreenInventory.drawPlayerModel: the whole model tilts by
            // `-atan(f6 / 40) * 20` about X, the body yaws by `atan(f5 / 40) * 20` and
            // the head by twice that (Java's radians-times-20 read as degrees). This
            // frame's yaw and head-pitch axes run opposite to GL's, so those signs are
            // flipped (checked against the BtaVisualOracle `flat_inventory` capture).
            let yaw = -(spec.mouse[0] / 40.).atan() * 20.;
            let pitch = (spec.mouse[1] / 40.).atan() * 20.;
            let body_yaw = yaw;
            let tilt = -pitch;
            let model = PlayerModel {
                body_yaw,
                head_yaw: 2. * yaw,
                head_pitch: pitch,
                limb_swing: 0.,
                limb_swing_amount: 0.,
                swing_progress: 0.,
                ..p.clone()
            };
            let root = Mat4::from_translation(Vec3::new(spec.feet[0], spec.feet[1], 0.))
                * Mat4::from_scale(Vec3::new(spec.scale, -spec.scale, spec.scale))
                * Mat4::from_rotation_x(tilt.to_radians())
                * Mat4::from_rotation_y(-body_yaw.to_radians())
                * Mat4::from_scale(Vec3::splat(1. / 16.));
            self.player(geo, &model, root, 0xf0, FLAG_SCREEN | 4, Group::Preview);
        }
        self.poses.write(device, queue, &self.transforms)
    }
    pub(crate) fn draw(
        &self,
        pass: &mut wgpu::RenderPass,
        pipeline: &wgpu::RenderPipeline,
        group: Group,
    ) {
        let mut bound = false;
        for (range, base, g) in &self.draws {
            if *g != group {
                continue;
            }
            if !bound {
                pass.set_pipeline(pipeline);
                pass.set_vertex_buffer(0, self.vertices.buf.slice(..));
                bound = true;
            }
            pass.draw(range.clone(), *base..*base + 1);
        }
    }
    pub(crate) fn has(&self, group: Group) -> bool {
        self.draws.iter().any(|d| d.2 == group)
    }
}

/// Model transform of a sign board (`TileEntityRendererSign`), in 1/16 block units.
pub(crate) fn sign_root(base: Vec3, wall: bool, rotation: u8) -> Mat4 {
    let yaw = if wall {
        match rotation {
            2 => 180.,
            4 => 90.,
            5 => -90.,
            _ => 0.,
        }
    } else {
        f32::from(rotation & 15) * 360. / 16.
    };
    let mut m = Mat4::from_translation(base + Vec3::new(0.5, 0., 0.5))
        * Mat4::from_rotation_y(-yaw.to_radians());
    if wall {
        m *= Mat4::from_translation(Vec3::new(0., -1. / 48., -7. / 16.));
    }
    m * Mat4::from_scale(Vec3::splat(2. / 3. / 16.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mesh_def_has_a_skin() {
        for def in mesh_defs() {
            assert!(SkinSet::layer(def.skin).is_some(), "{} skin", def.key);
        }
        assert_eq!(SkinSet::layer("player"), Some(0));
    }

    #[test]
    fn biped_limbs_swing_in_opposition() {
        let a = Anim {
            limb_swing: 1.,
            limb_amount: 1.,
            kind: AnimKind::Biped {
                zombie: false,
                sneaking: false,
            },
            ..Default::default()
        };
        let (r, _) = bone_angles("rightLeg", Vec3::ZERO, &a);
        let (l, _) = bone_angles("leftLeg", Vec3::ZERO, &a);
        assert!((r.x + l.x).abs() < 1e-6 && r.x.abs() > 0.1);
        let (arm, _) = bone_angles("rightArm", Vec3::ZERO, &a);
        assert!(arm.x * r.x < 0., "arms swing against the same-side leg");
    }
}
