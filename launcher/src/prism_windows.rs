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

pub(super) fn installed() -> Vec<PathBuf> {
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

pub(super) fn system_roots() -> Vec<PathBuf> {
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
