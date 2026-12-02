//! GC9A01 panel plumbing: the driver static and the LVGL flush callback.

use core::cell::RefCell;
use core::sync::atomic::{AtomicBool, Ordering};

use critical_section::Mutex;
use embedded_graphics::pixelcolor::Rgb565;
use esp_hal::gpio::Output;
use esp_hal::spi::master::Spi;
use esp_hal::Blocking;
use esp_println::println;
use lvgl::DisplayRefresh;
use mipidsi::interface::SpiInterface;
use mipidsi::models::GC9A01;

use crate::board::DRAW_BUF_PIXELS;

pub type Panel = mipidsi::Display<
    SpiInterface<
        'static,
        embedded_hal_bus::spi::ExclusiveDevice<
            Spi<'static, Blocking>,
            Output<'static>,
            embedded_hal_bus::spi::NoDelay,
        >,
        Output<'static>,
    >,
    GC9A01,
    Output<'static>,
>;

static PANEL: Mutex<RefCell<Option<Panel>>> = Mutex::new(RefCell::new(None));

/// Hand the initialised panel to the flush callback. Called once from `main`.
pub fn install(panel: Panel) {
    critical_section::with(|cs| *PANEL.borrow(cs).borrow_mut() = Some(panel));
}

/// LVGL flush callback: send the rendered area to the panel.
///
/// The SPI transfer is deliberately kept OUTSIDE any critical section. A
/// full-width area is 240x40 px = 19200 B, i.e. ~4 ms at 40 MHz; masking
/// interrupts for that long ate ~25% of every 60 FPS frame and starved the
/// WiFi ISR / RTOS tick. `PANEL` is only touched from this callback and from
/// startup, and LVGL never re-enters the flush callback, so taking the driver
/// out for the transfer and putting it back is sound: the window where `PANEL`
/// is `None` is unobservable by any other context.
pub fn flush(refresh: &DisplayRefresh<DRAW_BUF_PIXELS>) {
    let area = &refresh.area;
    if area.x2 < area.x1 || area.y2 < area.y1 {
        return; // LVGL should never do this; avoid i16 underflow below.
    }
    let w = (area.x2 - area.x1 + 1) as u16;
    let h = (area.y2 - area.y1 + 1) as u16;
    let count = (w as usize) * (h as usize);
    if count > refresh.colors.len() {
        // A slice index panic in no_std means a reboot, so bail out instead.
        return;
    }

    let colors = refresh.colors[..count]
        .iter()
        .map(|c| Rgb565::new(c.r(), c.g(), c.b()));

    let mut panel = critical_section::with(|cs| PANEL.borrow(cs).borrow_mut().take());

    if let Some(panel) = panel.as_mut() {
        if panel
            .set_pixels(
                area.x1 as u16,
                area.y1 as u16,
                area.x1 as u16 + w - 1,
                area.y1 as u16 + h - 1,
                colors,
            )
            .is_err()
        {
            // Previously swallowed: a dead SPI/DC line would just leave a
            // stale frame with no trace in the log. Warn once.
            static WARNED: AtomicBool = AtomicBool::new(false);
            if !WARNED.swap(true, Ordering::Relaxed) {
                println!("PANEL: set_pixels failed (SPI/DC error)");
            }
        }
    }

    critical_section::with(|cs| *PANEL.borrow(cs).borrow_mut() = panel);
}
