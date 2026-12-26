//! `BenchFifo` (specs/architecture/bench-peripherals.md, "`BenchFifo`"; `fifo.c`) without its wires and its source:
//! while `READY`, `RX` has the next item of a counting sequence.

use sim::memory::{Access, BusFault, CallbackRange, MemoryView, View};

use super::{SLOT, WHOLE_SLOT, register};

const CTRL: u32 = 0x00;
const PERIOD: u32 = 0x04;
const RX: u32 = 0x08;
const STATUS: u32 = 0x0C;

/// `CTRL`'s bits 4:0: `SRC`, `IE`, `DMAEN`, and `WIRE`, stored and acting on nothing, and `READY`.
const CTRL_BITS: u32 = 0x1F;
/// `CTRL`'s bit 4, `READY`.
const READY: u32 = 1 << 4;
/// `STATUS` while `READY`: `NE`, and the level 1 in bits 11:8.
const NOT_EMPTY: u32 = 0x101;

/// `BenchFifo`'s registers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BenchFifo {
    ctrl: u32,
    period: u32,
    /// The next item of the counting sequence.
    next: u32,
}

impl BenchFifo {
    fn ready(&self) -> bool {
        self.ctrl & READY != 0
    }

    /// The register at `register` read: while `READY`, `RX` returns the next item and advances the sequence and
    /// `STATUS` reads `NE` with the level 1; while not, both read 0 and the sequence stays. `TX` and an offset that
    /// names none read 0.
    fn read(&mut self, register: u32) -> u32 {
        match register {
            CTRL => self.ctrl,
            PERIOD => self.period,
            RX if self.ready() => {
                let item = self.next;
                self.next = item.wrapping_add(1);
                item
            }
            STATUS if self.ready() => NOT_EMPTY,
            _ => 0,
        }
    }

    /// `value` written to `register`: `CTRL` and `PERIOD` store it, and a write of `READY` neither restarts nor
    /// advances the sequence; `TX` has no wire, and `STATUS`'s `OVR` never sets, so both ignore it.
    fn write(&mut self, register: u32, value: u32) {
        match register {
            CTRL => self.ctrl = value & CTRL_BITS,
            PERIOD => self.period = value,
            _ => {}
        }
    }
}

/// `BenchFifo` as the bus sees it: one callback range over its slot, both ways, and no bytes.
impl MemoryView for BenchFifo {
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
