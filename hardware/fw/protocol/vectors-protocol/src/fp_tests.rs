//! The FP parts of a batch and the records of the FP registers, on the host.

use super::*;
use sim_vectors_format::{FP_DEFAULT, Fp, FpEnd};

/// An FP state goes to its words and back, each field at values of its own.
#[test]
fn an_fp_part_is_read_back_from_its_words() {
    for (cp10, fpca) in [(0, 1), (1, 0), (3, 1)] {
        let fp = Fp {
            fpscr: 0xF7C0_009F,
            fpdscr: 0x0540_0000,
            cp10,
            fpca,
            ..FP_DEFAULT
        };
        let w = fp_words(&fp);
        assert_eq!(fp_of(&w), fp);
        assert_eq!((w[0], w[31]), (fp.s[0], fp.s[31]));
        assert_eq!(
            (w[32], w[33]),
            (0xF7C0_009F, 0x0540_0000 | fpca << 2 | cp10)
        );
    }
}

/// The FP registers after a run are read back from its record, those that changed alone in it: none; S0 and FPCA, the first
/// and the last; and every one. Fewer values than the mask names, or a record cut short, give none.
#[test]
fn the_fp_registers_are_read_back_from_their_record() {
    let before = FpEnd::from(FP_DEFAULT);
    let mut two = before;
    (two.s[0], two.fpca) = (7, 0);
    let all = FpEnd {
        s: before.s.map(|s| !s),
        fpscr: 1,
        fpca: 0,
    };
    for (after, mask) in [(before, [0, 0]), (two, [1, 0b10]), (all, [u32::MAX, 0b11])] {
        let mut words = [0; 64];
        let mut out = Out::new(&mut words, 0);
        write_fp(&mut out, 9, &before, &after).expect("the record fits");
        let n = out.len();
        let run = decode(&words[..n]).next().expect("a record");
        let run = run.expect("it decodes");
        let Body::Fp { mask: m, values } = run.body else {
            panic!("{run:?}")
        };
        assert_eq!((run.index, m), (9, mask));
        assert_eq!(words[0], record_header(Status::Fp, 0, 9));
        assert_eq!(fp_end(&before, m, values), Some(after));
        for cut in 1..n {
            let short = decode(&words[..cut]).next().expect("a record");
            assert_eq!(short, Err(DecodeError::Short(0)), "{cut}");
            let mut small = [0; 64];
            let mut out = Out::new(&mut small[..cut], 0);
            assert_eq!(write_fp(&mut out, 9, &before, &after), Err(Full), "{cut}");
        }
    }
    assert_eq!(fp_end(&before, [0b11, 0], &[1]), None);
    let mut none = Out::new(&mut [], 0);
    assert_eq!(write_fp(&mut none, 9, &before, &before), Err(Full));
}

/// The FP parts of the largest batch lie between the baseline and the runner's counters, and the outcomes of its records
/// fit theirs, each a store of every S register that changes every value and every FP register.
#[test]
fn the_fp_parts_and_their_outcomes_fit_their_areas() {
    let n = u32::try_from(FP_MAX_INPUTS).expect("a small count");
    let words = u32::try_from(COMPARED_WORDS).expect("a small count");
    assert_eq!(fp_at(0), map::FP);
    assert_eq!(fp_at(1) - fp_at(0), 4 * 34);
    assert!(map::SHADOW + 4 * words <= map::FP && fp_at(n) <= map::STATS);
    let largest = 4 + VALUES + 32 * 4 + 3 + FP_WORDS;
    assert!(FP_MAX_INPUTS * largest * 4 <= (map::OUT_END - map::OUT) as usize);
    assert_eq!(Mode::of(Mode::Monitor as u32 | FP), Some(Mode::Monitor));
    assert_eq!(FP & (NO_CLOSE | BKPT_IN_HARDFAULT), 0);
}
