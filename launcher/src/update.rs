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

#[cfg(windows)]
const ASSET: &str = "BTA-Rust-Launcher.exe";
#[cfg(target_os = "linux")]
const ASSET: &str = "BTA-Rust-Launcher.AppImage";
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const ASSET: &str = "BTA-Rust-Launcher-macOS-arm64.zip";
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
const ASSET: &str = "BTA-Rust-Launcher-macOS-x86_64.zip";
pub(super) fn download() -> String {
    format!("https://github.com/Kxnar/bta-rust/releases/latest/download/{ASSET}")
}
const API: &str = "https://api.github.com/repos/Kxnar/bta-rust/releases/latest";
const MAX: u64 = 256 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Version {
    major: u64,
    minor: u64,
    patch: u64,
    beta: u64,
}

impl Version {
    fn parse_str(raw: &str) -> Option<Self> {
        let (base, beta) = raw.split_once("-b")?;
        let mut parts = base.split('.');
        let major = parse_uint(parts.next()?)?;
        let minor = parse_uint(parts.next()?)?;
        let patch = parse_uint(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        let beta = parse_uint(beta)?;
        (beta >= 1).then_some(Self {
            major,
            minor,
            patch,
            beta,
        })
    }

    fn parse_tag(tag: &str) -> Option<Self> {
        Self::parse_str(tag.strip_prefix('v')?)
    }

    fn tag(self) -> String {
        format!(
            "v{}.{}.{}-b{}",
            self.major, self.minor, self.patch, self.beta
        )
    }
}

fn parse_uint(s: &str) -> Option<u64> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

#[derive(Clone)]
pub(super) struct Release {
    tag: String,
    bytes: u64,
    sha: String,
}

#[cfg(test)]
pub(super) fn test_release() -> Release {
    Release {
        tag: "v8.0.1-b12".into(),
        bytes: 1,
        sha: "0".repeat(64),
    }
}

fn current() -> Version {
    Version::parse_str(env!("CARGO_PKG_VERSION")).expect("valid X.Y.Z-bN package version")
}

fn parse(data: &Value, installed: Version) -> Result<Option<Release>> {
    let raw_tag = data["tag_name"]
        .as_str()
        .context("unexpected release tag")?;
    let version = Version::parse_tag(raw_tag).context("unexpected release tag")?;
    if version <= installed {
        return Ok(None);
    }
    let asset = data["assets"]
        .as_array()
        .context("missing assets")?
        .iter()
        .find(|a| a["name"] == ASSET)
        .context("missing platform build")?;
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
        tag: version.tag(),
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
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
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
        "https://github.com/Kxnar/bta-rust/releases/download/{}/{ASSET}",
        release.tag
    );
    let mut response = agent(300).get(url).call()?;
    #[cfg(windows)]
    let exe = std::env::current_exe()?;
    #[cfg(target_os = "linux")]
    let exe = super::linux::appimage()?;
    #[cfg(target_os = "macos")]
    let folder = dirs::download_dir().context("Downloads folder")?;
    #[cfg(not(target_os = "macos"))]
    let folder = exe.parent().context("executable folder")?;
    let mut staged = tempfile::NamedTempFile::new_in(folder)?;
    receive(
        response.body_mut().as_reader(),
        &mut staged,
        &release,
        |n| {
            let _ = events.send(Event::Progress(n));
        },
    )?;
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        staged
            .as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o755))?;
    }
    staged.as_file().sync_all()?;
    let staged = staged.into_temp_path();
    #[cfg(windows)]
    self_replace::self_replace(&staged)?;
    // Replace the outer AppImage atomically, never its read-only mounted AppRun.
    #[cfg(target_os = "linux")]
    staged.persist(&exe)?;
    #[cfg(not(target_os = "macos"))]
    Command::new(exe).spawn()?;
    // Finder may run a quarantined app from a read-only translocated path.
    #[cfg(target_os = "macos")]
    {
        let archive = staged.with_file_name(format!("{}-{ASSET}", release.tag));
        staged.persist_noclobber(&archive)?;
        ensure!(
            Command::new("/usr/bin/open")
                .arg("-R")
                .arg(archive)
                .status()?
                .success(),
            "open Finder"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_take_newer_complete_platform_releases() {
        let mut data = serde_json::json!({"tag_name":"v8.0.1-b3","assets":[{
            "name":ASSET,"size":3,"digest":format!("sha256:{:x}",Sha256::digest(b"abc"))
        }]});
        for v in ["8.0.1-b3", "8.0.1-b4", "8.0.2-b1"] {
            assert!(
                parse(&data, Version::parse_str(v).unwrap())
                    .unwrap()
                    .is_none()
            );
        }
        let rel = parse(&data, Version::parse_str("8.0.1-b2").unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(rel.tag, "v8.0.1-b3");
        for bytes in [b"xx".as_slice(), b"xyz", b"abcd"] {
            assert!(receive(bytes, Vec::new(), &rel, |_| {}).is_err());
        }
        let mut dst = Vec::new();
        receive(&b"abc"[..], &mut dst, &rel, |_| {}).unwrap();
        assert_eq!(dst, b"abc");
        data["assets"][0]["name"] = "other-platform".into();
        assert!(parse(&data, Version::parse_str("8.0.1-b1").unwrap()).is_err());
        data["assets"][0]["name"] = ASSET.into();
        data["assets"][0]["digest"] = Value::Null;
        assert!(parse(&data, Version::parse_str("8.0.1-b1").unwrap()).is_err());
        for bad in ["v8.0.1-b0", "v8.0.1-b../", "windows-10", "8.0.1-b3"] {
            data["tag_name"] = bad.into();
            assert!(parse(&data, Version::parse_str("8.0.1-b1").unwrap()).is_err());
        }
    }
}
