"""v5tests.py ROOT: the three tests of block.rs that pin the budget's code, for variant 5's: `cmp ; jl` at the entry,
`sub` of each exit's own cost. Study code."""
import pathlib, sys

root = pathlib.Path(sys.argv[1])
s = ""


def rep(a, b):
    global s
    assert s.count(a) == 1, (a, s.count(a))
    s = s.replace(a, b)


p = root / 'crates/sim/src/exec/block.rs'
s = p.read_text()
rep("""            Ok(short) => vec![0x49, 0x83, 0x47, 0, short.cast_unsigned()],
            Err(_) => [&[0x49, 0x81, 0x47, 0][..], &cycles.to_le_bytes()].concat(),""",
    """            Ok(short) => vec![0x49, 0x83, 0x6F, 0, short.cast_unsigned()],
            Err(_) => [&[0x49, 0x81, 0x6F, 0][..], &cycles.to_le_bytes()].concat(),""")
rep("""        for back in [1, 2, 3, 4, 1000] {
            assert_eq!(count(&code, &give_back(back)), 1, "{back}: {code:02x?}");
        }
        // The first bytes of any give-back, of 8 bits and of 32.
        let short = count(&code, &give_back(1)[..4]);
        let long = count(&code, &give_back(1000)[..4]);
        assert_eq!((short, long), (4, 1), "{code:02x?}");""", """        for spent in [1000, 999, 998, 997, 996] {
            assert_eq!(count(&code, &give_back(spent)), 1, "{spent}: {code:02x?}");
        }
        // The first bytes of any exit's charge, of 8 bits and of 32: the partial exit takes nothing.
        let short = count(&code, &give_back(1)[..4]);
        let long = count(&code, &give_back(1000)[..4]);
        assert_eq!((short, long), (0, 5), "{code:02x?}");""")
rep("""        x64!(check ; sub QWORD [BYTE r15 + budget], max);""", """        x64!(check ; cmp QWORD [BYTE r15 + budget], max);""")
rep("""        assert_eq!(code[check.len()..check.len() + 2], [0x0F, 0x88]);""",
    """        assert_eq!(code[check.len()..check.len() + 2], [0x0F, 0x8C]);""")
for old, new in [("&[0x49, 0x83, 0x6F, 0x78, 127][..]", "&[0x49, 0x83, 0x7F, 0x78, 127][..]"),
                 ("&[0x49, 0x83, 0x47, 0x78, 1][..]", "&[0x49, 0x83, 0x6F, 0x78, 126][..]"),
                 ("&[0x49, 0x81, 0x6F, 0x78, 128, 0, 0, 0]", "&[0x49, 0x81, 0x7F, 0x78, 128, 0, 0, 0]"),
                 ("&[0x49, 0x83, 0x47, 0x78, 127]", "&[0x49, 0x83, 0x6F, 0x78, 1]"),
                 ("&[0x49, 0x81, 0x6F, 0x78, 0, 0, 1, 0]", "&[0x49, 0x81, 0x7F, 0x78, 0, 0, 1, 0]"),
                 ("&[0x49, 0x81, 0x47, 0x78, 128, 0, 0, 0]", "&[0x49, 0x81, 0x6F, 0x78, 0x80, 0xFF, 0, 0]")]:
    rep(old, new)
p.write_text(s)
