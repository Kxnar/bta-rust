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

pub(super) fn scene_pass_continue<'a>(
    enc: &'a mut CommandEncoder,
    target: &TextureView,
    depth: &TextureView,
    store_depth: bool,
    label: &str,
) -> RenderPass<'a> {
    enc.begin_render_pass(&RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(RenderPassColorAttachment {
            view: target,
            resolve_target: None,
            depth_slice: None,
            ops: Operations {
                load: LoadOp::Load,
                store: StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(Operations {
                load: LoadOp::Load,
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

pub(super) fn fullscreen_pass<'a>(
    enc: &'a mut CommandEncoder,
    target: &TextureView,
    label: &str,
) -> RenderPass<'a> {
    enc.begin_render_pass(&RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(RenderPassColorAttachment {
            view: target,
            resolve_target: None,
            depth_slice: None,
            ops: Operations {
                load: LoadOp::Clear(Color::BLACK),
                store: StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        ..Default::default()
    })
}

pub(super) fn model_ui_pass<'a>(
    enc: &'a mut CommandEncoder,
    target: &TextureView,
    depth: &TextureView,
) -> RenderPass<'a> {
    enc.begin_render_pass(&RenderPassDescriptor {
        label: Some("BTA UI with model depth"),
        color_attachments: &[Some(RenderPassColorAttachment {
            view: target,
            resolve_target: None,
            depth_slice: None,
            ops: Operations {
                load: LoadOp::Load,
                store: StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(Operations {
                load: LoadOp::Clear(0.),
                store: StoreOp::Discard,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    })
}
impl BtaRenderer {
    pub(super) fn draw_opaque_phase1(&self, pass: &mut RenderPass, culler: &Culler, n: u32) {
        pass.set_index_buffer(self.scene.quad_indices.slice(..), IndexFormat::Uint32);
        pass.set_pipeline(&self.pipes.solid);
        // Near 25% of sections first, then far 75%, for maximum RADV Early-Z rejection.
        pass.multi_draw_indexed_indirect_count(
            &culler.indexed_args.buf,
            culler.opaque_near_offset(),
            &culler.counts,
            0,
            n * 7,
        );
        pass.multi_draw_indexed_indirect_count(
            &culler.indexed_args.buf,
            culler.opaque_far_offset(),
            &culler.counts,
            28,
            n * 7,
        );
    }
    pub(super) fn draw_opaque_phase2(&self, pass: &mut RenderPass, culler: &Culler, n: u32) {
        pass.set_index_buffer(self.scene.quad_indices.slice(..), IndexFormat::Uint32);
        pass.set_pipeline(&self.pipes.solid);
        pass.multi_draw_indexed_indirect_count(
            &culler.indexed_args.buf,
            culler.p2_opaque_offset(),
            &culler.counts,
            24,
            n * 7,
        );
        pass.set_pipeline(&self.pipes.solid_cutout);
        pass.multi_draw_indexed_indirect_count(
            &culler.indexed_args.buf,
            culler.cutout_near_offset(),
            &culler.counts,
            4,
            n * 7,
        );
        pass.multi_draw_indexed_indirect_count(
            &culler.indexed_args.buf,
            culler.cutout_far_offset(),
            &culler.counts,
            32,
            n * 7,
        );
        pass.set_pipeline(&self.pipes.custom);
        pass.set_vertex_buffer(0, self.scene.custom.buffer.slice(..));
        pass.multi_draw_indirect_count(
            &culler.direct_args.buf,
            culler.custom_offset(),
            &culler.counts,
            8,
            n,
        );
        pass.set_pipeline(&self.pipes.leaves);
        pass.multi_draw_indirect_count(
            &culler.direct_args.buf,
            culler.leaves_offset(),
            &culler.counts,
            12,
            n,
        );
        self.draw_opaque_entities(pass);
    }
    fn draw_opaque_entities(&self, pass: &mut RenderPass) {
        self.models.draw(pass, &self.pipes.entity, Group::Opaque);
        self.models
            .draw(pass, &self.pipes.entity_culled, Group::OpaqueCulled);
    }

    pub(super) fn draw_opaque(&self, pass: &mut RenderPass, culler: Option<&Culler>, n: u32) {
        // Draw opaque terrain (no `discard` -> full Early-Z/Hi-Z) before cutout & sky.
        pass.set_index_buffer(self.scene.quad_indices.slice(..), IndexFormat::Uint32);
        if let Some(culler) = culler.filter(|_| n > 0) {
            pass.set_pipeline(&self.pipes.solid);
            if self.gpu.supports_mdi_count {
                pass.multi_draw_indexed_indirect_count(
                    &culler.indexed_args.buf,
                    culler.opaque_near_offset(),
                    &culler.counts,
                    0,
                    n * 7,
                );
                pass.multi_draw_indexed_indirect_count(
                    &culler.indexed_args.buf,
                    culler.opaque_far_offset(),
                    &culler.counts,
                    28,
                    n * 7,
                );
                pass.multi_draw_indexed_indirect_count(
                    &culler.indexed_args.buf,
                    culler.p2_opaque_offset(),
                    &culler.counts,
                    24,
                    n * 7,
                );
            } else {
                pass.multi_draw_indexed_indirect(
                    &culler.indexed_args.buf,
                    culler.opaque_near_offset(),
                    n * 7,
                );
            }
            pass.set_pipeline(&self.pipes.solid_cutout);
            if self.gpu.supports_mdi_count {
                pass.multi_draw_indexed_indirect_count(
                    &culler.indexed_args.buf,
                    culler.cutout_near_offset(),
                    &culler.counts,
                    4,
                    n * 7,
                );
                pass.multi_draw_indexed_indirect_count(
                    &culler.indexed_args.buf,
                    culler.cutout_far_offset(),
                    &culler.counts,
                    32,
                    n * 7,
                );
            } else {
                pass.multi_draw_indexed_indirect(
                    &culler.indexed_args.buf,
                    culler.cutout_near_offset(),
                    n * 7,
                );
            }
            pass.set_pipeline(&self.pipes.custom);
            pass.set_vertex_buffer(0, self.scene.custom.buffer.slice(..));
            if self.gpu.supports_mdi_count {
                pass.multi_draw_indirect_count(
                    &culler.direct_args.buf,
                    culler.custom_offset(),
                    &culler.counts,
                    8,
                    n,
                );
            } else {
                pass.multi_draw_indirect(&culler.direct_args.buf, culler.custom_offset(), n);
            }
            pass.set_pipeline(&self.pipes.leaves);
            if self.gpu.supports_mdi_count {
                pass.multi_draw_indirect_count(
                    &culler.direct_args.buf,
                    culler.leaves_offset(),
                    &culler.counts,
                    12,
                    n,
                );
            } else {
                pass.multi_draw_indirect(&culler.direct_args.buf, culler.leaves_offset(), n);
            }
        } else {
            pass.set_pipeline(&self.pipes.solid);
            for v in &self.visible {
                let r = &self.scene.records[v.slot as usize];
                for dir in 0..7 {
                    if v.faces & (1 << dir) != 0 {
                        let count = r.bucket_counts[dir];
                        let base = (r.bucket_offsets[dir] * 4) as i32;
                        pass.draw_indexed(0..count * 6, base, v.slot..v.slot + 1);
                    }
                }
            }
            pass.set_pipeline(&self.pipes.solid_cutout);
            for v in &self.visible {
                let r = &self.scene.records[v.slot as usize];
                for dir in 0..7 {
                    let count = r.cutout_counts[dir];
                    if count > 0 && v.faces & (1 << dir) != 0 {
                        let base = (r.cutout_offsets[dir] * 4) as i32;
                        pass.draw_indexed(0..count * 6, base, v.slot..v.slot + 1);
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
            pass.set_pipeline(&self.pipes.leaves);
            for v in self.visible_extra.iter().rev() {
                let range = &self.scene.ranges[v.slot as usize].leaves;
                if !range.is_empty() {
                    pass.draw(range.clone(), v.slot..v.slot + 1);
                }
            }
        }
        self.draw_opaque_entities(pass);
    }
    pub(super) fn draw_sky(
        &self,
        pass: &mut RenderPass,
        env: &Environment,
        orthographic: bool,
        ranges: &overlay::OverlayRanges,
    ) {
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
        // WorldRenderer draws lit effects, then depth-tested particles before clouds.
        if !ranges.rubyglass.is_empty()
            || !ranges.particles.is_empty()
            || !ranges.footprints.is_empty()
        {
            pass.set_vertex_buffer(0, self.overlay.buf.slice(..));
            if !ranges.rubyglass.is_empty() {
                pass.set_pipeline(&self.pipes.rubyglass);
                pass.draw(ranges.rubyglass.clone(), 0..1);
            }
            // Footprints use LEQUAL like the other lit particles. Overlapping
            // prints on one surface accumulate opacity.
            if !ranges.footprints.is_empty() {
                pass.set_pipeline(&self.pipes.overlay_blend);
                pass.draw(ranges.footprints.clone(), 0..1);
            }
            if !ranges.particles.is_empty() {
                pass.set_pipeline(&self.pipes.particles);
                pass.draw(ranges.particles.clone(), 0..1);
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
    /// Slimes and charged creepers blend with whatever is behind them, so they follow the
    /// sky. Java draws entities before water.
    pub(super) fn draw_blended_entities(&self, pass: &mut RenderPass) {
        self.models
            .draw(pass, &self.pipes.entity_blend, Group::Translucent);
        self.models
            .draw(pass, &self.pipes.entity_charged, Group::Charged);
        self.models
            .draw(pass, &self.pipes.spider_eyes, Group::SpiderEyes);
        self.models.draw(pass, &self.pipes.entity_tint, Group::Tint);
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
    pub(super) fn draw_water(&self, pass: &mut RenderPass, culler: Option<&Culler>, n: u32) {
        pass.set_index_buffer(self.scene.quad_indices.slice(..), IndexFormat::Uint32);
        pass.set_vertex_buffer(0, self.scene.custom.buffer.slice(..));
        if let Some(culler) = culler.filter(|_| n > 0 && self.config.transparency_depth_check) {
            // Depth prepass establishes the nearest translucent surface; only fragments at
            // that exact depth pass the subsequent GreaterEqual color pass.
            for (packed, custom) in [
                (&self.pipes.water_depth, &self.pipes.custom_water_depth),
                (&self.pipes.water, &self.pipes.custom_water),
            ] {
                pass.set_pipeline(packed);
                if self.gpu.supports_mdi_count {
                    pass.multi_draw_indexed_indirect_count(
                        &culler.indexed_args.buf,
                        culler.water_offset(),
                        &culler.counts,
                        16,
                        n,
                    );
                } else {
                    pass.multi_draw_indexed_indirect(
                        &culler.indexed_args.buf,
                        culler.water_offset(),
                        n,
                    );
                }
                pass.set_pipeline(custom);
                if self.gpu.supports_mdi_count {
                    pass.multi_draw_indirect_count(
                        &culler.direct_args.buf,
                        culler.custom_water_offset(),
                        &culler.counts,
                        20,
                        n,
                    );
                } else {
                    pass.multi_draw_indirect(
                        &culler.direct_args.buf,
                        culler.custom_water_offset(),
                        n,
                    );
                }
            }
            return;
        }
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
                    let count = ranges.water.end - ranges.water.start;
                    pass.draw_indexed(
                        0..count * 6,
                        (ranges.water.start * 4) as i32,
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
            for batch in self.sprites.chunk_by(|a, b| {
                let key = |s: &crate::ui::Sprite| {
                    (s.inverted(), s.posed_block(), s.scissor((0, 0)).is_some())
                };
                key(a) == key(b)
            }) {
                // HUD-08: only the last of adjacent scissor markers matters.
                if let Some([x, y, w, h]) =
                    batch.last().and_then(|s| s.scissor(self.gpu.dimensions()))
                {
                    pass.set_scissor_rect(x, y, w, h);
                    first += batch.len() as u32;
                    continue;
                }
                pass.set_pipeline(if batch[0].inverted() {
                    &self.pipes.invert
                } else if batch[0].posed_block() {
                    &self.pipes.ui_model
                } else {
                    &self.pipes.ui
                });
                let end = first + batch.len() as u32;
                pass.draw(0..6, first..end);
                first = end;
            }
        }
    }
    pub(super) fn draw_preview(
        &self,
        enc: &mut CommandEncoder,
        view: &TextureView,
        previews: &[PreviewSpec],
    ) {
        // Inventory and guidebook models share a depth range over the GUI.
        let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
            label: Some("BTA GUI entity preview"),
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
        for (index, spec) in previews.iter().enumerate() {
            let Some([x, y, width, height]) = spec.scissor(self.gpu.dimensions()) else {
                continue;
            };
            pass.set_scissor_rect(x, y, width, height);
            self.models
                .draw(&mut pass, &self.pipes.entity, Group::Preview(index));
            if self.models.has(Group::PreviewBlend(index)) {
                self.models.draw(
                    &mut pass,
                    &self.pipes.entity_blend,
                    Group::PreviewBlend(index),
                );
            }
        }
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
        if fx.burning {
            let (texture, tint) = if fx.sulfuric_fire {
                ("minecraft:block/fire_sulfuric", [255, 179, 61, 217])
            } else {
                ("minecraft:block/fire", [255, 255, 255, 217])
            };
            let layer = u32::from(assets.atlas.layer(texture));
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
                        tint,
                        3,
                        layer,
                    ));
                }
            }
        }
        if let Some((block, meta)) = fx.in_wall
            && let Some(layer) = assets.block_overlay_layer(block, meta)
        {
            // MODEL-10: `ItemRenderer.renderInsideOfBlock`, mirrored. Java leaves blending off
            // here, so its half alpha has no effect.
            let c = if effects.fullbright { 255 } else { 26 };
            let uv = [1., 0., 0., 1.];
            sprites.push(Sprite::new(full, uv, [c, c, c, 255], 3, layer.into()));
        }
        if camera.underwater {
            let frame = ctx.frame;
            let source = frame.world.source;
            let (rotation, raw) = frame.world.first_person_overlay.map_or_else(
                || {
                    let forward = camera.forward;
                    let angles = [
                        (-forward.x).atan2(forward.z).to_degrees(),
                        (-forward.y).asin().to_degrees(),
                    ];
                    (angles, light(camera.camera_pos.as_vec3()))
                },
                |(angles, sample)| {
                    let raw = source.map_or_else(
                        || light(Vec3::new(sample.x as f32, sample.y as f32, sample.z as f32)),
                        |world| world.entity_light(sample),
                    );
                    (angles, raw)
                },
            );
            let kind = source.map(|w| w.generator.world_type);
            let sky_darkness = effects
                .sky_darkness
                .unwrap_or_else(|| frame.world.season.sky_darkness(frame.world.partial_tick));
            let nether = effects.dimension == crate::Dimension::Nether;
            let has_sky = kind.map_or(!nether, |kind| kind.has_sky());
            let c = underwater_tint(
                raw,
                sky_darkness,
                has_sky,
                nether,
                effects.fullbright || kind == Some(bta_world::WorldType::Debug),
            );
            sprites.push(Sprite::new(
                full,
                underwater_uv(rotation),
                [c, c, c, 128],
                12,
                misc::WATER,
            ));
        }
        if fx.portal > 0. {
            let layer = u32::from(assets.atlas.layer("minecraft:block/portal_nether"));
            if layer != 0 {
                let p = portal_opacity(fx.portal);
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

fn underwater_uv([yaw, pitch]: [f32; 2]) -> [f32; 4] {
    let u = -yaw / 64.;
    let v = pitch / 64.;
    [4. + u, v, u, 4. + v]
}

fn underwater_tint(raw: u8, darkness: u8, has_sky: bool, nether: bool, fullbright: bool) -> u8 {
    if fullbright {
        return 255;
    }
    let sky = if has_sky {
        (raw >> 4).saturating_sub(darkness)
    } else {
        0
    };
    let block = raw & 15;
    let min = if nether { 0.15 } else { 0.05 };
    (sky::brightness_ramp_with_min(sky.max(block), min) * 255.) as u8
}

fn portal_opacity(intensity: f32) -> f32 {
    let p = intensity.clamp(0., 1.).powi(2);
    p * p * 0.8 + 0.2
}

#[cfg(test)]
mod overlay_tests {
    use super::*;

    #[test]
    fn water_and_portal_screen_overlays() {
        {
            assert_eq!(underwater_uv([0., 0.]), [4., 0., 0., 4.]);
            assert_eq!(underwater_uv([64., 32.]), [3., 0.5, -1., 4.5]);
            assert_eq!(underwater_uv([-64., -32.]), [5., -0.5, 1., 3.5]);
            // Java ChunkSection gets level 4 from sky 15 minus skylightSubtracted 11.
            assert_eq!(underwater_tint(0xf0, 11, true, false, false), 32);
            assert_eq!(underwater_tint(0xf0, 0, true, false, false), 255);
            assert_eq!(underwater_tint(0xf8, 11, true, false, false), 66);
            assert_eq!(underwater_tint(0xf0, 0, false, true, false), 38);
            assert_eq!(underwater_tint(0, 15, true, false, true), 255);
        }
        {
            assert_eq!(portal_opacity(0.5), 0.25);
            assert_eq!(portal_opacity(1.), 1.);
        }
    }
}
