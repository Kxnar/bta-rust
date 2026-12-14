use image::{Rgba, RgbaImage, imageops::FilterType};
use std::{env, path::PathBuf};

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
    println!("cargo:rerun-if-changed=build.rs");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let icon = blossom();
    icon.save(out.join("flower.png")).unwrap();
    println!("cargo:rerun-if-env-changed=BTA_LINUX_ICON");
    if let Some(path) = env::var_os("BTA_LINUX_ICON") {
        icon.save(path).unwrap();
    }
    if env::var("CARGO_CFG_TARGET_OS").unwrap() == "linux" {
        // Include the X11 keyboard bridge and its transitive dependency without
        // setting LD_LIBRARY_PATH for the game, Java or the player's browser.
        println!("cargo:rustc-link-arg=-Wl,--disable-new-dtags,-rpath,$ORIGIN/lib");
    }
    #[cfg(windows)]
    if env::var("CARGO_CFG_TARGET_OS").unwrap() == "windows" {
        windows_resources(out, icon);
    }
}

#[cfg(windows)]
fn windows_resources(out: PathBuf, icon: RgbaImage) {
    use std::fs;
    static_vcruntime::metabuild();
    println!("cargo:rerun-if-env-changed=BTA_PAYLOAD");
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
