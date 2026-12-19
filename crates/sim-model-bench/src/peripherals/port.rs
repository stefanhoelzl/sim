//! `BenchPort` (specs/architecture/bench-board.md, "`BenchPort` (+0x4000, the second +0xD000)"): 16 output pins and
//! six words of plain storage.

const OUT: u32 = 0x00;
const SETCLR: u32 = 0x04;
/// `CFG0` to `CFG5`, a word each.
const CFG: core::ops::RangeInclusive<u32> = 0x08..=0x1C;

/// `OUT`'s bits 15:0, the pins.
const PINS: u32 = 0xFFFF;

/// `BenchPort`'s registers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct BenchPort {
    out: u32,
    cfg: [u32; 6],
}

/// The index in `CFG0` to `CFG5` of a register offset in [`CFG`].
fn cfg_index(register: u32) -> usize {
    ((register - CFG.start()) / 4) as usize
}

impl BenchPort {
    /// The register at `register` read; `SETCLR` and an offset that names none read 0.
    pub(super) fn read(&self, register: u32) -> u32 {
        match register {
            OUT => self.out,
            r if CFG.contains(&r) => self.cfg[cfg_index(r)],
            _ => 0,
        }
    }

    /// `value` written to `register`: `SETCLR` sets the pins of its bits 15:0, then clears those of its bits 31:16,
    /// so a clear wins.
    pub(super) fn write(&mut self, register: u32, value: u32) {
        match register {
            OUT => self.out = value & PINS,
            SETCLR => self.out = (self.out | (value & PINS)) & !(value >> 16),
            r if CFG.contains(&r) => self.cfg[cfg_index(r)] = value,
            _ => {}
        }
    }
}
