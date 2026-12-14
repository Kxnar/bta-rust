use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Cursor},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::Sender,
};

use super::Event;

const CLIENT: &str =
    "libraries/net/betterthanadventure/bta-client/v8.0.1/bta-client-v8.0.1-client.jar";
const SHA: &str = "389f042bfd5c02f2bb282303a679a2371e6d6d8c80c6d7afec0a9f48c749b982";
const GAME: &[u8] = include_bytes!(env!("GAME_ZIP"));

pub(super) fn home() -> Result<PathBuf> {
    let dir = dirs::data_local_dir()
        .context("LocalAppData")?
        .join("BTA Rust");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn valid(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash).is_ok() && format!("{:x}", hash.finalize()) == SHA
}

fn find_client(home: &Path) -> Option<PathBuf> {
    let saved = fs::read_to_string(home.join("client.txt"))
        .ok()
        .map(PathBuf::from);
    let prism = dirs::data_dir().map(|p| p.join("PrismLauncher").join(CLIENT));
    let download = dirs::download_dir().map(|p| p.join("bta-client-v8.0.1-client.jar"));
    [saved, prism, download]
        .into_iter()
        .flatten()
        .find(|path| valid(path))
}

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

fn game(dir: &Path, home: &Path) -> Result<Command> {
    let mut command = Command::new(dir.join("bta-rust.exe"));
    let log = File::create(home.join("game.log"))?;
    command
        .current_dir(home)
        .creation_flags(0x0800_0000)
        .env("JAVA_HOME", dir.join("runtime"))
        .env("XDG_CACHE_HOME", home.join("cache"))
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
    let source = if let Some(path) = selected {
        if !valid(&path) {
            events.send(Event::Missing(
                "That isn’t the BTA 8.0.1 client. Choose another file.",
            ))?;
            return Ok(());
        }
        fs::write(root.join("client.txt"), path.to_string_lossy().as_bytes())?;
        path
    } else if let Some(path) = find_client(&root) {
        path
    } else {
        events.send(Event::Missing(
            "Install BTA 8.0.1 in Prism Launcher, then click Play again.",
        ))?;
        return Ok(());
    };
    let dir = unpack(&root, GAME)?;
    events.send(Event::Status("Getting ready…"))?;
    let prepared = game(&dir, &root)?
        .arg("prepare")
        .arg("--source")
        .arg(source)
        .status()?;
    if !prepared.success() {
        events.send(Event::Problem(
            "Setup couldn’t finish. Check your free space and try again.",
        ))?;
        return Ok(());
    }
    let mut child = game(&dir, &root)?.arg("play").spawn()?;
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
        assert!(unpack(root.path(), b"broken").is_err());
        assert!(!root.path().join("last-build").exists());
    }
}
