//! `BenchPort` (specs/architecture/bench-peripherals.md, "`BenchPort`"; `port.c`): 16 output pins and
//! six words of plain storage, four of them behind one burst register too.

use sim::memory::{Access, BusFault, CallbackRange, MemoryView, View};

use super::{SLOT, WHOLE_SLOT, register};

const OUT: u32 = 0x00;
const SETCLR: u32 = 0x04;
/// `CFG0` to `CFG5`, a word each.
const CFG: core::ops::RangeInclusive<u32> = 0x08..=0x1C;
const BURST: u32 = 0x40;
const BINDEX: u32 = 0x44;
/// The registers that `BURST` writes in turn, from `CFG0` on.
const BURSTS: u32 = 4;

/// `OUT`'s bits 15:0, the pins.
const PINS: u32 = 0xFFFF;

/// `BenchPort`'s registers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BenchPort {
    out: u32,
    cfg: [u32; 6],
    /// The register of `CFG0` to `CFG3` that `BURST` writes next.
    index: u32,
}

/// The index in `CFG0` to `CFG5` of a register offset in [`CFG`].
fn cfg_index(register: u32) -> usize {
    ((register - CFG.start()) / 4) as usize
}

impl BenchPort {
    /// The register at `register` read; `SETCLR`, `BURST`, and an offset that names none read 0.
    fn read(&self, register: u32) -> u32 {
        match register {
            OUT => self.out,
            r if CFG.contains(&r) => self.cfg[cfg_index(r)],
            BINDEX => self.index,
            _ => 0,
        }
    }

    /// `value` written to `register`: `SETCLR` sets the pins of its bits 15:0, then clears those of its bits 31:16,
    /// so a clear wins; `BURST` writes `CFG[n]`, and `n` steps through 0 to 3, which `BINDEX` sets.
    fn write(&mut self, register: u32, value: u32) {
        match register {
            OUT => self.out = value & PINS,
            SETCLR => self.out = (self.out | (value & PINS)) & !(value >> 16),
            r if CFG.contains(&r) => self.cfg[cfg_index(r)] = value,
            BURST => {
                let n = self.index % BURSTS;
                self.cfg[n as usize] = value;
                self.index = (n + 1) % BURSTS;
            }
            BINDEX => self.index = value % BURSTS,
            _ => {}
        }
    }
}

/// `BenchPort` as the bus sees it: one callback range over its slot, both ways, and no bytes.
impl MemoryView for BenchPort {
    const SIZE: u32 = SLOT;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = WHOLE_SLOT;

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        let reg = register(&access)?;
        Ok(Self::read(self, reg))
    }

    fn write(
        &mut self,
        _: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        let reg = register(&access)?;
        Self::write(self, reg, value);
        Ok(())
    }
}
