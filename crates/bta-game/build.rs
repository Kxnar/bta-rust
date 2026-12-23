use std::env;

/// Windows' default heap frees blocks over 16 KiB slowly, and chunk sections are just above
/// that. The manifest selects the segment heap instead (Windows 10 2004 and later; earlier
/// versions ignore the setting).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=windows.manifest");
    let target = |key| env::var(key).unwrap_or_default();
    if target("CARGO_CFG_TARGET_OS") == "windows" && target("CARGO_CFG_TARGET_ENV") == "msvc" {
        let dir = target("CARGO_MANIFEST_DIR");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{dir}\\windows.manifest");
    }
}
