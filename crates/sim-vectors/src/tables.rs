//! The sets of decode tables the classes come from, each with the architecture whose verdicts decide its words: the
//! core's, on a core without an FPU, and the FPU's, on one with it. An instruction's index counts the core's first, so the
//! FPU's come after them and no index of the core's depends on them.

use std::sync::LazyLock;

use sim::desc::__private::{Encoding, Tables};
use sim::desc::InstructionEntry;
use sim::time::Cycles1;
use sim_arch_armv8m::__private::{Verdict, verdict};
use sim_arch_armv8m::descriptions::{FP_TABLES, TABLES};
use sim_arch_armv8m::{Armv8m, Armv8mConfig, Fpu, PriorityBits};

use crate::format::Insn;

/// A set of decode tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Set {
    /// The core's.
    Core,
    /// The FPU's, whose cases have an FP state.
    Fpu,
}

impl Set {
    /// The set of the instruction `i`.
    pub(crate) fn of(i: usize) -> Self {
        if i < TABLES.instructions().len() {
            Self::Core
        } else {
            Self::Fpu
        }
    }

    /// Its tables.
    fn tables(self) -> &'static Tables<Armv8m> {
        match self {
            Self::Core => &TABLES,
            Self::Fpu => &FP_TABLES,
        }
    }

    /// The index of its first instruction.
    fn first(self) -> usize {
        match self {
            Self::Core => 0,
            Self::Fpu => TABLES.instructions().len(),
        }
    }

    /// The indices of its instructions.
    pub(crate) fn instructions(self) -> std::ops::Range<usize> {
        self.first()..self.first() + self.tables().instructions().len()
    }

    /// The architecture of its verdicts: the board's, with the DSP extension and four priority bits.
    pub(crate) fn arch(self) -> &'static Armv8m {
        static CORE: LazyLock<Armv8m> = LazyLock::new(|| {
            let config = Armv8mConfig {
                priority_bits: PriorityBits::Four,
                dsp: true,
            };
            let arch = Armv8m::new(config, |_| Cycles1::ONE);
            #[expect(
                clippy::expect_used,
                reason = "invariant-not-enforced: one-cycle-costs a refill of one cycle per class fits a block's charge"
            )]
            arch.expect("one cycle per class")
        });
        static FPU: LazyLock<Armv8m> = LazyLock::new(|| CORE.clone().with_fpu(Fpu::FPV5_SINGLE));
        match self {
            Self::Core => &CORE,
            Self::Fpu => &FPU,
        }
    }

    /// What its tables find for `insn`: the indices of the instruction and of its encoding.
    pub(crate) fn found(self, insn: Insn) -> Option<(usize, usize)> {
        let found = match insn {
            Insn::Narrow(hw) => self.tables().find16(hw),
            Insn::Wide(hw1, hw2) => self.tables().find32(hw1, hw2),
        };
        found.map(|(i, e)| (self.first() + i, e))
    }

    /// The translator's verdict on `insn` at `pc` and `itstate` on its architecture.
    pub(crate) fn verdict(self, insn: Insn, pc: u32, itstate: u8) -> Verdict {
        let halfwords = match insn {
            // #[gamma::skip(literal.int_increment, reason = "the decoder ignores the second halfword of a 16-bit word")]
            Insn::Narrow(hw) => [hw, 0],
            Insn::Wide(hw1, hw2) => [hw1, hw2],
        };
        verdict(self.arch(), halfwords, pc, itstate)
    }
}

/// The instruction `i` of the sets, the core's first.
pub(crate) fn entry(i: usize) -> &'static InstructionEntry<Armv8m> {
    let set = Set::of(i);
    set.tables().instructions()[i - set.first()]
}

/// The encoding `e` of the instruction `i`.
pub(crate) fn encoding((i, e): (usize, usize)) -> &'static Encoding<Armv8m> {
    &entry(i).encodings()[e]
}
