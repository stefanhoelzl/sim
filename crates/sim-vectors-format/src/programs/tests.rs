//! The programs' files, and what an outcome holds and leaves out.

use super::*;

/// An image of a table alone: the main stack's top, the entry with its Thumb bit, and two more words.
fn image() -> Vec<u8> {
    [0x2001_D000_u32, 0x2000_0243, 0, 0xDEAD_BEEF]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect()
}

/// The state [`start`] gives for [`image`].
fn state() -> State {
    start(&image()).expect("the image has a table")
}

/// The registers of `s`, no byte written.
fn ended(s: &State) -> Final {
    Final {
        regs: s.regs,
        xpsr: s.xpsr,
        msp: s.msp,
        psp: s.psp,
        primask: s.primask,
        faultmask: s.faultmask,
        basepri: s.basepri,
        control: s.control,
        msplim: s.msplim,
        psplim: s.psplim,
        writes: Vec::new(),
        fp: s.fp.map(FpEnd::from),
    }
}

/// The data window with `words` from its start.
fn window(words: &[u32]) -> Vec<u8> {
    let mut data = vec![0; layout::DATA_SIZE as usize];
    for (at, w) in words.iter().enumerate() {
        data[4 * at..4 * at + 4].copy_from_slice(&w.to_le_bytes());
    }
    data
}

/// The value of the register at `a` at the start.
fn at_start(a: u32) -> u32 {
    let mut words = system_words();
    words
        .find(|w| w.1 == a)
        .expect("the address is a register's")
        .2
}

/// The outcome of a program that logged 1 and 0x1B00, pended interrupt 49, and halted at the BKPT 0 of `0x2000_0260`.
fn outcome() -> Outcome {
    let mut end = ended(&state());
    end.regs[10] = layout::DATA + 8;
    end.regs[15] = 0x2000_0260;
    let system = |a| {
        if a == 0xE000_E204 {
            1 << 17
        } else {
            at_start(a)
        }
    };
    Outcome::new(End::Bkpt(0), &end, &window(&[1, 0x1B00]), &system)
}

/// The run `name` of [`image`] that gave [`outcome`].
fn run(name: &str) -> Run {
    Run {
        name: name.into(),
        hash: 0x12,
        image: image(),
        outcome: outcome(),
    }
}

/// The line of [`run`] after its name.
const LINE_TEXT: &str = "0000000000000012|00d001204302002000000000efbeadde|\
    bkpt 0|r10=20018008 pc=20000260 w=20018000:01 w=20018005:1b|NVIC_ISPR1=20000";

/// The field of what [`recorded`]'s outcome leaves out: `SYST_CVR`, and a frame's return address.
const LEFT_OUT: &str = "|SYST_CVR=7ce w=2001cff8:5202 w=2001cffb:20";

/// The result `name`: [`run`], a count of 0x7CE, and the word `0x2000_0252` at `0x2001_CFF8`.
fn recorded(name: &str) -> Recorded {
    let mut stack = vec![0; layout::STACK_SIZE as usize];
    stack[0x1FF8..0x1FFC].copy_from_slice(&0x2000_0252_u32.to_le_bytes());
    Recorded {
        run: run(name),
        left_out: LeftOut::new(&stack, 0x7CE),
    }
}

/// What an outcome leaves out reads back as written, each part alone too; another text is refused.
#[test]
fn what_an_outcome_leaves_out_has_one_spelling() {
    for text in ["", "SYST_CVR=1", "w=2001b000:01", &LEFT_OUT[1..]] {
        let part = LeftOut::parse(text).expect(text);
        assert_eq!(part.to_field(), text);
    }
    for (text, why) in [
        ("SYST_CVR=0", "not as written"),
        ("SYST_CVR=X", "not lower-case hex"),
        ("w=2001b000:01 SYST_CVR=1", "no such register"),
        ("r1=1", "not as written"),
        ("w=2001afff:01", "outside the stack window"),
        ("w=2001cfff:0101", "outside the stack window"),
    ] {
        let e = LeftOut::parse(text).expect_err("the text is refused");
        assert!(e.contains(why), "{text}: {e}");
    }
}

/// The start state, by the design's table: each register, the masks, and the limits, with the main stack pointer and
/// the entry of the image's table.
#[test]
fn a_program_starts_from_one_state() {
    let s = state();
    assert_eq!(s.regs[..10], [0; 10]);
    let rest = [
        0x2001_8000,
        0xE000_E000,
        0,
        0x2001_D000,
        u32::MAX,
        0x2000_0242,
    ];
    assert_eq!(s.regs[10..], rest);
    assert_eq!((s.xpsr, s.msp, s.psp), (1 << 24, 0x2001_D000, 0x2001_C000));
    assert_eq!((s.primask, s.faultmask, s.basepri), (0, 0, 0));
    assert_eq!((s.control, s.msplim, s.psplim), (0, 0, 0));
    assert!(s.mem.is_empty() && s.exclusive.is_none());
    let fp = s.fp.expect("the FP registers");
    assert_eq!((fp.s, fp.fpscr, fp.fpca), ([0; 32], 0, 0));
}

/// Every system register starts at 0 but `SYST_CSR`, whose CLKSOURCE is 1, and `FPCCR`, whose ASPEN and LSPEN are 1
/// [DDI0553 rB.z §D1.2.100 p.1633-1634]; the arrays hold the registers of 126
/// interrupts, by address.
#[test]
fn the_system_registers_start_at_reset_with_the_processor_clock() {
    let words: Vec<_> = system_words().collect();
    assert!(words.is_sorted_by(|a, b| a.1 < b.1));
    let started: Vec<_> = words.iter().filter(|w| w.2 != 0).collect();
    let expected = [
        ("SYST_CSR".to_string(), 0xE000_E010, 4),
        ("FPCCR".to_string(), 0xE000_EF34, 0xC000_0000),
    ];
    assert_eq!(started, expected.iter().collect::<Vec<_>>());
    for (name, addr) in [
        ("NVIC_ISER3", 0xE000_E10C),
        ("NVIC_IPR31", 0xE000_E47C),
        ("SHPR3", 0xE000_ED20),
        ("BFAR", 0xE000_ED38),
        ("CPACR", 0xE000_ED88),
        ("FPCAR", 0xE000_EF38),
        ("FPDSCR", 0xE000_EF3C),
    ] {
        assert!(words.contains(&(name.to_string(), addr, 0)), "{name}");
    }
    assert_eq!(words.len(), 15 + 3 * 4 + 32);
}

/// A bank's registers start at 0, each a word on, an array's with its number.
#[test]
fn a_bank_names_its_registers() {
    let [one, two] = [1, 2].map(|count| Bank::new("X", 0x10, count));
    assert_eq!(
        (one.name, one.addr, one.count, one.start),
        ("X", 0x10, 1, 0)
    );
    assert_eq!(one.registers().collect::<Vec<_>>(), [("X".into(), 0x10)]);
    let named = [("X0".into(), 0x10), ("X1".into(), 0x14)];
    assert_eq!(two.registers().collect::<Vec<_>>(), named);
}

/// An image has whole words, a table's first two, and fits the code window.
#[test]
fn an_image_without_a_table_has_no_start() {
    assert!(start(&vec![0; 0x1_0000]).is_ok());
    for len in [0, 4, 7, 10, 0x1_0004] {
        let e = start(&vec![0; len]).expect_err("the image is refused");
        assert_eq!(e, format!("an image of {len} bytes"));
    }
}

/// The hash changes with a byte of the program and of each shared file, and with a byte that moves from one to the next.
#[test]
fn the_hash_covers_the_program_and_the_shared_files() {
    let all = [
        hash(b"ab", b"cd", b"ef"),
        hash(b"aB", b"cd", b"ef"),
        hash(b"ab", b"cD", b"ef"),
        hash(b"ab", b"cd", b"eF"),
        hash(b"abc", b"d", b"ef"),
        hash(b"ab", b"cde", b"f"),
    ];
    let different: BTreeSet<u64> = all.into();
    assert_eq!(different.len(), all.len());
    assert_eq!(all[0], hash(b"ab", b"cd", b"ef"));
}

/// The ends as written.
#[test]
fn an_end_reads_back_as_written() {
    for (end, text) in [
        (End::Bkpt(0xEE), "bkpt ee"),
        (End::Bkpt(0), "bkpt 0"),
        (End::Lockup, "lockup"),
        (End::Sleep, "sleep"),
    ] {
        assert_eq!(end.to_string(), text);
        assert_eq!(End::parse(text), Ok(end));
    }
    for text in ["", "bkpt", "bkpt 100", "bkpt x", "halt"] {
        assert!(End::parse(text).is_err(), "{text}");
    }
}

/// An outcome's text names what differs from the start alone, and its log is the words below R10.
#[test]
fn an_outcome_holds_what_differs() {
    let o = outcome();
    let (_, text) = LINE_TEXT.split_once("dde|").expect("the image's end");
    assert_eq!(o.to_fields(&state()), text);
    assert_eq!(Outcome::parse(text, &state()), Ok(o.clone()));
    assert_eq!(o.log(), [1, 0x1B00]);
    assert_eq!(o.end(), End::Bkpt(0));
    assert_eq!(o.state().regs[10], 0x2001_8008);
    assert_eq!(o.system()[&0xE000_E204], 1 << 17);
}

/// S0 to S31 and FPSCR stand behind the core registers and the bytes, in decimal and in hex, and the FPU's registers
/// behind the other system registers; FPCA is CONTROL's bit 2, and no name of its own.
#[test]
fn an_outcome_holds_the_fp_registers() {
    let mut end = ended(&state());
    end.control = 1 << 2;
    let mut fp = end.fp.expect("the FP registers");
    (fp.s[0], fp.s[31], fp.fpscr, fp.fpca) = (0x3F80_0000, 0x1F, 0x10, 1);
    end.fp = Some(fp);
    let system = |a| match a {
        0xE000_ED88 => 0xF0_0000,
        0xE000_EF34 => 0xC000_0019,
        0xE000_EF38 => 0x2001_CFB8,
        0xE000_EF3C => 1 << 24,
        _ => at_start(a),
    };
    let o = Outcome::new(End::Lockup, &end, &window(&[1]), &system);
    let text = "lockup|control=4 w=20018000:01 s0=3f800000 s31=1f fpscr=10|\
        CPACR=f00000 FPCCR=c0000019 FPCAR=2001cfb8 FPDSCR=1000000";
    assert_eq!(o.to_fields(&state()), text);
    assert_eq!(Outcome::parse(text, &state()), Ok(o));
}

/// The system registers of an outcome with every one all ones, but CFSR `cfsr`, that ended with the IPSR `ipsr`.
fn all_ones(ipsr: u32, cfsr: u32) -> BTreeMap<u32, u32> {
    let mut end = ended(&state());
    end.xpsr |= ipsr;
    let system = |a| if a == CFSR { cfsr } else { u32::MAX };
    let o = Outcome::new(End::Lockup, &end, &window(&[]), &system);
    o.system().clone()
}

/// Left out: ICSR's ISRPREEMPT (bit 23) always, its RETTOBASE (bit 11) in Thread mode, and MMFAR and BFAR without their
/// valid bits in CFSR, 7 and 15 [DDI0553 rB.z §D1.2.126 p.1678-1679].
#[test]
fn an_outcome_leaves_out_what_the_design_names() {
    let thread = all_ones(0, 0);
    assert_eq!(thread[&ICSR], 0xFF7F_F7FF);
    assert_eq!((thread[&MMFAR], thread[&BFAR]), (0, 0));
    assert_eq!(thread[&SYST_CSR], u32::MAX);
    assert!(!thread.contains_key(&0xE000_E018), "SYST_CVR");
    let handler = all_ones(14, 1 << 7);
    assert_eq!(handler[&ICSR], 0xFF7F_FFFF);
    assert_eq!((handler[&MMFAR], handler[&BFAR]), (u32::MAX, 0));
    let bus = all_ones(3, 1 << 15);
    assert_eq!((bus[&MMFAR], bus[&BFAR]), (0, u32::MAX));
}

/// An outcome's text that [`Outcome::to_fields`] doesn't write is refused: an unknown, a repeated, and an out-of-order
/// key, a value at its start, one left out, a write outside the window, and another number of fields.
#[test]
fn an_outcome_not_as_written_is_refused() {
    for (text, why) in [
        ("bkpt 0|r1=1", "not 3 fields"),
        ("bkpt 0||x|", "not 3 fields"),
        ("stuck||", "no end"),
        ("bkpt 0|r15=1|", "no such register"),
        ("bkpt 0|r1=1 r1=2|", "named twice"),
        ("bkpt 0|r2=1 r1=2|", "not as written"),
        ("bkpt 0|r1=0|", "not as written"),
        ("bkpt 0|w=20018002:01 w=20018000:01|", "not as written"),
        ("bkpt 0|w=20017fff:01|", "outside the data window"),
        ("bkpt 0|w=2001afff:0101|", "outside the data window"),
        ("bkpt 0||SYST_CVR=1", "no such register"),
        ("bkpt 0||ICSR", "cannot parse"),
        ("bkpt 0||ICSR=X", "not lower-case hex"),
        ("bkpt 0||SHPR3=1 ICSR=1", "not as written"),
        ("bkpt 0||SHPR3=1 SHPR3=2", "not as written"),
        ("bkpt 0||SYST_CSR=4", "not as written"),
        ("bkpt 0||ICSR=800", "not as written"),
        ("bkpt 0|fpca=1|", "not as written"),
        ("bkpt 0|s32=1|", "no such register"),
        ("bkpt 0|s1=0|", "not as written"),
        ("bkpt 0||FPCCR=c0000000", "not as written"),
        ("bkpt 0||MVFR0=1", "no such register"),
    ] {
        let e = Outcome::parse(text, &state()).expect_err("the text is refused");
        assert!(e.contains(why), "{text}: {e}");
    }
}

/// A result file reads back as written, with the board's identity.
#[test]
fn a_result_reads_back_as_written() {
    let file = ResultFile {
        group: "pend".into(),
        idcode: 0x3007_6482,
        results: vec![recorded("clear"), recorded("pendsv")],
    };
    let text = format!(
        "R|pend|stm32u575|30076482\nclear|{LINE_TEXT}{LEFT_OUT}\npendsv|{LINE_TEXT}{LEFT_OUT}\n"
    );
    assert_eq!(file.to_text().as_ref(), Ok(&text));
    assert_eq!(ResultFile::parse(&text), Ok(file));
}

/// An expected file reads back as written, each program's blocks in their order.
#[test]
fn an_expected_line_reads_back_as_written() {
    let line = |name: &str, needs: &[Need]| Expected {
        needs: needs.iter().copied().collect(),
        run: run(name),
    };
    let file = ExpectedFile {
        group: "line".into(),
        lines: vec![
            line("a", &[Need::Line, Need::Nvic]),
            line("b", &Need::ALL),
            line("c", &[]),
        ],
    };
    let text = format!(
        "E|line|stm32u575\na|nvic,line|{LINE_TEXT}\nb|scb,nvic,systick,line,sleep,fp|{LINE_TEXT}\n\
         c||{LINE_TEXT}\n"
    );
    assert_eq!(file.to_text().as_ref(), Ok(&text));
    assert_eq!(ExpectedFile::parse(&text), Ok(file));
}

/// A header of another file, oracle, or board is refused.
#[test]
fn a_file_with_another_header_is_refused() {
    for text in [
        "",
        "E|pend|stm32u575|1",
        "R|pend|stm32u575",
        "R|pend|other|1",
        "R|pend|stm32u575|X",
    ] {
        let e = ResultFile::parse(text).expect_err("the header is refused");
        assert_eq!(e, FormatError::Header("results", text.into()));
    }
    for text in ["", "R|pend|stm32u575", "E|pend|other"] {
        let e = ExpectedFile::parse(text).expect_err("the header is refused");
        assert_eq!(e, FormatError::Header("expected", text.into()));
    }
}

/// The error of a result file of the header and `lines`.
fn refused(lines: &str) -> String {
    let e = ResultFile::parse(&format!("R|g|stm32u575|1\n{lines}"));
    e.expect_err("the line is refused").to_string()
}

/// A line that isn't a result as written is refused with its number: its fields, its hash, its image, a name twice.
#[test]
fn a_line_not_as_written_is_refused() {
    let line = format!("a|{LINE_TEXT}{LEFT_OUT}\n");
    assert_eq!(refused(&format!("{line}{line}")), "line 3: a twice");
    for (text, why) in [
        ("a".to_string(), "line 2: one field"),
        ("a|1|2".to_string(), "too few fields"),
        ("a|1".to_string(), "too few fields"),
        (format!("a|{LINE_TEXT}\n"), "an outcome of not 3 fields"),
        (format!("a|{LINE_TEXT}|x\n"), "no value"),
        (line.replace("|0000000000000012", "|x"), "hash \"x\""),
        (line.replace("|0000000000000012", "|12"), "not as written"),
        (line.replace("|00d00120", "|0d00120"), "bad hex string"),
        (line.replace("efbeadde", "EFbeadde"), "not as written"),
        (
            line.replace("4302002000000000efbeadde", ""),
            "an image of 4 bytes",
        ),
    ] {
        let e = refused(&text);
        assert!(e.contains(why), "{text}: {e}");
    }
    for needs in ["line,nvic", "nvic,nvic", "fpu"] {
        let text = format!("E|g|stm32u575\na|{needs}|{LINE_TEXT}");
        let e = ExpectedFile::parse(&text).expect_err("the line is refused");
        assert!(
            e.to_string().contains("not the names of blocks"),
            "{needs}: {e}"
        );
    }
    for fields in ["a|nvic", "a|nvic|12"] {
        let e = ExpectedFile::parse(&format!("E|g|stm32u575\n{fields}"));
        let e = e.expect_err("the line is refused").to_string();
        assert!(e.contains("too few fields"), "{fields}: {e}");
    }
}

/// A name or a group with a separator, and an image without a table, have no text.
#[test]
fn a_run_no_line_holds_is_refused() {
    let file = |group: &str, r: Run| ResultFile {
        group: group.into(),
        idcode: 1,
        results: vec![Recorded {
            run: r,
            left_out: LeftOut::new(&[], 0),
        }],
    };
    let mut short = run("a");
    short.image.truncate(4);
    for f in [
        file("a|b", run("a")),
        file("a", run("a|b")),
        file("a", short),
    ] {
        let e = f.to_text().expect_err("no line holds the run");
        assert!(matches!(e, FormatError::Text(_)), "{e}");
    }
    let expected = |group: &str, name: &str| ExpectedFile {
        group: group.into(),
        lines: vec![Expected {
            needs: BTreeSet::new(),
            run: run(name),
        }],
    };
    for f in [expected("a\nb", "a"), expected("a", "a\nb")] {
        assert!(f.to_text().is_err());
    }
}

/// A window's last bytes are kept where they are all ones, as any that isn't 0.
#[test]
fn a_last_block_of_ones_is_kept() {
    let bytes = [vec![0; 64], vec![1; 64]].concat();
    let field = LeftOut::new(&bytes, 0).to_field();
    let addr = crate::layout::STACK + 64;
    assert_eq!(field, format!("w={addr:x}:{}", "01".repeat(64)));
}
