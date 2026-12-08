//! `SubtitleTracker`: the sounds with a `subtitle` key in `sounds.json` heard in
//! the last five seconds, for `HudComponentSubtitles`.

use std::time::{Duration, Instant};

/// `SubtitleTracker.SUBTITLE_LIFETIME_MS`.
pub const SUBTITLE_LIFETIME: Duration = Duration::from_millis(5000);

/// `SubtitleTracker.SubtitleEntry`.
#[derive(Clone, Debug, PartialEq)]
pub struct Subtitle {
    /// The sound event, the tracker's map key.
    pub event: String,
    /// `SoundEvent.subtitleKey`, translated through `subtitles.lang`.
    pub key: String,
    /// Where it was last heard (the origin for non-positional sounds).
    pub pos: [f64; 3],
    /// `lastHeardTime`.
    pub heard: Instant,
}

impl Subtitle {
    /// `HudComponentSubtitles.drawChat` opacity: full for 4.5 s, then a squared
    /// fade over the last half second (`(1 - age / 5) * 10`, clamped, squared).
    pub fn alpha(&self, now: Instant) -> u8 {
        let age = now.saturating_duration_since(self.heard).as_secs_f64();
        let fade = ((1.0 - age / SUBTITLE_LIFETIME.as_secs_f64()) * 10.0).clamp(0.0, 1.0);
        (255.0 * fade * fade) as u8
    }

    /// `SubtitleEntry.getRelativeAngle` from a listener at `(x, z)` facing `yaw` degrees.
    pub fn relative_angle(&self, x: f64, z: f64, yaw: f32) -> f64 {
        (self.pos[2] - z).atan2(self.pos[0] - x) - f64::from(yaw).to_radians()
    }

    /// The side arrow `drawChat` adds: `<` when `sin(angle + pi/2) > 0.7`, `>` below
    /// `-0.7`, none in between.
    pub fn arrow(&self, x: f64, z: f64, yaw: f32) -> Option<&'static str> {
        let sin = (self.relative_angle(x, z, yaw) + std::f64::consts::FRAC_PI_2).sin();
        if sin > 0.7 {
            Some("<")
        } else if sin < -0.7 {
            Some(">")
        } else {
            None
        }
    }
}

/// `Minecraft.subtitleTracker`: a `LinkedHashMap` keyed by event, so a sound heard
/// again refreshes its entry in place.
#[derive(Debug, Default)]
pub(crate) struct SubtitleTracker {
    entries: Vec<Subtitle>,
}

impl SubtitleTracker {
    /// `heardSound`.
    pub(crate) fn heard(&mut self, event: &str, key: &str, pos: [f64; 3], now: Instant) {
        match self.entries.iter_mut().find(|e| e.event == event) {
            Some(e) => {
                e.pos = pos;
                e.heard = now;
            }
            None => self.entries.push(Subtitle {
                event: event.to_owned(),
                key: key.to_owned(),
                pos,
                heard: now,
            }),
        }
    }

    /// `tick`: drop entries not heard for more than five seconds.
    pub(crate) fn tick(&mut self, now: Instant) -> &[Subtitle] {
        self.entries
            .retain(|e| now.saturating_duration_since(e.heard) <= SUBTITLE_LIFETIME);
        &self.entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_refresh_in_place_fade_and_expire() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut tracker = SubtitleTracker::default();
        tracker.heard("mob.cow", "subtitles.mob.cow", [1.0, 0.0, 0.0], t0);
        tracker.heard("random.bow", "subtitles.random.bow", [0.0; 3], ms(100));
        tracker.heard("mob.cow", "subtitles.mob.cow", [2.0, 0.0, 0.0], ms(3000));
        let live = tracker.tick(ms(5050));
        // The cow keeps its first-heard slot but takes the new time and place.
        assert_eq!(live.len(), 2);
        assert_eq!(live[0].event, "mob.cow");
        assert_eq!(live[0].pos, [2.0, 0.0, 0.0]);
        assert_eq!(live[1].alpha(ms(5050)), 2);
        assert_eq!(live[0].alpha(ms(7000)), 255);
        assert_eq!(live[0].alpha(ms(7750)), 63);
        assert_eq!(live[0].alpha(ms(8000)), 0);
        assert_eq!(tracker.tick(ms(5101)).len(), 1);
        assert!(tracker.tick(ms(8001)).is_empty());
    }

    #[test]
    fn arrows_follow_the_listeners_yaw() {
        let s = |pos| Subtitle {
            event: String::new(),
            key: String::new(),
            pos,
            heard: Instant::now(),
        };
        // Yaw 0 faces south (+Z), so east (+X) is on the player's left.
        assert_eq!(s([5.0, 0.0, 0.0]).arrow(0.0, 0.0, 0.0), Some("<"));
        assert_eq!(s([-5.0, 0.0, 0.0]).arrow(0.0, 0.0, 0.0), Some(">"));
        assert_eq!(s([0.0, 0.0, 5.0]).arrow(0.0, 0.0, 0.0), None);
        // Facing west (yaw 90), south is on the left.
        assert_eq!(s([0.0, 0.0, 5.0]).arrow(0.0, 0.0, 90.0), Some("<"));
    }
}
