//! Minecraft.screenshotListener and ScreenshotHelper.takePanoramaScreenshot (8.0.1).

use super::{LiveApp, frame::apply_frame_settings, screenshot_dir};
use crate::{
    app,
    present::{camera, effects::FrameOptions, entities, tile_entities},
};
use anyhow::{Context, Result};
use bta_render::{BtaRenderer, UiDrawList};
use image::RgbImage;
use std::{collections::HashSet, path::Path};
use winit::keyboard::KeyCode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Capture {
    Normal,
    Panorama,
}

impl Capture {
    // Latch Ctrl on the screenshot binding's down edge, not on the next redraw.
    pub(super) fn from_keys(keys: &HashSet<KeyCode>) -> Self {
        if keys.contains(&KeyCode::ControlLeft) || keys.contains(&KeyCode::ControlRight) {
            Self::Panorama
        } else {
            Self::Normal
        }
    }
}

const SIDE: u32 = 1024;

impl LiveApp {
    pub(super) fn take_panorama(&mut self) -> Result<()> {
        let config = self.renderer_config();
        let s = self
            .session
            .as_mut()
            .context("panorama requires a player")?;
        let mut renderer = BtaRenderer::new_headless(self.assets.clone(), config)?;
        renderer.set_season(s.sim.seasons);
        // Partial tick zero selects the previous tick's position.
        let p = s.sim.player.position;
        let feet = if p.distance(s.prev_pos) > 8. {
            p
        } else {
            s.prev_pos
        };
        let eye = feet + (s.sim.player.eye() - p) + entities::mounted_eye_offset(&s.sim);
        renderer.flush_all_meshes(&mut s.sim.world, eye)?;
        let cfg = &self.launcher.config;
        let mut extra = app::SampledEffects::sample(
            &s.fx,
            &s.sim,
            0.,
            FrameOptions {
                world_overlays: false,
                vignette: false,
                tick_animations: false,
            },
        );
        extra.effects.tile_entities = tile_entities::render(&s.sim, 0., None);
        extra.effects.items_3d = cfg.option_switch("3Ditems", false);
        extra.effects.entity_shadows = cfg.option_switch("entity_shadows", true);
        extra.effects.player_skin = crate::gui::player_skin(cfg);
        extra.effects.fullbright = self.fullbright;
        let empty = UiDrawList::new();
        let stamp = chrono::Local::now().timestamp_millis();
        save_panorama(&screenshot_dir(), stamp, |yaw| {
            let camera = camera::camera_view(
                &s.sim.world,
                app::View {
                    eye,
                    yaw,
                    pitch: 0.,
                },
                s.fx.camera,
            );
            // WorldRenderer truncates 30 + 100 * 0.6056338 before modifiers.
            let fov =
                s.fx.modified_fov(90., app::eye_underwater(&s.sim, camera.eye), 0.);
            let view = app::sample_view(
                &s.sim,
                camera,
                fov,
                0.,
                |id| renderer.item_icon_layer(id),
                false,
            );
            let mut frame = extra
                .clone()
                .world_frame(view, &s.sim, self.render_distance, false);
            apply_frame_settings(&mut frame, cfg, Some(&s.sim));
            frame.world.selection = None;
            frame.world.selected_entity_bounds = None;
            frame.world.mob_labels.clear();
            renderer.render_frame(&frame, &empty)?;
            Ok(())
        })
    }
}

fn save_panorama(
    dir: &Path,
    stamp: i64,
    mut render_world: impl FnMut(f32) -> Result<()>,
) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    // ScreenshotHelper allocates its own color attachment. ShadersRenderer
    // immediately rebinds its world framebuffer and never writes back to that
    // attachment. Both a flat and an overworld capture on the pinned client
    // yielded black RGB faces, including with post and final shaders disabled.
    // Reading the renderer's output here would change the saved Java pixels.
    let capture = RgbImage::new(SIDE, SIDE);
    let mut strip = RgbImage::new(4 * SIDE, SIDE);
    for index in 0..4 {
        render_world(index as f32 * 90.)?;
        capture.save(dir.join(format!("{stamp}-{index}.png")))?;
        image::imageops::replace(&mut strip, &capture, i64::from(index * SIDE), 0);
    }
    strip.save(dir.join(format!("{stamp}.png")))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panorama_uses_either_control_key_only() {
        for key in [KeyCode::ControlLeft, KeyCode::ControlRight] {
            assert_eq!(Capture::from_keys(&HashSet::from([key])), Capture::Panorama);
        }
        assert_eq!(Capture::from_keys(&HashSet::new()), Capture::Normal);
        assert_eq!(
            Capture::from_keys(&HashSet::from([KeyCode::ShiftLeft])),
            Capture::Normal
        );
    }

    #[test]
    fn panorama_matches_shader_renderer_detached_capture() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("bta-panorama-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let result = (|| -> Result<()> {
            let mut yaws = Vec::new();
            save_panorama(&dir, 1797136078891, |yaw| {
                yaws.push(yaw);
                Ok(())
            })?;
            assert_eq!(yaws, [0., 90., 180., 270.]);
            assert_eq!(std::fs::read_dir(&dir)?.count(), 5);
            for (suffix, width) in [
                ("-0", 1024),
                ("-1", 1024),
                ("-2", 1024),
                ("-3", 1024),
                ("", 4096),
            ] {
                let png = image::open(dir.join(format!("1797136078891{suffix}.png")))?;
                assert_eq!((png.width(), png.height()), (width, 1024));
                assert_eq!(png.color(), image::ColorType::Rgb8);
                assert!(png.as_bytes().iter().all(|&v| v == 0));
            }
            Ok(())
        })();
        std::fs::remove_dir_all(dir)?;
        result
    }
}
