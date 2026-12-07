//! BTA 8.0.1 local asset & registry preparer.
//!
//! [`prepare`] discovers the user's BTA 8.0.1 install, extracts assets from the JAR,
//! exports authoritative registries through a headless Java exporter, resolves the
//! Dragonfly block models, bakes the block texture array, and writes a binary cache
//! under `$XDG_CACHE_HOME/bta-rust/v8.0.1/<sha256_prefix16>/` that `bta-assets` loads
//! in milliseconds. A second run with the same JAR is a cheap no-op.

pub mod discovery;
pub mod exporter;
pub(crate) mod extract;

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use bta_assets::paths;
use bta_core::registry::{PREPARED_SCHEMA_VERSION, PreparedManifest, RegistryBundle};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub use discovery::{
    Discovery, DiscoveryConfig, JarSource, JarSourceKind, PrismWorld, discover, import_world,
};

#[derive(Debug, Clone, Default)]
pub struct PrepareOptions {
    /// Explicit `.jar`, `.mmc.zip`, or instance directory (highest priority).
    pub source: Option<PathBuf>,
    /// Cache root (default `$XDG_CACHE_HOME/bta-rust/v8.0.1`).
    pub cache_root: Option<PathBuf>,
    /// Rebuild even if a valid cache exists.
    pub force: bool,
    /// Override the PrismLauncher data dir (default `~/.local/share/PrismLauncher`).
    pub prism_root: Option<PathBuf>,
    /// Override the downloads dir searched for `bta.v8.0.1.mmc.zip`.
    pub downloads_dir: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct PrepareOutcome {
    pub cache_dir: PathBuf,
    pub manifest: PreparedManifest,
    /// True if an existing valid cache was reused.
    pub warm: bool,
    pub source: JarSource,
    pub elapsed: Duration,
    pub phases: Vec<(&'static str, Duration)>,
    pub sounds_linked: usize,
}

/// Prepare (or validate) the cache for the discovered BTA 8.0.1 install.
pub fn prepare(opts: &PrepareOptions) -> Result<PrepareOutcome> {
    let t0 = Instant::now();
    let mut phases = Vec::new();
    let root = opts.cache_root.clone().unwrap_or_else(paths::version_root);
    std::fs::create_dir_all(&root).with_context(|| format!("creating {}", root.display()))?;

    let mut cfg = DiscoveryConfig {
        explicit: opts.source.clone(),
        ..Default::default()
    };
    if opts.prism_root.is_some() {
        cfg.prism_root = opts.prism_root.clone();
    }
    if opts.downloads_dir.is_some() {
        cfg.downloads_dir = opts.downloads_dir.clone();
    }
    let disc = discover(&cfg)?;
    let source = disc.jar().cloned().context(
        "no BTA 8.0.1 install found (looked for an explicit path, the PrismLauncher shared client JAR, \
         Prism instance jarmods, and ~/Downloads/bta.v8.0.1.mmc.zip)",
    )?;
    let jar = source.materialize(&root)?;
    let jar_sha256 = cached_sha256(&root, &jar)?;
    phases.push(("discover+hash", t0.elapsed()));

    let dir = root.join(&jar_sha256[..16]);
    if let Some(manifest) = validate_cache(&dir, &jar_sha256).filter(|_| !opts.force) {
        write_current_pointer(&root, &dir)?;
        return Ok(PrepareOutcome {
            cache_dir: dir,
            manifest,
            warm: true,
            source,
            elapsed: t0.elapsed(),
            phases,
            sounds_linked: 0,
        });
    }

    // Cold build into a private staging dir, then rename into place.
    let staging = root.join(format!(
        ".{}.staging-{}",
        &jar_sha256[..16],
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging)?;
    let result = build(
        ColdBuildInput {
            root: &root,
            staging: &staging,
            source: &source,
            jar: &jar,
            jar_sha256: &jar_sha256,
            disc: &disc,
            prism_root: cfg.prism_root.as_deref(),
        },
        &mut phases,
    );
    let (manifest, sounds_linked) = match result {
        Ok(v) => v,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(e);
        }
    };
    if dir.exists() {
        std::fs::remove_dir_all(&dir)
            .with_context(|| format!("removing stale {}", dir.display()))?;
    }
    std::fs::rename(&staging, &dir).with_context(|| format!("publishing {}", dir.display()))?;
    write_current_pointer(&root, &dir)?;
    Ok(PrepareOutcome {
        cache_dir: dir,
        manifest,
        warm: false,
        source,
        elapsed: t0.elapsed(),
        phases,
        sounds_linked,
    })
}

/// Returns the manifest if `dir` holds a complete cache for `jar_sha256`.
pub(crate) fn validate_cache(dir: &Path, jar_sha256: &str) -> Option<PreparedManifest> {
    let stamp = std::fs::read_to_string(dir.join(paths::READY_STAMP)).ok()?;
    if stamp != paths::ready_stamp_contents() {
        return None;
    }
    let m: PreparedManifest =
        serde_json::from_slice(&std::fs::read(dir.join(paths::MANIFEST_FILE)).ok()?).ok()?;
    let complete = paths::REQUIRED_FILES.iter().all(|f| dir.join(f).is_file());
    (m.schema_version == PREPARED_SCHEMA_VERSION && m.jar_sha256 == jar_sha256 && complete)
        .then_some(m)
}

struct ColdBuildInput<'a> {
    root: &'a Path,
    staging: &'a Path,
    source: &'a JarSource,
    jar: &'a Path,
    jar_sha256: &'a str,
    disc: &'a Discovery,
    prism_root: Option<&'a Path>,
}
fn build(
    input: ColdBuildInput<'_>,
    phases: &mut Vec<(&'static str, Duration)>,
) -> Result<(PreparedManifest, usize)> {
    let ColdBuildInput {
        root,
        staging,
        source,
        jar,
        jar_sha256,
        disc,
        prism_root,
    } = input;
    let tools = exporter::find_java()?;
    let extra_cp = source.exporter_classpath(jar, prism_root)?;
    let tc = Instant::now();
    let classes = exporter::compile(
        &tools,
        jar,
        jar_sha256,
        &extra_cp,
        &root.join("exporter-build"),
    )?;
    phases.push(("javac", tc.elapsed()));
    let registry_json = staging.join(paths::REGISTRY_JSON);

    // The JVM export is the long pole; extraction, model resolution and atlas baking
    // run concurrently with it.
    let (export, local) = std::thread::scope(|s| {
        let export =
            s.spawn(|| exporter::run(&tools, jar, &extra_cp, &classes, staging, &registry_json));
        let local = (|| -> Result<_> {
            let t = Instant::now();
            let stats = extract::extract_jar(jar, staging)?;
            let splash_text = std::fs::read_to_string(staging.join(paths::SPLASHES_TXT))
                .context("reading title splashes from the BTA JAR")?;
            let assets = staging.join(paths::ASSETS_DIR);
            let gameplay = bta_assets::GameplayAssetsIndex {
                lang: bta_assets::Lang::load_dir(&assets.join("lang/en_US"))?,
                sounds: bta_assets::SoundIndex::load(
                    &assets.join("sounds/sounds.json"),
                    Some(&assets.join("sounds/mojangSounds.json")),
                    Vec::new(),
                )?,
                colormaps: bta_assets::Colormaps::decode_dir(&assets.join("textures/colormap"))?,
                splashes: splash_text
                    .lines()
                    // Match Java String.trim() in the BTA title-screen loader.
                    .map(|line| line.trim_matches(|c| c <= ' '))
                    .filter(|line| !line.is_empty())
                    .map(str::to_owned)
                    .collect(),
                sprites: stats.gameplay_sprites,
            };
            bta_assets::write_bin(&staging.join(paths::GAMEPLAY_ASSETS_BIN), &gameplay)?;
            let textures = assets.join("textures");
            let ui = (
                bta_assets::GuiSprites::load(&textures, &staging.join(paths::BACKGROUNDS_DIR)),
                bta_assets::EntityGeoLibrary::load(
                    &assets.join("models/entity"),
                    &textures.join("entity"),
                ),
            );
            bta_assets::write_bin(&staging.join(paths::UI_ASSETS_BIN), &ui)?;
            let t_extract = t.elapsed();
            let t = Instant::now();
            let lib = bta_assets::ModelLibrary::load_dir(&assets.join("models"))?;
            for (id, err) in &lib.errors {
                tracing::warn!("model {id}: {err}");
            }
            let models = lib.resolve_all();
            bta_assets::write_bin(&staging.join(paths::MODELS_BIN), &models)?;
            let t_models = t.elapsed();
            let t = Instant::now();
            let atlas = bta_assets::atlas::bake_block_atlas(&assets.join("textures/block"))?;
            bta_assets::write_bin(&staging.join(paths::ATLAS_BIN), &atlas)?;
            let t_atlas = t.elapsed();
            let t = Instant::now();
            let sounds_dir = staging.join(paths::SOUNDS_DIR);
            std::fs::create_dir_all(&sounds_dir)?;
            let res = disc.best_sound_resources().cloned();
            let linked = match &res {
                Some(r) => extract::link_resource_sounds(&r.path, &sounds_dir)?,
                None => 0,
            };
            let t_sounds = t.elapsed();
            Ok((
                models.len(),
                atlas.texture_count(),
                res,
                linked,
                [t_extract, t_models, t_atlas, t_sounds],
            ))
        })();
        (export.join(), local)
    });
    let export_time = export.map_err(|_| anyhow::anyhow!("exporter thread panicked"))??;
    let (model_count, texture_count, res, linked, times) = local?;
    phases.push(("extract", times[0]));
    phases.push(("models", times[1]));
    phases.push(("atlas", times[2]));
    phases.push(("sounds", times[3]));
    phases.push(("java-export", export_time));

    // Exporter sidecar: validated here so a broken export never publishes a cache.
    let hints_path = staging.join(paths::ITEM_HINTS_JSON);
    let hints = bta_assets::ItemRenderHints::load(&hints_path)
        .context("BtaExporter did not produce a valid item_render_hints.json")?;
    for f in [paths::FONT_TXT, paths::BACKGROUNDS_JSON] {
        if !staging.join(f).is_file() {
            bail!("{f} missing from the BTA JAR");
        }
    }

    let t = Instant::now();
    let registry: RegistryBundle = serde_json::from_slice(&std::fs::read(&registry_json)?)
        .context("exporter JSON does not match bta_core::registry::RegistryBundle")?;
    if registry.blocks.is_empty() || registry.items.is_empty() {
        bail!("exporter produced an empty registry");
    }
    if hints.len() < registry.items.len() / 2 {
        bail!(
            "item_render_hints.json covers only {} of {} items",
            hints.len(),
            registry.items.len()
        );
    }
    bta_assets::write_bin(&staging.join(paths::REGISTRY_BIN), &registry)?;
    phases.push(("registry.bin", t.elapsed()));

    let manifest = PreparedManifest {
        schema_version: PREPARED_SCHEMA_VERSION,
        bta_version: bta_core::BTA_TARGET_VERSION.to_string(),
        jar_sha256: jar_sha256.to_string(),
        jar_path: jar.display().to_string(),
        resources_dir: res.map(|r| r.path.display().to_string()),
        block_count: registry.blocks.len(),
        item_count: registry.items.len(),
        biome_count: registry.biomes.len(),
        recipe_count: registry.recipes.len(),
        texture_count,
        model_count,
    };
    bta_assets::write_atomic(
        &staging.join(paths::MANIFEST_FILE),
        &serde_json::to_vec_pretty(&manifest)?,
    )?;
    // Written last: its presence means the cache is complete.
    bta_assets::write_atomic(
        &staging.join(paths::READY_STAMP),
        paths::ready_stamp_contents().as_bytes(),
    )?;
    Ok((manifest, linked))
}

fn write_current_pointer(root: &Path, dir: &Path) -> Result<()> {
    let name = dir
        .file_name()
        .context("cache dir has no name")?
        .to_string_lossy()
        .into_owned();
    let p = root.join(paths::CURRENT_POINTER);
    if std::fs::read_to_string(&p).ok().as_deref().map(str::trim) == Some(name.as_str()) {
        return Ok(());
    }
    let tmp = root.join(format!(".current.{}", std::process::id()));
    std::fs::write(&tmp, format!("{name}\n"))?;
    std::fs::rename(&tmp, &p)?;
    Ok(())
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct HashIndex {
    /// `path` -> (len, mtime_ns, sha256)
    entries: BTreeMap<String, (u64, u128, String)>,
}

/// SHA-256 of `jar`, memoized by (path, size, mtime) in `<root>/source-index.json`.
pub(crate) fn cached_sha256(root: &Path, jar: &Path) -> Result<String> {
    let meta = std::fs::metadata(jar).with_context(|| format!("stat {}", jar.display()))?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let key = jar.display().to_string();
    let index_path = root.join("source-index.json");
    let mut index: HashIndex = std::fs::read(&index_path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    if let Some((_, _, sha)) = index
        .entries
        .get(&key)
        .filter(|(len, mt, sha)| *len == meta.len() && *mt == mtime && sha.len() == 64)
    {
        return Ok(sha.clone());
    }
    let sha = sha256_file(jar)?;
    index.entries.insert(key, (meta.len(), mtime, sha.clone()));
    let _ = bta_assets::write_atomic(&index_path, &serde_json::to_vec_pretty(&index)?);
    Ok(sha)
}

pub(crate) fn sha256_file(p: &Path) -> Result<String> {
    let mut f = std::fs::File::open(p).with_context(|| format!("opening {}", p.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(exporter::hex(&h.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_and_memo() {
        let dir = std::env::temp_dir().join(format!("bta-prepare-sha-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("x.jar");
        std::fs::write(&f, b"abc").unwrap();
        let want = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256_file(&f).unwrap(), want);
        assert_eq!(cached_sha256(&dir, &f).unwrap(), want);
        assert!(dir.join("source-index.json").is_file());
        assert_eq!(cached_sha256(&dir, &f).unwrap(), want);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_cache_is_rejected() {
        let dir = std::env::temp_dir().join(format!("bta-prepare-val-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(validate_cache(&dir, "x").is_none());
        std::fs::write(dir.join(paths::READY_STAMP), "bogus").unwrap();
        assert!(validate_cache(&dir, "x").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
