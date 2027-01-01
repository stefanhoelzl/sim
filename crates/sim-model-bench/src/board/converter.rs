//! The converter, `ADC` (specs/architecture/bench-peripherals.md, "The converter"; `converter.c`).

use sim::memory::{Access, BusFault, CallbackRange, MemoryView, View};
use sim::signal::{Change, Digital, Input, Level};
use sim::time::Instant;

use super::{BenchCycle, SLOT, WHOLE_SLOT, register};

const CTRL: u32 = 0x00;
const START: u32 = 0x04;
const DR: u32 = 0x08;
const COUNT: u32 = 0x0C;
const SR: u32 = 0x10;
const LVL: u32 = 0x14;

/// `CTRL`'s bit 0, `EN`, and bit 3, `LEVEL`; the bits a write keeps.
const EN: u32 = 1;
const LEVEL: u32 = 1 << 3;
const CTRL_BITS: u32 = 0xF;
/// `MODE`, `CTRL`'s bits 2:1: a `START` write, `TIM0`'s update, back to back.
const BY_START: u32 = 0;
const BY_TIM0: u32 = 1;
const BACK_TO_BACK: u32 = 2;

/// `SR`'s flags.
const EOC: u32 = 1;
const HALF: u32 = 1 << 1;
const FULL: u32 = 1 << 2;
const OVR: u32 = 1 << 8;

/// The ring's entries.
const RING: usize = 32;
/// The bench cycles of a conversion.
const CONVERSION: u64 = 3_721;
/// The input table's step in bench cycles, its entries, and its µV per entry.
const STEP: u64 = 160_000;
const ENTRIES: u64 = 64;
const UV_PER_ENTRY: i64 = 50_000;
/// The code's full scale: 4 096 codes over 3.3 V.
const CODES: u64 = 4_096;
const FULL_SCALE_UV: u64 = 3_300_000;

/// The converter's registers, its ring, its conversion in flight, and its inputs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Converter {
    ctrl: u32,
    lvl: u32,
    sr: u32,
    ring: [u16; RING],
    head: usize,
    n: usize,
    /// The end of the conversion in flight.
    end: Option<BenchCycle>,
    /// The instant of the last `EN` rising.
    en_at: BenchCycle,
    /// The code of the conversion in flight, sampled at its start.
    code: u16,
    /// The codes into the ring since reset.
    codes: u64,
    /// `TIM0`'s update.
    pub(crate) trigger: Input<Digital>,
    /// `TIM0`'s start: its last change's instant times the input in mode 1.
    pub(crate) origin: Input<Digital>,
}

impl Default for Converter {
    fn default() -> Self {
        Self {
            ctrl: 0,
            lvl: 0,
            sr: 0,
            // #[gamma::skip(literal.int_increment, reason = "a reset value that every start sets again before a read")]
            ring: [0; RING],
            // #[gamma::skip(literal.int_increment, reason = "a reset value that every start sets again before a read")]
            head: 0,
            n: 0,
            end: None,
            en_at: BenchCycle::default(),
            // #[gamma::skip(literal.int_increment, reason = "a reset value that every start sets again before a read")]
            code: 0,
            codes: 0,
            trigger: Input::new(Digital::LOW),
            origin: Input::new(Digital::LOW),
        }
    }
}

/// The table's entry `j`: 50 000 j µV for j below 32, 50 000 (64 - j) after.
fn entry(j: u64) -> i64 {
    let j = j.cast_signed();
    // #[gamma::skip(relational.lt_to_le, reason = "the input table's entry 32 is the same either way")]
    // #[gamma::skip(literal.int_increment, reason = "the input table's entry 32 is the same either way")]
    if j < 32 {
        UV_PER_ENTRY * j
    } else {
        UV_PER_ENTRY * (64 - j)
    }
}

/// The input at `tau` in µV: one entry per 160 000 cycles, linear between, rounded down (`input_uv`).
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "between two entries of 0 to 1 600 000 µV"
)]
fn input_uv(tau: u64) -> u32 {
    let j = (tau / STEP) % ENTRIES;
    let r = (tau % STEP).cast_signed();
    let (a, b) = (entry(j), entry((j + 1) % ENTRIES));
    (a + ((b - a) * r).div_euclid(STEP.cast_signed())) as u32
}

/// The code of `uv`: floor(uv × 4 096 / 3 300 000), at most 4 095.
fn code_of(uv: u32) -> u16 {
    (u64::from(uv) * CODES / FULL_SCALE_UV).min(CODES - 1) as u16
}

impl Converter {
    /// Its codes since reset.
    pub(crate) const fn codes(&self) -> u64 {
        self.codes
    }

    /// `MODE`.
    const fn mode(&self) -> u32 {
        (self.ctrl >> 1) & 3
    }

    /// The slot: the end of the conversion in flight.
    fn schedule(&self, view: &mut View<'_>) {
        view.wake_at(self.end.map(BenchCycle::instant));
    }

    /// A conversion started at `t`, sampling the input then; during one, dropped with an overrun (`converter_start`).
    /// The input is timed from `TIM0`'s start in mode 1, from the `EN` write otherwise.
    fn start(&mut self, t: BenchCycle) {
        if self.end.is_some() {
            self.sr |= OVR;
            return;
        }
        self.end = Some(t.after(CONVERSION));
        let from = if self.mode() == BY_TIM0 {
            BenchCycle::of(self.origin.last().at)
        } else {
            self.en_at
        };
        let uv = if self.ctrl & LEVEL != 0 {
            self.lvl
        } else {
            input_uv(t.get().wrapping_sub(from.get()))
        };
        self.code = code_of(uv);
    }

    /// The conversion's end at `at`: its code into the ring, or an overrun into a full one; back to back, the next
    /// starts at once (`converter_fire`).
    fn fire(&mut self, at: BenchCycle) {
        self.end = None;
        if self.n == RING {
            self.sr |= OVR;
        } else {
            self.ring[(self.head + self.n) % RING] = self.code;
            self.n += 1;
            self.codes += 1;
            self.sr |= EOC;
            if self.n == 16 {
                self.sr |= HALF;
            }
            if self.n == RING {
                self.sr |= FULL;
            }
        }
        if self.ctrl & EN != 0 && self.mode() == BACK_TO_BACK {
            self.start(at);
        }
    }

    /// The wake-up at `at`: the conversion that ends there; the slot set again.
    pub(crate) fn wake(&mut self, view: &mut View<'_>, at: Instant) {
        let t = BenchCycle::of(at);
        // The slot is the conversion's end, so the wake-up comes at it.
        self.end
            // #[gamma::skip(relational.le_to_ge, reason = "a wake-up at its own slot: the slot is the conversion's end")]
            .filter(|&end| end <= t)
            .into_iter()
            .for_each(|end| self.fire(end));
        self.schedule(view);
    }

    /// The register `reg` (`converter_read`).
    fn read(&mut self, reg: u32) -> u32 {
        match reg {
            CTRL => self.ctrl,
            DR => {
                if self.n == 0 {
                    return 0;
                }
                let code = self.ring[self.head];
                self.head = (self.head + 1) % RING;
                self.n -= 1;
                u32::from(code)
            }
            #[expect(clippy::cast_possible_truncation, reason = "at most RING, 32")]
            COUNT => self.n as u32,
            SR => core::mem::take(&mut self.sr),
            LVL => self.lvl,
            _ => 0,
        }
    }

    /// `value` written to the register `reg` at `t` (`converter_write`): `EN` falling lets a conversion in flight end
    /// into the ring, and starts no more.
    fn write(&mut self, view: &mut View<'_>, reg: u32, value: u32, t: BenchCycle) {
        match reg {
            CTRL => {
                let old = self.ctrl;
                self.ctrl = value & CTRL_BITS;
                let was = old & EN != 0;
                // #[gamma::skip(logical.and_remove_left, reason = "en_at set also by a write that leaves EN clear: only start reads it, which runs with EN set, after the rising write that sets it anew")]
                // #[gamma::skip(bitwise.and_to_or, reason = "the same: a test always true sets en_at also with EN clear, read by no start before EN rises again")]
                if self.ctrl & EN != 0 && !was {
                    self.en_at = t;
                }
                let old_mode = (old >> 1) & 3;
                if self.ctrl & EN != 0
                    && self.mode() == BACK_TO_BACK
                    && (!was || old_mode != BACK_TO_BACK)
                {
                    self.start(t);
                }
                self.schedule(view);
            }
            START => {
                if self.ctrl & EN != 0 && self.mode() == BY_START {
                    self.start(t);
                    self.schedule(view);
                }
            }
            LVL => self.lvl = value,
            _ => {}
        }
    }

    /// The reaction to `TIM0`'s update: in mode 1, a conversion at its instant.
    pub(crate) fn on_trigger(&mut self, view: &mut View<'_>, change: Change<Digital>) {
        let rose = change.edge() == Some(Level::High);
        let starts = self.ctrl & EN != 0 && self.mode() == BY_TIM0;
        // #[gamma::skip(logical.and_remove_left, reason = "the update line carries pulses alone, each set at its rise, so each change of it is a rise")]
        if rose && starts {
            self.start(BenchCycle::of(change.at));
            self.schedule(view);
        }
    }
}

/// The converter as the bus sees it: one callback range over its slot, both ways, and no bytes.
impl MemoryView for Converter {
    const SIZE: u32 = SLOT;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = WHOLE_SLOT;

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        Ok(Self::read(self, register(&access)?))
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        let reg = register(&access)?;
        let t = BenchCycle::of(access.instant().into());
        Self::write(self, view, reg, value, t);
        Ok(())
    }
}
