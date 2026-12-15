//! Persistent diagnostics for interactive sessions. Keep disk I/O off the render
//! thread and keep the console's RUST_LOG filter independent of the files.

use crossbeam_channel::{Sender, bounded};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
};
use tracing::Level;
use tracing_subscriber::{EnvFilter, filter::Targets, fmt, prelude::*};

// The CLI and the original panic hook already print these to stderr.
pub(crate) const STDERR: &str = "bta_rust::stderr";
const MAX_BYTES: u64 = 8 * 1024 * 1024;

struct LogFile {
    path: PathBuf,
    file: File,
    bytes: u64,
}

impl LogFile {
    fn open(path: PathBuf) -> io::Result<Self> {
        if path.metadata().is_ok_and(|m| m.len() > 0) {
            fs::rename(&path, path.with_extension("previous.log"))?;
        }
        let file = File::create(&path)?;
        Ok(Self {
            path,
            file,
            bytes: 0,
        })
    }

    fn append(&mut self, line: &[u8]) -> io::Result<()> {
        if self.bytes > 0 && self.bytes + line.len() as u64 > MAX_BYTES {
            *self = Self::open(self.path.clone())?;
        }
        self.file.write_all(line)?;
        self.bytes += line.len() as u64;
        Ok(())
    }
}

enum Message {
    Line { fps: bool, bytes: Vec<u8> },
    Stop,
}

#[derive(Clone)]
struct Queue {
    tx: Sender<Message>,
    dropped: Arc<AtomicUsize>,
}

struct Writer<'a>(&'a Queue, bool);

impl<'a> fmt::MakeWriter<'a> for Queue {
    type Writer = Writer<'a>;

    fn make_writer(&'a self) -> Writer<'a> {
        Writer(self, false)
    }

    fn make_writer_for(&'a self, meta: &tracing::Metadata<'_>) -> Writer<'a> {
        Writer(self, meta.target() == "fps")
    }
}

impl Write for Writer<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let line = Message::Line {
            fps: self.1,
            bytes: buf.to_vec(),
        };
        if self.0.tx.try_send(line).is_err() {
            self.0.dropped.fetch_add(1, Ordering::Relaxed);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(crate) struct Guard {
    queue: Queue,
    worker: Option<JoinHandle<()>>,
}

impl Guard {
    fn start(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        // Another process may still be playing. Never rotate its active files.
        let lock = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("session.lock"))?;
        lock.try_lock()?;
        let mut debug = LogFile::open(dir.join("debug.log"))?;
        let mut fps = LogFile::open(dir.join("fps.log"))?;
        let (tx, rx) = bounded(1024);
        let dropped = Arc::new(AtomicUsize::new(0));
        let queue = Queue {
            tx,
            dropped: dropped.clone(),
        };
        let worker = thread::Builder::new()
            .name("bta-log".into())
            .spawn(move || {
                let _lock = lock;
                while let Ok(message) = rx.recv() {
                    let lost = dropped.swap(0, Ordering::Relaxed);
                    if lost > 0 {
                        let _ =
                            debug.append(format!("WARN dropped {lost} log records\n").as_bytes());
                    }
                    let Message::Line { fps: is_fps, bytes } = message else {
                        break;
                    };
                    let file = if is_fps { &mut fps } else { &mut debug };
                    if let Err(e) = file.append(&bytes) {
                        eprintln!("BTA log write failed: {e}");
                        break;
                    }
                }
            })?;
        Ok(Self {
            queue,
            worker: Some(worker),
        })
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        // The global subscriber holds another sender for the process lifetime.
        let _ = self.queue.tx.send(Message::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub(crate) fn init(windowed: bool) -> Option<Guard> {
    let guard = windowed
        .then(|| {
            Guard::start(&crate::config::data_dir().join("logs"))
                .map_err(|e| eprintln!("BTA session logs unavailable: {e}"))
                .ok()
        })
        .flatten();
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn"));
    subscriber(guard.as_ref(), filter).init();
    if guard.is_some() {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic| {
            tracing::error!(target: STDERR, "{panic}");
            previous(panic);
        }));
        tracing::info!(
            version = env!("CARGO_PKG_VERSION"),
            os = std::env::consts::OS,
            arch = std::env::consts::ARCH,
            debug_build = cfg!(debug_assertions),
            pid = std::process::id(),
            "client started"
        );
    }
    guard
}

fn subscriber(
    guard: Option<&Guard>,
    filter: EnvFilter,
) -> impl tracing::Subscriber + Send + Sync + 'static {
    let files = guard.map(|guard| {
        fmt::layer()
            .with_ansi(false)
            .with_thread_names(true)
            .with_writer(guard.queue.clone())
            .with_filter(
                Targets::new()
                    .with_default(Level::WARN)
                    .with_target("bta_", Level::DEBUG)
                    .with_target("fps", Level::INFO),
            )
    });
    let console = fmt::layer()
        .with_writer(crate::gui::ConsoleWriter::default)
        .with_filter(filter)
        .with_filter(tracing_subscriber::filter::filter_fn(|m| {
            m.target() != STDERR
        }));
    tracing_subscriber::registry().with(console).with(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_routing_shutdown_and_rotation() -> anyhow::Result<()> {
        let temp = crate::scenario::TempDir::new("logs")?;
        let dir = temp.path();
        let guard = Guard::start(dir)?;
        assert!(Guard::start(dir).is_err());
        let sub = subscriber(Some(&guard), EnvFilter::new("off"));
        tracing::subscriber::with_default(sub, || {
            tracing::debug!("game diagnostic");
            tracing::info!(target: "fps", "frame sample");
            tracing::warn!(target: "driver", "driver warning");
            tracing::info!(target: "driver", "ignored");
        });
        drop(guard);
        let debug = fs::read_to_string(dir.join("debug.log"))?;
        let fps = fs::read_to_string(dir.join("fps.log"))?;
        assert!(debug.contains("game diagnostic") && debug.contains("driver warning"));
        assert!(!debug.contains("frame sample") && !debug.contains("ignored"));
        assert!(fps.contains("frame sample") && fps.lines().count() == 1);
        assert!(!debug.contains('\x1b') && !fps.contains('\x1b'));
        drop(Guard::start(dir)?);
        assert_eq!(fs::read_to_string(dir.join("debug.previous.log"))?, debug);
        assert_eq!(fs::read_to_string(dir.join("fps.previous.log"))?, fps);
        let mut file = LogFile::open(dir.join("debug.log"))?;
        file.append(b"old")?;
        file.bytes = MAX_BYTES;
        file.append(b"new")?;
        assert_eq!(fs::read(dir.join("debug.previous.log"))?, b"old");
        assert_eq!(fs::read(dir.join("debug.log"))?, b"new");
        Ok(())
    }
}
