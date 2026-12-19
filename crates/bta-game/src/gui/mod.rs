//! Native Vulkan 2D GUI built on [`bta_render::UiDrawList`], laid out like Better than
//! Adventure! 8.0.1.
//!
//! Everything here is immediate mode: each frame [`GuiState::draw`] draws the HUD and
//! the top [`Screen`] from read-only game state and returns [`Action`]s that the app
//! applies afterwards. Widgets use the real BTA sprites (9-slice stone buttons, hotbar,
//! hearts, container backgrounds, tooltips) and the proportional BTA font through a
//! measuring callback (`BtaRenderer::measure_text`).

pub(crate) mod achievements;
mod chat;
mod console;
mod controller;
mod debug_viewers;
mod sound_test;
pub(crate) use console::ConsoleWriter;
pub(crate) use controller::PadSnapshot;
pub(crate) mod containers;
mod credits;
mod doom;
pub(crate) mod flag;
mod guidebook;
pub(crate) mod hud;
mod hud_layout;
mod ingame;
mod keyboard;
mod label;
pub(crate) mod machines;
pub(crate) mod menu;
mod mob_settings;
mod nbt_editor;
pub(crate) mod options;
pub(crate) mod overlays;
pub(crate) mod painting;
pub(crate) mod photo;
mod port_logo;
pub(crate) mod recipes;
pub(crate) mod sheets;
mod sign_edit;
mod sign_preview;
mod title;
mod title_holidays;
mod wand;
mod widgets;
mod world_names;
mod world_settings;
mod world_text;

pub(crate) use options::{
    autosave_seconds, music_settings, music_toasts_enabled, mute_on_lost_focus, player_hurt_sounds,
    player_skin,
};
pub(crate) use sign_edit::SignEdit;
pub(crate) use title::short_world_type;
pub(crate) use widgets::*;

use crate::config::GameConfig;
use bta_assets::PreparedAssets;
use bta_render::UiDrawList;
use bta_world::{BlockPos, Sim, WorldType};
use std::path::PathBuf;
use std::time::Instant;

/// Information shown on the title screen and the F3 overlay.
#[derive(Clone, Debug, Default)]
pub(crate) struct SystemInfo {
    pub(crate) gpu_name: String,
    pub(crate) backend: String,
    pub(crate) driver: String,
    pub(crate) driver_info: String,
    pub(crate) gpu_pci_path: Option<PathBuf>,
    pub(crate) mdi: bool,
    pub(crate) mdi_count: bool,
    pub(crate) gpu_culling: bool,
    pub(crate) cache: Option<PathBuf>,
}

/// Live performance numbers for the F3 overlay.
#[derive(Clone, Debug, Default)]
pub(crate) struct DebugInfo {
    pub(crate) fps: f64,
    pub(crate) rss_mib: f64,
    pub(crate) peak_rss_mib: f64,
    pub(crate) particles: usize,
    pub(crate) resident_sections: usize,
    pub(crate) drawn_sections: usize,
    pub(crate) drawn_quads: u32,
    pub(crate) mesh_jobs: usize,
    pub(crate) chunks_loaded: usize,
    pub(crate) chunks_in_flight: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Screen {
    Title,
    Credits,
    Worlds,
    Create,
    AssetPacks,
    Options,
    HudEditor,
    SoundTest,
    TextureViewer,
    FontViewer,
    ModelViewer,
    ControllerSetup,
    Console,
    Pause,
    Inventory,
    Death,
    /// Confirm deleting the native world with this directory name.
    ConfirmDelete(String),
    RenameWorld(String),
    Loading(String),
    Chat,
    Guidebook,
    Achievements,
    SignEdit,
    /// Opens the Options screen on its Controls page.
    Controls,
    /// `ScreenStats` (General / Blocks / Items).
    Stats,
    /// `ScreenPhotoMode` (isometric orthographic camera).
    PhotoMode,
    /// `ScreenWorldSettings` opened from Create World.
    WorldSettings,
    /// `ScreenSleepSP`: in bed until the night skips.
    Sleep,
    /// `ScreenPaintingPicker` (using a painting in the air).
    PaintingPicker,
    LabelEditor,
    WandMobPicker,
    NbtEditor,
}

/// Things the GUI asks the app to do.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Action {
    OpenWorld(PathBuf),
    Prepare,
    ImportPrism(usize),
    CreateDebugGallery {
        name: String,
        seed: i64,
        gamemode: bta_world::Gamemode,
        cheats: bool,
    },
    DeleteWorld(String),
    RenameWorld(String, String),
    CreateWorld {
        name: String,
        seed: i64,
        world_type: WorldType,
        gamemode: bta_world::Gamemode,
        settings: bta_world::CreationSettings,
    },
    Resume,
    SaveQuit,
    Respawn,
    Quit,
    /// Options changed; `rebuild` means meshes/renderer state must be refreshed.
    ConfigChanged {
        rebuild: bool,
    },
    /// A container gesture (applied with [`menu::apply`]).
    Menu(menu::MenuOp),
    /// A chat line or `/command`.
    Chat(String),
    ApplyNbt,
    /// Sign text confirmed in the editor.
    SignDone(BlockPos, [String; 4], u8),
    CloseScreen,
    /// Open a directory in the desktop file manager.
    OpenFolder(PathBuf),
    /// `InputCommand::WakeUp` from the sleep screen.
    WakeUp,
    /// Photo Mode "Take Screenshot".
    PhotoScreenshot,
    /// Open a web page in the desktop browser.
    OpenUrl(String),
    /// Options > Audio "Reload Sound Engine" (`sndManager.destroy(); init()`).
    ReloadSound,
    OpenSeedViewer,
    PreviewSound(Option<String>),
    ForceAmbientMusic,
    EnableCheats,
    WipeStats,
    UnlockStats,
    /// `ScreenPaintingPicker` choice: index into `bta_world::art::ART`.
    SetPaintingArt(usize),
    SaveCreativePage(usize),
    GuideSound(&'static str),
    FinishLabel(String),
    SetWandMob(String),
    SetSpawnerMob(BlockPos, String),
    /// "Apply Asset Packs": reload when `config.asset_packs` changed.
    ApplyAssetPacks,
    ApplyPendingAssetPacks,
    RefreshPackTextures,
    /// A language pack was picked (`config.language` is already updated).
    ReloadLanguage,
}

pub(crate) struct GuiState {
    pub(crate) stack: Vec<Screen>,
    /// Positional id of the slider or canvas being dragged.
    pub(crate) drag: Option<u32>,
    status: Option<(String, Instant)>,
    /// Title backdrop the screen wants displayed (`BtaRenderer::set_title_backdrop`).
    pub(crate) backdrop: Option<usize>,
    title: title::TitleState,
    credits: credits::CreditsState,
    pub(crate) worlds: title::WorldListState,
    pub(crate) form: title::CreateForm,
    pub(crate) hud: hud::HudState,
    pub(crate) doom: doom::Doom,
    hud_editor: options::HudEditor,
    console: console::ConsoleState,
    sound_test: sound_test::SoundTest,
    pub(crate) debug_viewers: debug_viewers::DebugViewers,
    keyboard_shift: bool,
    pub(crate) selected_controller_instance: Option<i32>,
    /// Open container: cursor stack, crafting grid, kind.
    pub(crate) menu: menu::MenuState,
    pub(crate) slots: containers::SlotInput,
    pub(crate) creative: containers::CreativeState,
    pub(crate) chat: chat::ChatState,
    pub(crate) guide: guidebook::GuideState,
    pub(crate) options: options::OptionsState,
    pub(crate) stats: overlays::StatsState,
    pub(crate) photo: photo::PhotoState,
    pub(crate) painting: painting::PaintingPicker,
    pub(crate) item_slot: usize,
    label: label::LabelEditor,
    pub(crate) wand: wand::WandPicker,
    nbt: Option<nbt_editor::Editor>,
    pub(crate) flag: flag::FlagEditor,
    pub(crate) ach_view: achievements::AchievementView,
    pub(crate) achievements: achievements::Achievements,
    pub(crate) sign: Option<SignEdit>,
    /// Player score shown on the pause and game-over screens (`PlayerLocal.getScore`).
    pub(crate) score: i32,
    /// `ScreenGameOver.init`: a Hardcore or Spectator player's respawn button
    /// reads "Spectate".
    pub(crate) respawn_spectate: bool,
    pub(crate) pause_saving_since: Option<Instant>,
    /// Wall-clock origin for GUI animations (caret blink, splash pulse).
    epoch: Instant,
    button_clicked: bool,
    pub(crate) cursor_icon: winit::window::CursorIcon,
}

impl Default for GuiState {
    fn default() -> Self {
        Self {
            stack: vec![],
            drag: None,
            status: None,
            backdrop: None,
            title: title::TitleState::default(),
            credits: Default::default(),
            worlds: title::WorldListState::default(),
            form: title::CreateForm::default(),
            hud: hud::HudState::default(),
            doom: Default::default(),
            hud_editor: options::HudEditor::default(),
            console: console::ConsoleState::default(),
            sound_test: sound_test::SoundTest::default(),
            debug_viewers: debug_viewers::DebugViewers::default(),
            keyboard_shift: false,
            selected_controller_instance: None,
            menu: menu::MenuState::default(),
            slots: containers::SlotInput::default(),
            creative: containers::CreativeState::default(),
            chat: chat::ChatState::default(),
            guide: guidebook::GuideState::default(),
            options: options::OptionsState::default(),
            stats: overlays::StatsState::default(),
            photo: photo::PhotoState::default(),
            painting: painting::PaintingPicker::default(),
            item_slot: 0,
            label: Default::default(),
            wand: Default::default(),
            nbt: None,
            flag: flag::FlagEditor::default(),
            ach_view: achievements::AchievementView::default(),
            achievements: achievements::Achievements::default(),
            sign: None,
            score: 0,
            respawn_spectate: false,
            pause_saving_since: None,
            epoch: Instant::now(),
            button_clicked: false,
            cursor_icon: Default::default(),
        }
    }
}

/// Read-only context screens draw from.
pub(crate) struct GuiContext<'a> {
    pub(crate) config: &'a mut GameConfig,
    pub(crate) sim: Option<&'a Sim>,
    pub(crate) third_person: bool,
    pub(crate) assets: &'a PreparedAssets,
    pub(crate) subtitles: &'a [bta_audio::Subtitle],
    pub(crate) controllers: &'a [PadSnapshot],
    /// Atlas layer of a stack's 2D icon (`BtaRenderer::item_stack_icon_layer`).
    pub(crate) icon: &'a dyn Fn(u16, i16) -> u16,
    /// Logical width of a string at scale 1 (`BtaRenderer::measure_text(t, 1.0)`).
    pub(crate) measure: &'a dyn Fn(&str) -> f32,
    pub(crate) info: &'a SystemInfo,
    pub(crate) debug: Option<&'a DebugInfo>,
    pub(crate) preparing: bool,
}

/// Screen that opens for a key action while playing.
pub(crate) fn screen_for_action(action: &str) -> Option<Screen> {
    Some(match action {
        "chat" | "command" => Screen::Chat,
        "guidebook" => Screen::Guidebook,
        "achievements" => Screen::Achievements,
        _ => return None,
    })
}

impl GuiState {
    pub(crate) fn top(&self) -> Option<&Screen> {
        self.stack.last()
    }

    /// True when the game view is visible without any menu (cursor should be grabbed).
    pub(crate) fn in_game(&self) -> bool {
        self.stack.is_empty()
    }

    /// `ScreenSleepSP`: open while the player is in bed (from the game view only)
    /// and close again once they wake up.
    pub(crate) fn sync_sleep(&mut self, sleeping: bool) {
        if sleeping && self.in_game() {
            self.push(Screen::Sleep);
        } else if !sleeping && self.top() == Some(&Screen::Sleep) {
            self.pop();
        }
    }

    /// Screens that pause the local simulation while they are open.
    pub(crate) fn sim_paused(&self) -> bool {
        self.stack.iter().any(|s| {
            !matches!(
                s,
                Screen::Inventory | Screen::Death | Screen::Guidebook | Screen::Sleep
            )
        })
    }

    /// Whether the first-person hand should be drawn under the current screens.
    pub(crate) fn shows_hand(&self) -> bool {
        !self
            .stack
            .iter()
            .any(|s| matches!(s, Screen::Death | Screen::Loading(_) | Screen::Title))
    }

    /// A new `PlayerLocal` starts with an empty chat log and send history.
    pub(crate) fn reset_chat_for_session(&mut self) {
        self.chat.clear_for_session();
    }

    /// `Minecraft.displayScreen(ScreenMainMenu)` after leaving a world.
    pub(crate) fn return_to_title(&mut self) {
        self.reset_chat_for_session();
        self.stack.clear();
        self.push(Screen::Title);
    }

    pub(crate) fn push(&mut self, s: Screen) {
        if s == Screen::SoundTest {
            self.sound_test = sound_test::SoundTest::default();
        }
        if s == Screen::HudEditor {
            self.hud_editor = options::HudEditor::default();
        }
        if s == Screen::Controls {
            self.options.page = options::Page::Controls;
            self.options.scroll = 0.0;
            return self.push(Screen::Options);
        }
        self.worlds.scroll = 0.0;
        self.slots.cancel_drag();
        if s == Screen::Achievements {
            self.ach_view = Default::default();
        }
        if s == Screen::WorldSettings {
            self.form.settings.open();
        }
        if s == Screen::Credits {
            self.credits = Default::default();
        }
        if s == Screen::Title {
            self.title.reopen();
            self.doom.reset_sequence();
        }
        if s == Screen::Chat {
            self.chat.reset_navigation();
            self.chat.reset_scroll();
        }
        self.stack.push(s);
    }

    pub(crate) fn world_type_search(&self) -> bool {
        self.top() == Some(&Screen::WorldSettings) && self.form.settings.typing()
    }
    pub(crate) fn close_world_type_picker(&mut self) -> bool {
        self.form.settings.close_popup()
    }

    pub(crate) fn pop(&mut self) {
        if self.top() == Some(&Screen::NbtEditor) {
            self.nbt = None;
        }
        self.stack.pop();
        self.slots.cancel_drag();
        self.options.rebinding = None;
        self.drag = None;
    }

    /// Show a chat line (also on the HUD for a few seconds).
    pub(crate) fn chat_line(&mut self, line: impl Into<String>) {
        let line = line.into();
        if self.top() == Some(&Screen::Console) {
            console::push(line.clone());
        }
        self.chat.push(line);
    }

    pub(crate) fn set_status(&mut self, msg: impl Into<String>) {
        self.status = Some((msg.into(), Instant::now()));
    }

    /// Wall-clock 20 Hz tick for GUI animations (the sim pauses under menus).
    pub(crate) fn gui_tick(&self) -> u64 {
        (self.epoch.elapsed().as_millis() / 50) as u64
    }

    /// Draw the active screen (or the HUD) and return the actions it requested.
    pub(crate) fn draw(
        &mut self,
        list: &mut UiDrawList,
        w: f32,
        h: f32,
        input: &UiInput,
        ctx: &mut GuiContext<'_>,
    ) -> Vec<Action> {
        list.clear();
        let mut actions = vec![];
        self.slots.hover_item = None;
        let screen = self.top().cloned();
        let typing = match screen {
            Some(
                Screen::Chat
                | Screen::RenameWorld(_)
                | Screen::LabelEditor
                | Screen::NbtEditor
                | Screen::Create
                | Screen::Console
                | Screen::TextureViewer
                | Screen::FontViewer
                | Screen::ModelViewer,
            ) => true,
            Some(Screen::WorldSettings) => self.form.settings.typing(),
            Some(Screen::Guidebook) => self.guide.search.focused,
            Some(Screen::SignEdit) => self.sign.as_ref().is_some_and(|s| s.keyboard),
            Some(Screen::Options | Screen::Controls) => self.options.search_focus,
            Some(Screen::Inventory) => {
                self.menu.kind == menu::MenuKind::Creative && self.creative.focus
            }
            _ => false,
        };
        let requested = ctx.config.option_switch("force_onscreen_keyboard", false)
            || self
                .selected_controller(ctx.controllers, &ctx.config.selected_controller)
                .is_some();
        let scale = scaled_resolution(w, h, ctx.config.gui_scale) as f32;
        let keyboard = (typing && requested)
            .then(|| keyboard::Keyboard::new((w / scale).ceil(), (h / scale).ceil()));
        let keyboard_screen = keyboard.as_ref().and(screen.clone());
        let keyboard_input = keyboard
            .as_ref()
            .map(|keyboard| keyboard.input(input, scale, &mut self.keyboard_shift));
        let input = keyboard_input.as_ref().unwrap_or(input);
        if !matches!(screen, Some(Screen::Title)) {
            // Outside the title screen the backdrop slot holds the GUI sheet atlas.
            self.backdrop = sheets::atlas().map(|a| a.backdrop_index);
        }
        let sim_paused = self.sim_paused();
        let mut drag = self.drag;
        let measure = ctx.measure;
        {
            let mut ui =
                Ui::with_scale(list, w, h, ctx.config.gui_scale, input, &mut drag, measure);
            let styles = &ctx.assets.gui_sprites.tooltip_styles;
            let index = styles
                .iter()
                .position(|s| s.id == ctx.config.tooltip_style)
                .or_else(|| styles.iter().position(|s| s.id == "default"))
                .unwrap_or(0);
            ui.tooltip_styles = styles;
            ui.tooltip_style = index;
            ui.gui_background_color = ctx.config.gui_background_color;
            let covered = matches!(
                screen,
                Some(
                    Screen::Loading(_)
                        | Screen::Title
                        | Screen::Credits
                        | Screen::Worlds
                        | Screen::RenameWorld(_)
                        | Screen::Create
                ) | Some(Screen::AssetPacks | Screen::ConfirmDelete(_) | Screen::WorldSettings)
                    | Some(Screen::PhotoMode | Screen::HudEditor | Screen::ControllerSetup)
                    | Some(Screen::TextureViewer | Screen::FontViewer | Screen::ModelViewer)
            );
            let doom = self.doom.enabled && !covered && ctx.sim.is_some();
            if doom {
                self.doom.draw(&mut ui, ctx, self.gui_tick());
            }
            if !covered {
                hud::draw_crosshair(&mut ui, ctx);
            }
            let hud = ctx.sim.is_some() && !covered && !doom && ctx.config.immersive_mode == 0;
            let show_f3 = self.hud.show_f3 || ctx.config.option_switch("show_debug_screen", false);
            if hud {
                // The HUD (with the held-item tooltip) keeps rendering behind
                // translucent screens such as ScreenPause and ScreenOptions.
                let tooltip = ctx
                    .sim
                    .and_then(|sim| self.hud.tooltip(ctx, sim, sim_paused));
                hud::draw_hud(&mut ui, ctx, tooltip, show_f3, self.hud.hotbar_swap);
            }
            let chat_open = matches!(screen, Some(Screen::Chat));
            let visibility = (ctx.config.option_value("chat_visibility", 0.0) * 2.0).round() as u8;
            if ctx.sim.is_some()
                && !covered
                && !doom
                && ctx.config.immersive_mode < 2
                && (visibility == 0 || (chat_open && visibility == 1))
            {
                self.draw_chat_log(&mut ui, chat_open, ctx.config);
            }
            if hud
                && show_f3
                && let Some(sim) = ctx.sim
            {
                hud::draw_f3(&mut ui, ctx, sim);
            }
            self.achievements.draw_toasts(&mut ui, ctx);
            match screen {
                None => {}
                Some(Screen::Credits) => self.credits_screen(&mut ui, ctx, &mut actions),
                Some(Screen::Title) => self.title_screen(&mut ui, ctx, &mut actions),
                Some(Screen::Worlds) => self.world_list(&mut ui, &ctx.assets.lang, &mut actions),
                Some(Screen::RenameWorld(dir)) => {
                    let frozen = UiInput {
                        mouse: [-1., -1.],
                        ..Default::default()
                    };
                    let mut ignored = None;
                    let mut parent = Ui::with_scale(
                        ui.list,
                        w,
                        h,
                        ctx.config.gui_scale,
                        &frozen,
                        &mut ignored,
                        measure,
                    );
                    self.world_list(&mut parent, &ctx.assets.lang, &mut Vec::new());
                    self.rename_world_popup(&mut ui, &ctx.assets.lang, dir, &mut actions);
                }
                Some(Screen::Create) => self.create(&mut ui, ctx, &mut actions),
                Some(Screen::AssetPacks) => self.asset_packs(&mut ui, ctx, &mut actions),
                Some(Screen::Options | Screen::Controls) => {
                    self.options_screen(&mut ui, ctx, &mut actions)
                }
                Some(
                    screen @ (Screen::TextureViewer | Screen::FontViewer | Screen::ModelViewer),
                ) => {
                    if self.debug_viewers.draw(screen, &mut ui, ctx) {
                        self.pop();
                    }
                }
                Some(Screen::SoundTest) => {
                    if self.sound_test.draw(&mut ui, ctx, &mut actions) {
                        self.pop();
                    }
                }
                Some(Screen::HudEditor) => {
                    if self.hud_editor.draw(&mut ui, ctx, &mut actions) {
                        self.pop();
                    }
                }
                Some(Screen::ControllerSetup) => self.controller_setup(&mut ui, ctx, &mut actions),
                Some(Screen::Console) => self.console(&mut ui, ctx.sim.is_some(), &mut actions),
                Some(Screen::Stats) => self.stats_screen(&mut ui, ctx, &mut actions),
                Some(Screen::PhotoMode) => self.photo_screen(&mut ui, ctx, &mut actions),
                Some(Screen::WorldSettings) => self.world_settings(&mut ui, ctx),
                Some(Screen::Sleep) => self.sleep_screen(
                    &mut ui,
                    ctx.assets.lang.translate("gui.sleeping.leave_bed"),
                    &mut actions,
                ),
                Some(Screen::LabelEditor) => self.label_editor(&mut ui, ctx, &mut actions),
                Some(Screen::WandMobPicker) => self.wand_picker_screen(&mut ui, ctx, &mut actions),
                Some(Screen::NbtEditor) => self.nbt_screen(&mut ui, &mut actions),
                Some(Screen::PaintingPicker) => {
                    self.painting_picker_screen(&mut ui, ctx, &mut actions)
                }
                Some(Screen::Pause) => self.pause(&mut ui, ctx, &mut actions),
                Some(Screen::Inventory) => {
                    self.container(&mut ui, ctx, &mut actions);
                    if let Some(k) = self.slots.overlay_click.take() {
                        ctx.config.overlays[k] = !ctx.config.overlays[k];
                        actions.push(Action::ConfigChanged { rebuild: false });
                    }
                }
                Some(Screen::Chat) => self.chat(&mut ui, ctx, &mut actions),
                Some(Screen::Guidebook) => self.guidebook(&mut ui, ctx, &mut actions),
                Some(Screen::Achievements) => self.achievements_screen(&mut ui, ctx),
                Some(Screen::SignEdit) => self.sign_editor(
                    &mut ui,
                    ctx.assets,
                    keyboard.is_some(),
                    ctx.config.option_switch("text_outline_quality", true),
                    &mut actions,
                ),
                Some(Screen::Death) => self.death(&mut ui, ctx, &mut actions),
                Some(Screen::ConfirmDelete(dir)) => {
                    self.confirm_delete(&mut ui, &dir, &mut actions)
                }
                Some(Screen::Loading(msg)) => {
                    ui.dirt_background();
                    let (lw, lh) = (ui.lw, ui.lh);
                    ui.centered(lw / 2.0, lh / 2.0 - 4.0, &msg, WHITE);
                }
            }
            if let Some(keyboard) = keyboard
                && self.top() == keyboard_screen.as_ref()
                && (self.top() != Some(&Screen::SignEdit)
                    || self.sign.as_ref().is_some_and(|s| s.keyboard))
            {
                keyboard.draw(&mut ui, self.keyboard_shift);
            }
            self.cursor_icon = if ctx.config.option_switch("dynamic_cursor", true) {
                ui.cursor_icon
            } else {
                Default::default()
            };
            self.button_clicked |= ui.clicks > 0;
            if let Some((msg, at)) = &self.status {
                if at.elapsed().as_secs_f32() < 4.0 {
                    let tw = ui.width(msg).min(ui.lw - 16.0);
                    let msg = ui.ellipsize(msg, tw);
                    let r = [((ui.lw - tw) / 2.0).floor() - 4.0, 4.0, tw + 8.0, 16.0];
                    ui.tooltip_background(r);
                    let lw = ui.lw;
                    ui.centered(lw / 2.0, 8.0, &msg, YELLOW);
                } else {
                    self.status = None;
                }
            }
        }
        self.drag = drag;
        actions
    }

    /// True once after a frame in which a button was clicked.
    pub(crate) fn take_button_click(&mut self) -> bool {
        std::mem::take(&mut self.button_clicked)
    }

    /// `ScreenGuidebook.tick`: the page cue may play again.
    pub(crate) fn tick_guidebook(&mut self) {
        self.guide.page_sound_played = false;
    }

    /// The pitch of a `random.page` cue the guidebook raised this frame.
    pub(crate) fn take_page_sound(&mut self) -> Option<f32> {
        self.guide.page_sound.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_pause_and_hand_visibility() {
        {
            let mut g = GuiState::default();
            assert!(!g.sim_paused() && g.shows_hand());
            g.push(Screen::Death);
            assert!(!g.sim_paused() && !g.shows_hand());
            g.stack = vec![Screen::Pause];
            assert!(g.sim_paused() && g.shows_hand());
        }
        {
            let mut gui = GuiState::default();
            for screen in [Screen::Chat, Screen::SignEdit] {
                gui.push(screen);
                assert!(gui.sim_paused());
                assert!(gui.shows_hand());
                gui.pop();
                assert!(!gui.sim_paused());
            }
        }
    }

    fn seed_world_chat(gui: &mut GuiState) {
        gui.chat.push("Seed: -340815665818151030");
        gui.chat.push("<Player> hello");
        gui.chat.history.push("/seed".into());
        gui.chat.history.push("hello".into());
        gui.chat.input = "draft".into();
    }

    #[test]
    fn return_to_title_clears_previous_world_chat() {
        let mut gui = GuiState::default();
        seed_world_chat(&mut gui);
        gui.push(Screen::Pause);
        gui.return_to_title();
        assert_eq!(gui.top(), Some(&Screen::Title));
        assert!(
            gui.chat.log.is_empty(),
            "title screen must drop the previous world's chat log"
        );
        assert!(
            gui.chat.history.is_empty(),
            "Java recreates PlayerLocal after leaving a world, so send history is empty"
        );
        assert!(gui.chat.input.is_empty());
    }

    #[test]
    fn reset_chat_for_session_clears_previous_world_chat() {
        let mut gui = GuiState::default();
        seed_world_chat(&mut gui);
        gui.push(Screen::Title);
        gui.reset_chat_for_session();
        assert!(
            gui.chat.log.is_empty(),
            "a new world session must start with an empty chat log"
        );
        assert!(
            gui.chat.history.is_empty(),
            "a new world session must start with empty send history"
        );
        assert!(gui.chat.input.is_empty());
    }
}
