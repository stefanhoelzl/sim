//! `BenchFlag` (specs/architecture/bench-board.md, "`BenchFlag` (+0x1000)"): a flag that sets `DELAY` cycles after a
//! `START`, with eight more that set with it, and plain storage.

use super::AccessCount;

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

/// The flags of `STATUS`: set and readable, or pending since a `START` until the count at which all nine set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flags {
    /// The flags set now, of [`FLAGS`].
    Settled(u32),
    /// All nine clear until the count `at`, all nine set from it on.
    Pending { at: AccessCount },
}

/// `BenchFlag`'s registers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BenchFlag {
    ctrl: u32,
    delay: u32,
    data: u32,
    flags: Flags,
}

impl Default for BenchFlag {
    fn default() -> Self {
        Self {
            ctrl: 0,
            delay: 0,
            data: 0,
            flags: Flags::Settled(0),
        }
    }
}

impl BenchFlag {
    /// The flags at the count `t`: pending ones whose count `t` reached are set.
    fn settle(&mut self, t: AccessCount) -> u32 {
        if let Flags::Pending { at } = self.flags
            && t >= at
        {
            self.flags = Flags::Settled(FLAGS);
        }
        match self.flags {
            Flags::Settled(set) => set,
            Flags::Pending { .. } => 0,
        }
    }

    /// The register at `register` read at the count `t`; `START` and an offset that names none read 0.
    pub(super) fn read(&mut self, register: u32, t: AccessCount) -> u32 {
        match register {
            CTRL => self.ctrl,
            DELAY => self.delay,
            STATUS => self.settle(t),
            DATA => self.data,
            _ => 0,
        }
    }

    /// `value` written to `register` at the count `t`. A `START` clears the flags and sets all nine at `t` plus the
    /// `DELAY` of now, at `t` itself for `DELAY` 0; a `START` while they are pending moves the count. A W1C of `STATUS`
    /// clears the written flags that are set; a pending flag stays pending.
    pub(super) fn write(&mut self, register: u32, value: u32, t: AccessCount) {
        match register {
            CTRL => self.ctrl = value & CTRL_BITS,
            START => {
                self.flags = Flags::Pending {
                    at: t.after(self.delay),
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
