//! Entity geometry baking, skin atlas mapping, and mesh range builders.

use super::*;

/// Box UVs are unfolded in source texels. The top and bottom lie above the four sides.
fn face_uv(uv: &CubeUv, size: [f32; 3], dir: usize, mirror: bool) -> Option<[[f32; 2]; 4]> {
    let [w, h, d] = size;
    let face = if mirror && dir >= 4 { 9 - dir } else { dir };
    let (u, v, du, dv) = match uv {
        CubeUv::Box([u, v]) => {
            let [x, y, s, t] = [
                [d + w, d, w, -d],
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
            v + dv * (if dir == 0 { y } else { 1 - y }) as f32,
        ]
    }))
}
#[derive(Clone)]
struct MeshDef {
    key: String,
    model: &'static str,
    skin: String,
    bones: Option<&'static [&'static str]>,
    /// Keep cubes with this edge length only (`Some(true)`) or drop them (`Some(false)`).
    outer_cube: Option<bool>,
    inflate: f32,
}

fn mesh_defs() -> Vec<MeshDef> {
    let def = |key: &str, model: &'static str, skin: &str| MeshDef {
        key: key.into(),
        model,
        skin: skin.into(),
        bones: None,
        outer_cube: None,
        inflate: 0.,
    };
    let mut v = vec![
        def("pig", "pig", "pig"),
        def("sheep", "sheep.sheared", "sheep"),
        def("sheep.undercoat", "sheep.sheared", "sheep_wool"),
        def("sheep.wool", "sheep.wool", "sheep_wool"),
        def("cow", "cow", "cow"),
        def("chicken", "chicken", "chicken"),
        def("zombie", "zombie", "zombie"),
        def("skeleton", "skeleton", "skeleton"),
        def("creeper", "creeper", "creeper"),
        def("creeper.charged", "creeper.charged", "creeper_charged"),
        def("spider", "spider", "spider"),
        def("spider_eyes", "spider", "spider_eyes"),
        MeshDef {
            bones: Some(&["leftArm", "leftSleeve"]),
            ..def("map.left_arm", "player.base.steve.arms", "player")
        },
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
        def("player_cape", "player.cape", "player_cape"),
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
        // `models.json` `minecraft:wolf` armor: `geometry.wolf` with inflation 0.5.
        MeshDef {
            inflate: 0.5,
            ..def("wolf.armor.cloth", "wolf", "wolf_armor_cloth")
        },
        MeshDef {
            inflate: 0.5,
            ..def("wolf.armor.chain", "wolf", "wolf_armor_chain")
        },
        MeshDef {
            inflate: 0.5,
            ..def("wolf.armor.iron", "wolf", "wolf_armor_iron")
        },
        MeshDef {
            inflate: 0.5,
            ..def("wolf.armor.gold", "wolf", "wolf_armor_gold")
        },
        MeshDef {
            inflate: 0.5,
            ..def("wolf.armor.diamond", "wolf", "wolf_armor_diamond")
        },
        MeshDef {
            inflate: 0.5,
            ..def("wolf.armor.steel", "wolf", "wolf_armor_steel")
        },
        def("zombie.pig", "zombie.pig", "pigzombie"),
        def("zombie.armored", "zombie", "zombie_armored"),
        def("pigman", "pigman", "pigman"),
        def("scorpion", "scorpion", "scorpion"),
        def("snowman", "humanoid", "snowman"),
        def("deer", "deer", "deer"),
        def("boat", "boat", "boat"),
        def("minecart", "minecart", "minecart"),
        def("cannonball", "cannonball", "cannonball"),
        def("sign.post", "sign.post", "sign"),
        def("sign.wall", "sign.wall", "sign"),
    ];
    for model in ["sign.post", "sign.wall"] {
        v.extend(
            bta_assets::SIGN_BOARD_COLORS
                .map(|color| def(&format!("{model}#{color}"), model, &format!("sign_{color}"))),
        );
    }
    v.extend(SKINS.iter().filter_map(|&(key, _)| {
        let material = key.strip_prefix("statue_")?;
        let model = statue_model(material);
        Some(def(key, model, key))
    }));
    for &(key, _, count) in SKIN_VARIANTS {
        let Some(base) = v.iter().find(|d| d.key == key).cloned() else {
            continue;
        };
        v.extend((1..count).map(|n| MeshDef {
            key: format!("{key}#{n}"),
            skin: format!("{key}_{n}"),
            ..base.clone()
        }));
    }
    // The two quivers and skates use the slot geometry with their own skins.
    for (m, piece, model) in [
        (
            ArmorMaterial::Quiver,
            "chestplate",
            "humanoid.armor.chestplate",
        ),
        (
            ArmorMaterial::GoldenQuiver,
            "chestplate",
            "humanoid.armor.chestplate",
        ),
        (ArmorMaterial::IceSkates, "boots", "humanoid.armor.boots"),
    ] {
        let skin = format!("armor_{}", m.texture_stem());
        v.push(MeshDef {
            inflate: 1.,
            ..def(&armor_key(m, piece), model, &skin)
        });
    }
    for m in ArmorMaterial::STANDARD {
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
struct BoxPrimitive<'a> {
    lo: Vec3,
    size: Vec3,
    world: Mat4,
    uv: &'a CubeUv,
    tex_size: [f32; 3],
    mirror: bool,
    scale: [f32; 2],
}
fn push_box(data: &mut Vec<ModelVertex>, cuboid: BoxPrimitive<'_>, layer: u32, bone: u32) {
    let BoxPrimitive {
        lo,
        size,
        world,
        uv,
        tex_size,
        mirror,
        scale,
    } = cuboid;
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
        // StaticEntityModelMojang.renderBone winds inward in model space.
        // The reflected entity root (including VEHICLE_MODEL) reverses it.
        let corners = [
            [3, 2, 1, 0],
            [3, 0, 1, 2],
            [0, 1, 2, 3],
            [0, 3, 2, 1],
            [1, 0, 3, 2],
            [1, 2, 3, 0],
        ][dir];
        for i in crate::mesh::TRI.map(|i| corners[i]) {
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

/// `EntityRendererArrow`: two crossed shaft quads plus the end cap.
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
    let tail = [
        Vec3::new(-7., -2., -2.),
        Vec3::new(-7., -2., 2.),
        Vec3::new(-7., 2., 2.),
        Vec3::new(-7., 2., -2.),
    ];
    let tail_uv = [uv(0., b0), uv(5. / 16., b0), uv(5. / 16., b1), uv(0., b1)];
    // `EntityRendererArrow` calls `setNormal(0, 1, 0)` once and never changes it.
    // The pose matrix omits the renderer's `rotateX(45°)`, so bake that roll into
    // the shared model-space up normal. Geometric face normals shade the shaft
    // at 0.5 while Java stays fully lit on a ground-level arrow.
    let normal = Mat4::from_rotation_x(PI / 4.).transform_vector3(Vec3::Y);
    // The entity pass draws both sides. Duplicate faces compete for depth.
    quad(tail, tail_uv, normal);
    for j in 0..2 {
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
            normal,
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
            let (Some(model), Some(layer)) = (geo.model(def.model), SkinSet::layer(&def.skin))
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
                        BoxPrimitive {
                            lo,
                            size,
                            world: rot,
                            uv: &cube.uv,
                            tex_size: cube.size,
                            mirror: cube.mirror.unwrap_or(bone.mirror),
                            scale: [sx, sy],
                        },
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
            sheep_colors: skins.sheep_colors,
            power_size: SkinSet::layer("creeper_charged").map_or(0, |layer| {
                let image = &skins.images[layer as usize];
                image.width | image.height << 16
            }),
            meshes,
            vertices,
            poses: crate::arena::Stream::new(d, "entity bone poses", wgpu::BufferUsages::STORAGE),
            transforms: Vec::new(),
            draws: Vec::new(),
            arrow,
            butterfly_wings,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entity_mesh_defs_and_arrows() {
        // The smooth board face (model -Z) must face the text at every yaw.
        for rotation in 0..16 {
            let model = sign_model_root(Vec3::ZERO, false, rotation);
            let text = sign_root(Vec3::ZERO, false, rotation);
            let face = model.transform_point3(Vec3::new(0., 20., -1.));
            assert!(face.abs_diff_eq(text.transform_point3(Vec3::new(0., 20., 1.)), 1e-6));
            assert!((model.transform_vector3(Vec3::X * 2.).length() - 1. / 12.).abs() < 1e-6);
        }
        for (rotation, offset) in [
            (0, -Vec3::X),
            (2, Vec3::Z),
            (3, -Vec3::Z),
            (4, Vec3::X),
            (5, -Vec3::X),
        ] {
            let origin = sign_root(Vec3::ZERO, true, rotation).transform_point3(Vec3::ZERO);
            assert!(origin.abs_diff_eq(Vec3::new(0.5, 0., 0.5) + offset * (11. / 24.), 1e-6));
        }
        // The minecart wall and floor use separate strips of cart.png.
        for (size, uv, inner, outer) in [
            ([16., 8., 2.], [0., 0.], [2., 10.], [20., 10.]),
            ([20., 16., 2.], [0., 10.], [2., 28.], [24., 28.]),
        ] {
            let mut vertices = Vec::new();
            push_box(
                &mut vertices,
                BoxPrimitive {
                    lo: Vec3::ZERO,
                    size: size.into(),
                    world: Mat4::IDENTITY,
                    uv: &CubeUv::Box(uv),
                    tex_size: size,
                    mirror: false,
                    scale: [1.; 2],
                },
                SkinSet::layer("minecart").unwrap(),
                0,
            );
            assert_eq!(vertices.len(), 36);
            assert_eq!(vertices[6].uv, [2., uv[1]]);
            assert_eq!(vertices[7].uv, [2., uv[1] + 2.]);
            assert_eq!(vertices[12].uv, inner);
            assert_eq!(vertices[22].uv, outer);
            for tri in vertices.as_chunks::<3>().0 {
                let point = |i: usize| VEHICLE_MODEL.transform_point3(tri[i].pos.into());
                let normal = VEHICLE_MODEL.transform_vector3(tri[0].normal.into());
                assert!((point(1) - point(0)).cross(point(2) - point(0)).dot(normal) > 0.);
            }
        }
        {
            let layer = SkinSet::layer("arrows").unwrap() as usize;
            let mut images = vec![RgbaImage::default(); layer + 1];
            images[layer] = RgbaImage {
                width: 16,
                height: 32,
                rgba: vec![255; 16 * 32 * 4],
            };
            let skins = SkinSet {
                images,
                sheep_colors: [[255; 4]; 16],
                width: 16,
                height: 32,
            };
            let mut vertices = Vec::new();
            arrow_mesh(&mut vertices, &skins);
            assert_eq!(vertices.len(), 3 * crate::mesh::TRI.len());
            // Java `EntityRendererArrow.setNormal(0, 1, 0)` after `rotateX(45°)`.
            let expected = Mat4::from_rotation_x(PI / 4.).transform_vector3(Vec3::Y);
            for vertex in &vertices {
                assert!(Vec3::from(vertex.normal).abs_diff_eq(expected, 1e-6));
            }
            let key = Vec3::new(0.2, 1., -0.7).normalize();
            let fill = Vec3::new(-0.2, 1., 0.7).normalize();
            let shade = |n: Vec3| (0.5 + 0.5 * (n.dot(key).max(0.) + n.dot(fill).max(0.))).min(1.);
            // Ground-level arrow: yaw/pitch leave the rolled up-normal fully lit.
            let pose = Mat4::from_rotation_y((-90_f32).to_radians());
            assert!((shade(pose.transform_vector3(expected).normalize()) - 1.).abs() < 1e-5);
        }
        {
            for def in mesh_defs() {
                assert!(SkinSet::layer(&def.skin).is_some(), "{} skin", def.key);
            }
            let defs = mesh_defs();
            let right = defs
                .iter()
                .find(|d| d.key == "player.base.steve.arms")
                .unwrap();
            let left = defs.iter().find(|d| d.key == "map.left_arm").unwrap();
            assert_eq!(right.bones, Some(&["rightArm", "rightSleeve"][..]));
            assert_eq!(left.bones, Some(&["leftArm", "leftSleeve"][..]));
            assert!(SkinSet::layer("cannonball").is_some());
            let cannon = mesh_defs()
                .into_iter()
                .find(|d| d.key == "cannonball")
                .unwrap();
            assert_eq!(
                (cannon.model, cannon.skin.as_str()),
                ("cannonball", "cannonball")
            );
            assert_eq!(
                SKINS.iter().find(|(k, _)| *k == "cannonball").unwrap().1,
                "entity/cannonball.png"
            );
            assert_eq!(SkinSet::layer("player"), Some(0));
            assert_eq!(SkinSet::layer("pig_1"), Some(SKINS.len() as u32));
            assert_eq!(
                SkinSet::layer("chicken_3").map(|l| l as usize),
                Some(SKINS.len() + 4 + 3 + 2)
            );
            assert_eq!(SkinSet::layer("chicken_4"), None);
            let defs = mesh_defs();
            for (key, model, skin) in [
                (
                    "armor.quiver.chestplate",
                    "humanoid.armor.chestplate",
                    "armor_quiver",
                ),
                (
                    "armor.quiver_golden.chestplate",
                    "humanoid.armor.chestplate",
                    "armor_quiver_golden",
                ),
                ("armor.skates.boots", "humanoid.armor.boots", "armor_skates"),
            ] {
                let gear = defs.iter().find(|d| d.key == key).unwrap();
                assert_eq!(
                    (gear.model, gear.skin.as_str(), gear.inflate),
                    (model, skin, 1.)
                );
            }
            for m in ArmorMaterial::STANDARD {
                let stem = m.texture_stem();
                let gear = defs
                    .iter()
                    .find(|d| d.key == format!("wolf.armor.{stem}"))
                    .unwrap();
                assert_eq!(
                    (gear.model, gear.skin.as_str(), gear.inflate),
                    ("wolf", format!("wolf_armor_{stem}").as_str(), 0.5)
                );
                let layer = SkinSet::layer(&gear.skin).unwrap() as usize;
                assert_eq!(SKINS[layer].1, format!("armor/wolf/{stem}.png"));
            }
            for n in 0..4 {
                let suffix = if n == 0 {
                    String::new()
                } else {
                    format!("#{n}")
                };
                let eye = defs
                    .iter()
                    .find(|d| d.key == format!("spider_eyes{suffix}"))
                    .unwrap();
                assert_eq!(eye.model, "spider");
                let layer = SkinSet::layer(&eye.skin).unwrap() as usize;
                let path = if layer < SKINS.len() {
                    SKINS[layer].1.to_owned()
                } else {
                    variant_skins().nth(layer - SKINS.len()).unwrap().1
                };
                assert_eq!(path, format!("entity/spider/eyes/{n}.png"));
            }
        }
    }
}
