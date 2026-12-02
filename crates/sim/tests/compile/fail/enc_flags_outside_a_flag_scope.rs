// The encoder writes a form that changes the host flags (`alu_imm`, `shift`) only into a scope that may change them,
// a flag setter's or the flag-clobbering one (`AssembleFlags`). A block's assembler is no such scope.
use sim::__private::Assembler;
use sim::__private::enc::{self, Alu, Shift, Size};
use sim::HostReg;

fn main() {
    let mut asm = Assembler::new(0);
    enc::mov(&mut asm, HostReg::Rax, HostReg::Rcx);
    enc::alu_imm(&mut asm, Alu::Cmp, Size::Dword, HostReg::Rax, 1);
    enc::shift(&mut asm, Shift::Shl, HostReg::Rax, 1);
}
