use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use image::{ImageEncoder, codecs::png::PngEncoder};

use super::{PackSource, safe_rel, texture_path};

struct Tile {
    name: String,
    width: u32,
    height: u32,
}

/// Slice each sheet before its pack's standalone texture files take precedence.
pub(super) fn slice_layer(
    base: &Path,
    source: &PackSource,
    layer: &[(&str, &String)],
) -> Result<BTreeMap<String, Vec<u8>>> {
    let files: BTreeMap<_, _> = layer.iter().copied().collect();
    let mut out = BTreeMap::new();
    for (sheet, manifest, folder) in [
        ("terrain.png", "terrain.tiles", "block/"),
        ("gui/items.png", "items.tiles", "item/"),
    ] {
        if let Some(sheet_path) = files.get(sheet) {
            let tiles = if let Some(path) = files.get(manifest) {
                read(source, path)?
            } else {
                std::fs::read(base.join(manifest)).with_context(|| format!("reading {manifest}"))?
            };
            let prefix = format!("assets/minecraft/textures/{folder}");
            slice(&tiles, &read(source, sheet_path)?, &prefix, &mut out)
                .with_context(|| format!("slicing {sheet}"))?;
        }
    }
    for &(manifest, path) in layer {
        if !safe_rel(manifest) || files.get(manifest) != Some(&path) {
            continue;
        }
        let Some((folder, file)) = texture_path(manifest).and_then(|s| s.split_once('/')) else {
            continue;
        };
        let Some(stem) = file.strip_suffix(".tiles") else {
            continue;
        };
        if !matches!(folder, "block" | "item") || stem.contains('/') {
            continue;
        }
        let prefix = &manifest[..manifest.len() - file.len()];
        let sheet = format!("{prefix}{stem}.png");
        let sheet_path = files
            .get(sheet.as_str())
            .with_context(|| format!("missing {sheet}"))?;
        slice(
            &read(source, path)?,
            &read(source, sheet_path)?,
            prefix,
            &mut out,
        )
        .with_context(|| format!("slicing {sheet}"))?;
    }
    Ok(out)
}

fn read(source: &PackSource, path: &str) -> Result<Vec<u8>> {
    source
        .read(path)?
        .with_context(|| format!("{path} vanished from {}", source.path().display()))
}

fn slice(
    manifest: &[u8],
    png: &[u8],
    prefix: &str,
    out: &mut BTreeMap<String, Vec<u8>>,
) -> Result<()> {
    let mut tiles = BTreeMap::new();
    let mut grid = (0, 0);
    for line in std::str::from_utf8(manifest)?.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .context("expected an atlas assignment")?;
        if key == "size" {
            let (width, height) = pair(value, 'x')?;
            grid = (
                width.parse::<i32>()?.max(0) as u32,
                height.parse::<i32>()?.max(0) as u32,
            );
            continue;
        }
        let position = dimensions(key, ',')?;
        ensure!(
            position.0 <= 65535 && position.1 <= 65535,
            "atlas coordinate out of range"
        );
        let value = value.trim();
        let (name, (width, height)) = match value.split_once(' ') {
            Some((name, bounds)) => {
                ensure!(!bounds.contains(' '), "expected one atlas tile size");
                (name, dimensions(&bounds.replace(['<', '>'], ""), ',')?)
            }
            None => (value, (1, 1)),
        };
        ensure!(width > 0 && height > 0, "empty atlas tile");
        tiles.insert(
            position,
            Tile {
                name: name.into(),
                width,
                height,
            },
        );
    }
    if grid.0 == 0 || grid.1 == 0 {
        grid = (1, 1);
        for (&(x, y), tile) in &tiles {
            grid.0 = grid
                .0
                .max(x.checked_add(tile.width).context("atlas width overflow")?);
            grid.1 = grid.1.max(
                y.checked_add(tile.height)
                    .context("atlas height overflow")?,
            );
        }
    }
    let image = image::load_from_memory_with_format(png, image::ImageFormat::Png)?.to_rgba8();
    let (tile_width, tile_height) = (image.width() / grid.0, image.height() / grid.1);
    ensure!(
        tile_width > 0 && tile_height > 0,
        "atlas grid is larger than its image"
    );
    for ((x, y), tile) in tiles {
        let rel = format!("{prefix}{}.png", tile.name);
        ensure!(safe_rel(&rel), "invalid atlas tile path {rel}");
        let (right, bottom) = (
            x.checked_add(tile.width)
                .and_then(|v| v.checked_mul(tile_width)),
            y.checked_add(tile.height)
                .and_then(|v| v.checked_mul(tile_height)),
        );
        ensure!(
            right.is_some_and(|v| v <= image.width())
                && bottom.is_some_and(|v| v <= image.height()),
            "atlas tile {rel} exceeds its sheet"
        );
        let (width, height) = (tile_width * tile.width, tile_height * tile.height);
        let crop =
            image::imageops::crop_imm(&image, x * tile_width, y * tile_height, width, height);
        let mut encoded = Vec::new();
        PngEncoder::new(&mut encoded).write_image(
            crop.to_image().as_raw(),
            width,
            height,
            image::ExtendedColorType::Rgba8,
        )?;
        out.insert(rel, encoded);
    }
    Ok(())
}

fn dimensions(value: &str, delimiter: char) -> Result<(u32, u32)> {
    let (x, y) = pair(value, delimiter)?;
    Ok((x.trim().parse()?, y.trim().parse()?))
}

fn pair(value: &str, delimiter: char) -> Result<(&str, &str)> {
    value
        .split_once(delimiter)
        .context("expected two atlas coordinates")
}
