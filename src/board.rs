//! Board geometry, wiring notes and RGB565 colour helpers.
//!
//! Hardware: M128-240240-RGB-7-V1.0, 7-pin round GC9A01 (no BL pin).
//!   VCC -> 3V3              GND -> GND
//!   SCL -> GPIO12 (SPI2 SCK)  SDA -> GPIO11 (SPI2 MOSI)
//!   DC  -> GPIO10             CS  -> GPIO9
//!   RST -> GPIO18
//! DHT11 DATA -> GPIO4 (4.7k external pull-up recommended), BOOT key -> GPIO0.
//!
//! This panel needs INVON, otherwise red/green/blue appear as cyan/magenta/
//! yellow. Its panel subpixel order is BGR: without `ColorOrder::Bgr`, RGB565
//! red and blue are swapped (warm orange sunrise / count-down digits render as
//! pale blue).

/// Native panel resolution.
pub const SCREEN_W: u16 = 240;
pub const SCREEN_H: u16 = 240;

/// LVGL draw buffer size in PIXELS (not bytes). 240*40 = 9600 px = 19200 B.
pub const DRAW_BUF_PIXELS: usize = (SCREEN_W as usize) * 40;

/// Fireworks canvas occupies the upper area; labels/button sit below it.
pub const FW_W: i16 = 240;
pub const FW_H: i16 = 120;
pub const FW_BUF_BYTES: usize = (FW_W as usize) * (FW_H as usize) * 2; // RGB565

/// Pack 8-bit RGB into RGB565 bits.
pub const fn rgb565(r: u8, g: u8, b: u8) -> u16 {
    ((r as u16 & 0xF8) << 8) | ((g as u16 & 0xFC) << 3) | (b as u16 >> 3)
}
