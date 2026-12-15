//! Standalone launcher backend, independent of Prism Launcher.
//!
//! [`Launcher`] gathers everything a launcher screen shows (config, prepared-asset
//! status, native worlds, Prism worlds and BTA sources) and performs its actions
//! (prepare, import, create, delete, choose a world). Both the CLI and the windowed
//! client's menus drive it.

use crate::{
    app::PlayOptions,
    config::{self, GameConfig, PrismWorldSummary, WorldManager, WorldSummary},
};
use anyhow::{Context, Result};
use bta_prepare::{DiscoveryConfig, JarSourceKind, PrepareOptions, PrepareOutcome};
use bta_world::WorldType;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Where the launcher keeps its state; every path is overridable for tests.
#[derive(Clone, Debug)]
pub(crate) struct LauncherPaths {
    pub(crate) config_file: PathBuf,
    pub(crate) saves_root: PathBuf,
    /// Prepared-asset cache root (`$XDG_CACHE_HOME/bta-rust/v8.0.1`).
    pub(crate) cache_root: PathBuf,
    /// Prism Launcher data directory; `None` disables Prism discovery.
    pub(crate) prism_root: Option<PathBuf>,
    /// Directory searched for `bta.v8.0.1.mmc.zip`.
    pub(crate) downloads_dir: Option<PathBuf>,
}

impl Default for LauncherPaths {
    fn default() -> Self {
        Self {
            config_file: GameConfig::default_path(),
            saves_root: WorldManager::default_root(),
            cache_root: bta_assets::paths::version_root(),
            prism_root: bta_prepare::discovery::default_prism_root(),
            downloads_dir: dirs::download_dir()
                .or_else(|| dirs::home_dir().map(|h| h.join("Downloads"))),
        }
    }
}

/// A BTA 8.0.1 source the preparer can use.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct SourceSummary {
    pub(crate) kind: &'static str,
    pub(crate) path: PathBuf,
}

fn kind_name(k: JarSourceKind) -> &'static str {
    match k {
        JarSourceKind::Explicit => "explicit",
        JarSourceKind::PrismSharedLibrary => "prism-library",
        JarSourceKind::PrismInstanceJarmod => "prism-instance-jarmod",
        JarSourceKind::MmcZip => "mmc-zip",
    }
}

/// Snapshot of the launcher screen.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct LauncherStatus {
    pub(crate) config_file: PathBuf,
    pub(crate) saves_root: PathBuf,
    /// Active prepared cache, if any.
    pub(crate) prepared_cache: Option<PathBuf>,
    pub(crate) renderer_available: bool,
    pub(crate) native_worlds: Vec<WorldSummary>,
    pub(crate) prism_worlds: Vec<PrismWorldSummary>,
    pub(crate) sources: Vec<SourceSummary>,
}

pub(crate) struct Launcher {
    pub(crate) paths: LauncherPaths,
    pub(crate) config: GameConfig,
    pub(crate) worlds: WorldManager,
}

impl Launcher {
    pub(crate) fn open(paths: LauncherPaths) -> Result<Self> {
        let config = GameConfig::load_from(&paths.config_file)?;
        let worlds = WorldManager::new(&paths.saves_root);
        Ok(Self {
            paths,
            config,
            worlds,
        })
    }

    pub(crate) fn open_default() -> Result<Self> {
        Self::open(LauncherPaths::default())
    }

    pub(crate) fn save_config(&self) -> Result<()> {
        self.config.save_to(&self.paths.config_file)
    }

    pub(crate) fn prepared_cache(&self) -> Option<PathBuf> {
        bta_assets::paths::current_cache_dir(&self.paths.cache_root)
    }

    pub(crate) fn prism_worlds(&self) -> Vec<PrismWorldSummary> {
        match &self.paths.prism_root {
            Some(root) => config::discover_prism_worlds(Some(root)),
            None => vec![],
        }
    }

    fn discovery_config(&self) -> DiscoveryConfig {
        DiscoveryConfig {
            explicit: self.config.selected_bta_source.clone(),
            prism_root: self.paths.prism_root.clone(),
            downloads_dir: self.paths.downloads_dir.clone(),
        }
    }

    /// BTA sources (shared Prism JAR, instance jarmods, `.mmc.zip` downloads, explicit).
    pub(crate) fn sources(&self) -> Result<Vec<SourceSummary>> {
        let found = bta_prepare::discover(&self.discovery_config())?;
        Ok(found
            .candidates
            .iter()
            .map(|c| SourceSummary {
                kind: kind_name(c.kind),
                path: c.path.clone(),
            })
            .collect())
    }

    pub(crate) fn status(&self) -> Result<LauncherStatus> {
        Ok(LauncherStatus {
            config_file: self.paths.config_file.clone(),
            saves_root: self.paths.saves_root.clone(),
            prepared_cache: self.prepared_cache(),
            renderer_available: true,
            native_worlds: self.worlds.list_native()?,
            prism_worlds: self.prism_worlds(),
            // Discovery failures (e.g. an explicit source that vanished) should not
            // hide the rest of the screen.
            sources: self.sources().unwrap_or_else(|e| {
                tracing::warn!("BTA source discovery failed: {e:#}");
                vec![]
            }),
        })
    }

    /// Run the asset preparer with the configured source.
    pub(crate) fn prepare(&self, force: bool) -> Result<PrepareOutcome> {
        bta_prepare::prepare(&PrepareOptions {
            source: self.config.selected_bta_source.clone(),
            cache_root: Some(self.paths.cache_root.clone()),
            force,
            prism_root: self.paths.prism_root.clone(),
            downloads_dir: self.paths.downloads_dir.clone(),
        })
    }

    /// Copy `instance/world` from Prism into native saves as `as_name`.
    pub(crate) fn import_prism(&self, reference: &str, as_name: &str) -> Result<WorldSummary> {
        let worlds = self.prism_worlds();
        let world = config::find_prism_world(&worlds, reference)?;
        self.worlds.import_prism(world, as_name)
    }

    pub(crate) fn create_world(
        &self,
        name: &str,
        seed: i64,
        kind: WorldType,
    ) -> Result<WorldSummary> {
        self.worlds.create_world(name, seed, kind)
    }

    pub(crate) fn create_debug_gallery(&self) -> Result<WorldSummary> {
        const BASE: &str = "BTA Debug Gallery";
        let mut name = BASE.to_owned();
        let mut number = 2;
        while self.worlds.world_path(&name)?.exists() {
            name = format!("{BASE} ({number})");
            number += 1;
        }
        self.generate_gallery(&name, &name, 801, true)
    }

    pub(crate) fn generate_gallery(
        &self,
        dir: &str,
        name: &str,
        seed: i64,
        cheats: bool,
    ) -> Result<WorldSummary> {
        let cache = self
            .prepared_cache()
            .context("prepare BTA 8.0.1 assets first")?;
        let manifest = std::fs::File::open(cache.join(bta_assets::paths::MANIFEST_FILE))?;
        let manifest =
            serde_json::from_reader(manifest).context("reading the prepared manifest")?;
        let scratch = crate::scenario::TempDir::new("debug-gallery")?;
        let save = bta_prepare::exporter::generate_debug_gallery(
            &manifest,
            &self.discovery_config(),
            scratch.path(),
            dir,
            seed,
        )?;
        if name != dir || !cheats {
            let mut storage = bta_world::WorldStorage::open(&save)?;
            storage.level.level_name = name.to_owned();
            storage.level.cheats_enabled = cheats;
            storage.save_metadata()?;
        }
        self.worlds.import_copy(&save, dir)
    }

    pub(crate) fn delete_world(&mut self, name: &str) -> Result<()> {
        self.worlds.delete_world(name)?;
        if self.config.last_world.as_deref() == Some(name) {
            self.config.last_world = None;
            self.save_config()?;
        }
        Ok(())
    }

    /// Build play options for a native world and remember it as the last one played.
    pub(crate) fn select_world(&mut self, name: &str) -> Result<PlayOptions> {
        let path = self.worlds.resolve(name)?;
        let summary = WorldSummary::read(&path)?;
        self.config.last_world = Some(summary.dir_name.clone());
        self.save_config()?;
        let kind = summary
            .world_type
            .parse()
            .unwrap_or(WorldType::OverworldDefault);
        Ok(play_options(&self.config, Some(path), (kind, summary.seed)))
    }
}

/// Merge config defaults into a [`PlayOptions`] (CLI flags override afterwards).
pub(crate) fn play_options(
    config: &GameConfig,
    world: Option<PathBuf>,
    generated: (WorldType, i64),
) -> PlayOptions {
    PlayOptions {
        world,
        generated,
        render_distance: config.render_distance,
        vsync: config.vsync,
        force_software: config.force_software_gpu,
        resolution: config.window_resolution(),
        headless: false,
        camera: None,
        time: None,
        screenshot: None,
        frames: None,
        fov: config.fov,
        smooth_lighting: config.smooth_lighting,
        greedy_meshing: config.greedy_meshing,
        gpu_culling: config.gpu_culling,
        colorized_lightmap: config.colorized_lightmap,
        hud: false,
        f3: false,
        screenshot_dir: None,
        dimension: None,
        weather: None,
        screen: None,
        brightness: config.brightness,
        gamma: config.gamma,
        gui_scale: config.gui_scale,
        colorblind: config.colorblind,
    }
}

fn format_millis(ms: i64) -> String {
    if ms <= 0 {
        return "never".into();
    }
    let secs = ms / 1000;
    let days = secs.div_euclid(86_400);
    // Civil-from-days (Howard Hinnant), UTC.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let rem = secs.rem_euclid(86_400);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02} UTC",
        rem / 3600,
        rem % 3600 / 60
    )
}

/// Text rendering of [`LauncherStatus`] for the terminal.
pub(crate) fn format_status(s: &LauncherStatus, worlds_only: bool) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    if !worlds_only {
        let _ = writeln!(out, "config        {}", s.config_file.display());
        let _ = writeln!(
            out,
            "assets        {}",
            s.prepared_cache.as_ref().map_or_else(
                || "not prepared (run `bta-rust launcher --prepare`)".into(),
                |p| p.display().to_string()
            )
        );
        let _ = writeln!(out, "renderer      available");
        for src in &s.sources {
            let _ = writeln!(out, "source        {:<22} {}", src.kind, src.path.display());
        }
    }
    let _ = writeln!(out, "native worlds ({})", s.saves_root.display());
    if s.native_worlds.is_empty() {
        let _ = writeln!(out, "  (none)");
    }
    for w in &s.native_worlds {
        let _ = writeln!(
            out,
            "  {:<24} name {:?}, seed {}, {}, last played {}",
            w.dir_name,
            w.name,
            w.seed,
            w.world_type.trim_start_matches("minecraft:"),
            format_millis(w.last_played)
        );
    }
    let _ = writeln!(
        out,
        "Prism/MultiMC worlds (read-only; import with --import-prism REF --as NAME)"
    );
    if s.prism_worlds.is_empty() {
        let _ = writeln!(out, "  (none)");
    }
    for w in &s.prism_worlds {
        match &w.summary {
            Some(m) => {
                let _ = writeln!(
                    out,
                    "  {:<40} seed {}, {}, last played {}",
                    w.reference(),
                    m.seed,
                    m.world_type.trim_start_matches("minecraft:"),
                    format_millis(m.last_played)
                );
            }
            None => {
                let _ = writeln!(out, "  {:<40} (unreadable level.dat)", w.reference());
            }
        }
    }
    out
}

/// Human-readable prepare summary shared by `prepare` and `launcher --prepare`.
pub(crate) fn format_prepare(outcome: &PrepareOutcome) -> String {
    use std::fmt::Write;
    let m = &outcome.manifest;
    let mut s = String::new();
    let _ = writeln!(
        s,
        "{} cache {} ({} source {})",
        if outcome.warm { "reused" } else { "built" },
        outcome.cache_dir.display(),
        kind_name(outcome.source.kind),
        outcome.source.path.display()
    );
    let _ = writeln!(
        s,
        "  blocks {}  items {}  biomes {}  recipes {}  textures {}  models {}  sounds linked {}",
        m.block_count,
        m.item_count,
        m.biome_count,
        m.recipe_count,
        m.texture_count,
        m.model_count,
        outcome.sounds_linked
    );
    for (phase, d) in &outcome.phases {
        let _ = writeln!(s, "  {phase:<18} {:>9.1} ms", d.as_secs_f64() * 1000.0);
    }
    let _ = write!(
        s,
        "  total              {:>9.1} ms",
        outcome.elapsed.as_secs_f64() * 1000.0
    );
    s
}

/// Load prepared assets if a cache exists (used by `play`/scenario for the real registry).
pub(crate) fn load_assets_if_prepared(
    cache_root: &Path,
) -> Result<Option<bta_assets::PreparedAssets>> {
    match bta_assets::paths::current_cache_dir(cache_root) {
        Some(dir) => Ok(Some(bta_assets::PreparedAssets::load(&dir).with_context(
            || format!("loading prepared assets from {}", dir.display()),
        )?)),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::TempDir;

    fn paths(dir: &Path) -> LauncherPaths {
        LauncherPaths {
            config_file: dir.join("config/config.json"),
            saves_root: dir.join("saves"),
            cache_root: dir.join("cache"),
            prism_root: Some(dir.join("prism")),
            downloads_dir: None,
        }
    }

    #[test]
    fn launcher_status_select_and_delete() {
        let dir = TempDir::new("launcher").unwrap();
        let mut launcher = Launcher::open(paths(dir.path())).unwrap();
        let status = launcher.status().unwrap();
        assert!(status.prepared_cache.is_none());
        assert!(status.native_worlds.is_empty() && status.prism_worlds.is_empty());

        launcher.create_world("Alpha", 5, WorldType::Flat).unwrap();
        let opts = launcher.select_world("Alpha").unwrap();
        assert_eq!(opts.generated, (WorldType::Flat, 5));
        assert_eq!(opts.render_distance, 12);
        // The selection persisted to the config file.
        let reloaded = GameConfig::load_from(&dir.path().join("config/config.json")).unwrap();
        assert_eq!(reloaded.last_world.as_deref(), Some("Alpha"));

        let text = format_status(&launcher.status().unwrap(), true);
        assert!(text.contains("Alpha") && text.contains("flat"));

        launcher.delete_world("Alpha").unwrap();
        assert!(launcher.config.last_world.is_none());
        assert!(launcher.worlds.list_native().unwrap().is_empty());
    }
}
