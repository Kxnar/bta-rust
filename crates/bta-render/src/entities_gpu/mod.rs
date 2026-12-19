//! Pose the prepared Bedrock geometry in its authored pixel coordinates.
//!
//! Every BTA 8.0.1 `.geo.json` model shares one vertex buffer and one skin
//! texture array. A frame writes one [`BonePose`] per bone per instance, so an
//! entity costs a single draw call regardless of its bone count.
mod models;
mod pose;
mod preview;
use crate::{
    effects::{ArmorMaterial, EntityAppearance, FrameEffects, PlayerModel, TileEntityKind},
    mesh::{AXES, CORNERS},
};
use bta_assets::{CubeUv, EntityGeoLibrary, PreparedAssets, RgbaImage};
use bta_world::entities::EntityRenderState;
use glam::{Mat4, Vec3};
pub(crate) use pose::{
    GIANT_SCALE, carried_block_root, cart_cargo_root, player_item_attachment, skeleton_item_pose,
    statue_item_attachment,
};
use pose::{VEHICLE_MODEL, vehicle_root};
use std::{collections::BTreeMap, f32::consts::PI, ops::Range};

pub(crate) fn pivot_rotation(p: Vec3, angles: Vec3) -> Mat4 {
    Mat4::from_translation(p)
        * Mat4::from_euler(glam::EulerRot::ZYX, angles.z, angles.y, angles.x)
        * Mat4::from_translation(-p)
}
// Bedrock authors rotations in a left-handed coordinate system; `boneTransform` and
// `addRotatedVertex` negate X and Z.
fn bedrock_angles(r: [f32; 3]) -> Vec3 {
    Vec3::new(-r[0].to_radians(), r[1].to_radians(), -r[2].to_radians())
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
    ("spider_eyes", "entity/spider/eyes/0.png"),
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
    ("statue_stone", "entity/statue/stone.png"),
    ("statue_basalt", "entity/statue/basalt.png"),
    ("statue_limestone", "entity/statue/limestone.png"),
    ("statue_granite", "entity/statue/granite.png"),
    ("statue_marble", "entity/statue/marble.png"),
    ("statue_pigman", "entity/statue/pigman.png"),
    ("statue_slate", "entity/statue/slate.png"),
    ("statue_permafrost", "entity/statue/permafrost.png"),
    ("statue_netherrack", "entity/statue/netherrack.png"),
    ("statue_gloomstone", "entity/statue/gloomstone.png"),
    ("arrows", "entity/arrows.png"),
    ("cannonball", "entity/cannonball.png"),
    ("armor_quiver", "armor/quiver.png"),
    ("armor_quiver_golden", "armor/quiver_golden.png"),
    ("armor_skates", "armor/skates.png"),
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
    // Local/asset-pack equivalent of the separate cape image used by the Java
    // player renderer. No cape layer is built when the source is absent.
    ("player_cape", "entity/char/cape.png"),
    ("creeper_charged", "armor/power.png"),
    ("wolf_armor_cloth", "armor/wolf/cloth.png"),
    ("wolf_armor_chain", "armor/wolf/chain.png"),
    ("wolf_armor_iron", "armor/wolf/iron.png"),
    ("wolf_armor_gold", "armor/wolf/gold.png"),
    ("wolf_armor_diamond", "armor/wolf/diamond.png"),
    ("wolf_armor_steel", "armor/wolf/steel.png"),
];

/// Mob skins with extra `variants.json` textures: mesh/skin key, texture folder below
/// `entity/` and the BTA 8.0.1 `"skins"` count. Variant `n > 0` adds skin `<key>_<n>`
/// (`entity/<dir>/<n>.png`) and mesh `<key>#<n>`; `Mob.getTextureReference` picks
/// `SkinVariant % skins`.
pub(crate) const SKIN_VARIANTS: &[(&str, &str, u8)] = &[
    ("pig", "pig", 5),
    ("cow", "cow", 4),
    ("chicken", "chicken", 4),
    ("zombie", "zombie", 16),
    ("skeleton", "skeleton", 5),
    ("spider", "spider", 4),
    ("spider_eyes", "spider/eyes", 4),
    ("squid", "squid", 4),
    ("snowman", "snowman", 5),
    ("deer", "deer", 3),
];

/// Every extra variant skin as (skin key, texture path), in layer order after [`SKINS`].
fn variant_skins() -> impl Iterator<Item = (String, String)> {
    SKIN_VARIANTS
        .iter()
        .flat_map(|&(key, dir, count)| {
            (1..count).map(move |n| (format!("{key}_{n}"), format!("entity/{dir}/{n}.png")))
        })
        .chain(
            bta_assets::SIGN_BOARD_COLORS
                .map(|color| (format!("sign_{color}"), format!("entity/sign/{color}.png"))),
        )
}

/// Entity skins, loaded once and shared by the texture array and the UV scale.
pub(crate) struct SkinSet {
    pub(crate) images: Vec<RgbaImage>,
    sheep_colors: [[u8; 4]; 16],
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
            .chain(variant_skins().map(|(_, path)| assets.load_texture(&path).unwrap_or_default()))
            .collect();
        let width = images.iter().map(|i| i.width).max().unwrap_or(1).max(1);
        let height = images.iter().map(|i| i.height).max().unwrap_or(1).max(1);
        let sheep_colors = assets
            .color_palette("misc/colors_sheep.png")
            .unwrap_or([[255; 4]; 16]);
        Self {
            sheep_colors,
            images,
            width,
            height,
        }
    }
    pub(crate) fn layer(key: &str) -> Option<u32> {
        SKINS
            .iter()
            .position(|(k, _)| *k == key)
            .or_else(|| {
                variant_skins()
                    .position(|(k, _)| k == key)
                    .map(|i| SKINS.len() + i)
            })
            .map(|i| i as u32)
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
    /// Angry wolves hold their tail still.
    rigid_tail: bool,
    kind: AnimKind,
}
#[derive(Clone, Copy, Default, PartialEq)]
enum AnimKind {
    #[default]
    Generic,
    /// `MobRendererBiped`: players and humans.
    Biped(BipedPose),
    /// The arms-forward bipeds: zombies, skeletons and snowmen.
    Skeleton,
    /// `MobCreeper.getSwelling`.
    Creeper {
        swelling: f32,
    },
    Deer,
    Scorpion,
    Spider,
    Squid {
        tentacle: f32,
    },
    Ghast,
    Wolf {
        sitting: bool,
        tail: f32,
        shake: Option<bta_world::entities::WolfShakePose>,
    },
    Chicken {
        wing_angle: f32,
    },
    Statue {
        angles: [f32; 6],
    },
    Static,
}

/// The conditions `MobRendererBiped.setupAnimations` branches on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct BipedPose {
    sneaking: bool,
    mounted: bool,
    carrying: bool,
    holding: bool,
    left_handed: bool,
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
    /// z: RGBA8 skin tint. w: raw f32 bits of the skin brightness multiplier.
    flags: [u32; 4],
}

#[derive(Clone, Copy)]
struct PoseMaterial {
    tint: [u8; 4],
    light: u8,
    flags: u32,
    overlay: [u8; 4],
    group: Group,
}

/// Which pass draws an instance.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Group {
    Opaque,
    /// Closed boxes rendered with Java's back-face culling enabled.
    OpaqueCulled,
    /// `MobRendererCreeper`'s additive power layer.
    Charged,
    SpiderEyes,
    /// `MobRenderer`'s tint over layered models, at equal depth.
    Tint,
    /// Slimes, blended before water and ground shadows.
    Translucent,
    Hand,
    Preview(usize),
    PreviewBlend(usize),
}

/// Preview placement in GUI pixels (feet position and pixels per block).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PreviewSpec {
    pub(crate) mob: Option<(bta_world::entities::MobSpecies, u8)>,
    pub(crate) feet: [f32; 2],
    pub(crate) scale: f32,
    pub(crate) mouse: [f32; 2],
}

const FLAG_SKIN: u32 = 2;
const FLAG_HAND: u32 = 1;
/// Pose transforms map straight to GUI pixels (inventory preview).
const FLAG_SCREEN: u32 = 32;

/// `Entity.getLightIndex`.
pub(crate) fn entity_light(
    ctx: &crate::FrameCtx<'_>,
    e: &EntityRenderState<EntityAppearance>,
    sample_light: &impl Fn(Vec3) -> u8,
) -> u8 {
    ctx.frame.world.source.map_or_else(
        || sample_light(e.light_sample.as_vec3()),
        |world| world.entity_light(bta_world::BlockPos::from_coords(e.light_sample.to_array())),
    )
}

fn statue_model(material: &str) -> &'static str {
    if material == "pigman" {
        "pigman"
    } else {
        "player.base.steve"
    }
}

fn statue_pose(base: Vec3, facing: u8, pose: u8) -> (Mat4, Anim) {
    let root = Mat4::from_translation(base + Vec3::new(0.5, 0., 0.5))
        * Mat4::from_rotation_y(-f32::from(facing) * std::f32::consts::TAU / 16.)
        * Mat4::from_scale(Vec3::new(0.062539086, 0.062539086, -0.062539086));
    let anim = Anim {
        kind: AnimKind::Statue {
            angles: statue_angles(pose),
        },
        ..Default::default()
    };
    (root, anim)
}

fn armor_key(m: ArmorMaterial, piece: &str) -> String {
    format!("armor.{}.{piece}", m.texture_stem())
}

fn wolf_armor_mesh(m: ArmorMaterial) -> Option<&'static str> {
    Some(match m {
        ArmorMaterial::Leather => "wolf.armor.cloth",
        ArmorMaterial::Chain => "wolf.armor.chain",
        ArmorMaterial::Iron => "wolf.armor.iron",
        ArmorMaterial::Gold => "wolf.armor.gold",
        ArmorMaterial::Diamond => "wolf.armor.diamond",
        ArmorMaterial::Steel => "wolf.armor.steel",
        ArmorMaterial::Quiver | ArmorMaterial::GoldenQuiver | ArmorMaterial::IceSkates => {
            return None;
        }
    })
}

pub(crate) struct Models {
    sheep_colors: [[u8; 4]; 16],
    meshes: BTreeMap<String, (Range<u32>, &'static str)>,
    vertices: crate::arena::Stream,
    pub(crate) poses: crate::arena::Stream,
    transforms: Vec<BonePose>,
    draws: Vec<(Range<u32>, u32, Group)>,
    /// `armor/power.png` size, packed as `width | height << 16`.
    power_size: u32,
    arrow: Range<u32>,
    butterfly_wings: [[Range<u32>; 2]; 8],
}

impl Models {
    /// The mesh drawing `name` with skin `SkinVariant % skins` (`Mob.getEntityTexture`).
    fn skin_mesh(&self, name: &str, variant: u8) -> String {
        if let Some(&(_, _, count)) = SKIN_VARIANTS.iter().find(|(k, _, _)| *k == name) {
            let n = variant % count;
            let key = format!("{name}#{n}");
            if n > 0 && self.meshes.contains_key(&key) {
                return key;
            }
        }
        name.to_owned()
    }
    fn entity(
        &mut self,
        ctx: &crate::FrameCtx<'_>,
        e: &EntityRenderState<EntityAppearance>,
        sample_light: &impl Fn(Vec3) -> u8,
    ) {
        let p = e.position.as_vec3();
        let light = entity_light(ctx, e, sample_light);
        let material = PoseMaterial {
            tint: [255; 4],
            light,
            flags: 0,
            overlay: Self::hurt_overlay(e.hurt_ticks.max(u8::from(e.death_time > 0.))),
            group: Group::Opaque,
        };
        let age = e.limb_swing;
        let biped = AnimKind::Biped(BipedPose::default());
        let simple = |s: &mut Self, name: &str, kind| {
            let name = s.skin_mesh(name, e.skin_variant);
            s.mob(ctx, &name, e, kind, material);
        };
        use bta_world::entities::{HostileKind, MobKind};
        match &e.kind {
            EntityAppearance::Dropped(_) => {}
            EntityAppearance::Passive(kind) => {
                let (name, anim) = match kind {
                    MobKind::Pig => ("pig", AnimKind::Generic),
                    MobKind::Sheep => ("sheep", AnimKind::Generic),
                    MobKind::Cow => ("cow", AnimKind::Generic),
                    MobKind::Chicken => {
                        let [phase, strength] = e.chicken_flap;
                        (
                            "chicken",
                            AnimKind::Chicken {
                                wing_angle: (phase.sin() + 1.) * strength,
                            },
                        )
                    }
                };
                if *kind == MobKind::Sheep {
                    self.sheep(ctx, e, material, 0, false);
                } else {
                    simple(self, name, anim);
                }
            }
            EntityAppearance::Sheep { color, sheared } => {
                self.sheep(ctx, e, material, *color, *sheared);
            }
            EntityAppearance::Hostile(kind) => {
                let (name, anim) = match kind {
                    HostileKind::Zombie => ("zombie", AnimKind::Skeleton),
                    HostileKind::Skeleton => ("skeleton", AnimKind::Skeleton),
                    HostileKind::Creeper => {
                        self.creeper(ctx, e, material);
                        return;
                    }
                };
                simple(self, name, anim);
            }

            EntityAppearance::Slime { size, squish } => {
                let root = Self::mob_root(e) * Mat4::from_scale(slime_scale(*size, *squish));
                let anim = Anim {
                    kind: AnimKind::Static,
                    ..Default::default()
                };
                // `MobRenderer.render` draws each slime whole, in model order, with blending
                // and depth writes on, then tints its nearest surface red.
                let body = PoseMaterial {
                    overlay: [0; 4],
                    group: Group::Translucent,
                    ..material
                };
                let hurt = PoseMaterial {
                    group: Group::Tint,
                    ..material
                };
                for material in [Some(body), (hurt.overlay[3] > 0).then_some(hurt)]
                    .into_iter()
                    .flatten()
                {
                    for part in ["slime.inner", "slime.outer"] {
                        self.pose(ctx, part, root, Some(&anim), material);
                    }
                }
            }
            EntityAppearance::Spider => self.spider(ctx, e, material),
            EntityAppearance::Squid {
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
                let name = self.skin_mesh("squid", e.skin_variant);
                self.pose(ctx, &name, root, Some(&anim), material);
            }
            EntityAppearance::Ghast {
                attacking,
                age_ticks,
            } => {
                // MobRendererGhast scales the 16px body by 4.5.
                let root = Self::root(p + Vec3::Y * 0.5, e.body_yaw, 4.5) * Self::death_rotation(e);
                let anim = Anim {
                    age: *age_ticks,
                    kind: AnimKind::Ghast,
                    ..Default::default()
                };
                let name = if *attacking { "ghast.fire" } else { "ghast" };
                self.pose(ctx, name, root, Some(&anim), material);
            }
            EntityAppearance::ZombiePigman => simple(self, "zombie.pig", AnimKind::Skeleton),
            EntityAppearance::ArmoredZombie => simple(self, "zombie.armored", AnimKind::Skeleton),
            EntityAppearance::Giant => simple(self, "zombie", AnimKind::Skeleton),
            EntityAppearance::Pigman => simple(self, "pigman", biped),
            EntityAppearance::Scorpion => simple(self, "scorpion", AnimKind::Scorpion),
            EntityAppearance::Snowman => simple(self, "snowman", AnimKind::Skeleton),
            EntityAppearance::Deer => simple(self, "deer", AnimKind::Deer),
            EntityAppearance::Wolf {
                tamed,
                angry,
                sitting,
                tail_angle,
                shake,
                armor,
            } => {
                let name = if *angry {
                    "wolf.angry"
                } else if *tamed {
                    "wolf.tame"
                } else {
                    "wolf"
                };
                let kind = AnimKind::Wolf {
                    sitting: *sitting,
                    tail: *tail_angle,
                    shake: *shake,
                };
                simple(self, name, kind);
                if let Some(mesh) = armor.and_then(wolf_armor_mesh) {
                    simple(self, mesh, kind);
                }
            }
            EntityAppearance::Boat { pose } => {
                let root = vehicle_root(pose) * VEHICLE_MODEL;
                self.pose(ctx, "boat", root, None, material);
            }
            EntityAppearance::Minecart { pose, .. } => {
                let root = vehicle_root(pose) * VEHICLE_MODEL;
                self.pose(
                    ctx,
                    "minecart",
                    root,
                    None,
                    PoseMaterial {
                        group: Group::OpaqueCulled,
                        ..material
                    },
                );
            }
            EntityAppearance::Butterfly {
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
                self.butterfly(skin, root, flap, light);
            }
            EntityAppearance::Cannonball { .. } => {
                // EntityRendererCannonball: translate, rotateY(yaw), then
                // scale(0.062539086, 0.062539086, -0.062539086). Bouncy uses
                // the same renderer through ProjectileCannonball.
                const SCALE: f32 = 0.062539086;
                let root = Mat4::from_translation(p)
                    * Mat4::from_rotation_y(e.yaw.to_radians())
                    * Mat4::from_scale(Vec3::new(SCALE, SCALE, -SCALE));
                self.pose(ctx, "cannonball", root, None, material);
            }
            EntityAppearance::Arrow { pitch, shake } => {
                let shake = (shake - ctx.frame.world.partial_tick).max(0.);
                let wobble = -(shake * 3.).sin() * shake;
                let root = Mat4::from_translation(p)
                    * Mat4::from_rotation_y((e.yaw - 90.).to_radians())
                    * Mat4::from_rotation_z((pitch + wobble).to_radians())
                    * Mat4::from_scale(Vec3::splat(0.05625))
                    * Mat4::from_translation(Vec3::new(-4., 0., 0.));
                self.single(self.arrow.clone(), root, light, 0, Group::Opaque);
            }
            EntityAppearance::Player(model) => {
                let root = Self::player_root(p, model);
                self.player(ctx, model, root, light, 0, Group::Opaque);
            }
            // Block-based and billboard entities are emitted by the overlay builder.
            EntityAppearance::FireflyCluster { .. }
            | EntityAppearance::FallingBlock { .. }
            | EntityAppearance::PrimedTnt { .. }
            | EntityAppearance::Projectile { .. }
            | EntityAppearance::Painting { .. }
            | EntityAppearance::FishingBobber { .. } => {}
        }
    }
    fn butterfly(&mut self, skin: usize, root: Mat4, flap: f32, light: u8) {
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

    fn tile_entities(
        &mut self,
        ctx: &crate::FrameCtx<'_>,
        effects: &FrameEffects,
        sample_light: &impl Fn(Vec3) -> u8,
    ) {
        for te in &effects.tile_entities {
            let base = Vec3::new(te.pos.x as f32, te.pos.y as f32, te.pos.z as f32);
            let light = sample_light(base + 0.5);
            match &te.kind {
                TileEntityKind::Sign {
                    wall,
                    rotation,
                    paint,
                    ..
                } => {
                    let root = sign_model_root(base, *wall, *rotation);
                    let model = if *wall { "sign.wall" } else { "sign.post" };
                    let painted = paint.map(|n| {
                        format!("{model}#{}", bta_assets::SIGN_BOARD_COLORS[usize::from(n)])
                    });
                    let name = painted.as_deref().unwrap_or(model);
                    let anim = Anim {
                        kind: AnimKind::Static,
                        ..Default::default()
                    };
                    self.pose(
                        ctx,
                        name,
                        root,
                        Some(&anim),
                        PoseMaterial {
                            tint: [255; 4],
                            light,
                            flags: 0,
                            overlay: [0; 4],
                            group: Group::Opaque,
                        },
                    );
                }
                TileEntityKind::JarButterfly {
                    color,
                    y,
                    yaw,
                    flap,
                } => {
                    let root = Mat4::from_translation(base + Vec3::new(0.5, *y, 0.5))
                        * Mat4::from_scale(Vec3::splat(0.5 * 0.65))
                        * Mat4::from_rotation_y(yaw.to_radians())
                        * Mat4::from_rotation_x(-22.5_f32.to_radians());
                    self.butterfly(usize::from(*color) * 2, root, flap.to_radians(), light);
                }
                TileEntityKind::MobSpawner { mob, rotation } => {
                    // TileEntityRendererMobSpawner: 0.4375 scale, -30 deg tilt, spinning.
                    let root = Mat4::from_translation(base + Vec3::new(0.5, 0.4, 0.5))
                        * Mat4::from_rotation_y(rotation.to_radians())
                        * Mat4::from_rotation_x((-30f32).to_radians())
                        * Mat4::from_translation(Vec3::Y * -0.4)
                        // The dispatcher still applies MobRenderer's model transform.
                        * Mat4::from_scale(Vec3::new(1., 1., -1.) * (0.4375 / 15.99));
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
                    let slime = name == "slime.inner";
                    let material = PoseMaterial {
                        tint: [255; 4],
                        light,
                        flags: 0,
                        overlay: [0; 4],
                        group: if slime {
                            Group::Translucent
                        } else {
                            Group::Opaque
                        },
                    };
                    self.pose(ctx, &name, root, Some(&anim), material);
                    if slime {
                        self.pose(ctx, "slime.outer", root, Some(&anim), material);
                    }
                }
                TileEntityKind::Statue {
                    material,
                    facing,
                    pose,
                    armor,
                    ..
                } => {
                    let (root, anim) = statue_pose(base, *facing, *pose);
                    let lighting = PoseMaterial {
                        tint: [255; 4],
                        light,
                        flags: 0,
                        overlay: [0; 4],
                        group: Group::Opaque,
                    };
                    self.pose(
                        ctx,
                        &format!("statue_{material}"),
                        root,
                        Some(&anim),
                        lighting,
                    );
                    for (piece, item) in ["helmet", "chestplate", "leggings", "boots"]
                        .into_iter()
                        .zip(armor)
                    {
                        if let Some(item) = item {
                            self.pose(ctx, &armor_key(*item, piece), root, Some(&anim), lighting);
                        }
                    }
                }
                TileEntityKind::MovingBlock { .. }
                | TileEntityKind::Chest { .. }
                | TileEntityKind::Basket { .. }
                | TileEntityKind::Flag { .. } => {}
            }
        }
    }
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        ctx: &crate::FrameCtx<'_>,
        previews: &[PreviewSpec],
        sample_light: &impl Fn(Vec3) -> u8,
    ) -> bool {
        self.draws.clear();
        self.transforms.clear();
        let camera = &ctx.frame.camera;
        let world = &ctx.frame.world;
        let effects = &ctx.frame.effects;
        for e in &world.entities {
            self.entity(ctx, e, sample_light);
        }
        if let Some(p) = &effects.third_person_player {
            let pos = p.position.as_vec3();
            let light = sample_light(pos + Vec3::Y * 0.5);
            self.player(ctx, p, Self::player_root(pos, p), light, 0, Group::Opaque);
        }
        self.tile_entities(ctx, effects, sample_light);
        if world.show_hand && effects.photo_ortho.is_none() && effects.held_map.is_some() {
            let light = sample_light(camera.camera_pos.as_vec3());
            let skin = effects.player_skin;
            for (left, key) in [(true, "map.left_arm"), (false, "player.base.steve.arms")] {
                self.pose_masked(
                    ctx,
                    key,
                    crate::overlay::map_arm(ctx, left),
                    None,
                    PoseMaterial {
                        tint: [255; 4],
                        light,
                        flags: FLAG_HAND,
                        overlay: [0; 4],
                        group: Group::Hand,
                    },
                    &|b| match b {
                        "leftSleeve" => skin.sleeve_left,
                        "rightSleeve" => skin.sleeve_right,
                        _ => true,
                    },
                );
            }
        }
        if world.show_hand
            && effects.photo_ortho.is_none()
            && world.held_item_id.is_none()
            && world.held_layer.is_none()
            && world.carried.is_none()
        {
            let light = sample_light(camera.camera_pos.as_vec3());
            // `drawFirstPersonHand`: hide the unused arm and draw the remaining
            // one. Left-handed play mirrors the right-hand pose (`s * m * s`)
            // and renders `leftArm`; the inner X scale maps that mesh onto the
            // rest pose the first-person transform is authored for.
            let skin = effects.player_skin;
            let sleeve = empty_hand_sleeve_bone(skin.left_handed);
            let sleeve_on = skin.bone_visible(sleeve);
            self.pose_masked(
                ctx,
                empty_hand_arm_mesh(skin.left_handed),
                crate::overlay::hand_pose(world, true, skin.left_handed),
                None,
                PoseMaterial {
                    tint: [255; 4],
                    light,
                    flags: FLAG_HAND,
                    overlay: [0; 4],
                    group: Group::Hand,
                },
                &|b| b != sleeve || sleeve_on,
            );
        }
        let default_player = PlayerModel::default();
        for (index, spec) in previews.iter().enumerate() {
            if let Some((species, variant)) = spec.mob {
                self.mob_preview(ctx, spec, index, species, variant);
                continue;
            }
            let p = effects.preview_player.as_ref().unwrap_or(&default_player);
            // ScreenInventory.drawPlayerModel: the whole model tilts by
            // `-atan(f6 / 40) * 20` about X, the body yaws by `atan(f5 / 40) * 20` and
            // the head by twice that (Java's radians-times-20 read as degrees).
            let yaw = (spec.mouse[0] / 40.).atan() * 20.;
            let pitch = -(spec.mouse[1] / 40.).atan() * 20.;
            let model = PlayerModel {
                body_yaw: yaw,
                head_yaw: 2. * yaw,
                head_pitch: pitch,
                limb_swing: 0.,
                limb_swing_amount: 0.,
                swing_progress: 0.,
                ..p.clone()
            };
            // MobRendererBiped.renderPreview.
            let sneak = if model.sneaking {
                Vec3::new(0., 0.125, 0.25)
            } else {
                Vec3::ZERO
            };
            let root = Mat4::from_translation(Vec3::new(spec.feet[0], spec.feet[1], 0.))
                // SCREEN's negative Z faces the viewer, unlike Java's GUI projection.
                * Mat4::from_scale(Vec3::new(spec.scale, -spec.scale, -spec.scale))
                * Mat4::from_rotation_x(pitch.to_radians())
                * Mat4::from_translation(sneak)
                * Mat4::from_rotation_y(-yaw.to_radians())
                * Mat4::from_scale(Vec3::new(1., 1., -1.) * (0.9375 / 15.99));
            self.player(
                ctx,
                &model,
                root,
                0xf0,
                FLAG_SCREEN | 4,
                Group::Preview(index),
            );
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
/// `MobRendererSlime`'s `cube` scale, which `BoneTransform` applies about the model
/// origin. `squish` is already interpolated.
fn slime_scale(size: u8, squish: f32) -> Vec3 {
    let size = f32::from(size);
    let side = 1. / (squish / (size * 0.5 + 1.) + 1.);
    Vec3::new(side * size, 1. / side * size, side * size)
}

/// Pitch of the left/right arms, left/right legs and head, then head yaw.
fn statue_angles(pose: u8) -> [f32; 6] {
    match pose {
        1 => [-2.2, 0., 0., 0., 0., 0.],
        2 => [0., -2.2, 0., 0., 0., 0.],
        3 => [-2.2, -2.2, 0., 0., 0., 0.],
        4 => [0.75, -0.75, -0.5, 0.5, 0., 0.],
        5 => [0., 0., 0., 0., -0.3, 0.],
        6 => [0., 0., 0., 0., 0.3, 0.],
        7 => [0., 0., 0., 0., 0., -1.],
        8 => [0., 0., 0., 0., 0., 1.],
        _ => [0.; 6],
    }
}

// TileEntityRendererSign reflects the Dragonfly model only. Text and pictures
// stay on local +Z, over the smooth north face of the board.
fn sign_model_root(base: Vec3, wall: bool, rotation: u8) -> Mat4 {
    sign_root(base, wall, rotation) * Mat4::from_scale(Vec3::new(1., 1., -1.))
}

/// Empty-hand mesh: Java `drawFirstPersonHand` hides `rightArm` when left-handed
/// and `leftArm` otherwise. The baked meshes keep only the drawn arm.
fn empty_hand_arm_mesh(left_handed: bool) -> &'static str {
    if left_handed {
        "map.left_arm"
    } else {
        "player.base.steve.arms"
    }
}

/// Sleeve bone on the empty-hand mesh selected by [`empty_hand_arm_mesh`].
fn empty_hand_sleeve_bone(left_handed: bool) -> &'static str {
    if left_handed {
        "leftSleeve"
    } else {
        "rightSleeve"
    }
}

/// Model transform of a sign board (`TileEntityRendererSign`), in 1/16 block units.
pub(crate) fn sign_root(base: Vec3, wall: bool, rotation: u8) -> Mat4 {
    let yaw = if wall {
        match rotation & 15 {
            2 => 180.,
            3 => 0.,
            4 => 90.,
            _ => -90.,
        }
    } else {
        f32::from(rotation & 15) * 360. / 16.
    };
    let mut m = Mat4::from_translation(base + Vec3::new(0.5, 0., 0.5))
        * Mat4::from_rotation_y(-yaw.to_radians());
    if wall {
        m *= Mat4::from_translation(Vec3::new(0., 0., -11. / 24.));
    }
    m * Mat4::from_scale(Vec3::splat(2. / 3. / 16.))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::PlayerSkin;

    #[test]
    fn empty_hand_selects_java_arm_bones_and_sleeve() {
        assert_eq!(empty_hand_arm_mesh(false), "player.base.steve.arms");
        assert_eq!(empty_hand_arm_mesh(true), "map.left_arm");
        assert_eq!(empty_hand_sleeve_bone(false), "rightSleeve");
        assert_eq!(empty_hand_sleeve_bone(true), "leftSleeve");

        let mut skin = PlayerSkin {
            left_handed: true,
            sleeve_left: false,
            sleeve_right: true,
            ..Default::default()
        };
        let sleeve = empty_hand_sleeve_bone(skin.left_handed);
        assert_eq!(sleeve, "leftSleeve");
        assert!(!skin.bone_visible(sleeve));
        skin.sleeve_left = true;
        skin.sleeve_right = false;
        assert!(skin.bone_visible(empty_hand_sleeve_bone(true)));
        assert!(!skin.bone_visible(empty_hand_sleeve_bone(false)));
    }
}
