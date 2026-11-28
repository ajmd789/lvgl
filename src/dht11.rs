//! Minimal DHT11 driver for ESP32-S3 (no_std, esp-hal 1.x).
//!
//! Wiring: VCC -> 3V3, GND -> GND, DATA -> GPIO4.
//! A 4.7k external pull-up is recommended; the internal pull-up is also
//! enabled here so a bare sensor usually works over short wires.

use esp_hal::{
    delay::Delay,
    gpio::{Flex, InputConfig, OutputConfig, Pull},
};

#[derive(Clone, Copy, Debug)]
pub struct Reading {
    pub temperature: u8,
    pub temperature_decimal: u8,
    pub humidity: u8,
    pub humidity_decimal: u8,
}

pub struct Dht11 {
    pin: Flex<'static>,
    delay: Delay,
}

impl Dht11 {
    pub fn new(pin: Flex<'static>) -> Self {
        Self {
            pin,
            delay: Delay::new(),
        }
    }

    /// Read one sample. DHT11 updates at most once per second, so call this
    /// no faster than every 2 seconds.
    pub fn read(&mut self) -> Option<Reading> {
        // ---- Start signal: MCU pulls the bus low for ~20 ms -----------------
        self.pin.apply_output_config(&OutputConfig::default());
        self.pin.set_output_enable(true);
        self.pin.set_input_enable(false);
        self.pin.set_high();
        self.delay.delay_micros(500);

        self.pin.set_low();
        self.delay.delay_micros(20_000);
        self.pin.set_high();
        self.delay.delay_micros(30);

        // ---- Release bus and wait for sensor response ----------------------
        self.pin.set_output_enable(false);
        self.pin.apply_input_config(&InputConfig::default().with_pull(Pull::Up));
        self.pin.set_input_enable(true);

        // Sensor pulls low ~80 us, then high ~80 us.
        if !self.wait_level(false, 200) {
            return None;
        }
        if !self.wait_level(true, 200) {
            return None;
        }
        // First bit starts with a low phase.
        if !self.wait_level(false, 200) {
            return None;
        }

        // ---- Read 5 bytes (40 bits) ----------------------------------------
        let mut bytes = [0u8; 5];
        for byte in bytes.iter_mut() {
            let mut value = 0u8;
            for _ in 0..8 {
                // We are in the ~50 us low phase; wait for it to go high.
                if !self.wait_level(true, 100) {
                    return None;
                }
                // Measure the high phase. 26-28 us => 0, ~70 us => 1.
                let mut count = 0u32;
                while self.pin.is_high() && count < 100 {
                    self.delay.delay_micros(1);
                    count += 1;
                }
                if count >= 100 {
                    return None;
                }
                value <<= 1;
                // On this ESP32-S3 a 1 us delay loop costs ~3 us in practice:
                // measured widths are ~10 for bit 0 and ~32 for bit 1.
                if count > 20 {
                    value |= 1;
                }
            }
            *byte = value;
        }

        // DHT11 checksum: low 8 bits of the first four bytes.
        let sum = bytes[0]
            .wrapping_add(bytes[1])
            .wrapping_add(bytes[2])
            .wrapping_add(bytes[3]);
        if sum != bytes[4] {
            return None;
        }
        // A floating/broken bus often yields all-zero bytes with a valid
        // checksum. DHT11 cannot report 0% RH and 0 C at the same time here.
        if bytes[0] == 0 && bytes[2] == 0 {
            return None;
        }

        // DHT11 frame: [RH int, RH frac, T int, T frac, checksum]. The
        // fractional bytes are normally 0 on a real DHT11, but keep them so
        // the UI can always render one decimal digit. Guard against garbage.
        let humidity_decimal = if bytes[1] <= 9 { bytes[1] } else { 0 };
        let temperature_decimal = if bytes[3] <= 9 { bytes[3] } else { 0 };

        Some(Reading {
            humidity: bytes[0],
            humidity_decimal,
            temperature: bytes[2],
            temperature_decimal,
        })
    }

    /// Wait until the bus reaches `high`, with a bounded number of 1 us polls.
    fn wait_level(&mut self, high: bool, limit: u32) -> bool {
        let mut count = 0u32;
        loop {
            let matched = if high { self.pin.is_high() } else { self.pin.is_low() };
            if matched {
                return true;
            }
            if count >= limit {
                return false;
            }
            self.delay.delay_micros(1);
            count += 1;
        }
    }
}
