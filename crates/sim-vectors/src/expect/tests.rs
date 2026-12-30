//! The expected outcomes from the board's results alone: every input's line, the case's own masks where its masked run
//! completed, an input without a current result named, and the pairs and triples counted.

use super::*;
use crate::format::{Exception, Final};
use crate::inputs::inputs;
// The committed inputs, parsed: a plan's build costs a unit test its time, and `inputs::tests::committed` holds them
// equal to the plan's.
use crate::routes::committed;

fn class(slug: &str) -> Class {
    Class::find(slug).expect("the slug names a class")
}

/// The completed end of `input` with `masks` and r0 set to `r0`.
fn end(input: &Input, masks: (u32, u32), r0: u32) -> Outcome {
    let s = input.state.with_masks(masks);
    let mut regs = s.regs;
    regs[0] = r0;
    regs[15] += input.insn.size();
    Outcome::Final(Box::new(Final {
        regs,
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
        fp: None,
    }))
}

/// Results for every input: a completion with masks 0, and with the case's own where they aren't both 0, a completion
/// for every second such input and an exception for the others.
fn results(inputs: &InputFile) -> ResultFile {
    let mut masked_seen = 0;
    let results = inputs
        .inputs
        .iter()
        .map(|i| {
            let masked = (i.masks() != (0, 0)).then(|| {
                masked_seen += 1;
                if masked_seen % 2 == 0 {
                    end(i, i.masks(), 2)
                } else {
                    Outcome::Exception(Exception::UndefInstr)
                }
            });
            Recorded {
                id: i.id(),
                hash: i.hash().expect("the input hashes"),
                plain: end(i, (0, 0), 1),
                masked,
            }
        })
        .collect();
    ResultFile {
        class: inputs.class.clone(),
        results,
    }
}

/// Every input has a line: the masked run's outcome with the case's masks where it completed, else the one with 0 0.
#[test]
fn every_input_has_its_outcome_with_its_masks_where_its_masked_run_completed() {
    let i = inputs(class("nop"));
    let r = results(&i);
    let e = expect(class("nop"), &i, &r).expect("the expectation builds");
    assert_eq!(e.expected.lines.len(), i.inputs.len());
    let (mut own, mut zero) = (0, 0);
    for ((line, input), recorded) in e.expected.lines.iter().zip(&i.inputs).zip(&r.results) {
        assert_eq!(line.id, input.id());
        if let Some(m @ Outcome::Final(_)) = &recorded.masked {
            assert_eq!((line.masks, &line.outcome), (input.masks(), m));
            own += 1;
        } else {
            assert_eq!((line.masks, &line.outcome), ((0, 0), &recorded.plain));
            zero += 1;
        }
    }
    assert!(own > 0 && zero > 0, "{own} {zero}");
    // The file round-trips.
    let text = e.expected.to_text(&i).expect("the file renders");
    assert_eq!(
        ExpectedFile::parse(&text, &i).expect("the expected file parses"),
        e.expected
    );
}

/// An input without a result fails the step, each such input named; a stale result counts as none.
#[test]
fn an_input_without_a_current_result_fails_with_its_id() {
    let i = inputs(class("nop"));
    let mut r = results(&i);
    let gone: Vec<String> = [r.results.remove(3).id, r.results.remove(7).id].into();
    let err = expect(class("nop"), &i, &r).expect_err("a mismatched result file is an error");
    assert!(err.starts_with("2 inputs without a result: "), "{err}");
    assert!(gone.iter().all(|id| err.contains(id.as_str())), "{err}");
    // A changed input: its line in the results file is stale, and the step fails with its id.
    let all = results(&i);
    let text = all.to_text(&i).expect("the file renders");
    let mut changed = i.clone();
    changed.inputs[5].state.regs[0] ^= 1;
    let parsed = ResultFile::parse(&text, &changed).expect("the results parse");
    let err =
        expect(class("nop"), &changed, &parsed).expect_err("a mismatched result file is an error");
    assert!(
        err.starts_with("1 inputs without a result: ") && err.contains(&changed.inputs[5].id()),
        "{err}"
    );
}

/// Results of another class, and inputs that aren't the plan's rows in its order, are errors.
#[test]
fn results_or_inputs_that_dont_match_are_errors() {
    let i = inputs(class("nop"));
    let mut other = results(&i);
    other.class = "SEV".into();
    assert!(
        expect(class("nop"), &i, &other)
            .expect_err("a mismatched result file is an error")
            .contains("aren't those of the inputs")
    );
    let mut swapped = i.clone();
    swapped.inputs.swap(0, 1);
    let r = results(&swapped);
    assert!(
        expect(class("nop"), &swapped, &r)
            .expect_err("a mismatched result file is an error")
            .contains("not the plan's row")
    );
    let mut extra = i.clone();
    extra.inputs.push(extra.inputs[0].clone());
    extra
        .inputs
        .last_mut()
        .expect("the input list is not empty")
        .row = "zz".into();
    let r = results(&extra);
    assert!(
        expect(class("nop"), &extra, &r)
            .expect_err("a mismatched result file is an error")
            .contains("no row of the plan")
    );
}

/// A class with the pairs and the triples its rows show and those no row can show.
type Counted = (&'static str, (usize, usize), (usize, usize));

/// The check `check` of `counted`.
fn counted(counted: Counted, check: fn(Counted)) {
    check(counted);
}

// Every row with a word has an outcome, so the pairs the design rows show are all its pairs but those no row can show:
// the counts of the committed files (`./x vectors expect`), and a class of undefined words, which has no pairs.
sim_test_support::test_each!(counted; [
    add_immediate = ("add-immediate", (1366, 2), (0, 0)),
    ldr_immediate = ("ldr-immediate", (2449, 25), (0, 0)),
    msr_register = ("msr-register", (1637, 66), (398, 386)),
    undefined = ("undefined", (0, 0), (0, 0)),
]; [
    the_pairs_and_triples_are_counted = crate::expect::tests::the_pairs_and_triples_are_counted,
]);

/// The pairs and the triples of the class `slug` are counted as the committed files count them.
pub(crate) fn the_pairs_and_triples_are_counted((slug, pairs, triples): Counted) {
    let count = |(shown, left)| Count {
        shown,
        left,
        of: shown + left,
    };
    let i = committed(slug);
    let e = expect(class(slug), &i, &results(&i)).expect("the expectation builds");
    assert_eq!(
        (e.pairs, e.triples),
        (count(pairs), count(triples)),
        "{slug}"
    );
}

/// A class whose plan wants triples counts those its rows show and names those no row can show.
#[test]
fn the_triples_no_row_can_show_are_named() {
    let c = class("msr-register");
    let i = committed("msr-register");
    let e = expect(c, &i, &results(&i)).expect("the expectation builds");
    assert!(e.triples.shown > 0 && e.triples.left > 0, "{:?}", e.triples);
    assert!(
        e.never.iter().any(|l| l.contains(" triples: ")),
        "{:?}",
        e.never
    );
}

/// The rows past an encoding's plan (specs/architecture/isa-vectors.md, "The rows of UNPREDICTABLE words") are rows
/// of the plan's: each has its expected line, in the inputs' order, and they count no pair.
#[test]
fn the_rows_past_the_plan_have_their_expected_lines() {
    let c = class("cps");
    let i = inputs(c);
    let past = i
        .inputs
        .iter()
        .filter(|x| x.row.starts_with("unpredictable-") || x.row.starts_with("should-be-"));
    assert_ne!(past.count(), 0);
    let e = expect(c, &i, &results(&i)).expect("the expectation builds");
    let ids: Vec<String> = e.expected.lines.iter().map(|l| l.id.clone()).collect();
    assert_eq!(ids, i.inputs.iter().map(Input::id).collect::<Vec<_>>());
}
