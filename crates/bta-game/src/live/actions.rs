//! Applying the [`Action`]s the GUI returns each frame: opening, creating, importing
//! and deleting worlds, preparing assets, options, container gestures and chat.

use super::{LiveApp, session::OpenRequest};
use crate::{
    app,
    gui::{
        Action, Screen,
        menu::{self, MenuKind},
        recipes::RecipeBook,
    },
    launcher::{self, Launcher},
};
use anyhow::Result;
use bta_world::InputCommand;
use winit::event_loop::ActiveEventLoop;

impl LiveApp {
    pub(super) fn apply(&mut self, actions: Vec<Action>, el: &ActiveEventLoop) -> Result<()> {
        for a in actions {
            match a {
                Action::OpenWorld(p) => {
                    self.gui.stack = vec![Screen::Loading("Loading world...".into())];
                    self.pending_open = Some((OpenRequest::Path(p, None), false));
                }
                Action::CreateWorld {
                    name,
                    seed,
                    world_type,
                    gamemode,
                    settings,
                } => match self.launcher.worlds.create_from_menu(
                    &name,
                    self.assets
                        .lang
                        .translate("gui.create_world.label.new_world"),
                    seed,
                    world_type,
                    settings,
                ) {
                    Ok(w) => {
                        tracing::info!(?world_type, ?gamemode, "world created");
                        self.gui.stack = vec![Screen::Loading(format!("Creating {}...", w.name))];
                        self.pending_open =
                            Some((OpenRequest::Path(w.path, Some(gamemode)), false));
                    }
                    Err(e) => {
                        tracing::warn!("world creation failed");
                        self.gui.set_status(format!("{e:#}"));
                    }
                },
                Action::CreateDebugGallery {
                    name,
                    seed,
                    gamemode,
                    cheats,
                } => {
                    if self.creating_gallery.is_none() {
                        tracing::info!("creating debug gallery");
                        let paths = self.launcher.paths.clone();
                        self.gui
                            .push(Screen::Loading("Creating BTA Debug Gallery...".into()));
                        self.creating_gallery = Some(std::thread::spawn(move || {
                            let launcher = Launcher::open(paths)?;
                            let (dir, display) = launcher
                                .worlds
                                .menu_world_names(&name, "BTA Debug Gallery")?;
                            let world = launcher.generate_gallery(&dir, display, seed, cheats)?;
                            Ok(OpenRequest::Path(world.path, Some(gamemode)))
                        }));
                    }
                }
                Action::ImportPrism(i) => {
                    if let Some(p) = self.gui.worlds.prism.get(i).cloned() {
                        let base: String = p
                            .dir_name
                            .chars()
                            .filter(|c| !matches!(c, '/' | '\\') && !c.is_control())
                            .collect::<String>()
                            .trim_start_matches('.')
                            .to_string();
                        let base = if base.trim().is_empty() {
                            "Imported".to_string()
                        } else {
                            base
                        };
                        let mut name = base.clone();
                        let mut n = 2;
                        while self
                            .launcher
                            .worlds
                            .world_path(&name)
                            .is_ok_and(|p| p.exists())
                        {
                            name = format!("{base} ({n})");
                            n += 1;
                        }
                        match self.launcher.import_prism(&p.reference(), &name) {
                            Ok(w) => {
                                tracing::info!("world imported");
                                self.gui.set_status(format!(
                                    "Imported {} as {}",
                                    p.reference(),
                                    w.dir_name
                                ));
                                self.refresh_worlds();
                            }
                            Err(e) => {
                                tracing::warn!("world import failed: {e:#}");
                                self.gui.set_status(format!("import failed: {e:#}"));
                            }
                        }
                    }
                }
                Action::Prepare => {
                    if self.preparing.is_none() {
                        let force = self.info.cache.is_some();
                        tracing::info!(force, "preparing assets");
                        self.gui.set_status("Preparing BTA 8.0.1 assets...");
                        self.preparing = Some(std::thread::spawn(move || {
                            let l = Launcher::open_default()?;
                            let outcome = l.prepare(force)?;
                            Ok(format!(
                                "{} (restart to use a rebuilt cache)",
                                launcher::format_prepare(&outcome)
                                    .lines()
                                    .next()
                                    .unwrap_or("prepared")
                            ))
                        }));
                    }
                }
                Action::Resume => {
                    if self.gui.top() == Some(&Screen::Pause)
                        && let Some(session) = &mut self.session
                    {
                        session.cancel_attack_until_release = true;
                    }
                    self.restore_photo_clock();
                    self.gui.stack.clear();
                }
                Action::Respawn => self.queue(InputCommand::Respawn),
                Action::RenameWorld(dir, name) => {
                    if let Ok(path) = self.launcher.worlds.world_path(&dir) {
                        self.wait_for_closing_path(&path);
                    }
                    if let Err(e) = self.launcher.worlds.rename_world(&dir, &name) {
                        self.gui.set_status(format!("rename failed: {e:#}"));
                    }
                    self.refresh_worlds();
                    self.gui.worlds.selected = self
                        .gui
                        .worlds
                        .native
                        .iter()
                        .position(|world| world.dir_name == dir);
                }
                Action::DeleteWorld(dir) => {
                    if let Ok(path) = self.launcher.worlds.world_path(&dir) {
                        self.wait_for_closing_path(&path);
                    }
                    match self.launcher.worlds.delete_world(&dir) {
                        Ok(()) => self.gui.set_status(format!("Deleted {dir}")),
                        Err(e) => self.gui.set_status(format!("delete failed: {e:#}")),
                    }
                    self.refresh_worlds();
                }
                Action::SaveQuit => self.quit_to_title(),
                Action::Quit => self.exit_app(el),
                Action::ConfigChanged { rebuild: _ } => {
                    if let Err(e) = self.launcher.save_config() {
                        tracing::warn!("saving options failed: {e:#}");
                        self.gui.set_status(format!("saving options failed: {e:#}"));
                    }
                    self.apply_master_volume();
                    let c = &self.launcher.config;
                    app::apply_sound_volumes(&self.audio, c);
                    self.render_distance = self.launcher.config.render_distance;
                    // Applied live: no renderer or surface rebuild.
                    self.apply_renderer_config();
                    self.apply_fullscreen();
                }
                Action::Menu(op) => {
                    if let Some(s) = &mut self.session {
                        let book = RecipeBook::shared(&s.sim.registry);
                        for event in menu::apply(&mut self.gui.menu, op, &mut s.sim, &book) {
                            if let menu::MenuEvent::Nbt(slot, stack) = event {
                                self.gui.open_item_nbt(slot, stack);
                            }
                        }
                        self.gui.achievements.collect_sim_progress(&mut s.sim);
                        self.gui.achievements.stats.clone_from(s.sim.stats());
                    }
                }
                Action::Chat(line) => self.chat(&line)?,
                Action::ApplyNbt => {
                    if let Some(s) = &mut self.session {
                        self.gui.apply_nbt(&mut s.sim);
                    }
                }
                Action::SignDone(pos, lines, picture) => {
                    if let Some(s) = &mut self.session {
                        s.sim.finish_sign_edit(pos, lines, picture);
                    }
                }
                Action::CloseScreen => {
                    if self.gui.top() == Some(&Screen::Inventory) {
                        self.gui.pop();
                        self.close_inventory();
                    }
                }
                Action::OpenFolder(dir) => {
                    let _ = std::fs::create_dir_all(&dir);
                    open_external(dir.as_os_str());
                }
                Action::OpenUrl(url) => open_external(std::ffi::OsStr::new(&url)),
                Action::ApplyAssetPacks => self.apply_asset_packs(true),
                Action::ApplyPendingAssetPacks => self.apply_pending_asset_packs(),
                Action::RefreshPackTextures => self.apply_asset_packs(false),
                Action::ReloadLanguage => self.reload_language(),
                Action::ReloadSound => {
                    tracing::info!("reloading audio");
                    // `SoundEngine.destroy()` then `init()`, which also resets the
                    // music countdown (`resetMusicTicks`).
                    self.audio.stop_music();
                    let c = &self.launcher.config;
                    self.audio = app::audio_engine(&self.assets, false, c.master_volume);
                    app::apply_sound_volumes(&self.audio, c);
                    self.apply_master_volume();
                    let frequency = crate::gui::music_settings(c).frequency;
                    self.music.sync_sounds(&self.assets.sounds);
                    self.music.restart(frequency);
                }
                Action::PreviewSound(event) => self.audio.preview(event),
                Action::OpenSeedViewer => {
                    if let Err(error) = bta_prepare::exporter::launch_seed_viewer(
                        &self.assets.manifest,
                        &crate::config::data_dir(),
                    ) {
                        self.gui.set_status(format!("Seed Viewer: {error:#}"));
                    }
                }
                Action::ForceAmbientMusic => self.force_ambient_music(),
                Action::WipeStats => {
                    self.gui.achievements.wipe();
                    if let Some(s) = &mut self.session {
                        s.sim.clear_stats();
                    }
                }
                Action::UnlockStats => {
                    if let Some(s) = &mut self.session {
                        s.sim.unlock_all_stats();
                        self.gui.achievements.collect_sim_progress(&mut s.sim);
                        self.gui.achievements.stats.clone_from(s.sim.stats());
                    }
                }
                Action::EnableCheats => {
                    if let Some(s) = &mut self.session {
                        s.cheats = true;
                        if let Some(storage) = &mut s.sim.world.storage {
                            storage.level.cheats_enabled = true;
                            if let Err(error) = storage.save_metadata() {
                                tracing::warn!("saving world metadata failed: {error:#}");
                                self.gui.set_status(format!("save failed: {error:#}"));
                            }
                        }
                    }
                }
                Action::WakeUp => {
                    self.queue(InputCommand::WakeUp);
                    if self.gui.top() == Some(&Screen::Sleep) {
                        self.gui.pop();
                    }
                }
                Action::PhotoScreenshot => self.gui.photo.screenshot_pending = true,
                Action::FinishLabel(name) => {
                    if let Some(s) = &mut self.session {
                        s.sim.finish_label(self.gui.item_slot, &name);
                    }
                }
                Action::SetSpawnerMob(pos, key) => {
                    if let Some(s) = &mut self.session {
                        s.sim.set_spawner_mob(pos, key);
                    }
                }
                Action::SetWandMob(key) => {
                    if let Some(s) = &mut self.session {
                        s.sim.set_wand_mob(self.gui.item_slot, key);
                    }
                }
                Action::GuideSound(key) => {
                    use bta_audio::SoundCategory;
                    let mut rng = bta_core::rng::JavaRandom::new(
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_nanos() as i64,
                    );
                    let variation = rng.next_float() - rng.next_float();
                    if key == "random.page" {
                        self.audio
                            .play_sound(key, SoundCategory::Gui, 0.8, 0.9 + variation * 0.1);
                    } else {
                        self.audio.play_sound(
                            key,
                            SoundCategory::Entity,
                            0.25,
                            1. + variation * 0.2,
                        );
                    }
                }
                Action::SaveCreativePage(page) => {
                    self.launcher.config.last_creative_inventory_page = page;
                    if let Err(e) = self.launcher.save_config() {
                        tracing::warn!("saving options failed: {e:#}");
                        self.gui.set_status(format!("saving options failed: {e:#}"));
                    }
                }
                Action::SetPaintingArt(i) => {
                    if let Some(s) = &mut self.session {
                        s.sim.set_painting_art(i);
                    }
                }
            }
        }
        Ok(())
    }

    /// Run a chat line: plain text is echoed, `/` commands go through [`crate::chat`].
    fn chat(&mut self, line: &str) -> Result<()> {
        let Some(s) = &mut self.session else {
            return Ok(());
        };
        let name = self.launcher.config.profile_name.clone();
        let mut out =
            crate::chat::execute_in_world(line, &name, &mut s.sim, s.cheats, &self.assets);
        self.gui.achievements.collect_sim_progress(&mut s.sim);
        use crate::chat::CommandEffect;
        match out.effect {
            Some(CommandEffect::DimensionChanged) => {
                super::session::enter_dimension(s)?;
                if let Some(r) = &mut self.renderer {
                    r.clear_world()?;
                }
                self.audio.stop_music();
            }
            Some(CommandEffect::KeepChatOpen) => {
                self.gui.chat.input = line.to_owned();
                self.gui.push(Screen::Chat);
                return Ok(());
            }
            Some(CommandEffect::Particle {
                name,
                position,
                motion,
                data,
                distance,
                all_entities,
            }) => {
                let mut spawn = |p: glam::DVec3| {
                    if p.distance_squared(s.sim.player.eye())
                        <= (distance * s.fx.particle_distance / 16.).powi(2)
                    {
                        s.fx.named_particle(&s.sim, name, p, motion, data);
                    }
                };
                spawn(position);
                if all_entities {
                    s.sim.entities.positions().for_each(spawn);
                }
            }
            Some(CommandEffect::PlaySound {
                event,
                category,
                position,
                volume,
                pitch,
            }) => {
                self.audio.play_sound_at(
                    &event,
                    category,
                    position,
                    s.sim.player.eye().as_vec3().to_array(),
                    volume,
                    pitch,
                );
            }
            None => {}
            Some(CommandEffect::CopySeed(seed)) => {
                match self
                    .gui
                    .chat
                    .clipboard()
                    .and_then(|clipboard| clipboard.set_text(seed.to_string()))
                {
                    Ok(()) => out.lines.push(
                        self.assets
                            .lang
                            .translate("command.commands.seed.copied_to_clipboard")
                            .to_owned(),
                    ),
                    Err(error) => tracing::warn!("copying world seed: {error}"),
                }
            }
        }
        s.commands.extend(out.commands);
        for l in out.lines {
            self.gui.chat_line(l);
        }
        Ok(())
    }

    pub(super) fn poll_prepare(&mut self) {
        if self.preparing.as_ref().is_some_and(|h| h.is_finished()) {
            let h = self.preparing.take().unwrap();
            let msg = match h.join() {
                Ok(Ok(m)) => m,
                Ok(Err(e)) => format!("prepare failed: {e:#}"),
                Err(_) => "prepare panicked".into(),
            };
            tracing::info!("asset preparation result: {msg}");
            self.info.cache =
                bta_assets::paths::current_cache_dir(&bta_assets::paths::version_root());
            self.gui.set_status(msg);
        }
    }

    pub(super) fn poll_debug_gallery(&mut self) {
        let Some(worker) = self.creating_gallery.take_if(|worker| worker.is_finished()) else {
            return;
        };
        let result = worker.join().unwrap_or_else(|_| {
            Err(anyhow::anyhow!(
                "Debug Gallery generator stopped unexpectedly"
            ))
        });
        match result {
            Ok(request) => self.pending_open = Some((request, false)),
            Err(error) => {
                self.gui.pop();
                tracing::warn!("Debug Gallery creation failed: {error:#}");
                self.gui.set_status(format!("Debug Gallery: {error}"));
            }
        }
    }

    /// Close the container screen: crafting grid and cursor go back to the inventory.
    pub(super) fn close_inventory(&mut self) {
        if let Some(s) = &mut self.session {
            s.sim.screen = None;
            menu::close(&mut self.gui.menu, &mut s.sim);
        }
        self.gui.menu.kind = MenuKind::Player;
    }

    /// Open a container screen of `kind`.
    pub(super) fn open_menu(&mut self, kind: MenuKind) {
        if self.gui.top() == Some(&Screen::Inventory) {
            return;
        }
        if kind == MenuKind::Creative {
            self.gui.creative.focus = false;
            self.gui.creative.page = self
                .launcher
                .config
                .last_creative_inventory_page
                .min(self.gui.creative.pages().max(1) - 1);
            if self.gui.creative.items.is_empty() {
                self.gui.creative.page = self.launcher.config.last_creative_inventory_page;
            }
        }
        self.gui.menu.kind = kind;
        self.gui.push(Screen::Inventory);
        if matches!(kind, MenuKind::Player | MenuKind::Creative)
            && let Some(s) = &mut self.session
        {
            if s.sim.screen != Some(bta_world::sim::Screen::Inventory) {
                s.sim.award("open_inventory");
            }
            self.gui.achievements.collect_sim_progress(&mut s.sim);
        }
    }

    pub(super) fn sign_done(&mut self) {
        if let (Some(edit), Some(s)) = (self.gui.sign.take(), &mut self.session) {
            s.sim.finish_sign_edit(edit.pos, edit.lines, edit.picture);
        }
    }
}

/// Pass the URL or folder as one literal argument, without a command shell.
pub(super) fn external_command(target: &std::ffi::OsStr) -> std::process::Command {
    let opener = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut command = std::process::Command::new(opener);
    // An isolated game config can hide the user's browser association. Keep
    // explicit overrides first, then check the desktop before system defaults.
    #[cfg(target_os = "linux")]
    if target.as_encoded_bytes().starts_with(b"https://")
        && let Some(config) = std::env::var_os("XDG_CONFIG_HOME")
        && let Some(home) = dirs::home_dir()
    {
        let desktop = home.join(".config");
        if desktop != std::path::Path::new(&config) && desktop.join("mimeapps.list").is_file() {
            let dirs = std::env::var_os("XDG_CONFIG_DIRS")
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "/etc/xdg".into());
            let paths = std::iter::once(desktop).chain(std::env::split_paths(&dirs));
            if let Ok(paths) = std::env::join_paths(paths) {
                command.env("XDG_CONFIG_DIRS", paths);
            }
        }
    }
    command.arg(target);
    command
}

fn open_external(target: &std::ffi::OsStr) {
    if let Err(e) = external_command(target)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        tracing::warn!("opening {}: {e}", target.to_string_lossy());
    }
}
