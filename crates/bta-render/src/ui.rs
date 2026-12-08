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
}
const FULL: [f32; 4] = [0., 0., 1., 1.];
#[derive(Debug, Clone)]
enum Draw {
    Quad(Sprite),
    Text {
        pos: [f32; 2],
        value: String,
        scale: f32,
        color: [u8; 4],
        centered: bool,
        shadow: bool,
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
    fn quad(&mut self, rect: [f32; 4], uv: [f32; 4], color: [u8; 4], kind: u32, layer: u32) {
        self.draws
            .push(Draw::Quad(Sprite::new(rect, uv, color, kind, layer)));
    }
    pub fn rect(&mut self, rect: [f32; 4], rgba: [u8; 4]) {
        self.quad(rect, FULL, rgba, 0, 0);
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
                feet: [x, y],
                scale,
                mouse: [mouse_dx, mouse_dy],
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
        let gui_ry = assets
            .registry
            .item_models
            .iter()
            .find(|m| m.item_id == block_id)
            .and_then(|m| m.gui_transform.as_ref())
            .map_or(225.0, |g| g.rotation[1]);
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
        });
    }
    pub(crate) fn resolve(
        &self,
        assets: &bta_assets::PreparedAssets,
        font: bta_assets::FontChoice,
        out: &mut Vec<Sprite>,
    ) {
        let gui = &assets.gui_sprites;
        for draw in &self.draws {
            match draw {
                Draw::Quad(s) => out.push(*s),
                Draw::Preview(_) => {}
                Draw::Text {
                    pos,
                    value,
                    scale,
                    color,
                    centered,
                    shadow,
                } => {
                    for (row, line) in value.split('\n').enumerate() {
                        let x = if *centered {
                            pos[0] - 0.5 * measure_text(assets, font, line, *scale)
                        } else {
                            pos[0]
                        };
                        let y = pos[1] + row as f32 * 8. * scale;
                        if *shadow {
                            text_run(
                                out,
                                (assets, font),
                                line,
                                [x + scale, y + scale],
                                *scale,
                                *color,
                                true,
                            );
                        }
                        text_run(out, (assets, font), line, [x, y], *scale, *color, false);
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
pub(crate) fn text_run(
    out: &mut Vec<Sprite>,
    (assets, font): (&bta_assets::PreparedAssets, bta_assets::FontChoice),
    text: &str,
    [mut x, y]: [f32; 2],
    scale: f32,
    base: [u8; 4],
    shadow: bool,
) {
    let mut chars = text.chars().peekable();
    let mut color = base;
    while let Some(ch) = chars.next() {
        if ch == '§'
            && let Some(&code) = chars.peek()
        {
            if let Some(n) = code.to_digit(16) {
                color[..3].copy_from_slice(&assets.chat_colors[n as usize][..3]);
                chars.next();
                continue;
            }
            if "klmnopr+-".contains(code) {
                if code == 'r' {
                    color = base;
                }
                chars.next();
                continue;
            }
            if code == '<' && chars.clone().any(|c| c == '>') {
                chars.by_ref().find(|&c| c == '>');
                continue;
            }
        }
        if let Some(g) = glyph(assets, font, ch) {
            let mut tint = color;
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
            x += g.advance_px * scale;
        }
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
