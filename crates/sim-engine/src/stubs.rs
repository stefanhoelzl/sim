//! The entry, exit, and miss stubs, System V: the entry saves the callee-saved host registers, aligns the stack to
//! 16, keeps the stack pointer in the context, fills the map's registers from the state words, and jumps to the
//! block; the exit restores the stack pointer, stores the map's registers, and returns. The miss stub is where an
//! empty entry of the indirect table leads.

use dynasmrt::{DynasmApi, DynasmLabelApi, dynasm};
use sim::{Assembler, ExitReason, HostReg, MapReg};

use crate::native::{PC, REASON, RSP, WORDS};

/// The offsets of the stubs in their code.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stubs {
    pub(crate) entry: usize,
    pub(crate) exit: usize,
    pub(crate) miss: usize,
}

/// The callee-saved registers the entry stub saves, in push order.
const SAVED: [HostReg; 6] = [
    HostReg::Rbx,
    HostReg::Rbp,
    HostReg::R12,
    HostReg::R13,
    HostReg::R14,
    HostReg::R15,
];

/// The state word offset of word `index`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    reason = "a core has a few dozen state words: the offset fits an i32"
)]
const fn word(index: usize) -> i32 {
    4 * index as i32
}

/// Writes the stubs for the map of `registers`, each filled from its state word of `words`, into `asm`.
pub(crate) fn write(asm: &mut Assembler, registers: &[MapReg], words: &[usize]) -> Stubs {
    let exit_label = asm.new_dynamic_label();
    let entry = asm.offset().0;
    for r in SAVED {
        dynasm!(asm ; .arch x64 ; push Rq(r.id()));
    }
    dynasm!(asm
        ; .arch x64
        ; lea rsp, [rsp - 8]
        ; mov r15, rdi
        ; mov QWORD [r15 + RSP], rsp
        ; mov rax, rsi
        ; mov r14, QWORD [r15 + WORDS]
    );
    for (r, &w) in registers.iter().zip(words) {
        dynasm!(asm ; .arch x64 ; mov Rd(r.host().id()), DWORD [r14 + word(w)]);
    }
    dynasm!(asm ; .arch x64 ; jmp rax ; =>exit_label);
    let exit = asm.offset().0;
    dynasm!(asm ; .arch x64 ; mov rsp, QWORD [r15 + RSP]);
    for (r, &w) in registers.iter().zip(words) {
        dynasm!(asm ; .arch x64 ; mov DWORD [r14 + word(w)], Rd(r.host().id()));
    }
    dynasm!(asm ; .arch x64 ; lea rsp, [rsp + 8]);
    for r in SAVED.iter().rev() {
        dynasm!(asm ; .arch x64 ; pop Rq(r.id()));
    }
    dynasm!(asm ; .arch x64 ; ret);
    let miss = asm.offset().0;
    dynasm!(asm
        ; .arch x64
        ; mov DWORD [r15 + PC], eax
        ; mov DWORD [r15 + REASON], ExitReason::Miss as i32
        ; jmp =>exit_label
    );
    Stubs { entry, exit, miss }
}
