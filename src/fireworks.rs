//! 作品1: particle fireworks rendered into an LVGL canvas.

use core::cell::RefCell;

use alloc::boxed::Box;
use alloc::vec;
use critical_section::Mutex;
use esp_println::println;
use lvgl::widgets::Canvas;
use lvgl::{Align, LvResult, Widget};

use crate::board::{rgb565, FW_BUF_BYTES, FW_H, FW_W};
use crate::capi;

/// Maximum simultaneous particles.
const MAX_PARTICLES: usize = 90;

#[derive(Clone, Copy)]
struct Particle {
    x: i16,
    y: i16,
    vx: i16, // sub-pixel velocity: units of 1/16 px per tick
    vy: i16,
    life: u16, // remaining ticks
    color: u16,
}

impl Particle {
    const EMPTY: Self = Self {
        x: 0,
        y: 0,
        vx: 0,
        vy: 0,
        life: 0,
        color: 0,
    };
}

struct Fireworks {
    particles: [Particle; MAX_PARTICLES],
    rocket: Option<Particle>,
    target_y: i16,
    /// Deterministic PRNG (xorshift32), avoids depending on esp-hal RNG.
    rng: u32,
    /// Set by the button event / BOOT key, consumed by the animation loop.
    launch_req: bool,
}

impl Fireworks {
    const fn new() -> Self {
        Self {
            particles: [Particle::EMPTY; MAX_PARTICLES],
            rocket: None,
            target_y: 30,
            rng: 0x1234_5678,
            launch_req: false,
        }
    }

    fn rand(&mut self) -> u32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        x
    }

    fn rand_range(&mut self, min: i16, max: i16) -> i16 {
        min + ((self.rand() as u32 % (max as u32 - min as u32 + 1)) as i16)
    }

    fn start_rocket(&mut self) {
        let x = self.rand_range(40, FW_W - 40);
        self.target_y = self.rand_range(20, 70);
        self.rocket = Some(Particle {
            x,
            y: FW_H - 4,
            vx: 0,
            vy: -(6 * 16), // -6 px/tick
            life: 200,
            color: rgb565(0xFF, 0xE0, 0x40),
        });
    }

    fn explode(&mut self, cx: i16, cy: i16) {
        // Pick a palette for this explosion.
        let palette: [u16; 4] = [
            rgb565(0xFF, 0x40, 0x80), // pink-red
            rgb565(0xFF, 0xD0, 0x40), // gold
            rgb565(0x40, 0xE0, 0xFF), // cyan
            rgb565(0xC0, 0x60, 0xFF), // purple
        ];
        let base = palette[(self.rand() as usize) % palette.len()];

        // Use a local RNG state so we can iterate particles mutably without
        // borrowing `self` twice.
        let mut rng = self.rng;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            rng
        };

        let mut spawned = 0;
        for p in self.particles.iter_mut() {
            if p.life != 0 {
                continue;
            }
            // Integer angle in [0, 256) -> small sin/cos lookup table,
            // avoids libm (no_std target has no f32::sin/cos).
            let idx = (next() & 0xFF) as usize;
            let speed = 24 + (next() % 56) as i16; // 1.5..5.0 px/tick in 1/16 units
            p.x = cx;
            p.y = cy;
            p.vx = ((SIN256[(idx + 64) & 0xFF] as i32 * speed as i32) / 128) as i16; // cos
            p.vy = ((SIN256[idx] as i32 * speed as i32) / 128) as i16; // sin
            p.life = 45 + (next() % 40) as u16;
            p.color = if (next() & 3) == 0 { 0xFFFF } else { base };
            spawned += 1;
            if spawned >= 60 {
                break;
            }
        }
        self.rng = rng;
    }

    /// Advance physics one tick. Returns true if the canvas needs redraw.
    fn tick(&mut self) -> bool {
        let mut dirty = false;

        if self.launch_req {
            self.launch_req = false;
            if self.rocket.is_none() {
                self.start_rocket();
            }
            dirty = true;
        }

        if let Some(r) = self.rocket.as_mut() {
            r.y += r.vy / 16;
            r.life -= 1;
            dirty = true;
            let reached = r.y <= self.target_y || r.life == 0;
            if reached {
                let (x, y) = (r.x, r.y);
                self.rocket = None;
                self.explode(x, y);
            }
        }

        for p in self.particles.iter_mut() {
            if p.life == 0 {
                continue;
            }
            p.x += p.vx / 16;
            p.y += p.vy / 16;
            p.vy += 5; // gravity: 5/16 px per tick^2
            p.life -= 1;
            dirty = true;
        }

        dirty
    }
}

/// sin(2*pi*i/256) * 128, i = 0..255. Generated once at build time; used for
/// fireworks particle directions without pulling in libm on no_std.
const SIN256: [i16; 256] = [
       0,    3,    6,    9,   13,   16,   19,   22,
      25,   28,   31,   34,   37,   40,   43,   46,
      49,   52,   55,   58,   60,   63,   66,   68,
      71,   74,   76,   79,   81,   84,   86,   88,
      91,   93,   95,   97,   99,  101,  103,  105,
     106,  108,  110,  111,  113,  114,  116,  117,
     118,  119,  121,  122,  122,  123,  124,  125,
     126,  126,  127,  127,  127,  128,  128,  128,
     128,  128,  128,  128,  127,  127,  127,  126,
     126,  125,  124,  123,  122,  122,  121,  119,
     118,  117,  116,  114,  113,  111,  110,  108,
     106,  105,  103,  101,   99,   97,   95,   93,
      91,   88,   86,   84,   81,   79,   76,   74,
      71,   68,   66,   63,   60,   58,   55,   52,
      49,   46,   43,   40,   37,   34,   31,   28,
      25,   22,   19,   16,   13,    9,    6,    3,
       0,   -3,   -6,   -9,  -13,  -16,  -19,  -22,
     -25,  -28,  -31,  -34,  -37,  -40,  -43,  -46,
     -49,  -52,  -55,  -58,  -60,  -63,  -66,  -68,
     -71,  -74,  -76,  -79,  -81,  -84,  -86,  -88,
     -91,  -93,  -95,  -97,  -99, -101, -103, -105,
    -106, -108, -110, -111, -113, -114, -116, -117,
    -118, -119, -121, -122, -122, -123, -124, -125,
    -126, -126, -127, -127, -127, -128, -128, -128,
    -128, -128, -128, -128, -127, -127, -127, -126,
    -126, -125, -124, -123, -122, -122, -121, -119,
    -118, -117, -116, -114, -113, -111, -110, -108,
    -106, -105, -103, -101,  -99,  -97,  -95,  -93,
     -91,  -88,  -86,  -84,  -81,  -79,  -76,  -74,
     -71,  -68,  -66,  -63,  -60,  -58,  -55,  -52,
     -49,  -46,  -43,  -40,  -37,  -34,  -31,  -28,
     -25,  -22,  -19,  -16,  -13,   -9,   -6,   -3,
];

/// `*mut lv_obj_t` is not `Send`; every access happens on the single LVGL
/// thread, which is the invariant this newtype states once.
#[derive(Clone, Copy)]
struct CanvasObj(capi::Obj);
// SAFETY: the handle is never sent to another thread; `Send` is only needed so
// it can live in a static `Mutex<RefCell<_>>`.
unsafe impl Send for CanvasObj {}

static CANVAS: Mutex<RefCell<Option<CanvasObj>>> = Mutex::new(RefCell::new(None));
static FIREWORKS: Mutex<RefCell<Fireworks>> = Mutex::new(RefCell::new(Fireworks::new()));

fn canvas() -> Option<capi::Obj> {
    critical_section::with(|cs| CANVAS.borrow(cs).borrow().map(|c| c.0))
}

/// Create the 240x120 canvas, give it a leaked RGB565 buffer and hand the raw
/// handle to the renderer. The `Canvas` wrapper is dropped afterwards: lvgl-rs
/// widget wrappers do not own (never delete) the underlying C object.
pub fn init() -> LvResult<capi::Obj> {
    let mut canvas = Canvas::new()?;
    let buf: &'static mut [u8] = Box::leak(vec![0u8; FW_BUF_BYTES].into_boxed_slice());
    let obj = capi::ptr_of(&canvas)?;
    capi::canvas_set_buffer(obj, buf, FW_W, FW_H);
    capi::canvas_fill(obj, rgb565(0x08, 0x0A, 0x20));
    canvas.set_size(FW_W, FW_H)?;
    canvas.set_align(Align::TopMid, 0, 0)?;
    critical_section::with(|cs| *CANVAS.borrow(cs).borrow_mut() = Some(CanvasObj(obj)));
    Ok(obj)
}

/// Ask for a launch; consumed by the next `tick`.
pub fn request_launch() {
    critical_section::with(|cs| FIREWORKS.borrow(cs).borrow_mut().launch_req = true);
}

/// Advance physics one tick. Returns true if the canvas needs redraw.
pub fn tick() -> bool {
    critical_section::with(|cs| FIREWORKS.borrow(cs).borrow_mut().tick())
}

/// Draw the current fireworks state into the canvas.
pub fn render() {
    let Some(obj) = canvas() else {
        return;
    };

    // Snapshot the model in a short critical section, then draw outside it:
    // clearing a 240x120 canvas from LVGL costs ~1 ms and must not mask
    // interrupts. 90 particles = ~1 KB of copying per frame.
    let mut particles = [Particle::EMPTY; MAX_PARTICLES];
    let rocket = critical_section::with(|cs| {
        let fw = FIREWORKS.borrow(cs).borrow();
        particles.copy_from_slice(&fw.particles);
        fw.rocket
    });

    // Clear canvas to dark navy.
    capi::canvas_fill(obj, rgb565(0x08, 0x0A, 0x20));

    if let Some(r) = rocket {
        draw_px(obj, r.x, r.y, r.color);
        draw_px(obj, r.x, r.y + 1, r.color);
    }

    // Draw particles. Fade brightness as life runs out.
    for p in particles.iter() {
        if p.life == 0 {
            continue;
        }
        let faded = if p.life > 20 {
            p.color
        } else {
            let factor = p.life as u32 * 255 / 20;
            let r = (((p.color >> 11) & 0x1F) as u32 * factor / 255) as u16;
            let g = (((p.color >> 5) & 0x3F) as u32 * factor / 255) as u16;
            let b = ((p.color & 0x1F) as u32 * factor / 255) as u16;
            (r << 11) | (g << 5) | b
        };
        draw_px(obj, p.x, p.y, faded);
        draw_px(obj, p.x, p.y + 1, faded);
    }

    capi::invalidate(obj);
}

#[inline]
fn draw_px(obj: capi::Obj, x: i16, y: i16, color: u16) {
    if x < 0 || y < 0 || x >= FW_W || y >= FW_H {
        return;
    }
    capi::canvas_px(obj, x, y, color);
}

/// Log the first canvas so a wiring/UI regression is visible in the console.
pub fn log_ready() {
    println!("UI: canvas ready {}x{}", FW_W, FW_H);
}
