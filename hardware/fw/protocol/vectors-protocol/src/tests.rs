//! The records, the messages, the fill, the compare, and the outcome records, on the host.

use super::*;

fn record() -> Record {
    Record {
        regs: core::array::from_fn(|n| {
            0x100 * u32::try_from(n).expect("the value fits the integer type")
        }),
        xpsr: 0x0900_1C00,
        msp: 0x2001_B840,
        psp: 0x2001_B984,
        primask: 1,
        faultmask: 0,
        basepri: 0x20,
        control: 3,
        insn: 0x0301_F102,
        size: 4,
        pattern: Pattern {
            memory: Memory::Function(2),
            sp: true,
        },
        exclusive: Some((0x2001_9A58, 4)),
    }
}

/// A record goes to its words and back; a pattern, a size, or a monitor size that is none isn't a record.
#[test]
fn a_record_is_read_back_from_its_words() {
    let r = record();
    let w = r.to_words();
    assert_eq!(Record::from_words(&w), Some(r));
    for memory in [Memory::Word(0x1234_5678), Memory::Targets(3), Memory::Store] {
        let other = Record {
            pattern: Pattern { memory, sp: false },
            exclusive: None,
            ..r
        };
        assert_eq!(Record::from_words(&other.to_words()), Some(other));
    }
    for (at, bad) in [(25, 4), (26, 4), (24, 3), (28, 3)] {
        let mut w2 = w;
        w2[at] = bad;
        if at == 26 {
            w2[25] = 1;
        }
        assert_eq!(Record::from_words(&w2), None, "{at}");
    }
    assert_eq!(r.extra(), 3 | 1 << 8 | 0x20 << 24);
    assert!(!r.is_bkpt());
    assert!(
        Record {
            insn: 0xBE07,
            size: 2,
            ..r
        }
        .is_bkpt()
    );
}

const _: () = assert!(map::MAX_INPUTS >= 1024);

/// A message is its kind and its argument.
#[test]
fn a_message_is_its_kind_and_argument() {
    let m = msg::make(msg::CASE, 0x1_2345);
    assert_eq!((msg::kind(m), msg::arg(m)), (msg::CASE, 0x1_2345));
    assert_eq!(msg::arg(msg::make(msg::DONE, 0xFFF_FFFF)), 0xF_FFFF);
    assert_eq!(Mode::of(2 | NO_CLOSE), Some(Mode::Bkpt));
    assert_eq!(Mode::of(3), None);
}

/// The filler gives every word of the data and stack windows as the pattern's bytes do, from any word-aligned start.
#[test]
fn the_filler_gives_the_patterns_words() {
    let patterns = [
        Memory::Word(0x8000_0001),
        Memory::Function(0),
        Memory::Function(1),
        Memory::Function(2),
        Memory::Function(3),
        Memory::Targets(2),
        Memory::Store,
    ];
    for memory in patterns {
        for sp in [false, true] {
            let p = Pattern { memory, sp };
            let f = Filler::new(p);
            let mut out = std::vec![0u32; COMPARED_WORDS];
            f.fill(COMPARED.0, &mut out);
            for (a, w) in (COMPARED.0..).step_by(4).zip(out) {
                assert_eq!(w, p.word(a), "{p:?} {a:#x}");
            }
            let mut few = [0u32; 7];
            f.fill(layout::CODE + 0x996C, &mut few);
            assert_eq!(few[6], p.word(layout::CODE + 0x996C + 24), "{p:?}");
        }
    }
}

/// The compare appends each changed byte outside the exclusions, restores every changed word, and fails when full.
#[test]
fn the_compare_yields_the_changed_bytes_and_restores_them() {
    let lo = layout::DATA;
    let base: [u32; 64] = core::array::from_fn(|n| {
        0x0101_0101 * u32::try_from(n).expect("the value fits the integer type")
    });
    let mut cur = base;
    cur[1] ^= 0x0000_FF00; // byte lo + 5
    cur[40] ^= 0xFF00_0000; // byte lo + 163
    cur[41] ^= 0x0000_00FF; // byte lo + 164, excluded
    let mut words = [0u32; 8];
    let mut out = Out::new(&mut words, 0);
    let n = compare(
        (&mut cur, &base),
        lo,
        &[(lo + 164, lo + 165)],
        &equal_words,
        &mut out,
    )
    .expect("the compare succeeds");
    assert_eq!((n, out.len()), (2, 2));
    assert_eq!(cur, base);
    let off = lo - 0x2000_0000;
    assert_eq!(
        words[..2],
        [
            (off + 5) << 8 | (base[1] >> 8 & 0xFF ^ 0xFF),
            (off + 163) << 8 | (base[40] >> 24 ^ 0xFF)
        ]
    );
    let mut changed = base;
    changed[3] = !changed[3];
    let mut none = [0u32; 3];
    let mut out = Out::new(&mut none, 0);
    assert_eq!(
        compare((&mut changed, &base), lo, &[], &equal_words, &mut out),
        Err(Full)
    );
    assert_eq!(equal_words(&base[..8], &base[..8]), 8);
    assert_eq!(equal_words(&cur[..8], &[0; 8]), 0);
}

/// A completed run's record, an exception's, a lockup's, a stepped BKPT's, and a redo read back as written; words that
/// aren't records are errors.
#[test]
fn the_outcome_records_are_read_back() {
    let r = record();
    let before = Values::of(&r);
    let mut after = before;
    after.0[3] = 7;
    after.0[15] += 4;
    let mut words = [0u32; 64];
    let mut out = Out::new(&mut words, 0);
    let at = write_final(&mut out, (5, SETUP_CHANGED), 0x2001_B820, &before, &after)
        .expect("the final record fits the buffer");
    out.push(0x0001_8001 << 8 | 0xAA)
        .expect("the word fits the buffer");
    end_final(&mut out, at, 1);
    let f = Fault {
        ipsr: 6,
        cfsr: 1 << 16,
        hfsr: 0,
        mmfar: 1,
        bfar: 2,
        dfsr: 3,
        pc: r.regs[15],
    };
    write_other(&mut out, (6, 0), Status::Exception, Some(&f)).expect("the record fits the buffer");
    write_other(&mut out, (7, 0), Status::Lockup, Some(&f)).expect("the record fits the buffer");
    write_other(&mut out, (8, WILD_SP), Status::Bkpt, None).expect("the record fits the buffer");
    write_other(&mut out, (9, 0), Status::Redo, None).expect("the record fits the buffer");
    let n = out.len();
    let runs: Vec<Run<'_>> = decode(&words[..n])
        .collect::<Result<_, _>>()
        .expect("the runs decode");
    assert_eq!(runs.len(), 5);
    assert_eq!(
        runs[0],
        Run {
            index: 5,
            flags: SETUP_CHANGED,
            body: Body::Final {
                frame: 0x2001_B820,
                mask: 1 << 3 | 1 << 15,
                values: &[7, r.regs[15] + 4],
                bytes: &[0x0001_8001 << 8 | 0xAA]
            },
        }
    );
    assert_eq!(runs[1].body, Body::Exception(f));
    assert_eq!(runs[2].body, Body::Lockup(f));
    assert_eq!(
        (runs[3].index, runs[3].flags, runs[3].body),
        (8, WILD_SP, Body::Bkpt)
    );
    assert_eq!(runs[4].body, Body::Redo);
    let one = [0x1234];
    let bad: Vec<_> = decode(&one).collect();
    assert_eq!(bad, [Err(DecodeError::Header(0))]);
    let short: Vec<_> = decode(&words[..3]).collect();
    assert_eq!(short, [Err(DecodeError::Short(0))]);
    let nine = [record_header(Status::Final, 0, 0) | 9 << 20];
    let status: Vec<_> = decode(&nine).collect();
    assert_eq!(status, [Err(DecodeError::Header(0))]);
}

extern crate std;
use std::vec::Vec;

/// The outcome records of one batch: a completed run with a changed value and one changed byte, an exception, and a
/// lockup; their words and where each record ends.
fn outcome_words() -> ([u32; 32], [usize; 3]) {
    let before = Values::of(&record());
    let mut after = before;
    after.0[0] ^= 1;
    let mut words = [0u32; 32];
    let mut o = Out::new(&mut words, 0);
    let at = write_final(&mut o, (0, 0), 0x2001_B800, &before, &after)
        .expect("the final record fits the buffer");
    o.push(0x0001_8000 << 8 | 0x5A)
        .expect("the word fits the buffer");
    end_final(&mut o, at, 1);
    let first = o.len();
    write_other(&mut o, (1, 0), Status::Exception, Some(&Fault::default()))
        .expect("the record fits the buffer");
    let second = o.len();
    write_other(&mut o, (2, 0), Status::Lockup, Some(&Fault::default()))
        .expect("the record fits the buffer");
    let ends = [first, second, o.len()];
    (words, ends)
}

/// An outcome record past the end of its words is `Full` wherever it ends, and so is a changed byte of the compare; a
/// record cut short doesn't decode.
#[test]
fn a_record_past_its_words_is_full_and_one_cut_short_is_short() {
    let before = Values::of(&record());
    let mut after = before;
    after.0[0] ^= 1;
    let f = Fault::default();
    let (all, ends) = outcome_words();
    let words = &all[..ends[2]];
    let fits = |n: usize| {
        let mut small = [0u32; 32];
        let mut o = Out::new(&mut small[..n], 0);
        write_final(&mut o, (0, 0), 0x2001_B800, &before, &after)
            .and_then(|_| o.push(0))
            .and_then(|()| write_other(&mut o, (1, 0), Status::Exception, Some(&f)))
            .and_then(|()| write_other(&mut o, (2, 0), Status::Lockup, Some(&f)))
    };
    for n in 0..words.len() {
        assert_eq!(fits(n), Err(Full), "{n}");
        if n > 0 && !ends.contains(&n) {
            assert!(decode(&words[..n]).any(|r| r.is_err()), "{n}");
        }
    }
    assert_eq!(fits(words.len()), Ok(()));
    let (mut cur, base) = ([1u32, 0, 0, 0], [0u32; 4]);
    let mut none: [u32; 0] = [];
    let mut o = Out::new(&mut none, 0);
    assert!(o.is_empty());
    assert_eq!(
        compare((&mut cur, &base), layout::DATA, &[], &|_, _| 0, &mut o),
        Err(Full)
    );
    // A count past the end goes nowhere; fewer than 4 words compare one by one.
    end_final(&mut o, 9, 1);
    let mut room = [0u32; 4];
    let mut o = Out::new(&mut room, 0);
    let (mut cur, base) = ([0x5Au32, 0], [0u32; 2]);
    assert_eq!(
        compare((&mut cur, &base), layout::DATA, &[], &|_, _| 4, &mut o),
        Ok(1)
    );
    assert_eq!(cur, base);
}

/// The mode word 0 is the halting mode, and a filler gives back its pattern.
#[test]
fn the_mode_word_0_is_halting_and_a_filler_keeps_its_pattern() {
    assert_eq!(Mode::of(NO_CLOSE), Some(Mode::Halting));
    assert_eq!(Mode::of(1), Some(Mode::Monitor));
    let p = record().pattern;
    assert_eq!(Filler::new(p).pattern(), p);
}

/// The batch's records fill the space from the first record to the outcome records, exactly: 2046 of 128 bytes; the compared
/// span is the data and stack windows, 0x5000 bytes, whose words the shadow holds below the runner's counters.
#[test]
fn the_records_and_the_compared_span_fit_their_areas() {
    assert_eq!(map::MAX_INPUTS, 2046);
    assert_eq!(map::INPUTS + map::MAX_INPUTS * RECORD_BYTES, map::OUT);
    assert_eq!(COMPARED_WORDS, 0x1400);
    assert_eq!(
        4 * u32::try_from(COMPARED_WORDS).expect("the value fits the integer type"),
        layout::STACK_TOP - layout::DATA
    );
    assert!(
        map::SHADOW + 4 * u32::try_from(COMPARED_WORDS).expect("the value fits the integer type")
            <= map::STATS
    );
}

/// The mode word's options are bits of their own above the mode's byte: the mode reads through them.
#[test]
fn the_options_are_bits_above_the_mode() {
    assert_eq!((NO_CLOSE, BKPT_IN_HARDFAULT), (0x100, 0x200));
    for o in [NO_CLOSE, BKPT_IN_HARDFAULT, NO_CLOSE | BKPT_IN_HARDFAULT] {
        assert_eq!(Mode::of(Mode::Bkpt as u32 | o), Some(Mode::Bkpt));
    }
}

/// Outcome records are empty until a word is pushed.
#[test]
fn outcome_records_are_empty_until_a_push() {
    let mut words = [0u32; 2];
    let mut out = Out::new(&mut words, 0);
    assert!(out.is_empty());
    out.push(7).expect("the word fits the buffer");
    assert!(!out.is_empty());
    assert!(!Out::new(&mut [0u32; 2], 1).is_empty());
}

/// The compare takes each group of four words its `equal` names equal as unchanged, and skips them; a changed byte at
/// the end of an excluded span is outside it.
#[test]
fn the_compare_trusts_its_equal_and_an_exclusion_ends_before_its_end() {
    let lo = layout::DATA;
    let base = [0u32; 8];
    let mut cur = base;
    cur[0] = 0xFF;
    cur[5] = 0xFF;
    let mut words = [0u32; 4];
    let mut out = Out::new(&mut words, 0);
    let first_four = |a: &[u32], _: &[u32]| a.len().min(4);
    let n =
        compare((&mut cur, &base), lo, &[], &first_four, &mut out).expect("the compare succeeds");
    assert_eq!((n, words[0]), (1, (lo + 20 - 0x2000_0000) << 8 | 0xFF));
    let mut cur = base;
    cur[1] = 0xFF;
    let mut words = [0u32; 4];
    let mut out = Out::new(&mut words, 0);
    let n = compare(
        (&mut cur, &base),
        lo,
        &[(lo, lo + 4)],
        &equal_words,
        &mut out,
    )
    .expect("the compare succeeds");
    assert_eq!((n, words[0]), (1, (lo + 4 - 0x2000_0000) << 8 | 0xFF));
}
