"""v3.py ROOT: variant 3, the budget in a host register taken from the map: R7 (the least used, regs.py) leaves rbp,
which holds the budget; the stubs load and store the context's budget beside the map."""
import pathlib, sys

root = pathlib.Path(sys.argv[1])
s = ""


def rep(a, b):
    global s
    assert s.count(a) == 1, (a, s.count(a))
    s = s.replace(a, b)


p = root / 'crates/sim/src/exec/block.rs'
s = p.read_text()
rep("""    /// rbp.
    pub const RBP: Self = Self(HostReg::Rbp);
""", "")
rep("""            | HostReg::Rsp
            | HostReg::R14""", """            | HostReg::Rsp
            | HostReg::Rbp
            | HostReg::R14""")
rep("""    /// The register that holds the address of the state.
    pub const STATE: HostReg = HostReg::R14;
""", """    /// The register that holds the address of the state.
    pub const STATE: HostReg = HostReg::R14;

    /// The register that holds the budget while the code runs; the stubs load it from the context and store it back
    /// (study: the budget spike's variant 3).
    pub const BUDGET: HostReg = HostReg::Rbp;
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
        }""", """        // `add r/m64, imm8` is REX.W 83 /0 ib, `sub` /5, with imm32 81; mod 3 names the register (Intel SDM vol. 2, ADD,
        // SUB, §2.1.5). Study: variant 3, the budget in a register.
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
rep("use crate::native::{FLAGS, PC, REASON, RSP, STATE};", "use crate::native::{BUDGET, FLAGS, PC, REASON, RSP, STATE};")
rep("""    let exit = asm.offset().0;
    dynasm!(asm ; .arch x64 ; mov rsp, QWORD [r15 + RSP]);""", """    let exit = asm.offset().0;
    let budget = BlockOut::BUDGET.id();
    dynasm!(asm
        ; .arch x64
        ; mov rsp, QWORD [r15 + RSP]
        ; mov QWORD [r15 + BUDGET], Rq(budget)
    );""")
rep("""    for (r, &w) in registers.iter().zip(fields) {
        dynasm!(asm ; .arch x64 ; mov Rd(r.host().id()), DWORD [r14 + BlockOut::field(w)]);
    }
}""", """    for (r, &w) in registers.iter().zip(fields) {
        dynasm!(asm ; .arch x64 ; mov Rd(r.host().id()), DWORD [r14 + BlockOut::field(w)]);
    }
    let budget = BlockOut::BUDGET.id();
    dynasm!(asm ; .arch x64 ; mov Rq(budget), QWORD [r15 + BUDGET]);
}""")
p.write_text(s)

p = root / 'crates/sim-isa-armv8m/src/translate/mod.rs'
s = p.read_text()
rep("""/// The static register map: R0 to R7, SP, and LR in host registers across blocks (R76 point 6).
pub(super) const MAP: [MapReg; 10] = [""", """/// The static register map: R0 to R6, SP, and LR in host registers across blocks (R76 point 6); R7 in its state word,
/// rbp holds the budget (study: the budget spike's variant 3).
pub(super) const MAP: [MapReg; 9] = [""")
rep("""    MapReg::RBX,
    MapReg::RBP,
    MapReg::R12,""", """    MapReg::RBX,
    MapReg::R12,""")
rep("const MAP_FIELDS: [usize; 10] = [", "const MAP_FIELDS: [usize; 9] = [")
rep("""    r_offset(6),
    r_offset(7),
    offset_of!(Armv8mState, sp),""", """    r_offset(6),
    offset_of!(Armv8mState, sp),""")
p.write_text(s)

p = root / 'crates/sim-isa-armv8m/src/translate/emitter.rs'
s = p.read_text()
rep("""            0..=7 => Some(MAP[n as usize].host()),
            13 => Some(MAP[8].host()),
            14 => Some(MAP[9].host()),""", """            0..=6 => Some(MAP[n as usize].host()),
            13 => Some(MAP[7].host()),
            14 => Some(MAP[8].host()),""")
p.write_text(s)
