//! XDG desktop launcher installation (`bta-rust install-desktop`).
//!
//! Every path is injectable through [`DesktopInstall`], and [`DesktopInstall::dry_run`]
//! reports the planned changes without writing, so tests never touch the user's real
//! `~/.local/share/applications` or `~/.local/bin`.

use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};

pub(crate) const DESKTOP_FILE_NAME: &str = "bta-rust.desktop";
pub(crate) const APP_NAME: &str = "Better than Adventure! (Rust)";
pub(crate) const BIN_NAME: &str = "bta-rust";

/// Quote an argument for a desktop entry `Exec` key (Desktop Entry Spec, "The Exec key").
pub(crate) fn quote_exec_arg(arg: &str) -> String {
    let reserved = |c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '"' | '\''
                    | '\\'
                    | '>'
                    | '<'
                    | '~'
                    | '|'
                    | '&'
                    | ';'
                    | '$'
                    | '*'
                    | '?'
                    | '#'
                    | '('
                    | ')'
                    | '`'
            )
    };
    if !arg.is_empty() && !arg.chars().any(reserved) {
        // A literal percent must be doubled even outside quotes.
        return arg.replace('%', "%%");
    }
    let mut out = String::from("\"");
    for c in arg.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '%' => out.push_str("%%"),
            _ => out.push(c),
        }
    }
    out.push('"');
    // The desktop file parser unescapes backslashes in string values once more.
    out.replace('\\', "\\\\")
}

/// Render the `.desktop` entry that launches `exec launcher`.
pub(crate) fn desktop_entry(exec: &Path) -> String {
    let exec = quote_exec_arg(&exec.to_string_lossy());
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.5\n\
         Name={APP_NAME}\n\
         GenericName=Sandbox Game\n\
         Comment=Native Rust client for Better than Adventure! 8.0.1 worlds\n\
         Exec={exec} launcher\n\
         Icon=applications-games\n\
         Terminal=false\n\
         Categories=Game;\n\
         Keywords=minecraft;bta;voxel;sandbox;\n\
         StartupNotify=true\n"
    )
}

#[derive(Clone, Debug)]
pub(crate) struct DesktopInstall {
    /// Binary the entry and symlink point at.
    pub(crate) exec: PathBuf,
    /// Directory receiving `bta-rust.desktop` (default `$XDG_DATA_HOME/applications`).
    pub(crate) applications_dir: PathBuf,
    /// Directory receiving the `bta-rust` symlink (default `~/.local/bin`); `None` skips it.
    pub(crate) bin_dir: Option<PathBuf>,
    pub(crate) dry_run: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InstallReport {
    pub(crate) desktop_file: PathBuf,
    pub(crate) contents: String,
    pub(crate) symlink: Option<PathBuf>,
    pub(crate) dry_run: bool,
}

impl DesktopInstall {
    /// Standard XDG locations for `exec`.
    pub(crate) fn user_default(exec: PathBuf) -> Result<Self> {
        let data = dirs::data_dir().context("no XDG data directory")?;
        let bin = dirs::executable_dir()
            .or_else(|| dirs::home_dir().map(|h| h.join(".local/bin")))
            .context("no ~/.local/bin directory")?;
        Ok(Self {
            exec,
            applications_dir: data.join("applications"),
            bin_dir: Some(bin),
            dry_run: false,
        })
    }

    pub(crate) fn install(&self) -> Result<InstallReport> {
        ensure!(
            self.exec.is_absolute(),
            "launcher binary path must be absolute: {}",
            self.exec.display()
        );
        let desktop_file = self.applications_dir.join(DESKTOP_FILE_NAME);
        let symlink = self.bin_dir.as_ref().map(|d| d.join(BIN_NAME));
        // Point the menu entry at the stable symlink when we install one.
        let target = symlink.clone().unwrap_or_else(|| self.exec.clone());
        let contents = desktop_entry(&target);
        let report = InstallReport {
            desktop_file: desktop_file.clone(),
            contents: contents.clone(),
            symlink: symlink.clone(),
            dry_run: self.dry_run,
        };
        if self.dry_run {
            return Ok(report);
        }
        if let Some(link) = &symlink {
            install_symlink(&self.exec, link)?;
        }
        crate::config::write_atomic(&desktop_file, contents.as_bytes())?;
        Ok(report)
    }
}

/// Create or refresh `link -> target`. A regular file in the way is left alone.
fn install_symlink(target: &Path, link: &Path) -> Result<()> {
    if let Some(dir) = link.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    match std::fs::symlink_metadata(link) {
        Ok(meta) if meta.file_type().is_symlink() => {
            if std::fs::read_link(link)? == target {
                return Ok(());
            }
            std::fs::remove_file(link)?;
        }
        Ok(_) => anyhow::bail!(
            "{} exists and is not a symlink; refusing to replace it",
            link.display()
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link)
        .with_context(|| format!("linking {} -> {}", link.display(), target.display()))?;
    #[cfg(not(unix))]
    anyhow::bail!("symlink installation is only supported on Unix");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::TempDir;

    #[test]
    fn desktop_entry_quoting_and_install() {
        {
            let entry = desktop_entry(Path::new("/home/u/.local/bin/bta-rust"));
            assert!(entry.starts_with("[Desktop Entry]\n"));
            assert!(entry.contains("\nType=Application\n"));
            assert!(entry.contains("\nName=Better than Adventure! (Rust)\n"));
            assert!(entry.contains("\nExec=/home/u/.local/bin/bta-rust launcher\n"));
            assert!(entry.contains("\nCategories=Game;\n"));
            assert!(entry.contains("\nTerminal=false\n"));
        }
        {
            assert_eq!(quote_exec_arg("/usr/bin/bta-rust"), "/usr/bin/bta-rust");
            assert_eq!(quote_exec_arg("/opt/My Games/bta"), "\"/opt/My Games/bta\"");
            assert_eq!(quote_exec_arg("/opt/a$b"), "\"/opt/a\\\\$b\"");
            assert_eq!(quote_exec_arg("/opt/100%"), "/opt/100%%");
        }
        {
            let dir = TempDir::new("desktop").unwrap();
            let exec = dir.path().join("target/bta-rust");
            std::fs::create_dir_all(exec.parent().unwrap()).unwrap();
            std::fs::write(&exec, b"#!/bin/sh\n").unwrap();
            let install = DesktopInstall {
                exec: exec.clone(),
                applications_dir: dir.path().join("share/applications"),
                bin_dir: Some(dir.path().join("bin")),
                dry_run: true,
            };
            let planned = install.install().unwrap();
            assert!(!planned.desktop_file.exists(), "dry run must not write");
            assert!(!dir.path().join("bin").exists());

            let report = DesktopInstall {
                dry_run: false,
                ..install.clone()
            }
            .install()
            .unwrap();
            let written = std::fs::read_to_string(&report.desktop_file).unwrap();
            assert_eq!(written, planned.contents);
            let link = dir.path().join("bin/bta-rust");
            assert_eq!(std::fs::read_link(&link).unwrap(), exec);
            assert!(written.contains(&format!("Exec={} launcher", link.display())));
            // Reinstalling is idempotent.
            DesktopInstall {
                dry_run: false,
                ..install
            }
            .install()
            .unwrap();

            // A regular file at the symlink location is never replaced.
            let blocked = DesktopInstall {
                exec,
                applications_dir: dir.path().join("apps2"),
                bin_dir: Some(dir.path().join("bin2")),
                dry_run: false,
            };
            std::fs::create_dir_all(dir.path().join("bin2")).unwrap();
            std::fs::write(dir.path().join("bin2/bta-rust"), b"keep").unwrap();
            assert!(blocked.install().is_err());
            assert_eq!(
                std::fs::read(dir.path().join("bin2/bta-rust")).unwrap(),
                b"keep"
            );
        }
    }
}
