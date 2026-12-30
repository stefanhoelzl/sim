//! The Armv8-M instructions described once each, following DDI0553 rB.z.
//!
//! The module holds the decoded field types, the shared helpers, the instructions with their encodings and
//! emitters, and the decode tables computed at compile time (specs/architecture/translator.md, "Descriptions and
//! decoding"); the types of the encodings' fields are [`crate::fields`]'s. Each description follows DDI0553's
//! pseudocode and cites its section and page.

mod alu;
mod arith;
mod bits;
mod branch;
mod control;
mod data;
mod dsp;
mod dsp_multiply;
mod emit;
pub(crate) mod fp;
pub(crate) mod helpers;
mod hints;
mod logic;
mod memory;
mod multiply;
mod packing;
mod saturate;
mod simd;
mod sync;
mod system;
#[cfg(test)]
mod tests;

/// The decode tables of the FPU's instructions, which a core with the FPU has beside [`TABLES`].
pub use fp::TABLES as FP_TABLES;

use sim::desc::__private::{Group, HALFWORDS, Lowered, Plan, Tables, Wide, table16};
use sim::desc::{Instruction, InstructionEntry, Isa};
use sim::memory::Width;

use crate::translate::{Effects, Emit, Lowering};
use crate::{Armv8m, CostClass};

/// An instruction's entry and the lowerings of its encodings, in the entry's order.
macro_rules! described {
    ($($instruction:ty),* $(,)?) => {
        [$((
            &<$instruction as Instruction>::ENTRY,
            <$instruction as Lowered<Emit, Effects, CostClass>>::LOWERINGS,
        )),*]
    };
}
use described;

/// The number of described instructions.
const COUNT: usize = 218;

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
    logic::AndImm,
    logic::AndReg,
    logic::BicImm,
    logic::BicReg,
    logic::OrrImm,
    logic::OrrReg,
    logic::OrnImm,
    logic::OrnReg,
    logic::EorImm,
    logic::EorReg,
    logic::MvnImm,
    logic::MvnReg,
    logic::TstImm,
    logic::TstReg,
    logic::TeqImm,
    logic::TeqReg,
    arith::AdcImm,
    arith::AdcReg,
    arith::SbcImm,
    arith::SbcReg,
    arith::SubImm,
    arith::SubReg,
    arith::RsbImm,
    arith::RsbReg,
    arith::CmpReg,
    arith::CmnReg,
    arith::AddSpReg,
    arith::SubSpImm,
    arith::SubSpReg,
    arith::Adr,
    arith::Movt,
    arith::MovRsr,
    multiply::Mla,
    multiply::Mls,
    multiply::Umull,
    multiply::Umlal,
    multiply::Smull,
    multiply::Smlal,
    multiply::Udiv,
    multiply::Sdiv,
    bits::Clz,
    bits::Rbit,
    bits::Rev,
    bits::Rev16,
    bits::Revsh,
    bits::Ubfx,
    bits::Sbfx,
    bits::Bfi,
    bits::Bfc,
    bits::Uxtb,
    bits::Uxth,
    bits::Sxtb,
    bits::Sxth,
    dsp::Smulxy,
    dsp::Smlaxy,
    dsp::Uxtab,
    dsp::Uxtah,
    dsp::Sxtab,
    dsp::Sxtah,
    dsp_multiply::Smulwy,
    dsp_multiply::Smlawy,
    dsp_multiply::Smuad,
    dsp_multiply::Smusd,
    dsp_multiply::Smlad,
    dsp_multiply::Smlsd,
    dsp_multiply::Smmul,
    dsp_multiply::Smmla,
    dsp_multiply::Smmls,
    dsp_multiply::Smlalxy,
    dsp_multiply::Smlald,
    dsp_multiply::Smlsld,
    dsp_multiply::Umaal,
    simd::Usad8,
    simd::Usada8,
    saturate::Ssat16,
    saturate::Usat16,
    saturate::Qadd,
    saturate::Qsub,
    saturate::Qdadd,
    saturate::Qdsub,
    simd::Sadd8,
    simd::Sadd16,
    simd::Ssub8,
    simd::Ssub16,
    simd::Sasx,
    simd::Ssax,
    simd::Qadd8,
    simd::Qadd16,
    simd::Qsub8,
    simd::Qsub16,
    simd::Qasx,
    simd::Qsax,
    simd::Shadd8,
    simd::Shadd16,
    simd::Shsub8,
    simd::Shsub16,
    simd::Shasx,
    simd::Shsax,
    simd::Uadd8,
    simd::Uadd16,
    simd::Usub8,
    simd::Usub16,
    simd::Uasx,
    simd::Usax,
    simd::Uqadd8,
    simd::Uqadd16,
    simd::Uqsub8,
    simd::Uqsub16,
    simd::Uqasx,
    simd::Uqsax,
    simd::Uhadd8,
    simd::Uhadd16,
    simd::Uhsub8,
    simd::Uhsub16,
    simd::Uhasx,
    simd::Uhsax,
    simd::Sel,
    packing::Pkh,
    packing::Sxtb16,
    packing::Uxtb16,
    packing::Sxtab16,
    packing::Uxtab16,
    saturate::Ssat,
    saturate::Usat,
    sync::Ldrex,
    sync::Ldrexb,
    sync::Ldrexh,
    sync::Strex,
    sync::Strexb,
    sync::Strexh,
    sync::Clrex,
    sync::Lda,
    sync::Ldab,
    sync::Ldah,
    sync::Stl,
    sync::Stlb,
    sync::Stlh,
    sync::Ldaex,
    sync::Ldaexb,
    sync::Ldaexh,
    sync::Stlex,
    sync::Stlexb,
    sync::Stlexh,
    memory::Ldrt,
    memory::Strt,
    memory::Ldrbt,
    memory::Strbt,
    memory::Ldrht,
    memory::Strht,
    memory::Ldrsbt,
    memory::Ldrsht,
    memory::PldLit,
    memory::PldImm,
    memory::PldReg,
    memory::PliImm,
    memory::PliReg,
    memory::ReservedHint,
    system::Mrs,
    system::Msr,
    system::Cps,
    hints::Dmb,
    hints::Dsb,
    hints::Isb,
    hints::Csdb,
    hints::Ssbb,
    hints::Pssbb,
    system::Svc,
    hints::Yield,
    system::Sev,
    system::Wfe,
    system::Wfi,
    system::Nocp,
    memory::LdrImm,
    memory::LdrLit,
    memory::LdrReg,
    memory::LdrbImm,
    memory::LdrbLit,
    memory::LdrbReg,
    memory::LdrhImm,
    memory::LdrhLit,
    memory::LdrhReg,
    memory::LdrsbImm,
    memory::LdrsbLit,
    memory::LdrsbReg,
    memory::LdrshImm,
    memory::LdrshLit,
    memory::LdrshReg,
    memory::StrImm,
    memory::StrReg,
    memory::StrbImm,
    memory::StrbReg,
    memory::StrhImm,
    memory::StrhReg,
    memory::LdrdImm,
    memory::LdrdLit,
    memory::StrdImm,
    memory::Ldm,
    memory::Ldmdb,
    memory::Stm,
    memory::Stmdb,
    branch::B,
    branch::Bl,
    branch::Bx,
    branch::It,
    control::Blx,
    control::Cbz,
    control::Tbb,
    control::Nop,
    control::Bkpt,
    control::Udf,
];

/// The entries of [`DESCRIBED`].
const ENTRIES: [&InstructionEntry<Armv8m>; COUNT] = entries(DESCRIBED);

/// The entries of the described instructions `described`.
const fn entries<const N: usize>(
    described: [(&'static InstructionEntry<Armv8m>, &'static [Lowering]); N],
) -> [&'static InstructionEntry<Armv8m>; N] {
    let mut entries = [described[0].0; N];
    let mut i = 0;
    while i < N {
        entries[i] = described[i].0;
        i += 1;
    }
    entries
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

/// `SRType` [DDI0553 rB.z §E2.1.97 p.1959]. A crate interface: the vector generator (sim-vectors) reads
/// [`crate::fields::ShiftType::decode`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum SRType {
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
    type FieldKind = crate::fields::FieldKind;
    type Facts = crate::facts::Facts;

    const INSTRUCTIONS: &'static [&'static InstructionEntry<Self>] = &ENTRIES;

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
