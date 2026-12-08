//! Render pass recording helpers for terrain, effects, display post, and UI.

use super::*;

pub(super) fn scene_pass<'a>(
    enc: &'a mut CommandEncoder,
    target: &TextureView,
    depth: &TextureView,
    store_depth: bool,
    label: &str,
) -> RenderPass<'a> {
    fn scene_color(target: &TextureView) -> RenderPassColorAttachment<'_> {
        RenderPassColorAttachment {
            view: target,
            resolve_target: None,
            depth_slice: None,
            ops: Operations {
                load: LoadOp::Clear(Color::BLACK),
                store: StoreOp::Store,
            },
        }
    }
    enc.begin_render_pass(&RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(scene_color(target))],
        depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(Operations {
                load: LoadOp::Clear(0.),
                store: if store_depth {
                    StoreOp::Store
                } else {
                    StoreOp::Discard
                },
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    })
}
impl BtaRenderer {
    pub(super) fn draw_opaque(&self, pass: &mut RenderPass, culler: Option<&Culler>, n: u32) {
        // Draw opaque terrain and opaque entities BEFORE sky so RADV Early-Z
        // rejects all sky/celestial fragments occluded by solid geometry.
        pass.set_pipeline(&self.pipes.solid);
        if let Some(culler) = culler.filter(|_| n > 0) {
            if self.gpu.supports_mdi_count {
                pass.multi_draw_indirect_count(&culler.args.buf, 0, &culler.count, 0, n * 7);
            } else {
                pass.multi_draw_indirect(&culler.args.buf, 0, n * 7);
            }
        } else {
            for v in &self.visible {
                let r = &self.scene.records[v.slot as usize];
                for dir in 0..7 {
                    if v.faces & (1 << dir) != 0 {
                        let first = r.bucket_offsets[dir] * 6;
                        pass.draw(first..first + r.bucket_counts[dir] * 6, v.slot..v.slot + 1);
                    }
                }
            }
        }
        pass.set_pipeline(&self.pipes.custom);
        pass.set_vertex_buffer(0, self.scene.custom.buffer.slice(..));
        for v in self.visible_extra.iter().rev() {
            let range = &self.scene.ranges[v.slot as usize].custom;
            if !range.is_empty() {
                pass.draw(range.clone(), v.slot..v.slot + 1);
            }
        }
        self.models.draw(pass, &self.pipes.entity, Group::Opaque);
    }
    pub(super) fn draw_sky(&self, pass: &mut RenderPass, env: &Environment, orthographic: bool) {
        pass.set_pipeline(&self.pipes.sky);
        pass.draw(0..3, 0..1);
        if !env.fog_hidden && env.plan.sky {
            if env.atmosphere.sunrise_sunset_color.is_some() {
                pass.set_pipeline(&self.pipes.sunrise);
                pass.draw(0..48, 0..1);
            }
            pass.set_pipeline(&self.pipes.celestial);
            pass.draw(0..6, 0..2);
            if self.aurora.count != 0 {
                pass.set_pipeline(&self.pipes.aurora);
                pass.set_vertex_buffer(0, self.aurora.buffer.buf.slice(..));
                pass.draw(0..self.aurora.count, 0..1);
            }
            if env.atmosphere.star_brightness > 0. {
                pass.set_pipeline(&self.pipes.stars);
                pass.set_vertex_buffer(0, self.sky.stars.buf.slice(..));
                pass.draw(0..self.sky.star_vertices, 0..1);
            }
        }
        if !env.fog_hidden && env.plan.clouds && !orthographic && self.sky.cloud_faces > 0 {
            pass.set_vertex_buffer(0, self.sky.clouds.buf.slice(..));
            for pipeline in [&self.pipes.cloud_depth, &self.pipes.cloud] {
                pass.set_pipeline(pipeline);
                pass.draw(0..6, 0..self.sky.cloud_faces);
            }
        }
    }
    pub(super) fn draw_block_overlays(
        &self,
        pass: &mut RenderPass,
        ranges: &overlay::OverlayRanges,
    ) {
        pass.set_vertex_buffer(0, self.overlay.buf.slice(..));
        if !ranges.lines.is_empty() {
            pass.set_pipeline(&self.pipes.lines);
            pass.draw(ranges.lines.clone(), 0..1);
        }
        if !ranges.outline.is_empty() {
            pass.set_pipeline(&self.pipes.overlay_blend);
            pass.draw(ranges.outline.clone(), 0..1);
        }
        if !ranges.opaque.is_empty() {
            pass.set_pipeline(&self.pipes.boxes);
            pass.draw(ranges.opaque.clone(), 0..1);
        }
        if !ranges.mul.is_empty() {
            pass.set_pipeline(&self.pipes.overlay_mul);
            pass.draw(ranges.mul.clone(), 0..1);
        }
    }
    pub(super) fn draw_water(&self, pass: &mut RenderPass) {
        pass.set_vertex_buffer(0, self.scene.custom.buffer.slice(..));
        for (packed, custom) in [
            (&self.pipes.water_depth, &self.pipes.custom_water_depth),
            (&self.pipes.water, &self.pipes.custom_water),
        ]
        .into_iter()
        .skip(usize::from(!self.config.transparency_depth_check))
        {
            let mut water_pipe = 0u8;
            for v in &self.visible_extra {
                let ranges = &self.scene.ranges[v.slot as usize];
                if !ranges.water.is_empty() {
                    if water_pipe != 1 {
                        pass.set_pipeline(packed);
                        water_pipe = 1;
                    }
                    pass.draw(
                        ranges.water.start * 6..ranges.water.end * 6,
                        v.slot..v.slot + 1,
                    );
                }
                if !ranges.custom_water.is_empty() {
                    if water_pipe != 2 {
                        pass.set_pipeline(custom);
                        water_pipe = 2;
                    }
                    pass.draw(ranges.custom_water.clone(), v.slot..v.slot + 1);
                }
            }
        }
    }
    pub(super) fn draw_translucent_and_hand(
        &self,
        pass: &mut RenderPass,
        ranges: &overlay::OverlayRanges,
    ) {
        self.models
            .draw(pass, &self.pipes.entity_blend, Group::Translucent);
        pass.set_vertex_buffer(0, self.overlay.buf.slice(..));
        if !ranges.blend.is_empty() {
            pass.set_pipeline(&self.pipes.overlay_blend);
            pass.draw(ranges.blend.clone(), 0..1);
        }
        if !ranges.add.is_empty() {
            pass.set_pipeline(&self.pipes.overlay_add);
            pass.draw(ranges.add.clone(), 0..1);
        }
        self.models.draw(pass, &self.pipes.entity, Group::Hand);
        if !ranges.hand.is_empty() {
            pass.set_pipeline(&self.pipes.boxes);
            pass.set_vertex_buffer(0, self.overlay.buf.slice(..));
            pass.draw(ranges.hand.clone(), 0..1);
        }
    }
    pub(super) fn draw_ui(&self, pass: &mut RenderPass) {
        if !self.sprites.is_empty() {
            pass.set_vertex_buffer(0, self.ui.buf.slice(..));
            let mut first = 0;
            for batch in self.sprites.chunk_by(|a, b| a.inverted() == b.inverted()) {
                pass.set_pipeline(if batch[0].inverted() {
                    &self.pipes.invert
                } else {
                    &self.pipes.ui
                });
                let end = first + batch.len() as u32;
                pass.draw(0..6, first..end);
                first = end;
            }
        }
    }
    pub(super) fn draw_preview(&self, enc: &mut CommandEncoder, view: &TextureView) {
        // GuiInventory's player model: its own depth range over the GUI.
        let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
            label: Some("BTA GUI player preview"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: Operations {
                    load: LoadOp::Load,
                    store: StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                view: &self.depth,
                depth_ops: Some(Operations {
                    load: LoadOp::Clear(0.),
                    store: StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_bind_group(0, &self.bind, &[]);
        self.models
            .draw(&mut pass, &self.pipes.entity, Group::Preview);
    }
    /// `ItemRenderer.renderOverlays` and `GuiIngame` vignette, under the HUD.
    pub(super) fn screen_overlays(
        sprites: &mut Vec<crate::ui::Sprite>,
        ctx: &FrameCtx<'_>,
        light: &impl Fn(Vec3) -> u8,
    ) {
        let effects = &ctx.frame.effects;
        let assets = ctx.assets;
        let camera = &ctx.frame.camera;
        let [w, h] = ctx.dimensions.map(|v| v as f32);
        use crate::{atlas_gpu::misc, ui::Sprite};
        if effects.photo_ortho.is_some() {
            // WorldRenderer skips HudIngame overlays (vignette/pumpkin/etc.) in Photo Mode.
            return;
        }
        let fx = effects.screen;
        let full = [0., 0., w, h];
        if fx.pumpkin {
            sprites.push(Sprite::new(
                full,
                [0., 0., 1., 1.],
                [255; 4],
                12,
                misc::PUMPKIN,
            ));
        }
        if fx.vignette > 0. {
            let a = (fx.vignette.clamp(0., 1.) * 255.) as u8;
            sprites.push(Sprite::new(
                full,
                [0., 0., 1., 1.],
                [255, 255, 255, a],
                13,
                misc::VIGNETTE,
            ));
        }
        if camera.underwater {
            // Scrolls with the view: yaw / 64 and pitch / 64 texture offsets, 4x tiling.
            let yaw = camera.forward.x.atan2(-camera.forward.z).to_degrees();
            let pitch = (-camera.forward.y).asin().to_degrees();
            let (u, v) = (-yaw / 64., pitch / 64.);
            let l = light(camera.camera_pos.as_vec3());
            let b = sky::brightness_ramp((l >> 4).max(l & 15));
            let c = (b * 255.) as u8;
            sprites.push(Sprite::new(
                full,
                [u, v, u + 4., v + 4.],
                [c, c, c, 128],
                12,
                misc::WATER,
            ));
        }
        if fx.burning {
            let layer = u32::from(assets.atlas.layer("minecraft:block/fire"));
            if layer != 0 {
                // Two tilted fire sheets rising from the bottom corners.
                for (x0, flip) in [(-0.1 * w, false), (0.5 * w, true)] {
                    let uv = if flip {
                        [1., 0., 0., 1.]
                    } else {
                        [0., 0., 1., 1.]
                    };
                    sprites.push(Sprite::new(
                        [x0, 0.45 * h, 0.6 * w, 0.6 * h],
                        uv,
                        [255, 255, 255, 230],
                        3,
                        layer,
                    ));
                }
            }
        }
        if fx.portal > 0. {
            let layer = u32::from(assets.atlas.layer("minecraft:block/portal_nether"));
            if layer != 0 {
                let mut p = fx.portal.clamp(0., 1.);
                if p < 1. {
                    p = p * p * p * 0.8 + 0.2;
                }
                sprites.push(Sprite::new(
                    full,
                    [0., 0., 1., 1.],
                    [255, 255, 255, (p * 255.) as u8],
                    3,
                    layer,
                ));
            }
        }
    }
}
