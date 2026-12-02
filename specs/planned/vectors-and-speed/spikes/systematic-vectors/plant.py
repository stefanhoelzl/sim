import pathlib
W=pathlib.Path("crates/sim-isa-armv8m/src")
def sub(name,*pairs):
    p=W/name; t=p.read_text()
    for a,b in pairs:
        assert t.count(a)==1,(name,a,t.count(a)); t=t.replace(a,b)
    p.write_text(t)
ON="crate::planted("
sub("lib.rs",("mod it;",'''mod it;

/// SPIKE: whether the planted bug `n` is on (SIM_PLANT).
pub(crate) fn planted(n: u32) -> bool {
    static ON: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("SIM_PLANT").ok().and_then(|s| s.parse().ok()).unwrap_or(0)) == n
}'''))
sub("translate/emitter.rs",
("""        let n = r.number();
        match Self::mapped(n) {
            Some(host) => asm!(self; mov Rd(into""","""        let mut n = r.number();
        if crate::planted(1) && n == 7 {
            n = 6;
        }
        if crate::planted(2) && n == 11 {
            n = 10;
        }
        match Self::mapped(n) {
            Some(host) => asm!(self; mov Rd(into"""),
("            t if Some(t) == avoid","            t if !crate::planted(3) && Some(t) == avoid"),
("""                self.clobber();
                asm!(self; and Rd(host.id()), -4);""","""                self.clobber();
                if !crate::planted(20) {
                    asm!(self; and Rd(host.id()), -4);
                }"""),
("                    2 => asm!(self; lea Rd(r), [Rq(b) + Rq(i) * 4]),","                    3 if crate::planted(19) => asm!(self; lea Rd(r), [Rq(b) + Rq(i) * 4]),\n                    2 => asm!(self; lea Rd(r), [Rq(b) + Rq(i) * 4]),"),
)
sub("descriptions/multiply.rs",
("""        let a = x.reg(self.a.into());
        x86!(x; lea Rd(lo.id()), [Rq(lo.id()) + Rq(a.id())]);""","""        let mut a = x.reg(self.a.into());
        if crate::planted(4) && self.a.number() == 5 && self.m.number() == 11 {
            a = x.reg(RegNotPc::try_from(4).unwrap_or(self.a).into());
        }
        x86!(x; lea Rd(lo.id()), [Rq(lo.id()) + Rq(a.id())]);"""),
("""                    ; negate: ; neg eax ; jmp >done
                    ; zero: ; xor eax, eax
                    ; done:""","""                    ; negate: ; neg eax
                );
                if crate::planted(9) {
                    x86!(f ; jno >fits ; mov eax, i32::MAX ; fits:);
                }
                x86!(f
                    ; jmp >done
                    ; zero:
                );
                if crate::planted(10) {
                    x86!(f ; sar eax, 31);
                } else {
                    x86!(f ; xor eax, eax);
                }
                x86!(f
                    ; done:"""),
("""                x86!(f
                    ; test ecx, ecx ; jz >zero
                    ; xor edx, edx ; div ecx""","""                if crate::planted(11) {
                    x86!(f ; test ecx, ecx ; js >zero);
                }
                x86!(f
                    ; test ecx, ecx ; jz >zero
                    ; xor edx, edx ; div ecx"""),
)
sub("descriptions/alu.rs",
("        (ArithOp::Adc, Operand::Reg(r)) => x86!","        (ArithOp::Adc, Operand::Reg(r)) if crate::planted(5) => x86!(f; add Rd(t), Rd(r.id())),\n        (ArithOp::Adc, Operand::Reg(r)) => x86!"),
("const fn carry_bit(t: SRType, n: u32) -> u32 {\n    match t {","fn carry_bit(t: SRType, n: u32) -> u32 {\n    match t {\n        SRType::Asr if crate::planted(7) && n == 32 => 30,"),
)
sub("descriptions/emit.rs",
("            ; big: ; jne >over ; shr eax, 16 ; shr eax, 16 ; jmp >done","            ; big: ; jne >over ; shr eax, 16\n        ),\n        _ => {}\n    }\n    match kind {\n        SRType::Lsr if crate::planted(6) => x86!(f ; xor eax, eax ; jmp >done ; over: ; xor eax, eax),\n        SRType::Lsr => x86!(f ; shr eax, 16 ; jmp >done"),
("    x86!(x; movzx ecx, cl);","    if !crate::planted(8) {\n        x86!(x; movzx ecx, cl);\n    }"),
("pub(crate) const fn applies","pub(crate) fn applies"),
("        SetFlags::OutsideItBlock => !x.in_it_block(),","        SetFlags::OutsideItBlock => !x.in_it_block() || crate::planted(18),"),
)
sub("descriptions/saturate.rs",
("""                    ; sar Rd(i), 31 ; xor Rd(i), i32::MIN
                );
                FlagWord::Q.store_constant(f, 1);""","""                    ; sar Rd(i), 31 ; xor Rd(i), i32::MIN
                );
                if !crate::planted(12) {
                    FlagWord::Q.store_constant(f, 1);
                }"""),
("            if sub {\n                x86!(f; sub","            if sub && crate::planted(13) {\n                x86!(f; neg Rd(i) ; add Rd(j), Rd(i));\n            } else if sub {\n                x86!(f; sub"),
("    x86!(f\n        ; cmp Rd(i), max ; jg >high\n","    if crate::planted(14) {\n        x86!(f ; cmp Rd(i), max ; jge >high);\n    } else {\n        x86!(f ; cmp Rd(i), max ; jg >high);\n    }\n    x86!(f\n"),
)
sub("descriptions/bits.rs",
("            x.clobbers_flags(|f| x86!(f; lzcnt Rd(r), Rd(r)));","            x.clobbers_flags(|f| {\n                x86!(f; lzcnt Rd(r), Rd(r));\n                if crate::planted(15) {\n                    x86!(f; cmp Rd(r), 32 ; jne >some ; mov Rd(r), 31 ; some:);\n                }\n            });"))
sub("translate/flags.rs",
("                asm!(self ; xor ecx, 1 ; and eax, ecx);","                if crate::planted(16) {\n                    asm!(self ; test eax, eax);\n                } else {\n                    asm!(self ; xor ecx, 1 ; and eax, ecx);\n                }"))
sub("it.rs",
("    pub(crate) const fn advance","    pub(crate) fn advance"),
("        } else {\n            Self((self.0 & 0xE0)","        } else if crate::planted(17) {\n            Self((self.0 & 0xE0) | ((self.0 << 1) & 0x0F))\n        } else {\n            Self((self.0 & 0xE0)"))
