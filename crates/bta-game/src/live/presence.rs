//! The opt-in activity shown by BTA's RichPresenceHandlerThread.
use bta_world::{BlockPos, Sim, Weather};
use discord_rich_presence::{DiscordIpc, DiscordIpcClient, activity};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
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
    worker: Option<Worker>,
    finished: Option<Receiver<()>>,
    start: Option<i64>,
}

struct Worker {
    tx: SyncSender<activity::Activity<'static>>,
    cancelled: Arc<AtomicBool>,
    #[cfg(all(test, unix))]
    attempts: Receiver<bool>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

impl Drop for Presence {
    fn drop(&mut self) {
        // Closing the sender alone races process exit. Never join indefinitely
        // on a peer that stopped answering the blocking IPC client.
        self.worker = None;
        if let Some(done) = self.finished.take() {
            let _ = done.recv_timeout(Duration::from_millis(250));
        }
    }
}

impl Presence {
    pub(super) fn update(&mut self, enabled: bool, now: Instant, sim: Option<&Sim>, paused: bool) {
        self.publish_with(enabled, now, || scene(sim, paused));
    }

    #[cfg(all(test, unix))]
    fn publish(&mut self, enabled: bool, now: Instant, scene: Scene<'_>) {
        self.publish_with(enabled, now, || scene);
    }

    fn publish_with<'a>(
        &mut self,
        enabled: bool,
        now: Instant,
        build_scene: impl FnOnce() -> Scene<'a>,
    ) {
        if !enabled {
            self.worker = None;
            self.next = None;
            return;
        }
        if self.next.is_some_and(|t| t > now) {
            return;
        }
        // A previous worker must finish clearing before a new one publishes.
        if self.worker.is_none()
            && self
                .finished
                .as_ref()
                .is_some_and(|done| matches!(done.try_recv(), Err(TryRecvError::Empty)))
        {
            return;
        }
        let scene = build_scene();
        self.next = Some(now + UPDATE_INTERVAL);
        if self.worker.is_none() {
            let (tx, rx) = sync_channel::<activity::Activity<'static>>(1);
            let (done, finished) = sync_channel(1);
            let cancelled = Arc::new(AtomicBool::new(false));
            let stop = Arc::clone(&cancelled);
            let timestamp = *self
                .start
                .get_or_insert_with(|| chrono::Utc::now().timestamp());
            #[cfg(all(test, unix))]
            let (attempt, attempts) = std::sync::mpsc::channel();
            let worker = std::thread::Builder::new()
                .name("bta-presence".into())
                .spawn(move || {
                    let mut client = DiscordIpcClient::new(CLIENT_ID);
                    let mut connected = false;

                    for activity in rx {
                        if stop.load(Ordering::Acquire) {
                            break;
                        }
                        if !connected {
                            connected = client.connect().is_ok();
                        }
                        if stop.load(Ordering::Acquire) {
                            break;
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
                        #[cfg(all(test, unix))]
                        let _ = attempt.send(connected);
                    }
                    if connected {
                        let _ = client.clear_activity();
                        let _ = client.close();
                    }
                    let _ = done.send(());
                });
            if worker.is_ok() {
                self.finished = Some(finished);
                self.worker = Some(Worker {
                    tx,
                    cancelled,
                    #[cfg(all(test, unix))]
                    attempts,
                });
            }
        }
        if let Some(worker) = &self.worker {
            let _ = worker.tx.try_send(activity_for(scene));
        }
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
    use std::time::Duration;
    #[cfg(unix)]
    use std::{
        io::{Read, Write},
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, AtomicUsize, Ordering},
        },
        thread::{self, JoinHandle},
    };

    fn payload(scene: Scene<'_>) -> Value {
        serde_json::to_value(activity_for(scene)).unwrap()
    }

    fn forest() -> Scene<'static> {
        Scene::World {
            dimension: 0,
            biome: Some("minecraft:overworld.forest"),
            weather: Weather::Clear,
            paused: false,
            party: None,
        }
    }

    #[test]
    fn presence_state_uses_native_biome_and_weather_labels() {
        assert_eq!(UPDATE_INTERVAL, Duration::from_millis(4096));
        const { assert!(!AVAILABLE) };
        assert!(matches!(scene(None, false), Scene::Menu));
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

        let playing = payload(forest());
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

    #[test]
    fn presence_guards_skip_scene_work_when_disabled_or_throttled() {
        let mut presence = Presence::default();
        let t0 = Instant::now();
        let mut calls = 0usize;

        presence.publish_with(false, t0, || {
            calls += 1;
            Scene::Menu
        });
        assert_eq!(calls, 0);
        assert!(presence.next.is_none());
        assert!(presence.worker.is_none());

        // Seed throttle window directly so this unit test never touches IPC.
        presence.next = Some(t0 + UPDATE_INTERVAL);
        presence.publish_with(
            true,
            t0 + UPDATE_INTERVAL - Duration::from_millis(1),
            || {
                calls += 1;
                forest()
            },
        );
        assert_eq!(calls, 0);
        assert_eq!(presence.next, Some(t0 + UPDATE_INTERVAL));

        // Disabling clears both worker and throttle schedule without building a scene.
        presence.publish_with(false, t0 + UPDATE_INTERVAL, || {
            calls += 1;
            forest()
        });
        assert_eq!(calls, 0);
        assert!(presence.next.is_none());
    }

    #[cfg(unix)]
    const IPC_TEST: &str =
        "live::presence::tests::presence_ipc_covers_absent_running_disable_and_reconnect";
    #[cfg(unix)]
    const IPC_CHILD: &str = "BTA_PRESENCE_IPC_CHILD";
    #[cfg(unix)]
    const IPC_DIR: &str = "BTA_PRESENCE_IPC_DIR";
    #[cfg(unix)]
    const IPC_OK: &str = "BTA_PRESENCE_IPC_CHILD_OK";
    #[cfg(unix)]
    const IPC_ENV: [&str; 4] = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"];

    #[cfg(unix)]
    #[test]
    fn presence_ipc_covers_absent_running_disable_and_reconnect() {
        if std::env::var_os(IPC_CHILD).is_some() {
            presence_ipc_child();
            println!("{IPC_OK}");
            return;
        }
        let dir = std::env::temp_dir().join(format!(
            "bta-p-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
        cmd.args(["--exact", IPC_TEST, "--nocapture"])
            .env(IPC_CHILD, "1")
            .env(IPC_DIR, &dir)
            .env_remove("SNAP");
        for key in IPC_ENV {
            cmd.env(key, &dir);
        }
        let output = cmd.output().unwrap();
        // Keep the observer alive outside the exiting producer. Release the
        // child only once its activity is on the wire.
        let observer = MockDiscord::start(dir.clone(), Duration::ZERO);
        let mut child = cmd
            .env(IPC_CHILD, "quit")
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        observer.wait_activity(0, Duration::from_secs(2));
        child.stdin.take().unwrap().write_all(&[1]).unwrap();
        assert!(child.wait().unwrap().success());
        observer.wait_closed(Duration::from_secs(2));
        let packets = observer.events.lock().unwrap();
        assert_eq!(packets.len(), 3);
        assert_eq!(packets[1]["payload"]["cmd"], "SET_ACTIVITY");
        assert_eq!(
            packets[1].pointer("/payload/args/activity"),
            Some(&Value::Null)
        );
        assert_eq!(packets[2]["op"], 2);
        drop(packets);
        drop(observer);
        let _ = std::fs::remove_dir_all(&dir);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "isolated IPC child failed:\n{stdout}\n{stderr}"
        );
        assert!(
            stdout.lines().any(|line| line == IPC_OK),
            "isolated IPC child did not run to completion (missing {IPC_OK}):\n{stdout}\n{stderr}"
        );
    }

    #[cfg(unix)]
    fn presence_ipc_child() {
        let dir = std::path::PathBuf::from(std::env::var_os(IPC_DIR).unwrap());
        for key in IPC_ENV {
            assert_eq!(std::env::var_os(key).as_deref(), Some(dir.as_os_str()));
        }
        assert!(std::env::var_os("SNAP").is_none());
        if std::env::var(IPC_CHILD).unwrap() == "quit" {
            let mut presence = Presence::default();
            presence.publish(true, Instant::now(), forest());
            std::io::stdin().read_exact(&mut [0]).unwrap();
            return;
        }
        assert!(
            !dir.join("discord-ipc-0").exists(),
            "isolated dir must start without a Discord socket"
        );

        let mock = MockDiscord::start(dir.clone(), Duration::ZERO);
        let mut presence = Presence::default();
        let t0 = Instant::now();
        let mut now = t0;
        let started = Instant::now();
        presence.publish(true, now, Scene::Menu);
        assert!(started.elapsed() < Duration::from_millis(50));
        let menu = mock.wait_activity(0, Duration::from_secs(2));
        assert_eq!(menu["state"], "In the main menu");
        assert_eq!(menu["assets"]["large_image"], "bta-logo");
        assert!(menu["timestamps"]["start"].as_i64().unwrap() > 1_700_000_000);
        assert_eq!(mock.handshake_count(), 1);
        assert_eq!(mock.activity_count(), 1);

        now = t0 + UPDATE_INTERVAL - Duration::from_millis(1);
        presence.publish(true, now, forest());
        let until = Instant::now() + Duration::from_millis(80);
        while Instant::now() < until {
            assert_eq!(mock.activity_count(), 1, "refresh must wait 4096 ms");
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(presence.next, Some(t0 + UPDATE_INTERVAL));

        now = t0 + UPDATE_INTERVAL;
        presence.publish(true, now, forest());
        let world = mock.wait_activity(1, Duration::from_secs(2));
        assert_eq!(world["details"], "Singleplayer");
        assert_eq!(world["state"], "In the Overworld, exploring a forest");
        now += UPDATE_INTERVAL;
        presence.publish(true, now, Scene::Menu);
        let back = mock.wait_activity(2, Duration::from_secs(2));
        assert_eq!(back["state"], "In the main menu");
        assert!(back.get("details").is_none());
        let start = &menu["timestamps"]["start"];
        for (i, party, details) in [
            (3, None, "Singleplayer (paused)"),
            (4, Some(3), "Multiplayer"),
        ] {
            now += UPDATE_INTERVAL;
            presence.publish(
                true,
                now,
                Scene::World {
                    dimension: 0,
                    biome: Some("minecraft:overworld.forest"),
                    weather: Weather::Rain,
                    paused: true,
                    party,
                },
            );
            let mut expected = json!({
                "assets":{"large_image":"bta-logo"}, "timestamps":{"start":start},
                "details":details, "state":"In the Overworld, exploring a forest in the rain"
            });
            if party.is_some() {
                expected["party"] = json!({"size":[3,100]});
            }
            assert_eq!(mock.wait_activity(i, Duration::from_secs(2)), expected);
        }
        now += UPDATE_INTERVAL;
        presence.update(true, now, None, false);
        assert_eq!(mock.wait_activity(5, Duration::from_secs(2)), menu);

        presence.publish(false, now, Scene::Menu);
        mock.wait_cleared(Duration::from_secs(2));
        mock.wait_closed(Duration::from_secs(2));

        mock.clear_events();
        let mut presence = Presence::default();
        now = Instant::now();
        presence.publish(true, now, forest());
        let original = mock.wait_activity(0, Duration::from_secs(2));
        // The mock records each packet before echoing it. Wait for the worker
        // to consume that reply before disconnecting the socket.
        let attempts = &presence.worker.as_ref().unwrap().attempts;
        assert!(attempts.recv_timeout(Duration::from_secs(2)).unwrap());
        let handshakes = mock.handshake_count();
        mock.disconnect();
        mock.wait_idle(Duration::from_secs(2));
        mock.clear_events();
        now += UPDATE_INTERVAL;
        presence.publish(true, now, forest());
        let attempts = &presence.worker.as_ref().unwrap().attempts;
        assert!(!attempts.recv_timeout(Duration::from_secs(2)).unwrap());
        assert_eq!(mock.handshake_count(), handshakes);
        now += UPDATE_INTERVAL;
        presence.publish(true, now, forest());
        mock.wait_handshake(handshakes + 1, Duration::from_secs(2));
        let again = mock.wait_activity(0, Duration::from_secs(2));
        assert_eq!(again, original);

        drop(presence);
        mock.wait_cleared(Duration::from_secs(2));
        mock.wait_closed(Duration::from_secs(2));

        drop(mock);
        let restarted = MockDiscord::start(dir.clone(), Duration::ZERO);
        let mut presence = Presence::default();
        now = Instant::now();
        presence.publish(true, now, forest());
        let before_restart = restarted.wait_activity(0, Duration::from_secs(2));
        let attempts = &presence.worker.as_ref().unwrap().attempts;
        assert!(attempts.recv_timeout(Duration::from_secs(2)).unwrap());
        drop(restarted);
        now += UPDATE_INTERVAL;
        presence.publish(true, now, forest());
        let attempts = &presence.worker.as_ref().unwrap().attempts;
        assert!(!attempts.recv_timeout(Duration::from_secs(2)).unwrap());
        let restarted = MockDiscord::start(dir.clone(), Duration::from_millis(200));
        let started = Instant::now();
        now += UPDATE_INTERVAL;
        presence.publish(true, now, forest());
        assert!(
            started.elapsed() < Duration::from_millis(50),
            "slow Discord handshake must stay off the caller thread"
        );
        restarted.wait_handshake(1, Duration::from_secs(2));
        assert_eq!(
            restarted.wait_activity(0, Duration::from_secs(2)),
            before_restart
        );
        presence.publish(false, now, Scene::Menu);
        restarted.wait_cleared(Duration::from_secs(2));
        restarted.wait_closed(Duration::from_secs(2));
        drop(restarted);

        let mut presence = Presence::default();
        let started = Instant::now();
        presence.publish(true, Instant::now(), Scene::Menu);
        assert!(
            started.elapsed() < Duration::from_millis(50),
            "missing Discord must not stall the caller"
        );
        assert!(
            !presence
                .worker
                .as_ref()
                .unwrap()
                .attempts
                .recv_timeout(Duration::from_secs(2))
                .unwrap()
        );
        assert!(!dir.join("discord-ipc-0").exists());
        let late = MockDiscord::start(dir.clone(), Duration::ZERO);
        let sim = Sim::new(bta_world::World::new(
            123456789,
            bta_world::WorldType::Empty,
        ))
        .unwrap();
        let now = Instant::now() + UPDATE_INTERVAL;
        presence.update(true, now, Some(&sim), false);
        let playing = late.wait_activity(0, Duration::from_secs(2));
        assert_eq!(playing["details"], "Singleplayer");
        assert!(!playing.to_string().contains("123456789"));
        presence.update(true, now + UPDATE_INTERVAL, Some(&sim), true);
        assert_eq!(
            late.wait_activity(1, Duration::from_secs(2))["details"],
            "Singleplayer (paused)"
        );
        presence.update(true, now + UPDATE_INTERVAL * 2, None, false);
        let menu = late.wait_activity(2, Duration::from_secs(2));
        assert_eq!(
            menu,
            json!({"state":"In the main menu","assets":{"large_image":"bta-logo"},"timestamps":playing["timestamps"]})
        );
        presence.publish(false, Instant::now(), Scene::Menu);
        late.wait_cleared(Duration::from_secs(2));
        drop(late);

        // Hold READY until after disable. Neither the in-flight nor the
        // queued world may be sent when the handshake eventually completes.
        let listener = std::os::unix::net::UnixListener::bind(dir.join("discord-ipc-0")).unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut presence = Presence::default();
        presence.publish(true, now, forest());
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(5))
                }
                Err(e) => panic!("waiting for handshake: {e}"),
            }
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        assert_eq!(read_packet(&mut stream).unwrap().1["client_id"], CLIENT_ID);
        presence.publish(true, now + UPDATE_INTERVAL, forest());
        let started = Instant::now();
        presence.publish(false, now, Scene::Menu);
        assert!(started.elapsed() < Duration::from_millis(50));
        write_packet(
            &mut stream,
            1,
            &json!({"cmd":"DISPATCH","evt":"READY","data":{}}),
        )
        .unwrap();
        let (op, clear) = read_packet(&mut stream).unwrap();
        assert_eq!(op, 1);
        assert_eq!(clear.pointer("/args/activity"), Some(&Value::Null));
        assert_eq!(read_packet(&mut stream).unwrap().0, 2);
    }

    #[cfg(unix)]
    struct MockDiscord {
        events: Arc<Mutex<Vec<Value>>>,
        stop: Arc<AtomicBool>,
        clients: Arc<AtomicUsize>,
        handshakes: Arc<AtomicUsize>,
        live: Arc<Mutex<Option<std::os::unix::net::UnixStream>>>,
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
            let clients = Arc::new(AtomicUsize::new(0));
            let handshakes = Arc::new(AtomicUsize::new(0));
            let live = Arc::new(Mutex::new(None));
            let thread = {
                let events = Arc::clone(&events);
                let stop = Arc::clone(&stop);
                let clients = Arc::clone(&clients);
                let handshakes = Arc::clone(&handshakes);
                let live = Arc::clone(&live);
                thread::spawn(move || {
                    while !stop.load(Ordering::SeqCst) {
                        match listener.accept() {
                            Ok((stream, _)) => {
                                clients.fetch_add(1, Ordering::SeqCst);
                                *live.lock().unwrap() = stream.try_clone().ok();
                                handle_client(stream, &events, &stop, &handshakes, handshake_delay);
                                *live.lock().unwrap() = None;
                                clients.fetch_sub(1, Ordering::SeqCst);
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
                clients,
                handshakes,
                live,
                thread: Some(thread),
                path,
            }
        }

        fn wait_activity(&self, previous: usize, timeout: Duration) -> Value {
            self.wait(timeout, "Discord activity", |events| {
                let found: Vec<_> = events
                    .iter()
                    .filter_map(|event| {
                        event
                            .pointer("/payload/args/activity")
                            .filter(|activity| !activity.is_null())
                            .cloned()
                    })
                    .collect();
                (found.len() > previous).then(|| found.last().cloned().unwrap())
            })
        }

        fn wait_cleared(&self, timeout: Duration) {
            self.wait(timeout, "SET_ACTIVITY clear", |events| {
                events
                    .iter()
                    .any(|event| {
                        event.pointer("/payload/cmd") == Some(&json!("SET_ACTIVITY"))
                            && event
                                .pointer("/payload/args/activity")
                                .is_some_and(Value::is_null)
                    })
                    .then_some(())
            });
        }

        fn wait_closed(&self, timeout: Duration) {
            self.wait(timeout, "IPC close", |events| {
                events
                    .iter()
                    .any(|event| event.get("op") == Some(&json!(2)))
                    .then_some(())
            });
        }

        fn wait_handshake(&self, count: usize, timeout: Duration) {
            let start = Instant::now();
            while self.handshake_count() < count {
                if start.elapsed() > timeout {
                    panic!(
                        "timed out waiting for handshake {count}: {}",
                        self.handshake_count()
                    );
                }
                thread::sleep(Duration::from_millis(10));
            }
        }

        fn wait_idle(&self, timeout: Duration) {
            let start = Instant::now();
            while self.clients.load(Ordering::SeqCst) != 0 {
                if start.elapsed() > timeout {
                    panic!("timed out waiting for Discord socket shutdown");
                }
                thread::sleep(Duration::from_millis(10));
            }
        }

        fn wait<T>(
            &self,
            timeout: Duration,
            what: &str,
            mut find: impl FnMut(&[Value]) -> Option<T>,
        ) -> T {
            let start = Instant::now();
            loop {
                if let Some(value) = find(&self.events.lock().unwrap()) {
                    return value;
                }
                if start.elapsed() > timeout {
                    panic!("timed out waiting for {what}: {:?}", self.events);
                }
                thread::sleep(Duration::from_millis(10));
            }
        }

        fn activity_count(&self) -> usize {
            self.events
                .lock()
                .unwrap()
                .iter()
                .filter(|event| {
                    event
                        .pointer("/payload/args/activity")
                        .is_some_and(|activity| !activity.is_null())
                })
                .count()
        }

        fn handshake_count(&self) -> usize {
            self.handshakes.load(Ordering::SeqCst)
        }

        fn clear_events(&self) {
            self.events.lock().unwrap().clear();
        }

        fn disconnect(&self) {
            if let Some(stream) = self.live.lock().unwrap().take() {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
        }
    }

    #[cfg(unix)]
    impl Drop for MockDiscord {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            self.disconnect();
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
        handshakes: &AtomicUsize,
        handshake_delay: Duration,
    ) {
        let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
        let mut handshake = true;
        while !stop.load(Ordering::SeqCst) {
            match read_packet(&mut stream) {
                Ok((op, value)) => {
                    if handshake {
                        thread::sleep(handshake_delay);
                        handshake = false;
                        handshakes.fetch_add(1, Ordering::SeqCst);
                        let _ = write_packet(
                            &mut stream,
                            1,
                            &json!({"cmd":"DISPATCH","evt":"READY","data":{}}),
                        );
                    } else {
                        events
                            .lock()
                            .unwrap()
                            .push(json!({"op": op, "payload": value.clone()}));
                        if op != 2 {
                            let _ = write_packet(&mut stream, 1, &value);
                        }
                    }
                    if op == 2 {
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
