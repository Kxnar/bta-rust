//! Integration with the outer AppImage, independent of the temporary mount.
use anyhow::{Context, Result, ensure};
use std::{
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

pub(super) fn appimage() -> Result<PathBuf> {
    let image = PathBuf::from(env::var_os("APPIMAGE").context("run the AppImage")?);
    let mount = PathBuf::from(env::var_os("APPDIR").context("missing AppDir")?);
    ensure!(image.is_absolute() && image.is_file(), "missing AppImage");
    ensure!(
        env::current_exe()? == mount.join("AppRun").canonicalize()?,
        "unexpected AppDir"
    );
    let mut header = [0; 11];
    fs::File::open(&image)?.read_exact(&mut header)?;
    ensure!(
        &header[..4] == b"\x7fELF" && &header[8..] == b"AI\x02",
        "not a type 2 AppImage"
    );
    Ok(image)
}

fn desktop_entry(image: &Path) -> Result<String> {
    let path = image.to_str().context("non-UTF-8 AppImage path")?;
    ensure!(!path.chars().any(char::is_control), "invalid shortcut path");
    // Exec is one quoted argument. Escape field codes, then the desktop file's
    // string layer. No shell interprets the user's download path.
    let mut exec = String::new();
    for c in path.chars() {
        match c {
            '"' | '$' | '\x60' | '\\' => exec.push('\\'),
            '%' => exec.push('%'),
            _ => {}
        }
        exec.push(c);
    }
    Ok(include_str!("../bta-rust.desktop").replace(
        "Exec=AppRun",
        &format!("Exec=\"{}\"", exec.replace('\\', "\\\\")),
    ))
}

pub(super) fn add_shortcut() -> Result<()> {
    let entry = desktop_entry(&appimage()?)?;
    let data = dirs::data_dir().context("user data directory")?;
    for (location, bytes) in [
        (
            "icons/hicolor/128x128/apps/bta-rust.png",
            include_bytes!(concat!(env!("OUT_DIR"), "/flower.png")).as_slice(),
        ),
        ("applications/bta-rust.desktop", entry.as_bytes()),
    ] {
        let path = data.join(location);
        let parent = path.parent().unwrap();
        fs::create_dir_all(parent)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        file.write_all(bytes)?;
        file.persist(path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_uses_one_literal_path() {
        let entry = desktop_entry(Path::new("/home/user/My 100% $Games/BTA.AppImage")).unwrap();
        assert!(entry.contains("Exec=\"/home/user/My 100%% \\\\$Games/BTA.AppImage\"\n"));
        assert!(desktop_entry(Path::new("/tmp/bad\nExec=other")).is_err());
    }
}
