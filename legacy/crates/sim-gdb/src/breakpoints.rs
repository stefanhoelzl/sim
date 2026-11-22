//! Breakpoints (`Z0`/`Z1`, `z0`/`z1`): an FPB v2 comparator where one is free (`FP_COMPn` = `BPADDR` [31:1] |
//! `BE` [0], 0 to disable [DDI0553 rB.z §D1.2.108 p.1653]), as many as the core has (`FP_CTRL.NUM_CODE`, M33 of
//! the U585: 8, debug.md §4); a software breakpoint (`Z0`) falls back to writing `BKPT #0` over the instruction's
//! first halfword (debug.md) and checks that the write took (code in memory a bus write
//! cannot change gets no breakpoint). Comparators match instruction starts only (FPB-mid-block S1).

use std::collections::BTreeMap;

use sim_types::{Addr, DebugAccess, MemFault};

use crate::target::{FP_COMP0, FP_CTRL};

/// `FP_CTRL` write: `KEY` [1] and `ENABLE` [0] [DDI0553 rB.z §D1.2.109 p.1655].
const FP_ENABLE: u32 = 0b11;
/// `BKPT #0` [DDI0553 rB.z §C2.4.17].
const BKPT: [u8; 2] = 0xBE00_u16.to_le_bytes();

/// How a breakpoint is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// FPB comparator `n`.
    Comparator(usize),
    /// `BKPT` written over these original bytes.
    Software([u8; 2]),
}

/// Why a breakpoint could not be set.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum InsertError {
    /// A hardware breakpoint and every comparator in use.
    NoComparator,
    /// The access port faulted, or the `BKPT` write did not change the code at this address.
    Memory(MemFault),
}

impl From<MemFault> for InsertError {
    fn from(f: MemFault) -> Self {
        Self::Memory(f)
    }
}

/// The breakpoints set, by halfword address.
#[derive(Debug, Default)]
pub(crate) struct Breakpoints {
    comparators: usize,
    set: BTreeMap<u32, Kind>,
}

impl Breakpoints {
    /// The probe connected: forgets every breakpoint (after a snapshot restore the core's comparators are
    /// back at the snapshot's), learns the comparator count, clears the comparators and enables the FPB.
    ///
    /// # Errors
    /// A fault of the access port.
    pub(crate) fn attach(&mut self, t: &mut dyn DebugAccess) -> Result<(), MemFault> {
        self.set.clear();
        let ctrl = t.read_word(FP_CTRL)?;
        self.comparators =
            usize::try_from((ctrl >> 4 & 0xF) | (ctrl >> 12 & 0x7) << 4).unwrap_or(0);
        for n in 0..self.comparators {
            t.write_word(comparator(n), 0)?;
        }
        t.write_word(FP_CTRL, FP_ENABLE)
    }

    /// Sets a breakpoint at `addr` (bit 0 ignored); a set one stays. `hardware` (`Z1`) only on a comparator.
    ///
    /// # Errors
    /// [`InsertError`].
    pub(crate) fn insert(
        &mut self,
        t: &mut dyn DebugAccess,
        addr: u32,
        hardware: bool,
    ) -> Result<(), InsertError> {
        let addr = addr & !1;
        if self.set.contains_key(&addr) {
            return Ok(());
        }
        let free =
            (0..self.comparators).find(|n| !self.set.values().any(|&k| k == Kind::Comparator(*n)));
        let kind = match free {
            Some(n) => {
                t.write_word(comparator(n), addr | 1)?;
                Kind::Comparator(n)
            }
            None if hardware => return Err(InsertError::NoComparator),
            None => Kind::Software(write_bkpt(t, addr)?),
        };
        self.set.insert(addr, kind);
        Ok(())
    }

    /// Removes the breakpoint at `addr` (bit 0 ignored), if one is set.
    ///
    /// # Errors
    /// A fault of the access port.
    pub(crate) fn remove(&mut self, t: &mut dyn DebugAccess, addr: u32) -> Result<(), MemFault> {
        match self.set.remove(&(addr & !1)) {
            Some(Kind::Comparator(n)) => t.write_word(comparator(n), 0),
            Some(Kind::Software(orig)) => t.write(Addr::new(addr & !1), &orig),
            None => Ok(()),
        }
    }

    /// Removes every breakpoint.
    ///
    /// # Errors
    /// A fault of the access port (the breakpoints not yet removed stay set).
    pub(crate) fn clear(&mut self, t: &mut dyn DebugAccess) -> Result<(), MemFault> {
        while let Some(&addr) = self.set.keys().next() {
            self.remove(t, addr)?;
        }
        Ok(())
    }
}

/// The address of `FP_COMPn`.
fn comparator(n: usize) -> u32 {
    FP_COMP0 + 4 * u32::try_from(n).unwrap_or(0)
}

/// Writes `BKPT` at `addr` and checks it took; the original bytes.
fn write_bkpt(t: &mut dyn DebugAccess, addr: u32) -> Result<[u8; 2], MemFault> {
    let a = Addr::new(addr);
    let mut orig = [0; 2];
    t.read(a, &mut orig)?;
    t.write(a, &BKPT)?;
    let mut now = [0; 2];
    t.read(a, &mut now)?;
    if now == BKPT {
        Ok(orig)
    } else {
        Err(MemFault { addr: a })
    }
}

#[cfg(test)]
#[path = "breakpoints/tests.rs"]
mod tests;
