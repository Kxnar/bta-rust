//! BTA 8.0.1 asset packs (`TexturePackList`/`TexturePackCustom`/`Manifest`) and
//! language packs (`LanguageSeeker`/`Language`).
//!
//! Asset packs are folders (with `pack.txt` or `manifest.json`) or `.zip` files that
//! mirror the client JAR's root layout. The prepared cache stays read-only: the
//! selected packs are layered over it in a derived *overlay* cache directory
//! (`<version root>/overlays/<key>/`) whose untouched files are hard links into the
//! prepared cache and whose derived binaries (block atlas, block models, colormaps,
//! GUI sprite index) are rebuilt only when a pack overrides their inputs. User pack
//! files are only ever read.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::Hasher;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use rustc_hash::FxHashMap;
use serde_json::Value;

use crate::{GameplayAssetsIndex, Lang, RgbaImage, paths};

#[path = "pack_atlas.rs"]
mod pack_atlas;

/// `Global.TEXTURE_PACK_FORMAT` of BTA 8.0.1 (the JAR's own `manifest.json`).
pub const PACK_FORMAT: i32 = 4;
/// Overlay caches live in this directory next to the prepared caches.
pub const OVERLAYS_DIR: &str = "overlays";
/// Thumbnail of the default pack, copied from the JAR root by `bta-prepare`.
pub const DEFAULT_THUMBNAIL: &str = "pack.png";

/// Where a pack's files come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackSource {
    Dir(PathBuf),
    Zip(PathBuf),
}

impl PackSource {
    pub fn path(&self) -> &Path {
        match self {
            PackSource::Dir(p) | PackSource::Zip(p) => p,
        }
    }

    /// Relative `/`-separated paths of every regular file, in listing order
    /// (directory walks are sorted by name; zips keep their entry order).
    pub fn files(&self) -> Result<Vec<String>> {
        match self {
            PackSource::Dir(root) => {
                let mut out = vec![];
                walk(root, root, &mut out)?;
                Ok(out)
            }
            PackSource::Zip(path) => {
                let zip = open_zip(path)?;
                Ok(zip
                    .file_names()
                    .filter(|n| !n.ends_with('/'))
                    .map(str::to_owned)
                    .collect())
            }
        }
    }

    /// Contents of `rel` (no leading slash), if the pack has it.
    pub fn read(&self, rel: &str) -> Result<Option<Vec<u8>>> {
        if !safe_rel(rel) {
            return Ok(None);
        }
        match self {
            PackSource::Dir(root) => {
                let p = root.join(rel);
                if !p.is_file() {
                    return Ok(None);
                }
                Ok(Some(
                    std::fs::read(&p).with_context(|| format!("reading {}", p.display()))?,
                ))
            }
            PackSource::Zip(path) => {
                let mut zip = open_zip(path)?;
                let Ok(mut f) = zip.by_name(rel) else {
                    return Ok(None);
                };
                let mut bytes = Vec::with_capacity(f.size().min(64 << 20) as usize);
                f.read_to_end(&mut bytes)
                    .with_context(|| format!("reading {rel} in {}", path.display()))?;
                Ok(Some(bytes))
            }
        }
    }
}

fn open_zip(path: &Path) -> Result<zip::ZipArchive<std::fs::File>> {
    let f = std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    zip::ZipArchive::new(f).with_context(|| format!("reading zip {}", path.display()))
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .with_context(|| format!("listing {}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            walk(root, &p, out)?;
        } else if p.is_file()
            && let Ok(rel) = p.strip_prefix(root)
        {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

/// No absolute paths, drive prefixes or `..` components.
fn safe_rel(rel: &str) -> bool {
    !rel.is_empty()
        && !rel.starts_with('/')
        && !rel.contains('\\')
        && !rel.contains(':')
        && rel
            .split('/')
            .all(|c| !c.is_empty() && c != "." && c != "..")
}

/// `ManifestBase`: what the pack list shows for one pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackManifest {
    pub name: String,
    pub line1: String,
    pub line2: String,
    /// `"?"` for `ManifestFallback`.
    pub pack_version: String,
    /// `-1` when `manifest.json` failed to parse, `0` for legacy `pack.txt` packs.
    pub format: i32,
    pub min_format: i32,
    pub max_format: i32,
}

impl PackManifest {
    /// The JAR's `/manifest.json` (`TexturePackDefault`).
    pub fn default_pack() -> Self {
        Self {
            name: "Default".into(),
            line1: "The default look of Minecraft.".into(),
            line2: String::new(),
            pack_version: "8.0.1".into(),
            format: PACK_FORMAT,
            min_format: PACK_FORMAT,
            max_format: PACK_FORMAT,
        }
    }

    /// `ManifestFallback(name, line1, line2, format)`.
    pub fn fallback(name: &str, line1: &str, line2: &str, format: i32) -> Self {
        Self {
            name: name.into(),
            line1: line1.into(),
            line2: line2.into(),
            pack_version: "?".into(),
            format,
            min_format: format,
            max_format: format,
        }
    }

    /// `Manifest(File, InputStream)`; errors carry `ManifestException` messages.
    pub fn parse(file_name: &str, text: &str) -> std::result::Result<Self, String> {
        if text.is_empty() {
            return Err("File is empty!".into());
        }
        let root: Value = serde_json::from_str(text)
            .map_err(|e| format!("Json Error at line {} column {}", e.line(), e.column()))?;
        let description = root
            .get("description")
            .ok_or("Missing \"description\" Object!")?;
        let description = description
            .as_object()
            .ok_or("\"description\" must be an Object!")?;
        let string = |k: &str| description.get(k).and_then(Value::as_str);
        let int =
            |k: &str, missing: &str, wrong: &str| -> std::result::Result<Option<i32>, String> {
                match description.get(k) {
                    None => Err(missing.to_string()),
                    Some(v) => v
                        .as_f64()
                        .map(|n| Some(n as i32))
                        .ok_or_else(|| wrong.to_string()),
                }
            };
        let name = string("name").unwrap_or(file_name).to_string();
        let line1 = string("line1").unwrap_or_default().to_string();
        let line2 = string("line2").unwrap_or_default().to_string();
        let pack_version = match description.get("packVersion") {
            None => return Err("Missing \"packVersion\" String!".into()),
            Some(v) => v
                .as_str()
                .ok_or("\"packVersion\" must be a String!")?
                .to_string(),
        };
        let format = int(
            "format",
            "Missing \"format\" Integer!",
            "\"format\" must be an Integer!",
        )?
        .unwrap_or_default();
        let min_format = match description.get("min_format") {
            None => format,
            Some(_) => {
                int("min_format", "", "\"min_format\" must be an Integer!")?.unwrap_or_default()
            }
        };
        let max_format = match description.get("max_format") {
            None => min_format,
            Some(_) => {
                int("max_format", "", "\"max_format\" must be an Integer!")?.unwrap_or_default()
            }
        };
        Ok(Self {
            name,
            line1,
            line2,
            pack_version,
            format,
            min_format,
            max_format,
        })
    }

    /// `manifest.format == -1`: the manifest itself is broken.
    pub fn is_broken(&self) -> bool {
        self.format == -1
    }

    /// `minFormat <= 4 && 4 <= maxFormat` (otherwise the list says "Outdated pack!").
    pub fn is_compatible(&self) -> bool {
        !self.is_broken() && self.min_format <= PACK_FORMAT && PACK_FORMAT <= self.max_format
    }
}

/// One entry of `TexturePackList.availableTexturePacks`.
#[derive(Clone, Debug)]
pub struct AssetPack {
    /// `TexturePack.fileName`: what the selection is saved as.
    pub file_name: String,
    pub source: PackSource,
    pub manifest: PackManifest,
    /// Decoded `pack.png`, if any.
    pub thumbnail: Option<RgbaImage>,
    /// Changes whenever any file of the pack changes (overlay cache key).
    pub fingerprint: u64,
}

impl AssetPack {
    /// `TexturePackCustom(file)` + `readTexturePackManifest()`; `None` when `path` is
    /// not a pack (`TexturePackList.isTexturePack`).
    pub fn open(path: &Path) -> Option<Self> {
        let file_name = path.file_name()?.to_string_lossy().into_owned();
        let source = if path.is_dir() {
            if !path.join("pack.txt").exists() && !path.join("manifest.json").exists() {
                return None;
            }
            PackSource::Dir(path.to_path_buf())
        } else if file_name.to_lowercase().ends_with(".zip") && path.is_file() {
            PackSource::Zip(path.to_path_buf())
        } else {
            return None;
        };
        let manifest = match source.read("manifest.json") {
            Ok(Some(bytes)) => {
                let text = String::from_utf8_lossy(&bytes);
                match PackManifest::parse(&file_name, text.trim_start_matches('\u{feff}')) {
                    Ok(m) => m,
                    Err(e) => {
                        tracing::warn!("asset pack {file_name}: manifest error: {e}");
                        PackManifest::fallback(&file_name, &format!("Manifest Error: {e}"), "", -1)
                    }
                }
            }
            Ok(None) => {
                let text = source
                    .read("pack.txt")
                    .ok()
                    .flatten()
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                    .unwrap_or_default();
                let mut lines = text.lines();
                let line1 = lines.next().unwrap_or_default();
                let line2 = lines.next().unwrap_or_default();
                PackManifest::fallback(&file_name, line1, line2, 0)
            }
            Err(e) => {
                tracing::warn!("asset pack {file_name}: {e:#}");
                PackManifest::fallback(&file_name, "Manifest Error", "", -1)
            }
        };
        let thumbnail = source
            .read("pack.png")
            .ok()
            .flatten()
            .and_then(|b| RgbaImage::decode_png(&b).ok());
        let fingerprint = fingerprint(&source);
        Some(Self {
            file_name,
            source,
            manifest,
            thumbnail,
            fingerprint,
        })
    }
}

fn fingerprint(source: &PackSource) -> u64 {
    let mut h = rustc_hash::FxHasher::default();
    let mut stamp = |p: &Path, rel: &str| {
        h.write(rel.as_bytes());
        if let Ok(m) = std::fs::metadata(p) {
            h.write_u64(m.len());
            if let Ok(t) = m.modified()
                && let Ok(d) = t.duration_since(std::time::UNIX_EPOCH)
            {
                h.write_u128(d.as_nanos());
            }
        }
    };
    match source {
        PackSource::Zip(p) => stamp(p, ""),
        PackSource::Dir(root) => {
            for rel in source.files().unwrap_or_default() {
                stamp(&root.join(&rel), &rel);
            }
        }
    }
    h.finish()
}

/// `TexturePackList.updateAvailableTexturePacks()` over `dir` (sorted by file name).
pub fn scan_asset_packs(dir: &Path) -> Vec<AssetPack> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let mut paths: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    paths.iter().filter_map(|p| AssetPack::open(p)).collect()
}

/// The Default pack's `pack.png` from the prepared cache (absent in caches made
/// before it was extracted).
pub fn default_thumbnail(cache_dir: &Path) -> Option<RgbaImage> {
    let bytes = std::fs::read(cache_dir.join(DEFAULT_THUMBNAIL)).ok()?;
    RgbaImage::decode_png(&bytes).ok()
}

/// `selected` file names (lowest priority first) resolved against `available`.
pub fn select_packs<'a>(available: &'a [AssetPack], selected: &[String]) -> Vec<&'a AssetPack> {
    let mut out: Vec<&AssetPack> = vec![];
    for name in selected {
        if let Some(p) = available.iter().find(|p| &p.file_name == name)
            && !out.iter().any(|q| q.file_name == p.file_name)
        {
            out.push(p);
        }
    }
    out
}

/// Cache-relative paths a pack may replace. The JAR-root character table and
/// Prism sound mirror are outside the pack's resources.
fn overridable(rel: &str) -> bool {
    rel.starts_with("assets/") || rel.starts_with("bg/")
}

const SOUND_EVENTS: &str = "assets/minecraft/sounds/sounds.json";
const LEGACY_SOUNDS: &str = "assets/minecraft/sounds/mojangSounds.json";

fn texture_path(rel: &str) -> Option<&str> {
    rel.strip_prefix("assets/")?
        .split_once('/')?
        .1
        .strip_prefix("textures/")
}

fn stitched_texture(path: &str) -> bool {
    [
        "block/",
        "item/",
        "particle/",
        "art/",
        "gui/sprites/",
        "gui/sign/",
    ]
    .iter()
    .any(|prefix| path.starts_with(prefix))
}

/// Which derived binaries a set of overridden paths invalidates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Rebuild {
    atlas: bool,
    models: bool,
    gameplay: bool,
    ui: bool,
}

impl Rebuild {
    fn of<'a>(paths: impl IntoIterator<Item = &'a String>) -> Self {
        let mut r = Rebuild::default();
        for p in paths {
            r.atlas |= texture_path(p).is_some_and(|name| name.starts_with("block/"));
            let Some(a) = p.strip_prefix("assets/minecraft/") else {
                r.ui |= p.starts_with("bg/");
                continue;
            };
            r.models |= a.starts_with("models/") && !a.starts_with("models/entity/");
            r.gameplay |= a.starts_with("textures/colormap/")
                || a == "textures/gui/title/splashes.txt"
                || a.starts_with("sounds/") && a.ends_with(".json");
            r.ui |= a.starts_with("textures/gui/")
                || a.starts_with("textures/entity/")
                || a.starts_with("models/entity/");
        }
        r
    }
}

/// Overlay directory for `packs` over `base` (the prepared cache itself when no
/// packs are selected), building it on first use. Active clients may still read earlier overlays.
pub fn overlay_cache(base: &Path, packs: &[&AssetPack]) -> Result<PathBuf> {
    themed_overlay_cache(base, packs, None)
}

pub fn themed_overlay_cache(
    base: &Path,
    packs: &[&AssetPack],
    theme: Option<&str>,
) -> Result<PathBuf> {
    if theme.is_none() && packs.is_empty() {
        return Ok(base.to_path_buf());
    }
    let root = base
        .parent()
        .context("prepared cache has no parent directory")?
        .join(OVERLAYS_DIR);
    let mut h = rustc_hash::FxHasher::default();
    h.write(b"holiday-textures-v4");
    h.write(theme.unwrap_or("").as_bytes());
    h.write(base.file_name().unwrap_or_default().as_encoded_bytes());
    h.write(paths::ready_stamp_contents().as_bytes());
    for p in packs {
        h.write(p.file_name.as_bytes());
        h.write_u64(p.fingerprint);
    }
    let key = format!("{:016x}", h.finish());
    let dir = root.join(&key);
    if dir.join(paths::READY_STAMP).is_file() {
        return Ok(dir);
    }
    std::fs::create_dir_all(&root)?;
    static NEXT_STAGING: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let staging = loop {
        let id = NEXT_STAGING.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = root.join(format!("{key}.tmp-{}-{id}", std::process::id()));
        match std::fs::create_dir(&path) {
            Ok(()) => break path,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    };
    let built = build_overlay(base, packs, theme, &staging);
    if let Err(e) = built {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&staging, &dir) {
        let _ = std::fs::remove_dir_all(&staging);
        if !dir.join(paths::READY_STAMP).is_file() {
            return Err(e).context("publishing the asset pack overlay");
        }
    }
    Ok(dir)
}

fn build_overlay(base: &Path, packs: &[&AssetPack], theme: Option<&str>, out: &Path) -> Result<()> {
    let prefix = theme.map(|name| format!("holidays/{name}/"));
    let builtin = if theme.is_some() {
        let manifest: bta_core::registry::PreparedManifest =
            serde_json::from_slice(&std::fs::read(base.join(paths::MANIFEST_FILE))?)?;
        Some(PackSource::Zip(manifest.jar_path.into()))
    } else {
        None
    };
    let mut owner = BTreeMap::new();
    let mut generated = BTreeMap::new();
    let mut metadata = FxHashMap::default();
    let mut sound_layers = Vec::new();
    for (source, is_builtin) in builtin
        .iter()
        .map(|s| (s, true))
        .chain(packs.iter().map(|p| (&p.source, false)))
    {
        let files = source.files()?;
        let mut sidecars = FxHashMap::default();
        let mut sound_events = None;
        let ordinary = files
            .iter()
            .filter(|_| !is_builtin)
            .map(|path| (path.as_str(), path));
        let themed = files
            .iter()
            .filter_map(|path| Some((path.strip_prefix(prefix.as_deref()?)?, path)));
        let layer: Vec<_> = ordinary.chain(themed).collect();
        for (rel, png) in pack_atlas::slice_layer(base, source, &layer)? {
            owner.insert(rel.clone(), (source, None));
            generated.insert(rel, png);
        }
        for (rel, path) in layer {
            if !overridable(rel) || !safe_rel(rel) {
                continue;
            }
            if rel == SOUND_EVENTS {
                sound_events = Some(path.clone());
            }
            if let Some(png) = rel.strip_suffix(".mcmeta")
                && png.ends_with(".png")
                && texture_path(png).is_some()
            {
                sidecars.insert(png.to_owned(), path.clone());
            } else {
                generated.remove(rel);
                owner.insert(rel.to_owned(), (source, Some(path.clone())));
            }
        }
        metadata.insert(source.path(), sidecars);
        if let Some(path) = sound_events {
            sound_layers.push((source, path));
        }
    }
    let rebuild = Rebuild::of(owner.keys());
    std::fs::create_dir_all(out)?;
    let tops: BTreeSet<String> = owner
        .keys()
        .filter_map(|r| r.split('/').next())
        .map(str::to_owned)
        .collect();
    for e in std::fs::read_dir(base)? {
        let e = e?;
        let name = e.file_name().to_string_lossy().into_owned();
        let src = e.path();
        let dst = out.join(&name);
        if name == paths::READY_STAMP {
            continue;
        }
        let derived = match name.as_str() {
            paths::ATLAS_BIN => rebuild.atlas,
            paths::MODELS_BIN => rebuild.models,
            paths::GAMEPLAY_ASSETS_BIN => rebuild.gameplay,
            paths::UI_ASSETS_BIN => rebuild.ui,
            _ => false,
        };
        if derived {
            continue;
        }
        if src.is_dir() && !tops.contains(&name) && !overridable(&format!("{name}/")) {
            link_dir(&src, &dst)?;
        } else if src.is_dir() {
            mirror(&src, &dst)?;
        } else {
            link_file(&src, &dst)?;
        }
    }
    for (rel, (source, path)) in &owner {
        let dst = out.join(rel);
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if let Some(path) = path {
            install_resource(source, path, &dst)?;
        } else {
            remove_resource(&dst)?;
            std::fs::write(&dst, &generated[rel])?;
        }
        if rel.ends_with(".png")
            && let Some(texture) = texture_path(rel)
        {
            let meta_dst = out.join(format!("{rel}.mcmeta"));
            if let Some(meta) = metadata[source.path()].get(rel) {
                install_resource(source, meta, &meta_dst)?;
            } else if stitched_texture(texture) {
                // An atlas only uses the supplying pack's metadata. Standalone
                // textures can also use the built-in sidecar linked above.
                remove_resource(&meta_dst)?;
            }
        }
    }
    // TooltipElement.reloadStyles visits the selected packs in reverse order,
    // then the built-in pack. A style list can clear the accumulated entries.
    const STYLE_LIST: &str = "assets/minecraft/textures/gui/sprites/tooltip/styles.json";
    if owner.contains_key(STYLE_LIST) {
        let mut ids = vec!["default".to_owned()];
        let mut merge = |bytes: &[u8]| {
            let Ok(list) = crate::json_util::parse_lenient::<Value>(bytes) else {
                return;
            };
            if list["replace"].as_bool() == Some(true) {
                ids.clear();
            }
            for id in list["styles"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                if !ids.iter().any(|s| s == id) {
                    ids.push(id.to_owned());
                }
            }
        };
        for pack in packs.iter().rev() {
            if let Some(bytes) = pack.source.read(STYLE_LIST)? {
                merge(&bytes);
            }
        }
        if let Ok(bytes) = std::fs::read(base.join(STYLE_LIST)) {
            merge(&bytes);
        }
        std::fs::write(
            out.join(STYLE_LIST),
            serde_json::to_vec(&serde_json::json!({"replace":true,"styles":ids}))?,
        )?;
    }
    rebuild_derived(
        base,
        out,
        rebuild,
        owner
            .keys()
            .filter_map(|path| {
                let stem = path
                    .strip_prefix("assets/minecraft/models/")?
                    .strip_suffix(".json")?;
                Some(format!("minecraft:{stem}"))
            })
            .collect(),
        &sound_layers,
        owner.contains_key(LEGACY_SOUNDS),
    )?;
    let manifest: Vec<_> = packs
        .iter()
        .map(|p| serde_json::json!({"file": p.file_name, "path": p.source.path()}))
        .collect();
    std::fs::write(
        out.join("overlay.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "base": base,
            "packs": manifest,
            "overrides": owner.len(),
        }))?,
    )?;
    std::fs::write(out.join(paths::READY_STAMP), paths::ready_stamp_contents())?;
    Ok(())
}

fn remove_resource(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("removing {}", path.display())),
    }
}

fn install_resource(source: &PackSource, path: &str, dst: &Path) -> Result<()> {
    let bytes = source
        .read(path)?
        .with_context(|| format!("{path} vanished from {}", source.path().display()))?;
    remove_resource(dst)?;
    std::fs::write(dst, bytes)?;
    Ok(())
}

fn rebuild_derived(
    base: &Path,
    out: &Path,
    r: Rebuild,
    changed_models: BTreeSet<String>,
    sound_layers: &[(&PackSource, String)],
    legacy_overridden: bool,
) -> Result<()> {
    let assets = out.join(paths::ASSETS_DIR);
    if r.atlas {
        let atlas = crate::atlas::bake_namespaced_block_atlas(&out.join("assets"))
            .context("baking the block atlas with asset packs")?;
        crate::write_bin(&out.join(paths::ATLAS_BIN), &atlas)?;
    }
    if r.models {
        let lib = crate::ModelLibrary::load_dir(&assets.join("models"))?;
        if !lib.errors.is_empty() {
            let registry = crate::read_bin(&base.join(paths::REGISTRY_BIN))
                .context("reading block model bindings")?;
            lib.validate_dispatcher_models(&registry)?;
        }
        crate::write_bin(&out.join(paths::MODELS_BIN), &lib.resolve_all())?;
        std::fs::write(
            out.join(paths::MODEL_DISPLAY_OVERRIDES),
            serde_json::to_vec(&lib.display_overrides(&changed_models))?,
        )?;
    }
    if r.gameplay {
        let mut g: GameplayAssetsIndex = crate::read_bin(&base.join(paths::GAMEPLAY_ASSETS_BIN))?;
        g.colormaps = crate::Colormaps::decode_dir(&assets.join("textures/colormap"))?;
        if let Ok(text) = std::fs::read_to_string(out.join(paths::SPLASHES_TXT)) {
            g.splashes = text
                .lines()
                .map(|line| line.trim_matches(|c| c <= ' '))
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect();
        }
        for (source, path) in sound_layers {
            if let Some(bytes) = source.read(path)?
                && let Err(error) = crate::sounds::merge_sounds_json(
                    &mut g.sounds.events,
                    &String::from_utf8_lossy(&bytes),
                )
            {
                tracing::warn!("{}: {path}: {error:#}", source.path().display());
            }
        }
        if legacy_overridden {
            g.sounds.legacy_files = crate::SoundIndex::read_legacy_files(&out.join(LEGACY_SOUNDS));
        }
        crate::write_bin(&out.join(paths::GAMEPLAY_ASSETS_BIN), &g)?;
    }
    if r.ui {
        let textures = assets.join("textures");
        let ui = (
            crate::GuiSprites::load(&textures, &out.join(paths::BACKGROUNDS_DIR)),
            crate::EntityGeoLibrary::load(&assets.join("models/entity"), &textures.join("entity")),
        );
        crate::write_bin(&out.join(paths::UI_ASSETS_BIN), &ui)?;
    }
    Ok(())
}

/// Real directories with linked files, so directory walks (`file_type()`) see them.
fn mirror(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let (s, d) = (e.path(), dst.join(e.file_name()));
        if s.is_dir() {
            mirror(&s, &d)?;
        } else {
            link_file(&s, &d)?;
        }
    }
    Ok(())
}

fn link_file(src: &Path, dst: &Path) -> Result<()> {
    if std::fs::hard_link(src, dst).is_ok() {
        return Ok(());
    }
    std::fs::copy(src, dst).with_context(|| format!("copying {}", src.display()))?;
    Ok(())
}

fn link_dir(src: &Path, dst: &Path) -> Result<()> {
    #[cfg(unix)]
    if std::os::unix::fs::symlink(src, dst).is_ok() {
        return Ok(());
    }
    mirror(src, dst)
}

/// One `LanguageSeeker` entry (`lang_info.json`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguagePack {
    pub id: String,
    pub name: String,
    pub region: Option<String>,
    pub credits: Vec<String>,
    /// `None` for the built-in `Language.Default`.
    pub source: Option<PackSource>,
}

impl LanguagePack {
    /// `Language.Default`: en_US from the JAR.
    pub fn default_language() -> Self {
        Self {
            id: "en_US".into(),
            name: "English".into(),
            region: Some("US".into()),
            credits: vec!["Mojang".into(), "jonkadelic".into(), "skydeckagogo".into()],
            source: None,
        }
    }

    pub fn is_default(&self) -> bool {
        self.source.is_none()
    }

    /// `name (region)` as the language list shows it.
    pub fn display_name(&self) -> String {
        match &self.region {
            Some(r) => format!("{} ({r})", self.name),
            None => self.name.clone(),
        }
    }

    fn open(path: &Path) -> Option<Self> {
        let source = if path.is_dir() {
            PackSource::Dir(path.to_path_buf())
        } else if path.extension().is_some_and(|e| e == "zip") && path.is_file() {
            PackSource::Zip(path.to_path_buf())
        } else {
            return None;
        };
        let bytes = match source.read("lang_info.json") {
            Ok(Some(b)) => b,
            Ok(None) => {
                if matches!(source, PackSource::Zip(_)) {
                    tracing::warn!(
                        "language pack {} is missing a `lang_info.json` file",
                        path.display()
                    );
                }
                return None;
            }
            Err(e) => {
                tracing::warn!("language pack {}: {e:#}", path.display());
                return None;
            }
        };
        let text = String::from_utf8_lossy(&bytes);
        let json: Value = match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("language pack {}: lang_info.json: {e}", path.display());
                return None;
            }
        };
        let s = |k: &str| json.get(k).and_then(Value::as_str).map(str::to_owned);
        let credits = json
            .get("credits")
            .and_then(Value::as_array)?
            .iter()
            .filter_map(|v| match v {
                Value::String(s) => Some(s.clone()),
                Value::Null => None,
                other => Some(other.to_string()),
            })
            .collect();
        Some(Self {
            id: s("id")?,
            name: s("name")?,
            region: s("region"),
            credits,
            source: Some(source),
        })
    }

    /// Merge this pack over `default` (`Language.translateKey` falls back to
    /// `Language.Default` for keys the pack lacks).
    pub fn apply(&self, default: &Lang) -> Result<Lang> {
        let mut lang = default.clone();
        let Some(source) = &self.source else {
            return Ok(lang);
        };
        for rel in source.files()? {
            if !rel.ends_with(".lang") {
                continue;
            }
            match source.read(&rel) {
                Ok(Some(bytes)) => lang.parse_into(&String::from_utf8_lossy(&bytes)),
                Ok(None) => {}
                Err(e) => tracing::warn!("language {}: {rel}: {e:#}", self.id),
            }
        }
        Ok(lang)
    }
}

/// `LanguageSeeker.getAvailableLanguages()`: the default language, then every pack
/// in `dir` (sorted by file name).
pub fn scan_language_packs(dir: &Path) -> Vec<LanguagePack> {
    let mut out = vec![LanguagePack::default_language()];
    if let Ok(rd) = std::fs::read_dir(dir) {
        let mut paths: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        paths.sort();
        out.extend(paths.iter().filter_map(|p| LanguagePack::open(p)));
    }
    out
}

/// `LanguageSeeker.seek(id)`: the first pack with that id, a name and credits;
/// `en_US` (and anything unknown) is the default language.
pub fn find_language(dir: &Path, id: &str) -> LanguagePack {
    if id == "en_US" {
        return LanguagePack::default_language();
    }
    scan_language_packs(dir)
        .into_iter()
        .skip(1)
        .find(|l| l.id == id && !l.credits.is_empty())
        .unwrap_or_else(LanguagePack::default_language)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "bta-packs-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn pack_manifests_layers_and_atlases() {
        {
            let root = tmp("sound-layers");
            let base = root.join("v/base");
            std::fs::create_dir_all(&base).unwrap();
            let original = r#"{
            "append":{"subtitle":"base","sounds":["base.ogg"]},
            "replace":{"subtitle":"discard","sounds":["discard.ogg"]},
            "untouched":{"sounds":["untouched.ogg"]}
        }"#;
            crate::write_bin(
                &base.join(paths::GAMEPLAY_ASSETS_BIN),
                &GameplayAssetsIndex {
                    sounds: crate::SoundIndex {
                        events: crate::sounds::parse_sounds_json(original).unwrap(),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )
            .unwrap();
            std::fs::write(base.join(paths::FONT_TXT), b"built-in").unwrap();

            let pack = |name: &str, json: &str| {
                let source = root.join(name);
                let events = source.join(SOUND_EVENTS);
                std::fs::create_dir_all(events.parent().unwrap()).unwrap();
                std::fs::write(events, json).unwrap();
                std::fs::write(source.join(paths::FONT_TXT), b"overlaid").unwrap();
                std::fs::write(
                    source.join("manifest.json"),
                    r#"{"description":{"packVersion":"1","format":4}}"#,
                )
                .unwrap();
                AssetPack::open(&source).unwrap()
            };
            let low = pack(
                "low",
                r#"{
                "append":{"subtitle":"low","sounds":["low.ogg"]},
                "replace":{"sounds":["discard-low.ogg"]},
                "low-only":{"sounds":["unique.ogg"]}
            }"#,
            );
            let high = pack(
                "high",
                r#"{
                "append":{"sounds":["high.ogg"]},
                "replace":{"replace":true,"sounds":["replacement.ogg"]}
            }"#,
            );
            let overlay = overlay_cache(&base, &[&low, &high]).unwrap();
            let index: GameplayAssetsIndex =
                crate::read_bin(&overlay.join(paths::GAMEPLAY_ASSETS_BIN)).unwrap();
            let events = index.sounds.events;
            let sounds = |name| {
                events
                    .get(name)
                    .unwrap()
                    .sounds
                    .iter()
                    .map(|sound| sound.name.as_str())
                    .collect::<Vec<_>>()
            };
            assert_eq!(sounds("append"), ["base.ogg", "low.ogg", "high.ogg"]);
            assert_eq!(events["append"].subtitle(), Some("low"));
            assert_eq!(sounds("replace"), ["replacement.ogg"]);
            assert_eq!(events["replace"].subtitle(), None);
            assert_eq!(sounds("low-only"), ["unique.ogg"]);
            assert_eq!(sounds("untouched"), ["untouched.ogg"]);
            assert_eq!(
                std::fs::read(overlay.join(paths::FONT_TXT)).unwrap(),
                b"built-in"
            );
            std::fs::remove_dir_all(root).unwrap();
        }
        {
            let m = PackManifest::parse(
                "x.zip",
                r#"{"description":{"name":"Pack","line1":"a","packVersion":"1.0","format":4}}"#,
            )
            .unwrap();
            assert_eq!(
                (m.name.as_str(), m.line1.as_str(), m.line2.as_str()),
                ("Pack", "a", "")
            );
            assert_eq!((m.format, m.min_format, m.max_format), (4, 4, 4));
            assert!(m.is_compatible());
            let m = PackManifest::parse(
                "x.zip",
                r#"{"description":{"packVersion":"1","format":2,"max_format":5}}"#,
            )
            .unwrap();
            assert_eq!(m.name, "x.zip");
            assert_eq!((m.min_format, m.max_format), (2, 5));
            assert!(m.is_compatible());
            let old = PackManifest::parse("x", r#"{"description":{"packVersion":"1","format":3}}"#)
                .unwrap();
            assert!(!old.is_compatible() && !old.is_broken());
            assert_eq!(
                PackManifest::parse("x", r#"{"description":{"format":4}}"#).unwrap_err(),
                "Missing \"packVersion\" String!"
            );
            assert_eq!(
                PackManifest::parse("x", "{}").unwrap_err(),
                "Missing \"description\" Object!"
            );
            assert_eq!(PackManifest::parse("x", "").unwrap_err(), "File is empty!");
            assert!(!PackManifest::fallback("x", "", "", 0).is_compatible());
            assert!(PackManifest::default_pack().is_compatible());
        }
        {
            let root = tmp("scan");
            let packs = root.join("texturepacks");
            std::fs::create_dir_all(packs.join("b_dir/assets/minecraft/textures/gui")).unwrap();
            std::fs::write(packs.join("b_dir/pack.txt"), "Line one\nLine two\n").unwrap();
            std::fs::write(
                packs.join("b_dir/assets/minecraft/textures/gui/a.png"),
                b"dir",
            )
            .unwrap();
            std::fs::create_dir_all(packs.join("not_a_pack")).unwrap();
            {
                let f = std::fs::File::create(packs.join("a.ZIP")).unwrap();
                let mut z = zip::ZipWriter::new(f);
                let o = zip::write::SimpleFileOptions::default();
                z.start_file("manifest.json", o).unwrap();
                std::io::Write::write_all(
                    &mut z,
                    br#"{"description":{"name":"Zip","packVersion":"2","format":4}}"#,
                )
                .unwrap();
                for (p, b) in [
                    ("assets/minecraft/textures/gui/a.png", &b"zip"[..]),
                    ("assets/minecraft/textures/gui/new.png", b"new"),
                    ("assets/../evil", b"x"),
                    ("ready.stamp", b"x"),
                ] {
                    z.start_file(p, o).unwrap();
                    std::io::Write::write_all(&mut z, b).unwrap();
                }
                z.finish().unwrap();
            }
            let found = scan_asset_packs(&packs);
            let names: Vec<_> = found.iter().map(|p| p.file_name.as_str()).collect();
            assert_eq!(names, ["a.ZIP", "b_dir"]);
            assert_eq!(found[0].manifest.name, "Zip");
            assert_eq!(found[1].manifest.line1, "Line one");
            assert_eq!(found[1].manifest.format, 0);

            let base = root.join("cache/v/abc");
            std::fs::create_dir_all(base.join("assets/minecraft/textures/gui")).unwrap();
            std::fs::create_dir_all(base.join("sounds")).unwrap();
            std::fs::write(base.join("assets/minecraft/textures/gui/a.png"), b"base").unwrap();
            std::fs::write(base.join("assets/minecraft/textures/gui/b.png"), b"keep").unwrap();
            std::fs::write(base.join("sounds/s.ogg"), b"ogg").unwrap();
            std::fs::write(base.join("manifest.json"), b"{}").unwrap();
            std::fs::write(base.join(paths::READY_STAMP), paths::ready_stamp_contents()).unwrap();

            // b_dir selected last = highest priority.
            let sel = select_packs(&found, &["a.ZIP".into(), "b_dir".into(), "gone".into()]);
            assert_eq!(sel.len(), 2);
            let dir = overlay_cache(&base, &sel).unwrap();
            assert!(dir.starts_with(root.join("cache/v/overlays")));
            let read = |r: &str| std::fs::read(dir.join(r)).unwrap();
            assert_eq!(read("assets/minecraft/textures/gui/a.png"), b"dir");
            assert_eq!(read("assets/minecraft/textures/gui/new.png"), b"new");
            assert_eq!(read("assets/minecraft/textures/gui/b.png"), b"keep");
            assert_eq!(read("sounds/s.ogg"), b"ogg");
            assert_eq!(
                read(paths::READY_STAMP),
                paths::ready_stamp_contents().as_bytes()
            );
            // The prepared cache and the user's packs are untouched.
            assert_eq!(
                std::fs::read(base.join("assets/minecraft/textures/gui/a.png")).unwrap(),
                b"base"
            );
            assert!(!root.join("cache/v/evil").exists());
            assert_eq!(overlay_cache(&base, &sel).unwrap(), dir);
            assert_eq!(overlay_cache(&base, &[]).unwrap(), base);

            // Reordering builds a new overlay without removing another active client's assets.
            let sel2 = select_packs(&found, &["b_dir".into(), "a.ZIP".into()]);
            let dir2 = overlay_cache(&base, &sel2).unwrap();
            assert_ne!(dir, dir2);
            assert!(dir.is_dir());
            assert_eq!(
                std::fs::read(dir2.join("assets/minecraft/textures/gui/a.png")).unwrap(),
                b"zip"
            );
            let _ = std::fs::remove_dir_all(&root);
        }
        {
            let root = tmp("texture-metadata");
            let base = root.join("cache/base");
            let packs = root.join("packs");
            let lower = packs.join("lower");
            let higher = packs.join("higher");
            let png = "assets/minecraft/textures/block/test.png";
            let standalone = "assets/minecraft/textures/misc/test.png";
            let lower_only = "assets/minecraft/textures/misc/lower_only.png";
            let meta = |path: &str| format!("{path}.mcmeta");
            let write = |root: &Path, path: &str, bytes: &[u8]| {
                let path = root.join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, bytes).unwrap();
            };
            let animations = |dir: &Path| {
                crate::read_bin::<crate::atlas::BlockTextureArray>(&dir.join(paths::ATLAS_BIN))
                    .unwrap()
                    .animations
            };
            let mut strip = Vec::new();
            let hd =
                image::RgbaImage::from_fn(64, 128, |x, y| image::Rgba([y as u8, x as u8, 0, 255]));
            hd.write_to(
                &mut std::io::Cursor::new(&mut strip),
                image::ImageFormat::Png,
            )
            .unwrap();
            for pack in [&lower, &higher] {
                write(pack, "pack.txt", b"Synthetic pack");
            }
            write(&base, png, &strip);
            write(&base, &meta(png), br#"{"animation":{"frametime":8}}"#);
            write(&base, standalone, &strip);
            write(&base, &meta(standalone), b"built-in standalone metadata");
            write(&lower, png, &strip);
            write(&lower, &meta(png), br#"{"animation":{"frametime":3}}"#);
            write(&lower, &meta(standalone), b"lower standalone metadata");
            write(&lower, &meta(lower_only), b"lower standalone metadata");
            write(&higher, standalone, &strip);
            write(&higher, lower_only, &strip);
            write(&higher, &meta(png), br#"{"animation":{"frametime":7}}"#);

            let found = scan_asset_packs(&packs);
            let selected = select_packs(&found, &["lower".into(), "higher".into()]);
            assert_eq!(selected.len(), 2);
            let overlay = overlay_cache(&base, &selected).unwrap();
            let animation = animations(&overlay).remove(0);
            assert_eq!(animation.frame_time, 3);
            assert_eq!(animation.frames_rgba, *hd.as_raw());
            assert_eq!(
                std::fs::read(overlay.join(meta(standalone))).unwrap(),
                b"built-in standalone metadata"
            );
            assert!(!overlay.join(meta(lower_only)).exists());

            // Replacing the strip without a sidecar removes both selected and built-in metadata.
            write(&higher, png, &strip);
            std::fs::remove_file(higher.join(meta(png))).unwrap();
            let found = scan_asset_packs(&packs);
            let selected = select_packs(&found, &["lower".into(), "higher".into()]);
            let overlay = overlay_cache(&base, &selected).unwrap();
            assert!(animations(&overlay).is_empty());
            assert!(!overlay.join(meta(png)).exists());
            assert!(base.join(meta(png)).is_file());
            let atlas: crate::atlas::BlockTextureArray =
                crate::read_bin(&overlay.join(paths::ATLAS_BIN)).unwrap();
            let pixels = atlas.layer_rgba(atlas.layer("block/test"));
            assert_eq!(pixels, hd.as_raw());
            let _ = std::fs::remove_dir_all(root);
        }
        {
            use std::io::{Cursor, Write};

            let root = tmp("pack-atlas");
            let base = root.join("cache/base");
            let packs = root.join("packs");
            let lower = packs.join("lower");
            let write = |root: &Path, path: &str, bytes: &[u8]| {
                let path = root.join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, bytes).unwrap();
            };
            let png = |width, height, halves: ([u8; 4], [u8; 4])| {
                let mut bytes = Cursor::new(Vec::new());
                image::RgbaImage::from_fn(width, height, |x, _| {
                    image::Rgba(if x < width / 2 { halves.0 } else { halves.1 })
                })
                .write_to(&mut bytes, image::ImageFormat::Png)
                .unwrap();
                bytes.into_inner()
            };
            let red = [17, 222, 111, 255];
            let blue = [100, 34, 244, 255];
            let green = [7, 205, 9, 255];
            let sheet = png(32, 16, (red, blue));
            let explicit = png(16, 16, (green, green));
            let stone = "assets/minecraft/textures/block/stone.png";
            let apple = "assets/minecraft/textures/item/food_apple.png";
            write(&base, "terrain.tiles", b"size=2x1\n0,0=stone\n1,0=bricks\n");
            write(&base, stone, &explicit);
            write(&lower, "pack.txt", b"Legacy resource pack");
            write(&lower, "terrain.png", &sheet);
            write(&lower, "gui/items.png", &sheet);
            write(&lower, "items.tiles", b"size=2x1\n0,0=food_apple\n");
            write(&lower, apple, &explicit);
            let zip = std::fs::File::create(packs.join("higher.zip")).unwrap();
            let mut zip = zip::ZipWriter::new(zip);
            let opts = zip::write::SimpleFileOptions::default();
            for (path, bytes) in [
                ("pack.txt", b"ZIP namespace".as_slice()),
                (
                    "assets/test/textures/block/composite.tiles",
                    b"0,0=panels/wide <2,1>\n",
                ),
                ("assets/test/textures/block/composite.png", &sheet),
                (
                    "assets/minecraft/textures/item/composite.tiles",
                    b"1,0=food_apple\n",
                ),
                ("assets/minecraft/textures/item/composite.png", &sheet),
            ] {
                zip.start_file(path, opts).unwrap();
                zip.write_all(bytes).unwrap();
            }
            zip.finish().unwrap();
            let scanned = scan_asset_packs(&packs);
            let lower = scanned.iter().find(|p| p.file_name == "lower").unwrap();
            let higher = scanned
                .iter()
                .find(|p| p.file_name == "higher.zip")
                .unwrap();
            let overlay = overlay_cache(&base, &[lower, higher]).unwrap();
            assert_eq!(
                RgbaImage::load(&overlay.join(stone)).unwrap().rgba[..4],
                red
            );
            assert_eq!(
                RgbaImage::load(&overlay.join(apple)).unwrap().rgba[..4],
                blue
            );
            let wide = RgbaImage::load(&overlay.join("assets/test/textures/block/panels/wide.png"))
                .unwrap();
            assert_eq!((wide.width, wide.height), (32, 16));
            assert_eq!(wide.rgba[..4], red);
            assert_eq!(wide.rgba[64..68], blue);
            let atlas: crate::atlas::BlockTextureArray =
                crate::read_bin(&overlay.join(paths::ATLAS_BIN)).unwrap();
            assert_ne!(atlas.layer("test:block/panels/wide"), 0);
            assert_eq!(
                atlas.layer_rgba(atlas.layer("minecraft:block/stone"))[..4],
                red
            );
            assert_eq!(RgbaImage::load(&base.join(stone)).unwrap().rgba[..4], green);
            let reverse = overlay_cache(&base, &[higher, lower]).unwrap();
            assert_eq!(
                RgbaImage::load(&reverse.join(apple)).unwrap().rgba[..4],
                green
            );
        }
    }

    #[test]
    fn language_packs_seek_and_fall_back() {
        let root = tmp("lang");
        let d = root.join("fr");
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(
            d.join("lang_info.json"),
            r#"{"id":"fr_FR","name":"Français","region":"France","credits":["A","B"]}"#,
        )
        .unwrap();
        std::fs::write(d.join("sub/tile.lang"), "tile.stone.name=Pierre\n").unwrap();
        let e = root.join("empty");
        std::fs::create_dir_all(&e).unwrap();
        std::fs::write(
            e.join("lang_info.json"),
            r#"{"id":"xx_XX","name":"Empty","credits":[]}"#,
        )
        .unwrap();
        let all = scan_language_packs(&root);
        let ids: Vec<_> = all.iter().map(|l| l.id.as_str()).collect();
        assert_eq!(ids, ["en_US", "xx_XX", "fr_FR"]);
        assert_eq!(all[2].display_name(), "Français (France)");
        assert_eq!(all[1].display_name(), "Empty");
        assert!(find_language(&root, "xx_XX").is_default());
        assert!(find_language(&root, "missing").is_default());
        let fr = find_language(&root, "fr_FR");
        let mut base = Lang::default();
        base.parse_into("tile.stone.name=Stone\ntile.dirt.name=Dirt\n");
        let l = fr.apply(&base).unwrap();
        assert_eq!(l.name_of("tile.stone"), "Pierre");
        assert_eq!(l.name_of("tile.dirt"), "Dirt");
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// Overlay against the real prepared cache (`cargo test -p bta-assets -- --ignored`).
#[cfg(test)]
mod live {
    use super::*;

    #[test]
    #[ignore = "needs a prepared BTA 8.0.1 cache"]
    fn overlay_of_real_cache_loads() {
        let Some(real) = paths::current_cache_dir(&paths::version_root()) else {
            return;
        };
        let root = std::env::temp_dir().join(format!("bta-packs-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let base = root.join("v/base");
        std::fs::create_dir_all(base.parent().unwrap()).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real, &base).unwrap();
        let pack = root.join("texturepacks/red");
        let tex = pack.join("assets/minecraft/textures/block");
        std::fs::create_dir_all(&tex).unwrap();
        std::fs::write(
            pack.join("manifest.json"),
            r#"{"description":{"name":"Red","packVersion":"1","format":4}}"#,
        )
        .unwrap();
        let mut png = vec![];
        image::RgbaImage::from_pixel(16, 16, image::Rgba([255, 0, 0, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        std::fs::write(tex.join("stone.png"), &png).unwrap();
        let splash = pack.join("assets/minecraft/textures/gui/title");
        std::fs::create_dir_all(&splash).unwrap();
        std::fs::write(splash.join("splashes.txt"), "Pack splash!\n").unwrap();

        let themed = pack.join("holidays/xmas/assets/minecraft/textures/gui/title");
        std::fs::create_dir_all(&themed).unwrap();
        std::fs::write(themed.join("splashes.txt"), "Holiday splash!\n").unwrap();
        let packs = scan_asset_packs(&root.join("texturepacks"));
        let t = std::time::Instant::now();
        let dir = overlay_cache(&base, &packs.iter().collect::<Vec<_>>()).unwrap();
        eprintln!("overlay built in {:?}", t.elapsed());
        let t = std::time::Instant::now();
        let a = crate::PreparedAssets::load(&dir).unwrap();
        eprintln!("overlay loaded in {:?}", t.elapsed());
        let b = crate::PreparedAssets::load(&real).unwrap();
        assert_eq!(a.splashes, ["Pack splash!"]);
        let holiday_dir =
            themed_overlay_cache(&base, &packs.iter().collect::<Vec<_>>(), Some("xmas")).unwrap();
        assert_ne!(holiday_dir, dir);
        let holiday = crate::PreparedAssets::load(&holiday_dir).unwrap();
        assert_eq!(holiday.splashes, ["Holiday splash!"]);
        assert_eq!(
            std::fs::read_to_string(splash.join("splashes.txt")).unwrap(),
            "Pack splash!\n"
        );
        assert_eq!(a.atlas.layers, b.atlas.layers);
        assert_eq!(a.registry.blocks.len(), b.registry.blocks.len());
        assert_ne!(a.atlas.rgba_bytes, b.atlas.rgba_bytes);
        // The real cache is untouched.
        assert_eq!(
            paths::current_cache_dir(&paths::version_root()).as_deref(),
            Some(real.as_path())
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
