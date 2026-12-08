//! World overlays from `RenderGlobal.drawDebugEntityOutlines` and `drawDebugChunkBorders`.

use bta_world::{Aabb, Sim};
use glam::Vec3;

type Lines = Vec<([Vec3; 2], [u8; 4])>;
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];

/// `DebugRender` base frame times, in physical pixels independently of GUI scale.
pub(crate) struct FrameTimes {
    samples: [f32; 512],
    cursor: usize,
}

impl Default for FrameTimes {
    fn default() -> Self {
        Self {
            samples: [0.; 512],
            cursor: 0,
        }
    }
}

impl FrameTimes {
    pub(crate) fn draw(
        &mut self,
        ui: &mut bta_render::UiDrawList,
        [width, height]: [u32; 2],
        duration_ms: f32,
        fps: f64,
        target: Option<f32>,
    ) {
        const PX_PER_MS: f32 = 5.;
        self.samples[self.cursor] = duration_ms;
        self.cursor = (self.cursor + 1) % self.samples.len();
        let bottom = height as f32;
        let w = width.min(self.samples.len() as u32) as f32;
        for ms in [1000. / 30., 1000. / 60.] {
            let h = (ms * PX_PER_MS).floor().min(bottom);
            ui.rect([0., bottom - h, w, h], [0, 0, 0, 127]);
        }
        for (i, &ms) in self.samples.iter().take(w as usize).enumerate() {
            let h = (ms * PX_PER_MS).floor().min(bottom);
            if h <= 0. {
                continue;
            }
            let relative = ((i + self.samples.len() - self.cursor) % self.samples.len()) as f32
                / self.samples.len() as f32;
            let gray = (relative * relative * 255.) as u8;
            ui.rect([i as f32, bottom - h, 1., h], [gray, gray, gray, 255]);
        }
        for (ms, color) in [
            (Some(50.), RED),
            (target.filter(|&hz| hz > 0.).map(|hz| 1000. / hz), GREEN),
        ] {
            if let Some(ms) = ms {
                let y = bottom - (ms * PX_PER_MS).floor();
                if y >= 0. {
                    ui.rect([0., y, w, 1.], color);
                }
            }
        }
        let samples = self.samples.iter().copied().filter(|&ms| ms > 0.);
        let average = samples.clone().sum::<f32>() / samples.count().max(1) as f32;
        ui.text_shadow([512., bottom - 48.], &format!("{fps:.0} FPS"), 2., [255; 4]);
        ui.text_shadow(
            [512., bottom - 32.],
            &format!("Average: {average:.2} ms"),
            2.,
            [255; 4],
        );
        ui.text_shadow([512., bottom - 16.], "Frame", 2., [255; 4]);
    }
}

pub(crate) fn chunk_borders(lines: &mut Lines, sim: &Sim) {
    let player = sim.player.position;
    let x = (player.x.floor() as i32 & !15) as f32;
    let z = (player.z.floor() as i32 & !15) as f32;
    let height = sim.world.generator.world_type.height() as i32;
    for dx in -1..=2 {
        for dz in -1..=2 {
            let start = Vec3::new(x + (dx * 16) as f32, 0., z + (dz * 16) as f32);
            lines.push(([start, start.with_y(height as f32)], RED));
        }
    }
    for y in (0..=height).step_by(2) {
        rectangle(
            lines,
            Vec3::new(x, y as f32, z),
            Vec3::new(x + 16., y as f32, z + 16.),
            GREEN,
        );
    }
    // The interior vertical guides use the literal 256 from the Java renderer.
    for n in (2..16).step_by(2) {
        let n = n as f32;
        for (px, pz) in [(x + n, z), (x + n, z + 16.), (x, z + n), (x + 16., z + n)] {
            lines.push(([Vec3::new(px, 0., pz), Vec3::new(px, 256., pz)], GREEN));
        }
    }
}

pub(crate) fn collision_boxes(lines: &mut Lines, sim: &Sim, partial: f32) {
    for bounds in sim.debug_contact_boxes() {
        wire_box(lines, bounds, [0, 0, 255, 255]);
    }
    let range = if sim.player.creative() { 100. } else { 10. };
    let outlines = sim.debug_outlines(partial);
    let Some(local) = outlines.first() else {
        return;
    };
    let search = local
        .bounds
        .expand(-range, -range, -range)
        .expand(range, range, range);
    for outline in outlines {
        if !outline.bounds.intersects(&search) {
            continue;
        }
        let bounds = outline.bounds;
        wire_box(lines, bounds, [255; 4]);
        let head_y = outline.feet.y + outline.head_height;
        wire_box(
            lines,
            Aabb {
                min_y: head_y - 0.005,
                max_y: head_y + 0.005,
                ..bounds
            },
            RED,
        );
        wire_box(
            lines,
            Aabb {
                min_y: outline.feet.y - 0.005,
                max_y: outline.feet.y + 0.005,
                ..bounds
            },
            [255, 0, 255, 255],
        );
        let eye = outline.feet.as_vec3().with_y(head_y as f32);
        lines.push((
            [
                eye,
                eye + crate::app::look_vector(outline.yaw, outline.pitch),
            ],
            GREEN,
        ));
    }
}

fn wire_box(lines: &mut Lines, bounds: Aabb, color: [u8; 4]) {
    let min = Vec3::new(
        bounds.min_x as f32,
        bounds.min_y as f32,
        bounds.min_z as f32,
    );
    let max = Vec3::new(
        bounds.max_x as f32,
        bounds.max_y as f32,
        bounds.max_z as f32,
    );
    rectangle(lines, min, max.with_y(min.y), color);
    rectangle(lines, min.with_y(max.y), max, color);
    for (x, z) in [
        (min.x, min.z),
        (min.x, max.z),
        (max.x, min.z),
        (max.x, max.z),
    ] {
        lines.push(([Vec3::new(x, min.y, z), Vec3::new(x, max.y, z)], color));
    }
}

fn rectangle(lines: &mut Lines, min: Vec3, max: Vec3, color: [u8; 4]) {
    let b = Vec3::new(max.x, min.y, min.z);
    let d = Vec3::new(min.x, min.y, max.z);
    lines.extend([
        ([min, b], color),
        ([b, max], color),
        ([max, d], color),
        ([d, min], color),
    ]);
}
