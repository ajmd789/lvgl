//! Wall clock: build-time/SNTP anchor + hardware monotonic time -> labels.
//!
//! The 16 ms loop counter is NOT used as a time base: SPI flushes and DHT11
//! blocking reads would skew it. SNTP only replaces the anchor; the UI code
//! below never changes.

use core::cell::RefCell;
use core::fmt::Write;

use critical_section::Mutex;
use heapless::String as HString;

use crate::capi;
use crate::ui;
use crate::work::Work;

/// Asia/Shanghai has no DST, so a flat +8 h offset is enough.
pub const TZ_OFFSET_SECS: u64 = 8 * 3600;

const fn parse_epoch(s: &str) -> u64 {
    let b = s.as_bytes();
    let mut n = 0u64;
    let mut i = 0;
    while i < b.len() {
        n = n * 10 + (b[i] - b'0') as u64;
        i += 1;
    }
    n
}

/// Unix UTC seconds corresponding to `Instant::EPOCH` (power-on). build.rs
/// bakes in the host time; `BUILD_EPOCH=<secs>` can override it to compensate
/// for build + flash latency. SNTP overwrites the anchor below.
pub const BUILD_EPOCH: u64 = match option_env!("BUILD_EPOCH") {
    Some(s) => parse_epoch(s),
    None => 0,
};

/// Xtensa has no 64-bit atomics, so guard with a critical section
/// (read once per second, written once per 30 min).
static UTC_ANCHOR: Mutex<RefCell<u64>> = Mutex::new(RefCell::new(BUILD_EPOCH));

pub fn anchor() -> u64 {
    critical_section::with(|cs| *UTC_ANCHOR.borrow(cs).borrow())
}

pub fn set_anchor(secs: u64) {
    critical_section::with(|cs| *UTC_ANCHOR.borrow(cs).borrow_mut() = secs);
}

#[derive(Clone, Copy)]
pub struct ClockParts {
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    /// 0 = Monday .. 6 = Sunday
    pub weekday: u8,
    /// `YYYYMMDD` as an integer, for cheap "did the date change" checks.
    pub day_key: i32,
}

/// Howard Hinnant's civil_from_days: days since 1970-01-01 -> (y, m, d).
/// Integer only; no_std has no f32::sin / libm.
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn split_epoch(local_secs: u64) -> ClockParts {
    let days = (local_secs / 86_400) as i64;
    let sod = local_secs % 86_400;
    let (y, m, d) = civil_from_days(days);
    ClockParts {
        month: m as u8,
        day: d as u8,
        hour: (sod / 3600) as u8,
        minute: ((sod % 3600) / 60) as u8,
        second: (sod % 60) as u8,
        weekday: (days + 3).rem_euclid(7) as u8,
        day_key: (y * 10_000 + m * 100 + d) as i32,
    }
}

pub const WEEK_CN: [&str; 7] = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"];

/// Last rendered values, so the 1 Hz refresh only touches changed labels.
pub struct ClockCache {
    hh: i32,
    mm: i32,
    day_key: i32,
    opa: i32,
}

impl ClockCache {
    pub const fn new() -> Self {
        Self {
            hh: -1,
            mm: -1,
            day_key: -1,
            opa: -1,
        }
    }
}

pub fn two_digits(n: u8) -> HString<4> {
    let mut s = HString::new();
    let _ = write!(s, "{:02}", n);
    s
}

/// 1 Hz UI refresh: only labels whose value actually changed are touched.
pub fn update_clock(work: Work, elapsed_sec: u64, cache: &mut ClockCache) {
    let p = split_epoch(anchor() + TZ_OFFSET_SECS + elapsed_sec);
    if work == Work::Solstice {
        capi::solstice_clock(p.month, p.day, p.weekday, p.hour, p.minute);
        return;
    }
    let ui = ui::snapshot();

    if p.hour as i32 != cache.hh {
        cache.hh = p.hour as i32;
        capi::set_text(ui.time_hh, two_digits(p.hour).as_str());
    }
    if p.minute as i32 != cache.mm {
        cache.mm = p.minute as i32;
        capi::set_text(ui.time_mm, two_digits(p.minute).as_str());
    }
    capi::set_text(ui.time_ss, two_digits(p.second).as_str());

    if p.day_key != cache.day_key {
        cache.day_key = p.day_key;
        let mut s: HString<24> = HString::new();
        let _ = write!(s, "{:02}.{:02}  {}", p.month, p.day, WEEK_CN[p.weekday as usize]);
        capi::set_text(ui.date_label, s.as_str());
    }

    // Both colons blink: full on even seconds, dim on odd seconds.
    let opa: u8 = if p.second % 2 == 0 { 255 } else { 30 };
    if opa as i32 != cache.opa {
        cache.opa = opa as i32;
        capi::set_opa(ui.time_c1, opa);
        capi::set_opa(ui.time_c2, opa);
    }
}
