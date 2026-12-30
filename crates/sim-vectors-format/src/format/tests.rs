use alloc::string::ToString;
use alloc::vec;

use super::*;

/// A state with R13 the main stack pointer.
fn state(n: u32) -> State {
    let mut regs = [n; 16];
    regs[13] = 0x1030_0800;
    State {
        regs,
        xpsr: XPSR_T,
        msp: 0x1030_0800,
        psp: 0x1030_0400,
        primask: 1,
        faultmask: 0,
        basepri: 0x20,
        control: 1,
        msplim: 0,
        psplim: 0,
        mem: vec![],
        exclusive: None,
        fp: None,
    }
}

#[test]
fn instructions_are_halfwords_in_hex_the_first_first_and_little_endian_in_memory() {
    let wide = Insn::Wide(0xf102, 0x0301);
    assert_eq!(wide.to_string(), "f102 0301");
    assert_eq!(wide.bytes(), [0x02, 0xf1, 0x01, 0x03]);
    assert_eq!(wide.size(), 4);
    let narrow = Insn::Narrow(0x4408);
    assert_eq!(
        (narrow.to_string(), narrow.bytes(), narrow.size()),
        ("4408".into(), vec![0x08, 0x44], 2)
    );
    assert_eq!("f102 0301".parse(), Ok(wide));
    assert_eq!("4408".parse(), Ok(narrow));
    for bad in [
        "",
        "1 2 3",
        "f10 0301",
        "f102 03011",
        "g102",
        "4408 0000 0000",
    ] {
        assert_eq!(
            bad.parse::<Insn>(),
            Err(FormatError::Insn(bad.into())),
            "{bad}"
        );
    }
}

#[test]
fn hex_round_trips_and_rejects_odd_lengths_and_other_characters() {
    assert_eq!(to_hex(&[0x00, 0xab, 0x10]), "00ab10");
    assert_eq!(from_hex("00ab10"), Ok(vec![0x00, 0xab, 0x10]));
    assert_eq!(from_hex(""), Ok(vec![]));
    assert_eq!(from_hex("abc"), Err(FormatError::Hex("abc".into())));
    assert_eq!(from_hex("zz"), Err(FormatError::Hex("zz".into())));
    assert_eq!(from_hex("az"), Err(FormatError::Hex("az".into())));
}

#[test]
fn changed_runs_reports_only_the_bytes_that_changed() {
    let block = |addr, data: &[u8]| Block {
        addr,
        data: data.to_vec(),
    };
    let before = [block(0x100, &[1, 2, 3, 4, 5]), block(0x200, &[0, 0])];
    let after = [block(0x100, &[1, 9, 9, 4, 7]), block(0x200, &[0, 0])];
    assert_eq!(
        changed_runs(&before, &after),
        vec![block(0x101, &[9, 9]), block(0x104, &[7])]
    );
    assert_eq!(changed_runs(&before, &before), vec![]);
}

#[test]
fn a_block_knows_its_extent() {
    let b = Block {
        addr: 0x100,
        data: vec![0; 8],
    };
    assert_eq!(b.end(), 0x108);
    assert!(b.contains(0x100, 8) && b.contains(0x104, 4));
    assert!(!b.contains(0xff, 2) && !b.contains(0x105, 4));
    let top = Block {
        addr: u32::MAX,
        data: vec![0],
    };
    assert_eq!(top.end(), 1 << 32);
}

/// A pattern's token, `w<word>`, `f<k>`, `t<bits>`, or `s`, with `/sp` where the low two bits of every byte are clear,
/// is read and written back; anything else is no token.
#[test]
fn a_patterns_token_is_read_and_written_back() {
    let tokens = [
        ("w78563412", Memory::Word(0x7856_3412), false),
        ("w0", Memory::Word(0), false),
        ("f3/sp", Memory::Function(3), true),
        ("f0", Memory::Function(0), false),
        ("t2", Memory::Targets(2), false),
        ("s", Memory::Store, false),
    ];
    for (token, memory, sp) in tokens {
        let pattern = Pattern { memory, sp };
        assert_eq!(token.parse(), Ok(pattern), "{token}");
        assert_eq!(pattern.to_string(), token);
    }
    for bad in ["", "w", "wX1", "f4", "f", "t4", "s1", "x1", "w1/SP", "/sp"] {
        assert!(bad.parse::<Pattern>().is_err(), "{bad}");
    }
}

/// The pattern's byte is its memory's, its low two bits clear with `/sp`.
#[test]
fn a_patterns_byte_is_its_memorys() {
    let addr = crate::layout::DATA + 5;
    let all = [
        Memory::Word(0x7856_3412),
        Memory::Function(0),
        Memory::Targets(3),
        Memory::Store,
    ];
    for memory in all {
        let byte = memory.byte(addr, false);
        assert_eq!(Pattern { memory, sp: false }.byte(addr), byte);
        assert_eq!(Pattern { memory, sp: true }.byte(addr), byte & !3);
    }
    assert_eq!(Memory::Word(0x7856_3412).byte(addr, false), 0x34);
}

/// Each error says what isn't its file, line, or text.
#[test]
fn each_format_error_names_its_text() {
    let errors = [
        (
            FormatError::Header("inputs", "X".into()),
            "not a header of inputs: \"X\"",
        ),
        (FormatError::Line(2, "bad".into()), "line 2: bad"),
        (FormatError::Inputs("3 lines".into()), "3 lines"),
        (
            FormatError::Text("a|b".into()),
            "\"a|b\" has a separator or a line break",
        ),
        (FormatError::Hex("z".into()), "bad hex string \"z\""),
    ];
    for (e, text) in errors {
        assert_eq!(e.to_string(), text);
    }
    assert!(
        FormatError::Insn("x".into())
            .to_string()
            .starts_with("instruction \"x\"")
    );
}

/// Each pattern's bytes at `0x2001_8104` to `0x2001_8107`, worked by hand from tests/vectors/README.md "The patterns'
/// bytes": `f<k>` is `2 + (a × 37 mod 125)` with bit 7 the k-th sign, `t2` a lane of
/// `0x2000_4000 + ((a >> 2) mod 256) × 64 + 2`, `s` the nibble `(a mod 16) × 5 + 3 mod 16` over 6.
#[test]
fn each_patterns_bytes_are_the_readmes() {
    let bytes = [
        (0x2001_8104, [0x72, 0xf2, 0x72, 0xf2, 0x42, 0x76]),
        (0x2001_8105, [0x9a, 0x1a, 0x1a, 0x9a, 0x50, 0xc6]),
        (0x2001_8106, [0x3f, 0xbf, 0xbf, 0xbf, 0x00, 0x16]),
        (0x2001_8107, [0xe4, 0x64, 0xe4, 0xe4, 0x20, 0x66]),
    ];
    let memories = [
        Memory::Function(0),
        Memory::Function(1),
        Memory::Function(2),
        Memory::Function(3),
        Memory::Targets(2),
        Memory::Store,
    ];
    for (addr, want) in bytes {
        let got = memories.map(|m| m.byte(addr, false));
        assert_eq!(got, want, "{addr:#x}");
    }
}

/// A state with other masks keeps everything else.
#[test]
fn a_state_with_masks_keeps_the_rest() {
    let s = state(7);
    let masked = s.with_masks((0, 1));
    assert_eq!((masked.primask, masked.faultmask), (0, 1));
    assert_eq!(masked.with_masks((1, 0)), s);
    assert!(s.sp_is_selected());
    let process = State {
        control: SPSEL,
        ..s
    };
    assert!(!process.sp_is_selected());
}
