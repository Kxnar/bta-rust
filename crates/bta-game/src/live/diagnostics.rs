//! Windowed diagnostics use completion-to-completion wall time, independent of
//! the capped simulation clock and rolling F3 window.
use super::{LiveApp, Screen};
use crate::app::FrameSummary;
use bta_render::FrameStats;
use std::{
    mem::Discriminant,
    time::{Duration, Instant},
};

const SPIKE: Duration = Duration::from_millis(50);

#[derive(Default)]
pub(super) struct FrameLog {
    last_submit: Option<Instant>,
    elapsed: Duration,
    samples: Vec<f64>,
    screen: Option<Discriminant<Screen>>,
    player: Option<PlayerState>,
}

#[derive(PartialEq)]
struct PlayerState {
    mode: bta_world::Gamemode,
    dimension: i32,
    flying: bool,
    speed: f32,
    dead: bool,
    health: i32,
}

pub(super) struct Timings {
    pub start: Instant,
    pub ticks: u32,
    pub tick_ms: f64,
    pub stream_ms: f64,
    pub mesh_ms: f64,
    pub draw_start: Instant,
    pub pending: usize,
    pub ready: usize,
    pub inserted: usize,
    pub evicted_sections: usize,
    pub quick_chunks: bool,
}

impl FrameLog {
    // Only successful submissions advance the baseline. A failed draw and the
    // time spent retrying it therefore remain visible in the next interval.
    fn sample(&mut self, end: Instant) -> Option<(Duration, Option<FrameSummary>)> {
        let interval = end - self.last_submit.replace(end)?;
        self.samples.push(interval.as_secs_f64() * 1000.);
        self.elapsed += interval;
        let summary = (self.elapsed >= Duration::from_secs(1)).then(|| {
            let summary = FrameSummary::from_ms(&self.samples);
            self.elapsed = Duration::ZERO;
            self.samples.clear();
            summary
        });
        (interval >= SPIKE || summary.is_some()).then_some((interval, summary))
    }
}

impl LiveApp {
    pub(super) fn log_submission(
        &mut self,
        end: Instant,
        t: Timings,
        stats: &FrameStats,
        loaded: usize,
    ) {
        let log = &mut self.frame_log;
        let screen = self.gui.top();
        let kind = screen.map(std::mem::discriminant);
        if log.screen != kind {
            log.screen = kind;
            // These variants contain world names or free-form messages.
            let name = match screen {
                None => "Game".into(),
                Some(Screen::Loading(_)) => "Loading".into(),
                Some(Screen::RenameWorld(_)) => "RenameWorld".into(),
                Some(Screen::ConfirmDelete(_)) => "ConfirmDelete".into(),
                Some(s) => format!("{s:?}"),
            };
            tracing::debug!(screen = %name, paused = self.gui.sim_paused(), "screen changed");
        }
        let sim = self.session.as_ref().map(|s| &s.sim);
        let player = sim.map(|s| PlayerState {
            mode: s.player.gamemode,
            dimension: s.dimension,
            flying: s.player.flying,
            speed: s.player.flight_speed,
            dead: s.player.dead,
            health: s.player.health,
        });
        if player != log.player {
            log.player = player;
            if let Some(s) = sim {
                let p = &s.player;
                tracing::info!(tick = s.ticks, dimension = s.dimension, mode = ?p.gamemode,
                    flying = p.flying, flight_speed = p.flight_speed, dead = p.dead, health = p.health,
                    pos = %p.position, "player state");
            }
        }

        let Some((interval, summary)) = log.sample(end) else {
            return;
        };
        let drawn = self
            .renderer
            .as_ref()
            .map_or_else(Default::default, |r| r.drawn_counts());
        let mut context = format!(
            "focused={} paused={} distance={} loaded={} pending={} ready={} mesh_jobs={} resident={} drawn={} quads={}",
            self.focused,
            self.gui.sim_paused(),
            self.render_distance,
            loaded,
            t.pending,
            t.ready,
            stats.active_mesh_jobs,
            stats.resident_sections,
            drawn.sections,
            drawn.quads,
        );
        if let Some(session) = &self.session {
            use std::fmt::Write;
            let s = &session.sim;
            let p = &s.player;
            let _ = write!(
                context,
                " tick={} dimension={} flying={} flight_speed={} pos={:.2},{:.2},{:.2} total_inserted={}",
                s.ticks,
                s.dimension,
                p.flying,
                p.flight_speed,
                p.position.x,
                p.position.y,
                p.position.z,
                session.streamer.total_inserted
            );
        } else {
            context.push_str(" menu=true");
        }
        if interval >= SPIKE {
            let ms = |d: Duration| d.as_secs_f64() * 1000.;
            let work = ms(end - t.start);
            let draw = ms(end - t.draw_start);
            // Includes post-submit actions, pacing, scheduling and failed frames.
            let gap = ms(interval) - work;
            let other = work - t.tick_ms - t.stream_ms - t.mesh_ms - draw;
            tracing::info!(target: "fps",
                "spike interval_ms={:.3} gap_ms={gap:.3} ticks={} tick_ms={:.3} stream_ms={:.3} mesh_ms={:.3} draw_ms={draw:.3} other_ms={other:.3} cpu_submit_ms={:.3} skipped={} inserted={} evicted_sections={} quick_chunks={} {context}",
                ms(interval), t.ticks, t.tick_ms, t.stream_ms, t.mesh_ms, stats.cpu_submit_ms,
                self.frame_errors, t.inserted, t.evicted_sections, t.quick_chunks);
        }
        if let Some(f) = summary {
            tracing::info!(target: "fps",
                "summary frames={} fps={:.2} low_1pct_fps={:.2} mean_ms={:.3} median_ms={:.3} p95_ms={:.3} p99_ms={:.3} max_ms={:.3} {context}",
                f.frames, f.mean_fps, f.low_1pct_fps, f.mean_ms, f.median_ms, f.p95_ms, f.p99_ms, f.max_ms);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn submission_intervals_and_spikes() {
        let start = Instant::now();
        let mut log = FrameLog::default();
        let mut at = |ms| log.sample(start + Duration::from_millis(ms));
        assert!(at(0).is_none());
        assert!(at(49).is_none());
        assert_eq!(at(99).unwrap().0, SPIKE);
        let (gap, report) = at(1000).unwrap();
        assert_eq!(gap, Duration::from_millis(901));
        let f = report.unwrap();
        assert_eq!((f.frames, f.mean_fps, f.max_ms), (3, 3., 901.));
        // Normal frames produce just one summary, with no old spike carried over.
        for i in 1..100 {
            assert!(at(1000 + i * 10).is_none());
        }
        let f = at(2000).unwrap().1.unwrap();
        assert_eq!((f.frames, f.mean_fps, f.max_ms), (100, 100., 10.));
    }
}
