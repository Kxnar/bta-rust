//! Safe JAR asset extraction (CRC + size verified, no path traversal) and sound linking.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail};

/// JAR prefixes copied into the cache.
///
/// `textures/` covers block textures with their `.cmask.png`/`.emiss.png` siblings,
/// `gui/**` (sprites, containers, `font/default/{font_XX.png,glyph_sizes.bin}`),
/// title splash text, `terrain/{sun,moon}.png`, and the individual weather,
/// particle, armor, painting, overlay and breaking textures; `models/`
/// covers `models/entity/**.geo.json`.
pub(crate) const EXTRACT_PREFIXES: &[&str] = &[
    "assets/minecraft/textures/",
    "assets/minecraft/models/",
    "assets/minecraft/lang/",
    "assets/minecraft/sounds/",
    "recipes/",
    "bg/",
];
/// Exact JAR entries copied into the cache (`pack.png` is the Default asset pack
/// thumbnail, `bta_assets::packs::DEFAULT_THUMBNAIL`).
pub(crate) const EXTRACT_FILES: &[&str] = &[
    "terrain.tiles",
    "items.tiles",
    "font.txt",
    "credits.txt",
    "pack.png",
];
const MAX_ENTRY_BYTES: u64 = 64 << 20;

#[derive(Debug, Clone, Default)]
pub(crate) struct ExtractStats {
    pub(crate) files: usize,
    pub(crate) bytes: u64,
    pub(crate) textures: usize,
    pub(crate) models: usize,
    /// `.cmask.png` + `.emiss.png` mask siblings.
    pub(crate) masks: usize,
    /// Title-screen background PNGs under `bg/`.
    pub(crate) backgrounds: usize,
    /// Gameplay sprite paths relative to `assets/minecraft/textures/`.
    pub(crate) gameplay_sprites: BTreeSet<String>,
}

pub(crate) fn gameplay_sprite(path: &str) -> Option<&str> {
    let rel = path.strip_prefix("assets/minecraft/textures/")?;
    let family = [
        "art/",
        "armor/",
        "block/breaking/",
        "environment/",
        "gui/container/",
        "gui/sprites/",
        "particle/",
    ];
    let exact = [
        "misc/pumpkinblur.png",
        "misc/shadow.png",
        "misc/vignette.png",
        "misc/water.png",
        "terrain/moon.png",
        "terrain/sun.png",
    ];
    (rel.ends_with(".png") && (family.iter().any(|p| rel.starts_with(p)) || exact.contains(&rel)))
        .then_some(rel)
}

pub(crate) fn wanted(name: &str) -> bool {
    EXTRACT_FILES.contains(&name)
        || EXTRACT_PREFIXES
            .iter()
            .any(|p| name.starts_with(p) && name.len() > p.len())
}

/// Validate a ZIP entry name as a safe relative path.
pub(crate) fn safe_relative(name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.contains('\\') || name.contains('\0') || name.starts_with('/') {
        return None;
    }
    if name
        .split('/')
        .any(|seg| seg.is_empty() || seg == "." || seg == "..")
    {
        return None;
    }
    let p = Path::new(name);
    if p.components().all(|c| matches!(c, Component::Normal(_))) {
        Some(p.to_path_buf())
    } else {
        None
    }
}

pub(crate) fn extract_jar(jar: &Path, dest: &Path) -> Result<ExtractStats> {
    let f = std::fs::File::open(jar).with_context(|| format!("opening {}", jar.display()))?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(f))
        .with_context(|| format!("{} is not a valid JAR", jar.display()))?;
    let mut stats = ExtractStats::default();
    let mut buf = Vec::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        if !wanted(&name) {
            continue;
        }
        let Some(rel) = safe_relative(&name) else {
            tracing::warn!("skipping unsafe JAR entry {name:?}");
            continue;
        };
        if entry.size() > MAX_ENTRY_BYTES {
            bail!(
                "JAR entry {name} is unreasonably large ({} bytes)",
                entry.size()
            );
        }
        buf.clear();
        entry
            .read_to_end(&mut buf)
            .with_context(|| format!("reading {name}"))?;
        if buf.len() as u64 != entry.size() {
            bail!(
                "size mismatch for {name}: {} != {}",
                buf.len(),
                entry.size()
            );
        }
        if crc32fast::hash(&buf) != entry.crc32() {
            bail!("CRC mismatch for {name}");
        }
        let out = dest.join(&rel);
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&out, &buf).with_context(|| format!("writing {}", out.display()))?;
        stats.files += 1;
        stats.bytes += buf.len() as u64;
        if name.starts_with("assets/minecraft/textures/") && name.ends_with(".png") {
            stats.textures += 1;
        }
        if let Some(sprite) = gameplay_sprite(&name) {
            stats.gameplay_sprites.insert(sprite.to_owned());
        }
        if name.starts_with("assets/minecraft/models/") && name.ends_with(".json") {
            stats.models += 1;
        }
        if bta_assets::atlas::is_mask_png(&name) {
            stats.masks += 1;
        }
        if name.starts_with("bg/") && name.ends_with(".png") {
            stats.backgrounds += 1;
        }
    }
    Ok(stats)
}

/// Legacy top-level sound directories in Prism `resources/` (referenced by `mojangSounds.json`).
pub(crate) const LEGACY_SOUND_DIRS: &[&str] = &[
    "music",
    "newmusic",
    "newsound",
    "sound",
    "sound3",
    "streaming",
];

/// Mirror OGGs from a Prism `resources/` dir into `cache_sounds` as symlinks (copies if
/// symlinks fail): `resources/minecraft/sounds/**` -> `sounds/**` and the legacy
/// top-level dirs -> `sounds/legacy/<dir>/**`. Returns the number of files linked.
pub(crate) fn link_resource_sounds(resources: &Path, cache_sounds: &Path) -> Result<usize> {
    let mut n = mirror_ogg(&resources.join("minecraft/sounds"), cache_sounds)?;
    for d in LEGACY_SOUND_DIRS {
        n += mirror_ogg(&resources.join(d), &cache_sounds.join("legacy").join(d))?;
    }
    Ok(n)
}

fn mirror_ogg(src: &Path, dst: &Path) -> Result<usize> {
    if !src.is_dir() {
        return Ok(0);
    }
    let mut n = 0;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let p = e.path();
        let t = e.file_type()?;
        let to = dst.join(e.file_name());
        if t.is_dir() {
            n += mirror_ogg(&p, &to)?;
        } else if p.extension().is_some_and(|x| x == "ogg") {
            std::fs::create_dir_all(dst)?;
            if to.symlink_metadata().is_ok() {
                continue;
            }
            #[cfg(unix)]
            let linked = std::os::unix::fs::symlink(&p, &to).is_ok();
            #[cfg(not(unix))]
            let linked = false;
            if !linked {
                std::fs::copy(&p, &to)?;
            }
            n += 1;
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn filters() {
        assert!(wanted("assets/minecraft/textures/block/stone.png"));
        assert!(wanted("assets/minecraft/models/block/stone.json"));
        assert!(wanted("recipes/workbench.json"));
        assert!(wanted("terrain.tiles"));
        for p in [
            "font.txt",
            "credits.txt",
            "pack.png",
            "bg/backgrounds.json",
            "bg/wildedit_1.png",
            "assets/minecraft/textures/gui/font/default/glyph_sizes.bin",
            "assets/minecraft/textures/gui/font/default/font_0B.png",
            "assets/minecraft/textures/gui/title/mclogo.png",
            "assets/minecraft/textures/gui/background.png",
            "assets/minecraft/textures/gui/sprites/widgets/button/button.png",
            "assets/minecraft/textures/gui/sprites/hud/heart/survival/full.png",
            "assets/minecraft/textures/gui/container/furnace.png",
            "assets/minecraft/textures/gui/sprites/tooltip/default/border.png",
            "assets/minecraft/textures/terrain/sun.png",
            "assets/minecraft/textures/terrain/moon.png",
            "assets/minecraft/textures/environment/clouds.png",
            "assets/minecraft/textures/entity/sheep/wool_overlay.png",
            "assets/minecraft/models/entity/pig/pig.geo.json",
            "assets/minecraft/textures/block/grass/side.cmask.png",
            "assets/minecraft/textures/block/block_nethercoal.emiss.png",
        ] {
            assert!(wanted(p), "{p}");
        }
        assert!(!wanted("bg/"));
        assert!(!wanted(
            "holidays/xmas/assets/minecraft/textures/gui/title/mclogo.png"
        ));
        assert!(!wanted("net/minecraft/client/Minecraft.class"));
        assert!(!wanted("assets/minecraft/textures/"));
        assert!(!wanted(
            "holidays/xmas/assets/minecraft/textures/block/chest.png"
        ));
    }

    #[test]
    fn traversal_rejected() {
        assert!(safe_relative("assets/minecraft/x.png").is_some());
        for bad in ["../x", "a/../../x", "/etc/passwd", "a\\b", "", "a/./b"] {
            assert!(safe_relative(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn extracts_filtered_entries() {
        let dir = std::env::temp_dir().join(format!("bta-prepare-extract-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let jar = dir.join("t.jar");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            z.start_file("assets/minecraft/textures/block/a.png", o)
                .unwrap();
            z.write_all(b"png").unwrap();
            z.start_file("assets/minecraft/models/block/a.json", o)
                .unwrap();
            z.write_all(b"{}").unwrap();
            z.start_file("Foo.class", o).unwrap();
            z.write_all(b"cafebabe").unwrap();
            z.start_file("terrain.tiles", o).unwrap();
            z.write_all(b"size=32x32").unwrap();
            z.start_file("assets/minecraft/textures/block/a.cmask.png", o)
                .unwrap();
            z.write_all(b"png").unwrap();
            z.start_file("font.txt", o).unwrap();
            z.write_all(b"# x\n abc\n").unwrap();
            z.start_file("bg/backgrounds.json", o).unwrap();
            z.write_all(br#"{"backgrounds": ["a"]}"#).unwrap();
            z.start_file("bg/a.png", o).unwrap();
            z.write_all(b"png").unwrap();
            z.finish().unwrap();
        }
        let out = dir.join("out");
        let s = extract_jar(&jar, &out).unwrap();
        assert_eq!(
            (s.files, s.textures, s.models, s.masks, s.backgrounds),
            (7, 2, 1, 1, 1)
        );
        assert!(out.join("terrain.tiles").is_file());
        assert!(out.join("font.txt").is_file());
        assert!(out.join("bg/backgrounds.json").is_file());
        assert!(!out.join("Foo.class").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
