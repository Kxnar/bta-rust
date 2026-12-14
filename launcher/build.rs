use image::{Rgba, RgbaImage, imageops::FilterType};
use std::{env, fs, path::PathBuf};

// Original block lettering. Draw the faces on a taper over a dark stone extrusion.
fn title() -> RgbaImage {
    let glyphs = [
        [62, 51, 51, 62, 51, 51, 62],
        [63, 63, 12, 12, 12, 12, 12],
        [30, 51, 51, 63, 63, 51, 51],
        [62, 51, 51, 62, 60, 54, 51],
        [51, 51, 51, 51, 51, 51, 30],
        [31, 48, 48, 30, 3, 3, 62],
        [63, 63, 12, 12, 12, 12, 12],
    ];
    let mut art = RgbaImage::new(224, 48);
    let mut dot = |x: i32, y: i32, c: u32| {
        art.put_pixel(
            x as u32,
            y as u32,
            Rgba([(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]),
        );
    };
    for radius in [3, 2, 0] {
        for depth in (0..=6).rev() {
            for (i, rows) in glyphs.iter().enumerate() {
                let ink = |x: i32, y: i32| {
                    (0..24).contains(&x)
                        && (0..28).contains(&y)
                        && rows[y as usize / 4] & (32 >> (x / 4)) != 0
                };
                for y in 0..28 {
                    for x in 0..24 {
                        if !ink(x, y) {
                            continue;
                        }
                        let raw = 10 + i as i32 * 28 + if i >= 3 { 12 } else { 0 } + x;
                        let u = raw + (112 - raw) * (28 - y) / 420;
                        let v = 5 + y + depth;
                        let copper = i >= 3;
                        let grain = (x / 2 * 173 + y / 2 * 317 + i as i32 * 281) % 19;
                        let color = match radius {
                            3 => 0xfff7de,
                            2 => 0x19151b,
                            _ if depth > 0 => {
                                if copper {
                                    0x743529
                                } else {
                                    0x4b4244
                                }
                            }
                            _ if !ink(x, y - 1) || !ink(x - 1, y) => {
                                if copper {
                                    0xffcb79
                                } else {
                                    0xfff6dc
                                }
                            }
                            _ if !ink(x, y + 1) || !ink(x + 1, y) => {
                                if copper {
                                    0xab4829
                                } else {
                                    0x908585
                                }
                            }
                            _ => {
                                (if copper { 0xef8640 } else { 0xd4c8b8 })
                                    - (if grain == 0 {
                                        0x201815
                                    } else if grain < 4 {
                                        0x0e0a09
                                    } else {
                                        0
                                    })
                            }
                        };
                        for dx in -radius..=radius {
                            for dy in -radius..=radius {
                                dot(u + dx, v + dy, color);
                            }
                        }
                    }
                }
            }
        }
    }
    image::imageops::resize(&art, 896, 192, FilterType::Nearest)
}

fn blossom() -> RgbaImage {
    let mut art = RgbaImage::new(16, 16);
    let rows = [
        "      ###       ",
        "     #wwp#      ",
        "  ###wppp# ###  ",
        " #wwp#ppp##wwp# ",
        " #wpppsps#wppp# ",
        " #pppsssppppps# ",
        "  #pssyyyssps#  ",
        "   #psyyysp##   ",
        "  #wppsyspwp#   ",
        " #wppps#pppwp#  ",
        " #ppps# #pppp#  ",
        "  #### g#spp#   ",
        "  GGg  g ### GG ",
        "   GGggg  GGGg  ",
        "     ggggGGg    ",
        "       ggg      ",
    ];
    for (y, row) in rows.iter().enumerate() {
        for (x, c) in row.bytes().enumerate() {
            let rgb = match c {
                b'#' => [69, 34, 49],
                b'w' => [255, 245, 227],
                b'p' => [255, 176, 192],
                b's' => [224, 95, 129],
                b'y' => [255, 217, 80],
                b'g' => [35, 73, 36],
                b'G' => [162, 223, 66],
                _ => continue,
            };
            art.put_pixel(x as u32, y as u32, Rgba([rgb[0], rgb[1], rgb[2], 255]));
        }
    }
    image::imageops::resize(&art, 128, 128, FilterType::Nearest)
}

fn main() {
    static_vcruntime::metabuild();
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=BTA_PAYLOAD");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let payload = match env::var_os("BTA_PAYLOAD") {
        Some(p) => {
            let file = PathBuf::from(p);
            println!("cargo:rerun-if-changed={}", file.display());
            file
        }
        None => {
            let empty = out.join("empty.zip");
            fs::write(&empty, []).unwrap();
            empty
        }
    };
    println!("cargo:rustc-env=GAME_ZIP={}", payload.display());
    title().save(out.join("title.png")).unwrap();
    let icon = blossom();
    icon.save(out.join("flower.png")).unwrap();
    icon.save(out.join("flower.ico")).unwrap();
    let rc = out.join("app.rc");
    fs::write(
        &rc,
        format!(
            "1 ICON \"{}\"\n",
            out.join("flower.ico")
                .display()
                .to_string()
                .replace('\\', "/")
        ),
    )
    .unwrap();
    embed_resource::compile(rc, embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
