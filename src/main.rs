//! ESP32-S3 + GC9A01 + LVGL: three "works" on one round dial.
//!
//! Module map (see `doc/CODE_CONVENTIONS.md`, no file may exceed 400 lines):
//!   board      geometry, wiring, RGB565 helpers
//!   capi       the only place raw LVGL/C pointers are touched
//!   display    panel driver static + LVGL flush callback
//!   clock      wall clock (SNTP anchor) and its 1 Hz refresh
//!   fireworks  作品1 particle animation
//!   ui         widget tree for all three works + work switching
//!   work       work enum / manager
//!   net        WiFi STA + DHCP + SNTP tasks
//!   temperature HTTP reporting of fresh DHT11 readings
//!   dht11      DHT11 driver (timing-sensitive, see its module docs)

#![no_std]
#![no_main]

extern crate alloc;

mod board;
mod capi;
mod clock;
mod display;
mod dht11;
mod fireworks;
mod net;
mod temperature;
mod ui;
mod work;

use board::{DRAW_BUF_PIXELS, SCREEN_H, SCREEN_W};
use clock::ClockCache;
use dht11::Dht11;
use embassy_executor::Spawner;
use embassy_time::{Duration as EmbassyDuration, Timer};
use esp_hal::{
    clock::CpuClock,
    delay::Delay,
    gpio::{Flex, Input, InputConfig, Level, Output, OutputConfig, Pull},
    ram,
    spi::{
        master::{Config as SpiConfig, Spi},
        Mode,
    },
    time::{Instant, Rate},
    timer::timg::TimerGroup,
};
use esp_println::println;
use lvgl::{Display, DrawBuffer};
use mipidsi::{
    interface::SpiInterface,
    models::GC9A01,
    options::{ColorInversion, ColorOrder},
    Builder,
};
use work::{Work, WorkManager};

// Brings in the panic handler and the global allocator hooks.
use esp_alloc as _;
use esp_backtrace as _;

esp_bootloader_esp_idf::esp_app_desc!();

/// DHT11 is polled every ~2 s (125 ticks of the 16 ms loop).
const DHT_READ_INTERVAL: u32 = 125;
/// Consecutive read failures tolerated before 作品3 falls back to dashes.
/// A single miss is normal (see the DHT11 timing note); a dead sensor is not.
const DHT_FAIL_LIMIT: u32 = 3;
/// BOOT long press threshold, in 16 ms ticks (~1 s).
const LONG_PRESS_TICKS: u32 = 60;

#[esp_hal::main]
async fn main(spawner: Spawner) -> ! {
    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    // P1 needs considerably more heap for the WiFi/network stack. The regular
    // region sits in dram_seg; the reclaimed region uses dram2_seg, which the
    // 2nd-stage bootloader has released and would otherwise be unused.
    esp_alloc::heap_allocator!(size: 112 * 1024);
    esp_alloc::heap_allocator!(#[ram(reclaimed)] size: 64 * 1024);

    // The radio driver needs a preemptive scheduler. Start it BEFORE WiFi.
    let timg0 = TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timg0.timer0, peripherals.FROM_CPU_INTR0);

    println!("ESP32-S3 + GC9A01 + LVGL works starting");

    // ---- SPI + GC9A01 panel ----------------------------------------------
    let spi = Spi::new(
        peripherals.SPI2,
        SpiConfig::default()
            .with_frequency(Rate::from_mhz(40))
            .with_mode(Mode::_0),
    )
    .expect("SPI init failed")
    .with_sck(peripherals.GPIO12)
    .with_mosi(peripherals.GPIO11);

    let cs = Output::new(peripherals.GPIO9, Level::High, OutputConfig::default());
    let dc = Output::new(peripherals.GPIO10, Level::Low, OutputConfig::default());
    let rst = Output::new(peripherals.GPIO18, Level::High, OutputConfig::default());

    let spi_device = embedded_hal_bus::spi::ExclusiveDevice::new_no_delay(spi, cs)
        .expect("CS init failed");

    let buffer: &'static mut [u8] = alloc::boxed::Box::leak(alloc::vec![0u8; 4096].into_boxed_slice());
    let di = SpiInterface::new(spi_device, dc, buffer);

    let mut delay = Delay::new();
    let panel = Builder::new(GC9A01, di)
        .display_size(SCREEN_W, SCREEN_H)
        .reset_pin(rst)
        .invert_colors(ColorInversion::Inverted)
        // This module's subpixel order is BGR; see `board` docs.
        .color_order(ColorOrder::Bgr)
        .init(&mut delay)
        .expect("display init failed");

    display::install(panel);
    println!("display initialized");

    // ---- LVGL -------------------------------------------------------------
    lvgl::init();

    let disp = Display::register(
        DrawBuffer::<DRAW_BUF_PIXELS>::default(),
        SCREEN_W as u32,
        SCREEN_H as u32,
        display::flush,
    )
    .expect("LVGL display register failed");
    // The display handle must outlive the program; there is nothing to unregister.
    core::mem::forget(disp);

    ui::build_ui().expect("UI build failed");
    println!("LVGL UI ready");

    // ---- P1: WiFi STA + DHCP + SNTP ---------------------------------------
    net::start(&spawner, peripherals.WIFI);

    // ---- DHT11 on GPIO4 ---------------------------------------------------
    let mut dht = Dht11::new(Flex::new(peripherals.GPIO4));
    println!("DHT11 initialized on GPIO4");

    // ---- BOOT button (GPIO0, active low) ----------------------------------
    let boot = Input::new(peripherals.GPIO0, InputConfig::default().with_pull(Pull::Up));
    let mut boot_was_down = false;
    let mut manager = WorkManager::new();
    ui::apply_work(manager.current());
    println!("WORK: boot default = {:?}", manager.current());

    let boot_clock = clock::split_epoch(clock::BUILD_EPOCH + clock::TZ_OFFSET_SECS);
    println!(
        "CLOCK: anchor UTC={} local={:02}.{:02} {:02}:{:02}:{:02} ({})",
        clock::BUILD_EPOCH,
        boot_clock.month,
        boot_clock.day,
        boot_clock.hour,
        boot_clock.minute,
        boot_clock.second,
        clock::WEEK_CN[boot_clock.weekday as usize],
    );

    let mut last_shown_sec: u64 = u64::MAX; // force first paint on loop entry
    let mut clock_cache = ClockCache::new();
    let mut loop_tick: u32 = 0;
    let mut dht_counter: u32 = 0;
    let mut press_start: u32 = 0;
    let mut dht_fail_streak: u32 = 0;

    // ---- Main loop --------------------------------------------------------
    // Cooperative 16 ms tick: the Embassy executor shares this thread with
    // the WiFi/network tasks, so we must await instead of blocking.
    loop {
        Timer::after(EmbassyDuration::from_millis(16)).await; // ~60 FPS
        lvgl::tick_inc(core::time::Duration::from_millis(16));
        loop_tick = loop_tick.wrapping_add(1);

        // BOOT: short press switches works, long press (>=1s) launches
        // fireworks while 作品1 is active.
        let boot_down = boot.is_low();
        if boot_down && !boot_was_down {
            press_start = loop_tick;
        }
        if !boot_down && boot_was_down {
            let held = loop_tick.wrapping_sub(press_start);
            if held >= LONG_PRESS_TICKS {
                if manager.current() == Work::Fireworks {
                    fireworks::request_launch();
                    println!("FIREWORKS: launch requested (BOOT long press)");
                }
            } else {
                let work = manager.toggle();
                ui::apply_work(work);
                last_shown_sec = u64::MAX; // force a clock refresh on next tick
                println!("WORK: switched to {:?}", work);
            }
        }
        boot_was_down = boot_down;

        // Sample DHT11 every ~2 s. The sensor itself cannot update faster
        // than 1 Hz, and a failed sample is common enough (see `dht11`) that
        // 作品3 holds the last good reading instead of blanking on every miss.
        dht_counter += 1;
        if dht_counter >= DHT_READ_INTERVAL {
            dht_counter = 0;
            match dht.read() {
                Ok(reading) => {
                    dht_fail_streak = 0;
                    temperature::remember(reading);
                    println!(
                        "DHT11: temperature={}.{}C humidity={}.{}%",
                        reading.temperature,
                        reading.temperature_decimal,
                        reading.humidity,
                        reading.humidity_decimal
                    );
                    ui::apply_reading(manager.current(), reading);
                }
                Err(e) => {
                    dht_fail_streak = dht_fail_streak.saturating_add(1);
                    println!(
                        "DHT11: read failed ({:?}), streak={}",
                        e, dht_fail_streak
                    );
                    if dht_fail_streak >= DHT_FAIL_LIMIT {
                        ui::clear_reading();
                    }
                }
            }
        }

        // ---- 1 Hz wall clock ---------------------------------------------
        // Hardware monotonic us, NOT loop_tick: SPI flushes / DHT11 blocking
        // reads would skew a 16 ms loop accumulator. Only whole seconds touch
        // the labels, so the 60 FPS loop keeps rendering at full speed.
        let sec = Instant::now().duration_since_epoch().as_micros() / 1_000_000;
        if sec != last_shown_sec {
            last_shown_sec = sec;
            if manager.current() != Work::Fireworks {
                clock::update_clock(manager.current(), sec, &mut clock_cache);
            }
        }

        // Advance fireworks animation; redraw canvas when active.
        if fireworks::tick() && manager.current() == Work::Fireworks {
            fireworks::render();
        }

        lvgl::task_handler();
    }
}
