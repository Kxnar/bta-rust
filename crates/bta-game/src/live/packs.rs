//! "Apply Asset Packs" (`TexturePackList.refreshIfReady`) and language switches
//! (`I18n.reload`) for the running client.

use super::LiveApp;
use crate::{app, gui::sheets, packs};

impl LiveApp {
    pub(super) fn apply_pending_asset_packs(&mut self) {
        if self.active_asset_packs != self.launcher.config.asset_packs {
            self.apply_asset_packs(true);
        }
    }

    /// Reload the assets when the selected packs no longer match the loaded ones,
    /// then recreate the renderer and audio so textures, models and sounds follow.
    pub(super) fn apply_asset_packs(&mut self, apply_selection: bool) {
        self.reload_asset_selection(apply_selection, false);
    }

    pub(super) fn reload_client_resources(&mut self) {
        self.reload_asset_selection(false, true);
    }

    fn reload_asset_selection(&mut self, apply_selection: bool, force: bool) {
        tracing::info!(apply_selection, force, "reloading resources");
        let root = bta_assets::paths::version_root();
        let Some(base) = bta_assets::paths::current_cache_dir(&root) else {
            tracing::warn!("resource reload needs prepared assets");
            self.gui.set_status("Assets not prepared");
            return;
        };
        let mut config = self.launcher.config.clone();
        if !apply_selection {
            config.asset_packs.clone_from(&self.active_asset_packs);
        }
        let selection = match packs::load_selection(&base, &config) {
            Ok(selection) => selection,
            Err(e) => {
                tracing::warn!("asset pack reload failed: {e:#}");
                self.gui
                    .set_status(format!("asset packs failed to load: {e:#}"));
                return;
            }
        };
        let failure = (!selection.skipped.is_empty())
            .then(|| format!("Asset packs skipped: {}", selection.skipped.join(", ")));
        self.active_asset_packs = selection.applied;
        if !force && selection.assets.cache_dir == self.assets.cache_dir {
            if let Some(message) = failure {
                self.gui.set_status(message);
            }
            return;
        }
        sheets::reset();
        self.assets = sheets::shared(selection.assets);
        let c = &self.launcher.config;
        self.audio = app::audio_engine(&self.assets, false, c.master_volume);
        app::apply_sound_volumes(&self.audio, c);
        self.music.sync_sounds(&self.assets.sounds);
        if force {
            self.music.restart(crate::gui::music_settings(c).frequency);
        }
        // Drop the old device before creating the new one on the same window.
        self.renderer = None;
        if self.window.is_some()
            && let Err(e) = self.ensure_renderer()
        {
            tracing::error!("renderer reload failed: {e:#}");
            self.gui
                .set_status(format!("renderer reload failed: {e:#}"));
            return;
        }
        if let Some(s) = &mut self.session {
            s.sim.world.invalidate_all_sections();
        }
        let n = self.active_asset_packs.len();
        self.gui.set_status(if let Some(message) = failure {
            message
        } else if n == 0 {
            "Asset packs applied: Default".to_string()
        } else {
            format!("Asset packs applied ({n} selected)")
        });
    }

    /// Reload translations for `config.language` over the loaded cache. Textures
    /// are unchanged, so the renderer keeps its copy of the assets.
    pub(super) fn reload_language(&mut self) {
        match packs::load_assets(&self.assets.cache_dir, &self.launcher.config) {
            Ok(a) => self.assets = sheets::shared(a),
            Err(e) => {
                tracing::warn!("language reload failed: {e:#}");
                self.gui
                    .set_status(format!("language reload failed: {e:#}"));
            }
        }
    }
}
