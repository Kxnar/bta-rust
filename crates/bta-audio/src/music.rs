//! Music scheduling (`SoundManager.playRandomMusicIfReady`): a random track for the
//! current context after a quiet interval, never two tracks at once.

use bta_core::rng::JavaRandom;

/// Where the player is, which picks the playlist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MusicContext {
    /// Title screen and other menus without a world.
    Menu,
    Overworld,
    /// Overworld, below the surface without sky access.
    Underground,
    Nether,
}

impl MusicContext {
    /// Music events (`sounds.json`) for this context.
    pub fn playlist(self) -> &'static [&'static str] {
        match self {
            Self::Menu => &["music.original.overworld", "music.bta.overworld"],
            Self::Overworld => &["music.bta.overworld", "music.original.overworld"],
            Self::Underground => &["music.bta.underground"],
            Self::Nether => &["music.bta.nether"],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MusicAction {
    Play(&'static str),
    Stop,
}

/// Ticks between tracks: `rand.nextInt(12000) + 12000` (10-20 minutes at 20 Hz).
pub const QUIET_MIN: i32 = 12000;
pub const QUIET_SPREAD: i32 = 12000;
/// Menus start their first track quickly.
pub const MENU_DELAY: i32 = 40;

pub struct MusicDirector {
    rng: JavaRandom,
    countdown: i32,
    context: Option<MusicContext>,
}

impl MusicDirector {
    pub fn new(seed: i64) -> Self {
        Self {
            rng: JavaRandom::new(seed),
            countdown: MENU_DELAY,
            context: None,
        }
    }

    pub fn countdown(&self) -> i32 {
        self.countdown
    }

    /// One 20 Hz tick. `playing` is whether a track is currently audible.
    pub fn tick(&mut self, context: MusicContext, playing: bool) -> Option<MusicAction> {
        let menu_switch = self
            .context
            .is_some_and(|c| (c == MusicContext::Menu) != (context == MusicContext::Menu));
        let first = self.context.is_none();
        self.context = Some(context);
        if menu_switch || first {
            // Entering or leaving a world restarts the schedule.
            self.countdown = if context == MusicContext::Menu {
                MENU_DELAY
            } else {
                self.rng.next_int_bounded(QUIET_MIN)
            };
            if menu_switch && playing {
                return Some(MusicAction::Stop);
            }
        }
        if playing {
            return None;
        }
        self.countdown -= 1;
        if self.countdown > 0 {
            return None;
        }
        self.countdown = self.rng.next_int_bounded(QUIET_SPREAD) + QUIET_MIN;
        let list = context.playlist();
        let track = list[self.rng.next_int_bounded(list.len() as i32) as usize];
        Some(MusicAction::Play(track))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_music_starts_fast_and_waits_between_tracks() {
        let mut d = MusicDirector::new(1);
        let mut started = None;
        for t in 0..100 {
            if let Some(MusicAction::Play(track)) = d.tick(MusicContext::Menu, false) {
                started = Some((t, track));
                break;
            }
        }
        let (t, track) = started.expect("menu track");
        assert!(t <= MENU_DELAY);
        assert!(MusicContext::Menu.playlist().contains(&track));
        // While playing, nothing happens; afterwards the quiet interval applies.
        assert_eq!(d.tick(MusicContext::Menu, true), None);
        assert!((QUIET_MIN..QUIET_MIN + QUIET_SPREAD).contains(&d.countdown()));
        // Entering a world stops menu music.
        assert_eq!(
            d.tick(MusicContext::Overworld, true),
            Some(MusicAction::Stop)
        );
        assert!(d.countdown() < QUIET_MIN);
        let mut n = 0;
        while d.tick(MusicContext::Nether, false).is_none() {
            n += 1;
            assert!(n <= QUIET_MIN);
        }
    }
}
