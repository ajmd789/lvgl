//! The single boundary between safe Rust and LVGL / the C helpers.
//!
//! Every raw pointer, every `unsafe` block and every NUL-terminated string in
//! this crate lives here (plus `display.rs` for the SPI panel). Callers pass
//! `&str`, never `*const c_char`, so a `CString` can never be dropped while C
//! still holds the pointer — `lv_label_set_text` copies, verified in LVGL 8.3.
//!
//! See `doc/CODE_CONVENTIONS.md` for the rules that keep this file honest.

use cstr_core::CString;
use lvgl::{LvResult, NativeObject};

/// Opaque handle to an LVGL object, as stored in `WorkUi`/`CANVAS`.
pub type Obj = *mut lvgl_sys::lv_obj_t;

// Chinese glyph font + Solstice dial, both compiled/linked from C (build.rs).
// The `solstice_*` symbols are aliased so the safe wrappers below can share
// their names with the C API.
extern "C" {
    #[link_name = "solstice_create"]
    fn c_solstice_create(pack: *const u8) -> Obj;
    #[link_name = "solstice_reading"]
    fn c_solstice_reading(temp: i32, fraction: i32, rh: i32);
    #[link_name = "solstice_clock"]
    fn c_solstice_clock(month: u32, day: u32, weekday: u32, hour: u32, minute: u32);
    fn cnfont_install();
    fn cnfont_label_setup(obj: Obj, utf8: *const cty::c_char, rgb565: u16);
    fn cnfont_num_setup(obj: Obj, utf8: *const cty::c_char, rgb565: u16);
    fn cnfont_set_bg(obj: Obj, rgb565: u16);
    fn cnfont_date_setup(obj: Obj, utf8: *const cty::c_char, rgb565: u16);
    fn cnfont_time_setup(obj: Obj, utf8: *const cty::c_char, rgb565: u16);
    fn cnfont_set_text(obj: Obj, utf8: *const cty::c_char);
    fn cnfont_set_opa(obj: Obj, opa: u8);
}

/// LVGL reads RGB565 pixels as 16-bit words, so the flash pack must be 4-byte
/// aligned (`lv_img_dsc_t.data` is assumed aligned by the TrueColor decoder).
#[repr(align(4))]
struct AlignedDial([u8; include_bytes!("../design/solstice/dial.rgb565").len()]);
static SOLSTICE_DIAL: AlignedDial = AlignedDial(*include_bytes!("../design/solstice/dial.rgb565"));

/// Borrow the LVGL object behind a safe widget wrapper.
pub fn ptr_of(w: &impl NativeObject) -> LvResult<Obj> {
    Ok(w.raw()?.as_ptr())
}

/// The active screen (default display).
pub fn screen() -> Obj {
    // SAFETY: passing NULL means "default display", documented by LVGL.
    unsafe { lvgl_sys::lv_disp_get_scr_act(core::ptr::null_mut()) }
}

pub fn invalidate(obj: Obj) {
    // SAFETY: `obj` comes from `ptr_of`/LVGL creation and is never deleted.
    unsafe { lvgl_sys::lv_obj_invalidate(obj) }
}

pub fn set_hidden(obj: Obj, hidden: bool) {
    // SAFETY: same as above; flag constants are plain integers.
    unsafe {
        if hidden {
            lvgl_sys::lv_obj_add_flag(obj, lvgl_sys::LV_OBJ_FLAG_HIDDEN);
        } else {
            lvgl_sys::lv_obj_clear_flag(obj, lvgl_sys::LV_OBJ_FLAG_HIDDEN);
        }
    }
}

/// Re-parent a label onto a button so it inherits the button's state styles.
pub fn set_parent(child: Obj, parent: Obj) {
    // SAFETY: both handles are live LVGL objects owned by the UI tree.
    unsafe { lvgl_sys::lv_obj_set_parent(child, parent) }
}

pub fn clear_clickable(obj: Obj) {
    // SAFETY: live object; only clears an event flag.
    unsafe { lvgl_sys::lv_obj_clear_flag(obj, lvgl_sys::LV_OBJ_FLAG_CLICKABLE as u32) }
}

/// Fully transparent 220x170 layer used as the weather work's visibility root.
/// The visible frame is the black screen background, so this layer only exists
/// so `ui::apply_work` can hide/show the whole weather group with one flag.
pub fn create_layer(w: i16, h: i16, x: i16, y: i16) -> Obj {
    // SAFETY: creates a new object parented to the active screen.
    unsafe {
        let obj = lvgl_sys::lv_obj_create(screen());
        lvgl_sys::lv_obj_set_size(obj, w, h);
        lvgl_sys::lv_obj_set_align(obj, lvgl_sys::LV_ALIGN_CENTER as u8);
        lvgl_sys::lv_obj_set_pos(obj, x, y);
        lvgl_sys::lv_obj_set_style_bg_opa(obj, lvgl_sys::LV_OPA_TRANSP as u8, 0);
        lvgl_sys::lv_obj_set_style_border_width(obj, 0, 0);
        obj
    }
}

// ---- Chinese font helpers (fonts/font_cn.c) -------------------------------

pub fn install_font() {
    // SAFETY: LVGL is initialised and we are on the single LVGL thread.
    unsafe { cnfont_install() }
}

pub fn set_text(obj: Obj, s: &str) {
    if let Ok(c) = CString::new(s) {
        // SAFETY: `c` outlives the call, and lv_label_set_text copies it.
        unsafe { cnfont_set_text(obj, c.as_ptr()) }
    }
}

pub fn set_opa(obj: Obj, opa: u8) {
    // SAFETY: live label object.
    unsafe { cnfont_set_opa(obj, opa) }
}

pub fn set_bg(obj: Obj, color: u16) {
    // SAFETY: live object.
    unsafe { cnfont_set_bg(obj, color) }
}

pub fn label_setup(obj: Obj, s: &str, color: u16) {
    let c = CString::new(s).unwrap();
    // SAFETY: `c` outlives the call, and lv_label_set_text copies it.
    unsafe { cnfont_label_setup(obj, c.as_ptr(), color) }
}

pub fn num_setup(obj: Obj, s: &str, color: u16) {
    let c = CString::new(s).unwrap();
    // SAFETY: as above.
    unsafe { cnfont_num_setup(obj, c.as_ptr(), color) }
}

pub fn date_setup(obj: Obj, s: &str, color: u16) {
    let c = CString::new(s).unwrap();
    // SAFETY: as above.
    unsafe { cnfont_date_setup(obj, c.as_ptr(), color) }
}

pub fn time_setup(obj: Obj, s: &str, color: u16) {
    let c = CString::new(s).unwrap();
    // SAFETY: as above.
    unsafe { cnfont_time_setup(obj, c.as_ptr(), color) }
}

// ---- 作品3: Solstice dial (src/solstice.c) --------------------------------

pub fn solstice_create() -> Obj {
    // SAFETY: the pack is a 'static, 4-byte aligned array living in flash.
    unsafe { c_solstice_create(SOLSTICE_DIAL.0.as_ptr()) }
}

/// `temp < 0` or `rh < 0` means "no valid sample": draw dashes.
pub fn solstice_reading(temp: i32, fraction: i32, rh: i32) {
    // SAFETY: only swaps image descriptors; objects live for the whole run.
    unsafe { c_solstice_reading(temp, fraction, rh) }
}

pub fn solstice_clock(month: u8, day: u8, weekday: u8, hour: u8, minute: u8) {
    // SAFETY: as above.
    unsafe {
        c_solstice_clock(
            month.into(),
            day.into(),
            weekday.into(),
            hour.into(),
            minute.into(),
        )
    }
}

// ---- 作品1: canvas primitives ---------------------------------------------

pub fn canvas_set_buffer(obj: Obj, buf: &'static mut [u8], w: i16, h: i16) {
    // SAFETY: `buf` is leaked for the whole run and is exactly w*h*2 bytes;
    // LVGL keeps the pointer but never frees it.
    unsafe {
        lvgl_sys::lv_canvas_set_buffer(
            obj,
            buf.as_mut_ptr() as *mut cty::c_void,
            w,
            h,
            lvgl_sys::LV_IMG_CF_TRUE_COLOR as u8,
        )
    }
}

pub fn canvas_fill(obj: Obj, color: u16) {
    let c = lvgl_sys::lv_color_t { full: color };
    // SAFETY: live canvas with a buffer of the size passed to set_buffer.
    unsafe { lvgl_sys::lv_canvas_fill_bg(obj, c, lvgl_sys::LV_OPA_COVER as u8) }
}

/// Set one pixel. Bounds are checked by the caller (`fireworks::draw_px`);
/// LVGL itself does not clip canvas writes.
pub fn canvas_px(obj: Obj, x: i16, y: i16, color: u16) {
    let c = lvgl_sys::lv_color_t { full: color };
    // SAFETY: caller guarantees 0 <= x < FW_W, 0 <= y < FW_H.
    unsafe { lvgl_sys::lv_canvas_set_px_color(obj, x, y, c) }
}
