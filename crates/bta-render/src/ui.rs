use bytemuck::{Pod, Zeroable};

#[derive(Clone, Copy, Debug)]
pub enum UiTexture {
    Background,
    Font,
    Atlas(u16),
}

macro_rules! sprite_registry {
    ($($variant:ident => $key:literal),+) => {
        #[repr(u32)]
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum UiSprite { $($variant,)+ TitleBackdrop }
        impl UiSprite { pub(crate) const KEYS: &'static [&'static str] = &[$($key,)+]; }
    }
}
sprite_registry!(McLogo=>"mclogo", DirtBackground=>"background_dirt", Button=>"button",
    ButtonHighlighted=>"button_highlighted", ButtonDisabled=>"button_disabled", Hotbar=>"hotbar",
    HotbarSelection=>"hotbar_selection", HotbarSelector=>"hotbar_selector", Crosshair=>"crosshair",
    HeartContainer=>"heart_container", HeartFull=>"heart_full", HeartHalf=>"heart_half",
    ArmorEmpty=>"armor_empty", ArmorHalf=>"armor_half", ArmorFull=>"armor_full",
    AirFull=>"air_full", AirPop=>"air_pop", ContainerInventory=>"container_inventory",
    ContainerCrafting=>"container_crafting", ContainerFurnace=>"container_furnace",
    TooltipInner=>"tooltip_inner", TooltipBorder=>"tooltip_border");

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub(crate) struct Sprite {
    pub(crate) rect: [f32; 4],
    pub(crate) uv: [f32; 4],
    pub(crate) color: u32,
    kind: u32,
    pub(crate) layer: u32,
    repeat: [f32; 2],
    /// Projected block faces use a light multiplier and three affine depth terms.
    model: [f32; 4],
}
impl Sprite {
    pub(crate) fn new(rect: [f32; 4], uv: [f32; 4], color: [u8; 4], kind: u32, layer: u32) -> Self {
        Self {
            rect,
            uv,
            color: u32::from_le_bytes(color),
            kind,
            layer,
            repeat: [1.; 2],
            model: [1., 0., 0., 0.],
        }
    }
    pub(crate) fn fit_texture(&mut self, sizes: &[[f32; 2]]) {
        if matches!(self.kind, 4 | 6 | 11) {
            let [u, v] = sizes[self.layer as usize];
            self.uv[0] *= u;
            self.uv[2] *= u;
            self.uv[1] *= v;
            self.uv[3] *= v;
        }
    }
    pub(crate) fn inverted(&self) -> bool {
        self.kind == 6
    }
    pub(crate) fn posed_block(&self) -> bool {
        matches!(self.kind, 17 | 18)
    }
    /// For a [`UiDrawList::scissor`] marker, the `[x, y, w, h]` in target pixels that
    /// later sprites are clipped to.
    pub(crate) fn scissor(&self, (width, height): (u32, u32)) -> Option<[u32; 4]> {
        if self.kind != SCISSOR {
            return None;
        }
        let [x, y, w, h] = self.rect;
        let left = (x.max(0.) as u32).min(width);
        let top = (y.max(0.) as u32).min(height);
        let right = ((x + w).max(0.) as u32).clamp(left, width);
        let bottom = ((y + h).max(0.) as u32).clamp(top, height);
        Some([left, top, right - left, bottom - top])
    }
}
const FULL: [f32; 4] = [0., 0., 1., 1.];
/// [`Sprite`] kind that draws nothing and sets the scissor rectangle.
const SCISSOR: u32 = u32::MAX;
#[derive(Debug, Clone)]
enum Draw {
    Quad(Sprite),
    PosedBlock(Vec<Sprite>),
    Text {
        pos: [f32; 2],
        value: String,
        scale: f32,
        color: [u8; 4],
        centered: bool,
        shadow: bool,
        clip_y: Option<[f32; 2]>,
    },
    Preview(crate::entities_gpu::PreviewSpec),
    Nine {
        layer: u32,
        source: Option<[u32; 2]>,
        rect: [f32; 4],
        cuts: [f32; 4],
        scale: f32,
        color: [u8; 4],
    },
}
/// Ordered pixel-space draw commands. UV rectangles use [u0, v0, u1, v1].
#[derive(Default, Debug, Clone)]
pub struct UiDrawList {
    draws: Vec<Draw>,
}
#[derive(Clone, Copy)]
pub struct SlotRect {
    pub x: f32,
    pub y: f32,
    pub size: f32,
}
struct IsoBounds {
    from: [f32; 3],
    to: [f32; 3],
}

fn block_gui_matrix(slot: SlotRect, pose: bta_assets::models::ModelDisplayPos) -> glam::Mat4 {
    use glam::{Mat4, Vec3};
    let half = slot.size * 0.5;
    Mat4::from_translation(Vec3::new(slot.x + half, slot.y + half, half))
        * Mat4::from_scale(Vec3::new(slot.size, -slot.size, slot.size))
        * crate::overlay::block_display_matrix(pose, false)
}

fn project_block_model(
    model: &bta_assets::models::BakedModel,
    pose: bta_assets::models::ModelDisplayPos,
    top_tint: [u8; 4],
    side_tint: [u8; 4],
    slot: SlotRect,
) -> Vec<Sprite> {
    use crate::mesh::AXES;
    use glam::{Mat4, Quat, Vec3};

    let model_matrix = block_gui_matrix(slot, pose);
    let inventory_lights = [
        Vec3::new(0.2, 1., -0.7).normalize(),
        Vec3::new(-0.2, 1., 0.7).normalize(),
    ];
    let normal_matrix = (Mat4::from_rotation_y(-30_f32.to_radians())
        * Mat4::from_rotation_x(155_f32.to_radians()))
    .inverse()
        * model_matrix;
    let mut sprites = Vec::new();
    let mut min_depth = f32::INFINITY;
    let mut max_depth = f32::NEG_INFINITY;
    for element in &model.elements {
        let from = Vec3::from(element.from);
        let delta = Vec3::from(element.to) - from;
        let transform_element = |point: Vec3| {
            let Some(rotation) = &element.rotation else {
                return point;
            };
            let axis = [Vec3::X, Vec3::Y, Vec3::Z][usize::from(rotation.axis)];
            let pivot = Vec3::from(rotation.origin);
            let scale = if rotation.rescale {
                let fraction = (45. - ((rotation.angle + 90.) % 90. - 45.).abs()) / 45.;
                axis + (Vec3::ONE - axis) * (1. + fraction * fraction).sqrt()
            } else {
                Vec3::ONE
            };
            pivot
                + Quat::from_axis_angle(axis, rotation.angle.to_radians())
                    * ((point - pivot) * scale)
        };
        for (direction, face) in element.faces.iter().enumerate() {
            let Some(face) = face else { continue };
            let [axis, u, v] = AXES[direction];
            let [p, pu, pv] = [[0., 0.], [1., 0.], [0., 1.]].map(|[x, y]| {
                let mut point = from;
                point[axis] += (direction % 2) as f32 * delta[axis];
                point[u] += x * delta[u];
                point[v] += y * delta[v];
                transform_element(point) / 16. - 0.5
            });
            let winding = if matches!(direction, 1 | 2 | 5) {
                -1.
            } else {
                1.
            };
            let normal = if element.shade {
                (pu - p).cross(pv - p) * winding
            } else {
                Vec3::Y
            };
            let [p, pu, pv] = [p, pu, pv].map(|point| model_matrix.transform_point3(point));
            let u_axis = pu - p;
            let v_axis = pv - p;
            if u_axis.cross(v_axis).z * winding >= 0. {
                continue;
            }
            let light_normal = normal_matrix.transform_vector3(normal).normalize_or_zero();
            let shade = (0.4
                + inventory_lights
                    .iter()
                    .map(|&light| 0.5 * light.dot(light_normal).max(0.))
                    .sum::<f32>())
            .min(1.);
            let [uv0, _, uv2, _] = crate::mesher::face_uvs(*face, direction);
            let tint = if face.tint_index < 0 {
                [255; 4]
            } else if direction == 1 {
                top_tint
            } else {
                side_tint
            };
            let mut sprite = Sprite::new(
                [p.x, p.y, u_axis.x, u_axis.y],
                [uv0[0], uv0[1], uv2[0], uv2[1]],
                tint,
                if (face.rotation / 90).is_multiple_of(2) {
                    17
                } else {
                    18
                },
                u32::from(face.layer),
            );
            sprite.repeat = [v_axis.x, v_axis.y];
            sprite.model = [shade, p.z, u_axis.z, v_axis.z];
            for z in [p.z, pu.z, pv.z, p.z + u_axis.z + v_axis.z] {
                min_depth = min_depth.min(z);
                max_depth = max_depth.max(z);
            }
            sprites.push(sprite);
        }
    }
    let depth_range = max_depth - min_depth;
    for sprite in &mut sprites {
        if depth_range > 0. {
            sprite.model[1] = (sprite.model[1] - min_depth) / depth_range;
            sprite.model[2] /= depth_range;
            sprite.model[3] /= depth_range;
        } else {
            sprite.model[1..].fill(0.);
        }
    }
    sprites
}

impl UiDrawList {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn clear(&mut self) {
        self.draws.clear()
    }
    pub(crate) fn opaque_background(&self, width: u32, height: u32, texture_opaque: bool) -> bool {
        let Some(Draw::Quad(s)) = self.draws.first() else {
            return false;
        };
        let [x, y, w, h] = s.rect;
        (s.kind == 0 || s.kind == 1 && texture_opaque)
            && s.color >> 24 == 255
            && x <= 0.
            && y <= 0.
            && x + w >= width as f32
            && y + h >= height as f32
    }
    /// Apply the GUI light multiplier to every face, including unmasked texels.
    pub fn with_block_brightness(&mut self, brightness: f32, draw: impl FnOnce(&mut Self)) {
        let first = self.draws.len();
        draw(self);
        if brightness != 1.0 {
            for draw in &mut self.draws[first..] {
                match draw {
                    Draw::Quad(sprite) => sprite.model[0] *= brightness,
                    Draw::PosedBlock(faces) => {
                        for sprite in faces {
                            sprite.model[0] *= brightness;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn quad(&mut self, rect: [f32; 4], uv: [f32; 4], color: [u8; 4], kind: u32, layer: u32) {
        self.draws
            .push(Draw::Quad(Sprite::new(rect, uv, color, kind, layer)));
    }
    /// `Scissor.enable(x, y, w, h)` in pixels, or `Scissor.disable()` for `None`.
    pub fn scissor(&mut self, rect: Option<[f32; 4]>) {
        let rect = rect.unwrap_or([0., 0., f32::MAX, f32::MAX]);
        self.quad(rect, FULL, [0; 4], SCISSOR, 0);
    }
    pub fn rect(&mut self, rect: [f32; 4], rgba: [u8; 4]) {
        self.quad(rect, FULL, rgba, 0, 0);
    }
    /// Fade from the supplied color to transparent as u + v runs from 0 to 1.
    /// Varying both axes produces the triangular corner fades in ScreenAchievements.
    pub fn linear_fade(&mut self, rect: [f32; 4], uv: [f32; 4], color: [u8; 4]) {
        self.quad(rect, uv, color, 20, 0);
    }
    pub fn textured_rect(
        &mut self,
        rect: [f32; 4],
        texture: UiTexture,
        uv: [f32; 4],
        rgba: [u8; 4],
    ) {
        let (k, l) = match texture {
            UiTexture::Background => (1, 0),
            UiTexture::Font => (2, 0),
            UiTexture::Atlas(l) => (3, l.into()),
        };
        self.quad(rect, uv, rgba, k, l);
    }
    pub fn font_page(&mut self, rect: [f32; 4], page: u8, uv: [f32; 4], tint: [u8; 4]) {
        self.quad(rect, uv, tint, 2, u32::from(page));
    }

    pub fn atlas_icon(&mut self, rect: [f32; 4], layer: u16) {
        self.textured_rect(rect, UiTexture::Atlas(layer), FULL, [255; 4]);
    }
    pub fn sprite(&mut self, sprite: UiSprite, x: f32, y: f32, w: f32, h: f32, tint: [u8; 4]) {
        let k = if sprite == UiSprite::TitleBackdrop {
            5
        } else {
            4
        };
        self.quad([x, y, w, h], FULL, tint, k, sprite as u32)
    }
    pub fn sprite_uv(&mut self, sprite: UiSprite, rect: [f32; 4], uv: [f32; 4], tint: [u8; 4]) {
        self.quad(
            rect,
            uv,
            tint,
            if sprite == UiSprite::TitleBackdrop {
                10
            } else {
                4
            },
            sprite as u32,
        )
    }
    /// Source border widths [left, top, right, bottom], in logical pixels.
    pub fn nine_slice(
        &mut self,
        sprite: UiSprite,
        rect: [f32; 4],
        cuts: [f32; 4],
        scale: f32,
        tint: [u8; 4],
    ) {
        self.draws.push(Draw::Nine {
            layer: sprite as u32,
            source: None,
            rect,
            cuts,
            scale,
            color: tint,
        });
    }
    /// Draw TooltipElement's tiled inner and independently padded border sprites.
    pub fn tooltip_background(
        &mut self,
        index: usize,
        style: &bta_assets::TooltipStyle,
        rect: [f32; 4],
        scale: f32,
    ) {
        use bta_assets::SpriteScaling;
        let [x, y, w, h] = rect;
        let [l, t, r, b] = style.padding.map(|n| n * scale);
        let border = [x - l, y - t, w + l + r, h + t + b];
        let first = (UiSprite::KEYS.len() + 2 * index) as u32;
        for (layer, rect, scaling) in [
            (first, rect, style.inner_scaling),
            (first + 1, border, style.border_scaling),
        ] {
            let (width, height, cuts) = match scaling {
                SpriteScaling::Stretch => {
                    self.quad(rect, FULL, [255; 4], 4, layer);
                    continue;
                }
                SpriteScaling::Tile { width, height } => (width, height, [0.; 4]),
                SpriteScaling::NineSlice {
                    width,
                    height,
                    left,
                    top,
                    right,
                    bottom,
                } => (width, height, [left, top, right, bottom].map(|n| n as f32)),
            };
            self.draws.push(Draw::Nine {
                layer,
                source: Some([width, height]),
                rect,
                cuts,
                scale,
                color: [255; 4],
            });
        }
    }
    /// 3D player model like `GuiInventory.drawPlayerModel`: feet at `(x, y)` in
    /// pixels, `scale` pixels per block (BTA uses 30 GUI px), and the mouse
    /// offset from the model's eyes, which turns the body and head.
    pub fn player_preview(&mut self, x: f32, y: f32, scale: f32, mouse_dx: f32, mouse_dy: f32) {
        self.draws
            .push(Draw::Preview(crate::entities_gpu::PreviewSpec {
                mob: None,
                feet: [x, y],
                scale,
                mouse: [mouse_dx, mouse_dy],
            }));
    }
    /// GuidebookPageMob uses logical GUI coordinates for both page and cursor.
    pub fn mob_preview(
        &mut self,
        species: bta_world::entities::MobSpecies,
        variant: u8,
        [x, y]: [f32; 2],
        [mx, my]: [f32; 2],
        gui_scale: f32,
    ) {
        let feet = [x + 34., y + 76.];
        self.draws
            .push(Draw::Preview(crate::entities_gpu::PreviewSpec {
                mob: Some((species, variant)),
                feet: feet.map(|n| n * gui_scale),
                scale: 30. * gui_scale,
                mouse: [
                    feet[0] - mx.trunc(),
                    feet[1] - 27.777779 * species.properties().height - my.trunc(),
                ],
            }));
    }
    pub(crate) fn previews(&self) -> impl Iterator<Item = crate::entities_gpu::PreviewSpec> + '_ {
        self.draws.iter().filter_map(|d| match d {
            Draw::Preview(p) => Some(*p),
            _ => None,
        })
    }
    pub fn crosshair_inverted(&mut self, x: f32, y: f32, size: f32) {
        self.quad(
            [x, y, size, size],
            FULL,
            [255; 4],
            6,
            UiSprite::Crosshair as u32,
        );
    }
    pub fn iso_block_icon(
        &mut self,
        top_layer: u16,
        left_layer: u16,
        right_layer: u16,
        top_tint: [u8; 4],
        side_tint: [u8; 4],
        slot: SlotRect,
    ) {
        let SlotRect { x, y, size } = slot;
        for (kind, layer, tint) in [
            (7, top_layer, top_tint),
            (8, left_layer, side_tint),
            (9, right_layer, side_tint),
        ] {
            self.quad([x, y, size, size], FULL, tint, kind, u32::from(layer));
        }
    }
    /// Draw an arbitrary `[x0..x1, y0..y1, z0..z1]` cuboid inside a slot rect `[x, y, size, size]`
    /// using the exact same isometric projection as `iso_block_icon`.
    fn iso_cuboid(
        &mut self,
        bounds: IsoBounds,
        top: Option<(u16, [f32; 4], [u8; 4])>,
        left: Option<(u16, [f32; 4], [u8; 4])>,
        right: Option<(u16, [f32; 4], [u8; 4])>,
        slot: SlotRect,
    ) {
        let SlotRect { x, y, size } = slot;
        let IsoBounds { from, to } = bounds;
        let [x0, y0, z0] = from;
        let [x1, y1, z1] = to;
        let dx = (x1 - x0).max(0.0);
        let dy = (y1 - y0).max(0.0);
        let dz = (z1 - z0).max(0.0);
        // Exact BTA ItemModelBlock.renderGui: Rx(30°) * Ry(225°) * S(0.625).
        // Visible faces: +Y (top), +X East (left on screen), -Z North (right on screen).
        let pt = |bx: f32, by: f32, bz: f32| {
            [
                x + size * (0.5 - 0.441_941_74 * (bx + bz - 1.0)),
                y + size * (0.5 - 0.541_265_9 * (by - 0.5) + 0.220_970_87 * (bx - bz)),
            ]
        };
        if let Some((layer, uv, tint)) = top
            && dx > 0.0
            && dz > 0.0
        {
            let o = pt(x0, y1, z0);
            self.quad(
                [o[0], o[1], size * dx, size * dz],
                uv,
                tint,
                14,
                u32::from(layer),
            );
        }
        if let Some((layer, uv, tint)) = left
            && dz > 0.0
            && dy > 0.0
        {
            let o = pt(x1, y1, z1);
            self.quad(
                [o[0], o[1], size * dz, size * dy],
                uv,
                tint,
                15,
                u32::from(layer),
            );
        }
        if let Some((layer, uv, tint)) = right
            && dx > 0.0
            && dy > 0.0
        {
            let o = pt(x1, y1, z0);
            self.quad(
                [o[0], o[1], size * dx, size * dy],
                uv,
                tint,
                16,
                u32::from(layer),
            );
        }
    }
    /// Draw a 3D isometric inventory icon for `(block_id, meta)` using its real Dragonfly
    /// `BakedModel` cuboids (slabs, stairs, snow/ash layers, fences, trapdoors, farmland,
    /// chests, beds, etc.). Returns `false` if the block renders as a flat 2D sprite instead.
    pub fn iso_block_model(
        &mut self,
        assets: &bta_assets::PreparedAssets,
        block_id: u16,
        meta: u8,
        top_tint: [u8; 4],
        side_tint: [u8; 4],
        slot: SlotRect,
    ) -> bool {
        self.iso_block_model_for(
            assets,
            block_id,
            meta,
            assets.visuals.get(usize::from(block_id), meta),
            top_tint,
            side_tint,
            slot,
        )
    }
    #[allow(clippy::too_many_arguments)]
    pub fn iso_block_model_for(
        &mut self,
        assets: &bta_assets::PreparedAssets,
        block_id: u16,
        meta: u8,
        vis: &bta_assets::models::BlockVisual,
        top_tint: [u8; 4],
        side_tint: [u8; 4],
        slot: SlotRect,
    ) -> bool {
        use bta_assets::models::{Archetype, NO_MODEL};
        if let Some(pose) = assets.pack_block_display(vis, "gui")
            && let Some(model) = assets.visuals.model(vis)
        {
            self.draws.push(Draw::PosedBlock(project_block_model(
                model, pose, top_tint, side_tint, slot,
            )));
            return true;
        }
        match vis.archetype {
            Archetype::Empty
            | Archetype::Cross
            | Archetype::Torch
            | Archetype::Door
            | Archetype::Rail
            | Archetype::Fire
            | Archetype::Wire => return false,
            _ => {}
        }
        // Extra Y quarter-turns relative to DEFAULT_BLOCK_GUI (Ry=225°).
        // E.g. stairs.json uses Ry=135° -> -90° -> 3 clockwise steps around +Y: (x,z) -> (1-z,x).
        let gui_transform = assets
            .registry
            .item_models
            .iter()
            .find(|m| m.item_id == block_id)
            .and_then(|m| m.gui_transform.as_ref());
        // Stock piston bases and the inactive brazier need the compiled JSON
        // model: face UV rotation and the inverted inner cuboid. Other stock
        // JSON blocks keep the previous cuboid icon path.
        if matches!(block_id, 520 | 521 | 524 | 631)
            && let Some(transform) = gui_transform
            && let Some(model) = assets.visuals.model(vis)
            && !model.elements.is_empty()
        {
            let pose = bta_assets::models::ModelDisplayPos {
                // DisplayPos stores translations already divided by 16.
                translation: transform.translation.map(|value| value * 16.),
                rotation: transform.rotation,
                scale: transform.scale,
            };
            self.draws.push(Draw::PosedBlock(project_block_model(
                model, pose, top_tint, side_tint, slot,
            )));
            return true;
        }
        let gui_ry = gui_transform.map_or(225.0, |g| g.rotation[1]);
        let slot = if let Some(transform) = gui_transform {
            // The GUI matrix scales X by the slot size and Y by its negative
            // before applying the model's translation.
            SlotRect {
                x: slot.x + transform.translation[0] * slot.size,
                y: slot.y - transform.translation[1] * slot.size,
                ..slot
            }
        } else {
            slot
        };
        let turns = (((gui_ry - 225.0) / 90.0).round() as i32).rem_euclid(4);
        let rot_box = |from: [f32; 3], to: [f32; 3]| -> ([f32; 3], [f32; 3]) {
            let [x0, y0, z0] = from;
            let [x1, y1, z1] = to;
            match turns {
                // +90° (Ry=315°): (x, z) -> (z, 1 - x)
                1 => ([z0, y0, 1.0 - x1], [z1, y1, 1.0 - x0]),
                // +180° (Ry=45°): (x, z) -> (1 - x, 1 - z)
                2 => ([1.0 - x1, y0, 1.0 - z1], [1.0 - x0, y1, 1.0 - z0]),
                // -90° (Ry=135°, e.g. stairs): (x, z) -> (1 - z, x)
                3 => ([1.0 - z1, y0, x0], [1.0 - z0, y1, x1]),
                _ => (from, to),
            }
        };
        // Face index mapping for (East=+X screen-left, North=-Z screen-right) after `turns`:
        // 2=North(-Z), 3=South(+Z), 4=West(-X), 5=East(+X).
        let (left_face_idx, right_face_idx) = match turns {
            1 => (3, 5), // +90°: +Z -> +X, +X -> -Z
            2 => (4, 3), // +180°: -X -> +X, +Z -> -Z
            3 => (2, 4), // -90° (Ry=135°): -Z -> +X, -X -> -Z
            _ => (5, 2), // 0° (Ry=225°): +X -> +X, -Z -> -Z
        };
        if vis.model != NO_MODEL
            && let Some(model) = assets.visuals.models.get(vis.model as usize)
            && !model.elements.is_empty()
        {
            let boxes: Vec<_> = model
                .elements
                .iter()
                .map(|e| {
                    let raw_from = e.from.map(|v| (v / 16.0).clamp(0.0, 1.0));
                    let raw_to = e.to.map(|v| (v / 16.0).clamp(0.0, 1.0));
                    let (from, to) = rot_box(raw_from, raw_to);
                    // View depth z2 = 0.3125 * y_mid + 0.38273 * (x_mid - z_mid) (larger = closer).
                    let depth = 0.3125 * (from[1] + to[1])
                        + 0.382_732_8 * ((from[0] + to[0]) - (from[2] + to[2]));
                    (e, from, to, depth)
                })
                .collect();
            let mut order: Vec<usize> = (0..boxes.len()).collect();
            order.sort_by(|&a, &b| boxes[a].3.total_cmp(&boxes[b].3));
            for idx in order {
                let (e, from, to, _) = boxes[idx];
                let face = |fi: usize, tint: [u8; 4]| {
                    e.faces[fi].map(|f| {
                        let mut uv = f.uv.map(|v| v / 16.0);
                        if fi == 1 && (turns == 1 || turns == 3) {
                            uv = [uv[1], uv[0], uv[3], uv[2]];
                        }
                        let t = if f.tint_index >= 0 { tint } else { [255; 4] };
                        (f.layer, uv, t)
                    })
                };
                self.iso_cuboid(
                    IsoBounds { from, to },
                    face(1, top_tint),
                    face(left_face_idx, side_tint),
                    face(right_face_idx, side_tint),
                    slot,
                );
            }
            return true;
        }
        let s = vis.side_layers;
        let top_l = s[1];
        let left_l = s[left_face_idx];
        let right_l = s[right_face_idx];
        match vis.archetype {
            Archetype::Slab => {
                self.iso_cuboid(
                    IsoBounds {
                        from: [0.0, 0.0, 0.0],
                        to: [1.0, 0.5, 1.0],
                    },
                    Some((top_l, FULL, top_tint)),
                    Some((left_l, [0.0, 0.5, 1.0, 1.0], side_tint)),
                    Some((right_l, [0.0, 0.5, 1.0, 1.0], side_tint)),
                    slot,
                );
            }
            Archetype::Stairs => {
                // Back-to-front under Ry=135°: lower slab first (depth 0.156),
                // then upper step on top of its back-left half (depth 0.277).
                self.iso_cuboid(
                    IsoBounds {
                        from: [0.0, 0.0, 0.0],
                        to: [1.0, 0.5, 1.0],
                    },
                    Some((top_l, FULL, top_tint)),
                    Some((left_l, [0.0, 0.5, 1.0, 1.0], side_tint)),
                    Some((right_l, [0.0, 0.5, 1.0, 1.0], side_tint)),
                    slot,
                );
                self.iso_cuboid(
                    IsoBounds {
                        from: [0.0, 0.5, 0.5],
                        to: [1.0, 1.0, 1.0],
                    },
                    Some((top_l, [0.0, 0.5, 1.0, 1.0], top_tint)),
                    Some((left_l, [0.0, 0.0, 0.5, 0.5], side_tint)),
                    Some((right_l, [0.0, 0.0, 1.0, 0.5], side_tint)),
                    slot,
                );
            }
            Archetype::Layer => {
                let h = (f32::from((meta & 7) + 1) / 8.0).clamp(0.125, 1.0);
                self.iso_cuboid(
                    IsoBounds {
                        from: [0.0, 0.0, 0.0],
                        to: [1.0, h, 1.0],
                    },
                    Some((top_l, FULL, top_tint)),
                    Some((left_l, [0.0, 1.0 - h, 1.0, 1.0], side_tint)),
                    Some((right_l, [0.0, 1.0 - h, 1.0, 1.0], side_tint)),
                    slot,
                );
            }
            Archetype::Trapdoor => {
                self.iso_cuboid(
                    IsoBounds {
                        from: [0.0, 0.0, 0.0],
                        to: [1.0, 0.1875, 1.0],
                    },
                    Some((top_l, FULL, top_tint)),
                    Some((left_l, [0.0, 0.8125, 1.0, 1.0], side_tint)),
                    Some((right_l, [0.0, 0.8125, 1.0, 1.0], side_tint)),
                    slot,
                );
            }
            Archetype::Fence => {
                for [z0, z1] in [[0.0625, 0.3125], [0.6875, 0.9375]] {
                    self.iso_cuboid(
                        IsoBounds {
                            from: [0.375, 0.0, z0],
                            to: [0.625, 1.0, z1],
                        },
                        Some((top_l, [0.375, z0, 0.625, z1], top_tint)),
                        Some((left_l, [0.375, 0.0, 0.625, 1.0], side_tint)),
                        Some((right_l, [z0, 0.0, z1, 1.0], side_tint)),
                        slot,
                    );
                }
                for [y0, y1] in [[0.375, 0.5625], [0.75, 0.9375]] {
                    self.iso_cuboid(
                        IsoBounds {
                            from: [0.4375, y0, 0.0],
                            to: [0.5625, y1, 1.0],
                        },
                        Some((top_l, [0.4375, 0.0, 0.5625, 1.0], top_tint)),
                        Some((left_l, [0.4375, 1.0 - y1, 0.5625, 1.0 - y0], side_tint)),
                        Some((right_l, [0.0, 1.0 - y1, 1.0, 1.0 - y0], side_tint)),
                        slot,
                    );
                }
            }
            _ => {
                self.iso_block_icon(top_l, left_l, right_l, top_tint, side_tint, slot);
            }
        }
        true
    }
    pub fn text(&mut self, pos: [f32; 2], text: &str, scale: f32, color: [u8; 4]) {
        self.draws.push(Draw::Text {
            pos,
            value: text.into(),
            scale,
            color,
            centered: false,
            shadow: false,
            clip_y: None,
        });
    }
    pub fn text_shadow(&mut self, pos: [f32; 2], text: &str, scale: f32, color: [u8; 4]) {
        self.draws.push(Draw::Text {
            pos,
            value: text.into(),
            scale,
            color,
            centered: false,
            shadow: true,
            clip_y: None,
        });
    }
    /// Vertical viewport in device pixels, for scrolling text grids.
    pub fn text_shadow_clipped(
        &mut self,
        pos: [f32; 2],
        text: &str,
        scale: f32,
        color: [u8; 4],
        clip_y: [f32; 2],
    ) {
        self.draws.push(Draw::Text {
            pos,
            value: text.into(),
            scale,
            color,
            centered: false,
            shadow: true,
            clip_y: Some(clip_y),
        });
    }
    pub fn text_centered(&mut self, pos: [f32; 2], text: &str, scale: f32, color: [u8; 4]) {
        self.draws.push(Draw::Text {
            pos,
            value: text.into(),
            scale,
            color,
            centered: true,
            shadow: false,
            clip_y: None,
        });
    }
    pub(crate) fn resolve(
        &self,
        assets: &bta_assets::PreparedAssets,
        font: bta_assets::FontChoice,
        out: &mut Vec<Sprite>,
    ) {
        let gui = &assets.gui_sprites;
        let depth_step = 1. / self.draws.len().max(1) as f32;
        for (index, draw) in self.draws.iter().enumerate() {
            match draw {
                Draw::Quad(s) => out.push(*s),
                Draw::PosedBlock(faces) => {
                    for &face in faces {
                        let mut face = face;
                        for depth in &mut face.model[1..] {
                            *depth *= depth_step * 0.8;
                        }
                        face.model[1] += depth_step * (index as f32 + 0.1);
                        out.push(face);
                    }
                }
                Draw::Preview(_) => {}
                Draw::Text {
                    pos,
                    value,
                    scale,
                    color,
                    centered,
                    shadow,
                    clip_y,
                } => {
                    for (row, line) in value.split('\n').enumerate() {
                        let x = if *centered {
                            pos[0] - 0.5 * measure_text(assets, font, line, *scale)
                        } else {
                            pos[0]
                        };
                        let y = pos[1] + row as f32 * 8. * scale;
                        let first = out.len();
                        ui_text_run(out, (assets, font), line, [x, y], *scale, *color, *shadow);
                        if let Some([top, bottom]) = *clip_y {
                            for sprite in &mut out[first..] {
                                let y = sprite.rect[1];
                                let h = sprite.rect[3];
                                let from = y.max(top);
                                let to = (y + h).min(bottom);
                                if to <= from {
                                    sprite.rect[3] = 0.;
                                    continue;
                                }
                                let dv = (sprite.uv[3] - sprite.uv[1]) / h;
                                sprite.uv[3] = sprite.uv[1] + (to - y) * dv;
                                sprite.uv[1] += (from - y) * dv;
                                sprite.rect[1] = from;
                                sprite.rect[3] = to - from;
                            }
                        }
                    }
                }
                Draw::Nine {
                    layer,
                    source,
                    rect: [x, y, w, h],
                    cuts: [l, t, r, b],
                    scale,
                    color,
                } => {
                    let Some([width, height]) = source.or_else(|| {
                        UiSprite::KEYS
                            .get(*layer as usize)
                            .and_then(|key| gui.get(key))
                            .map(|image| [image.width, image.height])
                    }) else {
                        continue;
                    };
                    if !scale.is_finite() || *scale <= 0. {
                        continue;
                    }
                    let axis = |start: f32, len: f32, source: u32, a: f32, b: f32| {
                        let src = source.max(1) as f32;
                        let s = scale.min(len / (a + b).max(1.)).max(0.);
                        (
                            [start, start + a * s, start + len - b * s, start + len],
                            [0., a / src, 1. - b / src, 1.],
                        )
                    };
                    let (xs, us) = axis(*x, *w, width, *l, *r);
                    let (ys, vs) = axis(*y, *h, height, *t, *b);
                    for j in 0..3 {
                        for i in 0..3 {
                            let rect = [xs[i], ys[j], xs[i + 1] - xs[i], ys[j + 1] - ys[j]];
                            if rect[2] > 0. && rect[3] > 0. {
                                let mut tile = Sprite::new(
                                    rect,
                                    [us[i], vs[j], us[i + 1], vs[j + 1]],
                                    *color,
                                    11,
                                    *layer,
                                );
                                if i == 1 {
                                    tile.repeat[0] =
                                        rect[2] / ((width as f32 - l - r).max(1.) * scale);
                                }
                                if j == 1 {
                                    tile.repeat[1] =
                                        rect[3] / ((height as f32 - t - b).max(1.) * scale);
                                }
                                out.push(tile);
                            }
                        }
                    }
                }
            }
        }
    }
}
const ITALIC: u8 = 1;
const UNDERLINE: u8 = 2;
const STRIKE: u8 = 4;
const BOLD: u8 = 8;
const OBFUSCATED: u8 = 16;
const OUTLINE: u8 = 32;
const SHADOW: u8 = 128;

#[derive(Clone, Copy)]
struct TextStyle {
    tint: [u8; 4],
    flags: u8,
}

fn styled_chars<'a>(
    text: &'a str,
    palette: &'a [[u8; 4]; 16],
    base: [u8; 4],
) -> impl Iterator<Item = (char, TextStyle)> + 'a {
    let default = TextStyle {
        tint: base,
        flags: 0,
    };
    let mut style = default;
    let mut stack = Vec::new();
    let mut chars = text.chars().peekable();
    std::iter::from_fn(move || {
        while let Some(ch) = chars.next() {
            if ch != '§' {
                return Some((ch, style));
            }
            match chars.peek().copied() {
                Some(code @ ('0'..='9' | 'a'..='f')) => {
                    let color = palette[code.to_digit(16).unwrap() as usize];
                    style.tint = [
                        color[0],
                        color[1],
                        color[2],
                        if base[3] == 0 { 255 } else { base[3] },
                    ];
                }
                Some('<') => {
                    let mut tail = chars.clone().skip(1);
                    let mut hex = String::new();
                    let mut closed = false;
                    for c in tail.by_ref().take(8) {
                        if c == '>' {
                            closed = true;
                            break;
                        }
                        hex.push(c);
                    }
                    if !closed {
                        return Some((ch, style));
                    }
                    let packed = if hex.bytes().all(|c| c.is_ascii_hexdigit()) {
                        u32::from_str_radix(&hex, 16).unwrap_or(0)
                    } else {
                        0xffffff
                    };
                    let [a, r, g, b] = packed.to_be_bytes();
                    style.tint = [r, g, b, if a == 0 { base[3] } else { a }];
                    chars.by_ref().find(|&c| c == '>');
                    continue;
                }
                Some('k') => style.flags |= OBFUSCATED,
                Some('l') => style.flags |= BOLD,
                Some('m') => style.flags |= STRIKE,
                Some('n') => style.flags |= UNDERLINE,
                Some('o') => style.flags |= ITALIC,
                Some('p') => style.flags |= OUTLINE,
                Some('r') => style = default,
                Some('+') => {
                    if stack.len() < 31 {
                        stack.push(style);
                    }
                }
                Some('-') => {
                    if let Some(previous) = stack.pop() {
                        style = previous;
                    }
                }
                _ => return Some((ch, style)),
            }
            chars.next();
        }
        None
    })
}

pub(crate) fn text_run(
    out: &mut Vec<Sprite>,
    (assets, font): (&bta_assets::PreparedAssets, bta_assets::FontChoice),
    text: &str,
    [mut x, y]: [f32; 2],
    scale: f32,
    base: [u8; 4],
    shadow: bool,
) {
    for (ch, style) in styled_chars(text, &assets.chat_colors, base) {
        if let Some(g) = glyph(assets, font, ch) {
            let mut tint = style.tint;
            if shadow {
                for c in &mut tint[..3] {
                    *c /= 4;
                }
            }
            if g.width_px > 0. {
                out.push(Sprite::new(
                    [x, y, g.width_px * scale, g.height_px * scale],
                    [g.u0, g.v0, g.u1, g.v1],
                    tint,
                    2,
                    u32::from(g.page),
                ));
            }
            x += (g.advance_px + f32::from(style.flags & BOLD != 0)) * scale;
        }
    }
}

fn ui_text_run(
    out: &mut Vec<Sprite>,
    (assets, font): (&bta_assets::PreparedAssets, bta_assets::FontChoice),
    text: &str,
    [mut x, y]: [f32; 2],
    scale: f32,
    base: [u8; 4],
    shadow: bool,
) {
    for (ch, style) in styled_chars(text, &assets.chat_colors, base) {
        let Some(glyph) = glyph(assets, font, ch) else {
            continue;
        };
        if glyph.width_px > 0.0 {
            let mut sprite = Sprite::new(
                [x, y, glyph.width_px * scale, glyph.height_px * scale],
                [glyph.u0, glyph.v0, glyph.u1, glyph.v1],
                style.tint,
                19,
                u32::from(glyph.page),
            );
            sprite.repeat[0] = scale;
            sprite.model[0] = f32::from(style.flags | if shadow { SHADOW } else { 0 });
            out.push(sprite);
        }
        x += (glyph.advance_px + f32::from(style.flags & BOLD != 0)) * scale;
    }
}

pub(crate) fn glyph(
    assets: &bta_assets::PreparedAssets,
    font: bta_assets::FontChoice,
    ch: char,
) -> Option<bta_assets::GlyphInfo> {
    if assets.font.page_count > 0 {
        return assets.font_glyph(font, ch);
    }
    let id = u8::try_from(ch as u32).unwrap_or(b'?');
    let u = f32::from(id % 16) / 16.;
    let v = f32::from(id / 16) / 16.;
    Some(bta_assets::GlyphInfo {
        page: 0,
        u0: u,
        v0: v,
        u1: u + 1. / 16.,
        v1: v + 1. / 16.,
        height_px: 8.,
        width_px: if ch == ' ' { 0. } else { 8. },
        advance_px: 8.,
    })
}
pub(crate) fn measure_text(
    assets: &bta_assets::PreparedAssets,
    font: bta_assets::FontChoice,
    text: &str,
    scale: f32,
) -> f32 {
    let mut chars = text.chars().peekable();
    let mut width = 0.;
    while let Some(ch) = chars.next() {
        if ch == '§' {
            if chars
                .next_if(|c| "0123456789abcdefklmnopr+-".contains(*c))
                .is_some()
            {
                continue;
            }
            if chars.peek() == Some(&'<') && chars.clone().any(|c| c == '>') {
                chars.by_ref().find(|&c| c == '>');
                continue;
            }
        }
        width += glyph(assets, font, ch).map_or(0.0, |g| g.advance_px);
    }
    width * scale
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_formatting_and_pack_gui_transforms() {
        {
            let mut palette = [[0; 4]; 16];
            palette[5] = [70, 80, 90, 255];
            let base = [8, 9, 10, 212];
            let text = "§lA§+§<DC3407>§oB§-C§5D§rE§<a112233>F§<bad-token>G";
            let read = styled_chars(text, &palette, base)
                .map(|(ch, style)| (ch, style.tint, style.flags))
                .collect::<Vec<_>>();
            assert_eq!(
                &read[..6],
                &[
                    ('A', base, BOLD),
                    ('B', [220, 52, 7, 212], BOLD | ITALIC),
                    ('C', base, BOLD),
                    ('D', [70, 80, 90, 212], BOLD),
                    ('E', base, 0),
                    ('F', [17, 34, 51, 10], 0),
                ],
            );
            assert_eq!(read[6].0, '§');
            let invalid = styled_chars("§<z>Z", &palette, base).next().unwrap();
            assert_eq!(invalid.1.tint, [255, 255, 255, 212]);
        }
        {
            let matrix = block_gui_matrix(
                SlotRect {
                    x: 20.,
                    y: 40.,
                    size: 16.,
                },
                bta_assets::models::ModelDisplayPos {
                    translation: [2., -3., 1.],
                    rotation: [21., 144., -18.],
                    scale: [0.8, 1., 0.6],
                },
            );
            let corner = matrix.transform_point3(glam::Vec3::new(0.5, -0.5, 0.5));
            assert!(
                corner.abs_diff_eq(glam::Vec3::new(29.897_076, 57.796_41, -0.044_235_71), 1e-5),
                "{corner:?}"
            );
        }
        {
            let Some(cache) =
                bta_assets::paths::current_cache_dir(&bta_assets::paths::version_root())
            else {
                return;
            };
            let mut assets = bta_assets::PreparedAssets::load(&cache).unwrap();
            let slot = SlotRect {
                x: 20.,
                y: 40.,
                size: 16.,
            };
            let draw = |assets: &bta_assets::PreparedAssets, id| {
                let mut ui = UiDrawList::new();
                assert!(ui.iso_block_model(assets, id, 0, [255; 4], [255; 4], slot));
                ui.draws
                    .into_iter()
                    .map(|draw| match draw {
                        Draw::Quad(sprite) => sprite.rect,
                        _ => unreachable!(),
                    })
                    .collect::<Vec<_>>()
            };
            for (id, dy) in [
                (280, 0.),
                (490, -2.),
                (493, -2.),
                (570, -2.),
                (574, -2.),
                (1104, -2.),
            ] {
                let translated = draw(&assets, id);
                assets
                    .registry
                    .item_models
                    .iter_mut()
                    .find(|m| m.item_id == id)
                    .unwrap()
                    .gui_transform
                    .as_mut()
                    .unwrap()
                    .translation = [0.; 3];
                let untranslated = draw(&assets, id);
                assert!(!translated.is_empty());
                assert_eq!(translated.len(), untranslated.len());
                for ([x, y, w, h], [ox, oy, ow, oh]) in translated.into_iter().zip(untranslated) {
                    assert_eq!([x, w, h], [ox, ow, oh]);
                    assert!((y - oy - dy).abs() < 1e-5, "GUI translation for {id}");
                }
            }
        }
        {
            let Some(cache) =
                bta_assets::paths::current_cache_dir(&bta_assets::paths::version_root())
            else {
                return;
            };
            let assets = bta_assets::PreparedAssets::load(&cache).unwrap();
            let slot = SlotRect {
                x: 0.,
                y: 0.,
                size: 32.,
            };
            let mut stone = UiDrawList::new();
            assert!(stone.iso_block_model(&assets, 1, 0, [255; 4], [255; 4], slot));
            assert!(
                stone.draws.iter().all(|draw| matches!(draw, Draw::Quad(_))),
                "stock stone keeps the previous cuboid GUI icon path"
            );
            let faces = |id| {
                let mut ui = UiDrawList::new();
                assert!(ui.iso_block_model(&assets, id, 0, [255; 4], [255; 4], slot));
                match ui.draws.into_iter().next() {
                    Some(Draw::PosedBlock(faces)) => faces,
                    other => panic!("block {id} GUI icon was {other:?}"),
                }
            };
            for id in [520_u16, 521, 524] {
                let model = assets
                    .visuals
                    .model(assets.visuals.get(usize::from(id), 0))
                    .unwrap();
                assert_eq!(model.elements.len(), 1, "piston {id} inventory model");
                let rotations: Vec<_> = model.elements[0]
                    .faces
                    .iter()
                    .enumerate()
                    .filter_map(|(dir, face)| face.map(|face| (dir, face.rotation, face.layer)))
                    .collect();
                assert!(
                    rotations.iter().any(|&(dir, rot, _)| dir == 5 && rot == 90)
                        && rotations
                            .iter()
                            .any(|&(dir, rot, _)| dir == 4 && rot == 270)
                        && rotations
                            .iter()
                            .any(|&(dir, rot, _)| dir == 0 && rot == 180),
                    "piston {id} keeps Java face rotations: {rotations:?}"
                );
                let sprites = faces(id);
                assert_eq!(sprites.len(), 3, "piston {id} shows three GUI faces");
                let east = model.elements[0].faces[5].unwrap();
                assert!(
                    sprites.iter().any(|sprite| {
                        sprite.kind == 18 && sprite.layer == u32::from(east.layer)
                    }),
                    "piston {id} applies the east-face 90° UV rotation"
                );
            }
            let brazier = assets.visuals.model(assets.visuals.get(631, 0)).unwrap();
            assert_eq!(brazier.elements.len(), 2);
            assert!(brazier.elements[1].from[0] > brazier.elements[1].to[0]);
            let sprites = faces(631);
            assert!(
                sprites.len() > 3,
                "brazier GUI icon keeps the open bowl faces, got {}",
                sprites.len()
            );
            let inner_layers: Vec<_> = brazier.elements[1]
                .faces
                .iter()
                .flatten()
                .map(|face| u32::from(face.layer))
                .collect();
            assert!(
                sprites
                    .iter()
                    .any(|sprite| inner_layers.contains(&sprite.layer)),
                "brazier GUI icon draws the inverted inner cuboid"
            );
        }
    }
}
