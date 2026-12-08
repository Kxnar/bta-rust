//! Proportional bitmap font metrics for BTA's `FontDefault`.
//!
//! * `font.txt` (JAR root): every line not starting with `#` is concatenated; a
//!   character's glyph index is its first UTF-16 position in that string.
//! * `textures/gui/font/default/glyph_sizes.bin`: one byte per glyph index, high nibble
//!   = first lit column (`left`), low nibble = last lit column (`right_inclusive`).
//! * `textures/gui/font/default/font_XX.png`: 256x256 pages of 16x16 cells, page
//!   `XX = index / 256`.
//!
//! Glyphs are sampled from `(16*(i%16)+left, 16*((i&255)/16), right_inclusive+1-left, 16)`
//! and drawn at half scale, so a glyph is `(right_inclusive+1-left)/2` px wide, 8 px
//! high, and advances one extra pixel. Space always advances 4 px.

use std::path::Path;

use anyhow::{Context, Result};
use rayon::prelude::*;

use crate::RgbaImage;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FontChoice {
    #[default]
    Default,
    Monospace,
    Unicode,
}

#[derive(Debug)]
pub(crate) struct AlternateFonts {
    mono_page: Option<u8>,
    unicode_pages: [Option<u8>; 256],
    unicode_sizes: Vec<u8>,
}

impl AlternateFonts {
    pub(crate) fn load(dir: &Path, first_layer: usize) -> (Self, Vec<RgbaImage>) {
        let mut pages = Vec::new();
        let unicode = dir.join("unicode");
        let unicode_sizes = std::fs::read(unicode.join("glyph_sizes.bin")).unwrap_or_default();
        // Keep packed GPU layers within wgpu's downlevel 256-array-layer limit.
        let mut push_page = |image: RgbaImage| {
            if image.width == 256 && image.height == 256 {
                let layer = u8::try_from(first_layer + pages.len()).ok()?;
                pages.push(image);
                Some(layer)
            } else {
                None
            }
        };
        // The pinned monospace page is stored at 1×; BTA samples 16-texel cells
        // in the same 256×256 coordinate space as its other fonts.
        let mono_page = RgbaImage::load(&dir.join("monospace/mono_00.png"))
            .ok()
            .map(|image| {
                if (image.width, image.height) != (128, 128) {
                    return image;
                }
                let mut rgba = Vec::with_capacity(256 * 256 * 4);
                for y in 0..256 {
                    for x in 0..256 {
                        let source = (y / 2 * 128 + x / 2) * 4;
                        rgba.extend_from_slice(&image.rgba[source..source + 4]);
                    }
                }
                RgbaImage {
                    width: 256,
                    height: 256,
                    rgba,
                }
            })
            .and_then(&mut push_page);
        let mut unicode_pages = [None; 256];
        if !unicode_sizes.is_empty() {
            let images: Vec<_> = (0..256)
                .into_par_iter()
                .map(|page| RgbaImage::load(&unicode.join(format!("glyph_{page:02X}.png"))).ok())
                .collect();
            for (slot, image) in unicode_pages.iter_mut().zip(images) {
                *slot = image.and_then(&mut push_page);
            }
        }
        (
            Self {
                mono_page,
                unicode_pages,
                unicode_sizes,
            },
            pages,
        )
    }

    pub(crate) fn glyph(
        &self,
        base: &FontMetrics,
        choice: FontChoice,
        ch: char,
    ) -> Option<GlyphInfo> {
        let primary = match (choice, self.mono_page, self.unicode_pages[0]) {
            (FontChoice::Unicode, _, Some(_)) => None,
            (FontChoice::Monospace, Some(page), _) => match ch {
                ' ' => Some(cell_glyph(0, page, 0, 0, 6.0)),
                '\0'..='\u{ff}' => base
                    .glyph_index(ch)
                    .filter(|&i| i < 256)
                    .map(|index| cell_glyph(index, page, 0, 11, 6.0)),
                _ => None,
            },
            _ => base.glyph(ch),
        };
        primary.or_else(|| self.unicode_glyph(ch))
    }

    fn unicode_glyph(&self, ch: char) -> Option<GlyphInfo> {
        if ch == ' ' {
            return Some(cell_glyph(0, 0, 0, 0, SPACE_ADVANCE_PX));
        }
        let index = ch as usize;
        let &byte = self.unicode_sizes.get(index)?;
        let page = self.unicode_pages.get(index / 256).copied().flatten()?;
        let left = u32::from(byte >> 4);
        let width = (u32::from(byte & 15) + 1).saturating_sub(left);
        Some(cell_glyph(
            index,
            page,
            left,
            width,
            width as f32 / 2.0 + 1.0,
        ))
    }
}

/// Page texture size in texels.
pub(crate) const PAGE_SIZE: f32 = 256.0;
/// Source cell size in texels.
pub(crate) const CELL: u32 = 16;
/// Rendered glyph height (cells are drawn at half scale).
pub(crate) const GLYPH_HEIGHT_PX: f32 = 8.0;
/// Advance of `' '`.
pub(crate) const SPACE_ADVANCE_PX: f32 = 4.0;
/// Glyphs per page texture.
pub(crate) const GLYPHS_PER_PAGE: usize = 256;

/// Characters `FontFile` forces to "not in this font" (rendered by the unicode fallback).
const EXCLUDED: [u16; 13] = [
    65292, 12290, 12289, 12304, 12305, 65307, 8217, 8216, 8220, 8221, 65311, 65281, 183,
];
/// Formatting-code characters that follow `§` (`FontRendererDefault`).
const FORMAT_CODES: &str = "0123456789abcdefklmnopr+-";
const NO_INDEX: u16 = u16::MAX;

/// Placement of one glyph: page texture, normalized UVs, and rendered size in GUI px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphInfo {
    /// Page texture index (`font_XX.png`).
    pub page: u8,
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
    pub width_px: f32,
    pub height_px: f32,
    pub advance_px: f32,
}

fn cell_glyph(index: usize, page: u8, left: u32, width: u32, advance_px: f32) -> GlyphInfo {
    let x = CELL * (index as u32 % 16) + left;
    let y = CELL * ((index as u32 & 255) / 16);
    GlyphInfo {
        page,
        u0: x as f32 / PAGE_SIZE,
        v0: y as f32 / PAGE_SIZE,
        u1: (x + width) as f32 / PAGE_SIZE,
        v1: (y + CELL) as f32 / PAGE_SIZE,
        width_px: width as f32 / 2.0,
        height_px: GLYPH_HEIGHT_PX,
        advance_px,
    }
}

#[derive(Debug, Clone, Default)]
pub struct FontMetrics {
    /// UTF-16 code unit -> glyph index (`NO_INDEX` if absent).
    indices: Vec<u16>,
    /// `glyph_sizes.bin`.
    pub glyph_sizes: Vec<u8>,
    /// Number of `font_XX.png` pages present on disk (glyphs on missing pages are absent).
    pub page_count: usize,
}

impl FontMetrics {
    /// Load from `font.txt` and the `textures/gui/font/default/` directory.
    pub(crate) fn load(font_txt: &Path, font_dir: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(font_txt)
            .with_context(|| format!("reading {}", font_txt.display()))?;
        let sizes_path = font_dir.join("glyph_sizes.bin");
        let sizes = std::fs::read(&sizes_path)
            .with_context(|| format!("reading {}", sizes_path.display()))?;
        let pages = (0..)
            .take_while(|p| font_dir.join(page_file_name(*p)).is_file())
            .count();
        Ok(Self::from_parts(&text, sizes, pages))
    }

    /// Build from `font.txt` contents, `glyph_sizes.bin` bytes, and the page count.
    pub(crate) fn from_parts(font_txt: &str, glyph_sizes: Vec<u8>, page_count: usize) -> Self {
        let chars: String = font_txt.lines().filter(|l| !l.starts_with('#')).collect();
        let mut indices = vec![NO_INDEX; 1 << 16];
        for (i, unit) in chars.encode_utf16().enumerate() {
            let slot = &mut indices[unit as usize];
            if *slot == NO_INDEX && i < NO_INDEX as usize {
                *slot = i as u16;
            }
        }
        indices[0xFFFF] = NO_INDEX; // Java's table has 65535 entries.
        for c in EXCLUDED {
            indices[c as usize] = NO_INDEX;
        }
        Self {
            indices,
            glyph_sizes,
            page_count,
        }
    }

    /// Glyph index of `ch` in `font.txt`, if the font contains it.
    pub(crate) fn glyph_index(&self, ch: char) -> Option<usize> {
        let c = u32::from(ch);
        if c > 0xFFFF {
            return None;
        }
        match *self.indices.get(c as usize)? {
            NO_INDEX => None,
            i => Some(i as usize),
        }
    }

    /// `FontDefault.canRenderChar`.
    pub(crate) fn can_render(&self, ch: char) -> bool {
        ch == ' '
            || self.glyph_index(ch).is_some_and(|i| {
                i / GLYPHS_PER_PAGE < self.page_count && i < self.glyph_sizes.len()
            })
    }

    /// Placement of `ch`, or `None` if this font cannot render it.
    ///
    /// Space returns a zero-width glyph advancing `SPACE_ADVANCE_PX`.
    pub fn glyph(&self, ch: char) -> Option<GlyphInfo> {
        if !self.can_render(ch) {
            return None;
        }
        let Some(i) = self.glyph_index(ch).filter(|&i| i < self.glyph_sizes.len()) else {
            // Space without a table entry.
            return Some(GlyphInfo {
                page: 0,
                u0: 0.0,
                v0: 0.0,
                u1: 0.0,
                v1: 0.0,
                width_px: 0.0,
                height_px: GLYPH_HEIGHT_PX,
                advance_px: SPACE_ADVANCE_PX,
            });
        };
        let b = self.glyph_sizes[i];
        let left = u32::from(b >> 4);
        let right_inclusive = u32::from(b & 15);
        let src_w = (right_inclusive + 1).saturating_sub(left);
        let sx = CELL * (i as u32 % 16) + left;
        let sy = CELL * ((i as u32 & 255) / 16);
        let u0 = sx as f32 / PAGE_SIZE;
        let v0 = sy as f32 / PAGE_SIZE;
        if ch == ' ' {
            return Some(GlyphInfo {
                page: (i / GLYPHS_PER_PAGE) as u8,
                u0,
                v0,
                u1: u0,
                v1: v0,
                width_px: 0.0,
                height_px: GLYPH_HEIGHT_PX,
                advance_px: SPACE_ADVANCE_PX,
            });
        }
        let width_px = src_w as f32 / 2.0;
        Some(GlyphInfo {
            page: (i / GLYPHS_PER_PAGE) as u8,
            u0,
            v0,
            u1: (sx + src_w) as f32 / PAGE_SIZE,
            v1: (sy + CELL) as f32 / PAGE_SIZE,
            width_px,
            height_px: GLYPH_HEIGHT_PX,
            advance_px: width_px + 1.0,
        })
    }

    /// Advance of `ch` (`FontDefault.charWidthDouble`); 0 if unrenderable.
    pub fn advance(&self, ch: char) -> f32 {
        self.glyph(ch).map_or(0.0, |g| g.advance_px)
    }

    /// Width of `text` in GUI px times `scale`, following
    /// `FontRendererDefault.stringWidthDouble`: `§<code>` pairs and closed `§<...>` tags
    /// take no space. Characters this font cannot render (BTA draws them with the
    /// unicode fallback font) count as 0.
    pub fn measure_width(&self, text: &str, scale: f32) -> f32 {
        let units: Vec<char> = text.chars().collect();
        let mut w = 0.0f32;
        let mut i = 0;
        while i < units.len() {
            let c = units[i];
            if c == '§' && i + 1 < units.len() {
                let n = units[i + 1];
                if n == '<' {
                    if let Some(close) = units[i + 2..].iter().position(|&x| x == '>') {
                        i += close + 3;
                        continue;
                    }
                } else if FORMAT_CODES.contains(n) {
                    i += 2;
                    continue;
                }
            }
            w += self.advance(c);
            i += 1;
        }
        w * scale
    }
}

/// `font_%02X.png`.
pub(crate) fn page_file_name(page: usize) -> String {
    format!("font_{page:02X}.png")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics() -> FontMetrics {
        // Row 0: 16 placeholder chars, row 1: " !iW..." so ' ' = 16, 'i' = 18, 'W' = 19.
        let txt = "# comment\n0123456789ABCDEF\n !iW\n#tail\n";
        let mut sizes = vec![0u8; 256];
        sizes[16] = 0x03;
        sizes[18] = 0x24; // left 2, right 4 -> 3 texels
        sizes[19] = 0x0E; // left 0, right 14 -> 15 texels
        FontMetrics::from_parts(txt, sizes, 1)
    }

    #[test]
    fn indices_skip_comments() {
        let f = metrics();
        assert_eq!(f.glyph_index('0'), Some(0));
        assert_eq!(f.glyph_index('i'), Some(18));
        assert_eq!(f.glyph_index('Z'), None);
        assert!(!f.can_render('Z'));
    }

    #[test]
    fn glyph_formula() {
        let f = metrics();
        let i = f.glyph('i').unwrap();
        assert_eq!(i.width_px, 1.5);
        assert_eq!(i.advance_px, 2.5);
        assert_eq!(i.height_px, 8.0);
        // index 18 -> cell (2, 1): x = 32 + 2, y = 16.
        assert_eq!(i.u0, 34.0 / 256.0);
        assert_eq!(i.v0, 16.0 / 256.0);
        assert_eq!(i.u1, 37.0 / 256.0);
        assert_eq!(i.v1, 32.0 / 256.0);
        let w = f.glyph('W').unwrap();
        assert!(i.advance_px < w.advance_px);
        let s = f.glyph(' ').unwrap();
        assert_eq!((s.advance_px, s.width_px), (4.0, 0.0));
    }

    #[test]
    fn measure_skips_format_codes() {
        let f = metrics();
        assert_eq!(f.measure_width("iW", 1.0), 2.5 + 8.5);
        assert_eq!(f.measure_width("§ci §<tag>W", 2.0), (2.5 + 4.0 + 8.5) * 2.0);
        assert_eq!(f.measure_width("Z", 1.0), 0.0);
    }

    #[test]
    fn excluded_chars_and_pages() {
        let f = FontMetrics::from_parts("·a", vec![0x11; 300], 1);
        assert_eq!(f.glyph_index('·'), None);
        assert_eq!(f.glyph_index('a'), Some(1));
        assert_eq!(page_file_name(11), "font_0B.png");
    }
}
