//! ScreenMainMenu.init/tick holiday overrides.
use super::{Ui, sheets};
use bta_core::rng::JavaRandom;
use chrono::Datelike;

pub(super) fn today() -> Option<&'static str> {
    let date = chrono::Local::now();
    splash(date.month(), date.day())
}

fn splash(month: u32, day: u32) -> Option<&'static str> {
    Some(match (month, day) {
        (1, 19) => "gui.main_menu.label.splash.jonkadelic_birthday",
        (4, 29) => "gui.main_menu.label.splash.maggandgeez_birthday",
        (5, 17) => "gui.main_menu.label.splash.minecraft_birthday",
        (7, 20) => "gui.main_menu.label.splash.bta_birthday",
        (12, 20..=26) => "gui.main_menu.label.splash.xmas",
        (1, 1) => "gui.main_menu.label.splash.new_year",
        (10, 31) => "gui.main_menu.label.splash.halloween",
        _ => return None,
    })
}

#[derive(Clone, Debug)]
struct Flake {
    x: f64,
    initial_x: f64,
    y: f64,
    speed: f64,
    drift: f64,
    texture: u16,
}

impl Flake {
    fn new(x: i32, y: i32, speed: i32, rng: &mut JavaRandom) -> Self {
        Self {
            x: x.into(),
            initial_x: x.into(),
            y: y.into(),
            speed: f64::from(speed) * f64::from(0.3f32),
            drift: (f64::from(rng.next_float()) - 0.5) * 1.5,
            texture: rng.next_int_bounded(4) as u16,
        }
    }
    fn update(&mut self, height: f64) {
        self.y += self.speed;
        self.x += self.drift;
        if self.y > height {
            self.y = 0.;
            self.x = self.initial_x;
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Snow {
    size: [i32; 2],
    tick: u64,
    flakes: Vec<Flake>,
}

impl Snow {
    pub(super) fn draw(&mut self, ui: &mut Ui<'_>, assets: &bta_assets::PreparedAssets, tick: u64) {
        let size = [ui.lw as i32, ui.lh as i32];
        if size.contains(&0) {
            return;
        }
        if size != self.size {
            self.size = size;
            let mut rng = JavaRandom::new(crate::cli::random_seed());
            self.flakes = (0..50)
                .map(|_| {
                    Flake::new(
                        rng.next_int_bounded(size[0]),
                        rng.next_int_bounded(size[1]),
                        1 + rng.next_int_bounded(4),
                        &mut rng,
                    )
                })
                .collect();
            self.tick = tick;
        }
        let Some(sprite) = sheets::pixel_sprite(assets, "gui/title/snowflake.png") else {
            return;
        };
        for flake in &mut self.flakes {
            for _ in self.tick..tick {
                flake.update(f64::from(ui.lh));
            }
            let top = flake.texture * 4;
            for &(dx, dy, len, color) in &sprite.runs {
                if (top..top + 4).contains(&dy) {
                    ui.fill(
                        [
                            flake.x as f32 + f32::from(dx),
                            flake.y as f32 + f32::from(dy - top),
                            f32::from(len),
                            1.,
                        ],
                        color,
                    );
                }
            }
        }
        self.tick = tick;
    }
}

#[test]
fn java_snowflake_trace_and_theme_dates() {
    let mut flake = Flake::new(13, 9, 2, &mut JavaRandom::new(42));
    assert_eq!(flake.texture, 0);
    for expected in [
        (13.341345518827438, 9.600000023841858),
        (13., 0.),
        (13.341345518827438, 0.6000000238418579),
        (13.682691037654877, 1.2000000476837158),
    ] {
        flake.update(10.);
        assert_eq!((flake.x, flake.y), expected);
    }
    assert_eq!(splash(12, 19), None);
    assert_eq!(splash(12, 20), splash(12, 26));
    assert!(splash(12, 26).unwrap().ends_with(".xmas"));
    assert_eq!(splash(12, 27), None);
}
