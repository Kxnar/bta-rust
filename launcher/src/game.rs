use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::Sender,
};

use super::{Event, prism};

#[cfg(windows)]
use std::{io::Cursor, os::windows::process::CommandExt};

// The MultiMC pack ships the same 8.0.1 classes without bundled libraries.
const JARMOD_SHA: &str = "66d1c754ce8521ad4631ef4a22f3c91373ea89cb03517da6779ce86a30d10eec";
const SHA: &str = "389f042bfd5c02f2bb282303a679a2371e6d6d8c80c6d7afec0a9f48c749b982";
#[cfg(windows)]
const GAME: &[u8] = include_bytes!(env!("GAME_ZIP"));

pub(super) fn home() -> Result<PathBuf> {
    let dir = dirs::data_local_dir()
        .context("user data folder")?
        .join("BTA Rust");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn valid(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut hash = Sha256::new();
    if io::copy(&mut file, &mut hash).is_err() {
        return false;
    }
    let digest = format!("{:x}", hash.finalize());
    digest == SHA || (digest == JARMOD_SHA && path.ends_with("jarmods/bta.jar"))
}

#[cfg(windows)]
fn unpack(home: &Path, payload: &[u8]) -> Result<PathBuf> {
    let key = format!("{:x}", Sha256::digest(payload));
    let builds = home.join("versions");
    fs::create_dir_all(&builds)?;
    let dir = builds.join(&key[..20]);
    if dir.join("bta-rust.exe").is_file() && dir.join("runtime/bin/javac.exe").is_file() {
        return Ok(dir);
    }
    let stage = tempfile::tempdir_in(&builds)?;
    let mut archive = zip::ZipArchive::new(Cursor::new(payload))?;
    archive.extract(stage.path())?;
    for file in [
        "bta-rust.exe",
        "runtime/bin/java.exe",
        "runtime/bin/javac.exe",
    ] {
        ensure!(stage.path().join(file).is_file(), "missing {file}");
    }
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    fs::rename(stage.path(), &dir)?;
    // Only remove our own previous payloads. Worlds, settings and caches live elsewhere.
    let marker = home.join("last-build");
    if let Ok(old) = fs::read_to_string(&marker)
        && old.len() == 20
        && old.bytes().all(|b| b.is_ascii_hexdigit())
        && old != key[..20]
    {
        let _ = fs::remove_dir_all(builds.join(old));
    }
    fs::write(marker, &key[..20])?;
    Ok(dir)
}

fn runtime(dir: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    let dir = dir.join("../Resources");
    dir.join("runtime")
}

fn game(dir: &Path, home: &Path, source: &prism::Client) -> Result<Command> {
    let mut command = Command::new(dir.join(format!("bta-rust{}", std::env::consts::EXE_SUFFIX)));
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    let mut cache = home.join("cache");
    if let Some(root) = &source.root {
        command.env("BTA_PRISM_ROOT", root);
        // The prepared sounds and manifest depend on the installation, even
        // when two Prism folders contain byte-identical client JARs.
        if dirs::data_dir().map(|p| p.join("PrismLauncher")).as_ref() != Some(root) {
            let key = format!("{:x}", Sha256::digest(root.as_os_str().as_encoded_bytes()));
            cache.push(&key[..20]);
        }
    }
    let log = File::create(home.join("game.log"))?;
    command
        .current_dir(home)
        .env("JAVA_HOME", runtime(dir))
        .env("XDG_CACHE_HOME", cache)
        .stdin(Stdio::null())
        .stderr(log.try_clone()?)
        .stdout(log);
    Ok(command)
}

pub(super) fn play(selected: Option<PathBuf>, events: &Sender<Event>) -> Result<()> {
    let root = home()?;
    let lock = File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(root.join("play.lock"))?;
    if lock.try_lock().is_err() {
        events.send(Event::Problem("BTA Rust is already open."))?;
        return Ok(());
    }
    let Some(source) = prism::find(&root, selected.as_deref(), valid) else {
        events.send(Event::Missing(match selected {
            Some(p) if p.is_dir() => "BTA 8.0.1 wasn’t found there. Choose the Prism or MultiMC folder containing your instances.",
            Some(_) => "That isn’t the BTA 8.0.1 client. Choose another file.",
            None => "Can’t find BTA 8.0.1. Run it once in Prism Launcher or MultiMC, then choose your launcher folder.",
        }))?;
        return Ok(());
    };
    #[cfg(windows)]
    let dir = unpack(&root, GAME)?;
    // The AppImage and macOS bundle include the game beside the launcher.
    #[cfg(unix)]
    let dir = {
        let exe = std::env::current_exe()?;
        let dir = exe.parent().context("launcher directory")?;
        ensure!(dir.join("bta-rust").is_file(), "missing game");
        for file in ["bin/java", "bin/javac"] {
            ensure!(runtime(dir).join(file).is_file(), "missing {file}");
        }
        dir.to_owned()
    };
    events.send(Event::Status("Getting ready…"))?;
    let prepared = game(&dir, &root, &source)?
        .arg("prepare")
        .arg("--source")
        .arg(&source.jar)
        .status()?;
    if !prepared.success() {
        events.send(Event::Problem(
            "Setup couldn’t finish. Check your free space and try again.",
        ))?;
        return Ok(());
    }
    source.remember(&root)?;
    let mut child = game(&dir, &root, &source)?.arg("play").spawn()?;
    events.send(Event::Status("Playing"))?;
    if child.wait()?.success() {
        events.send(Event::Done)?;
    } else {
        events.send(Event::Problem(
            "The game closed unexpectedly. Check your graphics driver and try again.",
        ))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_wrong_client_and_incomplete_payload() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("bta.jar");
        fs::write(&file, b"untrusted").unwrap();
        assert!(!valid(&file));
        #[cfg(windows)]
        assert!(unpack(root.path(), b"broken").is_err());
        assert!(!root.path().join("last-build").exists());
    }
}
