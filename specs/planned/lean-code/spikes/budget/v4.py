"""v4.py ROOT: variant 4 on the port (study/budget-4-port): r14, freed by one base pointer, holds the budget; the stubs
load and store the context's budget beside the map. Study code."""
import pathlib, sys

root = pathlib.Path(sys.argv[1])
s = ""


def rep(a, b):
    global s
    assert s.count(a) == 1, (a, s.count(a))
    s = s.replace(a, b)


p = root / 'crates/sim/src/exec/block.rs'
s = p.read_text()
rep("""    /// r14, free with the state in the context (study: the budget spike's variant 4).
    pub const R14: Self = Self(HostReg::R14);
""", "")
rep("HostReg::Rax | HostReg::Rcx | HostReg::Rdx | HostReg::Rsp | HostReg::R15 => None,",
    "HostReg::Rax | HostReg::Rcx | HostReg::Rdx | HostReg::Rsp | HostReg::R14 | HostReg::R15 => None,")
rep("""            HostReg::Rsp,
            HostReg::R15,""", """            HostReg::Rsp,
            HostReg::R14,
            HostReg::R15,""")
rep("""    pub const STATE: HostReg = HostReg::R15;
""", """    pub const STATE: HostReg = HostReg::R15;

    /// The register that holds the budget while the code runs; the stubs load it from the context and store it back
    /// (study: the budget spike's variant 4).
    pub const BUDGET: HostReg = HostReg::R14;
""")
rep("""        let (budget, cycles) = (self.layout.budget, cycles.get().cast_signed());
        match (i8::try_from(cycles), change) {
            (Ok(short), change) => {
                // `add r/m64, imm8` is REX.W 83 /0 ib, `sub` /5; REX.B and rm 7 are r15, mod 1 an 8-bit displacement (Intel
                // SDM vol. 2, ADD, SUB, §2.1.5).
                let modrm = 0x47 | (change as u8) << 3;
                let bytes = [budget, short].map(i8::cast_unsigned);
                x64!(self.asm ; .bytes [0x49_u8, 0x83, modrm] ; .bytes bytes);
            }
            (Err(_), Change::Add) => x64!(self.asm ; add QWORD [BYTE r15 + budget], cycles),
            (Err(_), Change::Sub) => x64!(self.asm ; sub QWORD [BYTE r15 + budget], cycles),
        }""", """        // `add r/m64, imm8` is REX.W 83 /0 ib, `sub` /5, with imm32 81; mod 3 names the register, REX.B its bit 3 (Intel
        // SDM vol. 2, ADD, SUB, §2.1.5). Study: variant 4, the budget in a register.
        let cycles = cycles.get().cast_signed();
        let modrm = 0xC0 | (change as u8) << 3 | (Self::BUDGET.id() & 7);
        let rex = 0x48 | (Self::BUDGET.id() >> 3);
        match i8::try_from(cycles) {
            Ok(short) => x64!(self.asm ; .bytes [rex, 0x83, modrm, short.cast_unsigned()]),
            Err(_) => x64!(self.asm ; .bytes [rex, 0x81, modrm] ; .bytes cycles.to_le_bytes()),
        }""")
p.write_text(s)

p = root / 'crates/sim-engine/src/stubs.rs'
s = p.read_text()
rep("use crate::native::{CONTEXT, FLAGS, PC, REASON, RSP};", "use crate::native::{BUDGET, CONTEXT, FLAGS, PC, REASON, RSP};")
rep("""    let exit = asm.offset().0;
    dynasm!(asm ; .arch x64 ; mov rsp, QWORD [r15 + RSP]);""", """    let exit = asm.offset().0;
    let budget = BlockOut::BUDGET.id();
    dynasm!(asm
        ; .arch x64
        ; mov rsp, QWORD [r15 + RSP]
        ; mov QWORD [BYTE r15 + BUDGET], Rq(budget)
    );""")
rep("""    for (r, &w) in registers.iter().zip(fields) {
        dynasm!(asm ; .arch x64 ; mov Rd(r.host().id()), DWORD [r15 + BlockOut::field(w)]);
    }
}""", """    for (r, &w) in registers.iter().zip(fields) {
        dynasm!(asm ; .arch x64 ; mov Rd(r.host().id()), DWORD [r15 + BlockOut::field(w)]);
    }
    let budget = BlockOut::BUDGET.id();
    dynasm!(asm ; .arch x64 ; mov Rq(budget), QWORD [BYTE r15 + BUDGET]);
}""")
p.write_text(s)
