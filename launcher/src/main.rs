#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
mod linux;

mod game;
mod prism;
mod update;

use gpui::{
    App, Application, Bounds, ClickEvent, Context, FocusHandle, FontWeight, Image, ImageFormat,
    KeyDownEvent, ObjectFit, StyledImage, Timer, TitlebarOptions, Window, WindowBounds,
    WindowOptions, div, img, prelude::*, px, relative, rgb, rgba, size,
};
use sha2::{Digest, Sha256};
use std::{
    path::PathBuf,
    sync::{Arc, mpsc},
    time::Duration,
};

const SITE: &str = "https://www.betterthanadventure.net/";
const GUIDE: &str = "https://www.betterthanadventure.net/installation-guide/";
const HELP: &str = "Run BTA 8.0.1 once in Prism Launcher or MultiMC, then click Play. To switch installations, choose the folder containing instances and libraries.";
const GREEN: u32 = 0x5aa938;
const LIGHT: u32 = 0x86c553;
const DARK: u32 = 0x376921;

enum Event {
    Logo(Vec<u8>),
    Status(&'static str),
    Problem(&'static str),
    Missing(&'static str),
    Done,
    Checked(Result<Option<update::Release>, String>, bool),
    Progress(u64),
    Updated,
    FailedUpdate,
}

#[derive(Clone, Copy)]
enum Panel {
    Setup(&'static str),
    Error(&'static str),
    Update,
}

struct Launcher {
    focus: FocusHandle,
    art: Vec<Arc<Image>>,
    title: Option<Arc<Image>>,
    flower: Arc<Image>,
    slide: usize,
    panel: Option<Panel>,
    status: Option<String>,
    checking: bool,
    checked: bool,
    available: Option<update::Release>,
}

fn png(bytes: &[u8]) -> Arc<Image> {
    Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec()))
}

fn footer_update_label(available: bool, checking: bool, checked: bool) -> &'static str {
    if available {
        if cfg!(target_os = "macos") {
            "Download update"
        } else {
            "Update now"
        }
    } else if checking {
        "Checking…"
    } else if checked {
        "Up to date"
    } else {
        "Check for updates"
    }
}

fn apply_checked(
    checking: &mut bool,
    checked: &mut bool,
    available: &mut Option<update::Release>,
    panel: &mut Option<Panel>,
    idle: bool,
    result: Result<Option<update::Release>, String>,
    manual: bool,
) {
    *checking = false;
    *checked = result.is_ok();
    match result {
        Ok(release) => *available = release,
        Err(_) if manual && idle => *panel = Some(Panel::Update),
        _ => {}
    }
}

// Keep website artwork out of the repository and release payload. A first
// launch without a connection simply shows the landscape.
fn website_logo() -> anyhow::Result<Vec<u8>> {
    const HASH: &str = "985bdb01eba59c8676f2c529f032337d044479230f332108b6fb0ce1102222eb";
    let cache = game::home()?.join("logo-header.png");
    let matches = |bytes: &[u8]| format!("{:x}", Sha256::digest(bytes)) == HASH;
    if let Ok(bytes) = std::fs::read(&cache)
        && matches(&bytes)
    {
        return Ok(bytes);
    }
    let bytes = ureq::get("https://www.betterthanadventure.net/images/logo-header.png")
        .config()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(8)))
        .build()
        .call()?
        .body_mut()
        .with_config()
        .limit(512 * 1024)
        .read_to_vec()?;
    anyhow::ensure!(matches(&bytes), "website image changed");
    let _ = std::fs::write(cache, &bytes);
    Ok(bytes)
}

impl Launcher {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus);
        // The game and Java run from the AppImage mount. Keep it alive while in use.
        #[cfg(target_os = "linux")]
        {
            let launcher = cx.weak_entity();
            window.on_window_should_close(cx, move |window, cx| {
                allow_linux_close(
                    launcher
                        .upgrade()
                        .is_some_and(|ui| ui.read(cx).status.is_some()),
                    || window.minimize_window(),
                )
            });
        }
        let mut ui = Self {
            focus,
            art: vec![
                png(include_bytes!("../../previews/forest.png")),
                png(include_bytes!("../../previews/taiga.png")),
                png(include_bytes!("../../previews/desert.png")),
                png(include_bytes!("../../previews/marsh.png")),
                png(include_bytes!("../../previews/outback.png")),
                png(include_bytes!("../../previews/highlands.png")),
                png(include_bytes!("../../previews/winter.png")),
                png(include_bytes!("../../previews/canopy.png")),
                png(include_bytes!("../../previews/sunset.png")),
            ],
            title: None,
            flower: png(include_bytes!(concat!(env!("OUT_DIR"), "/flower.png"))),
            slide: 0,
            panel: None,
            status: None,
            checking: false,
            checked: false,
            available: None,
        };
        ui.check(false, cx);
        Self::work(cx, |tx| {
            if let Ok(bytes) = website_logo() {
                let _ = tx.send(Event::Logo(bytes));
            }
        });
        ui
    }

    fn work(cx: &mut Context<Self>, job: impl FnOnce(mpsc::Sender<Event>) + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || job(tx));
        cx.spawn(async move |this, cx| {
            loop {
                match rx.try_recv() {
                    Ok(event) => {
                        if this.update(cx, |ui, cx| ui.event(event, cx)).is_err() {
                            break;
                        }
                    }
                    Err(mpsc::TryRecvError::Disconnected) => break,
                    Err(mpsc::TryRecvError::Empty) => {
                        Timer::after(Duration::from_millis(80)).await;
                    }
                }
            }
        })
        .detach();
    }

    fn event(&mut self, e: Event, cx: &mut Context<Self>) {
        match e {
            Event::Logo(bytes) => self.title = Some(png(&bytes)),
            Event::Checked(result, manual) => {
                apply_checked(
                    &mut self.checking,
                    &mut self.checked,
                    &mut self.available,
                    &mut self.panel,
                    self.status.is_none(),
                    result,
                    manual,
                );
            }
            Event::Updated => cx.quit(),
            Event::Progress(p) => self.status = Some(format!("Updating… {p}%")),
            Event::Status(s) => self.status = Some(s.into()),
            _ => {
                self.status = None;
                self.panel = match e {
                    Event::Missing(s) => Some(Panel::Setup(s)),
                    Event::Problem(s) => Some(Panel::Error(s)),
                    Event::FailedUpdate => Some(Panel::Update),
                    _ => None,
                }
            }
        }
        cx.notify();
    }

    fn check(&mut self, manual: bool, cx: &mut Context<Self>) {
        self.checking = true;
        Self::work(cx, move |tx| {
            let result = update::check().map_err(|err| err.to_string());
            let _ = tx.send(Event::Checked(result, manual));
        });
        cx.notify();
    }

    fn update(&mut self, cx: &mut Context<Self>) {
        if self.status.is_some() || self.checking {
            return;
        }
        let Some(release) = self.available.clone() else {
            self.check(true, cx);
            return;
        };
        self.panel = None;
        self.status = Some("Updating…".into());
        Self::work(cx, move |tx| {
            let result = update::install(release, &tx);
            let _ = tx.send(if result.is_ok() {
                Event::Updated
            } else {
                Event::FailedUpdate
            });
        });
        cx.notify();
    }

    fn play(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.status.is_some() {
            return;
        }
        self.panel = None;
        self.status = Some("Starting…".into());
        Self::work(cx, move |tx| {
            if let Err(e) = game::play(path, &tx) {
                if let Ok(home) = game::home() {
                    let _ = std::fs::write(home.join("launcher.log"), format!("{e:#}"));
                }
                let _ = tx.send(Event::Problem(
                    "Couldn’t start the game. Try downloading BTA Rust again.",
                ));
            }
        });
        cx.notify();
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.panel.is_none() {
            let count = self.art.len();
            self.slide = (self.slide + if forward { 1 } else { count - 1 }) % count;
            cx.notify();
        }
    }

    fn side(&self, forward: bool, cx: &mut Context<Self>) -> impl IntoElement {
        // A large click target with a small pixel chevron at the outer edge.
        div()
            .id(if forward { "next" } else { "previous" })
            .h_full()
            .flex_1()
            .flex()
            .items_center()
            .when(forward, |d| d.justify_end())
            .px_4()
            .cursor_pointer()
            .opacity(0.72)
            .hover(|s| s.opacity(1.0))
            .on_click(cx.listener(move |ui, _, _, cx| ui.step(forward, cx)))
            .child(
                div()
                    .bg(rgba(0x171419a8))
                    .px_3()
                    .py_4()
                    .flex()
                    .flex_col()
                    .children((0_i32..7).map(|row| {
                        let offset = (row - 3).abs();
                        let x = if forward { 3 - offset } else { offset };
                        div().w(px(15.)).h(px(3.)).child(
                            div()
                                .ml(px((x * 3) as f32))
                                .w(px(6.))
                                .h_full()
                                .bg(rgb(0xffffff)),
                        )
                    })),
            )
    }

    fn key(&mut self, key: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        match key.keystroke.key.as_str() {
            "escape" => self.panel = None,
            "enter" if self.panel.is_none() => self.play(None, cx),
            "left" => return self.step(false, cx),
            "right" => return self.step(true, cx),
            _ => return,
        }
        cx.notify();
    }

    fn panel(&self, panel: Panel, cx: &mut Context<Self>) -> impl IntoElement {
        let message = match panel {
            Panel::Setup(s) | Panel::Error(s) => s,
            Panel::Update if self.available.is_some() => {
                "Couldn’t install the update. Keep the launcher in a folder you can write to, or download the new version."
            }
            Panel::Update => {
                "Couldn’t reach the latest version. Try again later or download it directly."
            }
        };
        let actions = div()
            .flex()
            .items_center()
            .gap_x_4()
            .flex_wrap()
            .when(matches!(panel, Panel::Setup(_)), |d| {
                d.child(
                    link("Choose launcher folder…").on_click(cx.listener(|ui, _, _, cx| {
                        if let Some(folder) = rfd::FileDialog::new()
                            .set_title("Choose your Prism or MultiMC folder")
                            .pick_folder()
                        {
                            ui.play(Some(folder), cx);
                        }
                    })),
                )
                .child(link("Choose file…").on_click(cx.listener(|ui, _, _, cx| {
                    if let Some(p) = rfd::FileDialog::new()
                        .set_title("Choose the BTA 8.0.1 client")
                        .add_filter("BTA client", &["jar"])
                        .pick_file()
                    {
                        ui.play(Some(p), cx);
                    }
                })))
                .child(link("Installation guide").on_click(|_, _, cx| cx.open_url(GUIDE)))
            })
            .when(matches!(panel, Panel::Update), |d| {
                d.child(link("Download").on_click(|_, _, cx| cx.open_url(&update::download())))
            })
            .when(matches!(panel, Panel::Error(_)), |d| {
                d.child(link("Open logs").on_click(|_, _, cx| {
                    if let Ok(dir) = game::home() {
                        cx.reveal_path(&dir);
                    }
                }))
            })
            .child(link("Back").on_click(cx.listener(|ui, _, _, cx| {
                ui.panel = None;
                cx.notify();
            })));
        let content = div()
            .w(px(590.))
            .p_5()
            .bg(rgb(0x29282a))
            .border_t_4()
            .border_color(rgb(GREEN))
            .flex()
            .flex_col()
            .gap_3()
            .text_size(px(16.))
            .child(message)
            .child(actions);
        #[cfg(target_os = "linux")]
        let content = content.when(matches!(panel, Panel::Setup(_)) && linux::appimage().is_ok(), |d| {
            d.child(link("Add to applications menu").on_click(cx.listener(|ui, _, _, cx| {
                let message = match linux::add_shortcut() {
                    Ok(()) => "Added BTA Rust to Applications. Keep this AppImage here so the shortcut keeps working.",
                    Err(_) => "Couldn’t add the shortcut. Check that your applications folder is writable and try again.",
                };
                ui.panel = Some(Panel::Setup(message));
                cx.notify();
            })))
        });
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x12101699))
            .child(content)
    }
}

fn link(text: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(text)
        .cursor_pointer()
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(LIGHT))
        .hover(|s| s.text_color(rgb(0xffffff)))
        .py_2()
        .child(text)
}

fn nav(text: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(text)
        .h_full()
        .flex()
        .items_center()
        .px_5()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0x478a2b)))
        .child(text)
}

// Native close requests go through `on_window_should_close`. `Window::remove_window`
// skips that callback, so the in-app Close control must apply the same policy.
#[cfg(target_os = "linux")]
fn allow_linux_close(busy: bool, minimize: impl FnOnce()) -> bool {
    if busy {
        minimize();
        false
    } else {
        true
    }
}

fn bevel() -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .bg(rgb(GREEN))
        .child(div().h(px(4.)).bg(rgb(LIGHT)))
}

fn edge() -> gpui::Div {
    div().h(px(4.)).bg(rgb(DARK))
}

impl Render for Launcher {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let top_bar = div()
            .flex()
            .h(px(48.))
            .items_center()
            .px_5()
            .font_weight(FontWeight::BOLD)
            .child(img(self.flower.clone()).size(px(36.)))
            .child(
                div()
                    .ml_3()
                    .flex_1()
                    .text_size(px(20.))
                    .child("Better than Adventure!"),
            )
            .child(nav("Website").on_click(|_, _, cx| cx.open_url(SITE)))
            .child(nav("Help").on_click(cx.listener(|ui, _, _, cx| {
                if ui.status.is_none() {
                    ui.panel = Some(Panel::Setup(HELP));
                    cx.notify();
                }
            })));
        #[cfg(target_os = "linux")]
        let top_bar = top_bar.child(nav("Close").on_click(cx.listener(|ui, _, window, _| {
            // Idle closes; preparing or playing minimises so the AppImage stays mounted.
            if allow_linux_close(ui.status.is_some(), || window.minimize_window()) {
                window.remove_window();
            }
        })));
        let top = bevel().flex_none().child(top_bar).child(edge());
        let scene = div()
            .relative()
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(
                img(self.art[self.slide].clone())
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .when_some(self.title.clone(), |d, title| {
                        d.child(
                            img(title)
                                .w(relative(0.53))
                                .max_w(px(600.))
                                .h(relative(0.55))
                                .object_fit(ObjectFit::Contain),
                        )
                    })
                    .child(div().h(relative(0.12))),
            )
            .when(self.panel.is_none(), |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .child(self.side(false, cx))
                        .child(self.side(true, cx)),
                )
            })
            .when(self.panel.is_none(), |d| {
                d.child(
                    div()
                        .absolute()
                        .bottom_4()
                        .w_full()
                        .flex()
                        .justify_center()
                        .child(div().flex().bg(rgba(0x171419a8)).px_1().children(
                            (0..self.art.len()).map(|i| {
                                div()
                                    .id(("scene", i))
                                    .p_2()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgba(0xffffff44)))
                                    .child(div().size(px(9.)).bg(rgb(if i == self.slide {
                                        LIGHT
                                    } else {
                                        0xffffff
                                    })))
                                    .on_click(cx.listener(move |ui, _, _, cx| {
                                        ui.slide = i;
                                        cx.notify();
                                    }))
                            }),
                        )),
                )
            })
            .when_some(self.panel, |d, p| d.child(self.panel(p, cx)));
        let busy = self.status.is_some();
        let play = bevel()
            .id("play")
            .w(px(245.))
            .rounded(px(2.))
            .overflow_hidden()
            .when(!busy, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(rgb(0x509632)))
                    .active(|s| s.bg(rgb(DARK)))
                    .on_click(cx.listener(|ui, _: &ClickEvent, _, cx| ui.play(None, cx)))
            })
            .when(busy, |d| d.opacity(0.72))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(52.))
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(if busy { 19. } else { 25. }))
                    .child(self.status.clone().unwrap_or_else(|| "Play".into())),
            )
            .child(edge());
        let update = footer_update_label(self.available.is_some(), self.checking, self.checked);
        let footer = div()
            .flex_none()
            .flex()
            .items_center()
            .h(px(110.))
            .px_8()
            .border_t_4()
            .border_color(rgb(GREEN))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().font_weight(FontWeight::BOLD).child("BTA Rust"))
                    .child(
                        div()
                            .text_size(px(14.))
                            .text_color(rgb(0xc5c2c8))
                            .child(concat!("v", env!("CARGO_PKG_VERSION"))),
                    ),
            )
            .child(play)
            .child(
                div().flex_1().flex().justify_end().child(
                    link(update)
                        .when(busy, |d| d.opacity(0.5).cursor_default())
                        .on_click(cx.listener(|ui, _, _, cx| ui.update(cx))),
                ),
            );
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .flex()
            .flex_col()
            .font_family(if cfg!(windows) {
                "Segoe UI"
            } else if cfg!(target_os = "macos") {
                ".SystemUIFont"
            } else {
                "Noto Sans"
            })
            .text_size(px(16.))
            .text_color(rgb(0xffffff))
            .bg(rgb(0x29282a))
            .child(top)
            .child(scene)
            .child(footer)
    }
}

fn main() {
    #[cfg(unix)]
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--version")
    {
        println!("BTA Rust v{}", env!("CARGO_PKG_VERSION"));
        return;
    }
    Application::new().run(|cx: &mut App| {
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(900.), px(575.)), cx);
        let options = WindowOptions {
            #[cfg(target_os = "linux")]
            app_id: Some("bta-rust".into()),
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(680.), px(460.))),
            titlebar: Some(TitlebarOptions {
                title: Some("BTA Rust".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        if cx
            .open_window(options, |window, cx| cx.new(|cx| Launcher::new(window, cx)))
            .is_err()
        {
            rfd::MessageDialog::new()
                .set_title("BTA Rust")
                .set_description(
                    "Couldn’t open BTA Rust. Update your graphics driver and try again.",
                )
                .show();
            cx.quit();
        }
        cx.activate(true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_os = "linux")]
    fn linux_close_matches_native_busy_policy() {
        let mut idle_minimized = false;
        assert!(allow_linux_close(false, || idle_minimized = true));
        assert!(!idle_minimized);

        let mut busy_minimized = false;
        assert!(!allow_linux_close(true, || busy_minimized = true));
        assert!(busy_minimized);
    }

    fn after_check(
        result: Result<Option<update::Release>, String>,
        manual: bool,
        idle: bool,
    ) -> (
        bool,
        bool,
        Option<update::Release>,
        Option<Panel>,
        &'static str,
    ) {
        let mut checking = true;
        let mut checked = false;
        let mut available = None;
        let mut panel = None;
        apply_checked(
            &mut checking,
            &mut checked,
            &mut available,
            &mut panel,
            idle,
            result,
            manual,
        );
        let label = footer_update_label(available.is_some(), checking, checked);
        (checking, checked, available, panel, label)
    }

    #[test]
    fn automatic_success_on_latest_shows_up_to_date() {
        let (checking, checked, available, panel, label) = after_check(Ok(None), false, true);
        assert!(!checking);
        assert!(checked);
        assert!(available.is_none());
        assert!(panel.is_none());
        assert_eq!(label, "Up to date");
    }

    #[test]
    fn automatic_failure_keeps_check_for_updates_without_error_panel() {
        let (checking, checked, available, panel, label) =
            after_check(Err("offline".into()), false, true);
        assert!(!checking);
        assert!(!checked);
        assert!(available.is_none());
        assert!(panel.is_none());
        assert_eq!(label, "Check for updates");
    }

    #[test]
    fn manual_success_still_shows_up_to_date() {
        let (_, checked, _, panel, label) = after_check(Ok(None), true, true);
        assert!(checked);
        assert!(panel.is_none());
        assert_eq!(label, "Up to date");
    }

    #[test]
    fn manual_failure_still_opens_the_error_panel() {
        let (_, checked, _, panel, label) = after_check(Err("offline".into()), true, true);
        assert!(!checked);
        assert!(matches!(panel, Some(Panel::Update)));
        assert_eq!(label, "Check for updates");
    }

    #[test]
    fn busy_manual_failure_does_not_replace_status_with_error_panel() {
        let (_, _, _, panel, _) = after_check(Err("offline".into()), true, false);
        assert!(panel.is_none());
    }

    #[test]
    fn available_update_keeps_update_now_ahead_of_checked() {
        let (_, checked, available, panel, label) =
            after_check(Ok(Some(update::test_release())), false, true);
        assert!(checked);
        assert!(available.is_some());
        assert!(panel.is_none());
        let expected = if cfg!(target_os = "macos") {
            "Download update"
        } else {
            "Update now"
        };
        assert_eq!(label, expected);
        assert_eq!(footer_update_label(true, true, true), expected);
        assert_eq!(footer_update_label(false, true, true), "Checking…");
        assert_eq!(footer_update_label(false, false, true), "Up to date");
        assert_eq!(
            footer_update_label(false, false, false),
            "Check for updates"
        );
    }
}
