//! Per-frame skeletal animation poses and entity draw group preparation.

use super::*;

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
        AnimKind::Chicken { wing_angle } => match name {
            "leg0" => angles.x += ls.cos() * 1.4 * amount,
            "leg1" => angles.x -= ls.cos() * 1.4 * amount,
            "wing0" => angles.z -= wing_angle,
            "wing1" => angles.z += wing_angle,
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

impl Models {
    pub(super) fn pose(
        &mut self,
        ctx: &crate::FrameCtx<'_>,
        name: &str,
        root: Mat4,
        anim: Option<&Anim>,
        material: PoseMaterial,
    ) {
        let PoseMaterial {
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
            flags: [FLAG_SKIN | flags | (u32::from(light) << 8), 0, 0, 0],
        });
    }
    pub(super) fn anim_of<K>(e: &EntityRenderState<K>, kind: AnimKind, age: f32) -> Anim {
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
    pub(super) fn root(p: Vec3, yaw: f32, scale: f32) -> Mat4 {
        Mat4::from_translation(p)
            * Mat4::from_rotation_y(PI - yaw.to_radians())
            * Mat4::from_scale(Vec3::splat(scale / 16.))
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
        let p = e.position.as_vec3();
        let root = Self::root(p, e.body_yaw, 1.);
        let anim = Self::anim_of(e, kind, e.limb_swing);
        self.pose(ctx, name, root, Some(&anim), material);
        if name == "sheep" {
            self.pose(ctx, "sheep.wool", root, Some(&anim), material);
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
        let material = PoseMaterial {
            light,
            flags,
            overlay: Self::hurt_overlay(p.hurt_ticks),
            group,
        };
        self.pose(ctx, "player", root, Some(&anim), material);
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
mod tests {
    use super::*;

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
