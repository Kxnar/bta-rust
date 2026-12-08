//! Music scheduling, after BTA 8.0.1 `SoundEngine`:
//!
//! * In a world (`tickBackgroundMusic`, driven by `PlayerController.tick`, so it only
//!   runs while the game is not paused) a countdown `ticksBeforeMusic` runs down while
//!   nothing is playing; at zero a track for the player's `MusicCategory` starts and the
//!   countdown becomes `nextInt(interval) + interval` for the selected
//!   [`MusicFrequency`]. `Continuous` (interval 10) is effectively back-to-back music.
//! * `init` and every change of Music Frequency or Soundtrack reset the countdown to
//!   `nextInt(interval)` (`resetMusicTicks`).
//! * On the title screen (`ScreenMainMenu.tick`) music only plays when
//!   "Play Music on Title Screen" is on, and then immediately whenever nothing is
//!   playing (`playTitleScreenMusic`), with no countdown.
//! * `Minecraft.changeWorld` stops the music when entering or leaving a world.
//! * Nothing ticks while the effective music volume is zero, and `updateOptions` stops
//!   the track when the volume drops to zero.
//! * Before the music countdown, `tickCaveAmbience` runs its own countdown while the
//!   player's block cannot see the sky and plays `ambient.cave` on the same background
//!   channel (so at the music volume, and nothing ticks while it plays). BTA 8.0.1's
//!   `sounds.json` only defines `ambient.cave.cave`, so the lookup fails (before the
//!   countdown is reset) unless an asset pack adds that exact event.

use bta_core::rng::JavaRandom;

/// Where the player is, which picks the playlist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MusicContext {
    /// Title screen and other menus without a world.
    Menu,
    /// `MusicCategory.OVERWORLD`: the player's block can see the sky.
    Overworld,
    /// `MusicCategory.UNDERGROUND`: no sky and at or below the world type's ocean Y.
    Underground,
    /// `MusicCategory.NETHER`: a world type tagged `NETHER`.
    Nether,
    /// In a world where no `MusicCategory` matches (under a roof above the ocean Y):
    /// `tickBackgroundMusic` runs the countdown down but cannot start a track.
    Unmatched,
}

/// `GameSettings.MUSIC_FREQUENCY` (`MusicFrequency.interval` in ticks).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MusicFrequency {
    Continuous,
    Frequent,
    #[default]
    Default,
    Unusual,
    Rare,
}

impl MusicFrequency {
    pub const ALL: [Self; 5] = [
        Self::Continuous,
        Self::Frequent,
        Self::Default,
        Self::Unusual,
        Self::Rare,
    ];

    pub const fn interval(self) -> i32 {
        match self {
            Self::Continuous => 10,
            Self::Frequent => 3000,
            Self::Default => 6000,
            Self::Unusual => 12000,
            Self::Rare => 24000,
        }
    }

    /// `options.musicFrequency.*` (en_US).
    pub const fn label(self) -> &'static str {
        match self {
            Self::Continuous => "Continuous",
            Self::Frequent => "Frequent",
            Self::Default => "Default",
            Self::Unusual => "Unusual",
            Self::Rare => "Rare",
        }
    }
}

/// `GameSettings.SELECTED_SOUNDTRACK`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Soundtrack {
    #[default]
    Mixed,
    Minecraft,
    BetterThanAdventure,
}

impl Soundtrack {
    pub const ALL: [Self; 3] = [Self::Mixed, Self::Minecraft, Self::BetterThanAdventure];

    /// `options.selectedSoundtrack.*` (en_US).
    pub const fn label(self) -> &'static str {
        match self {
            Self::Mixed => "Mixed",
            Self::Minecraft => "Minecraft",
            Self::BetterThanAdventure => "BTA!",
        }
    }

    /// `Soundtrack.name` of each member, in `SelectedSoundtrack` order.
    fn sets(self) -> &'static [&'static str] {
        match self {
            Self::Mixed => &["original", "bta"],
            Self::Minecraft => &["original"],
            Self::BetterThanAdventure => &["bta"],
        }
    }
}

/// The music options [`MusicDirector::tick`] honours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MusicSettings {
    pub frequency: MusicFrequency,
    pub soundtrack: Soundtrack,
    /// `GameSettings.PLAY_TITLE_SCREEN_MUSIC` (default off).
    pub title_music: bool,
    /// The effective music volume is zero.
    pub muted: bool,
}

/// Music events in BTA 8.0.1 `sounds.json`.
const EVENTS: &[&str] = &[
    "music.original.overworld",
    "music.bta.overworld",
    "music.bta.underground",
    "music.bta.nether",
];

fn category(context: MusicContext) -> Option<&'static str> {
    match context {
        MusicContext::Overworld => Some("overworld"),
        MusicContext::Underground => Some("underground"),
        MusicContext::Nether => Some("nether"),
        MusicContext::Menu | MusicContext::Unmatched => None,
    }
}

/// `SoundEngine.tickCaveAmbience`'s event and `AMBIENCE_TICKS`.
pub(crate) const CAVE_AMBIENCE: &str = "ambient.cave";
const AMBIENCE_TICKS: i32 = 6000;

fn event(name: &str) -> Option<&'static str> {
    EVENTS.iter().copied().find(|e| *e == name)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MusicAction {
    Play(&'static str),
    Stop,
}

pub struct MusicDirector {
    rng: JavaRandom,
    /// `SoundEngine.ticksBeforeMusic`.
    countdown: i32,
    /// Whether the last tick was in a world (`changeWorld` stops music on a switch).
    in_world: Option<bool>,
    settings: (MusicFrequency, Soundtrack),
    /// `SoundEngine.ticksBeforeAmbience` (0 until a cave ambience first plays).
    ambience_countdown: i32,
    /// The loaded sounds define [`CAVE_AMBIENCE`].
    cave_ambience: bool,
}

impl MusicDirector {
    pub fn new(seed: i64) -> Self {
        let mut rng = JavaRandom::new(seed);
        let countdown = rng.next_int_bounded(MusicFrequency::Default.interval());
        Self {
            rng,
            countdown,
            in_world: None,
            settings: (MusicFrequency::default(), Soundtrack::default()),
            ambience_countdown: 0,
            cave_ambience: false,
        }
    }

    /// Follow the loaded `SoundRepository` (start-up, Reload Sound Engine and asset
    /// pack changes): whether `getSoundEvent("ambient.cave")` can succeed.
    pub fn sync_sounds(&mut self, sounds: &bta_assets::SoundIndex) {
        self.cave_ambience = sounds
            .events
            .get(CAVE_AMBIENCE)
            .is_some_and(|e| !e.sounds.is_empty());
    }

    /// `tickCaveAmbience`: counts down while under cover; at zero plays
    /// `ambient.cave` and waits `nextInt(6000) + 6000` ticks.
    fn tick_cave_ambience(&mut self, sky: bool) -> Option<MusicAction> {
        if sky {
            return None;
        }
        if self.ambience_countdown > 0 {
            self.ambience_countdown -= 1;
            return None;
        }
        if !self.cave_ambience {
            return None;
        }
        self.ambience_countdown = self.rng.next_int_bounded(AMBIENCE_TICKS) + AMBIENCE_TICKS;
        Some(MusicAction::Play(CAVE_AMBIENCE))
    }

    /// `SoundEngine.init` after a reload: `resetMusicTicks` with the current frequency.
    pub fn restart(&mut self, frequency: MusicFrequency) {
        self.reset(frequency);
        self.in_world = None;
    }

    /// Debug Menu: reset the background countdown immediately before a forced tick.
    pub fn force_next(&mut self, settings: MusicSettings) {
        self.settings = (settings.frequency, settings.soundtrack);
        self.countdown = -1;
    }

    /// `resetMusicTicks`.
    fn reset(&mut self, frequency: MusicFrequency) {
        self.countdown = self.rng.next_int_bounded(frequency.interval());
    }

    /// `getMusicTrackFromCategory`: one event per selected soundtrack, then a uniform pick.
    fn track_for(&mut self, soundtrack: Soundtrack, category: &str) -> Option<&'static str> {
        let eligible: Vec<&'static str> = soundtrack
            .sets()
            .iter()
            .filter_map(|s| event(&format!("music.{s}.{category}")))
            .collect();
        (!eligible.is_empty())
            .then(|| eligible[self.rng.next_int_bounded(eligible.len() as i32) as usize])
    }

    /// `getMusicTrack` (title screen): per soundtrack, a random event whose id starts
    /// with `music.<name>`, then a uniform pick among the soundtracks.
    fn title_track(&mut self, soundtrack: Soundtrack) -> Option<&'static str> {
        let mut eligible = vec![];
        for s in soundtrack.sets() {
            let prefix = format!("music.{s}");
            let events: Vec<&'static str> = EVENTS
                .iter()
                .copied()
                .filter(|e| e.starts_with(&prefix))
                .collect();
            if !events.is_empty() {
                eligible.push(events[self.rng.next_int_bounded(events.len() as i32) as usize]);
            }
        }
        (!eligible.is_empty())
            .then(|| eligible[self.rng.next_int_bounded(eligible.len() as i32) as usize])
    }

    /// One 20 Hz client tick. `sky` is whether the player's block can see the sky;
    /// `playing` is whether a track (or cave ambience) is currently audible;
    /// `paused` is a pause screen over a singleplayer world (`isGamePaused`), during
    /// which `PlayerController.tick` and therefore the countdowns do not run.
    pub fn tick(
        &mut self,
        context: MusicContext,
        sky: bool,
        playing: bool,
        paused: bool,
        settings: MusicSettings,
    ) -> Option<MusicAction> {
        let picked = (settings.frequency, settings.soundtrack);
        if self.settings != picked {
            self.reset(settings.frequency);
        }
        self.settings = picked;
        let in_world = context != MusicContext::Menu;
        let switched = self.in_world.is_some_and(|w| w != in_world);
        self.in_world = Some(in_world);
        if switched && playing {
            return Some(MusicAction::Stop);
        }
        if settings.muted {
            return playing.then_some(MusicAction::Stop);
        }
        if playing {
            return None;
        }
        if !in_world {
            return settings
                .title_music
                .then(|| self.title_track(settings.soundtrack))
                .flatten()
                .map(MusicAction::Play);
        }
        if paused {
            return None;
        }
        // Both run in the same `SoundEngine.tick`; a music track started on the same
        // tick replaces the ambience on the background channel.
        let ambience = self.tick_cave_ambience(sky);
        if self.countdown > 0 {
            self.countdown -= 1;
            return ambience;
        }
        let Some(track) = category(context).and_then(|c| self.track_for(settings.soundtrack, c))
        else {
            return ambience;
        };
        let interval = settings.frequency.interval();
        self.reset(settings.frequency);
        self.countdown += interval;
        Some(MusicAction::Play(track))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world(d: &mut MusicDirector, ctx: MusicContext, s: MusicSettings) -> Option<i32> {
        (0..=2 * s.frequency.interval()).find(|_| {
            matches!(
                d.tick(ctx, true, false, false, s),
                Some(MusicAction::Play(_))
            )
        })
    }

    #[test]
    fn world_music_waits_between_tracks_per_frequency() {
        let s = MusicSettings::default();
        let mut d = MusicDirector::new(1);
        assert!(d.countdown < 6000);
        assert!(world(&mut d, MusicContext::Overworld, s).is_some());
        // `nextInt(interval) + interval` after a track.
        assert!((6000..12000).contains(&d.countdown));
        assert_eq!(d.tick(MusicContext::Overworld, true, true, false, s), None);
        // Continuous: the change resets to `nextInt(10)`, then 10..20 ticks between tracks.
        let c = MusicSettings {
            frequency: MusicFrequency::Continuous,
            ..s
        };
        assert!(world(&mut d, MusicContext::Overworld, c).unwrap() <= 10);
        assert!((10..20).contains(&d.countdown));
        assert!(world(&mut d, MusicContext::Overworld, c).unwrap() <= 20);
    }

    #[test]
    fn title_music_is_opt_in_and_immediate() {
        let mut d = MusicDirector::new(2);
        let s = MusicSettings::default();
        for _ in 0..100 {
            assert_eq!(d.tick(MusicContext::Menu, true, false, false, s), None);
        }
        let on = MusicSettings {
            title_music: true,
            ..s
        };
        let Some(MusicAction::Play(t)) = d.tick(MusicContext::Menu, true, false, false, on) else {
            panic!("title music should start at once");
        };
        assert!(EVENTS.contains(&t));
        // Entering a world stops the title track.
        assert_eq!(
            d.tick(MusicContext::Overworld, true, true, false, on),
            Some(MusicAction::Stop)
        );
    }

    #[test]
    fn pause_mute_and_unmatched_hold_the_countdown() {
        let s = MusicSettings::default();
        let mut d = MusicDirector::new(3);
        d.tick(MusicContext::Overworld, true, false, false, s);
        let before = d.countdown;
        for _ in 0..50 {
            assert_eq!(d.tick(MusicContext::Overworld, true, false, true, s), None);
        }
        assert_eq!(d.countdown, before);
        let muted = MusicSettings { muted: true, ..s };
        assert_eq!(
            d.tick(MusicContext::Overworld, true, true, false, muted),
            Some(MusicAction::Stop)
        );
        assert_eq!(d.countdown, before);
        d.countdown = 0;
        assert_eq!(d.tick(MusicContext::Unmatched, true, false, false, s), None);
        assert_eq!(d.countdown, 0);
        // Underground and Nether only exist in the BTA soundtrack.
        let mc = MusicSettings {
            soundtrack: Soundtrack::Minecraft,
            ..s
        };
        d.tick(MusicContext::Nether, true, false, false, mc); // changing soundtracks resets the timer
        d.countdown = 0;
        assert_eq!(d.tick(MusicContext::Nether, true, false, false, mc), None);
        d.tick(MusicContext::Nether, true, false, false, s);
        d.countdown = 0;
        assert_eq!(
            d.tick(MusicContext::Nether, true, false, false, s),
            Some(MusicAction::Play("music.bta.nether"))
        );
    }

    fn sounds(events: &str) -> bta_assets::SoundIndex {
        bta_assets::SoundIndex {
            events: bta_assets::sounds::parse_sounds_json(events).unwrap(),
            ..Default::default()
        }
    }

    #[test]
    fn cave_ambience_needs_the_exact_event_and_cover() {
        let s = MusicSettings::default();
        let mut d = MusicDirector::new(4);
        // BTA 8.0.1 only has `ambient.cave.cave`: `getSoundEvent("ambient.cave")` is null.
        d.sync_sounds(&sounds(
            r#"{"ambient.cave.cave": {"sounds": ["ambient/cave/cave1.ogg"]}}"#,
        ));
        d.countdown = 100;
        for _ in 0..50 {
            assert_eq!(
                d.tick(MusicContext::Underground, false, false, false, s),
                None
            );
        }
        assert_eq!(d.ambience_countdown, 0);
        // An asset pack that defines it: plays at once under cover, then waits
        // `nextInt(6000) + 6000` ticks, during which music still counts down.
        d.sync_sounds(&sounds(
            r#"{"ambient.cave": {"sounds": ["ambient/cave/cave1.ogg"]}}"#,
        ));
        assert_eq!(
            d.tick(MusicContext::Unmatched, false, false, false, s),
            Some(MusicAction::Play(CAVE_AMBIENCE))
        );
        assert!((6000..12000).contains(&d.ambience_countdown));
        let (ambience, music) = (d.ambience_countdown, d.countdown);
        // Nothing ticks while it plays, and open sky holds the ambience countdown.
        assert_eq!(d.tick(MusicContext::Unmatched, false, true, false, s), None);
        assert_eq!((d.ambience_countdown, d.countdown), (ambience, music));
        assert_eq!(d.tick(MusicContext::Overworld, true, false, false, s), None);
        assert_eq!((d.ambience_countdown, d.countdown), (ambience, music - 1));
        // A track due on the same tick takes the background channel.
        d.ambience_countdown = 0;
        d.countdown = 0;
        assert!(matches!(
            d.tick(MusicContext::Underground, false, false, false, s),
            Some(MusicAction::Play(t)) if t != CAVE_AMBIENCE
        ));
        assert!((6000..12000).contains(&d.ambience_countdown));
        // Never on the title screen.
        let mut menu = MusicDirector::new(5);
        menu.sync_sounds(&sounds(r#"{"ambient.cave": {"sounds": ["a.ogg"]}}"#));
        assert_eq!(menu.tick(MusicContext::Menu, false, false, false, s), None);
    }
}
