//! BTA 8.0.1 `ScreenFlagEditor` / `MenuFlag`: the centered 176x195 `flag_editor.png`
//! panel with the 24x16 canvas (4 px cells) at (27, 8), the three dye slots at
//! (129, 10 + 22 i) with their selection border and clickable `1`/`2`/`3` labels, the
//! seven tools at (12 + 22 i, 76), the flip button at (12, 61) and the inventory.
//!
//! Tools: brushes of thickness 1/2/3 (stamped on press and along a Bresenham line
//! while dragging), 4-connected flood fill, rectangle outline, ellipse outline and a
//! straight line. Left paints with the selected dye slot (`index + 1`), any other
//! button erases (`0`). A press needs a stack in the selected slot.

use super::containers::{SlotView, player_slots, sheet_or_panel, view};
use super::menu::{MenuOp, SlotRef};
use super::{Action, CONTAINER_TEXT, GuiContext, GuiState, Ui, WHITE, sheets};
use crate::present::tile_entities;
use bta_world::{Sim, containers::Container};

/// Flag canvas size in pixels (`TileEntityFlag`).
pub(crate) const FLAG_W: i32 = 24;
pub(crate) const FLAG_H: i32 = 16;
/// `ScreenFlagEditor` panel size.
pub(crate) const PANEL: [f32; 2] = [176.0, 195.0];
/// Canvas origin inside the panel and the cell size.
pub(crate) const CANVAS: [f32; 2] = [27.0, 8.0];
pub(crate) const CELL: f32 = 4.0;

/// Tool indices in `ScreenFlagEditor` order.
pub(crate) mod tool {
    #[cfg(test)]
    pub(crate) const BRUSH_2: u8 = 1;
    pub(crate) const BRUSH_3: u8 = 2;
    pub(crate) const FILL: u8 = 3;
    pub(crate) const RECTANGLE: u8 = 4;
    pub(crate) const ELLIPSE: u8 = 5;
    #[cfg(test)]
    pub(crate) const LINE: u8 = 6;
    pub(crate) const COUNT: u8 = 7;
}

/// Tool button rectangle (panel-relative): `(12 + 22 i, 76, 20, 20)`.
pub(crate) fn tool_rect(i: u8) -> [f32; 4] {
    [12.0 + 22.0 * f32::from(i), 76.0, 20.0, 20.0]
}

/// Dye slot `i` item position (panel-relative).
pub(crate) fn dye_slot(i: u8) -> [f32; 2] {
    [129.0, 10.0 + 22.0 * f32::from(i)]
}

/// Selection border of dye slot `i` (panel-relative, `UV (176, 0, 20, 20)`).
pub(crate) fn dye_border(i: u8) -> [f32; 2] {
    [127.0, 8.0 + 22.0 * f32::from(i)]
}

/// Clickable `1`/`2`/`3` label of dye slot `i` (panel-relative): drawn at
/// `(150, 12 + 22 i)`, hit box `ceil(width) + 4` by 12.
pub(crate) fn label_rect(i: u8, text_w: f32) -> [f32; 4] {
    [150.0, 12.0 + 22.0 * f32::from(i), text_w.ceil() + 4.0, 12.0]
}

/// Flip button (button 50) rectangle.
pub(crate) const FLIP_RECT: [f32; 4] = [12.0, 61.0, 12.0, 12.0];

/// `ScreenFlagEditor` state.
#[derive(Clone, Debug, Default)]
pub(crate) struct FlagEditor {
    /// Selected tool (`tool::*`), starts at the 1 px brush.
    pub(crate) tool: u8,
    /// Selected dye slot (0..3), starts at 0.
    pub(crate) color: u8,
    drag: Option<FlagDrag>,
}

#[derive(Clone, Copy, Debug)]
struct FlagDrag {
    start: (i32, i32),
    last: (i32, i32),
    /// Value written: `color + 1`, or `0` for a non-left button.
    value: u8,
}

impl FlagEditor {
    /// Select dye slot `i` (label click or number key `1`/`2`/`3`).
    pub(crate) fn select_color(&mut self, i: u8) {
        if i < 3 {
            self.color = i;
        }
    }

    /// Select a tool (the selected tool's button is disabled).
    pub(crate) fn select_tool(&mut self, t: u8) {
        if t < tool::COUNT {
            self.tool = t;
            self.drag = None;
        }
    }

    /// A canvas press at `cell`: brushes and fill paint at once, shapes start.
    /// Returns the cells to write and the value.
    pub(crate) fn press(
        &mut self,
        cell: (i32, i32),
        left: bool,
        grid: &[u8],
    ) -> Option<(Vec<usize>, u8)> {
        let value = if left { self.color + 1 } else { 0 };
        self.drag = Some(FlagDrag {
            start: cell,
            last: cell,
            value,
        });
        match self.tool {
            tool::FILL => {
                self.drag = None;
                Some((flood_fill(grid, cell, value), value))
            }
            t if t <= tool::BRUSH_3 => Some((brush_line(t + 1, cell, cell), value)),
            _ => None,
        }
    }

    /// The cursor moved to `cell` with the button held: brushes stamp from the last
    /// cell (joined by a line when it jumped more than one cell).
    pub(crate) fn drag_to(&mut self, cell: (i32, i32)) -> Option<(Vec<usize>, u8)> {
        let d = self.drag.as_mut()?;
        if self.tool > tool::BRUSH_3 || cell == d.last {
            return None;
        }
        let from = d.last;
        d.last = cell;
        let joined = (cell.0 - from.0).abs() > 1 || (cell.1 - from.1).abs() > 1;
        let cells = if joined {
            brush_line(self.tool + 1, from, cell)
        } else {
            brush_line(self.tool + 1, cell, cell)
        };
        Some((cells, d.value))
    }

    /// The shape preview while dragging to `cell`.
    pub(crate) fn preview(&self, cell: (i32, i32)) -> Vec<usize> {
        match self.drag {
            Some(d) if self.tool >= tool::RECTANGLE => shape(self.tool, d.start, cell),
            _ => vec![],
        }
    }

    /// Button released at `cell`: shapes commit.
    pub(crate) fn release(&mut self, cell: (i32, i32)) -> Option<(Vec<usize>, u8)> {
        let d = self.drag.take()?;
        (self.tool >= tool::RECTANGLE).then(|| (shape(self.tool, d.start, cell), d.value))
    }

    pub(crate) fn dragging(&self) -> bool {
        self.drag.is_some()
    }
}

/// Canvas cell under a GUI point, with Java's truncating division (a press 1-3 px
/// left of / above the canvas maps to cell 0).
pub(crate) fn flag_cell(mouse: [f32; 2], canvas: [f32; 2]) -> (i32, i32) {
    (
        ((mouse[0] - canvas[0]) as i32) / 4,
        ((mouse[1] - canvas[1]) as i32) / 4,
    )
}

fn inside(x: i32, y: i32) -> bool {
    (0..FLAG_W).contains(&x) && (0..FLAG_H).contains(&y)
}

fn idx(x: i32, y: i32) -> usize {
    (y * FLAG_W + x) as usize
}

/// Dominant-axis Bresenham from `a` to `b` (inclusive): the error starts at
/// `2 |minor| - major` and the minor axis only advances while it is positive.
pub(crate) fn bresenham(a: (i32, i32), b: (i32, i32)) -> Vec<(i32, i32)> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let x_major = dx.abs() >= dy.abs();
    let (major, minor) = if x_major {
        (dx.abs(), dy.abs())
    } else {
        (dy.abs(), dx.abs())
    };
    let (sx, sy) = (dx.signum(), dy.signum());
    let mut err = 2 * minor - major;
    let (mut x, mut y) = a;
    let mut out = Vec::with_capacity(major as usize + 1);
    for _ in 0..=major {
        out.push((x, y));
        if err > 0 {
            if x_major {
                y += sy;
            } else {
                x += sx;
            }
            err -= 2 * major;
        }
        err += 2 * minor;
        if x_major {
            x += sx;
        } else {
            y += sy;
        }
    }
    out
}

/// Brush stamp offsets for thickness 1, 2 or 3: `0`, `[0, 1]`, `[-1, 1]` per axis.
pub(crate) fn brush_offsets(size: u8) -> std::ops::RangeInclusive<i32> {
    match size {
        0 | 1 => 0..=0,
        2 => 0..=1,
        _ => -1..=1,
    }
}

/// Stamp a brush of `size` at every Bresenham point from `a` to `b`, clipped.
pub(crate) fn brush_line(size: u8, a: (i32, i32), b: (i32, i32)) -> Vec<usize> {
    let mut out = vec![];
    for (x, y) in bresenham(a, b) {
        for oy in brush_offsets(size) {
            for ox in brush_offsets(size) {
                let (px, py) = (x + ox, y + oy);
                if inside(px, py) && !out.contains(&idx(px, py)) {
                    out.push(idx(px, py));
                }
            }
        }
    }
    out
}

/// 4-connected flood fill of the region matching the pixel at `at`.
pub(crate) fn flood_fill(grid: &[u8], at: (i32, i32), value: u8) -> Vec<usize> {
    if !inside(at.0, at.1) {
        return vec![];
    }
    let from = grid.get(idx(at.0, at.1)).copied().unwrap_or(0);
    if from == value {
        return vec![];
    }
    let mut seen = vec![false; (FLAG_W * FLAG_H) as usize];
    let mut out = vec![];
    let mut stack = vec![at];
    while let Some((x, y)) = stack.pop() {
        if !inside(x, y) || seen[idx(x, y)] || grid.get(idx(x, y)).copied().unwrap_or(0) != from {
            continue;
        }
        seen[idx(x, y)] = true;
        out.push(idx(x, y));
        stack.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
    }
    out
}

/// Cells of a shape tool (rectangle outline, ellipse outline, 1 px line) between
/// the press cell `a` and `b`, clipped to the canvas.
pub(crate) fn shape(tool_id: u8, a: (i32, i32), b: (i32, i32)) -> Vec<usize> {
    let mut out = vec![];
    let mut put = |x: i32, y: i32| {
        if inside(x, y) && !out.contains(&idx(x, y)) {
            out.push(idx(x, y));
        }
    };
    match tool_id {
        tool::RECTANGLE => {
            let (x0, x1) = (a.0.min(b.0), a.0.max(b.0));
            let (y0, y1) = (a.1.min(b.1), a.1.max(b.1));
            for x in x0..=x1 {
                put(x, y0);
                put(x, y1);
            }
            for y in y0..=y1 {
                put(x0, y);
                put(x1, y);
            }
        }
        tool::ELLIPSE => {
            let (x0, x1) = (a.0.min(b.0), a.0.max(b.0));
            let (y0, y1) = (a.1.min(b.1), a.1.max(b.1));
            let (cx, cy) = (f64::from(x0 + x1) / 2.0, f64::from(y0 + y1) / 2.0);
            let (rx, ry) = (f64::from(x1 - x0) / 2.0, f64::from(y1 - y0) / 2.0);
            if rx < 0.5 || ry < 0.5 {
                for (x, y) in bresenham((x0, y0), (x1, y1)) {
                    put(x, y);
                }
            } else {
                // Sample the outline densely so it stays connected.
                let steps = ((rx + ry) * 8.0).ceil() as i32;
                for i in 0..steps {
                    let t = f64::from(i) / f64::from(steps) * std::f64::consts::TAU;
                    put(
                        (cx + rx * t.cos()).round() as i32,
                        (cy + ry * t.sin()).round() as i32,
                    );
                }
            }
        }
        _ => {
            for (x, y) in bresenham(a, b) {
                put(x, y);
            }
        }
    }
    out
}

impl GuiState {
    pub(super) fn flag_screen(
        &mut self,
        ui: &mut Ui<'_>,
        ctx: &GuiContext<'_>,
        sim: &Sim,
        p: bta_world::BlockPos,
        slots: &mut Vec<SlotView>,
        out: &mut Vec<Action>,
    ) -> [f32; 4] {
        let (lw, lh) = (ui.lw, ui.lh);
        let [pw, ph] = PANEL;
        let (gx, gy) = (((lw - pw) / 2.0).floor(), ((lh - ph) / 2.0).floor());
        let window = [gx, gy, pw, ph];
        sheet_or_panel(ui, "flag_editor", [0.0, 0.0, pw, ph], gx, gy);
        let Some(Container::Flag {
            pixels,
            colors,
            flipped,
        }) = sim.world.container(p)
        else {
            return window;
        };
        let palette = colors.map(|c| c.map(|s| tile_entities::flag_rgb(s.meta)));
        let (cx0, cy0) = (gx + CANVAS[0], gy + CANVAS[1]);
        let cell_rect = |i: usize| {
            let (x, y) = ((i as i32 % FLAG_W) as f32, (i as i32 / FLAG_W) as f32);
            [cx0 + x * CELL, cy0 + y * CELL, CELL, CELL]
        };
        for (i, &px) in pixels.iter().enumerate() {
            if let Some(rgb) = px.checked_sub(1).and_then(|k| palette[usize::from(k)]) {
                ui.fill(cell_rect(i), [rgb[0], rgb[1], rgb[2], 255]);
            }
        }
        // Tools: `v = 195` selected (disabled), 235 hovered, 215 idle.
        for t in 0..tool::COUNT {
            let [tx, ty, tw, th] = tool_rect(t);
            let r = [gx + tx, gy + ty, tw, th];
            let selected = t == self.flag.tool;
            let hover = !selected && ui.hovered(r);
            let v = if selected {
                195.0
            } else if hover {
                235.0
            } else {
                215.0
            };
            ui.sheet(
                "flag_editor",
                [20.0 * f32::from(t), v, 20.0, 20.0],
                r[0],
                r[1],
            );
            if hover && ui.input.pressed && !ui.consumed {
                ui.consumed = true;
                ui.clicks += 1;
                self.flag.select_tool(t);
            }
        }
        // Flip (button 50).
        let fr = [
            gx + FLIP_RECT[0],
            gy + FLIP_RECT[1],
            FLIP_RECT[2],
            FLIP_RECT[3],
        ];
        let flip_hover = ui.hovered(fr);
        let tex = if flip_hover {
            "gui/sprites/misc/button_flag_flip_highlighted.png"
        } else {
            "gui/sprites/misc/button_flag_flip.png"
        };
        match sheets::pixel_sprite(ctx.assets, tex) {
            Some(s) => ui.pixel_sprite(&s, fr[0], fr[1], 1.0),
            None => {
                let label = if flipped { "<" } else { ">" };
                ui.button(fr, label, true);
            }
        }
        if flip_hover && ui.input.pressed && !ui.consumed {
            ui.consumed = true;
            ui.clicks += 1;
            out.push(Action::Menu(MenuOp::FlipFlag));
        }
        // Dye slot selection: border, labels and number keys 1/2/3.
        if let Some(k) = ui.input.hotbar_key.filter(|&k| k < 3) {
            self.flag.select_color(k);
        }
        for i in 0..3u8 {
            let label = (i + 1).to_string();
            let [lx, ly, lw, lh] = label_rect(i, ui.width(&label));
            let r = [gx + lx, gy + ly, lw, lh];
            if ui.hovered(r) && ui.input.pressed && !ui.consumed {
                ui.consumed = true;
                ui.clicks += 1;
                self.flag.select_color(i);
            }
            if i == self.flag.color {
                ui.text(r[0], r[1], &label, WHITE);
            } else {
                ui.text_flat(r[0], r[1], &label, CONTAINER_TEXT);
            }
        }
        let [bx, by] = dye_border(self.flag.color);
        if !ui.sheet("flag_editor", [176.0, 0.0, 20.0, 20.0], gx + bx, gy + by) {
            let (x, y) = (gx + bx, gy + by);
            ui.fill([x, y, 20.0, 1.0], WHITE);
            ui.fill([x, y + 19.0, 20.0, 1.0], WHITE);
            ui.fill([x, y, 1.0, 20.0], WHITE);
            ui.fill([x + 19.0, y, 1.0, 20.0], WHITE);
        }
        // Canvas painting.
        let canvas = [cx0, cy0, FLAG_W as f32 * CELL, FLAG_H as f32 * CELL];
        let at = flag_cell(ui.mouse, [cx0, cy0]);
        let pressed = ui.input.pressed || ui.input.right_pressed;
        let has_dye = colors[usize::from(self.flag.color)].is_some();
        if pressed && ui.hovered(canvas) && !ui.consumed {
            ui.consumed = true;
            if has_dye && let Some((cells, value)) = self.flag.press(at, ui.input.pressed, &pixels)
            {
                paint(out, cells, value);
            }
        }
        let held = ui.input.down || ui.input.right_down;
        if self.flag.dragging() {
            if held {
                if let Some((cells, value)) = self.flag.drag_to(at) {
                    paint(out, cells, value);
                }
                for i in self.flag.preview(at) {
                    ui.fill(cell_rect(i), [255, 255, 255, 0xB0]);
                }
            } else if let Some((cells, value)) = self.flag.release(at) {
                paint(out, cells, value);
            }
        }
        ui.text_flat(gx + 8.0, gy + 101.0, "Inventory", CONTAINER_TEXT);
        for i in 0..3u8 {
            let [sx, sy] = dye_slot(i);
            slots.push(view(
                self,
                ctx,
                sim,
                SlotRef::Tile(usize::from(i)),
                gx + sx,
                gy + sy,
            ));
        }
        slots.extend(player_slots(self, ctx, sim, gx, gy, 113.0, 171.0));
        window
    }
}

fn paint(out: &mut Vec<Action>, pixels: Vec<usize>, color: u8) {
    if !pixels.is_empty() {
        out.push(Action::Menu(MenuOp::PaintFlag { pixels, color }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xy(cells: &[usize]) -> Vec<(i32, i32)> {
        let mut v: Vec<_> = cells
            .iter()
            .map(|&i| (i as i32 % FLAG_W, i as i32 / FLAG_W))
            .collect();
        v.sort_unstable();
        v
    }

    #[test]
    fn flag_editor_layout_tools_and_lines() {
        {
            assert_eq!(PANEL, [176.0, 195.0]);
            assert_eq!(tool_rect(0), [12.0, 76.0, 20.0, 20.0]);
            assert_eq!(tool_rect(6), [144.0, 76.0, 20.0, 20.0]);
            assert_eq!(dye_slot(2), [129.0, 54.0]);
            assert_eq!(dye_border(1), [127.0, 30.0]);
            assert_eq!(label_rect(2, 5.0), [150.0, 56.0, 9.0, 12.0]);
            assert_eq!(FLIP_RECT, [12.0, 61.0, 12.0, 12.0]);
            // Truncating cell division: 1-3 px left of the canvas is still cell 0.
            assert_eq!(flag_cell([25.0, 9.0], CANVAS), (0, 0));
            assert_eq!(flag_cell([27.0 + 95.0, 8.0 + 63.0], CANVAS), (23, 15));
            assert_eq!(flag_cell([27.0 + 8.5, 8.0 + 4.0], CANVAS), (2, 1));
        }
        {
            let grid = [0u8; 384];
            let mut ed = FlagEditor::default();
            assert_eq!((ed.tool, ed.color), (0, 0));
            // 1/2/3 select the dye slot; left writes slot + 1.
            ed.select_color(2);
            assert_eq!(ed.color, 2);
            ed.select_color(7);
            assert_eq!(ed.color, 2);
            let (c, v) = ed.press((3, 3), true, &grid).unwrap();
            assert_eq!((xy(&c), v), (vec![(3, 3)], 3));
            // Dragging two cells away joins the stamps with a line.
            let (c, _) = ed.drag_to((6, 3)).unwrap();
            assert_eq!(xy(&c), vec![(3, 3), (4, 3), (5, 3), (6, 3)]);
            let (c, _) = ed.drag_to((7, 4)).unwrap();
            assert_eq!(xy(&c), vec![(7, 4)]);
            assert!(ed.release((7, 4)).is_none(), "brushes paint while dragging");
            // Brush 2 stamps [0, 1]; brush 3 stamps [-1, 1]; right button erases (0).
            ed.select_tool(tool::BRUSH_2);
            let (c, v) = ed.press((0, 0), false, &grid).unwrap();
            assert_eq!((xy(&c), v), (vec![(0, 0), (0, 1), (1, 0), (1, 1)], 0));
            ed.select_tool(tool::BRUSH_3);
            let (c, _) = ed.press((5, 5), true, &grid).unwrap();
            assert_eq!(c.len(), 9);
            let (c, _) = ed.press((0, 0), true, &grid).unwrap();
            assert_eq!(c.len(), 4, "clipped at the corner");
            // Fill: 4-connected region of the start pixel, nothing when already that value.
            ed.select_tool(tool::FILL);
            let mut walled = [0u8; 384];
            for y in 0..FLAG_H {
                walled[idx(5, y)] = 1;
            }
            let (c, v) = ed.press((0, 0), true, &walled).unwrap();
            assert_eq!((c.len(), v), (5 * 16, 3));
            assert!(!ed.dragging());
            let (c, _) = ed.press((5, 2), false, &walled).unwrap();
            assert_eq!(c.len(), 16);
            assert!(ed.press((5, 2), true, &[3; 384]).unwrap().0.is_empty());
            // Shapes preview while dragging and commit on release.
            ed.select_tool(tool::RECTANGLE);
            assert!(ed.press((2, 2), true, &grid).is_none());
            assert_eq!(ed.preview((5, 4)).len(), 10);
            let (c, _) = ed.release((5, 4)).unwrap();
            assert_eq!(c.len(), 2 * 4 + 2);
            assert!(ed.preview((5, 4)).is_empty());
            ed.select_tool(tool::ELLIPSE);
            ed.press((0, 0), true, &grid);
            let (c, _) = ed.release((8, 6)).unwrap();
            let pts = xy(&c);
            assert!(pts.contains(&(0, 3)) && pts.contains(&(8, 3)) && pts.contains(&(4, 0)));
            assert!(!pts.contains(&(4, 3)), "outline only");
            ed.select_tool(tool::LINE);
            ed.press((0, 0), true, &grid);
            let (c, _) = ed.release((23, 0)).unwrap();
            assert_eq!(c.len(), 24);
            ed.select_tool(9);
            assert_eq!(ed.tool, tool::LINE);
        }
        {
            assert_eq!(
                bresenham((0, 0), (4, 2)),
                vec![(0, 0), (1, 0), (2, 1), (3, 1), (4, 2)]
            );
            assert_eq!(bresenham((0, 0), (0, -3)).len(), 4);
            assert_eq!(bresenham((2, 5), (2, 5)), vec![(2, 5)]);
            let steep = bresenham((0, 0), (2, 6));
            assert_eq!(steep.len(), 7);
            assert_eq!(*steep.last().unwrap(), (2, 6));
        }
    }
}
