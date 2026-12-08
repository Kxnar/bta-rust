//! "Apply Asset Packs" (`TexturePackList.refreshIfReady`) and language switches
//! (`I18n.reload`) for the running client.

use super::LiveApp;
use crate::{app, gui::sheets, packs};

impl LiveApp {
    /// Reload the assets when the selected packs no longer match the loaded ones,
    /// then recreate the renderer and audio so textures, models and sounds follow.
    pub(super) fn apply_asset_packs(&mut self, apply_selection: bool) {
        let root = bta_assets::paths::version_root();
        let Some(base) = bta_assets::paths::current_cache_dir(&root) else {
            self.gui.set_status("Assets not prepared");
            return;
        };
        let mut config = self.launcher.config.clone();
        if !apply_selection {
            config.asset_packs.clone_from(&self.active_asset_packs);
        }
        let dir = packs::cache_dir_for(&base, &config);
        if dir == self.assets.cache_dir {
            return;
        }
        let assets = match packs::load_assets(&dir, &config) {
            Ok(a) => a,
            Err(e) => {
                self.gui
                    .set_status(format!("asset packs failed to load: {e:#}"));
                return;
            }
        };
        self.active_asset_packs = config.asset_packs;
        sheets::reset();
        self.assets = sheets::shared(assets);
        let c = &self.launcher.config;
        self.audio = app::audio_engine(&self.assets, false, c.master_volume);
        app::apply_sound_volumes(&self.audio, c);
        self.music.sync_sounds(&self.assets.sounds);
        // Drop the old device before creating the new one on the same window.
        self.renderer = None;
        if self.window.is_some()
            && let Err(e) = self.ensure_renderer()
        {
            self.gui
                .set_status(format!("renderer reload failed: {e:#}"));
            return;
        }
        if let Some(s) = &mut self.session {
            s.sim.world.invalidate_all_sections();
        }
        let n = self.active_asset_packs.len();
        self.gui.set_status(if n == 0 {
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
            Err(e) => self
                .gui
                .set_status(format!("language reload failed: {e:#}")),
        }
    }
}
