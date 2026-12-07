//! `bta-prepare [PATH] [--cache DIR] [--force] [--discover] [--import-world NAME --to DIR]`

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use bta_prepare::{DiscoveryConfig, PrepareOptions, discover, import_world, prepare};

fn main() -> Result<()> {
    let mut opts = PrepareOptions::default();
    let mut list_only = false;
    let mut import: Option<String> = None;
    let mut import_to: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--cache" => {
                opts.cache_root = Some(args.next().context("--cache needs a directory")?.into())
            }
            "--force" => opts.force = true,
            "--discover" => list_only = true,
            "--import-world" => {
                import = Some(args.next().context("--import-world needs a world name")?)
            }
            "--to" => import_to = Some(args.next().context("--to needs a directory")?.into()),
            "-h" | "--help" => {
                println!(
                    "usage: bta-prepare [PATH(.jar|.mmc.zip|instance dir)] [--cache DIR] [--force] [--discover] [--import-world NAME --to DIR]"
                );
                return Ok(());
            }
            s if s.starts_with('-') => bail!("unknown flag {s}"),
            s => opts.source = Some(s.into()),
        }
    }

    if list_only || import.is_some() {
        let d = discover(&DiscoveryConfig {
            explicit: opts.source.clone(),
            ..Default::default()
        })?;
        if let Some(name) = import {
            let w = d
                .worlds
                .iter()
                .find(|w| w.name == name)
                .with_context(|| format!("no Prism world named {name:?}"))?;
            let to = import_to.context("--import-world requires --to DIR")?;
            println!("imported to {}", import_world(w, &to)?.display());
            return Ok(());
        }
        for c in &d.candidates {
            println!("jar      {:?} {}", c.kind, c.path.display());
        }
        for r in &d.resource_dirs {
            println!(
                "resource {} ({} sounds) {}",
                r.instance,
                r.sound_files,
                r.path.display()
            );
        }
        for w in &d.worlds {
            println!("world    {} / {} {}", w.instance, w.name, w.path.display());
        }
        return Ok(());
    }

    let out = prepare(&opts)?;
    let m = &out.manifest;
    println!(
        "{} {} in {:.2}s\n  blocks={} items={} biomes={} recipes={} textures={} models={} sounds_linked={}",
        if out.warm { "warm cache" } else { "prepared" },
        out.cache_dir.display(),
        out.elapsed.as_secs_f64(),
        m.block_count,
        m.item_count,
        m.biome_count,
        m.recipe_count,
        m.texture_count,
        m.model_count,
        out.sounds_linked
    );
    for (name, d) in &out.phases {
        println!("  {name:<14} {:>8.1}ms", d.as_secs_f64() * 1e3);
    }
    Ok(())
}
