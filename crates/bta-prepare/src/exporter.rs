//! Compiles and runs the bundled headless Java exporter against the user's BTA JAR.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

/// Java 17 source, embedded so the Rust binary is self-contained.
pub(crate) const EXPORTER_SOURCE: &str = include_str!("../java/BtaExporter.java");
const EXPORTER_CLASS: &str = "BtaExporter";
const EXPORT_TIMEOUT: Duration = Duration::from_secs(15 * 60);

// Child JVMs would otherwise open a console over the graphical Windows launcher.
fn java_command(program: &Path) -> Command {
    let command = Command::new(program);
    #[cfg(windows)]
    let command = {
        use std::os::windows::process::CommandExt;
        let mut hidden = command;
        hidden.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        hidden
    };
    command
}

#[derive(Debug, Clone)]
pub struct JavaTools {
    pub(crate) java: PathBuf,
    pub(crate) javac: PathBuf,
}

/// Locate `java`/`javac`: `$JAVA_HOME/bin` first, then `$PATH`.
pub fn find_java() -> Result<JavaTools> {
    let from_home = std::env::var_os("JAVA_HOME").map(|h| PathBuf::from(h).join("bin"));
    let find = |name: &str| -> Option<PathBuf> {
        let executable = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        if let Some(b) = &from_home {
            let p = b.join(&executable);
            if p.is_file() {
                return Some(p);
            }
        }
        std::env::split_paths(&std::env::var_os("PATH")?)
            .map(|d| d.join(&executable))
            .find(|p| p.is_file())
    };
    match (find("java"), find("javac")) {
        (Some(java), Some(javac)) => Ok(JavaTools { java, javac }),
        _ => bail!(
            "a Java 17+ JDK (java + javac) is required to export BTA registries; set JAVA_HOME or add it to PATH"
        ),
    }
}

/// Launch the separate Swing seed viewer used by the Java Debug menu.
pub fn launch_seed_viewer(
    manifest: &bta_core::registry::PreparedManifest,
    data_dir: &Path,
) -> Result<()> {
    let cp = prepared_classpath(manifest, &crate::DiscoveryConfig::default())?;
    std::fs::create_dir_all(data_dir)?;
    let mut child = java_command(&find_java()?.java)
        .args(["-cp"])
        .arg(cp)
        .args(["org.useless.seedviewer.SeedViewerMain", "-main", "false"])
        .current_dir(data_dir)
        .stdin(Stdio::null())
        .spawn()
        .context("launching BTA Seed Viewer")?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Generate one gallery with the prepared BTA client. Java logs and the
/// temporary save stay inside `work_dir` until the caller publishes the save.
pub fn generate_debug_gallery(
    manifest: &bta_core::registry::PreparedManifest,
    discovery: &crate::DiscoveryConfig,
    work_dir: &Path,
    name: &str,
    seed: i64,
) -> Result<PathBuf> {
    let cp = prepared_classpath(manifest, discovery)?;
    let work_dir = work_dir.canonicalize()?;
    let source = work_dir.join("BtaDebugWorld.java");
    let saves = work_dir.join("saves");
    std::fs::write(&source, include_str!("../java/BtaDebugWorld.java"))?;
    let output = java_command(&find_java()?.java)
        .arg("-Djava.awt.headless=true")
        .arg("-cp")
        .arg(cp)
        .arg(&source)
        .arg(&saves)
        .arg(name)
        .arg(seed.to_string())
        .current_dir(work_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .output()
        .context("running BTA Debug Gallery generator")?;
    let save = saves.join(name);
    anyhow::ensure!(
        output.status.success() && save.join("level.dat").is_file(),
        "BTA Debug Gallery generation failed ({}): {}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(save)
}

fn prepared_classpath(
    manifest: &bta_core::registry::PreparedManifest,
    config: &crate::DiscoveryConfig,
) -> Result<std::ffi::OsString> {
    let jar = Path::new(&manifest.jar_path);
    anyhow::ensure!(
        super::sha256_file(jar).context("reading the prepared BTA client JAR")?
            == manifest.jar_sha256,
        "the prepared BTA client JAR has changed"
    );
    let discovery = crate::discover(config)?;
    let libraries = match discovery
        .candidates
        .iter()
        .find(|source| source.path == jar)
    {
        Some(source) => source.exporter_classpath(jar, config.prism_root.as_deref())?,
        None => vec![],
    };
    Ok(classpath(jar, &libraries, None))
}

fn classpath(jar: &Path, extra: &[PathBuf], classes: Option<&Path>) -> std::ffi::OsString {
    let mut parts: Vec<PathBuf> = vec![jar.to_path_buf()];
    parts.extend(extra.iter().cloned());
    if let Some(c) = classes {
        parts.push(c.to_path_buf());
    }
    std::env::join_paths(parts).unwrap_or_default()
}

/// Compile the exporter into `<build_root>/<key>/classes` (reused when the source and
/// JAR are unchanged) and return the classes directory.
pub(crate) fn compile(
    tools: &JavaTools,
    jar: &Path,
    jar_sha256: &str,
    extra_cp: &[PathBuf],
    build_root: &Path,
) -> Result<PathBuf> {
    let mut h = Sha256::new();
    h.update(EXPORTER_SOURCE.as_bytes());
    h.update(jar_sha256.as_bytes());
    let key = hex(&h.finalize())[..16].to_string();
    let dir = build_root.join(key);
    let classes = dir.join("classes");
    let done = dir.join("compiled.ok");
    if done.is_file() && classes.join(format!("{EXPORTER_CLASS}.class")).is_file() {
        return Ok(classes);
    }
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&classes)?;
    let src = dir.join(format!("{EXPORTER_CLASS}.java"));
    std::fs::write(&src, EXPORTER_SOURCE)?;
    let out = java_command(&tools.javac)
        .args(["-nowarn", "-encoding", "UTF-8", "-cp"])
        .arg(classpath(jar, extra_cp, None))
        .arg("-d")
        .arg(&classes)
        .arg(&src)
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("running {}", tools.javac.display()))?;
    if !out.status.success() {
        bail!(
            "javac failed for BtaExporter.java:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    std::fs::write(&done, b"ok")?;
    Ok(classes)
}

/// Run the exporter headlessly; writes `RegistryBundle` JSON to `out_json`.
/// `work_dir` holds the throwaway game directory and logs.
pub(crate) fn run(
    tools: &JavaTools,
    jar: &Path,
    extra_cp: &[PathBuf],
    classes: &Path,
    work_dir: &Path,
    out_json: &Path,
) -> Result<Duration> {
    let t0 = Instant::now();
    let game_dir = work_dir.join("exporter-game");
    let _ = std::fs::remove_dir_all(&game_dir);
    std::fs::create_dir_all(&game_dir)?;
    let log_path = work_dir.join("exporter.log");
    let log = std::fs::File::create(&log_path)?;
    let mut child = java_command(&tools.java)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .arg("-Djava.awt.headless=true")
        .arg("-Xss4m")
        .arg("-cp")
        .arg(classpath(jar, extra_cp, Some(classes)))
        .arg(EXPORTER_CLASS)
        .arg(&game_dir)
        .arg(out_json)
        .current_dir(&game_dir)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .spawn()
        .with_context(|| format!("running {}", tools.java.display()))?;
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        if t0.elapsed() > EXPORT_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            bail!(
                "BtaExporter timed out after {:?}; see {}",
                EXPORT_TIMEOUT,
                log_path.display()
            );
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let _ = std::fs::remove_dir_all(&game_dir);
    if !status.success() || !out_json.is_file() {
        let log = std::fs::read_to_string(&log_path).unwrap_or_default();
        let tail: Vec<&str> = log
            .lines()
            .rev()
            .take(40)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        bail!(
            "BtaExporter failed ({status}); last log lines:\n{}",
            tail.join("\n")
        );
    }
    Ok(t0.elapsed())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}
