"""regtests.py ROOT REG: the budget's register form (variants 3 and 4): clippy's form of change_budget, and the three
tests of block.rs that pin the budget's memory form, rewritten for the register REG (rbp or r14). Study code."""
import pathlib, sys

root, reg = pathlib.Path(sys.argv[1]), sys.argv[2]
rex, rm = {"rbp": (0x48, 5), "r14": (0x49, 6)}[reg]
s = ""


def rep(a, b):
    global s
    assert s.count(a) == 1, (a, s.count(a))
    s = s.replace(a, b)


p = root / 'crates/sim/src/exec/block.rs'
s = p.read_text()
rep("""        match i8::try_from(cycles) {
            Ok(short) => x64!(self.asm ; .bytes [rex, 0x83, modrm, short.cast_unsigned()]),
            Err(_) => x64!(self.asm ; .bytes [rex, 0x81, modrm] ; .bytes cycles.to_le_bytes()),
        }""", """        if let Ok(short) = i8::try_from(cycles) {
            x64!(self.asm ; .bytes [rex, 0x83, modrm, short.cast_unsigned()]);
        } else {
            x64!(self.asm ; .bytes [rex, 0x81, modrm] ; .bytes cycles.to_le_bytes());
        }""")
add, sub = 0xC0 | rm, 0xE8 | rm
rep("""            Ok(short) => vec![0x49, 0x83, 0x47, 0, short.cast_unsigned()],
            Err(_) => [&[0x49, 0x81, 0x47, 0][..], &cycles.to_le_bytes()].concat(),""",
    f"""            Ok(short) => vec![{rex:#x}, 0x83, {add:#x}, short.cast_unsigned()],
            Err(_) => [&[{rex:#x}, 0x81, {add:#x}][..], &cycles.to_le_bytes()].concat(),""")
rep("""        let short = count(&code, &give_back(1)[..4]);
        let long = count(&code, &give_back(1000)[..4]);""", """        let short = count(&code, &give_back(1)[..3]);
        let long = count(&code, &give_back(1000)[..3]);""")
rep("""        let (budget, max) = (0_i8, i32::MAX);
        x64!(check ; sub QWORD [BYTE r15 + budget], max);""", f"""        let max = i32::MAX;
        x64!(check ; sub {reg}, max);""")
for old, new in [("&[0x49, 0x83, 0x6F, 0x78, 127][..]", f"&[{rex:#x}, 0x83, {sub:#x}, 127][..]"),
                 ("&[0x49, 0x83, 0x47, 0x78, 1][..]", f"&[{rex:#x}, 0x83, {add:#x}, 1][..]"),
                 ("&[0x49, 0x81, 0x6F, 0x78, 128, 0, 0, 0]", f"&[{rex:#x}, 0x81, {sub:#x}, 128, 0, 0, 0]"),
                 ("&[0x49, 0x83, 0x47, 0x78, 127]", f"&[{rex:#x}, 0x83, {add:#x}, 127]"),
                 ("&[0x49, 0x81, 0x6F, 0x78, 0, 0, 1, 0]", f"&[{rex:#x}, 0x81, {sub:#x}, 0, 0, 1, 0]"),
                 ("&[0x49, 0x81, 0x47, 0x78, 128, 0, 0, 0]", f"&[{rex:#x}, 0x81, {add:#x}, 128, 0, 0, 0]")]:
    rep(old, new)
p.write_text(s)
