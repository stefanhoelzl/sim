//! `BenchFlag` (specs/architecture/bench-peripherals.md, "`BenchFlag`"; `flag.c`): a flag that sets `DELAY` cycles
//! after a `START`, with eight more that set with it, and plain storage.

use sim::memory::{Access, BusFault, CallbackRange, MemoryView, View};
use sim::signal::{Digital, Edges};
use sim::time::{AccessInstant, Instant};

use super::{BENCH, BenchCycle, SLOT, WHOLE_SLOT, register};

const CTRL: u32 = 0x00;
const START: u32 = 0x04;
const DELAY: u32 = 0x08;
const STATUS: u32 = 0x0C;
const DATA: u32 = 0x10;

/// `CTRL`'s bit: `IE`.
const CTRL_BITS: u32 = 1;
/// `DELAY`'s bits 24:0.
const DELAY_BITS: u32 = 0x01FF_FFFF;
/// `STATUS`'s flags: `F`, bit 0, and the eight `AUX`, bits 15:8.
const FLAGS: u32 = 0xFF01;

/// The flags of `STATUS`: set and readable, or pending since a `START` until the cycle at which all nine set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flags {
    /// The flags set now, of [`FLAGS`].
    Settled(u32),
    /// All nine clear until the bench cycle `at`, all nine set from it on.
    Pending { at: BenchCycle },
}

/// `BenchFlag`'s registers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BenchFlag {
    ctrl: u32,
    delay: u32,
    data: u32,
    flags: Flags,
    /// The bench clock's edges from reset: the cycle of an access.
    edges: Edges,
}

impl Default for BenchFlag {
    fn default() -> Self {
        Self {
            ctrl: 0,
            delay: 0,
            data: 0,
            flags: Flags::Settled(0),
            edges: Edges::new(Digital::clock(BENCH), Instant::from_ps(0)),
        }
    }
}

impl BenchFlag {
    /// The count that the callbacks ask at an access.
    pub(crate) const fn edges(&mut self) -> &mut Edges {
        &mut self.edges
    }

    /// The bench cycle of an access at `at`.
    fn cycle(&self, at: AccessInstant<'_>) -> BenchCycle {
        BenchCycle::new(self.edges.count(at))
    }

    /// The flags at the cycle `t`: pending ones whose cycle `t` reached are set.
    fn settle(&mut self, t: BenchCycle) -> u32 {
        match self.flags {
            Flags::Settled(set) => set,
            Flags::Pending { at } if t < at => 0,
            Flags::Pending { .. } => {
                self.flags = Flags::Settled(FLAGS);
                FLAGS
            }
        }
    }

    /// The register at `register` read at the cycle `t`; `START` and an offset that names none read 0.
    fn read(&mut self, register: u32, t: BenchCycle) -> u32 {
        match register {
            CTRL => self.ctrl,
            DELAY => self.delay,
            STATUS => self.settle(t),
            DATA => self.data,
            _ => 0,
        }
    }

    /// `value` written to `register` at the cycle `t`. A `START` clears the flags and sets all nine `DELAY` cycles
    /// later, the `DELAY` of now, at once for `DELAY` 0; a `START` while they are pending moves the cycle. A W1C of
    /// `STATUS` clears the written flags that are set; a pending flag stays pending.
    fn write(&mut self, register: u32, value: u32, t: BenchCycle) {
        match register {
            CTRL => self.ctrl = value & CTRL_BITS,
            START => {
                self.flags = Flags::Pending {
                    at: t.after(self.delay.into()),
                };
                // #[gamma::skip(stmt.delete_call, reason = "each access of STATUS settles the flags first, and nothing else looks at them")]
                self.settle(t);
            }
            DELAY => self.delay = value & DELAY_BITS,
            STATUS => {
                self.settle(t);
                if let Flags::Settled(set) = self.flags {
                    self.flags = Flags::Settled(set & !value);
                }
            }
            DATA => self.data = value,
            _ => {}
        }
    }
}

/// `BenchFlag` as the bus sees it: one callback range over its slot, both ways, and no bytes.
impl MemoryView for BenchFlag {
    const SIZE: u32 = SLOT;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = WHOLE_SLOT;

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        let reg = register(&access)?;
        let t = self.cycle(access.instant());
        Ok(Self::read(self, reg, t))
    }

    #[inline(always)]
    #[expect(
        clippy::inline_always,
        reason = "measured: called, it brings a frame into the word writes (membench-registers-status +8.6 %, ./x bench)"
    )]
    fn write(
        &mut self,
        _: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        let reg = register(&access)?;
        let t = self.cycle(access.instant());
        Self::write(self, reg, value, t);
        Ok(())
    }
}
