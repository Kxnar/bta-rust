mod blocks;
mod hand;
mod world;
use crate::{
    FrameCtx, FrameWorld,
    atlas_gpu::{AtlasGpu, misc},
    effects::{EntityAppearance, FrameEffects, TileEntityKind},
    mesh::{AXES, CORNERS, TRI},
};
use blocks::{block_entities, cracks, paintings, push_wire_box, sign_text};
use bta_assets::PreparedAssets;
use bta_world::BlockPos;
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use hand::held_item;
pub(crate) use hand::{hand_pose, map_arm, map_pixels};
use std::f32::consts::PI;
use world::{bobbers_and_cannonballs, fireflies, shadows};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct OverlayVertex {
    pub(crate) p: [f32; 3],
    pub color: [u8; 4],
    pub(crate) uv: [f32; 2],
    pub(crate) layer: u32,
    pub(crate) flags: u32,
}
/// Flag bits shared with `overlay.wgsl`.
pub(crate) mod flags {
    pub(crate) const FULLBRIGHT: u32 = 4;
    pub(crate) const MISC: u32 = 8;
    pub(crate) const FONT: u32 = 16;
    pub(crate) const SOLID: u32 = 64;
    pub(crate) const NO_FOG: u32 = 128;
    pub(crate) const BASKET_FILL: u32 = 1 << 24;
    pub(crate) const FLAG_CLOTH: u32 = 1 << 25;
    /// Packed light in bits 8..16 and full face brightness in bits 16..24.
    pub(crate) fn lit(light: u8) -> u32 {
        (u32::from(light) << 8) | (255 << 16)
    }
}
/// Push a quad as two triangles.
pub(crate) fn push_quad(
    out: &mut Vec<OverlayVertex>,
    points: [Vec3; 4],
    uv: [[f32; 2]; 4],
    color: [u8; 4],
    layer: u32,
    flags: u32,
) {
    out.extend(TRI.map(|i| OverlayVertex {
        p: points[i].to_array(),
        color,
        uv: uv[i],
        layer,
        flags,
    }));
}
#[derive(Clone, Copy)]
struct Material {
    layer: u32,
    flags: u32,
    color: [u8; 4],
}
impl Material {
    fn block(layer: u16, light: u8, hand: bool) -> Self {
        Self {
            layer: layer.into(),
            flags: u32::from(hand) | (u32::from(light) << 8) | (255 << 16),
            color: [255; 4],
        }
    }
    pub(crate) fn with_shade(mut self, s: f32) -> Self {
        self.flags = (self.flags & 0xffff) | (((s.clamp(0., 1.) * 255.).round() as u32) << 16);
        self
    }
}
fn quad(out: &mut Vec<OverlayVertex>, points: [Vec3; 4], uv: [[f32; 2]; 4], mat: Material) {
    out.extend(TRI.map(|i| OverlayVertex {
        p: points[i].to_array(),
        color: mat.color,
        uv: uv[i],
        layer: mat.layer,
        flags: mat.flags,
    }));
}
fn extrude(
    out: &mut Vec<OverlayVertex>,
    basis: Mat4,
    bits: &[u16; 16],
    m: Material,
    normal_xform: Option<Mat4>,
) {
    const HALF: f32 = 1. / 32.;
    let l0 = Vec3::new(0.2, 1.0, -0.7).normalize();
    let l1 = Vec3::new(-0.2, 1.0, 0.7).normalize();
    let fullbright = m.flags & flags::FULLBRIGHT != 0;
    let shade_for = |n: Vec3, fallback: f32| {
        if fullbright {
            return 1.0;
        }
        let Some(nt) = normal_xform else {
            return fallback;
        };
        let nw = nt
            .transform_vector3(basis.transform_vector3(n))
            .normalize_or_zero();
        (0.5 + 0.5 * (nw.dot(l0).max(0.0) + nw.dot(l1).max(0.0))).clamp(0.0, 1.0)
    };
    let point = |u: f32, v: f32, z| basis.transform_point3(Vec3::new(u - 0.5, 0.5 - v, z));
    let uv = CORNERS.map(|[x, y]| [x as f32, y as f32]);
    for z in [-HALF, HALF] {
        let face_m = m.with_shade(shade_for(Vec3::new(0., 0., z.signum()), 1.0));
        quad(out, uv.map(|[u, v]| point(u, v, z)), uv, face_m);
    }
    let opaque = |x: i32, y: i32| {
        (0..16).contains(&x) && (0..16).contains(&y) && (bits[y as usize] & (1 << x) != 0)
    };
    for y in 0..16 {
        for x in 0..16 {
            if !opaque(x, y) {
                continue;
            }
            let (u, v) = (x as f32 / 16., y as f32 / 16.);
            let (r, b) = (u + 1. / 16., v + 1. / 16.);
            for (dx, dy, start, end, fallback, n) in [
                (-1, 0, [u, v], [u, b], 0.8, Vec3::NEG_X),
                (1, 0, [r, v], [r, b], 0.8, Vec3::X),
                (0, -1, [u, v], [r, v], 1., Vec3::Y),
                (0, 1, [u, b], [r, b], 0.6, Vec3::NEG_Y),
            ] {
                if opaque(x + dx, y + dy) {
                    continue;
                }
                let [[a, b], [c, d]] = [start, end];
                quad(
                    out,
                    [
                        point(a, b, -HALF),
                        point(c, d, -HALF),
                        point(c, d, HALF),
                        point(a, b, HALF),
                    ],
                    [[u + 1. / 32., v + 1. / 32.]; 4],
                    m.with_shade(shade_for(n, fallback)),
                );
            }
        }
    }
}
fn t(x: f32, y: f32, z: f32) -> Mat4 {
    Mat4::from_translation(Vec3::new(x, y, z))
}
fn rx(d: f32) -> Mat4 {
    Mat4::from_rotation_x(d.to_radians())
}
fn ry(d: f32) -> Mat4 {
    Mat4::from_rotation_y(d.to_radians())
}
fn rz(d: f32) -> Mat4 {
    Mat4::from_rotation_z(d.to_radians())
}

pub(crate) fn block_display_matrix(
    pose: bta_assets::models::ModelDisplayPos,
    left_handed: bool,
) -> Mat4 {
    let sign = if left_handed { -1. } else { 1. };
    let [x, y, z] = pose.translation;
    let [pitch, yaw, roll] = pose.rotation;
    t(sign * x / 16., y / 16., z / 16.)
        * rx(pitch)
        * ry(sign * yaw)
        * rz(sign * roll)
        * Mat4::from_scale(Vec3::from(pose.scale))
}

#[cfg(test)]
#[test]
fn pack_block_display_uses_pinned_hand_transforms() {
    // The first painted texel is next to the pole on the north face. Mirroring
    // the south UVs keeps it there when seen from behind.
    for (eye, flipped, first_x) in [
        (Vec3::Z, false, 0.5625),
        (Vec3::Z, true, 0.5625),
        (-Vec3::Z, false, 2.0625),
        (-Vec3::Z, true, 0.5625),
    ] {
        let mut effects = FrameEffects::default();
        let mut vertices = Vec::new();
        for (yaw, short, shade) in [(0., false, 200), (90., true, 148)] {
            effects.tile_entities.clear();
            effects.tile_entities.push(crate::TileEntityRender {
                pos: BlockPos { x: 0, y: 0, z: 0 },
                kind: TileEntityKind::Flag {
                    yaw,
                    flipped,
                    short,
                    pixels: (0..384).map(|i| (i % 4) as u8).collect(),
                    palette: [[1, 2, 3], [4, 5, 6], [7, 8, 9]],
                },
            });
            vertices.clear();
            blocks::flags_tile_entities(&mut vertices, &effects, eye, &|_| 0x42);
            let (pole, cloth) = vertices.split_at(if short { 36 } else { 72 });
            assert!(pole.iter().all(|v| v.layer == misc::FLAG_POLE));
            assert_eq!(pole[0].p[1], if short { 1.125 } else { 0. });
            assert_eq!(pole[0].flags >> 16, 128);
            assert_eq!(pole[6].flags >> 16, 255);
            assert_eq!(pole[12].flags >> 16, 200);
            assert_eq!(pole[24].flags >> 16, 148);
            assert_eq!(cloth.len(), 64 * 6);
            if !short {
                assert_eq!(cloth[0].p[0], first_x);
            }
            for row in cloth.as_chunks::<24>().0 {
                for (slot, quad) in row.as_chunks::<6>().0.iter().enumerate() {
                    assert_eq!(quad[0].layer >> 8, 0x111111 << slot);
                    assert_eq!(quad[0].layer & 255, misc::FLAG_CLOTH);
                    assert_eq!(
                        quad[0].flags,
                        flags::FLAG_CLOTH | flags::MISC | 0x4200 | shade << 16
                    );
                }
                assert_eq!(row[6].color, [1, 2, 3, 255]);
            }
        }
    }
    if let Some(cache) = bta_assets::paths::current_cache_dir(&bta_assets::paths::version_root()) {
        let assets = PreparedAssets::load(&cache).unwrap();
        // ItemModelBlock.getColor after the stock 8.0.1 colorizers load.
        let mut meshes = ItemMeshes::new(&assets);
        for (id, rgb) in [
            (290, 0x46b70d_u32),
            (291, 0xffffff),
            (292, 0x619961),
            (293, 0x80a755),
            (294, 0xffcceb),
            (295, 0x92be48),
            (296, 0x80a754),
            (297, 0xffcceb),
            (298, 0x49a81f),
            (299, 0xb6b756),
            (300, 0xb2e542),
            (721, 0x46b70d),
            (200, 0x6bc63e),
            (240, 0x6bc63e),
            (320, 0x6bc63e),
            (321, 0x6bc63e),
            (324, 0x6bc63e),
            (270, 0x00d0c7),
            (271, 0x00d0c7),
        ] {
            let [_, r, g, b] = rgb.to_be_bytes();
            let tint = dropped_tint(&assets, id, 0);
            assert_eq!(tint, [r, g, b, 255], "drop {id}");
            if assets.item_is_render_3d(id) {
                let mut vertices = Vec::new();
                push_block(
                    &mut meshes,
                    &mut vertices,
                    &assets,
                    (id, 0),
                    Mat4::IDENTITY,
                    0,
                    tint,
                );
                assert!(vertices.iter().any(|v| v.color == tint), "drop {id}");
                if id == 200 {
                    assert!(vertices.iter().any(|v| v.color == [255; 4]));
                }
            }
        }
        let mut effects = FrameEffects::default();
        let pos = BlockPos { x: 0, y: 0, z: 0 };
        effects.tile_entities.push(crate::TileEntityRender {
            pos,
            kind: TileEntityKind::Basket { level: 3 },
        });
        let mut vertices = Vec::new();
        effects.tile_entities.push(crate::TileEntityRender {
            pos,
            kind: TileEntityKind::Basket { level: 0 },
        });
        blocks::basket_fills(&mut vertices, &effects, &assets, |_| [(0xf2, 175); 4]);
        assert_eq!(vertices.len(), 6);
        let fill = assets.atlas.layer("minecraft:block/basket/fill");
        assert_ne!(fill, 0);
        assert_eq!(
            vertices
                .iter()
                .filter(|v| v.layer == u32::from(fill)
                    && v.p[1] == 0.25
                    && v.flags == flags::BASKET_FILL
                    && v.color == [34, 255, 175, 255])
                .count(),
            6
        );
    }
    // PICK-09/11: zoom retains outlines. A lower slab supports only the
    // lower edge on its walls, the entire bottom and none of the top.
    {
        let effects = FrameEffects {
            outline_during_zoom: true,
            ..Default::default()
        };
        assert!(outlines_visible(false, &effects));
        let mut world = bta_world::World::new(0, bta_world::WorldType::Empty);
        let pos = BlockPos { x: 8, y: 10, z: 8 };
        world.ensure_chunk(pos.chunk()).unwrap();
        world.set_block(pos, 140, 0);
        let mut vertices = Vec::new();
        support_markers(&mut vertices, &world, pos);
        assert_eq!(vertices.len(), 6 * 5 * 6);
        assert_eq!(vertices[0].color, [255, 0, 0, 64]);
        assert_eq!(vertices[30].color, [0, 255, 0, 64]);
        assert_eq!(vertices[66].color, [255, 0, 128, 64]);
        assert_eq!(vertices[78].color, [0, 255, 128, 64]);
    }
    let pose = bta_assets::models::ModelDisplayPos {
        translation: [4., 2., -6.],
        rotation: [18., 59., -33.],
        scale: [0.55, 1.25, 0.75],
    };
    let corner = Vec3::new(0.5, -0.5, 0.5);
    for (left, expected) in [
        (false, Vec3::new(0.514_904_56, -0.604_717_4, -0.310_092_03)),
        (true, Vec3::new(-0.277_333_56, -0.442_007_54, 0.158_507_5)),
    ] {
        let actual = block_display_matrix(pose, left).transform_point3(corner);
        assert!(
            actual.abs_diff_eq(expected, 1e-6),
            "{actual:?} != {expected:?}"
        );
    }
}
pub(crate) struct ItemMeshes {
    table: bta_world::BlockTable,
    pub(crate) leaves_quality: bta_assets::models::LeavesQuality,
    pub(crate) landing: std::collections::BTreeMap<BlockPos, (u16, u8)>,
    pub(crate) moving:
        std::collections::BTreeMap<(u16, u8, crate::mesher::MovingModel), Vec<crate::CustomVertex>>,
    pub(crate) geometry: std::collections::BTreeMap<(u16, u8), Vec<crate::CustomVertex>>,
}
impl ItemMeshes {
    pub(crate) fn new(assets: &PreparedAssets) -> Self {
        Self {
            table: bta_world::BlockTable::from_registry(&assets.registry),
            landing: Default::default(),
            moving: Default::default(),
            geometry: Default::default(),
            leaves_quality: Default::default(),
        }
    }
}
struct ItemDraw {
    id: Option<u16>,
    layer: u16,
    meta: u8,
    base: Mat4,
    light: u8,
    hand: bool,
    tint: [u8; 4],
    normal_xform: Option<Mat4>,
    /// The arrow item drawn over a bow.
    nocked: Option<u16>,
}

fn block_of(assets: &PreparedAssets, item: u16) -> u16 {
    let items = &assets.registry.items;
    items
        .binary_search_by_key(&item, |i| i.id)
        .ok()
        .and_then(|i| items[i].block_id)
        .unwrap_or(item)
}

/// `drawHeldObject`'s placement of a carried block, before its half-block centring.
fn carried_block() -> Mat4 {
    Mat4::from_scale(Vec3::new(0.55, -0.55, 0.55)) * t(0., -0.75, -0.75)
}

/// A block's standalone model centred on `basis`; `flags` holds its light and pass bits.
fn push_block(
    cache: &mut ItemMeshes,
    out: &mut Vec<OverlayVertex>,
    assets: &PreparedAssets,
    (block, meta): (u16, u8),
    basis: Mat4,
    flags: u32,
    tint: [u8; 4],
) {
    let geometry = cache.geometry.entry((block, meta)).or_insert_with(|| {
        crate::mesher::item_vertices(assets, &cache.table, block, meta, cache.leaves_quality)
    });
    push_geometry(out, geometry, basis, flags, tint);
}

fn push_geometry(
    out: &mut Vec<OverlayVertex>,
    geometry: &[crate::CustomVertex],
    basis: Mat4,
    flags: u32,
    tint: [u8; 4],
) {
    out.extend(geometry.iter().map(|v| OverlayVertex {
        p: basis.transform_point3(Vec3::from(v.pos) - 0.5).to_array(),
        uv: v.uv,
        layer: v.tex_layer,
        color: if v.tint_rgba & 0xffffff == 0 {
            tint
        } else {
            [255; 4]
        },
        flags: flags | ((v.light_and_shade & 0xff00) << 8),
    }));
}

// BlockModelStandard.renderStandalone and ItemModelBlock.getColor both use
// BlockColorCustom.getFallbackColor, independent of the drop's biome and season.
fn dropped_tint(assets: &PreparedAssets, block: u16, meta: u8) -> [u8; 4] {
    assets
        .visuals
        .get(usize::from(block), meta)
        .tint
        .colormap_name()
        .and_then(|name| assets.colormaps.get(name, "default"))
        .map_or([255; 4], |map| {
            let [_, r, g, b] = map.sample(1.0, 0.7).to_be_bytes();
            [r, g, b, 255]
        })
}

fn item(
    cache: &mut ItemMeshes,
    out: &mut Vec<OverlayVertex>,
    ctx: &FrameCtx<'_>,
    atlas: &AtlasGpu,
    draw: ItemDraw,
) {
    let assets = ctx.assets;
    let ItemDraw {
        id,
        layer,
        meta,
        base,
        light,
        hand,
        tint,
        normal_xform,
        nocked,
    } = draw;
    if let Some(id) = id.filter(|id| assets.item_is_render_3d(*id)) {
        let block = block_of(assets, id);
        let basis = if hand {
            let left_handed = ctx.frame.effects.player_skin.left_handed;
            let context = if left_handed {
                "firstperson_lefthand"
            } else {
                "firstperson_righthand"
            };
            let visual = assets.visuals.get(usize::from(block), meta);
            let transform = if let Some(pose) = assets.pack_block_display(visual, context) {
                block_display_matrix(pose, left_handed)
            } else {
                // BlockModelStandard's stock first-person block pose.
                ry(45.) * Mat4::from_scale(Vec3::splat(0.4))
            };
            base * transform
        } else {
            base
        };
        let flags = u32::from(hand) | (u32::from(light) << 8);
        push_block(cache, out, assets, (block, meta), basis, flags, tint);
    } else if let Some(bits) = atlas.icon_pixels.get(layer as usize) {
        let basis = if hand {
            // ItemModelStandard.DEFAULT_ITEM_FIRST_PERSON_RIGHT_HAND &
            // ItemModelDispatcher.HANDHELD_FIRST_PERSON_RIGHT_HAND (rods use Ry(+90Â°)).
            let is_rod = id.is_some_and(|id| {
                assets
                    .registry
                    .items
                    .iter()
                    .find(|i| i.id == id)
                    .is_some_and(|i| i.namespace_id.contains("fishingrod"))
            });
            if is_rod {
                base * t(0.0, 0.1, 0.05) * ry(90.) * rz(25.) * Mat4::from_scale(Vec3::splat(0.68))
            } else {
                base * t(0.070625, 0.2, 0.070625)
                    * ry(-90.)
                    * rz(25.)
                    * Mat4::from_scale(Vec3::splat(0.68))
            }
        } else {
            base
        };
        let mut m = Material::block(layer, light, hand);
        m.color = id.map_or([255; 4], |id| assets.flat_plant_item_color(id));
        if id.is_some_and(|id| assets.item_is_fullbright(id)) {
            m.flags |= 4;
        }
        // MODEL-14: `ItemModelBow.renderSingle` adds the next arrow, mirrored, inside the
        // bow's thickness. Drawn first, so the bow wins where both round to one depth.
        if let Some(arrow) = nocked
            && let Some(&layer) = atlas.item_layers.get(&arrow)
            && let Some(bits) = atlas.icon_pixels.get(usize::from(layer))
        {
            let basis = basis * t(1e-4, 1e-4, 0.) * Mat4::from_scale(Vec3::new(-1., 1., 0.999));
            let m = Material::block(layer, light, hand);
            extrude(out, basis, bits, m, normal_xform);
        }
        extrude(out, basis, bits, m, normal_xform);
    }
}
/// `Items.AMMO_ARROW`.
const ARROW: u16 = 16390;

/// MODEL-14: an item's `thirdperson_righthand` or `thirdperson_lefthand` `DisplayPos`
/// from `ItemModelDispatcher`.
fn third_person_item(id: u16, left_handed: bool) -> Mat4 {
    let pose = |translation: [f32; 3], [x, y, z]: [f32; 3], scale: f32| {
        let side = if left_handed { -1. } else { 1. };
        // `ItemModelStandard.render` mirrors the left-hand pose again.
        t(side * translation[0], translation[1], translation[2])
            * rx(x)
            * ry(side * y)
            * rz(side * z)
            * Mat4::from_scale(Vec3::splat(scale))
    };
    let turned = |right: [f32; 3], left: [f32; 3]| if left_handed { left } else { right };
    match id {
        bta_world::ids::TOOL_BOW => pose(
            [-0.0625, -0.125, 0.15625],
            turned([-80., 260., -40.], [-80., -280., 40.]),
            0.9,
        ),
        // The fishing rod.
        16474 => pose(
            [0., 0.25, 0.15625],
            turned([0., 90., 55.], [0., -90., -55.]),
            0.85,
        ),
        // The paintbrush.
        16538 => pose(
            [0., 0.25, 0.03125],
            turned([90., -90., 55.], [90., 90., -55.]),
            0.85,
        ),
        // Shovels, pickaxes, axes, swords, hoes, sticks, bones, handcannons, flags and wands.
        16384..=16386
        | 16395..=16408
        | 16411..=16414
        | 16418..=16422
        | 16480
        | 16493..=16497
        | 16502
        | 16506
        | 16526
        | 16536
        | 16553 => pose(
            [0., 0.25, 0.03125],
            turned([0., -90., 55.], [0., 90., -55.]),
            0.85,
        ),
        _ => pose([0., 0.1875, 0.0625], [0.; 3], 0.55),
    }
}

fn equipment_display(assets: &PreparedAssets, id: u16, meta: i16, left_handed: bool) -> Mat4 {
    if let Some(visual) = assets.item_block_visual(id, meta) {
        let context = if left_handed {
            "thirdperson_lefthand"
        } else {
            "thirdperson_righthand"
        };
        let pose = assets
            .pack_block_display(visual, context)
            .unwrap_or_else(|| assets.third_person_block(block_of(assets, id), left_handed));
        block_display_matrix(pose, left_handed)
    } else {
        third_person_item(id, left_handed)
    }
}

/// `MobRendererBiped.renderAdditional` and `MobRendererPlayer.drawHeldObject`.
fn held_in_third_person(
    cache: &mut ItemMeshes,
    out: &mut Vec<OverlayVertex>,
    ctx: &FrameCtx<'_>,
    atlas: &AtlasGpu,
    player: &crate::PlayerModel,
    sample_light: &impl Fn(Vec3) -> u8,
) {
    let (world, assets) = (&ctx.frame.world, ctx.assets);
    let light = sample_light(player.position.as_vec3() + Vec3::Y * 0.5);
    if let Some((block, meta)) = world.carried {
        let basis = crate::entities_gpu::carried_block_root(player) * carried_block();
        push_block(
            cache,
            out,
            assets,
            (block, meta),
            basis,
            u32::from(light) << 8,
            [255; 4],
        );
    }
    let Some(id) = world.held_item_id else {
        return;
    };
    let left_handed = ctx.frame.effects.player_skin.left_handed;
    let Some(hand) = crate::entities_gpu::player_item_attachment(assets, player, left_handed)
    else {
        return;
    };
    let display = equipment_display(assets, id, world.held_item_meta, left_handed);
    let layer = atlas.stack_layer(id, world.held_item_meta, world.source);
    item(
        cache,
        out,
        ctx,
        atlas,
        ItemDraw {
            id: Some(id),
            layer: layer.unwrap_or(0),
            meta: world.held_item_meta as u8,
            base: hand * display,
            light,
            hand: false,
            tint: [255; 4],
            normal_xform: Some(Mat4::IDENTITY),
            nocked: world.nocked_arrow,
        },
    );
}

/// Vertex ranges of the overlay buffer, in draw order.
#[derive(Clone, Default, Debug)]
pub(crate) struct OverlayRanges {
    pub(crate) lines: std::ops::Range<u32>,
    pub(crate) outline: std::ops::Range<u32>,
    pub(crate) opaque: std::ops::Range<u32>,
    pub(crate) hand: std::ops::Range<u32>,
    pub(crate) blend: std::ops::Range<u32>,
    pub(crate) rubyglass: std::ops::Range<u32>,
    pub(crate) particles: std::ops::Range<u32>,
    pub(crate) footprints: std::ops::Range<u32>,
    pub(crate) add: std::ops::Range<u32>,
    pub(crate) mul: std::ops::Range<u32>,
}

pub(crate) fn build(
    cache: &mut ItemMeshes,
    sample_light: &impl Fn(Vec3) -> u8,
    ctx: &FrameCtx<'_>,
    height: &impl Fn(i32, i32) -> Option<i32>,
    vp: Mat4,
    atlas: &AtlasGpu,
    out: &mut Vec<OverlayVertex>,
) -> OverlayRanges {
    let camera = &ctx.frame.camera;
    let world = &ctx.frame.world;
    let effects = &ctx.frame.effects;
    let assets = ctx.assets;
    out.clear();
    let show_outlines = outlines_visible(world.show_hand, effects);
    for &(ends, color) in &effects.debug_lines {
        for p in ends {
            out.push(OverlayVertex {
                p: p.to_array(),
                color,
                uv: [0.; 2],
                layer: u32::MAX,
                flags: 0,
            });
        }
    }
    // Fishing rod lines from owner's eye/hand to bobber.
    for e in &world.entities {
        if let EntityAppearance::FishingBobber { owner_eye } = e.kind {
            let start = owner_eye.as_vec3();
            let end = e.position.as_vec3();
            let steps = 16;
            for i in 0..steps {
                let t0 = i as f32 / steps as f32;
                let t1 = (i + 1) as f32 / steps as f32;
                let pt = |t: f32| {
                    let mut p = start.lerp(end, t);
                    p.y -= (t * std::f32::consts::PI).sin() * 0.25;
                    p
                };
                for p in [pt(t0), pt(t1)] {
                    out.push(OverlayVertex {
                        p: p.to_array(),
                        color: [16, 16, 16, 255],
                        uv: [0.; 2],
                        layer: u32::MAX,
                        flags: 0,
                    });
                }
            }
        }
    }
    let lines = out.len() as u32;
    if show_outlines && effects.outline_visibility > 0.01 {
        let full = [0., 0., 0., 1., 1., 1.];
        let selection = world
            .selection
            .zip(world.selected_bounds)
            .map(|(hit, bounds)| (hit.pos, bounds));
        let bridge = effects.easy_bridge_outline.map(|p| (p, full));
        for (pos, bounds) in selection.into_iter().chain(bridge) {
            let origin = Vec3::new(pos.x as f32, pos.y as f32, pos.z as f32);
            if world.selection.is_some_and(|hit| hit.pos == pos)
                && let Some(edges) = world
                    .source
                    .and_then(|source| bta_world::physics::selection_outline(source, pos))
            {
                let edges = edges.iter().map(|edge| {
                    edge.map(|p| {
                        let p = Vec3::from(p);
                        origin + p + (p - 0.5) * 2. * 0.002
                    })
                });
                stroke_selection(out, edges, effects.outline_visibility, vp, ctx.dimensions);
                continue;
            }
            push_selection(
                out,
                origin,
                bounds,
                effects.outline_visibility,
                vp,
                ctx.dimensions,
            );
        }
        if effects.view_support_mode
            && let (Some(hit), Some(source)) = (world.selection, world.source)
        {
            support_markers(out, source, hit.pos);
        }
        if let Some(bounds) = world.selected_entity_bounds {
            // The box helper expands by 0.002. Java entity outlines expand by 0.02.
            let extra = 0.02f32 - 0.002;
            let bounds = [
                bounds.min_x as f32 - extra,
                bounds.min_y as f32 - extra,
                bounds.min_z as f32 - extra,
                bounds.max_x as f32 + extra,
                bounds.max_y as f32 + extra,
                bounds.max_z as f32 + extra,
            ];
            push_selection(
                out,
                Vec3::ZERO,
                bounds,
                effects.outline_visibility,
                vp,
                ctx.dimensions,
            );
        }
    }
    let outline_end = out.len() as u32;

    let mut fading: Vec<OverlayVertex> = Vec::new();
    for e in &world.entities {
        if let EntityAppearance::Dropped(stack) = e.kind {
            let p = e.position.as_vec3();
            let light = sample_light(p);
            // A stable per-entity phase substitutes for EntityItem's random bobOffset.
            let mut phase_rng =
                bta_core::rng::JavaRandom::new((e.id.wrapping_mul(0x9e3779b97f4a7c15)) as i64);
            let phase = phase_rng.next_float() * 2.0 * PI;
            let bob = 0.1 + 0.1 * (e.age_ticks / 10. + phase).sin();
            let block = assets.item_is_render_3d(stack.id);
            let (height, scale) = if block { (0.1875, 0.25) } else { (0.125, 0.5) };
            let angle = if block || effects.items_3d {
                e.age_ticks / 20. + phase
            } else {
                (-camera.forward.x).atan2(-camera.forward.z)
            };
            let basis = Mat4::from_translation(p + Vec3::Y * (bob + height))
                * Mat4::from_rotation_y(angle)
                * Mat4::from_scale(Vec3::splat(scale));
            let layer = atlas
                .stack_layer(stack.id, stack.meta, world.source)
                .unwrap_or(0);
            let id = block_of(assets, stack.id);
            let meta = stack.meta as u8;
            let tint = dropped_tint(assets, id, meta);
            let copies = match stack.count {
                0..=1 => 1,
                2..=5 => 2,
                6..=20 => 3,
                _ => 4,
            };
            let mut rng = bta_core::rng::JavaRandom::new(187);
            let drawn_from = out.len();
            for i in 0..copies {
                let offset = if i == 0 {
                    Vec3::ZERO
                } else if !block && effects.items_3d {
                    Vec3::Z * (0.1 * i as f32)
                } else {
                    Vec3::from_array(std::array::from_fn(|_| {
                        (rng.next_float() * 2. - 1.) * 0.2 / scale
                    }))
                };
                let base = basis * Mat4::from_translation(offset);
                if block {
                    push_block(
                        cache,
                        out,
                        assets,
                        (id, meta),
                        base,
                        u32::from(light) << 8,
                        tint,
                    );
                } else {
                    let mut m = Material::block(layer, light, false);
                    m.color = tint;
                    if assets.item_is_fullbright(stack.id) {
                        m.flags |= flags::FULLBRIGHT;
                    }
                    if effects.items_3d {
                        if let Some(bits) = atlas.icon_pixels.get(layer as usize) {
                            extrude(out, base, bits, m, None);
                        }
                    } else {
                        let uv = CORNERS.map(|[x, y]| [x as f32, y as f32]);
                        quad(
                            out,
                            uv.map(|[u, v]| base.transform_point3(Vec3::new(u - 0.5, 0.5 - v, 0.))),
                            uv,
                            m,
                        );
                    }
                }
            }
            // MODEL-06: a fading item is alpha-blended (`EntityRendererItem.render`).
            if e.fade_alpha < 1. {
                let mut faded: Vec<OverlayVertex> = out.drain(drawn_from..).collect();
                for v in &mut faded {
                    v.color[3] = (f32::from(v.color[3]) * e.fade_alpha.clamp(0., 1.)).round() as u8;
                }
                fading.extend(faded);
            }
        }
    }
    // EntityRendererSnowball: the projectile's item icon, turned to face the camera.
    let eye = camera.camera_pos.as_vec3();
    for e in &world.entities {
        let EntityAppearance::Projectile { item: id, scale } = e.kind else {
            continue;
        };
        let p = e.position.as_vec3();
        let to_cam = eye - p;
        let yaw = to_cam.x.atan2(to_cam.z).to_degrees();
        let basis =
            Mat4::from_translation(p) * ry(yaw) * Mat4::from_scale(Vec3::splat(0.5 * scale));
        item(
            cache,
            out,
            ctx,
            atlas,
            ItemDraw {
                id: Some(id),
                layer: atlas.item_layers.get(&id).copied().unwrap_or(0),
                meta: 0,
                base: basis,
                light: sample_light(p),
                hand: false,
                tint: [255; 4],
                normal_xform: None,
                nocked: None,
            },
        );
    }
    for e in &world.entities {
        use bta_world::entities::HostileKind;
        if !matches!(e.kind, EntityAppearance::Hostile(HostileKind::Skeleton)) {
            continue;
        }
        let Some(hand) = crate::entities_gpu::skeleton_item_pose(ctx, e) else {
            continue;
        };
        let id = bta_world::ids::TOOL_BOW;
        if let Some(&layer) = atlas.item_layers.get(&id) {
            item(
                cache,
                out,
                ctx,
                atlas,
                ItemDraw {
                    id: Some(id),
                    layer,
                    meta: 0,
                    base: hand * third_person_item(id, false),
                    light: crate::entities_gpu::entity_light(ctx, e, sample_light),
                    hand: false,
                    tint: [255; 4],
                    normal_xform: Some(Mat4::IDENTITY),
                    nocked: e.nocked.then_some(ARROW),
                },
            );
        }
    }
    for te in &effects.tile_entities {
        let TileEntityKind::Statue {
            material,
            facing,
            pose,
            held: Some(stack),
            ..
        } = &te.kind
        else {
            continue;
        };
        let p = Vec3::new(te.pos.x as f32, te.pos.y as f32, te.pos.z as f32);
        let Some(hand) =
            crate::entities_gpu::statue_item_attachment(assets, p, material, *facing, *pose)
        else {
            continue;
        };
        let layer = atlas
            .stack_layer(stack.id, stack.meta, world.source)
            .unwrap_or(0);
        item(
            cache,
            out,
            ctx,
            atlas,
            ItemDraw {
                id: Some(stack.id),
                layer,
                meta: stack.meta as u8,
                base: hand * equipment_display(assets, stack.id, stack.meta, false),
                light: sample_light(p),
                hand: false,
                tint: [255; 4],
                normal_xform: Some(Mat4::IDENTITY),
                nocked: None,
            },
        );
    }
    if let Some(player) = &effects.third_person_player {
        held_in_third_person(cache, out, ctx, atlas, player, sample_light);
    }
    let mut flashes = Vec::new();
    block_entities(cache, out, &mut flashes, ctx, sample_light);
    bobbers_and_cannonballs(out, ctx, sample_light);
    world::mob_fire(out, ctx);
    // Canvas and alpha-tested frames both write depth before translucent water.
    paintings(out, ctx, atlas, sample_light);
    blocks::basket_fills(out, effects, assets, |pos| {
        if let Some(source) = world.source {
            crate::mesher::basket_fill_lighting(source, pos, ctx.smooth_lighting, ctx.leaf_shadow)
        } else {
            let center = Vec3::new(pos.x as f32, pos.y as f32, pos.z as f32) + Vec3::splat(0.5);
            [(sample_light(center), 255); 4]
        }
    });
    blocks::flags_tile_entities(out, effects, eye, sample_light);
    sign_text(out, effects, assets, ctx.font, sample_light);
    let hand_start = out.len() as u32;
    if effects.photo_ortho.is_none() {
        held_item(cache, sample_light, ctx, atlas, out);
    }
    let hand_end = out.len() as u32;
    out.append(&mut fading);
    if effects.entity_shadows {
        shadows(out, ctx, sample_light);
    }
    world::statue_shadows(out, ctx, sample_light);
    crate::weather_gpu::precipitation(out, ctx, height, sample_light);
    world::mob_labels(out, ctx);
    let blend_end = out.len() as u32;
    let particle_light = |p: Vec3| {
        world.source.map_or_else(
            || sample_light(p),
            |source| source.entity_light(BlockPos::from_coords(p.as_dvec3().to_array())),
        )
    };
    let particles_end = crate::particles_gpu::particles(
        out,
        effects,
        camera.axes(),
        assets,
        &atlas.item_layers,
        &particle_light,
    );
    let footprints_end = out.len() as u32;
    for particle in &effects.particles {
        if let crate::ParticleKind::Rubyglass { face, seed } = particle.kind {
            crate::weather_gpu::rubyglass(out, particle.pos, seed, face);
        }
    }
    let rubyglass_end = out.len() as u32;
    out.append(&mut flashes);
    for bolt in &effects.lightning {
        crate::weather_gpu::lightning(out, bolt);
    }
    fireflies(out, ctx);
    let add_end = out.len() as u32;
    if let Some((pos, progress)) = effects.breaking.filter(|(_, p)| *p > 0.) {
        let bounds = world
            .selection
            .filter(|hit| hit.pos == pos)
            .and(world.selected_bounds)
            .unwrap_or([0., 0., 0., 1., 1., 1.]);
        cracks(out, pos, progress, bounds);
    }
    let mul_end = out.len() as u32;
    OverlayRanges {
        lines: 0..lines,
        outline: lines..outline_end,
        opaque: outline_end..hand_start,
        hand: hand_start..hand_end,
        blend: hand_end..blend_end,
        particles: blend_end..particles_end,
        footprints: particles_end..footprints_end,
        rubyglass: footprints_end..rubyglass_end,
        add: rubyglass_end..add_end,
        mul: add_end..mul_end,
    }
}

fn outlines_visible(show_hand: bool, effects: &FrameEffects) -> bool {
    (show_hand || effects.outline_during_zoom) && effects.photo_ortho.is_none()
}

/// RenderGlobal.drawTileSelectionBoxRaw draws a center square and four
/// trapezoids on each face of the unit cube, independent of selection bounds.
fn support_markers(out: &mut Vec<OverlayVertex>, world: &bta_world::World, pos: BlockPos) {
    use bta_world::Direction::*;
    let center = Vec3::new(pos.x as f32, pos.y as f32, pos.z as f32) + 0.5;
    for (face, right, up) in [
        (Up, Vec3::X, -Vec3::Z),
        (Down, -Vec3::X, Vec3::Z),
        (North, -Vec3::X, Vec3::Y),
        (South, Vec3::X, Vec3::Y),
        (West, Vec3::Z, Vec3::Y),
        (East, -Vec3::Z, Vec3::Y),
    ] {
        let (x, y, z) = face.normal();
        let origin = center + Vec3::new(x as f32, y as f32, z as f32) * 0.51;
        let [middle, top, bottom, left, right_side] =
            bta_world::sim::debug_face_support(world, pos, face);
        let mut draw = |points, color| push_quad(out, points, [[0.; 2]; 4], color, u32::MAX, 0);
        let corners = [-right + up, right + up, right - up, -right - up];
        let inner = corners.map(|v| origin + v * 0.26);
        let outer = corners.map(|v| origin + v * 0.51);
        draw(
            inner,
            if middle {
                [0, 255, 0, 64]
            } else {
                [255, 0, 0, 64]
            },
        );
        for (i, supported) in [top, right_side, bottom, left].into_iter().enumerate() {
            let j = (i + 1) % 4;
            let blue = if i % 2 == 0 { 128 } else { 255 };
            let red = if i == 0 && !face.is_horizontal() {
                128
            } else {
                0
            };
            let color = if supported {
                [red, 255, blue, 64]
            } else {
                [255, 0, blue, 64]
            };
            draw([outer[i], outer[j], inner[j], inner[i]], color);
        }
    }
}

/// Expand native screen-space line widths into quads on WebGPU.
fn push_selection(
    out: &mut Vec<OverlayVertex>,
    origin: Vec3,
    bounds: [f32; 6],
    value: f32,
    vp: Mat4,
    dimensions: [u32; 2],
) {
    let color = [0, 0, 0, ((0.35 + value * 0.3) * 255.).round() as u8];
    let mut edges = Vec::with_capacity(24);
    push_wire_box(&mut edges, origin, bounds, color);
    stroke_selection(
        out,
        edges
            .as_chunks::<2>()
            .0
            .iter()
            .map(|edge| [Vec3::from(edge[0].p), Vec3::from(edge[1].p)]),
        value,
        vp,
        dimensions,
    );
}

fn stroke_selection(
    out: &mut Vec<OverlayVertex>,
    edges: impl IntoIterator<Item = [Vec3; 2]>,
    value: f32,
    vp: Mat4,
    dimensions: [u32; 2],
) {
    let color = [0, 0, 0, ((0.35 + value * 0.3) * 255.).round() as u8];
    let view = glam::Vec2::new(dimensions[0] as f32, dimensions[1] as f32);
    let inverse = vp.inverse();
    for [from, to] in edges {
        let mut a = vp * from.extend(1.);
        let mut b = vp * to.extend(1.);
        // Clip against the reversed-Z near plane before perspective division.
        let (da, db) = (a.w - a.z, b.w - b.z);
        if da < 0. && db < 0. {
            continue;
        }
        if da < 0. {
            a = a.lerp(b, da / (da - db));
        } else if db < 0. {
            b = b.lerp(a, db / (db - da));
        }
        let project = |p: glam::Vec4| p.truncate().truncate() / p.w;
        let tangent = ((project(b) - project(a)) * view).normalize_or_zero();
        let normal = glam::Vec2::new(-tangent.y, tangent.x) * (value * 8.).max(1.) / view;
        let side = |p: glam::Vec4, sign: f32| {
            let world = inverse * (p + (normal * (sign * p.w)).extend(0.).extend(0.));
            world.truncate() / world.w
        };
        push_quad(
            out,
            [side(a, -1.), side(b, -1.), side(b, 1.), side(a, 1.)],
            [[0.; 2]; 4],
            color,
            u32::MAX,
            0,
        );
    }
}
