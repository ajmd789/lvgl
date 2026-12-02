//! Minimal DHT11 driver for ESP32-S3 (no_std, esp-hal 1.x).
//!
//! Wiring: VCC -> 3V3, GND -> GND, DATA -> GPIO4.
//! A 4.7k external pull-up is recommended; the internal pull-up is also
//! enabled here so a bare sensor usually works over short wires.
//!
//! Timing note: one frame is ~4 ms of edge-to-edge polling, and a "0" is only
//! 26 us of high level versus 70 us for a "1". A single 20 us ISR (WiFi RX) or
//! a preemption in that window flips bits, so the sampling phase runs with
//! interrupts disabled. 4 ms every 2 s is 0.2% duty: cheap next to a corrupted
//! sample, and far cheaper than the 4 ms *per frame* the panel flush used to
//! mask (see `display::flush`).

use esp_hal::{
    delay::Delay,
    gpio::{Flex, InputConfig, OutputConfig, Pull},
    time::{Duration, Instant},
};

/// Hard cap on how long the sampling phase may mask interrupts. A healthy frame
/// is ~4 ms; if the sensor dies mid-frame every wait can burn its full timeout
/// (up to 8 x 600 us per byte), so bound the whole frame explicitly instead of
/// only bounding each edge.
const FRAME_BUDGET: Duration = Duration::from_millis(6);

#[derive(Clone, Copy, Debug)]
pub struct Reading {
    pub temperature: u8,
    pub temperature_decimal: u8,
    pub humidity: u8,
    pub humidity_decimal: u8,
}

/// Why a sample was discarded. The DHT11 protocol has no error codes, so the
/// only way to tell "sensor is dead" from "we got preempted mid-frame" is to
/// report which stage failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DhtError {
    /// After the 20 ms start pulse the bus stayed high: no sensor answering
    /// (missing, unpowered, wrong pin, or a pull-up so weak the edge is lost).
    NoResponse,
    /// Sensor pulled the bus low but never released it: stuck bus / long wire.
    StuckLow,
    /// ACK arrived but the first bit's low phase never started: framing glitch.
    FrameStart,
    /// A bit's high phase never ended within the timeout: bus stuck high, or
    /// the loop was preempted for longer than a whole bit slot.
    BitTimeout,
    /// 40 bits read but the checksum byte did not match. Almost always a
    /// timing error: an interrupt stretched a 26 us "0" pulse past the
    /// 0/1 threshold.
    Checksum,
    /// All-zero payload with a valid checksum: floating / unpowered bus.
    AllZero,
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
    pub fn read(&mut self) -> Result<Reading, DhtError> {
        self.start_signal();
        // Interrupts stay on for the 20 ms pulse (nothing there is edge
        // sensitive) and are only masked for the frame itself.
        let bytes = critical_section::with(|_cs| self.sample_frame())?;
        decode(&bytes)
    }

    /// MCU pulls the bus low for ~20 ms, then releases it and idles high.
    fn start_signal(&mut self) {
        self.pin.apply_output_config(&OutputConfig::default());
        self.pin.set_output_enable(true);
        self.pin.set_input_enable(false);
        self.pin.set_high();
        self.delay.delay_micros(500);

        self.pin.set_low();
        self.delay.delay_micros(20_000);
        self.pin.set_high();
        self.delay.delay_micros(30);
    }

    /// Switch to input, then clock in the ACK and the 40 data bits.
    ///
    /// Runs inside a critical section: a 26 us "0" and a 70 us "1" are only
    /// 20 us apart from the decision threshold, which is less than one WiFi
    /// ISR.
    fn sample_frame(&mut self) -> Result<[u8; 5], DhtError> {
        let start = Instant::now();
        self.pin.set_output_enable(false);
        self.pin.apply_input_config(&InputConfig::default().with_pull(Pull::Up));
        self.pin.set_input_enable(true);

        // Sensor pulls low ~80 us, then high ~80 us.
        if !self.wait_level(false, 200) {
            return Err(DhtError::NoResponse);
        }
        if !self.wait_level(true, 200) {
            return Err(DhtError::StuckLow);
        }
        // First bit starts with a low phase.
        if !self.wait_level(false, 200) {
            return Err(DhtError::FrameStart);
        }

        // ---- Read 5 bytes (40 bits) ----------------------------------------
        let mut bytes = [0u8; 5];
        for byte in bytes.iter_mut() {
            let mut value = 0u8;
            for _ in 0..8 {
                // Bail out before the frame exceeds its interrupt-off budget.
                if start.elapsed() > FRAME_BUDGET {
                    return Err(DhtError::BitTimeout);
                }
                // We are in the ~50 us low phase; wait for it to go high.
                if !self.wait_level(true, 100) {
                    return Err(DhtError::BitTimeout);
                }
                // Measure the high phase. 26-28 us => 0, ~70 us => 1.
                let mut count = 0u32;
                while self.pin.is_high() && count < 100 {
                    self.delay.delay_micros(1);
                    count += 1;
                }
                if count >= 100 {
                    return Err(DhtError::BitTimeout);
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
        Ok(bytes)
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

fn decode(bytes: &[u8; 5]) -> Result<Reading, DhtError> {
    // DHT11 checksum: low 8 bits of the first four bytes.
    let sum = bytes[0]
        .wrapping_add(bytes[1])
        .wrapping_add(bytes[2])
        .wrapping_add(bytes[3]);
    if sum != bytes[4] {
        return Err(DhtError::Checksum);
    }
    // A floating/broken bus often yields all-zero bytes with a valid checksum.
    // DHT11 cannot report 0% RH and 0 C at the same time here.
    if bytes[0] == 0 && bytes[2] == 0 {
        return Err(DhtError::AllZero);
    }

    // DHT11 frame: [RH int, RH frac, T int, T frac, checksum]. The fractional
    // bytes are normally 0 on a real DHT11, but keep them so the UI can always
    // render one decimal digit. Guard against garbage.
    let humidity_decimal = if bytes[1] <= 9 { bytes[1] } else { 0 };
    let temperature_decimal = if bytes[3] <= 9 { bytes[3] } else { 0 };

    Ok(Reading {
        humidity: bytes[0],
        humidity_decimal,
        temperature: bytes[2],
        temperature_decimal,
    })
}
