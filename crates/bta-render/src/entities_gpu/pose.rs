//! Per-frame skeletal animation poses and entity draw group preparation.

use super::*;
use bta_world::entities::VehiclePose;

/// `MobGiant.GIANT_SCALE` / `EntityRendererDispatcher`'s `MobRendererGiant(0.5, 6)`.
pub(crate) const GIANT_SCALE: f32 = 6.;

/// MODEL-07: the `preRenderTransform` scale of an appearance's renderer.
pub(crate) fn model_scale(kind: &EntityAppearance) -> f32 {
    match kind {
        EntityAppearance::Giant => GIANT_SCALE,
        // MobRendererDeer.preRenderTransform.
        EntityAppearance::Deer => 1.1,
        _ => 1.,
    }
}

/// The last step of both vehicle renderers: 16 model pixels per block, reflected.
pub(super) const VEHICLE_MODEL: Mat4 = Mat4::from_cols_array(&[
    0.0625, 0., 0., 0., 0., 0.0625, 0., 0., 0., 0., -0.0625, 0., 0., 0., 0., 1.,
]);

/// MODEL-05: the shared frame of `EntityRendererMinecart` and `EntityRendererBoat`.
pub(super) fn vehicle_root(v: &VehiclePose) -> Mat4 {
    Mat4::from_translation(v.position.as_vec3())
        * Mat4::from_rotation_y((180. - v.yaw).to_radians())
        * Mat4::from_rotation_z(-v.pitch.to_radians())
        * Mat4::from_rotation_x(v.rock.to_radians())
}

/// `EntityRendererMinecart`'s frame for the block inside a chest or furnace cart.
pub(crate) fn cart_cargo_root(v: &VehiclePose) -> Mat4 {
    let turn = if v.flipped { 270_f32 } else { 90. };
    vehicle_root(v)
        * Mat4::from_scale(Vec3::splat(0.75))
        * Mat4::from_translation(Vec3::Y * 0.3125)
        * Mat4::from_rotation_y(turn.to_radians())
}

/// `MobRendererBiped.setupAnimations` for one bone, as `BoneTransform` rotation
/// (radians) and position. The other bones inherit through the hierarchy.
fn biped_transform(name: &str, a: &Anim, p: BipedPose) -> (Vec3, Vec3) {
    let ls = a.limb_swing * 0.6662;
    let amount = a.limb_amount;
    let mut rot = Vec3::ZERO;
    let mut pos = Vec3::ZERO;
    let (swing_sin, swing_root) = ((a.swing * PI).sin(), a.swing.sqrt() * 2. * PI);
    // The item hand's side: the torso twists towards it.
    let side = if p.left_handed { -1. } else { 1. };
    let twist = if p.carrying {
        0.
    } else {
        side * swing_root.sin() * 0.2
    };
    match name {
        "rightLeg" | "leftLeg" => {
            let sign = if name == "rightLeg" { 1. } else { -1. };
            rot.x = sign * ls.cos() * 1.4 * amount;
            if p.mounted {
                rot = Vec3::new(-72_f32.to_radians(), sign * 18_f32.to_radians(), 0.);
            }
            if p.sneaking {
                pos.z += 5.;
            }
        }
        "rightArm" | "leftArm" => {
            let sign = if name == "rightArm" { 1. } else { -1. };
            rot.x = if p.carrying {
                (a.limb_swing / 2. * 0.6662).cos() * 2. * amount * 0.125 - 0.65
            } else {
                -sign * ls.cos() * amount
            };
            if p.mounted {
                rot.x -= 36_f32.to_radians();
            }
            let item_hand = sign == side;
            if p.holding && item_hand {
                rot.x = rot.x * 0.5 - 18_f32.to_radians();
            }
            if p.carrying {
                rot.x -= swing_root.sin() * 0.4;
            } else if item_hand {
                let f7 = ((1. - (1. - a.swing).powi(4)) * PI).sin();
                // Java converts the already-radian head pitch to radians again.
                let f8 = -swing_sin * (a.head_pitch.to_radians() - 0.7) * 0.75;
                rot.x -= f7 * 1.2 + f8;
                rot.y += twist * 2.;
                rot.z = -side * swing_sin * 0.4;
            }
            if p.sneaking {
                rot.x -= if p.carrying { 0.6 } else { 0.2 };
            }
            let age = if p.carrying { 180. } else { a.age };
            rot.z += sign * ((age * 0.09).cos() * 0.05 + 0.05);
            rot.x += sign * (age * 0.067).sin() * 0.05;
        }
        "torso" => {
            rot.y = twist;
            if p.sneaking {
                rot.x = 0.5;
                pos.y -= 3.5;
            }
        }
        "waist" if p.sneaking => pos.y -= 2.,
        "head" if p.sneaking => pos.y -= 3.5,
        _ => {}
    }
    (rot, pos)
}

/// Pivot-relative angles and offset of a bone. `StaticEntityModelMojang.boneTransform`
/// negates the X and Z rotations of both the model and its `BoneTransform`, so a Java
/// `(rotX, rotY, rotZ)` is `(-x, y, -z)` here.
fn bone_angles(name: &str, base: Vec3, a: &Anim) -> (Vec3, Vec3) {
    let mut angles = base;
    let mut offset = Vec3::ZERO;
    if a.kind == AnimKind::Static {
        return (angles, offset);
    }
    let ls = a.limb_swing * 0.6662;
    let amount = a.limb_amount;
    if name == "head" && !matches!(a.kind, AnimKind::Ghast | AnimKind::Squid { .. }) {
        angles.y += a.head_yaw;
        if a.kind != AnimKind::Deer {
            angles.x -= a.head_pitch;
        }
    }
    match a.kind {
        AnimKind::Biped(pose) => {
            let (rot, pos) = biped_transform(name, a, pose);
            angles += Vec3::new(-rot.x, rot.y, -rot.z);
            offset += pos;
        }
        AnimKind::Skeleton => {
            let leg = ls.cos() * 1.4 * amount;
            let sway = (a.age * 0.067).sin() * 0.05;
            let roll = (a.age * 0.09).cos() * 0.05 + 0.05;
            match name {
                "rightLeg" => angles.x -= leg,
                "leftLeg" => angles.x += leg,
                "rightArm" => angles += Vec3::new(PI / 2. - sway, -0.1, -roll),
                "leftArm" => angles += Vec3::new(PI / 2. + sway, 0.1, roll),
                _ => {}
            }
        }
        AnimKind::Spider => {
            // MobRendererSpider supplies both the resting spread and walking offsets.
            let idx = name
                .strip_prefix("leg")
                .and_then(|n| n.parse::<usize>().ok());
            if let Some(i @ 0..=7) = idx {
                let pair = i / 2;
                let phase = [0., PI, PI / 2., 3. * PI / 2.][pair];
                let yaw = [45., 22.5, -22.5, -45.][pair] * (PI / 180.);
                let roll = -PI / 4. * [1., 0.74, 0.74, 1.][pair];
                let sign = if i % 2 == 0 { 1. } else { -1. };
                angles.y += sign * (yaw - (ls * 2. + phase).cos() * 0.4 * amount);
                angles.z -= sign * (roll + ((ls + phase).sin() * 0.4).abs() * amount);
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
        AnimKind::Wolf {
            sitting,
            tail,
            shake,
        } => {
            let roll = shake.map_or([0.; 4], |pose| pose.roll);
            angles.z -= match name {
                "head" => roll[0],
                "upperBody" => roll[1],
                "body" => roll[2],
                "tail" => roll[3],
                _ => 0.,
            };
            let leg = ls.cos() * 1.4 * amount;
            match name {
                "leg0" | "leg3" if !sitting => angles.x -= leg,
                "leg1" | "leg2" if !sitting => angles.x += leg,
                "leg0" | "leg1" => {
                    angles.x += PI / 2.;
                    offset += Vec3::new(0., -7., -3.);
                }
                "leg2" | "leg3" => {
                    angles.x += 22.5_f32.to_radians();
                    offset.y -= 1.;
                }
                "upperBody" if sitting => {
                    angles.x += 18_f32.to_radians();
                    offset.y -= 3.;
                }
                "body" if sitting => {
                    angles.x += 33.5_f32.to_radians();
                    offset += Vec3::new(0., -4.5, -2.);
                }
                "tail" => {
                    angles.x -= tail;
                    if !a.rigid_tail {
                        angles.y += leg;
                    }
                    if sitting {
                        offset += Vec3::new(0., -9., -3.);
                    }
                }
                _ => {}
            }
        }
        AnimKind::Chicken { wing_angle } => match name {
            "leg0" => angles.x -= ls.cos() * 1.4 * amount,
            "leg1" => angles.x += ls.cos() * 1.4 * amount,
            "wing0" => angles.z -= wing_angle,
            "wing1" => angles.z += wing_angle,
            _ => {}
        },
        AnimKind::Scorpion => {
            // MobRendererScorpion: each leg pair's spread and its walking yaw.
            let step = |phase: f32| -(ls * 2. + phase).cos() * 0.4 * amount;
            let (yaw, side) = match name {
                "leg0" => (PI / 6. - step(PI), 1.),
                "leg1" => (-PI / 6. + step(0.), -1.),
                "leg2" => (step(PI / 2.), 1.),
                "leg3" => (-step(PI / 2.), -1.),
                "leg4" => (-PI / 6. + step(PI), 1.),
                "leg5" => (PI / 6. - step(0.), -1.),
                _ => return (angles, offset),
            };
            angles.y += yaw;
            angles.z += side * 22.5_f32.to_radians();
        }
        AnimKind::Generic | AnimKind::Creeper { .. } | AnimKind::Deer => {
            let phase = ls.cos() * 1.4 * amount;
            match name {
                "leg0" | "leg3" => angles.x -= phase,
                "leg1" | "leg2" => angles.x += phase,
                // MobRendererDeer bends the neck and only turns the head.
                "neck" if a.kind == AnimKind::Deer => angles.x -= a.head_pitch,
                _ => {}
            }
        }
        AnimKind::Statue {
            angles:
                [
                    left_arm,
                    right_arm,
                    left_leg,
                    right_leg,
                    head_pitch,
                    head_yaw,
                ],
        } => match name {
            "leftArm" => angles.x -= left_arm,
            "rightArm" => angles.x -= right_arm,
            "leftLeg" => angles.x -= left_leg,
            "rightLeg" => angles.x -= right_leg,
            "head" => {
                angles.x -= head_pitch;
                angles.y += head_yaw;
            }
            _ => {}
        },
        AnimKind::Static => {}
    }
    (angles, offset)
}

fn bone_pose(bone: &bta_assets::EntityBone, a: Option<&Anim>) -> Mat4 {
    let base = bedrock_angles(bone.rotation);
    let (angles, offset) = a.map_or((base, Vec3::ZERO), |a| bone_angles(&bone.name, base, a));
    let pose = Mat4::from_translation(offset) * pivot_rotation(bone.pivot.into(), angles);
    match a.map(|a| a.kind) {
        // `BoneTransform.scale` is applied last, about the model origin.
        Some(AnimKind::Creeper { swelling }) if bone.name == "body" => {
            pose * Mat4::from_scale(creeper_scale(swelling))
        }
        _ => pose,
    }
}

/// MODEL-01: `MobRendererCreeper`'s body scale at `MobCreeper.getSwelling`.
fn creeper_scale(swelling: f32) -> Vec3 {
    let wobble = 1. + (swelling * 100.).sin() * swelling * 0.01;
    let g = swelling.clamp(0., 1.).powi(4);
    let side = (1. + g * 0.4) * wobble;
    Vec3::new(side, (1. + g * 0.1) / wobble, side)
}

/// MODEL-01: `MobRendererCreeper.getOverlayColor`, white flashing at every other tenth.
pub(super) fn creeper_flash(swelling: f32) -> [u8; 4] {
    if (swelling * 10.) as i32 % 2 == 0 {
        [0; 4]
    } else {
        [
            255,
            255,
            255,
            ((swelling * 0.2 * 255.) as i32).clamp(0, 255) as u8,
        ]
    }
}

/// One blend equal to blending `under` and then `top` over the same surface.
fn over(under: [u8; 4], top: [u8; 4]) -> [u8; 4] {
    if top[3] == 0 {
        return under;
    }
    if under[3] == 0 {
        return top;
    }
    let (a, b) = (f32::from(under[3]) / 255., f32::from(top[3]) / 255.);
    let alpha = 1. - (1. - a) * (1. - b);
    let mut out = [0; 4];
    for i in 0..3 {
        let c = (f32::from(under[i]) * a * (1. - b) + f32::from(top[i]) * b) / alpha;
        out[i] = c.round() as u8;
    }
    out[3] = (alpha * 255.).round() as u8;
    out
}

fn bone_chain(
    model: &bta_assets::EntityModel,
    bone: &bta_assets::EntityBone,
    anim: Option<&Anim>,
) -> Mat4 {
    let mut transform = bone_pose(bone, anim);
    let mut parent = bone.parent.as_deref();
    for _ in 0..model.bones.len() {
        let Some(b) = parent.and_then(|name| model.bone(name)) else {
            break;
        };
        transform = bone_pose(b, anim) * transform;
        parent = b.parent.as_deref();
    }
    transform
}

pub(crate) fn skeleton_item_pose(
    ctx: &crate::FrameCtx<'_>,
    e: &EntityRenderState<EntityAppearance>,
) -> Option<Mat4> {
    let model = ctx.assets.entity_geo.model("skeleton")?;
    let item = model.bone("rightItem")?;
    let anim = Models::anim_of(e, AnimKind::Skeleton, e.age_ticks);
    let root = Models::mob_root(e);
    // MobRendererBiped attaches the third-person item to the posed rightItem bone.
    Some(
        root * bone_chain(model, item, Some(&anim))
            * Mat4::from_translation(item.pivot.into())
            * item_bone_scale(false),
    )
}

/// The statue renderer poses the model before translating to its rightItem bone.
pub(crate) fn statue_item_attachment(
    assets: &PreparedAssets,
    base: Vec3,
    material: &str,
    facing: u8,
    pose: u8,
) -> Option<Mat4> {
    let model = assets.entity_geo.model(statue_model(material))?;
    let bone = model.bone("rightItem")?;
    let (root, anim) = statue_pose(base, facing, pose);
    Some(
        root * bone_chain(model, bone, Some(&anim))
            * Mat4::from_translation(bone.pivot.into())
            * item_bone_scale(false),
    )
}

fn player_anim(p: &PlayerModel, left_handed: bool) -> Anim {
    Anim {
        head_yaw: (p.head_yaw - p.body_yaw).to_radians(),
        head_pitch: p.head_pitch.to_radians(),
        limb_swing: p.limb_swing,
        limb_amount: p.limb_swing_amount,
        age: p.age_ticks,
        swing: p.swing_progress,
        kind: AnimKind::Biped(BipedPose {
            sneaking: p.sneaking,
            mounted: p.mounted,
            carrying: p.carrying,
            holding: p.holding_item,
            left_handed,
        }),
        ..Default::default()
    }
}

pub(crate) fn player_item_attachment(
    assets: &PreparedAssets,
    player: &PlayerModel,
    left_handed: bool,
) -> Option<Mat4> {
    let model = assets.entity_geo.model("player.base.steve")?;
    let bone = model.bone(if left_handed { "leftItem" } else { "rightItem" })?;
    Some(
        Models::player_root(player.position.as_vec3(), player)
            * bone_chain(model, bone, Some(&player_anim(player, left_handed)))
            * Mat4::from_translation(bone.pivot.into())
            * item_bone_scale(left_handed),
    )
}

/// MODEL-04: `MobRendererPlayer.renderAdditional`'s frame for the block in the arms.
pub(crate) fn carried_block_root(p: &PlayerModel) -> Mat4 {
    let swing = (p.swing_progress.sqrt() * PI * -2.).sin() * 0.4;
    let bob = (p.limb_swing / 3. + PI).cos() / 12. * p.limb_swing_amount + 0.1 - swing / 4.;
    let forward = if p.sneaking { 4. } else { 0. };
    Models::player_root(p.position.as_vec3(), p)
        * Mat4::from_translation(Vec3::new(0., bob * 15.99 + 19.9875, forward))
        * Mat4::from_scale(Vec3::new(-15.99, -15.99, 15.99))
}

fn item_bone_scale(left_handed: bool) -> Mat4 {
    let scale = if left_handed {
        Vec3::new(1., 1., -1.)
    } else {
        Vec3::new(-1., 1., 1.)
    };
    Mat4::from_scale(scale * 15.99)
}

/// MobRendererSpider uses Entity.calcBrightness, before lightmap gamma or smoothing.
fn spider_eye_alpha(light: u8, darkness: u8, nether: bool) -> f32 {
    let sky = if nether {
        0
    } else {
        (light >> 4).saturating_sub(darkness)
    };
    let level = sky.max(light & 15);
    (1. - crate::sky::brightness_ramp_with_min(level, if nether { 0.15 } else { 0.05 })) * 0.5
}

#[cfg(test)]
#[test]
fn entity_pose_transforms_and_limbs() {
    java_pose_matrices();
    {
        use bta_assets::models::ModelDisplayPos;

        let sample = Vec3::new(0.5, -0.5, 0.5);
        for (left, pose, expected) in [
            (
                false,
                ModelDisplayPos {
                    translation: [-3., 7., 5.],
                    rotation: [31., -46., 67.],
                    scale: [1.1, 0.7, 0.3],
                },
                Vec3::new(-1.242_188_2, 8.020_5, 14.763_462),
            ),
            (
                true,
                ModelDisplayPos {
                    translation: [5., 2., -4.],
                    rotation: [-19., 55., 24.],
                    scale: [0.8, 1.35, 0.6],
                },
                Vec3::new(-8.092_926, -8.500_645, -3.786_551),
            ),
        ] {
            let matrix = item_bone_scale(left) * crate::overlay::block_display_matrix(pose, left);
            let actual = matrix.transform_point3(sample);
            assert!(
                actual.abs_diff_eq(expected, 1e-5),
                "{actual:?} != {expected:?}"
            );
        }
    }
    {
        let anim = Anim {
            kind: AnimKind::Wolf {
                sitting: false,
                tail: 0.,
                shake: Some(bta_world::entities::WolfShakePose {
                    roll: [0.1, 0.2, 0.3, 0.4],
                    shading: 0.75,
                }),
            },
            ..Default::default()
        };
        let bones = ["head", "upperBody", "body", "tail", "leg0"];
        let rolls = bones.map(|bone| bone_angles(bone, Vec3::ZERO, &anim).0.z);
        assert_eq!(rolls, [-0.1, -0.2, -0.3, -0.4, 0.]);
    }
    {
        let anim = Anim {
            kind: AnimKind::Spider,
            ..Default::default()
        };
        let (front, _) = bone_angles("leg0", Vec3::ZERO, &anim);
        let (mirror, _) = bone_angles("leg1", Vec3::ZERO, &anim);
        let (rear, _) = bone_angles("leg6", Vec3::ZERO, &anim);
        assert_eq!(front, Vec3::new(0., PI / 4., PI / 4.));
        assert!((Mat4::from_rotation_z(front.z) * Vec3::NEG_X.extend(0.)).y < 0.);
        assert_eq!(mirror, -front);
        assert_eq!(rear, Vec3::new(0., -PI / 4., PI / 4.));
        assert_eq!(spider_eye_alpha(0xf0, 0, false), 0.);
        assert_eq!(spider_eye_alpha(0x0f, 15, false), 0.);
        assert_eq!(spider_eye_alpha(0, 0, false), 0.475);
        assert_eq!(spider_eye_alpha(0xf0, 0, true), 0.425);
        assert_eq!(
            spider_eye_alpha(0xf7, 11, false),
            spider_eye_alpha(7, 0, false)
        );
    }
    {
        // MODEL-07: MobRendererGiant(0.5, 6).
        assert_eq!(model_scale(&EntityAppearance::Giant), 6.);
        assert_eq!(model_scale(&EntityAppearance::ArmoredZombie), 1.);
        assert_eq!(model_scale(&EntityAppearance::Spider), 1.);
    }
    {
        let a = Anim {
            limb_swing: 1.,
            limb_amount: 1.,
            kind: AnimKind::Biped(BipedPose::default()),
            ..Default::default()
        };
        let (r, _) = bone_angles("rightLeg", Vec3::ZERO, &a);
        let (l, _) = bone_angles("leftLeg", Vec3::ZERO, &a);
        assert!((r.x + l.x).abs() < 1e-6 && r.x.abs() > 0.1);
        let (arm, _) = bone_angles("rightArm", Vec3::ZERO, &a);
        assert!(arm.x * r.x < 0., "arms swing against the same-side leg");
    }
}

impl Models {
    pub(super) fn pose(
        &mut self,
        ctx: &crate::FrameCtx<'_>,
        name: &str,
        root: Mat4,
        anim: Option<&Anim>,
        material: PoseMaterial,
    ) {
        self.pose_masked(ctx, name, root, anim, material, &|_| true);
    }
    /// [`Self::pose`] with `BoneTransform.visible`: a hidden bone collapses to a
    /// zero transform, so its triangles degenerate and draw nothing.
    pub(super) fn pose_masked(
        &mut self,
        ctx: &crate::FrameCtx<'_>,
        name: &str,
        root: Mat4,
        anim: Option<&Anim>,
        material: PoseMaterial,
        visible: &dyn Fn(&str) -> bool,
    ) {
        let PoseMaterial {
            tint,
            light,
            flags,
            overlay,
            group,
        } = material;
        let Some((range, model_id)) = self.meshes.get(name).cloned() else {
            return;
        };
        let Some(model) = ctx.assets.entity_geo.model(model_id) else {
            return;
        };
        self.draws
            .push((range, self.transforms.len() as u32, group));
        // MobWolf's last interpolated frame can exceed 1.0. Preserve the
        // float multiplier separately from the normalized sheep tint.
        let shading = match anim.map(|a| a.kind) {
            Some(AnimKind::Spider) if group == Group::SpiderEyes => f32::from_le_bytes(tint),
            Some(AnimKind::Wolf {
                shake: Some(pose), ..
            }) => pose.shading,
            _ => 1.,
        };
        let pose_flags = [
            FLAG_SKIN | flags | (u32::from(light) << 8),
            u32::from_le_bytes(overlay),
            if group == Group::SpiderEyes {
                u32::MAX
            } else {
                u32::from_le_bytes(tint)
            },
            shading.to_bits(),
        ];
        for bone in &model.bones {
            let transform = if visible(&bone.name) {
                root * bone_chain(model, bone, anim)
            } else {
                Mat4::ZERO
            };
            self.transforms.push(BonePose {
                transform,
                flags: pose_flags,
            });
        }
    }
    pub(super) fn single(
        &mut self,
        range: Range<u32>,
        root: Mat4,
        light: u8,
        flags: u32,
        group: Group,
    ) {
        if range.is_empty() {
            return;
        }
        self.draws
            .push((range, self.transforms.len() as u32, group));
        self.transforms.push(BonePose {
            transform: root,
            flags: [
                FLAG_SKIN | flags | (u32::from(light) << 8),
                0,
                u32::MAX,
                1_f32.to_bits(),
            ],
        });
    }
    pub(super) fn anim_of<K>(e: &EntityRenderState<K>, kind: AnimKind, age: f32) -> Anim {
        Anim {
            head_yaw: (e.head_yaw - e.body_yaw).to_radians(),
            head_pitch: e.head_pitch.to_radians(),
            limb_swing: e.limb_swing,
            limb_amount: e.limb_swing_amount,
            age,
            kind,
            ..Default::default()
        }
    }
    /// Root transform: feet position, `180 - bodyYaw`, 1/16 block per model pixel.
    pub(super) fn root(p: Vec3, yaw: f32, scale: f32) -> Mat4 {
        Mat4::from_translation(p)
            * Mat4::from_rotation_y(PI - yaw.to_radians())
            * Mat4::from_scale(Vec3::splat(scale / 16.))
    }
    /// `MobRendererPlayer.preRenderTransform`.
    pub(super) fn player_root(position: Vec3, player: &PlayerModel) -> Mat4 {
        let base = Mat4::from_translation(position);
        let scale = Mat4::from_scale(Vec3::new(1., 1., -1.) / 15.99);
        let posed = if let Some(dir) = player.sleeping {
            // MODEL-03: `func_22052_e`'s head offset and `getBedOrientationInDegrees`.
            let (offset, bed_yaw) = match dir & 3 {
                0 => (Vec3::new(0., 0., -1.8), PI / 2.),
                1 => (Vec3::new(1.8, 0., 0.), 0.),
                2 => (Vec3::new(0., 0., 1.8), 3. * PI / 2.),
                _ => (Vec3::new(-1.8, 0., 0.), PI),
            };
            base * Mat4::from_translation(offset)
                * scale
                * Mat4::from_translation(Vec3::Y * -4.5)
                * Mat4::from_rotation_y(-bed_yaw)
                * Mat4::from_rotation_z(PI / 2.)
                * Mat4::from_rotation_y(3. * PI / 2.)
        } else {
            base * Mat4::from_rotation_y(-player.body_yaw.to_radians()) * scale
        };
        posed * Mat4::from_scale(Vec3::splat(0.9375))
    }
    // MobRenderer.preRenderTransform reflects the model along Z.
    pub(super) fn mob_root(e: &EntityRenderState<EntityAppearance>) -> Mat4 {
        let p = e.position.as_vec3();
        let yaw = e.body_yaw;
        Mat4::from_translation(p)
            * Mat4::from_rotation_y(-yaw.to_radians())
            * Mat4::from_scale(Vec3::new(1., 1., -1.) / 15.99)
            * Self::death_rotation(e)
    }
    /// MobRenderer.preRenderTransform; MobRendererSpider doubles the final angle.
    pub(super) fn death_rotation(e: &EntityRenderState<EntityAppearance>) -> Mat4 {
        let max = if matches!(e.kind, EntityAppearance::Spider) {
            PI
        } else {
            PI * 0.5
        };
        Mat4::from_rotation_z((e.death_time * 0.08).sqrt().min(1.) * max)
    }
    pub(super) fn hurt_overlay(hurt_ticks: u8) -> [u8; 4] {
        // RenderLiving: red at 0.4 alpha while hurtTime > 0.
        if hurt_ticks > 0 {
            [255, 0, 0, 102]
        } else {
            [0; 4]
        }
    }
    pub(super) fn mob(
        &mut self,
        ctx: &crate::FrameCtx<'_>,
        name: &str,
        e: &EntityRenderState<EntityAppearance>,
        kind: AnimKind,
        material: PoseMaterial,
    ) {
        let mut root = Self::mob_root(e);
        // MobRendererGiant.preRenderTransform: scale(6, 6, 6) after the base transform.
        root *= Mat4::from_scale(Vec3::splat(model_scale(&e.kind)));
        if matches!(kind, AnimKind::Chicken { .. }) {
            // The client translates by 0.3 model pixels after scaling the model.
            root *= Mat4::from_translation(Vec3::Y * 0.3);
        }
        let anim = Anim {
            rigid_tail: matches!(e.kind, EntityAppearance::Wolf { angry: true, .. }),
            ..Self::anim_of(e, kind, e.age_ticks)
        };
        self.pose(ctx, name, root, Some(&anim), material);
    }
    pub(super) fn spider(
        &mut self,
        ctx: &crate::FrameCtx<'_>,
        e: &EntityRenderState<EntityAppearance>,
        material: PoseMaterial,
    ) {
        let world = &ctx.frame.world;
        let effects = &ctx.frame.effects;
        let kind = world.source.map(|w| w.generator.world_type);
        let body = self.skin_mesh("spider", e.skin_variant);
        let nether = kind.map_or(
            effects.dimension == crate::Dimension::Nether,
            bta_world::WorldType::is_nether,
        );
        let darkness = effects
            .sky_darkness
            .unwrap_or_else(|| world.season.sky_darkness(world.partial_tick));
        let alpha = spider_eye_alpha(material.light, darkness, nether);
        let base = PoseMaterial {
            overlay: [0; 4],
            ..material
        };
        self.mob(ctx, &body, e, AnimKind::Spider, base);
        if !effects.fullbright && kind != Some(bta_world::WorldType::Debug) && alpha > 0. {
            let eyes = self.skin_mesh("spider_eyes", e.skin_variant);
            let glow = PoseMaterial {
                light: 0xff,
                tint: alpha.to_le_bytes(),
                group: Group::SpiderEyes,
                ..base
            };
            self.mob(ctx, &eyes, e, AnimKind::Spider, glow);
        }
        if material.overlay[3] > 0 {
            // MobRenderer replays both entries in setupModels with COLOR_WORLD,
            // even when the eyes were transparent. Both reference the main model.
            let hurt = PoseMaterial {
                group: Group::Tint,
                ..material
            };
            self.mob(ctx, &body, e, AnimKind::Spider, hurt);
            self.mob(ctx, &body, e, AnimKind::Spider, hurt);
        }
    }
    /// `MobRendererCreeper`: the swelling body, its white fuse flash and the charged
    /// layer (MODEL-01, MODEL-02).
    pub(super) fn creeper(
        &mut self,
        ctx: &crate::FrameCtx<'_>,
        e: &EntityRenderState<EntityAppearance>,
        material: PoseMaterial,
    ) {
        let kind = AnimKind::Creeper {
            swelling: e.swelling,
        };
        let tint = over(material.overlay, creeper_flash(e.swelling));
        if !e.charged {
            let material = PoseMaterial {
                overlay: tint,
                ..material
            };
            self.mob(ctx, "creeper", e, kind, material);
            return;
        }
        // `MobRenderer` draws both layers before it tints the visible surface.
        let plain = PoseMaterial {
            overlay: [0; 4],
            ..material
        };
        self.mob(ctx, "creeper", e, kind, plain);
        let scroll = (e.age_ticks * 0.01).fract();
        let power = PoseMaterial {
            tint: self.power_size.to_le_bytes(),
            overlay: scroll.to_le_bytes(),
            group: Group::Charged,
            ..material
        };
        self.mob(ctx, "creeper.charged", e, kind, power);
        if tint[3] > 0 {
            let tint = PoseMaterial {
                overlay: tint,
                group: Group::Tint,
                ..material
            };
            self.mob(ctx, "creeper", e, kind, tint);
            self.mob(ctx, "creeper.charged", e, kind, tint);
        }
    }
    pub(super) fn sheep(
        &mut self,
        ctx: &crate::FrameCtx<'_>,
        e: &EntityRenderState<EntityAppearance>,
        material: PoseMaterial,
        color: u8,
        sheared: bool,
    ) {
        let root = Self::mob_root(e);
        let anim = Self::anim_of(e, AnimKind::Generic, e.limb_swing);
        self.pose(ctx, "sheep", root, Some(&anim), material);
        let dyed = PoseMaterial {
            tint: self.sheep_colors[usize::from(color & 15)],
            ..material
        };
        self.pose(ctx, "sheep.undercoat", root, Some(&anim), dyed);
        if !sheared {
            self.pose(ctx, "sheep.wool", root, Some(&anim), dyed);
        }
    }
    pub(super) fn player(
        &mut self,
        ctx: &crate::FrameCtx<'_>,
        p: &PlayerModel,
        root: Mat4,
        light: u8,
        flags: u32,
        group: Group,
    ) {
        let anim = player_anim(p, ctx.frame.effects.player_skin.left_handed);
        let material = PoseMaterial {
            tint: [255; 4],
            light,
            flags,
            overlay: Self::hurt_overlay(p.hurt_ticks),
            group,
        };
        let skin = ctx.frame.effects.player_skin;
        self.pose_masked(ctx, "player", root, Some(&anim), material, &|b| {
            skin.bone_visible(b)
        });
        if skin.cape
            && self.meshes.contains_key("player_cape")
            && let Some(model) = ctx.assets.entity_geo.model("player.base.steve")
            && let Some(bone) = model.bone("cape")
        {
            let sway = (f32::from(u8::from(p.sneaking)) * 15.0
                + p.limb_swing_amount.clamp(0.0, 1.0) * (30.0 + 5.0 * p.limb_swing.sin())
                + 5.0)
                .to_radians();
            let attachment = root
                * bone_chain(model, bone, Some(&anim))
                * Mat4::from_translation(Vec3::from(bone.pivot) + Vec3::Z * 2.0);
            self.pose(
                ctx,
                "player_cape",
                attachment * Mat4::from_rotation_x(-sway),
                None,
                material,
            );
        }
        for (slot, piece) in ["helmet", "chestplate", "leggings", "boots"]
            .into_iter()
            .enumerate()
        {
            if let Some(m) = p.armor[slot] {
                self.pose(ctx, &armor_key(m, piece), root, Some(&anim), material);
            }
        }
    }
}

#[cfg(test)]
/// MODEL-01, 03, 08 and 09: every root, bone and limb pose against the matrices the
/// pinned renderers produce (`tools/parity/pose_oracle.py`).
fn java_pose_matrices() {
    let Some(cache) = bta_assets::paths::current_cache_dir(&bta_assets::paths::version_root())
    else {
        return;
    };
    let assets = PreparedAssets::load(&cache).unwrap();
    // TileEntityRendererStatue.renderModel and translateToBone, facing 3.
    let hands = [
        [
            -0.3826835, -0.0, -0.9238794, -0.0, -0.9238794, 0.0, 0.3826835, 0.0, 0.0, 0.9999999,
            0.0, -0.0, 0.2408467, 0.750469, 0.2011939, 1.0,
        ],
        [
            -0.3826835,
            -0.0,
            -0.9238794,
            -0.0,
            0.5437041,
            0.8084964,
            -0.2252097,
            0.0,
            0.7469532,
            -0.5885012,
            -0.3093982,
            -0.0,
            -0.04272833,
            1.845028,
            0.3186545,
            1.0,
        ],
        [
            -0.3826835, -0.0, -0.9238794, -0.0, -0.6759923, 0.6816388, 0.2800052, 0.0, 0.629752,
            0.7316889, -0.2608519, -0.0, -0.1219892, 1.003526, 0.3514855, 1.0,
        ],
    ];
    for material in ["stone", "pigman"] {
        for pose in 0..9 {
            let hand = statue_item_attachment(&assets, Vec3::ZERO, material, 3, pose).unwrap();
            let index = match pose {
                2 | 3 => 1,
                4 => 2,
                _ => 0,
            };
            assert!(
                hand.abs_diff_eq(Mat4::from_cols_array(&hands[index]), 2e-6),
                "{material} {pose}: {hand}"
            );
        }
    }
    let (root, anim) = statue_pose(Vec3::ZERO, 3, 4);
    for (key, limb, expected) in [
        (
            "humanoid.armor.chestplate",
            "rightArm",
            [
                0.02393268,
                0.0,
                0.05777858,
                0.0,
                0.03938412,
                0.04575915,
                -0.01631344,
                0.0,
                0.04227594,
                -0.04262907,
                -0.01751127,
                -0.0,
                0.3803366,
                1.37586,
                0.2111071,
                1.0,
            ],
        ),
        (
            "humanoid.armor.boots",
            "rightLeg",
            [
                0.02393268,
                0.0,
                0.05777858,
                0.0,
                -0.02770053,
                0.05488321,
                0.01147394,
                0.0,
                0.05070547,
                0.02998283,
                -0.0210029,
                -0.0,
                0.4545279,
                0.750469,
                0.3902207,
                1.0,
            ],
        ),
    ] {
        let model = assets.entity_geo.model(key).unwrap();
        let bone = model.bone(limb).unwrap();
        let attachment =
            root * bone_chain(model, bone, Some(&anim)) * Mat4::from_translation(bone.pivot.into());
        assert!(
            attachment.abs_diff_eq(Mat4::from_cols_array(&expected), 2e-6),
            "{key}: {attachment}"
        );
    }
    // The oracle samples at partial tick 0.25.
    let walker = PlayerModel {
        body_yaw: 41.,
        head_yaw: 61.,
        head_pitch: -14.,
        limb_swing: 3.1,
        limb_swing_amount: 0.65,
        age_ticks: 37.25,
        ..Default::default()
    };
    let mut seen = 0;
    for row in include_str!("java_poses.txt").lines() {
        let mut words = row.split(' ');
        let (case, name) = (words.next().unwrap(), words.next().unwrap());
        let want: Vec<f32> = words.map(|w| w.parse().unwrap()).collect();
        if case.starts_with("cart_") {
            // MODEL-05, with `hurtDirection` -1 at partial tick 0.25.
            let rock = |hit: f32, damage: f32| -hit.sin() * hit * damage / 10.;
            let (yaw, pitch, rock) = match case {
                "cart_hit" => (30., 0., rock(8.75, 24.75)),
                "cart_free" => (200., 12., 0.),
                _ => (180., -(0.5_f32.sqrt()).atan() * 73., rock(4.75, 9.75)),
            };
            let want = Mat4::from_cols_slice(&want);
            let pose = VehiclePose {
                position: want.w_axis.truncate().as_dvec3(),
                yaw,
                pitch,
                rock,
                flipped: false,
            };
            let got = vehicle_root(&pose) * VEHICLE_MODEL;
            assert!(got.abs_diff_eq(want, 2e-6), "{case}:\n{got}\n{want}");
            seen += 1;
            continue;
        }
        let mut p = walker.clone();
        let mut left = false;
        let (id, kind) = match case {
            "player_walk" | "player_dead" => ("player", None),
            "player_mounted" => {
                p.mounted = true;
                ("player", None)
            }
            "player_swing" => {
                p.swing_progress = 0.3125;
                ("player", None)
            }
            "player_swing_left_item" => {
                (left, p.holding_item, p.swing_progress) = (true, true, 0.3125);
                ("player", None)
            }
            "player_item" => {
                p.holding_item = true;
                ("player", None)
            }
            "player_sneak" => {
                p.sneaking = true;
                ("player", None)
            }
            "player_carry" => {
                (p.carrying, p.swing_progress) = (true, 0.3125);
                ("player", None)
            }
            "player_carry_sneak" => {
                (p.carrying, p.sneaking) = (true, true);
                ("player", None)
            }
            _ if case.starts_with("player_sleep_") => {
                p.sleeping = Some(case.as_bytes()[13] - b'0');
                ("player", None)
            }
            // Java mobs never swing their arms, so this case has no Rust input.
            "zombie" => continue,
            "skeleton" => ("skeleton", Some(AnimKind::Skeleton)),
            "snowman" => ("humanoid", Some(AnimKind::Skeleton)),
            "creeper" => ("creeper", Some(AnimKind::Creeper { swelling: 0. })),
            "creeper_fuse" => {
                let swelling = 22.25 / 28.;
                ("creeper", Some(AnimKind::Creeper { swelling }))
            }
            "cow" => ("cow", Some(AnimKind::Generic)),
            "chicken" => {
                let wing_angle = (1.2_f32.sin() + 1.) * 0.625;
                ("chicken", Some(AnimKind::Chicken { wing_angle }))
            }
            "wolf" | "wolf_sit" => (
                "wolf",
                Some(AnimKind::Wolf {
                    sitting: case == "wolf_sit",
                    tail: 36_f32.to_radians(),
                    shake: None,
                }),
            ),
            "spider" => ("spider", Some(AnimKind::Spider)),
            "scorpion" => ("scorpion", Some(AnimKind::Scorpion)),
            _ if case.starts_with("slime_") => ("slime", Some(AnimKind::Static)),
            _ => continue,
        };
        let model = assets.entity_geo.model(id).unwrap();
        let mut anim = player_anim(&p, left);
        let mut root = Models::player_root(Vec3::ZERO, &p);
        if let Some(kind) = kind {
            anim.kind = kind;
            root *= Mat4::from_scale(Vec3::splat(1. / 0.9375));
            if id == "chicken" {
                root *= Mat4::from_translation(Vec3::Y * 0.3);
            }
            if let Some((state, size)) = case.strip_prefix("slime_").and_then(|c| c.split_once('_'))
            {
                // `oSquish` to `squish` of a live jump's and landing's second tick.
                let squish = match state {
                    "jump" => 0.6 + (0.36 - 0.6) * 0.25,
                    _ => -0.3 + (-0.18 + 0.3) * 0.25,
                };
                root *= Mat4::from_scale(slime_scale(size.parse().unwrap(), squish));
            }
        }
        if case == "player_dead" {
            continue;
        }
        let bone = model.bone(name).unwrap();
        let got = root * bone_chain(model, bone, Some(&anim));
        let want = Mat4::from_cols_slice(&want);
        assert!(got.abs_diff_eq(want, 2e-5), "{case} {name}:\n{got}\n{want}");
        seen += 1;
    }
    assert!(seen > 250, "{seen}");
}
