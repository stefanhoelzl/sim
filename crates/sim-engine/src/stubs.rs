//! The entry, exit, and miss stubs, System V: the entry saves the callee-saved host registers, aligns the stack to 16,
//! keeps the stack pointer in the context, makes the context's base the stack pointer, the top of the code's stack, fills
//! the map's registers from the state and the budget's register from the context, and jumps to the code, a block's start
//! or a stepping version's boundary; the exit stores the budget's register, restores the stack pointer, stores the map's
//! registers, and returns. The miss stub is where an empty entry of the indirect table leads. Every stub runs at depth 0,
//! the stack pointer the context's base.
//!
//! The code runs with MXCSR's control bits at the default, [`MXCSR`]: with the FTZ, the DAZ, or the rounding of a host
//! program its FP paths are wrong. A run reads them once, at its start ([`crate::native::has_default_mxcsr`]), and enters
//! every time through one of two stubs: with the default, through the entry stub, which has no test; with other ones,
//! through the holding stub, which loads the default, calls the entry stub, and puts the word back when that call returns
//! (specs/planned/floating-point/native-paths.md, "How"). Nothing between two entries of a run changes the bits: the
//! engine's Rust writes no MXCSR, and a chip's callback, a nested run among them, keeps them, as Rust and the System V ABI
//! ask of every function.
//!
//! ```text
//!  the run's start: control bits the default? ──yes──► entry stub ──► code ──► exit stub ──► the run
//!                       │ no                            ▲                          │
//!                       └──► holding stub: the default ─┘   the old word ◄─────────┘ ──► the run
//! ```
//!
//! # Invariants not enforced by types
//! - **`stub-labels-resolve`** ([`assemble`]): the stubs' code finishes; its labels are defined by the stubs
//!   themselves. No type carries it: dynasm-rs reports an undefined label only when it finalizes. Exit: none needed;
//!   the stubs are fixed code. Tests: every engine test writes the stubs at its first run.

use dynasmrt::{DynamicLabel, DynasmApi, DynasmLabelApi, dynasm};
use sim::{Assembler, BlockOut, ExitReason, HostReg, MapReg};

use crate::native::{BUDGET, PC, REASON, RSP, STATE};

/// The offset of the miss stub in the stubs' code, the first: known before they are written, so the indirect table is
/// built once, with the translator.
pub(crate) const MISS: usize = 0;

/// The offsets of the other stubs in their code.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stubs {
    pub(crate) entry: usize,
    /// The entry of a run whose thread has other control bits of MXCSR than the default.
    pub(crate) holding: usize,
    pub(crate) exit: usize,
}

/// MXCSR as a thread starts with it, and as Rust and the generated code need it: round to nearest, FTZ and DAZ 0, every
/// exception masked, no sticky flag set.
pub(crate) const MXCSR: u32 = 0x1F80;

/// The sticky flags of MXCSR, which change no operation.
pub(crate) const STICKY: u32 = 0x3F;

/// The callee-saved registers the entry stub saves, in push order.
const SAVED: [HostReg; 6] = [
    HostReg::Rbx,
    HostReg::Rbp,
    HostReg::R12,
    HostReg::R13,
    HostReg::R14,
    HostReg::R15,
];

/// The stubs' code at `base` for the map of `registers`, each filled from its field at the offset of `fields`, and
/// their offsets. Not generic, so that every engine's stubs assemble through the one `VecAssembler::finalize` of this
/// crate, which the routines' share: a copy instantiated with each engine made fat LTO stop inlining dynasmrt's
/// `X64Relocation::write_value` into the block's `VecAssembler::drain` (`FAILED_APPROACHES.md`, `[jit-hot-path]`).
// #[gamma::skip(parameter.default_shadow, reason = "the stubs hold no address relative to their base")]
pub(crate) fn assemble(base: usize, registers: &[MapReg], fields: &[usize]) -> (Vec<u8>, Stubs) {
    let mut asm = Assembler::new(base);
    let stubs = write(&mut asm, registers, fields);
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: stub-labels-resolve (the stubs' labels are defined by the stubs)"
    )]
    let code = asm.finalize().expect("the stubs' labels resolve");
    (code, stubs)
}

/// Writes the stubs for the map of `registers`, each filled from its field at the offset of `fields`, into `asm`.
fn write(asm: &mut Assembler, registers: &[MapReg], fields: &[usize]) -> Stubs {
    let exit_label = asm.new_dynamic_label();
    // First, so that its offset is MISS: the table holds its address before the stubs are written.
    dynasm!(asm
        ; .arch x64
        ; mov DWORD [rsp + PC], eax
        ; mov DWORD [rsp + REASON], ExitReason::Miss as i32
        ; jmp =>exit_label
    );
    let entry_label = asm.new_dynamic_label();
    let holding = write_holding(asm, entry_label);
    let entry = asm.offset().0;
    dynasm!(asm ; .arch x64 ; =>entry_label);
    write_entry(asm, registers, fields);
    dynasm!(asm ; .arch x64 ; jmp rax ; =>exit_label);
    let exit = asm.offset().0;
    let budget = BlockOut::BUDGET.id();
    dynasm!(asm
        ; .arch x64
        ; mov QWORD [BYTE rsp + BUDGET], Rq(budget)
        ; mov rsp, QWORD [rsp + RSP]
    );
    for (r, &w) in registers.iter().zip(fields) {
        dynasm!(asm ; .arch x64 ; mov DWORD [r14 + BlockOut::field(w)], Rd(r.host().id()));
    }
    dynasm!(asm ; .arch x64 ; lea rsp, [rsp + 8]);
    for r in SAVED.iter().rev() {
        dynasm!(asm ; .arch x64 ; pop Rq(r.id()));
    }
    dynasm!(asm ; .arch x64 ; ret);
    Stubs {
        entry,
        holding,
        exit,
    }
}

/// Writes the holding stub, which calls the entry stub at `entry` with the default MXCSR and then gives the caller its
/// word back; its offset. The word lies in the frame around the call, which finds the stack as a call of the entry stub
/// does.
fn write_holding(asm: &mut Assembler, entry: DynamicLabel) -> usize {
    let holding = asm.offset().0;
    dynasm!(asm
        ; .arch x64
        ; lea rsp, [rsp - 24]
        ; stmxcsr [rsp + 20]
        ; mov DWORD [rsp + 16], MXCSR.cast_signed()
        ; ldmxcsr [rsp + 16]
        ; call =>entry
        ; ldmxcsr [rsp + 20]
        ; lea rsp, [rsp + 24]
        ; ret
    );
    holding
}

/// Writes the entry stub up to its jump to the code at rax: the context in rdi becomes the stack pointer.
fn write_entry(asm: &mut Assembler, registers: &[MapReg], fields: &[usize]) {
    for r in SAVED {
        dynasm!(asm ; .arch x64 ; push Rq(r.id()));
    }
    let budget = BlockOut::BUDGET.id();
    dynasm!(asm
        ; .arch x64
        ; lea rsp, [rsp - 8]
        ; mov QWORD [rdi + RSP], rsp
        ; mov rsp, rdi
        ; mov rax, rsi
        ; mov r14, QWORD [rsp + STATE]
        ; mov Rq(budget), QWORD [BYTE rsp + BUDGET]
    );
    for (r, &w) in registers.iter().zip(fields) {
        dynasm!(asm ; .arch x64 ; mov Rd(r.host().id()), DWORD [r14 + BlockOut::field(w)]);
    }
}
