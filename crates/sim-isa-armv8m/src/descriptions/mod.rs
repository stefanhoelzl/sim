//! The Armv8-M instructions described once each, following DDI0553 rB.z.
//!
//! The module holds the state declaration, the decoded field types, the shared helpers, the instructions, the
//! `step` and `reset`, and the decode tables computed at compile time (specs/planned/handler-tier/descriptions.md). Today's decoders and lowering stay beside them until the
//! handler tier runs them (feature 5).

mod branch;
mod data;
mod emit;
mod helpers;
mod memory;
#[cfg(test)]
mod tests;

use sim::desc::__private::{Group, HALFWORDS, Lowered, Plan, Tables, Wide, table16};
use sim::desc::{
    Bits, Bool, CoreState, Instruction, InstructionEntry, Ir, IrType, Isa, Reg, Slot, Word, ir,
};
use sim::memory::{Align, Width};

use crate::translate::{Effects, Emitter, Lowering};
use crate::{Armv8m, CostClass, Exception};

/// An instruction's entry and the lowerings of its encodings, in the entry's order.
macro_rules! described {
    ($($instruction:ty),* $(,)?) => {
        [$((
            &<$instruction as Instruction>::ENTRY,
            <$instruction as Lowered<Emitter, Effects, CostClass>>::LOWERINGS,
        )),*]
    };
}

/// The number of described instructions.
const COUNT: usize = 16;

/// Every described instruction: its entry, which [`Isa::INSTRUCTIONS`] lists, and its encodings' lowerings, which the
/// translator decodes through; one list, so the two stay in one order.
pub(crate) const DESCRIBED: [(&InstructionEntry<Armv8m>, &[Lowering]); COUNT] = described![
    data::AddImm,
    data::AddSpImm,
    data::AddReg,
    data::CmnImm,
    data::CmpImm,
    data::MovImm,
    data::MovReg,
    data::Mul,
    memory::LdrImm,
    memory::StrImm,
    memory::Ldm,
    memory::Stmdb,
    branch::B,
    branch::Bl,
    branch::Bx,
    branch::It,
];

/// The entries of [`DESCRIBED`].
const ENTRIES: [&InstructionEntry<Armv8m>; COUNT] = {
    let mut entries = [DESCRIBED[0].0; COUNT];
    let mut i = 0;
    while i < COUNT {
        entries[i] = DESCRIBED[i].0;
        i += 1;
    }
    entries
};

/// The state of an Armv8-M PE without the Security Extension and the FPU, as far as the descriptions use it.
///
/// A declaration, never built [DDI0553 rB.z §B3.3 p.71]. `r` holds R0 to R15, R13 the active stack pointer and R15
/// the pc. During an operation R15 holds the next instruction's address, which a branch helper overwrites; only
/// `step`, `reset`, and the ISA's helpers write it, since an operation's register writes take a `RegNotPc`.
/// `this_instr_addr` is the current instruction's address, which `step` stores. `next_instr_itstate` and
/// `it_state_changed` are the pseudocode's `_NextInstrITState` and `_ITStateChanged`
/// [DDI0553 rB.z §E2.1.6 p.1930, §E2.1.269 p.2034].
#[derive(CoreState)]
pub struct Armv8mState {
    r: [Word; 16],
    apsr_n: Bool,
    apsr_z: Bool,
    apsr_c: Bool,
    apsr_v: Bool,
    apsr_q: Bool,
    apsr_ge: Bits<4>,
    itstate: Bits<8>,
    epsr_t: Bool,
    this_instr_addr: Word,
    next_instr_itstate: Bits<8>,
    it_state_changed: Bool,
}

/// When an instruction sets the flags: decoding can't read ITSTATE, so an encoding that sets them only outside an IT
/// block decodes to [`SetFlags::OutsideItBlock`], which the operation tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub(crate) enum SetFlags {
    /// Never sets the flags.
    Never,
    /// Always sets the flags.
    Always,
    /// Sets the flags outside an IT block only.
    OutsideItBlock,
}

impl IrType for SetFlags {
    const BITS: u32 = 2;

    fn to_word(self) -> u32 {
        self as u32
    }
}

/// `SRType` [DDI0553 rB.z §E2.1.97 p.1959].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub(crate) enum SRType {
    /// LSL.
    Lsl,
    /// LSR.
    Lsr,
    /// ASR.
    Asr,
    /// ROR.
    Ror,
    /// RRX.
    Rrx,
}

impl IrType for SRType {
    const BITS: u32 = 3;

    fn to_word(self) -> u32 {
        self as u32
    }
}

/// The carry of an immediate: `T32ExpandImm_C`'s `carry_in` is APSR.C, which decoding can't read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub(crate) enum Carry {
    /// The carry is the one passed in: APSR.C.
    Unchanged,
    /// The carry is 0.
    Clear,
    /// The carry is 1.
    Set,
}

impl IrType for Carry {
    const BITS: u32 = 2;

    fn to_word(self) -> u32 {
        self as u32
    }
}

/// The kinds of exception the descriptions raise, as the core model records them.
impl IrType for Exception {
    const BITS: u32 = 4;

    fn to_word(self) -> u32 {
        self as u32
    }
}

static TABLE16: [u16; HALFWORDS] = table16(Armv8m::INSTRUCTIONS);
#[expect(
    clippy::large_const_arrays,
    reason = "the plan is const-evaluated only: it sizes the statics of the tables"
)]
const PLAN: Plan = Plan::new(Armv8m::INSTRUCTIONS);
static FIRST: [u16; PLAN.span()] = PLAN.first();
static GROUPS: [Group; PLAN.group_count()] = PLAN.groups();
static POOL: [u16; PLAN.pool_len()] = PLAN.pool(Armv8m::INSTRUCTIONS);

/// The decoder of the described instructions.
pub static TABLES: Tables<Armv8m> = Tables::new(
    Armv8m::INSTRUCTIONS,
    &TABLE16,
    Wide::new(&PLAN, &FIRST, &GROUPS, &POOL),
);

impl Isa for Armv8m {
    type State = Armv8mState;
    type Exception = Exception;

    const INSTRUCTIONS: &'static [&'static InstructionEntry<Self>] = &ENTRIES;

    const PC: Slot<Word> = Armv8mState::R.slot(Reg::new(15));

    const UNDEFINED: Exception = Exception::UndefInstr;

    /// One instruction [DDI0553 rB.z §E2.1.229 p.2020]: with EPSR.T clear it can't be decoded and raises INVSTATE
    /// [DDI0553 rB.z §E2.1.137 p.1980]; R15 moves to the instruction after it, which a branch overwrites; the
    /// operation runs if its condition passes; then ITSTATE advances unless the instruction wrote it
    /// [DDI0553 rB.z §E2.1.189 p.2003, §E2.1.268 p.2034].
    #[ir]
    fn step(&self, operation: Ir<Armv8m, (), ()>, length: Word) {
        if !self.state.epsr_t {
            raise(Exception::InvState);
        }
        self.state.this_instr_addr = self.state.r[15];
        self.state.r[15] = self.state.r[15] + length;
        self.state.it_state_changed = false;
        if self.condition_passed() {
            operation();
        }
        if self.state.it_state_changed {
            self.state.itstate = self.state.next_instr_itstate;
        } else {
            self.state.itstate = self.it_advance(self.state.itstate);
        }
    }

    /// `TakeReset` [DDI0553 rB.z §E2.1.402 p.2081]: LR all ones, ITSTATE clear, the stack pointer and the start
    /// from the vector table, EPSR.T from the start's bit 0. VTOR, a system register, comes with the system
    /// instructions: the table is at 0, its reset value here.
    #[ir]
    fn reset(&self) {
        self.state.r[14] = 0xFFFF_FFFF;
        self.state.itstate = 0;
        let sp = load(0, Width::W32, Align::Natural);
        let start = load(4, Width::W32, Align::Natural);
        self.state.r[13] = sp & 0xFFFF_FFFC;
        self.state.epsr_t = (start & 1) == 1;
        self.state.r[15] = start & 0xFFFF_FFFE;
    }

    /// A first halfword below `0b11101` in its top five bits starts a 16-bit instruction, every other one a
    /// 32-bit instruction [DDI0553 rB.z §E2.1.137 p.1980, line 18].
    fn length(first_halfword: u16) -> Width {
        if first_halfword >> 11 < 0b11101 {
            Width::W16
        } else {
            Width::W32
        }
    }
}
