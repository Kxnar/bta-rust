use super::Event;
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    process::Command,
    sync::mpsc::Sender,
    time::Duration,
};

pub(super) const DOWNLOAD: &str =
    "https://github.com/Kxnar/bta-rust/releases/latest/download/BTA-Rust-Launcher.exe";
const API: &str = "https://api.github.com/repos/Kxnar/bta-rust/releases/latest";
const MAX: u64 = 256 * 1024 * 1024;

#[derive(Clone)]
pub(super) struct Release {
    number: u64,
    bytes: u64,
    sha: String,
}

pub(super) fn current() -> u64 {
    option_env!("BTA_BUILD")
        .unwrap_or("0")
        .parse()
        .expect("numeric build")
}

fn parse(data: &Value, installed: u64) -> Result<Option<Release>> {
    let number = data["tag_name"]
        .as_str()
        .and_then(|s| s.strip_prefix("windows-"))
        .context("unexpected release tag")?
        .parse::<u64>()?;
    if number <= installed {
        return Ok(None);
    }
    let asset = data["assets"]
        .as_array()
        .context("missing assets")?
        .iter()
        .find(|a| a["name"] == "BTA-Rust-Launcher.exe")
        .context("missing Windows build")?;
    let bytes = asset["size"]
        .as_u64()
        .filter(|s| (1..=MAX).contains(s))
        .context("invalid size")?;
    let sha = asset["digest"]
        .as_str()
        .and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .context("missing SHA-256")?;
    Ok(Some(Release {
        number,
        bytes,
        sha: sha.to_ascii_lowercase(),
    }))
}

fn agent(seconds: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(seconds)))
        .user_agent("BTA-Rust-Launcher")
        .build()
        .into()
}

pub(super) fn check() -> Result<Option<Release>> {
    let mut response = match agent(10).get(API).call() {
        Err(ureq::Error::StatusCode(404)) if current() == 0 => return Ok(None),
        result => result?,
    };
    let body = response
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_to_vec()?;
    parse(&serde_json::from_slice(&body)?, current())
}

fn receive(
    mut src: impl Read,
    mut dst: impl Write,
    release: &Release,
    progress: impl Fn(u64),
) -> Result<()> {
    let mut hash = Sha256::new();
    let mut buf = [0; 65536];
    let mut total = 0;
    let mut percent = 0;
    loop {
        let n = src.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        ensure!(total <= release.bytes, "oversized download");
        dst.write_all(&buf[..n])?;
        hash.update(&buf[..n]);
        if total * 100 / release.bytes > percent {
            percent = total * 100 / release.bytes;
            progress(percent);
        }
    }
    ensure!(
        total == release.bytes && format!("{:x}", hash.finalize()) == release.sha,
        "incomplete or corrupt download"
    );
    Ok(())
}

pub(super) fn install(release: Release, events: &Sender<Event>) -> Result<()> {
    // Pin the version as well as the digest. "Latest" may change mid-download.
    let url = format!(
        "https://github.com/Kxnar/bta-rust/releases/download/windows-{}/BTA-Rust-Launcher.exe",
        release.number
    );
    let mut response = agent(300).get(url).call()?;
    let exe = std::env::current_exe()?;
    let mut staged = tempfile::NamedTempFile::new_in(exe.parent().context("executable folder")?)?;
    receive(
        response.body_mut().as_reader(),
        &mut staged,
        &release,
        |n| {
            let _ = events.send(Event::Progress(n));
        },
    )?;
    staged.as_file().sync_all()?;
    let staged = staged.into_temp_path();
    self_replace::self_replace(&staged)?;
    Command::new(exe).spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_take_newer_complete_windows_releases() {
        let mut data = serde_json::json!({"tag_name":"windows-10","assets":[{
            "name":"BTA-Rust-Launcher.exe","size":3,"digest":format!("sha256:{:x}",Sha256::digest(b"abc"))
        }]});
        for n in [10, 11] {
            assert!(parse(&data, n).unwrap().is_none());
        }
        let rel = parse(&data, 9).unwrap().unwrap();
        for bytes in [b"xx".as_slice(), b"xyz", b"abcd"] {
            assert!(receive(bytes, Vec::new(), &rel, |_| {}).is_err());
        }
        let mut dst = Vec::new();
        receive(&b"abc"[..], &mut dst, &rel, |_| {}).unwrap();
        assert_eq!(dst, b"abc");
        data["assets"][0]["digest"] = Value::Null;
        assert!(parse(&data, 0).is_err());
        data["tag_name"] = "windows-../".into();
        assert!(parse(&data, 0).is_err());
    }
}
