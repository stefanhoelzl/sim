//! `BenchDma`'s 2D unit (specs/architecture/bench-dma.md, "`BenchDma`'s 2D unit"; `dma_2d.c`): a fill, a copy, a blend,
//! and a blend of a constant color, over memory alone.
//!
//! An eager operation makes each pixel at its own cycle, by one to three transfers of the master; the framework makes the
//! pixels of a lazy one by [`Unit::make`] where something looks ([`lazy`]). A read of the output or of `START` sees
//! exactly the pixels up to it.

use sim::memory::{Step, Transfer, Width};

use super::BenchCycle;
use super::dma::memory;

mod lazy;

// The registers, offsets from `CTRL2D`; the surfaces' lie between `AREA` and `COLOR`, an address and an offset each.
const CTRL2D: u32 = 0x00;
const STATUS2D: u32 = 0x04;
const AREA: u32 = 0x08;
const SURFACES: core::ops::RangeInclusive<u32> = 0x0C..=0x20;
const COLOR: u32 = 0x24;
const ALPHA: u32 = 0x28;

/// `CTRL2D`'s bit 0, `START`.
const START: u32 = 1;
/// `DONEIE` and `ERRIE`, `STATUS2D`'s flags one bit higher.
const ENABLES: u32 = 0x6;
/// What `CTRL2D` keeps of a write, but for `START`.
const CTRL_BITS: u32 = 0x736;
// `STATUS2D`'s flags.
const DONE: u32 = 1;
const ERR: u32 = 1 << 1;

/// `CTRL2D`'s `MODE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Fill,
    Copy,
    Blend,
    /// A blend of `COLOR`.
    Constant,
}

/// A buffer of pixels; its number is its place among the registers and among `CTRL2D`'s formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Surface {
    Foreground = 0,
    Background = 1,
    Output = 2,
}

/// A surface's registers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Place {
    /// The address of its first pixel.
    first: u32,
    /// The pixels skipped after each line.
    skip: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Argb8888,
    Rgb565,
}

impl Format {
    const fn width(self) -> Width {
        match self {
            Self::Argb8888 => Width::W32,
            Self::Rgb565 => Width::W16,
        }
    }

    /// The color of a pixel's `bits`: RGB565 is opaque, and its channels grow by their own high bits.
    const fn color(self, bits: u32) -> Color {
        match self {
            Self::Argb8888 => Color {
                a: bits >> 24,
                r: bits >> 16 & 0xFF,
                g: bits >> 8 & 0xFF,
                b: bits & 0xFF,
            },
            Self::Rgb565 => {
                let (r, g, b) = (bits >> 11 & 0x1F, bits >> 5 & 0x3F, bits & 0x1F);
                Color {
                    a: 0xFF,
                    r: r << 3 | r >> 2,
                    g: g << 2 | g >> 4,
                    b: b << 3 | b >> 2,
                }
            }
        }
    }

    /// The bits of `color`: RGB565 takes the high bits of its channels.
    const fn bits(self, color: Color) -> u32 {
        let Color { a, r, g, b } = color;
        match self {
            Self::Argb8888 => a << 24 | r << 16 | g << 8 | b,
            Self::Rgb565 => (r >> 3) << 11 | (g >> 2) << 5 | b >> 3,
        }
    }
}

/// A color, 8 bits a channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Color {
    a: u32,
    r: u32,
    g: u32,
    b: u32,
}

impl Color {
    /// The color over `back`, which counts as opaque, by its own alpha times `alpha`; every division rounds down.
    const fn over(self, back: Self, alpha: u32) -> Self {
        let a = self.a * alpha / 255;
        let rest = 255 - a;
        Self {
            a: 0xFF,
            r: (self.r * a + back.r * rest) / 255,
            g: (self.g * a + back.g * rest) / 255,
            b: (self.b * a + back.b * rest) / 255,
        }
    }
}

/// The transfer of a pixel that the bus answers next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// The foreground's read.
    Foreground,
    /// The background's, under the foreground's color.
    Background(Color),
    /// The output's write.
    Output,
}

/// The unit's registers and its operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Unit {
    /// `CTRL2D` without `START`, which `at` tells.
    ctrl: u32,
    status: u32,
    area: u32,
    places: [Place; 3],
    color: u32,
    alpha: u32,
    /// The next pixel's cycle; [`BenchCycle::NEVER`] while `START` is 0, and while the operation runs lazily.
    at: BenchCycle,
    /// The first pixel's cycle of a lazy operation.
    lazy: Option<BenchCycle>,
    /// The next pixel's column and line.
    pixel: (u32, u32),
    stage: Stage,
}

impl Default for Unit {
    fn default() -> Self {
        Self {
            ctrl: 0,
            status: 0,
            area: 0,
            places: [Place::default(); 3],
            color: 0,
            alpha: 0xFF,
            at: BenchCycle::NEVER,
            lazy: None,
            // #[gamma::skip(literal.int_increment, reason = "a reset value that every start sets again before a read")]
            pixel: (0, 0),
            stage: Stage::Output,
        }
    }
}

impl Unit {
    /// The cycle of the next pixel that a wake-up makes; [`BenchCycle::NEVER`] while no operation runs eagerly.
    pub(super) const fn at(&self) -> BenchCycle {
        self.at
    }

    /// Whether an operation runs: `START`.
    pub(super) fn is_on(&self) -> bool {
        self.at != BenchCycle::NEVER || self.lazy.is_some()
    }

    /// The bytes of a pixel of the output.
    pub(super) const fn pixel_bytes(&self) -> u32 {
        self.format(Surface::Output).width().bytes()
    }

    /// Whether its line is high: a flag with its enable.
    pub(super) const fn line(&self) -> bool {
        self.status & (self.ctrl & ENABLES) >> 1 != 0
    }

    const fn mode(&self) -> Mode {
        match self.ctrl >> 4 & 3 {
            0 => Mode::Fill,
            1 => Mode::Copy,
            2 => Mode::Blend,
            _ => Mode::Constant,
        }
    }

    const fn format(&self, surface: Surface) -> Format {
        if self.ctrl >> (8 + surface as u32) & 1 == 0 {
            Format::Argb8888
        } else {
            Format::Rgb565
        }
    }

    /// The surfaces of a pixel, in the order of its transfers.
    const fn surfaces(&self) -> &'static [Surface] {
        use Surface::{Background, Foreground, Output};
        match self.mode() {
            Mode::Fill => &[Output],
            Mode::Copy => &[Foreground, Output],
            Mode::Blend => &[Foreground, Background, Output],
            Mode::Constant => &[Background, Output],
        }
    }

    /// The cycles of a pixel, 2 for each transfer.
    const fn pace(&self) -> u64 {
        2 * self.surfaces().len() as u64
    }

    /// The pixels of a line, and the lines.
    const fn size(&self) -> (u32, u32) {
        (self.area >> 16, self.area & 0xFFFF)
    }

    /// The address on `surface` of the pixel in the column `x` of the line `y`, modulo 2^32, so a skip near 2^32 leads
    /// backwards.
    const fn address(&self, surface: Surface, (x, y): (u32, u32)) -> u32 {
        let place = self.places[surface as usize];
        let pixels = y
            .wrapping_mul(self.size().0.wrapping_add(place.skip))
            .wrapping_add(x);
        let bytes = self.format(surface).width().bytes();
        place.first.wrapping_add(pixels.wrapping_mul(bytes))
    }

    /// The transfer of the next pixel on `surface`, where a memory holds it.
    fn transfer(&self, surface: Surface) -> Option<Transfer> {
        memory(
            self.address(surface, self.pixel),
            self.format(surface).width(),
        )
    }

    /// The operation ends with `flag`.
    const fn end(&mut self, flag: u32) {
        self.status |= flag;
        self.at = BenchCycle::NEVER;
        self.lazy = None;
    }

    /// The operation ends with an error; the pixels before it stay.
    pub(super) const fn fail(&mut self) {
        self.end(ERR);
    }

    /// `START` written at `t`: refused for an `AREA` with a 0, and for an RGB565 input with an ARGB8888 output.
    fn start(&mut self, t: BenchCycle) {
        let (line, lines) = self.size();
        let grows = self.format(Surface::Output) == Format::Argb8888
            && self
                .surfaces()
                .iter()
                .any(|&surface| self.format(surface) == Format::Rgb565);
        if line == 0 || lines == 0 || grows {
            self.fail();
            return;
        }
        self.pixel = (0, 0);
        self.at = t.after(self.pace());
    }

    /// The pixel that is due: its first transfer; or an error where one of its addresses is in no memory, and then it
    /// reads nothing.
    pub(super) fn pixel(&mut self) -> Option<Step> {
        if self
            .surfaces()
            .iter()
            .any(|&surface| self.transfer(surface).is_none())
        {
            self.fail();
            return None;
        }
        match self.mode() {
            Mode::Fill => self.write_output(self.color),
            Mode::Copy | Mode::Blend => {
                self.stage = Stage::Foreground;
                self.transfer(Surface::Foreground).map(Step::Read)
            }
            Mode::Constant => self.read_background(self.constant()),
        }
    }

    fn read_background(&mut self, foreground: Color) -> Option<Step> {
        self.stage = Stage::Background(foreground);
        self.transfer(Surface::Background).map(Step::Read)
    }

    fn write_output(&mut self, bits: u32) -> Option<Step> {
        self.stage = Stage::Output;
        self.transfer(Surface::Output)
            .map(|to| Step::Write(to, bits))
    }

    /// The pixel's last transfer answered `value`, at `t`: its next one, or none where the pixel is made.
    pub(super) fn answer(&mut self, value: u32, t: BenchCycle) -> Option<Step> {
        let output = self.format(Surface::Output);
        match self.stage {
            Stage::Foreground => {
                let format = self.format(Surface::Foreground);
                if self.mode() == Mode::Blend {
                    self.read_background(format.color(value))
                } else if
                // #[gamma::skip(cond.always_false, reason = "a shortcut: a pixel to a color and back to its own format is itself")]
                format == output {
                    self.write_output(value)
                } else {
                    self.write_output(output.bits(format.color(value)))
                }
            }
            Stage::Background(foreground) => {
                let back = self.format(Surface::Background).color(value);
                self.write_output(output.bits(foreground.over(back, self.alpha)))
            }
            Stage::Output => {
                self.advance(t);
                None
            }
        }
    }

    /// The pixel is made at `t`: the next one, or the operation's end.
    fn advance(&mut self, t: BenchCycle) {
        let (line, lines) = self.size();
        let (x, y) = self.pixel;
        self.pixel = if x + 1 < line { (x + 1, y) } else { (0, y + 1) };
        if self.pixel.1 < lines {
            self.at = t.after(self.pace());
        } else {
            self.end(DONE);
        }
    }

    /// The register at `register`; an offset that names none reads 0.
    pub(super) fn read(&self, register: u32) -> u32 {
        match register {
            CTRL2D => self.ctrl | u32::from(self.is_on()),
            STATUS2D => self.status,
            AREA => self.area,
            r if SURFACES.contains(&r) => {
                let (surface, skips) = surface_register(r);
                let place = &self.places[surface];
                if skips { place.skip } else { place.first }
            }
            COLOR => self.color,
            ALPHA => self.alpha,
            _ => 0,
        }
    }

    /// `value` written to `register` at `t`: while an operation runs, `STATUS2D` alone takes one.
    pub(super) fn write(&mut self, register: u32, value: u32, t: BenchCycle) {
        match register {
            STATUS2D => self.status &= !value,
            _ if self.is_on() => {}
            CTRL2D => {
                self.ctrl = value & CTRL_BITS;
                if value & START != 0 {
                    self.start(t);
                }
            }
            AREA => self.area = value,
            r if SURFACES.contains(&r) => {
                let (surface, skips) = surface_register(r);
                let place = &mut self.places[surface];
                *(if skips {
                    &mut place.skip
                } else {
                    &mut place.first
                }) = value;
            }
            COLOR => self.color = value,
            ALPHA => self.alpha = value & 0xFF,
            _ => {}
        }
    }
}

/// The surface's number of a register in [`SURFACES`], and whether it is its offset.
const fn surface_register(register: u32) -> (usize, bool) {
    let k = (register - *SURFACES.start()) / 4;
    ((k / 2) as usize, k % 2 == 1)
}
