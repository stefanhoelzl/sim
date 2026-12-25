//! `BenchFlag` (specs/architecture/bench-board.md, "`BenchFlag` (+0x0000)"): a flag that sets `DELAY` cycles after a
//! `START`, with eight more that set with it, and plain storage.

use sim::signal::Edges;
use sim::time::{AccessInstant, Instant};

use crate::sig::{BENCH, BenchCycle};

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
pub(super) struct BenchFlag {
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
            edges: Edges::new(BENCH, Instant::from_ps(0)),
        }
    }
}

impl BenchFlag {
    /// The count that the callbacks ask at an access.
    pub(super) const fn edges(&mut self) -> &mut Edges {
        &mut self.edges
    }

    /// The bench cycle of an access at `at`.
    pub(super) fn cycle(&self, at: AccessInstant<'_>) -> BenchCycle {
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
    pub(super) fn read(&mut self, register: u32, t: BenchCycle) -> u32 {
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
    pub(super) fn write(&mut self, register: u32, value: u32, t: BenchCycle) {
        match register {
            CTRL => self.ctrl = value & CTRL_BITS,
            START => {
                self.flags = Flags::Pending {
                    at: t.after(self.delay.into()),
                };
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
