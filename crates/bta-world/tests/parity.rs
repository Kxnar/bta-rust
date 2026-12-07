use bta_world::{WorldGenerator, WorldType, lighting::LightmapHelper};
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};
fn jar_present() -> bool {
    let jar=std::env::var_os("BTA_JAR").map(PathBuf::from).unwrap_or_else(||PathBuf::from(std::env::var_os("HOME").unwrap()).join(".local/share/PrismLauncher/libraries/net/betterthanadventure/bta-client/v8.0.1/bta-client-v8.0.1-client.jar"));
    if !jar.exists() && std::env::var_os("BTA_JAR").is_none() {
        eprintln!("Skipping local Java oracle: BTA 8.0.1 jar absent");
        return false;
    }
    true
}
fn compare(args: &[&str], bytes: &[u8]) {
    let mut child = Command::new("python3")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/oracle.py"))
        .args(args)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    assert!(child.wait().unwrap().success(), "oracle case {args:?}");
}
#[test]
fn chunk_generation() {
    if !jar_present() {
        return;
    }
    for kind in [
        WorldType::Flat,
        WorldType::OverworldDefault,
        WorldType::OverworldExtended,
    ] {
        for seed in [0, 12345] {
            let generator = WorldGenerator::new(seed, kind);
            let mut coordinates = vec![(0, 0), (-1, -1)];
            if kind == WorldType::OverworldDefault && seed == 12345 {
                // Exercise desert strata, glacier ice floes, and swamp mud away from spawn.
                coordinates.extend([(-2500, -4800), (-2211, -4273), (-120, -460)]);
            }
            for (cx, cz) in coordinates {
                let c = generator.generate(cx, cz);
                let mut bytes = Vec::new();
                for y in 0..256 {
                    for z in 0..16 {
                        for x in 0..16 {
                            bytes.extend(c.get_block(x, y, z).to_le_bytes());
                        }
                    }
                }
                for h in c.height_map {
                    bytes.extend(h.to_le_bytes());
                }
                for map in [&c.temperature_map, &c.humidity_map] {
                    for v in &map[..16] {
                        bytes.extend(v.to_le_bytes());
                    }
                }
                for v in [0, 8, 15] {
                    let y = c.height_at(v, v).saturating_sub(1).max(0) as usize;
                    let biome = c.sections[y / 16].as_ref().unwrap().get_biome(v, y % 16, v);
                    bytes.extend(c.biome_key(biome.into()).unwrap().bytes());
                    bytes.push(10);
                }

                compare(
                    &[
                        if (cx, cz) == (-2211, -4273) {
                            "natural-chunk"
                        } else {
                            "chunk-gen"
                        },
                        kind.key().trim_start_matches("minecraft:"),
                        &seed.to_string(),
                        &cx.to_string(),
                        &cz.to_string(),
                    ],
                    &bytes,
                );
            }
        }
    }
}
#[test]
fn lightmaps() {
    if !jar_present() {
        return;
    }
    for color in [false, true] {
        let map = if color {
            LightmapHelper::generate_colorized_lightmap(0.65, 0.25)
        } else {
            LightmapHelper::generate_gray_lightmap(4, 0.25)
        };
        compare(
            &[
                "lightmap",
                "4",
                "0.65",
                "0.25",
                if color { "true" } else { "false" },
            ],
            map.as_flattened(),
        );
    }
}
