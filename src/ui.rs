//! LVGL widget tree for the three works, plus the work switch.

use core::cell::RefCell;
use core::fmt::Write;

use critical_section::Mutex;
use esp_println::println;
use heapless::String as HString;
use lvgl::widgets::{Btn, Label};
use lvgl::{Align, Event, LvResult, Widget};

use crate::board::rgb565;
use crate::capi;
use crate::dht11::Reading;
use crate::fireworks;
use crate::work::Work;

/// Raw LVGL object pointers for the three works. Kept in one place so switching
/// works can simply hide/show the relevant group.
#[derive(Clone, Copy)]
pub struct WorkUi {
    pub(crate) solstice: capi::Obj,
    pub(crate) fw_canvas: capi::Obj,
    pub(crate) fw_title: capi::Obj,
    pub(crate) fw_btn: capi::Obj,
    pub(crate) weather_bg: capi::Obj,
    pub(crate) date_label: capi::Obj,
    pub(crate) temp_label: capi::Obj,
    pub(crate) temp_value: capi::Obj,
    pub(crate) hum_label: capi::Obj,
    pub(crate) hum_value: capi::Obj,
    pub(crate) time_hh: capi::Obj,
    pub(crate) time_c1: capi::Obj,
    pub(crate) time_mm: capi::Obj,
    pub(crate) time_c2: capi::Obj,
    pub(crate) time_ss: capi::Obj,
}

// SAFETY: raw `lv_obj_t` handles are not `Send`, but they are only ever used on
// the single thread that runs LVGL (`main`), which is also the only place that
// builds or mutates this struct. `Send` is required only so it can live inside
// a static `Mutex<RefCell<_>>`; it is never actually moved across threads.
unsafe impl Send for WorkUi {}

/// `None` until `build_ui()` finishes. Every accessor goes through this one
/// cell so the "UI exists and is only touched from the main thread" invariant
/// stays in one place.
static WORK_UI: Mutex<RefCell<Option<WorkUi>>> = Mutex::new(RefCell::new(None));

/// Cheap copy of the handle table (15 pointers). Copying instead of borrowing
/// means callers can't accidentally hold a `RefCell` borrow across a call that
/// re-enters the UI.
pub fn snapshot() -> WorkUi {
    critical_section::with(|cs| {
        let ui = *WORK_UI.borrow(cs).borrow();
        ui.expect("UI not built")
    })
}

/// One HH:MM:SS segment. Five labels keep the colons independently blinkable
/// without re-setting the whole line (which would make the digits jitter).
/// DS-Digital is generated at 32px (line height 20px), so 34px tall labels
/// leave enough room without moving the row.
fn make_time_label(x: i32, w: i16, txt: &str) -> LvResult<capi::Obj> {
    let mut l = Label::new()?;
    l.set_align(Align::Center, x, 42)?;
    l.set_size(w, 34)?;
    let obj = capi::ptr_of(&l)?;
    capi::time_setup(obj, txt, rgb565(0xED, 0xF6, 0xEA));
    Ok(obj)
}

pub fn build_ui() -> LvResult<()> {
    // Install the Chinese font on the active screen FIRST. text_font is an
    // inheritable LVGL property, so every Label created afterwards uses it.
    capi::install_font();
    println!("UI: chinese font installed");

    // ---- 作品1: fireworks --------------------------------------------------
    let fw_canvas = fireworks::init()?;
    fireworks::log_ready();

    let mut label = Label::new()?;
    label.set_align(Align::Center, 0, 45)?;
    label.set_size(220, 40)?;
    let fw_title = capi::ptr_of(&label)?;
    capi::label_setup(fw_title, "田红悦我爱你", rgb565(0xFF, 0x80, 0xB0));
    println!("UI: title label set");

    let mut btn = Btn::new()?;
    btn.set_align(Align::Center, 0, 100)?;
    btn.set_size(150, 55)?;
    let fw_btn = capi::ptr_of(&btn)?;
    capi::set_bg(fw_btn, rgb565(0xFF, 0xE0, 0x60)); // yellow

    let mut btn_label = Label::new()?;
    capi::set_parent(capi::ptr_of(&btn_label)?, fw_btn);
    btn_label.set_align(Align::Center, 0, 0)?;
    let btn_label_obj = capi::ptr_of(&btn_label)?;
    capi::label_setup(btn_label_obj, "放烟花", rgb565(0x20, 0x10, 0x00));
    capi::clear_clickable(btn_label_obj);
    println!("UI: button ready");

    btn.on_event(|_btn, event| {
        if matches!(event, Event::Clicked) {
            fireworks::request_launch();
            println!("FIREWORKS: launch requested (button)");
        }
    })?;

    // ---- 作品2: DHT11 weather station (v1.4 three-row layout) --------------
    // Preview coordinates map 1:1 onto Align::Center offsets:
    //   panel top 25px -> label top = (25 + sliderY + 80) - 120
    //   date  Y -68 | labels Y -38 | values Y 4 | time Y 124 (panel-internal)
    //
    // The visible frame is plain black (matching preview.html); this fully
    // transparent 220x170 layer only exists so `apply_work` can hide/show the
    // whole weather group with one flag.
    let weather_bg = capi::create_layer(220, 170, 0, -10);

    // ① Top: minimal date + weekday, 13px, #7FD4E8, no decoration.
    let mut date_lbl = Label::new()?;
    date_lbl.set_align(Align::Center, 0, -68)?;
    date_lbl.set_size(200, 24)?;
    let date_label = capi::ptr_of(&date_lbl)?;
    capi::date_setup(date_label, "--.--  周一", rgb565(0x7F, 0xD4, 0xE8));

    // ② Middle: two columns at ±54, labels Y -38, 28px values Y 4.
    let mut tl = Label::new()?;
    tl.set_align(Align::Center, -54, -38)?;
    tl.set_size(100, 30)?;
    let temp_label = capi::ptr_of(&tl)?;
    capi::label_setup(temp_label, "温度", rgb565(0x00, 0xFF, 0x4C));

    let mut tv = Label::new()?;
    tv.set_align(Align::Center, -54, 4)?;
    tv.set_size(110, 48)?;
    let temp_value = capi::ptr_of(&tv)?;
    capi::num_setup(temp_value, "--.-", rgb565(0x40, 0xE0, 0xFF));

    let mut hl = Label::new()?;
    hl.set_align(Align::Center, 54, -38)?;
    hl.set_size(100, 30)?;
    let hum_label = capi::ptr_of(&hl)?;
    capi::label_setup(hum_label, "湿度", rgb565(0x00, 0xFF, 0x4C));

    let mut hv = Label::new()?;
    hv.set_align(Align::Center, 54, 4)?;
    hv.set_size(110, 48)?;
    let hum_value = capi::ptr_of(&hv)?;
    capi::num_setup(hum_value, "--.-", rgb565(0xFF, 0x60, 0xC0));

    // ③ Bottom: HH : MM : SS, DS-Digital 32px, #EDF6EA. 34+12+34+12+34 = 126 px.
    let time_hh = make_time_label(-46, 34, "--")?;
    let time_c1 = make_time_label(-23, 12, ":")?;
    let time_mm = make_time_label(0, 34, "--")?;
    let time_c2 = make_time_label(23, 12, ":")?;
    let time_ss = make_time_label(46, 34, "--")?;

    let ui = WorkUi {
        solstice: capi::solstice_create(),
        fw_canvas,
        fw_title,
        fw_btn,
        weather_bg,
        date_label,
        temp_label,
        temp_value,
        hum_label,
        hum_value,
        time_hh,
        time_c1,
        time_mm,
        time_c2,
        time_ss,
    };
    critical_section::with(|cs| *WORK_UI.borrow(cs).borrow_mut() = Some(ui));

    println!("UI: work manager ready");
    Ok(())
}

/// Show only the active work.
pub fn apply_work(work: Work) {
    let ui = snapshot();

    capi::set_hidden(ui.solstice, work != Work::Solstice);

    let fw_hidden = work != Work::Fireworks;
    for obj in [ui.fw_canvas, ui.fw_title, ui.fw_btn] {
        capi::set_hidden(obj, fw_hidden);
    }

    let weather_hidden = work != Work::Weather;
    for obj in [
        ui.weather_bg,
        ui.date_label,
        ui.temp_label,
        ui.temp_value,
        ui.hum_label,
        ui.hum_value,
        ui.time_hh,
        ui.time_c1,
        ui.time_mm,
        ui.time_c2,
        ui.time_ss,
    ] {
        capi::set_hidden(obj, weather_hidden);
    }

    // Solstice covers the screen with its own RGB565 face; the other two works
    // rely on the screen background (white for fireworks, black otherwise).
    let scr = capi::screen();
    capi::set_bg(
        scr,
        match work {
            Work::Fireworks => rgb565(0xFF, 0xFF, 0xFF),
            Work::Weather | Work::Solstice => rgb565(0x00, 0x00, 0x00),
        },
    );
    capi::invalidate(scr);
}

/// Paint a fresh sample: 作品3 always shows it, 作品2 only when it is visible.
pub fn apply_reading(work: Work, reading: Reading) {
    if work == Work::Weather {
        update_weather_values(reading);
    }
    if reading.temperature < 100 && reading.humidity <= 100 {
        // RH to the nearest percent, as the dial has no decimal place.
        let rh = i32::from(reading.humidity) + i32::from(reading.humidity_decimal >= 5);
        capi::solstice_reading(
            reading.temperature.into(),
            reading.temperature_decimal.into(),
            rh.min(100),
        );
    } else {
        clear_reading();
    }
}

/// No valid sample (yet, or for too long): 作品3 draws dashes, 作品2 keeps the
/// last good numbers on screen.
pub fn clear_reading() {
    capi::solstice_reading(-1, 0, -1);
}

/// Push a fresh DHT11 sample into the two big value labels.
fn update_weather_values(reading: Reading) {
    let ui = snapshot();

    let mut temp: HString<16> = HString::new();
    let _ = write!(temp, "{}.{}℃", reading.temperature, reading.temperature_decimal);
    capi::num_setup(ui.temp_value, temp.as_str(), rgb565(0x40, 0xE0, 0xFF));

    let mut hum: HString<16> = HString::new();
    let _ = write!(hum, "{}.{}%", reading.humidity, reading.humidity_decimal);
    capi::num_setup(ui.hum_value, hum.as_str(), rgb565(0xFF, 0x60, 0xC0));
}
