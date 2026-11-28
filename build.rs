//! Build script: compile the generated Chinese glyph font (fonts/font_cn.c)
//! into a standalone static library that main.rs links via `extern "C"`.
//!
//! We can't rely on lvgl-sys's `LVGL_FONTS_DIR` hook because that build script
//! runs from the registry crate directory and its `PWD` handling is fragile.

use std::env;
use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let font_c = manifest_dir.join("fonts").join("font_cn.c");
    let font_num = manifest_dir.join("fonts").join("font_num.c");

    // Discover the vendored lvgl-sys include tree so font_cn.c can
    // #include <lvgl/lvgl.h> and lv_conf.h.
    let cargo_home = PathBuf::from(
        env::var("CARGO_HOME").unwrap_or_else(|_| {
            let home = env::var("USERPROFILE").unwrap_or_default();
            format!("{}/.cargo", home)
        }),
    );
    let registry_src = cargo_home.join("registry").join("src");
    let mut lvgl_sys_dir: Option<PathBuf> = None;
    if let Ok(entries) = std::fs::read_dir(&registry_src) {
        for e in entries.flatten() {
            let candidate = e.path().join("lvgl-sys-0.6.2");
            if candidate.is_dir() {
                lvgl_sys_dir = Some(candidate);
                break;
            }
        }
    }
    let lvgl_sys = lvgl_sys_dir.expect("lvgl-sys-0.6.2 source dir not found");
    let vendor = lvgl_sys.join("vendor");
    let vendor_include = vendor.join("include"); // lv_conf.h
    let vendor_lvgl = vendor.join("lvgl"); // lvgl.h

    let mut build = cc::Build::new();
    build
        .file(&font_c)
        .file(&font_num)
        .include(&vendor)
        .include(&vendor_lvgl)
        .include(&vendor_include)
        .define("LV_CONF_INCLUDE_SIMPLE", Some("1"))
        .warnings(false)
        .flag_if_supported("-mlongcalls") // Xtensa long-call fix
        .compile("cnfont");

    println!("cargo:rerun-if-changed={}", font_c.display());
    println!("cargo:rerun-if-changed={}", font_num.display());
}
