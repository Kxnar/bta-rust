//! The opt-in activity shown by BTA's RichPresenceHandlerThread.
use bta_world::{BlockPos, Sim, Weather};
use discord_rich_presence::{DiscordIpc, DiscordIpcClient, activity};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::{Duration, Instant};

const CLIENT_ID: &str = "896803609696677898";
const UPDATE_INTERVAL: Duration = Duration::from_millis(16 * 256);

#[derive(Default)]
pub(super) struct Presence {
    next: Option<Instant>,
    worker: Option<SyncSender<activity::Activity<'static>>>,
}

impl Presence {
    pub(super) fn update(&mut self, enabled: bool, now: Instant, sim: Option<&Sim>, paused: bool) {
        if !enabled {
            self.worker = None;
            self.next = None;
            return;
        }
        if self.next.is_some_and(|t| t > now) {
            return;
        }
        self.next = Some(now + UPDATE_INTERVAL);
        if self.worker.is_none() {
            let (tx, rx) = sync_channel::<activity::Activity<'static>>(1);
            let worker = std::thread::Builder::new()
                .name("bta-presence".into())
                .spawn(move || {
                    let mut client = DiscordIpcClient::new(CLIENT_ID);
                    let mut connected = false;
                    let timestamp = chrono::Utc::now().timestamp();
                    for activity in rx {
                        if !connected {
                            connected = client.connect().is_ok();
                        }
                        if connected {
                            if client
                                .set_activity(
                                    activity
                                        .timestamps(activity::Timestamps::new().start(timestamp)),
                                )
                                .and_then(|()| client.recv().map(|_| ()))
                                .is_err()
                            {
                                let _ = client.close();
                                connected = false;
                            }
                        }
                    }
                    if connected {
                        let _ = client.clear_activity();
                        let _ = client.close();
                    }
                });
            if worker.is_ok() {
                self.worker = Some(tx);
            }
        }
        if let Some(tx) = &self.worker {
            let activity =
                activity::Activity::new().assets(activity::Assets::new().large_image("bta-logo"));
            let activity = match sim {
                None => activity.state("In the main menu"),
                Some(sim) => {
                    let p = sim.player.position.as_ivec3();
                    let biome = sim.world.biome_at(BlockPos {
                        x: p.x,
                        y: p.y,
                        z: p.z,
                    });
                    activity
                        .details(if paused {
                            "Singleplayer (paused)"
                        } else {
                            "Singleplayer"
                        })
                        .state(world_state(sim.dimension, biome, sim.weather().current))
                }
            };
            let _ = tx.try_send(activity);
        }
    }
}

fn world_state(dimension: i32, biome: Option<&str>, weather: Weather) -> String {
    let mut state = match dimension {
        0 => "In the Overworld",
        -1 => "In the Nether",
        1 => "In the Drift",
        _ => "Somewhere else",
    }
    .to_owned();
    let biome =
        biome.and_then(|name| biome_phrase(name.strip_prefix("minecraft:").unwrap_or(name)));
    let weather = match weather {
        Weather::Rain => Some("in the rain"),
        Weather::Snow => Some("in the snow"),
        Weather::Storm => Some("in a storm"),
        Weather::Fog => Some("in thick fog"),
        Weather::WinterSnow => Some("in an endless snowstorm"),
        _ => None,
    };
    if biome.is_some() || weather.is_some() {
        state.push_str(", ");
    }
    if let Some(b) = biome {
        state.push_str("exploring ");
        state.push_str(b);
        if weather.is_some() {
            state.push(' ');
        }
    }
    if let Some(w) = weather {
        state.push_str(w);
    }
    state
}

fn biome_phrase(key: &str) -> Option<&'static str> {
    Some(match key {
        "overworld.rainforest" => "a rainforest",
        "overworld.swampland" => "the swamplands",
        "overworld.seasonal_forest" => "a seasonal forest",
        "overworld.forest" => "a forest",
        "overworld.grasslands" => "the grasslands",
        "overworld.outback" => "the outback",
        "overworld.shrubland" => "a shrubland",
        "overworld.taiga" => "a taiga",
        "overworld.boreal_forest" => "a boreal forest",
        "overworld.desert" => "a desert",
        "overworld.plains" => "the plains",
        "overworld.glacier" => "a glacier",
        "overworld.tundra" => "a tundra",
        "overworld.meadow" => "a meadow",
        "nether.crag" => "the crag",
        "nether.crystal_forest" => "a crystal forest",
        "nether.crystal_plains" => "a crystal field",
        "nether.sulfur_pools" => "the sulfur pools",
        "nether.volcanic_islands" => "a volcanic island",
        "nether.old_world" => "the old world",
        "nether.old_world_desert" => "the old world",
        "nether.shelf" => "the shelf",
        "drift.drift" => "the skies",
        "overworld.birch_forest" => "a birch forest",
        "overworld.retro" => "a world long forgotten",
        "overworld.hell" => "a ruined world",
        "overworld.swampland_muddy" => "the swamplands",
        "overworld.outback_grassy" => "the outback",
        "overworld.caatinga" => "the caatinga",
        "overworld.caatinga_plains" => "the caatinga",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presence_state_uses_native_biome_and_weather_labels() {
        assert_eq!(
            world_state(0, Some("minecraft:overworld.birch_forest"), Weather::Rain),
            "In the Overworld, exploring a birch forest in the rain"
        );
        assert_eq!(world_state(-1, None, Weather::Nether), "In the Nether");
        assert_eq!(
            world_state(7, None, Weather::Fog),
            "Somewhere else, in thick fog"
        );
    }
}
