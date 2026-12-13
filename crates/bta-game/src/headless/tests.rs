use super::*;
use crate::{app::Camera, scenario::TempDir};

/// Real offscreen render when assets and a GPU adapter exist; skipped otherwise.
#[test]
#[ignore = "slow headless Vulkan render; run with --ignored or gate.py --parity"]
fn headless_flat_frame_smoke() {
    let Some(assets) = crate::launcher::load_assets_if_prepared(&bta_assets::paths::version_root())
        .ok()
        .flatten()
    else {
        eprintln!("skipping: no prepared BTA assets");
        return;
    };
    let mut opts = crate::launcher::play_options(
        &GameConfig::default(),
        None,
        (bta_world::WorldType::Flat, 3),
    );
    opts.render_distance = 4;
    opts.resolution = crate::app::Resolution {
        width: 160,
        height: 90,
    };
    opts.frames = Some(3);
    opts.hud = true;
    opts.camera = Some(Camera {
        pos: [0.5, 12.0, 0.5],
        yaw: 0.0,
        pitch: 30.0,
    });
    let temp = TempDir::new("smoke").unwrap();
    opts.screenshot = Some(temp.path().join("shot.png"));
    let world = app::open_world(&opts, Some(&assets)).unwrap();
    let m = match run_headless(&opts, Arc::new(assets), world) {
        Ok(m) => m,
        Err(e) if format!("{e:#}").contains("adapter") => {
            eprintln!("skipping: {e:#}");
            return;
        }
        Err(e) => panic!("{e:#}"),
    };
    println!("{}", m.format());
    assert_eq!(m.frame_ms.frames, 1);
    assert!(m.chunks_loaded >= 81);
    assert!(m.drawn_quads > 0 && m.screenshot_bytes.unwrap() > 0);
}

/// Render every GUI screen and HUD variant offscreen at 1280x720 into
/// `/tmp/bta-parity-gui/` (or `$BTA_PARITY_GUI_DIR`) and check each produced a
/// varied image. Skipped without prepared assets or a GPU adapter.
#[test]
#[ignore = "slow 1280x720 Vulkan GUI gallery; run with --ignored or gate.py --parity"]
fn gui_screens_render_offscreen() {
    let Some(assets) = crate::launcher::load_assets_if_prepared(&bta_assets::paths::version_root())
        .ok()
        .flatten()
    else {
        eprintln!("skipping: no prepared BTA assets");
        return;
    };
    let dir = std::env::var_os("BTA_PARITY_GUI_DIR")
        .map_or_else(|| PathBuf::from("/tmp/bta-parity-gui"), PathBuf::from);
    match gallery::render(crate::gui::sheets::shared(assets), &dir, 1280, 720) {
        Ok(shots) => {
            for (name, path, colors) in shots {
                println!("{name}: {} ({colors} colors)", path.display());
                assert!(colors > 8, "{name} looks blank");
            }
        }
        Err(e) if format!("{e:#}").contains("adapter") => eprintln!("skipping: {e:#}"),
        Err(e) => panic!("{e:#}"),
    }
}
