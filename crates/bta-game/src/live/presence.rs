//! The opt-in activity shown by BTA's RichPresenceHandlerThread.
use bta_world::{BlockPos, Sim, Weather};
use discord_rich_presence::{DiscordIpc, DiscordIpcClient, activity};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::{Duration, Instant};

const CLIENT_ID: &str = "896803609696677898";
/// Java sleeps 16 ms and refreshes every 256 loops.
const UPDATE_INTERVAL: Duration = Duration::from_millis(16 * 256);
/// Keep the live client from publishing until issue 16 verification is complete.
pub(super) const AVAILABLE: bool = false;

#[derive(Clone, Copy)]
enum Scene<'a> {
    Menu,
    World {
        dimension: i32,
        biome: Option<&'a str>,
        weather: Weather,
        paused: bool,
        party: Option<i32>,
    },
}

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
        self.next = Some(now + update_interval());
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
                        if connected
                            && client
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
            let _ = tx.try_send(activity_for(scene(sim, paused)));
        }
    }
}

fn update_interval() -> Duration {
    #[cfg(test)]
    {
        Duration::from_millis(25)
    }
    #[cfg(not(test))]
    {
        UPDATE_INTERVAL
    }
}

fn scene(sim: Option<&Sim>, paused: bool) -> Scene<'_> {
    match sim {
        None => Scene::Menu,
        Some(sim) => {
            let p = sim.player.position.as_ivec3();
            Scene::World {
                dimension: sim.dimension,
                biome: sim.world.biome_at(BlockPos {
                    x: p.x,
                    y: p.y,
                    z: p.z,
                }),
                weather: sim.weather().current,
                paused,
                party: None,
            }
        }
    }
}

fn activity_for(scene: Scene<'_>) -> activity::Activity<'static> {
    let activity =
        activity::Activity::new().assets(activity::Assets::new().large_image("bta-logo"));
    match scene {
        Scene::Menu => activity.state("In the main menu"),
        Scene::World {
            dimension,
            biome,
            weather,
            paused,
            party,
        } => {
            let activity = if let Some(size) = party {
                activity
                    .details("Multiplayer")
                    .party(activity::Party::new().size([size, 100]))
            } else {
                activity.details(if paused {
                    "Singleplayer (paused)"
                } else {
                    "Singleplayer"
                })
            };
            activity.state(world_state(dimension, biome, weather))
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
    }
    if let Some(w) = weather {
        // Java always prefixes weather with a space, including the weather-only case.
        state.push(' ');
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
        "nether.old_world.desert" => "the old world",
        "nether.shelf" => "the shelf",
        "drift.drift" => "the skies",
        "overworld.birch_forest" => "a birch forest",
        "overworld.retro" => "a world long forgotten",
        "overworld.hell" => "a ruined world",
        "overworld.swampland.muddy" => "the swamplands",
        "overworld.outback.grassy" => "the outback",
        "overworld.caatinga" => "the caatinga",
        "overworld.caatinga.plains" => "the caatinga",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::{self, JoinHandle};
    use std::time::Duration;

    static ENV: Mutex<()> = Mutex::new(());

    fn payload(scene: Scene<'_>) -> Value {
        serde_json::to_value(activity_for(scene)).unwrap()
    }

    #[test]
    fn presence_state_uses_native_biome_and_weather_labels() {
        assert_eq!(UPDATE_INTERVAL, Duration::from_millis(4096));
        assert!(!AVAILABLE);
        assert_eq!(
            world_state(0, Some("minecraft:overworld.birch_forest"), Weather::Rain),
            "In the Overworld, exploring a birch forest in the rain"
        );
        assert_eq!(world_state(-1, None, Weather::Nether), "In the Nether");
        assert_eq!(
            world_state(7, None, Weather::Fog),
            "Somewhere else,  in thick fog"
        );
        assert_eq!(
            world_state(
                0,
                Some("minecraft:overworld.swampland.muddy"),
                Weather::Clear
            ),
            "In the Overworld, exploring the swamplands"
        );
        assert_eq!(
            world_state(0, Some("minecraft:overworld.outback.grassy"), Weather::Snow),
            "In the Overworld, exploring the outback in the snow"
        );
        assert_eq!(
            world_state(
                -1,
                Some("minecraft:nether.old_world.desert"),
                Weather::Clear
            ),
            "In the Nether, exploring the old world"
        );
        assert_eq!(
            world_state(
                0,
                Some("minecraft:overworld.caatinga.plains"),
                Weather::Storm
            ),
            "In the Overworld, exploring the caatinga in a storm"
        );
        assert_eq!(
            world_state(1, Some("minecraft:drift.drift"), Weather::Clear),
            "In the Drift, exploring the skies"
        );
        assert_eq!(
            world_state(0, Some("minecraft:overworld.legacy.forest"), Weather::Clear),
            "In the Overworld"
        );
        assert_eq!(
            world_state(0, Some("minecraft:overworld.plains"), Weather::BloodRain),
            "In the Overworld, exploring the plains"
        );

        let menu = payload(Scene::Menu);
        assert_eq!(menu["state"], "In the main menu");
        assert!(menu.get("details").is_none());
        assert_eq!(menu["assets"]["large_image"], "bta-logo");

        let paused = payload(Scene::World {
            dimension: 0,
            biome: Some("minecraft:overworld.forest"),
            weather: Weather::Clear,
            paused: true,
            party: None,
        });
        assert_eq!(paused["details"], "Singleplayer (paused)");
        assert_eq!(paused["state"], "In the Overworld, exploring a forest");

        let playing = payload(Scene::World {
            dimension: 0,
            biome: Some("minecraft:overworld.forest"),
            weather: Weather::Clear,
            paused: false,
            party: None,
        });
        assert_eq!(playing["details"], "Singleplayer");

        let multi = payload(Scene::World {
            dimension: -1,
            biome: Some("minecraft:nether.crag"),
            weather: Weather::Clear,
            paused: true,
            party: Some(3),
        });
        assert_eq!(multi["details"], "Multiplayer");
        assert_eq!(multi["party"]["size"], json!([3, 100]));
        assert_eq!(multi["state"], "In the Nether, exploring the crag");
        for forbidden in ["world", "seed", "server", "ip"] {
            assert!(multi.get(forbidden).is_none());
        }
    }

    #[cfg(unix)]
    #[test]
    fn presence_ipc_covers_absent_running_disable_and_reconnect() {
        let _guard = ENV.lock().unwrap();
        let isolated = IsolatedEnv::new();

        let mut presence = Presence::default();
        let started = Instant::now();
        presence.update(true, Instant::now(), None, false);
        assert!(
            started.elapsed() < Duration::from_millis(50),
            "missing Discord must not stall the caller"
        );
        thread::sleep(Duration::from_millis(40));
        presence.update(false, Instant::now(), None, false);

        let mock = MockDiscord::start(isolated.dir.clone(), Duration::ZERO);
        let mut presence = Presence::default();
        let started = Instant::now();
        presence.update(true, Instant::now(), None, false);
        assert!(started.elapsed() < Duration::from_millis(50));
        let menu = mock.wait_activity(Duration::from_secs(2));
        assert_eq!(menu["state"], "In the main menu");
        assert_eq!(menu["assets"]["large_image"], "bta-logo");
        assert!(menu["timestamps"]["start"].as_i64().unwrap() > 1_700_000_000);

        presence.update(false, Instant::now(), None, false);
        mock.wait_cleared(Duration::from_secs(2));

        mock.clear_events();
        let mut presence = Presence::default();
        presence.update(true, Instant::now(), None, false);
        mock.wait_activity(Duration::from_secs(2));
        mock.disconnect();
        mock.clear_events();
        thread::sleep(update_interval() + Duration::from_millis(20));
        presence.update(true, Instant::now(), None, false);
        let again = mock.wait_activity(Duration::from_secs(2));
        assert_eq!(again["state"], "In the main menu");
        presence.update(false, Instant::now(), None, false);
        mock.wait_cleared(Duration::from_secs(2));

        drop(mock);
        let delayed = MockDiscord::start(isolated.dir.clone(), Duration::from_millis(200));
        let mut presence = Presence::default();
        let started = Instant::now();
        presence.update(true, Instant::now(), None, false);
        assert!(
            started.elapsed() < Duration::from_millis(50),
            "slow Discord handshake must stay off the caller thread"
        );
        delayed.wait_activity(Duration::from_secs(2));
        presence.update(false, Instant::now(), None, false);
        delayed.wait_cleared(Duration::from_secs(2));
    }

    #[cfg(unix)]
    struct IsolatedEnv {
        dir: std::path::PathBuf,
        saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
    }

    #[cfg(unix)]
    impl IsolatedEnv {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "bta-presence-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let keys = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP", "SNAP"];
            let saved = keys
                .into_iter()
                .map(|key| (key, std::env::var_os(key)))
                .collect::<Vec<_>>();
            unsafe {
                std::env::set_var("XDG_RUNTIME_DIR", &dir);
                std::env::set_var("TMPDIR", &dir);
                std::env::set_var("TMP", &dir);
                std::env::set_var("TEMP", &dir);
                std::env::remove_var("SNAP");
            }
            Self { dir, saved }
        }
    }

    #[cfg(unix)]
    impl Drop for IsolatedEnv {
        fn drop(&mut self) {
            for (key, value) in &self.saved {
                unsafe {
                    match value {
                        Some(v) => std::env::set_var(key, v),
                        None => std::env::remove_var(key),
                    }
                }
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[cfg(unix)]
    struct MockDiscord {
        events: Arc<Mutex<Vec<Value>>>,
        stop: Arc<AtomicBool>,
        hangup: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
        path: std::path::PathBuf,
    }

    #[cfg(unix)]
    impl MockDiscord {
        fn start(dir: std::path::PathBuf, handshake_delay: Duration) -> Self {
            let path = dir.join("discord-ipc-0");
            let _ = std::fs::remove_file(&path);
            let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
            listener.set_nonblocking(true).unwrap();
            let events = Arc::new(Mutex::new(Vec::new()));
            let stop = Arc::new(AtomicBool::new(false));
            let hangup = Arc::new(AtomicBool::new(false));
            let thread = {
                let events = Arc::clone(&events);
                let stop = Arc::clone(&stop);
                let hangup = Arc::clone(&hangup);
                thread::spawn(move || {
                    while !stop.load(Ordering::SeqCst) {
                        match listener.accept() {
                            Ok((stream, _)) => {
                                handle_client(stream, &events, &stop, &hangup, handshake_delay)
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                                thread::sleep(Duration::from_millis(5));
                            }
                            Err(_) => break,
                        }
                    }
                })
            };
            Self {
                events,
                stop,
                hangup,
                thread: Some(thread),
                path,
            }
        }

        fn wait_activity(&self, timeout: Duration) -> Value {
            let start = Instant::now();
            loop {
                if let Some(activity) = self.events.lock().unwrap().iter().rev().find_map(|event| {
                    event
                        .pointer("/args/activity")
                        .filter(|activity| !activity.is_null())
                        .cloned()
                }) {
                    return activity;
                }
                if start.elapsed() > timeout {
                    panic!("timed out waiting for Discord activity: {:?}", self.events);
                }
                thread::sleep(Duration::from_millis(10));
            }
        }

        fn wait_cleared(&self, timeout: Duration) {
            let start = Instant::now();
            loop {
                if self.events.lock().unwrap().iter().any(|event| {
                    event.pointer("/args/activity").is_some_and(Value::is_null)
                        || event.get("cleared") == Some(&Value::Bool(true))
                }) {
                    return;
                }
                if start.elapsed() > timeout {
                    panic!("timed out waiting for Discord clear: {:?}", self.events);
                }
                thread::sleep(Duration::from_millis(10));
            }
        }

        fn clear_events(&self) {
            self.events.lock().unwrap().clear();
        }

        fn disconnect(&self) {
            self.hangup.store(true, Ordering::SeqCst);
            thread::sleep(Duration::from_millis(30));
            self.hangup.store(false, Ordering::SeqCst);
        }
    }

    #[cfg(unix)]
    impl Drop for MockDiscord {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            let _ = std::os::unix::net::UnixStream::connect(&self.path);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
            let _ = std::fs::remove_file(&self.path);
        }
    }

    #[cfg(unix)]
    fn handle_client(
        mut stream: std::os::unix::net::UnixStream,
        events: &Mutex<Vec<Value>>,
        stop: &AtomicBool,
        hangup: &AtomicBool,
        handshake_delay: Duration,
    ) {
        let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
        let mut handshake = true;
        while !stop.load(Ordering::SeqCst) && !hangup.load(Ordering::SeqCst) {
            match read_packet(&mut stream) {
                Ok((op, value)) => {
                    if handshake {
                        thread::sleep(handshake_delay);
                        handshake = false;
                        let _ = write_packet(
                            &mut stream,
                            1,
                            &json!({"cmd":"DISPATCH","evt":"READY","data":{}}),
                        );
                    } else {
                        events.lock().unwrap().push(value.clone());
                        let _ = write_packet(&mut stream, 1, &value);
                    }
                    if op == 2 {
                        events
                            .lock()
                            .unwrap()
                            .push(json!({"cleared": true, "args": {"activity": null}}));
                        break;
                    }
                }
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        || e.kind() == std::io::ErrorKind::TimedOut => {}
                Err(_) => break,
            }
        }
    }

    #[cfg(unix)]
    fn read_packet(stream: &mut std::os::unix::net::UnixStream) -> std::io::Result<(u32, Value)> {
        let mut header = [0u8; 8];
        stream.read_exact(&mut header)?;
        let op = u32::from_le_bytes(header[0..4].try_into().unwrap());
        let len = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
        let mut data = vec![0u8; len];
        stream.read_exact(&mut data)?;
        let value = serde_json::from_slice(&data).unwrap_or(Value::Null);
        Ok((op, value))
    }

    #[cfg(unix)]
    fn write_packet(
        stream: &mut std::os::unix::net::UnixStream,
        op: u32,
        value: &Value,
    ) -> std::io::Result<()> {
        let data = serde_json::to_vec(value).unwrap();
        stream.write_all(&op.to_le_bytes())?;
        stream.write_all(&(data.len() as u32).to_le_bytes())?;
        stream.write_all(&data)?;
        stream.flush()
    }
}
