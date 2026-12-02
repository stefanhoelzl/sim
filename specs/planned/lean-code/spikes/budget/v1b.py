"""v1b.py ROOT: variant 1b, the budget at [r15] in mod 00 where its offset is 0."""
import pathlib, sys

root = pathlib.Path(sys.argv[1])
p = root / 'crates/sim/src/exec/block.rs'
s = p.read_text()


def rep(a, b):
    global s
    assert s.count(a) == 1, (a, s.count(a))
    s = s.replace(a, b)


rep("""        match (i8::try_from(cycles), change) {
            (Ok(short), change) => {
                // `add r/m64, imm8` is REX.W 83 /0 ib, `sub` /5; REX.B and rm 7 are r15, mod 1 an 8-bit displacement (Intel
                // SDM vol. 2, ADD, SUB, §2.1.5).
                let modrm = 0x47 | (change as u8) << 3;
                let bytes = [budget, short].map(i8::cast_unsigned);
                x64!(self.asm ; .bytes [0x49_u8, 0x83, modrm] ; .bytes bytes);
            }
            (Err(_), Change::Add) => x64!(self.asm ; add QWORD [BYTE r15 + budget], cycles),
            (Err(_), Change::Sub) => x64!(self.asm ; sub QWORD [BYTE r15 + budget], cycles),
        }""", """        // `add r/m64, imm8` is REX.W 83 /0 ib, `sub` /5, with imm32 81; REX.B and rm 7 are r15, mod 0 no displacement
        // (the budget at offset 0), mod 1 an 8-bit one (Intel SDM vol. 2, ADD, SUB, §2.1.5). Study: variant 1b.
        let digit = (change as u8) << 3;
        let short = i8::try_from(cycles).ok();
        let opcode = if short.is_some() { 0x83_u8 } else { 0x81 };
        if budget == 0 {
            x64!(self.asm ; .bytes [0x49_u8, opcode, 0x07 | digit]);
        } else {
            x64!(self.asm ; .bytes [0x49_u8, opcode, 0x47 | digit, budget.cast_unsigned()]);
        }
        match short {
            Some(short) => x64!(self.asm ; .bytes [short.cast_unsigned()]),
            None => x64!(self.asm ; .bytes cycles.to_le_bytes()),
        }""")
# The tests that pin the encoding of the budget at offset 0 (study: they expected mod 1 with a zero displacement).
rep("""            Ok(short) => vec![0x49, 0x83, 0x47, 0, short.cast_unsigned()],
            Err(_) => [&[0x49, 0x81, 0x47, 0][..], &cycles.to_le_bytes()].concat(),""",
    """            Ok(short) => vec![0x49, 0x83, 0x07, short.cast_unsigned()],
            Err(_) => [&[0x49, 0x81, 0x07][..], &cycles.to_le_bytes()].concat(),""")
rep("""        let short = count(&code, &give_back(1)[..4]);
        let long = count(&code, &give_back(1000)[..4]);""", """        let short = count(&code, &give_back(1)[..3]);
        let long = count(&code, &give_back(1000)[..3]);""")
rep("""        let (budget, max) = (0_i8, i32::MAX);
        x64!(check ; sub QWORD [BYTE r15 + budget], max);""", """        let max = i32::MAX;
        x64!(check ; sub QWORD [r15], max);""")
p.write_text(s)
