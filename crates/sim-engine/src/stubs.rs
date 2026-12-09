//! The entry, exit, and miss stubs, System V: the entry saves the callee-saved host registers, aligns the stack to 16,
//! keeps the stack pointer in the context, makes the context's base the stack pointer, the top of the code's stack, fills
//! the map's registers from the state and the budget's register from the context, and jumps to the code, a block's start
//! or a stepping version's boundary; the exit stores the budget's register, restores the stack pointer, stores the map's
//! registers, and returns. The miss stub is where an empty entry of the indirect table leads. Every stub runs at depth 0,
//! the stack pointer the context's base.

use dynasmrt::{DynasmApi, DynasmLabelApi, dynasm};
use sim::{Assembler, BlockOut, ExitReason, HostReg, MapReg};

use crate::native::{BUDGET, PC, REASON, RSP, STATE};

/// The offset of the miss stub in the stubs' code, the first: known before they are written, so the indirect table is
/// built once, with the translator.
pub(crate) const MISS: usize = 0;

/// The offsets of the other stubs in their code.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stubs {
    pub(crate) entry: usize,
    pub(crate) exit: usize,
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

/// Writes the stubs for the map of `registers`, each filled from its field at the offset of `fields`, into `asm`.
pub(crate) fn write(asm: &mut Assembler, registers: &[MapReg], fields: &[usize]) -> Stubs {
    let exit_label = asm.new_dynamic_label();
    // First, so that its offset is MISS: the table holds its address before the stubs are written.
    dynasm!(asm
        ; .arch x64
        ; mov DWORD [rsp + PC], eax
        ; mov DWORD [rsp + REASON], ExitReason::Miss as i32
        ; jmp =>exit_label
    );
    let entry = asm.offset().0;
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
    Stubs { entry, exit }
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
