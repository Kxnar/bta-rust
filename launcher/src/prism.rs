//! Locate Prism's data directory without reading its accounts or launching Prism.
use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[cfg(windows)]
#[path = "prism_windows.rs"]
mod windows_search;

#[cfg(target_os = "linux")]
fn flatpak_root(home: &Path) -> PathBuf {
    home.join(".var/app/org.prismlauncher.PrismLauncher/data/PrismLauncher")
}

const CLIENT: &str =
    "libraries/net/betterthanadventure/bta-client/v8.0.1/bta-client-v8.0.1-client.jar";

#[derive(Debug, PartialEq)]
pub(super) struct Client {
    pub jar: PathBuf,
    pub root: Option<PathBuf>,
}

impl Client {
    fn at(root: &Path) -> Self {
        Self {
            jar: root.join(CLIENT),
            root: Some(root.into()),
        }
    }

    fn file(jar: PathBuf) -> Self {
        let root = jar
            .ancestors()
            .nth(Path::new(CLIENT).components().count())
            .filter(|_| jar.ends_with(CLIENT))
            .map(Path::to_owned);
        Self { jar, root }
    }

    pub fn remember(&self, home: &Path) -> std::io::Result<()> {
        let path = self.root.as_ref().unwrap_or(&self.jar);
        fs::write(home.join("client.txt"), path.to_string_lossy().as_bytes())
    }
}

// Also accept the libraries folder, instances folder or an individual Prism instance.
fn from_selection(path: &Path, valid: &impl Fn(&Path) -> bool) -> Option<Client> {
    if !path.is_dir() {
        return (path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("jar"))
            && valid(path))
        .then(|| Client::file(path.into()));
    }
    let enclosing = path
        .ancestors()
        .take(6)
        .find(|dir| {
            dir.file_name().is_some_and(|n| {
                n.eq_ignore_ascii_case("libraries") || n.eq_ignore_ascii_case("instances")
            })
        })
        .and_then(Path::parent);
    std::iter::once(Client::at(path))
        .chain(enclosing.map(Client::at))
        .chain(
            [
                "PrismLauncher",
                "Prism Launcher",
                "data",
                "data/PrismLauncher",
            ]
            .map(|sub| Client::at(&path.join(sub))),
        )
        .find(|c| valid(&c.jar))
}

pub(super) fn find(
    home: &Path,
    selected: Option<&Path>,
    valid: impl Fn(&Path) -> bool,
) -> Option<Client> {
    // A mistaken manual choice must never silently start a different installation.
    if let Some(path) = selected {
        return from_selection(path, &valid);
    }
    if let Ok(saved) = fs::read_to_string(home.join("client.txt"))
        && let Some(client) = from_selection(Path::new(saved.trim()), &valid)
    {
        return Some(client);
    }
    let mut roots = Vec::new();
    if let Some(appdata) = dirs::data_dir() {
        roots.push(appdata.join("PrismLauncher"));
    }
    #[cfg(target_os = "linux")]
    if let Some(user) = dirs::home_dir() {
        roots.push(user.join(".local/share/PrismLauncher"));
        roots.push(flatpak_root(&user));
    }
    #[cfg(windows)]
    let executable = env::current_exe().ok();
    #[cfg(target_os = "linux")]
    let executable = env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .or_else(|| env::current_exe().ok());
    if let Some(exe) = executable
        && let Some(parent) = exe.parent()
    {
        roots.push(parent.to_owned());
        roots.push(parent.join("PrismLauncher"));
    }
    for base in [
        dirs::data_local_dir(),
        dirs::download_dir(),
        dirs::desktop_dir(),
        #[cfg(windows)]
        env::var_os("ProgramFiles").map(PathBuf::from),
        #[cfg(windows)]
        env::var_os("ProgramFiles(x86)").map(PathBuf::from),
    ]
    .into_iter()
    .flatten()
    {
        for name in ["PrismLauncher", "Prism Launcher", "Programs/PrismLauncher"] {
            roots.push(base.join(name));
        }
    }
    #[cfg(windows)]
    roots.extend(windows_search::installed());
    let roots = roots.into_iter();
    #[cfg(windows)]
    let roots = roots.chain(std::iter::once_with(windows_search::system_roots).flatten());
    let mut seen = std::collections::HashSet::new();
    for root in roots {
        // Ignore UNC paths and relative paths supplied by shortcuts.
        if !root.is_absolute()
            || root.to_string_lossy().starts_with(r"\\")
            || !seen.insert(root.clone())
        {
            continue;
        }
        for dir in [root.clone(), root.join("data")] {
            let client = Client::at(&dir);
            if valid(&client.jar) {
                return Some(client);
            }
        }
    }
    let download = dirs::download_dir()?.join("bta-client-v8.0.1-client.jar");
    valid(&download).then(|| Client::file(download))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_layouts_and_remembered_choices() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let root = home.join("Games & fun 日本語/Prism Launcher");
        let client = Client::at(&root);
        let instance = root.join("instances/BTA 8");
        fs::create_dir_all(&instance).unwrap();
        fs::create_dir_all(client.jar.parent().unwrap()).unwrap();
        fs::write(&client.jar, b"test").unwrap();
        let valid = |path: &Path| path == client.jar;
        for choice in [
            &root,
            &instance,
            &root.join("libraries"),
            &client.jar,
            root.parent().unwrap(),
        ] {
            let found = find(home, Some(choice), valid).unwrap();
            assert_eq!(found, client);
            found.remember(home).unwrap();
            assert_eq!(find(home, None, valid).unwrap(), client);
        }
        // Previously released launchers saved the actual file.
        fs::write(home.join("client.txt"), client.jar.to_str().unwrap()).unwrap();
        assert_eq!(find(home, None, valid).unwrap(), client);
        assert!(find(home, Some(home), valid).is_none());
        assert!(find(home, Some(&root), |_| false).is_none());
        fs::write(home.join("client.txt"), "missing.jar").unwrap();
        #[cfg(target_os = "linux")]
        {
            let flatpak = flatpak_root(&dirs::home_dir().unwrap());
            assert_eq!(
                find(home, None, |p| p == flatpak.join(CLIENT)).unwrap(),
                Client::at(&flatpak)
            );
            let root = flatpak_root(home);
            let client = Client::at(&root);
            fs::create_dir_all(client.jar.parent().unwrap()).unwrap();
            fs::write(&client.jar, b"test").unwrap();
            for choice in root.ancestors().take(3) {
                assert_eq!(find(home, Some(choice), Path::is_file).unwrap(), client);
            }
            // A broken saved selection must not override a valid manual choice.
            assert_eq!(
                fs::read_to_string(home.join("client.txt")).unwrap(),
                "missing.jar"
            );
        }
        let standard = dirs::data_dir().unwrap().join("PrismLauncher");
        assert_eq!(
            find(home, None, |p| p == standard.join(CLIENT)).unwrap(),
            Client::at(&standard)
        );
    }
}
