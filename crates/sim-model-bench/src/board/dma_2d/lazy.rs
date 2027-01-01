//! A lazy operation of the 2D unit: what it reaches, whether its pixels can be made late, and the transform that makes
//! them, up to [`CHUNK`] at once.

use core::num::NonZeroU64;
use core::ops::Range;

use sim::memory::{BusFault, Bytes};
use sim::time::Clock;

use super::{Color, Format, Mode, Surface, Unit};
use crate::board::BenchCycle;
use crate::board::dma::span;

/// The pixels that the transform makes at once, but for a copy of one format, which goes line by line.
const CHUNK: u32 = 32;
/// Their bytes, at most.
const CHUNK_BYTES: usize = 4 * CHUNK as usize;

impl Unit {
    /// What the operation reaches, from each surface's first pixel to its last: its inputs first, whose number is beside
    /// them, and its output at 2. The skipped pixels count.
    pub(in crate::board) fn reached(&self) -> ([Range<u64>; 3], usize) {
        // #[gamma::skip(literal.int_increment, range.exclusive_to_inclusive, reason = "a range that isn't set below is past the number of inputs, and nobody reads it")]
        let (mut ranges, surfaces) = ([0..0, 0..0, 0..0], self.surfaces());
        // #[gamma::skip(arith.sub_to_div, literal.int_decrement, reason = "the output named as an input too: its own range holds the same bytes, which it reads and writes")]
        let inputs = surfaces.len() - 1;
        // #[gamma::skip(range.exclusive_to_inclusive, reason = "the range past the inputs, which nobody reads, or the output's, which is set to the same after")]
        for (range, &surface) in ranges.iter_mut().zip(&surfaces[..inputs]) {
            *range = self.reached_on(surface);
        }
        ranges[2] = self.reached_on(Surface::Output);
        (ranges, inputs)
    }

    /// The bytes from the first pixel on `surface` to its last. An eager operation whose lines go backwards also reaches
    /// bytes below the first pixel, which no range of its plan holds. Nothing shows it: the unit comes last at an instant,
    /// and the bus catches the channels up through the instant before the wake-up, so their lazy beats keep their place.
    fn reached_on(&self, surface: Surface) -> Range<u64> {
        let (line, lines) = self.size();
        let place = self.places[surface as usize];
        let step = u64::from(line) + u64::from(place.skip);
        let pixels = u64::from(lines - 1) * step + u64::from(line);
        span(
            place.first,
            pixels * u64::from(self.format(surface).width().bytes()),
        )
    }

    /// The clock of the pixels, where the framework can make them: the addresses are multiples of a pixel's size, and an
    /// input that shares a byte with the output is the output's own pixels, since each is read before it is written;
    /// another order of the reads and writes would show in the transform's chunks. Whether a pixel lies in no memory is the
    /// framework's to find, and so is a line that leads backwards, whose skip near 2^32 reaches past every memory.
    pub(in crate::board) fn clock(&self) -> Option<Clock> {
        let output = self.reached_on(Surface::Output);
        let plain = self.surfaces().iter().all(|&surface| {
            let (place, format) = (self.places[surface as usize], self.format(surface));
            let reached = self.reached_on(surface);
            let apart = reached.end <= output.start || output.end <= reached.start;
            let own = place == self.places[Surface::Output as usize]
                && format == self.format(Surface::Output);
            place.first.is_multiple_of(format.width().bytes()) && (apart || own)
        });
        let every = NonZeroU64::new(self.pace()).filter(|_| plain);
        every.map(|every| self.at.every(every))
    }

    /// The pixels of the operation.
    pub(in crate::board) const fn pixels(&self) -> u32 {
        let (line, lines) = self.size();
        line * lines
    }

    /// The cycle of the last pixel of a lazy operation; none where none runs.
    pub(in crate::board) fn last(&self) -> Option<BenchCycle> {
        let pixels = u64::from(self.pixels());
        self.lazy
            .map(|first| first.after(self.pace() * (pixels - 1)))
    }

    /// The operation, at its first pixel, runs lazily: its one wake-up is the last pixel's.
    pub(in crate::board) const fn run_lazily(&mut self) {
        self.lazy = Some(core::mem::replace(&mut self.at, BenchCycle::NEVER));
    }

    /// The lazy operation goes on eagerly after its first `made` pixels; one that isn't lazy stays as it is.
    pub(in crate::board) fn go_on_from(&mut self, made: u32) {
        if let Some(first) = self.lazy.take() {
            self.pixel = self.place_of(made);
            self.at = first.after(self.pace() * u64::from(made));
        }
    }

    /// The last pixel is made: the operation ends.
    pub(in crate::board) const fn finish(&mut self) {
        self.end(super::DONE);
    }

    /// The column and the line of the pixel `n`.
    const fn place_of(&self, n: u32) -> (u32, u32) {
        let (line, _) = self.size();
        (n % line, n / line)
    }

    /// The transform: makes the pixels `pixels` of the operation, in their order.
    pub(in crate::board) fn make(
        &self,
        pixels: Range<u32>,
        bytes: &mut Bytes<'_>,
    ) -> Result<(), BusFault> {
        let output = self.format(Surface::Output);
        let same = self.mode() == Mode::Copy && self.format(Surface::Foreground) == output;
        // #[gamma::skip(cond.always_false, reason = "only costs: a line copied in pieces, in their order")]
        let most = if same { u32::MAX } else { CHUNK };
        let (mut next, mut done) = (pixels.start, Ok(()));
        while next < pixels.end {
            let at = self.place_of(next);
            let n = (self.size().0 - at.0).min(pixels.end - next).min(most);
            done = done.and(if same {
                let [from, to] =
                    [Surface::Foreground, Surface::Output].map(|surface| self.address(surface, at));
                bytes.copy(from, to, n * output.width().bytes())
            } else {
                self.make_chunk(bytes, at, n as usize)
            });
            next += n;
        }
        done
    }

    /// Makes the `n` pixels of one line from `at` on, at most [`CHUNK`].
    fn make_chunk(&self, bytes: &mut Bytes<'_>, at: (u32, u32), n: usize) -> Result<(), BusFault> {
        let [fg, bg, output] =
            [Surface::Foreground, Surface::Background, Surface::Output].map(|s| self.format(s));
        // #[gamma::skip(literal.int_increment, reason = "the loads write each pixel that is read")]
        let [mut front, mut back] = [Pixels([0; CHUNK_BYTES]); 2];
        let (surfaces, alpha) = (self.surfaces(), self.alpha);
        let mut done = Ok(());
        if surfaces.contains(&Surface::Foreground) {
            done = bytes.load_slice(self.address(Surface::Foreground, at), front.of(fg, n));
        }
        if surfaces.contains(&Surface::Background) {
            let loaded = bytes.load_slice(self.address(Surface::Background, at), back.of(bg, n));
            // #[gamma::skip(stmt.delete_assign, reason = "a load can't fail: the ranges of a lazy operation lie in plain bytes")]
            done = done.and(loaded);
        }
        let mut made = match self.mode() {
            // #[gamma::skip(expr.increment, reason = "a pixel more in the buffer, which the store leaves out")]
            Mode::Fill => Pixels::made(output, n, |_| self.color),
            Mode::Copy => Pixels::made(output, n, |k| output.bits(fg.color(front.at(fg, k)))),
            Mode::Blend => Pixels::made(output, n, |k| {
                let under = bg.color(back.at(bg, k));
                output.bits(fg.color(front.at(fg, k)).over(under, alpha))
            }),
            Mode::Constant => {
                let constant = self.constant();
                Pixels::made(output, n, |k| {
                    output.bits(constant.over(bg.color(back.at(bg, k)), alpha))
                })
            }
        };
        let stored = bytes.store_slice(self.address(Surface::Output, at), made.of(output, n));
        done.and(stored)
    }

    /// The color of a blend of a constant, opaque.
    pub(super) const fn constant(&self) -> Color {
        Color {
            a: 0xFF,
            ..Format::Argb8888.color(self.color)
        }
    }
}

/// The bytes of up to [`CHUNK`] pixels of one line, as a memory holds them.
#[derive(Clone, Copy)]
struct Pixels([u8; CHUNK_BYTES]);

impl Pixels {
    /// The bytes of the first `n` pixels of `format`.
    fn of(&mut self, format: Format, n: usize) -> &mut [u8] {
        &mut self.0[..n * format.width().bytes() as usize]
    }

    /// The bits of the pixel `k` of `format`.
    #[inline]
    fn at(&self, format: Format, k: usize) -> u32 {
        match format {
            Format::Argb8888 => u32::from_le_bytes(self.0.as_chunks().0[k]),
            Format::Rgb565 => u16::from_le_bytes(self.0.as_chunks().0[k]).into(),
        }
    }

    /// The first `n` pixels, of `format`, the bits of each by its number.
    #[inline]
    fn made(format: Format, n: usize, bits: impl Fn(usize) -> u32) -> Self {
        // #[gamma::skip(literal.int_increment, reason = "each pixel that is stored is written before")]
        let mut made = Self([0; CHUNK_BYTES]);
        match format {
            Format::Argb8888 => {
                // #[gamma::skip(expr.increment, reason = "a pixel more in the buffer, which the store leaves out; a full one has no place for it")]
                let words = made.0.as_chunks_mut().0.iter_mut().take(n);
                let each = words.enumerate();
                each.for_each(|(k, to)| *to = bits(k).to_le_bytes());
            }
            Format::Rgb565 => {
                let halfwords = made.0.as_chunks_mut().0.iter_mut().take(n);
                halfwords.enumerate().for_each(|(k, to)| {
                    let [low, high, ..] = bits(k).to_le_bytes();
                    *to = [low, high];
                });
            }
        }
        made
    }
}
