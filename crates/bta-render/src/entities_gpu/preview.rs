//! GuidebookPageMob renders an unticked example with partialTicks = 1.
use super::*;
use bta_world::entities::MobSpecies;

impl PreviewSpec {
    pub(crate) fn scissor(&self, (width, height): (u32, u32)) -> Option<[u32; 4]> {
        if self.mob.is_none() {
            return Some([0, 0, width, height]);
        }
        // Page (9, 9, 52, 70) relative to the feet at (34, 76).
        let unit = self.scale / 30.;
        let [x, y] = self.feet;
        let left = (x - 25. * unit) as u32;
        let top = (y - 67. * unit) as u32;
        let right = width.min((x + 27. * unit) as u32);
        let bottom = height.min((y + 3. * unit) as u32);
        (right > left && bottom > top).then(|| [left, top, right - left, bottom - top])
    }
}

impl Models {
    pub(super) fn mob_preview(
        &mut self,
        ctx: &crate::FrameCtx<'_>,
        spec: &PreviewSpec,
        index: usize,
        species: MobSpecies,
        variant: u8,
    ) {
        use MobSpecies::*;
        let yaw = ((spec.mouse[0] / 40.).atan() * 20.).to_radians();
        let pitch = (-(spec.mouse[1] / 40.).atan() * 20.).to_radians();
        // Java's negative X scale and half-turn about Z invert Y. SCREEN uses
        // negative Z towards the viewer, opposite to the Java GUI projection.
        let screen = Mat4::from_translation(Vec3::new(spec.feet[0], spec.feet[1], 0.))
            * Mat4::from_scale(Vec3::new(spec.scale, -spec.scale, -spec.scale))
            * Mat4::from_rotation_x(pitch);
        let mut root =
            screen * Mat4::from_rotation_y(-yaw) * Mat4::from_scale(Vec3::new(1., 1., -1.) / 15.99);
        let material = PoseMaterial {
            tint: [255; 4],
            light: 0xf0,
            flags: FLAG_SCREEN | 4,
            overlay: [0; 4],
            group: Group::Preview(index),
        };
        let (name, kind) = match species {
            Pig => ("pig", AnimKind::Generic),
            Cow => ("cow", AnimKind::Generic),
            Sheep => ("sheep", AnimKind::Generic),
            Deer => {
                root *= Mat4::from_scale(Vec3::splat(pose::model_scale(&EntityAppearance::Deer)));
                ("deer", AnimKind::Deer)
            }
            Chicken => {
                root *= Mat4::from_translation(Vec3::Y * 0.3);
                ("chicken", AnimKind::Chicken { wing_angle: 0. })
            }
            Wolf => (
                "wolf",
                AnimKind::Wolf {
                    sitting: false,
                    tail: 36_f32.to_radians(),
                    shake: None,
                },
            ),
            // These five renderers share the skeleton's arm roll and sway
            // when the unticked example has zero swing progress.
            Zombie => ("zombie", AnimKind::Skeleton),
            ArmoredZombie => ("zombie.armored", AnimKind::Skeleton),
            ZombiePigman => ("zombie.pig", AnimKind::Skeleton),
            Snowman => ("snowman", AnimKind::Skeleton),
            Skeleton => ("skeleton", AnimKind::Skeleton),
            Creeper => ("creeper", AnimKind::Creeper { swelling: 0. }),
            Spider => ("spider", AnimKind::Spider),
            Slime => ("slime.inner", AnimKind::Static),
            Squid => {
                // MobRendererSquid.renderPreview + preRenderTransform.
                root = screen
                    * Mat4::from_translation(Vec3::Y * (1.25 + 0.5))
                    * Mat4::from_rotation_y(PI - yaw)
                    * Mat4::from_scale(Vec3::splat(1. / 15.99));
                ("squid", AnimKind::Squid { tentacle: 0. })
            }
            Ghast => {
                // Uncharged body scales by 4.5 around its authored pivot.
                let Some(body) = ctx
                    .assets
                    .entity_geo
                    .model("ghast")
                    .and_then(|m| m.bone("body"))
                else {
                    return;
                };
                let pivot = Vec3::from(body.pivot);
                root = screen
                    * Mat4::from_translation(Vec3::Y)
                    * Mat4::from_scale(Vec3::splat(0.25))
                    * Mat4::from_rotation_y(-yaw)
                    * Mat4::from_scale(Vec3::new(1., 1., -1.) / 15.99)
                    * Mat4::from_translation(pivot)
                    * Mat4::from_scale(Vec3::splat(4.5))
                    * Mat4::from_translation(-pivot);
                ("ghast", AnimKind::Ghast)
            }
            Butterfly => {
                // MobRendererButterfly.renderPreview uses the default blue
                // color, fixed size and no directional lighting.
                let root = screen
                    * Mat4::from_translation(Vec3::Y * 0.75)
                    * Mat4::from_scale(Vec3::splat(0.5 * 1.25))
                    * Mat4::from_rotation_y(-2. * yaw)
                    * Mat4::from_rotation_x(-22.5_f32.to_radians());
                let flap = ((1_f32.sin() + 1.) * 22.5 + 5.).to_radians();
                for (range, angle) in self.butterfly_wings[usize::from(variant & 1)]
                    .clone()
                    .into_iter()
                    .zip([-flap, flap])
                {
                    self.single(
                        range,
                        root * Mat4::from_rotation_z(angle),
                        material.light,
                        material.flags | 64,
                        material.group,
                    );
                }
                return;
            }
            // Fireflies use ParticleFirefly, and the other two have no page.
            FireflyCluster | Giant | Scorpion => return,
        };
        let anim = Anim {
            kind,
            head_yaw: yaw, // yRot - yBodyRot
            head_pitch: pitch,
            age: 1.,
            ..Default::default()
        };
        let mesh = self.skin_mesh(name, variant);
        self.pose(ctx, &mesh, root, Some(&anim), material);
        if species == Sheep {
            let dyed = PoseMaterial {
                tint: self.sheep_colors[0],
                ..material
            };
            for layer in ["sheep.undercoat", "sheep.wool"] {
                self.pose(ctx, layer, root, Some(&anim), dyed);
            }
        } else if species == Slime {
            self.pose(
                ctx,
                "slime.outer",
                root,
                Some(&anim),
                PoseMaterial {
                    group: Group::PreviewBlend(index),
                    ..material
                },
            );
        }
    }
}

#[test]
fn guidebook_previews_clip_each_page_in_screen_pixels() {
    let mut ui = crate::UiDrawList::new();
    ui.mob_preview(MobSpecies::Pig, 2, [10., 20.], [44.5, 71.5], 2.);
    ui.mob_preview(MobSpecies::Cow, 0, [168., 20.], [44.5, 71.5], 2.);
    let mut specs = ui.previews();
    let pig = specs.next().unwrap();
    assert_eq!(pig.feet, [88., 192.]);
    assert_eq!(pig.mouse, [0., 0.]);
    assert_eq!(pig.scissor((400, 200)), Some([38, 58, 104, 140]));
    let cow = specs.next().unwrap();
    assert_eq!(cow.scissor((400, 150)), Some([354, 58, 46, 92]));
    assert_eq!(cow.scissor((300, 150)), None);
}
