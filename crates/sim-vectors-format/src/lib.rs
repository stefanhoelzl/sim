//! The ISA vectors' files and what the board, its runner, and the ISA tests share (tests/vectors/README.md): the
//! windows of the memory map and the pattern's bytes, in `core`; behind the feature `alloc` (on by default), the
//! inputs, results, and expected files, the state an instruction runs from, and its outcome.
//!
//! ```text
//!  core:   layout (the windows), regions(pc), Memory, Pattern::byte, input_hash, Fp and FpEnd (an FP case's state)
//!  alloc:  Insn, State, Outcome, InputFile (I), ResultFile (R), ExpectedFile (E)
//!          programs: the start state, Outcome, ResultFile (R), ExpectedFile (E) of the board's programs
//! ```
//!
//! ```
//! use sim_vectors_format::{Memory, Pattern, layout};
//!
//! let p = Pattern { memory: Memory::Word(0x1234_5678), sp: false };
//! assert_eq!(p.byte(layout::DATA + 1), 0x56);
//! ```

#![no_std]
#![forbid(unsafe_code)]

#[cfg(feature = "alloc")]
extern crate alloc;

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
#[cfg(test)]
use sim_test_support as _;

mod fp;
pub use fp::{FP_DEFAULT, FP_MARKERS, FPDSCR_BITS, FPSCR_BITS, Fp, FpEnd};

#[cfg(feature = "alloc")]
mod format;
#[cfg(feature = "alloc")]
pub use format::*;
#[cfg(feature = "alloc")]
pub mod programs;

/// The memory map of the cases: three windows in the STM32U575's SRAM1.
///
/// They lie in SRAM1 (RM0456 r7 §2.3.2 Figure 4 p.142), all of it
/// zero but a case's regions; the board's runner and its vector table lie outside them, at `0x2003_0000` in SRAM2.
pub mod layout {
    /// The code window: the instruction under test is in it. Read-only to the case, on the board and in the ISA tests.
    pub const CODE: u32 = 0x2000_0000;
    /// Its size.
    pub const CODE_SIZE: u32 = 0x1_0000;
    /// The data window: the base registers of loads and stores point into it.
    pub const DATA: u32 = 0x2001_8000;
    /// Its size.
    pub const DATA_SIZE: u32 = 0x3000;
    /// The stack window, after the data window: both stack pointers point into it.
    pub const STACK: u32 = 0x2001_B000;
    /// Its size.
    pub const STACK_SIZE: u32 = 0x2000;
    /// The end of the stack window.
    pub const STACK_TOP: u32 = STACK + STACK_SIZE;
}

/// The regions of a case whose pc is `pc`, start and end.
///
/// From the pc rounded down to 4 minus 0x1010, 0x2030 bytes within the code window; the whole data window; the whole
/// stack window. An input's pattern fills them, the instruction is written at the pc, and the rest of the memory is
/// zero.
#[must_use]
pub fn regions(pc: u32) -> [(u32, u32); 3] {
    let low = (pc & !3).saturating_sub(0x1010);
    let code_end = layout::CODE + layout::CODE_SIZE;
    let start = low.clamp(layout::CODE, code_end);
    [
        (start, low.saturating_add(0x2030).clamp(start, code_end)),
        (layout::DATA, layout::DATA + layout::DATA_SIZE),
        (layout::STACK, layout::STACK_TOP),
    ]
}

/// What the words of memory hold, the pattern's function of the address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Memory {
    /// Every word this.
    Word(u32),
    /// Every byte of the function of this number: 0 odd, 1 even, 2 half, 3 word.
    Function(usize),
    /// Words that are branch targets in the code window, their low two bits these.
    Targets(u32),
    /// The bytes no store writes: low nibble 6, the high nibble stepping by 5 from byte to byte.
    Store,
}

impl Memory {
    /// The byte at `addr`; without its low two bits where a word of it is loaded to SP (`sp`), so that the word is a
    /// multiple of 4 at any alignment.
    #[must_use]
    pub fn byte(self, addr: u32, sp: bool) -> u8 {
        let lane = |word: u32| word.to_le_bytes()[addr as usize % 4];
        let byte = match self {
            Self::Word(word) => lane(word),
            Self::Function(k) => {
                let sign = match k {
                    0 => addr,
                    1 => addr.wrapping_add(1),
                    2 => addr >> 1,
                    _ => addr >> 2,
                } & 1;
                // Below 128.
                let low = u8::try_from(2 + u64::from(addr) * 37 % 125).unwrap_or(0);
                if sign == 1 { low | 0x80 } else { low }
            }
            Self::Targets(bits) => lane(layout::CODE + 0x4000 + ((addr >> 2 & 0xFF) << 6) + bits),
            Self::Store => u8::try_from(((addr % 16 * 5 + 3) % 16) << 4 | 6).unwrap_or(0),
        };
        if sp { byte & !3 } else { byte }
    }
}

/// The memory of an input: a [`Memory`], each byte without its low two bits where `sp` is set.
///
/// Its token: `w<word>` every word that word, `f<k>` the function `k`, `t<bits>` the branch-target words, `s` the
/// store bytes, and a `/sp` suffix where `sp` is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pattern {
    /// What the words hold.
    pub memory: Memory,
    /// Whether the low two bits of every byte are clear.
    pub sp: bool,
}

impl Pattern {
    /// The byte at `addr`.
    #[must_use]
    pub fn byte(self, addr: u32) -> u8 {
        self.memory.byte(addr, self.sp)
    }

    /// The little-endian word at `addr`, a multiple of 4.
    #[must_use]
    pub fn word(self, addr: u32) -> u32 {
        u32::from_le_bytes([0, 1, 2, 3].map(|n| self.byte(addr + n)))
    }
}

/// FNV-1a of 64 bits of `bytes`, the hash of an input's filled state (its full line, `Input::hash`): a results line
/// carries it, so that `record` steps again only the inputs whose state changed.
#[must_use]
pub const fn input_hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut i = 0;
    while i < bytes.len() {
        h ^= bytes[i] as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
        i += 1;
    }
    h
}

/// How the board steps a run: the route of an unmasked run (`route`, behind the feature `alloc`), and the mode word of
/// a batch, which the runner reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Each run stops at a BKPT at its pc; the debugger steps it with halting debug, and an NMI collects it.
    Halting = 0,
    /// The runner steps each run itself with the `DebugMonitor` step (`DEMCR.MON_STEP`), halting debug off.
    Monitor = 1,
    /// A BKPT's own route: halting debug and `DebugMonitor` off, no step; the BKPT escalates to a `HardFault` with
    /// `HFSR.DEBUGEVT` [DDI0553 rB.z §B13.4.1 RDVCR], which collects it. A WFI runs the same way and sleeps, which the
    /// host sees in `DHCSR.S_SLEEP` and ends with a halt.
    Bkpt = 2,
}

impl Mode {
    /// The mode of a batch header's word.
    #[must_use]
    pub const fn of(word: u32) -> Option<Self> {
        match word & 0xFF {
            0 => Some(Self::Halting),
            1 => Some(Self::Monitor),
            2 => Some(Self::Bkpt),
            _ => None,
        }
    }
}

/// Whether the condition of the IT block's instruction passes, as ITSTATE and the flags of `xpsr` say; outside an IT
/// block it passes [DDI0553 rB.z §C1.3.2 p.462, §E2.1.56 p.1945-1946].
#[must_use]
pub fn condition_passed(xpsr: u32) -> bool {
    if xpsr & 0x0600_FC00 == 0 {
        return true; // no IT block
    }
    let flag = |bit: u32| xpsr >> bit & 1 == 1;
    let (n, z, c, v) = (flag(31), flag(30), flag(29), flag(28));
    // IT[7:5], the base condition, and IT[4], the inversion.
    let holds = match xpsr >> 13 & 0b111 {
        0 => z,
        1 => c,
        2 => n,
        3 => v,
        4 => c && !z,
        5 => n == v,
        6 => n == v && !z,
        _ => return true,
    };
    holds != flag(12)
}

#[cfg(test)]
mod tests;
