//! A claim against outcomes that hold it and that don't.

use std::borrow::Cow;

use super::*;
use crate::format::programs::start;
use crate::programs::case::Claimed;

/// The outcome of a program that logged `words` and ended as the text `end`, with the system registers `system`.
fn outcome(end: &str, words: &[u32], system: &str) -> Outcome {
    let table = [0x2001_D000_u32, 0x2000_0239];
    let image: Vec<u8> = table.iter().flat_map(|w| w.to_le_bytes()).collect();
    let start = start(&image).expect("the image has a table");
    let mut o = Outcome::parse(&format!("{end}||{system}"), &start).expect("the fields parse");
    let mut state = o.state().clone();
    state.regs[10] += 4 * u32::try_from(words.len()).expect("a short log");
    let data: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let system = o.system().clone();
    o = Outcome::new(o.end(), &state, &data, &|a| system[&a]);
    o
}

/// The claim of BKPT 0 with a mark and `ICSR` of a handler and of Thread mode.
static CLAIM: Claimed = Claimed::Log(
    End::Bkpt(0),
    Cow::Borrowed(&[
        Word::Is(1),
        Word::InHandler(0x80E),
        Word::InThread(0x40_0000),
    ]),
    None,
);

/// The outcome's end and log hold the claim, whatever the bits of `ICSR` that the manual calls UNKNOWN there.
#[test]
fn an_outcome_that_shows_the_claim_holds() {
    for words in [
        [1, 0x80E, 0x40_0000],
        [1, 0x80_080E, 0x40_0000],
        [1, 0x80E, 0xC0_0800],
    ] {
        let held = CLAIM.check(&outcome("bkpt 0", &words, ""));
        assert_eq!(held, Ok(()), "{words:x?}");
    }
}

/// Another end, a fault, another word, and a shorter or a longer log don't.
#[test]
fn an_outcome_that_doesnt_show_the_claim_says_where() {
    let right = [1, 0x80E, 0x40_0000];
    for (end, words, system, why) in [
        ("bkpt ee", &right[..], "", "the end bkpt ee, not bkpt 0"),
        ("sleep", &right, "", "the end sleep, not bkpt 0"),
        ("bkpt 0", &right, "CFSR=10000", "a fault, CFSR 10000"),
        (
            "bkpt 0",
            &[2, 0x80E, 0x40_0000],
            "",
            "word 0 of the log 2, not Is(1)",
        ),
        (
            "bkpt 0",
            &[1, 0xE, 0x40_0000],
            "",
            "word 1 of the log e, not InHandler(80e)",
        ),
        (
            "bkpt 0",
            &[1, 0x80E, 0],
            "",
            "word 2 of the log 0, not InThread(400000)",
        ),
        ("bkpt 0", &right[..2], "", "a log of 2 words, not 3"),
        (
            "bkpt 0",
            &[1, 0x80E, 0x40_0000, 0],
            "",
            "a log of 4 words, not 3",
        ),
    ] {
        let held = CLAIM.check(&outcome(end, words, system));
        assert_eq!(held, Err(why.into()));
    }
}
