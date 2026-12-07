use bta_assets::RgbaImage;
use bytemuck::{Pod, Zeroable};
#[derive(Clone, Copy, Debug)]
pub enum UiTexture {
    Background,
    Font,
    Atlas(u16),
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub(crate) struct Sprite {
    rect: [f32; 4],
    uv: [f32; 4],
    color: u32,
    kind: u32,
    layer: u32,
    pad: u32,
}
/// Pixel-space rectangles use [left, top, width, height]. UVs use [u0,v0,u1,v1].
#[derive(Default, Debug, Clone)]
pub struct UiDrawList {
    pub(crate) sprites: Vec<Sprite>,
}
impl UiDrawList {
    pub fn new() -> Self {
        Self::default()
    }
    pub(crate) fn opaque_background(&self, width: u32, height: u32, texture_opaque: bool) -> bool {
        self.sprites.first().is_some_and(|s| {
            let [x, y, w, h] = s.rect;
            (s.kind == 0 || s.kind == 1 && texture_opaque)
                && s.color >> 24 == 255
                && x <= 0.
                && y <= 0.
                && x + w >= width as f32
                && y + h >= height as f32
        })
    }
    pub fn clear(&mut self) {
        self.sprites.clear()
    }
    pub fn rect(&mut self, rect: [f32; 4], rgba: [u8; 4]) {
        self.sprite(rect, [0., 0., 1., 1.], rgba, 0, 0)
    }
    pub fn textured_rect(
        &mut self,
        rect: [f32; 4],
        texture: UiTexture,
        uv: [f32; 4],
        rgba: [u8; 4],
    ) {
        let (kind, layer) = match texture {
            UiTexture::Background => (1, 0),
            UiTexture::Font => (2, 0),
            UiTexture::Atlas(l) => (3, u32::from(l)),
        };
        self.sprite(rect, uv, rgba, kind, layer)
    }
    pub fn atlas_icon(&mut self, rect: [f32; 4], layer: u16) {
        self.textured_rect(rect, UiTexture::Atlas(layer), [0., 0., 1., 1.], [255; 4])
    }
    fn sprite(&mut self, rect: [f32; 4], uv: [f32; 4], color: [u8; 4], kind: u32, layer: u32) {
        self.sprites.push(Sprite {
            rect,
            uv,
            color: u32::from_le_bytes(color),
            kind,
            layer,
            pad: 0,
        });
    }
    pub fn text(&mut self, pos: [f32; 2], text: &str, scale: f32, color: [u8; 4]) {
        let [mut x, mut y] = pos;
        let size = 8. * scale;
        for c in text.chars() {
            if c == '\n' {
                x = pos[0];
                y += size;
                continue;
            }
            let id = u8::try_from(c as u32).unwrap_or(b'?');
            let u = f32::from(id % 16) / 16.;
            let v = f32::from(id / 16) / 16.;
            if c != ' ' {
                self.textured_rect(
                    [x.round(), y.round(), size, size],
                    UiTexture::Font,
                    [u, v, u + 1. / 16., v + 1. / 16.],
                    color,
                );
            }
            x += size;
        }
    }
    pub fn text_shadow(&mut self, pos: [f32; 2], text: &str, scale: f32, color: [u8; 4]) {
        self.text(
            [pos[0] + scale, pos[1] + scale],
            text,
            scale,
            [color[0] / 4, color[1] / 4, color[2] / 4, color[3]],
        );
        self.text(pos, text, scale, color)
    }
    pub fn text_centered(&mut self, pos: [f32; 2], text: &str, scale: f32, color: [u8; 4]) {
        for (row, line) in text.lines().enumerate() {
            self.text(
                [
                    pos[0] - line.chars().count() as f32 * 4. * scale,
                    pos[1] + row as f32 * 8. * scale,
                ],
                line,
                scale,
                color,
            );
        }
    }
}
// Five columns of seven bits in an eight-pixel cell. Lowercase shares capitals.
pub(crate) fn fallback_font() -> RgbaImage {
    let patterns = [
        [0, 0, 0, 0, 0],
        [0, 0, 95, 0, 0],
        [0, 7, 0, 7, 0],
        [20, 127, 20, 127, 20],
        [36, 42, 127, 42, 18],
        [35, 19, 8, 100, 98],
        [54, 73, 85, 34, 80],
        [0, 5, 3, 0, 0],
        [0, 28, 34, 65, 0],
        [0, 65, 34, 28, 0],
        [20, 8, 62, 8, 20],
        [8, 8, 62, 8, 8],
        [0, 80, 48, 0, 0],
        [8, 8, 8, 8, 8],
        [0, 96, 96, 0, 0],
        [32, 16, 8, 4, 2],
        [62, 81, 73, 69, 62],
        [0, 66, 127, 64, 0],
        [66, 97, 81, 73, 70],
        [33, 65, 69, 75, 49],
        [24, 20, 18, 127, 16],
        [39, 69, 69, 69, 57],
        [60, 74, 73, 73, 48],
        [1, 113, 9, 5, 3],
        [54, 73, 73, 73, 54],
        [6, 73, 73, 41, 30],
        [0, 54, 54, 0, 0],
        [0, 86, 54, 0, 0],
        [8, 20, 34, 65, 0],
        [20, 20, 20, 20, 20],
        [0, 65, 34, 20, 8],
        [2, 1, 81, 9, 6],
        [50, 73, 121, 65, 62],
        [126, 17, 17, 17, 126],
        [127, 73, 73, 73, 54],
        [62, 65, 65, 65, 34],
        [127, 65, 65, 34, 28],
        [127, 73, 73, 73, 65],
        [127, 9, 9, 9, 1],
        [62, 65, 73, 73, 122],
        [127, 8, 8, 8, 127],
        [0, 65, 127, 65, 0],
        [32, 64, 65, 63, 1],
        [127, 8, 20, 34, 65],
        [127, 64, 64, 64, 64],
        [127, 2, 12, 2, 127],
        [127, 4, 8, 16, 127],
        [62, 65, 65, 65, 62],
        [127, 9, 9, 9, 6],
        [62, 65, 81, 33, 94],
        [127, 9, 25, 41, 70],
        [70, 73, 73, 73, 49],
        [1, 1, 127, 1, 1],
        [63, 64, 64, 64, 63],
        [31, 32, 64, 32, 31],
        [63, 64, 56, 64, 63],
        [99, 20, 8, 20, 99],
        [7, 8, 112, 8, 7],
        [97, 81, 73, 69, 67],
        [0, 127, 65, 65, 0],
        [2, 4, 8, 16, 32],
        [0, 65, 65, 127, 0],
        [4, 2, 1, 2, 4],
        [64, 64, 64, 64, 64],
        [0, 1, 2, 4, 0],
    ];
    let mut rgba = vec![0; 128 * 128 * 4];
    for c in 32u8..127 {
        let glyph = match c {
            b'{' => [0, 8, 54, 65, 0],
            b'|' => [0, 0, 127, 0, 0],
            b'}' => [0, 65, 54, 8, 0],
            b'~' => [8, 4, 8, 16, 8],
            _ => patterns[(c.to_ascii_uppercase() - 32) as usize],
        };
        for (x, col) in glyph.iter().enumerate() {
            for y in 0..7 {
                if col & (1 << y) != 0 {
                    let i = 4 * ((c as usize / 16 * 8 + y) * 128 + c as usize % 16 * 8 + x + 1);
                    rgba[i..i + 4].fill(255);
                }
            }
        }
    }
    RgbaImage {
        width: 128,
        height: 128,
        rgba,
    }
}
