//! Locate Prism's data directory without reading its accounts or launching Prism.
use serde::Deserialize;
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{HLOCAL, LocalFree},
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ},
        UI::Shell::{CommandLineToArgvW, IShellLinkW, ShellLink},
    },
    core::{HSTRING, Interface},
};
use wmi::{COMLibrary, WMIConnection};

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
        .chain(["PrismLauncher", "Prism Launcher", "data"].map(|sub| Client::at(&path.join(sub))))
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
    if let Ok(exe) = env::current_exe()
        && let Some(parent) = exe.parent()
    {
        roots.push(parent.to_owned());
        roots.push(parent.join("PrismLauncher"));
    }
    for base in [
        dirs::data_local_dir(),
        dirs::download_dir(),
        dirs::desktop_dir(),
        env::var_os("ProgramFiles").map(PathBuf::from),
        env::var_os("ProgramFiles(x86)").map(PathBuf::from),
    ]
    .into_iter()
    .flatten()
    {
        for name in ["PrismLauncher", "Prism Launcher", "Programs/PrismLauncher"] {
            roots.push(base.join(name));
        }
    }
    roots.extend(installed());
    let mut seen = std::collections::HashSet::new();
    for root in roots
        .into_iter()
        .chain(std::iter::once_with(system_roots).flatten())
    {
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

fn installed() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for hive in [
        windows_registry::CURRENT_USER,
        windows_registry::LOCAL_MACHINE,
    ] {
        for prefix in [
            r"Software\Microsoft\Windows\CurrentVersion",
            r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion",
        ] {
            if let Ok(key) = hive.open(format!(r"{prefix}\Uninstall\PrismLauncher"))
                && let Ok(dir) = key.get_string("InstallLocation")
            {
                paths.push(PathBuf::from(dir.trim_matches('"')));
            }
            if let Ok(key) = hive.open(format!(r"{prefix}\App Paths\prismlauncher.exe"))
                && let Ok(exe) = key.get_string("")
                && let Some(dir) = Path::new(exe.trim_matches('"')).parent()
            {
                paths.push(dir.into());
            }
        }
    }
    paths
}

fn custom_root(command: &str, base: &Path) -> Option<PathBuf> {
    let mut count = 0;
    let line = HSTRING::from(command);
    // SAFETY: the API owns a single array of count terminated strings. Copy
    // the arguments before releasing it with LocalFree. No command is run.
    let args = unsafe {
        let ptr = CommandLineToArgvW(&line, &mut count);
        if ptr.is_null() {
            return None;
        }
        let args = std::slice::from_raw_parts(ptr, count as usize)
            .iter()
            .map(|s| s.to_string().unwrap_or_default())
            .collect::<Vec<_>>();
        let _ = LocalFree(Some(HLOCAL(ptr.cast())));
        args
    };
    let mut iter = args.iter().skip(1);
    while let Some(word) = iter.next() {
        let value = match word.as_str() {
            "-d" | "--dir" => iter.next()?.as_str(),
            _ => match word.strip_prefix("--dir=") {
                Some(v) => v,
                None => continue,
            },
        };
        if !value.is_empty() {
            return Some(base.join(value));
        }
    }
    None
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Process {
    executable_path: Option<PathBuf>,
    command_line: Option<String>,
}

fn running(com: COMLibrary) -> Vec<PathBuf> {
    let Ok(wmi) = WMIConnection::new(com) else {
        return vec![];
    };
    let processes: Vec<Process> = wmi.raw_query(
        "SELECT ExecutablePath, CommandLine FROM Win32_Process WHERE Name = 'prismlauncher.exe'",
    ).unwrap_or_default();
    let mut roots = Vec::new();
    for process in processes {
        let Some(parent) = process.executable_path.as_deref().and_then(Path::parent) else {
            continue;
        };
        if let Some(command) = process.command_line {
            roots.extend(custom_root(&command, parent));
        }
        roots.push(parent.into());
    }
    roots
}

fn shortcut(path: &Path) -> windows::core::Result<Vec<PathBuf>> {
    let mut buf = vec![0u16; 32768];
    let string = |s: &[u16]| {
        String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())])
    };
    // SAFETY: the caller initialized COM on this thread. Load read-only and
    // use the supplied buffer lengths. Do not resolve, open or run the target.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.cast::<IPersistFile>()?
            .Load(&HSTRING::from(path.as_os_str()), STGM_READ)?;
        link.GetPath(&mut buf, std::ptr::null_mut(), 0)?;
        let exe = PathBuf::from(string(&buf));
        if !exe
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("prismlauncher.exe"))
        {
            return Ok(vec![]);
        }
        let Some(parent) = exe.parent() else {
            return Ok(vec![]);
        };
        link.GetWorkingDirectory(&mut buf)?;
        let work = PathBuf::from(string(&buf));
        link.GetArguments(&mut buf)?;
        let mut roots = Vec::new();
        roots.extend(custom_root(
            &format!("prism {}", string(&buf)),
            if work.is_absolute() { &work } else { parent },
        ));
        roots.push(parent.into());
        Ok(roots)
    }
}

fn system_roots() -> Vec<PathBuf> {
    // A slow or disabled WMI service must not strand the player on Starting.
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let Ok(com) = COMLibrary::without_security() else {
            return;
        };
        let programs = "Microsoft/Windows/Start Menu/Programs";
        let folders = [
            dirs::desktop_dir(),
            env::var_os("PUBLIC").map(|p| PathBuf::from(p).join("Desktop")),
            dirs::data_dir().map(|p| p.join(programs)),
            env::var_os("ProgramData").map(|p| PathBuf::from(p).join(programs)),
        ];
        for folder in folders.into_iter().flatten() {
            for dir in [
                folder.join("Prism Launcher"),
                folder.join("PrismLauncher"),
                folder,
            ] {
                for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
                    let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                    if name.contains("prism")
                        && name.ends_with(".lnk")
                        && let Ok(paths) = shortcut(&entry.path())
                    {
                        let _ = tx.send(paths);
                    }
                }
            }
        }
        let _ = tx.send(running(com));
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    let mut roots = vec![];
    while let Ok(paths) =
        rx.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
    {
        roots.extend(paths);
    }
    roots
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
        let standard = dirs::data_dir().unwrap().join("PrismLauncher");
        assert_eq!(
            find(home, None, |p| p == standard.join(CLIENT)).unwrap(),
            Client::at(&standard)
        );
    }

    #[test]
    fn prism_command_lines_and_shell_links() {
        let base = Path::new(r"D:\Apps\Prism");
        for (args, expected) in [
            (r#"prism -d "E:\Games here\Prism""#, r"E:\Games here\Prism"),
            (
                r#""C:\My Apps\prism.exe" --dir portable"#,
                r"D:\Apps\Prism\portable",
            ),
            (r#"prism --dir="F:\My Games""#, r"F:\My Games"),
        ] {
            assert_eq!(custom_root(args, base).unwrap(), Path::new(expected));
        }
        assert!(custom_root("prism --launch BTA", base).is_none());
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("Prism Launcher.lnk");
        let exe = tmp.path().join("prismlauncher.exe");
        let _com = COMLibrary::without_security().unwrap();
        // SAFETY: initialize a temporary, never-executed shortcut in this apartment.
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.SetPath(&HSTRING::from(exe.as_os_str())).unwrap();
            link.SetArguments(&HSTRING::from(r#"-d "D:\My Data""#))
                .unwrap();
            link.cast::<IPersistFile>()
                .unwrap()
                .Save(&HSTRING::from(file.as_os_str()), true)
                .unwrap();
        }
        let paths = shortcut(&file).unwrap();
        assert_eq!(paths[0], Path::new(r"D:\My Data"));
        assert_eq!(paths[1], tmp.path());
    }
}
