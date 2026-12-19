//! Discovery of a local BTA 8.0.1 install: client JAR, Prism resources, and worlds.
//!
//! Priority for the BTA JAR:
//! 1. explicit path (`.jar`, `.mmc.zip`, or an instance directory)
//! 2. PrismLauncher shared client JAR (`libraries/net/betterthanadventure/bta-client/v8.0.1/...`)
//! 3. Prism or MultiMC instance jarmods (`instances/*/jarmods/bta.jar`)
//! 4. `~/Downloads/bta.v8.0.1.mmc.zip` (nested `jarmods/bta.jar` extracted into the cache)
//!
//! This module only ever lists directories and reads instance `patches/*.json`
//! (library coordinates). It never opens launcher account/credential files; every
//! file read goes through `read_non_sensitive`, which refuses them.

use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

pub(crate) const SHARED_CLIENT_JAR_REL: &str =
    "libraries/net/betterthanadventure/bta-client/v8.0.1/bta-client-v8.0.1-client.jar";
pub(crate) const MMC_ZIP_NAME: &str = "bta.v8.0.1.mmc.zip";
const MMC_NESTED_JAR: &str = "jarmods/bta.jar";
/// Prism/MultiMC component UID used by Better than Adventure! instance packs.
const BTA_PACK_UID: &str = "custom.jarmod.bta";
const BTA_PATCH_REL: &str = "patches/custom.jarmod.bta.json";
/// Class that is only present in a fat client JAR (bundled libraries).
const FAT_JAR_MARKER: &str = "com/google/gson/Gson.class";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JarSourceKind {
    Explicit,
    PrismSharedLibrary,
    PrismInstanceJarmod,
    MmcZip,
}

#[derive(Debug, Clone)]
pub struct JarSource {
    pub kind: JarSourceKind,
    /// The JAR, or for [`JarSourceKind::MmcZip`] the `.mmc.zip` until materialized.
    pub path: PathBuf,
    /// Instance directory, if the source came from a Prism/MMC instance.
    pub(crate) instance_dir: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub(crate) struct ResourceDir {
    pub(crate) path: PathBuf,
    /// `true` for `packResources/`, `false` for `resources/`.
    pub(crate) is_pack_resources: bool,
    /// OGG files under `minecraft/sounds/` (0 for packResources).
    pub(crate) sound_files: usize,
}

#[derive(Debug, Clone)]
pub struct PrismWorld {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
}

#[derive(Debug, Clone, Default)]
pub struct Discovery {
    /// All JAR candidates in priority order; the first is the chosen one.
    pub candidates: Vec<JarSource>,
    pub(crate) resource_dirs: Vec<ResourceDir>,
    pub(crate) worlds: Vec<PrismWorld>,
}

impl Discovery {
    pub fn jar(&self) -> Option<&JarSource> {
        self.candidates.first()
    }

    /// Resource dir with the most sound files (preferring the chosen JAR's instance on ties).
    pub(crate) fn best_sound_resources(&self) -> Option<&ResourceDir> {
        let preferred = self.jar().and_then(|j| j.instance_dir.as_ref());
        self.resource_dirs
            .iter()
            .filter(|r| !r.is_pack_resources && r.sound_files > 0)
            .max_by_key(|r| {
                (
                    r.sound_files,
                    preferred.is_some_and(|p| r.path.starts_with(p)),
                )
            })
    }
}

#[derive(Debug, Clone)]
pub struct DiscoveryConfig {
    pub explicit: Option<PathBuf>,
    pub prism_root: Option<PathBuf>,
    pub downloads_dir: Option<PathBuf>,
}

impl Default for DiscoveryConfig {
    fn default() -> Self {
        Self {
            explicit: None,
            prism_root: default_prism_root(),
            downloads_dir: dirs::download_dir()
                .or_else(|| dirs::home_dir().map(|h| h.join("Downloads"))),
        }
    }
}

pub fn default_prism_root() -> Option<PathBuf> {
    for key in ["BTA_PRISM_ROOT", "BTA_MULTIMC_ROOT"] {
        if let Some(root) = std::env::var_os(key).map(PathBuf::from)
            && root.is_absolute()
            && root.is_dir()
        {
            return Some(root);
        }
    }
    let home = dirs::home_dir();
    let data = dirs::data_dir().or_else(|| home.as_ref().map(|h| h.join(".local/share")))?;
    Some(installation_root(&data, home.as_deref()))
}

fn installation_root(data: &Path, home: Option<&Path>) -> PathBuf {
    let prism = data.join("PrismLauncher");
    let mut roots = vec![prism.clone(), data.join("multimc"), data.join("MultiMC")];
    if let Some(home) = home {
        roots.extend(
            [
                "MultiMC",
                "multimc",
                "Applications/MultiMC",
                "Downloads/MultiMC",
            ]
            .map(|dir| home.join(dir)),
        );
    }
    roots
        .into_iter()
        .find(|root| {
            root.join(SHARED_CLIENT_JAR_REL).is_file()
                || list_instances(root)
                    .iter()
                    .any(|i| i.join(MMC_NESTED_JAR).is_file())
        })
        .unwrap_or(prism)
}

/// File names that may hold launcher credentials or account tokens. Never read.
pub(crate) fn is_sensitive_path(p: &Path) -> bool {
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    name.contains("account")
        || name.contains("credential")
        || name.contains("token")
        || name.starts_with("msa")
        || name == "prismlauncher.cfg"
        || name == "multimc.cfg"
        || name == "launcher_profiles.json"
}

/// Read a small file, refusing anything that looks like a credential store.
pub(crate) fn read_non_sensitive(p: &Path) -> Result<Vec<u8>> {
    if is_sensitive_path(p) {
        bail!(
            "refusing to read potentially sensitive file {}",
            p.display()
        );
    }
    std::fs::read(p).with_context(|| format!("reading {}", p.display()))
}

pub fn discover(cfg: &DiscoveryConfig) -> Result<Discovery> {
    let mut d = Discovery::default();
    if let Some(p) = &cfg.explicit {
        d.candidates.push(classify_explicit(p)?);
    }
    if let Some(root) = &cfg.prism_root {
        let shared = root.join(SHARED_CLIENT_JAR_REL);
        if shared.is_file() {
            d.candidates.push(JarSource {
                kind: JarSourceKind::PrismSharedLibrary,
                path: shared,
                instance_dir: None,
            });
        }
        for inst in list_instances(root) {
            let jar = inst.join("jarmods").join("bta.jar");
            if jar.is_file() {
                d.candidates.push(JarSource {
                    kind: JarSourceKind::PrismInstanceJarmod,
                    path: jar,
                    instance_dir: Some(inst.clone()),
                });
            }
            let bta_instance = is_bta_instance(&inst);
            for mc in ["minecraft", ".minecraft"] {
                let game = inst.join(mc);
                for (sub, pack) in [("resources", false), ("packResources", true)] {
                    let p = game.join(sub);
                    if p.is_dir() {
                        let sound_files = if pack {
                            0
                        } else {
                            count_ogg(&p.join("minecraft/sounds"))
                        };
                        d.resource_dirs.push(ResourceDir {
                            path: p,
                            is_pack_resources: pack,
                            sound_files,
                        });
                    }
                }
                if bta_instance {
                    d.worlds.extend(list_worlds(&game.join("saves")));
                }
            }
        }
    }
    if let Some(dl) = &cfg.downloads_dir {
        let z = dl.join(MMC_ZIP_NAME);
        if z.is_file() {
            d.candidates.push(JarSource {
                kind: JarSourceKind::MmcZip,
                path: z,
                instance_dir: None,
            });
        }
    }
    Ok(d)
}

fn classify_explicit(p: &Path) -> Result<JarSource> {
    if p.is_dir() {
        for rel in ["jarmods/bta.jar", "bta.jar"] {
            let j = p.join(rel);
            if j.is_file() {
                return Ok(JarSource {
                    kind: JarSourceKind::Explicit,
                    path: j,
                    instance_dir: Some(p.to_path_buf()),
                });
            }
        }
        bail!("{} has no jarmods/bta.jar", p.display());
    }
    if !p.is_file() {
        bail!("{} does not exist", p.display());
    }
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if name.ends_with(".zip") {
        return Ok(JarSource {
            kind: JarSourceKind::MmcZip,
            path: p.to_path_buf(),
            instance_dir: None,
        });
    }
    if name.ends_with(".jar") {
        return Ok(JarSource {
            kind: JarSourceKind::Explicit,
            path: p.to_path_buf(),
            instance_dir: p
                .ends_with(MMC_NESTED_JAR)
                .then(|| p.ancestors().nth(2).unwrap().to_owned()),
        });
    }
    bail!(
        "{} is not a .jar, .mmc.zip, or instance directory",
        p.display()
    )
}

fn list_instances(root: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(root.join("instances"))
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}

/// Whether a Prism or MultiMC instance belongs to Better than Adventure!
///
/// Official 8.0.1 packs ship `jarmods/bta.jar` and the `custom.jarmod.bta`
/// component. Some BTA packs keep that component and patch without a local jarmod.
pub fn is_bta_instance(instance: &Path) -> bool {
    if instance.join(MMC_NESTED_JAR).is_file() || instance.join(BTA_PATCH_REL).is_file() {
        return true;
    }
    let Ok(bytes) = read_non_sensitive(&instance.join("mmc-pack.json")) else {
        return false;
    };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return false;
    };
    value
        .get("components")
        .and_then(|c| c.as_array())
        .is_some_and(|components| {
            components.iter().any(|component| {
                component.get("uid").and_then(|uid| uid.as_str()) == Some(BTA_PACK_UID)
            })
        })
}

fn list_worlds(saves: &Path) -> Vec<PrismWorld> {
    let mut v: Vec<PrismWorld> = std::fs::read_dir(saves)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.join("level.dat").is_file())
        .map(|p| PrismWorld {
            name: p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path: p,
        })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

fn count_ogg(dir: &Path) -> usize {
    let mut n = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(p),
                Ok(_) if p.extension().is_some_and(|x| x == "ogg") => n += 1,
                _ => {}
            }
        }
    }
    n
}

impl JarSource {
    /// Ensure a JAR exists on disk. For `.mmc.zip`, extract the nested `jarmods/bta.jar`
    /// into `<cache_root>/sources/` (keyed by CRC32 + size, so it is extracted once).
    pub(crate) fn materialize(&self, cache_root: &Path) -> Result<PathBuf> {
        if self.kind != JarSourceKind::MmcZip {
            return Ok(self.path.clone());
        }
        let f = std::fs::File::open(&self.path)
            .with_context(|| format!("opening {}", self.path.display()))?;
        let mut zip = zip::ZipArchive::new(f).context("reading .mmc.zip")?;
        let mut entry = zip
            .by_name(MMC_NESTED_JAR)
            .context(".mmc.zip has no jarmods/bta.jar")?;
        let dest_dir = cache_root.join("sources");
        std::fs::create_dir_all(&dest_dir)?;
        let dest = dest_dir.join(format!("bta-{:08x}-{}.jar", entry.crc32(), entry.size()));
        if dest.is_file() && std::fs::metadata(&dest)?.len() == entry.size() {
            return Ok(dest);
        }
        let mut buf = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut buf)?;
        if buf.len() as u64 != entry.size() || crc32fast::hash(&buf) != entry.crc32() {
            bail!("nested bta.jar failed CRC/size check");
        }
        bta_assets::write_atomic(&dest, &buf)?;
        Ok(dest)
    }

    /// Extra classpath JARs needed by the exporter. A fat client JAR needs none; a bare
    /// jarmod is combined with the libraries listed in the instance/zip `patches/*.json`,
    /// resolved under the Prism `libraries/` directory.
    pub(crate) fn exporter_classpath(
        &self,
        jar: &Path,
        prism_root: Option<&Path>,
    ) -> Result<Vec<PathBuf>> {
        if jar_has_entry(jar, FAT_JAR_MARKER)? {
            return Ok(Vec::new());
        }
        let Some(root) = prism_root else {
            return Ok(Vec::new());
        };
        let mut patches: Vec<Vec<u8>> = Vec::new();
        if let Some(inst) = &self.instance_dir {
            for e in std::fs::read_dir(inst.join("patches"))
                .into_iter()
                .flatten()
                .flatten()
            {
                let p = e.path();
                if p.extension().is_some_and(|x| x == "json") {
                    patches.push(read_non_sensitive(&p)?);
                }
            }
        } else if self.kind == JarSourceKind::MmcZip {
            let mut zip = zip::ZipArchive::new(std::fs::File::open(&self.path)?)?;
            for i in 0..zip.len() {
                let mut e = zip.by_index(i)?;
                if e.name().starts_with("patches/")
                    && e.name().ends_with(".json")
                    && e.size() < 4 << 20
                {
                    let mut b = Vec::new();
                    e.read_to_end(&mut b)?;
                    patches.push(b);
                }
            }
        }
        let mut cp = Vec::new();
        for bytes in patches {
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
                continue;
            };
            let mut coords: Vec<String> = Vec::new();
            if let Some(libs) = v.get("libraries").and_then(|l| l.as_array()) {
                coords
                    .extend(libs.iter().filter_map(|l| {
                        l.get("name").and_then(|n| n.as_str()).map(str::to_string)
                    }));
            }
            if let Some(main) = v
                .get("mainJar")
                .and_then(|m| m.get("name"))
                .and_then(|n| n.as_str())
            {
                coords.push(main.to_string());
            }
            for c in coords {
                if c.contains("natives") {
                    continue;
                }
                if let Some(p) = maven_path(root, &c).filter(|p| p.is_file() && !cp.contains(p)) {
                    cp.push(p);
                }
            }
        }
        Ok(cp)
    }
}

/// `group:artifact:version[:classifier]` -> `<root>/libraries/group/path/artifact/version/artifact-version[-classifier].jar`.
pub(crate) fn maven_path(prism_root: &Path, coord: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = coord.split(':').collect();
    if parts.len() < 3
        || parts
            .iter()
            .any(|p| p.is_empty() || p.contains("..") || p.contains('/'))
    {
        return None;
    }
    let (g, a, v) = (parts[0], parts[1], parts[2]);
    let file = match parts.get(3) {
        Some(c) => format!("{a}-{v}-{c}.jar"),
        None => format!("{a}-{v}.jar"),
    };
    Some(
        prism_root
            .join("libraries")
            .join(g.replace('.', "/"))
            .join(a)
            .join(v)
            .join(file),
    )
}

pub(crate) fn jar_has_entry(jar: &Path, name: &str) -> Result<bool> {
    let f = std::fs::File::open(jar).with_context(|| format!("opening {}", jar.display()))?;
    let zip =
        zip::ZipArchive::new(f).with_context(|| format!("{} is not a valid JAR", jar.display()))?;
    Ok(zip.index_for_name(name).is_some())
}

/// Copy a discovered Prism world into `dest_root/<world name>` (never overwrites).
/// `session.lock` is skipped. Returns the new world directory.
pub fn import_world(world: &PrismWorld, dest_root: &Path) -> Result<PathBuf> {
    if world.name.is_empty() || world.name.contains('/') || world.name.contains("..") {
        bail!("invalid world name {:?}", world.name);
    }
    let dest = dest_root.join(&world.name);
    if dest.exists() {
        bail!("{} already exists; refusing to overwrite", dest.display());
    }
    copy_tree(&world.path, &dest)?;
    Ok(dest)
}

fn copy_tree(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let t = e.file_type()?;
        let to = dst.join(e.file_name());
        if t.is_dir() {
            copy_tree(&e.path(), &to)?;
        } else if t.is_file() && e.file_name() != "session.lock" {
            std::fs::copy(e.path(), &to)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("bta-prepare-disc-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn sensitive_files_are_refused() {
        for n in [
            "accounts.json",
            "Accounts.JSON",
            "msa_tokens.json",
            "prismlauncher.cfg",
            "credentials.json",
        ] {
            assert!(is_sensitive_path(Path::new(n)), "{n}");
            assert!(read_non_sensitive(Path::new(n)).is_err());
        }
        assert!(!is_sensitive_path(Path::new("patches/net.minecraft.json")));
        let r = Path::new("/p");
        assert_eq!(
            maven_path(r, "com.google.code.gson:gson:2.10.1").unwrap(),
            Path::new("/p/libraries/com/google/code/gson/gson/2.10.1/gson-2.10.1.jar")
        );
        assert_eq!(
            maven_path(r, "com.mojang:minecraft:b1.7.3:client").unwrap(),
            Path::new("/p/libraries/com/mojang/minecraft/b1.7.3/minecraft-b1.7.3-client.jar")
        );
        assert!(maven_path(r, "bad").is_none() && maven_path(r, "a:..:c").is_none());
    }

    #[test]
    fn priority_order_and_worlds() {
        let root = tmp("prio");
        let prism = root.join("PrismLauncher");
        let mmc = root.join("multimc");
        let jar = mmc.join("instances/Adventure/jarmods/bta.jar");
        std::fs::create_dir_all(jar.parent().unwrap()).unwrap();
        std::fs::write(&jar, b"x").unwrap();
        assert_eq!(installation_root(&root, None), mmc);
        assert_eq!(
            classify_explicit(&jar).unwrap().instance_dir,
            Some(mmc.join("instances/Adventure"))
        );
        let shared = prism.join(SHARED_CLIENT_JAR_REL);
        std::fs::create_dir_all(shared.parent().unwrap()).unwrap();
        std::fs::write(&shared, b"x").unwrap();
        assert_eq!(installation_root(&root, None), prism);
        let inst = prism.join("instances/A");
        std::fs::create_dir_all(inst.join("jarmods")).unwrap();
        std::fs::write(inst.join("jarmods/bta.jar"), b"x").unwrap();
        std::fs::create_dir_all(inst.join("minecraft/resources/minecraft/sounds/mob")).unwrap();
        std::fs::write(
            inst.join("minecraft/resources/minecraft/sounds/mob/a.ogg"),
            b"x",
        )
        .unwrap();
        std::fs::create_dir_all(inst.join("minecraft/saves/World1")).unwrap();
        std::fs::write(inst.join("minecraft/saves/World1/level.dat"), b"x").unwrap();
        std::fs::create_dir_all(inst.join("minecraft/saves/NotAWorld")).unwrap();
        let fabric = prism.join("instances/BTA-Legacy");
        std::fs::create_dir_all(fabric.join("patches")).unwrap();
        std::fs::write(
            fabric.join("mmc-pack.json"),
            br#"{"components":[{"uid":"custom.jarmod.bta"}]}"#,
        )
        .unwrap();
        std::fs::write(fabric.join("patches/custom.jarmod.bta.json"), b"{}").unwrap();
        std::fs::create_dir_all(fabric.join("minecraft/saves/Legacy World")).unwrap();
        std::fs::write(fabric.join("minecraft/saves/Legacy World/level.dat"), b"x").unwrap();
        let pack_only = prism.join("instances/BTA-Pack");
        std::fs::create_dir_all(pack_only.join("minecraft/saves/Pack World")).unwrap();
        std::fs::write(pack_only.join("minecraft/saves/Pack World/level.dat"), b"x").unwrap();
        std::fs::write(
            pack_only.join("mmc-pack.json"),
            br#"{"components":[{"uid":"custom.jarmod.bta"}]}"#,
        )
        .unwrap();
        let vanilla = prism.join("instances/Re-Console");
        std::fs::create_dir_all(vanilla.join("minecraft/saves/Vanilla World")).unwrap();
        std::fs::write(
            vanilla.join("minecraft/saves/Vanilla World/level.dat"),
            b"x",
        )
        .unwrap();
        std::fs::write(
            vanilla.join("mmc-pack.json"),
            br#"{"components":[{"uid":"net.minecraft","version":"26.1.2"}]}"#,
        )
        .unwrap();
        assert!(is_bta_instance(&inst));
        assert!(is_bta_instance(&fabric));
        assert!(is_bta_instance(&pack_only));
        assert!(!is_bta_instance(&vanilla));
        // An accounts file sitting in the root must simply be ignored.
        std::fs::write(prism.join("accounts.json"), b"{\"secret\":1}").unwrap();
        let dl = root.join("Downloads");
        std::fs::create_dir_all(&dl).unwrap();
        std::fs::write(dl.join(MMC_ZIP_NAME), b"x").unwrap();
        let explicit = root.join("my.jar");
        std::fs::write(&explicit, b"x").unwrap();

        let d = discover(&DiscoveryConfig {
            explicit: Some(explicit.clone()),
            prism_root: Some(prism.clone()),
            downloads_dir: Some(dl),
        })
        .unwrap();
        let kinds: Vec<_> = d.candidates.iter().map(|c| c.kind).collect();
        assert_eq!(
            kinds,
            [
                JarSourceKind::Explicit,
                JarSourceKind::PrismSharedLibrary,
                JarSourceKind::PrismInstanceJarmod,
                JarSourceKind::MmcZip
            ]
        );
        assert_eq!(d.jar().unwrap().path, explicit);
        let world_names: Vec<_> = d.worlds.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(world_names, ["World1", "Legacy World", "Pack World"]);
        assert_eq!(d.best_sound_resources().unwrap().sound_files, 1);

        let dest = import_world(&d.worlds[0], &root.join("imported")).unwrap();
        assert!(dest.join("level.dat").is_file());
        assert!(import_world(&d.worlds[0], &root.join("imported")).is_err());
        let _ = std::fs::remove_dir_all(&root);
        let inst_root = tmp("inst");
        assert!(classify_explicit(&inst_root).is_err());
        std::fs::create_dir_all(inst_root.join("jarmods")).unwrap();
        std::fs::write(inst_root.join("jarmods/bta.jar"), b"x").unwrap();
        assert_eq!(
            classify_explicit(&inst_root)
                .unwrap()
                .instance_dir
                .as_deref(),
            Some(inst_root.as_path())
        );
        let _ = std::fs::remove_dir_all(&inst_root);
    }
}
