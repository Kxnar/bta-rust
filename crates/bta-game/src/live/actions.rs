//! Applying the [`Action`]s the GUI returns each frame: opening, creating, importing
//! and deleting worlds, preparing assets, options, container gestures and chat.

use super::{LiveApp, session::OpenRequest};
use crate::{
    app,
    gui::{
        Action, Screen,
        achievements::Trigger,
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
                    creative,
                    cheats,
                } => match self.launcher.create_world(&name, seed, world_type) {
                    Ok(w) => {
                        self.pending_cheats = Some(cheats);
                        self.gui.stack = vec![Screen::Loading(format!("Creating {}...", w.name))];
                        self.pending_open =
                            Some((OpenRequest::Path(w.path, Some(creative)), false));
                    }
                    Err(e) => self.gui.set_status(format!("{e:#}")),
                },
                Action::CreateDebugGallery => {
                    if self.creating_gallery.is_none() {
                        let paths = self.launcher.paths.clone();
                        self.gui
                            .push(Screen::Loading("Creating BTA Debug Gallery...".into()));
                        self.creating_gallery = Some(std::thread::spawn(move || {
                            Ok(Launcher::open(paths)?.create_debug_gallery()?.path)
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
                                self.gui.set_status(format!(
                                    "Imported {} as {}",
                                    p.reference(),
                                    w.dir_name
                                ));
                                self.refresh_worlds();
                            }
                            Err(e) => self.gui.set_status(format!("import failed: {e:#}")),
                        }
                    }
                }
                Action::Prepare => {
                    if self.preparing.is_none() {
                        let force = self.info.cache.is_some();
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
                Action::Resume => self.gui.stack.clear(),
                Action::Respawn => self.queue(InputCommand::Respawn),
                Action::DeleteWorld(dir) => {
                    match self.launcher.worlds.delete_world(&dir) {
                        Ok(()) => self.gui.set_status(format!("Deleted {dir}")),
                        Err(e) => self.gui.set_status(format!("delete failed: {e:#}")),
                    }
                    self.refresh_worlds();
                }
                Action::SaveQuit => self.quit_to_title(),
                Action::Quit => {
                    let _ = self.save_session();
                    el.exit();
                }
                Action::ConfigChanged { rebuild: _ } => {
                    if let Err(e) = self.launcher.save_config() {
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
                        let events = menu::apply(&mut self.gui.menu, op, &mut s.sim, &book);
                        let reg = s.sim.registry.clone();
                        for e in events {
                            let t = match e {
                                menu::MenuEvent::Crafted(st) => Trigger::Crafted(st),
                                menu::MenuEvent::Smelted(st) => Trigger::Smelted(st),
                            };
                            self.gui.achievements.trigger(&reg, t);
                        }
                    }
                }
                Action::Chat(line) => self.chat(&line),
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
                Action::RefreshPackTextures => self.apply_asset_packs(false),
                Action::ReloadLanguage => self.reload_language(),
                Action::ReloadSound => {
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
                        self.gui.achievements.sync_from_sim(
                            &s.sim.registry,
                            s.sim.unlocked_achievements().iter().map(String::as_str),
                            false,
                        );
                        self.gui.achievements.stats.clone_from(s.sim.stats());
                    }
                }
                Action::EnableCheats => {
                    if let Some(s) = &mut self.session {
                        s.cheats = true;
                        if let Some(storage) = &mut s.sim.world.storage {
                            storage.level.cheats_enabled = true;
                            if let Err(error) = storage.save_metadata() {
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
                Action::PhotoScreenshot => self.screenshot = true,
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
    fn chat(&mut self, line: &str) {
        let Some(s) = &mut self.session else { return };
        let name = self.launcher.config.profile_name.clone();
        let cmd = line
            .strip_prefix('/')
            .and_then(|c| c.split_whitespace().next())
            .map(str::to_ascii_lowercase);
        if let Some(c) = &cmd
            && !s.cheats
            && !matches!(c.as_str(), "help" | "?" | "seed")
        {
            self.gui.chat_line("§cCheats are not enabled in this world");
            return;
        }
        let out = crate::chat::execute(line, &name, &mut s.sim);
        s.commands.extend(out.commands);
        for l in out.lines {
            self.gui.chat_line(l);
        }
    }

    pub(super) fn poll_prepare(&mut self) {
        if self.preparing.as_ref().is_some_and(|h| h.is_finished()) {
            let h = self.preparing.take().unwrap();
            let msg = match h.join() {
                Ok(Ok(m)) => m,
                Ok(Err(e)) => format!("prepare failed: {e:#}"),
                Err(_) => "prepare panicked".into(),
            };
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
            Ok(path) => self.pending_open = Some((OpenRequest::Path(path, None), false)),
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
        self.gui.menu.kind = kind;
        self.gui.push(Screen::Inventory);
        if matches!(kind, MenuKind::Player | MenuKind::Creative)
            && let Some(s) = &self.session
        {
            self.gui
                .achievements
                .trigger(&s.sim.registry, Trigger::OpenInventory);
        }
    }

    pub(super) fn sign_done(&mut self) {
        if let (Some(edit), Some(s)) = (self.gui.sign.take(), &mut self.session) {
            s.sim.finish_sign_edit(edit.pos, edit.lines, edit.picture);
        }
    }
}

/// Hand a folder or URL to the desktop (`xdg-open`), detached.
fn open_external(target: &std::ffi::OsStr) {
    if let Err(e) = std::process::Command::new("xdg-open")
        .arg(target)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        tracing::warn!("xdg-open {}: {e}", target.to_string_lossy());
    }
}
