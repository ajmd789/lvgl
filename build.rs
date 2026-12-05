//! Build script: compile the generated Chinese glyph font (fonts/font_cn.c)
//! into a standalone static library that main.rs links via `extern "C"`.
//!
//! We can't rely on lvgl-sys's `LVGL_FONTS_DIR` hook because that build script
//! runs from the registry crate directory and its `PWD` handling is fragile.

use std::env;
use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    println!("cargo:rerun-if-changed=default-work.txt");
    let default_work = std::fs::read_to_string(manifest_dir.join("default-work.txt"))
        .expect("read default-work.txt");
    match default_work.trim() {
        id @ ("1" | "2" | "3") => println!("cargo:rustc-env=DEFAULT_WORK={id}"),
        "4" => panic!("Work 4 uses the voice firmware. Run python3 scripts/build-work.py."),
        _ => panic!("default-work.txt must contain one number from 1 through 4."),
    }

    let font_c = manifest_dir.join("fonts").join("font_cn.c");
    let font_num = manifest_dir.join("fonts").join("font_num.c");
    let font_date = manifest_dir.join("fonts").join("font_date13.c");
    let font_time = manifest_dir.join("fonts").join("font_time32.c");

    // A monotonic wall-clock anchor (Unix UTC seconds) baked into the firmware.
    // BUILD_EPOCH may be overridden from the shell to compensate for build +
    // flash latency; otherwise use the current host time.
    let epoch = env::var("BUILD_EPOCH")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        });
    println!("cargo:rustc-env=BUILD_EPOCH={}", epoch);
    println!("cargo:rerun-if-env-changed=BUILD_EPOCH");
    // P1: WiFi credentials are compile-time injected from .env.local (never
    // committed). Track them so `source .env.local` actually triggers a rebuild.
    println!("cargo:rerun-if-env-changed=WIFI_SSID");
    println!("cargo:rerun-if-env-changed=WIFI_PASS");
    println!("cargo:rerun-if-env-changed=TEMPERATURE_SERVER");
    println!("cargo:rerun-if-env-changed=TEMPERATURE_DEVICE_NAME");
    if env::var("WIFI_SSID").unwrap_or_default().is_empty()
        || env::var("WIFI_PASS").unwrap_or_default().is_empty()
    {
        println!(
            "cargo:warning=WIFI_SSID/WIFI_PASS not set - P1 SNTP will be DISABLED. \
             Run: set -a; source .env.local; set +a; cargo build --release"
        );
    }
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/solstice.c");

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
        .file(manifest_dir.join("src/solstice.c"))
        .file(&font_c)
        .file(&font_num)
        .file(&font_date)
        .file(&font_time)
        .include(&vendor)
        .include(&vendor_lvgl)
        .include(&vendor_include)
        .define("LV_CONF_INCLUDE_SIMPLE", Some("1"))
        .warnings(false)
        .flag_if_supported("-mlongcalls") // Xtensa long-call fix
        .compile("cnfont");

    println!("cargo:rerun-if-changed={}", font_c.display());
    println!("cargo:rerun-if-changed={}", font_num.display());
    println!("cargo:rerun-if-changed={}", font_date.display());
    println!("cargo:rerun-if-changed={}", font_time.display());
}
