//! What the plan covers (specs/architecture/board-programs.md, "What the plan covers"): the registers' sweep, the
//! manual's statements, and the families; how strong the claims are; and the shared file of the generated programs.

use super::active;
use super::case::{Case, Claimed, of};
use super::claim::Word;
use super::family::{
    FIRSTS, MASKS, MODES, SECONDS, SLEEPS, TWO_MASKS, WAKE_MASKS, WAKE_MODES, due_rows, exceptions,
    two_mask_rows,
};
use super::interrupts::priority;
use super::levels::{all as levels, patterns};
use super::plan::groups;
use super::registers::{Field, Kind};
use super::rules::check;
use super::sweep::{Access, Mode, Place, Sweep, Target, sweeps};
use super::ticks::RELOADS;
use crate::design::pairs_of;
use crate::format::programs::{End, Need, Outcome, start};
use crate::items::Pair;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// The features whose code is built: a line of the statements that waits for one names its tests.
const BUILT: [&str; 5] = ["3a", "3b", "4", "5", "fp"];
/// The features whose authors show what no program can record: the interrupts milestone's, and the floating-point one.
const FEATURES: [&str; 5] = ["3a", "3b", "4", "5", "fp"];

/// The text of the file `name` of the repository.
fn text(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(name);
    std::fs::read_to_string(path).expect(name)
}

// ---- the registers ----

/// Every program of the sweep.
fn all_sweeps() -> Vec<Sweep> {
    [Need::Scb, Need::Nvic, Need::Systick, Need::Fp]
        .into_iter()
        .flat_map(sweeps)
        .collect()
}

/// Every register of the table, of an array the first and the last, has a load and a store of each width at each
/// place, also at those that the width doesn't divide, in each mode.
#[test]
fn every_register_has_each_access_in_each_mode() {
    let sweeps = all_sweeps();
    let shown: BTreeSet<(String, Mode, Place, bool)> = sweeps
        .iter()
        .flat_map(|s| {
            let each = |a: &Access| (s.target.name(), s.mode, a.place, a.stored.is_some());
            s.accesses.iter().map(each)
        })
        .collect();
    assert_eq!(Target::all().len(), 24);
    assert_eq!(Place::all().count(), 12);
    for target in Target::all() {
        for mode in [Mode::Thread, Mode::Handler, Mode::Unprivileged] {
            for (place, store) in Place::all().flat_map(|p| [(p, false), (p, true)]) {
                let access = (target.name(), mode, place, store);
                assert!(shown.contains(&access), "{access:?}");
            }
        }
    }
}

/// A program holds accesses that all fault alike or that none does, so that its claim has CFSR's exact value; and one
/// with a single fault, of each block, claims BFAR.
#[test]
fn a_program_has_one_kind_of_fault() {
    let faults = |s: &Sweep, a: &Access| match (a.place.aligned(), s.mode) {
        (false, _) => 1 << 24,
        (true, Mode::Unprivileged) => 0x8200,
        _ => 0,
    };
    let mut addresses = Vec::new();
    for s in all_sweeps() {
        let cfsr = s.faults().map_or(0, |f| f.cfsr);
        assert!(
            s.accesses.iter().all(|a| faults(&s, a) == cfsr),
            "{}",
            s.name
        );
        addresses.extend(s.faults().and_then(|f| f.bfar));
    }
    let expected = [0xE000_ED23, 0xE000_E47E, 0xE000_E014, 0xE000_EF3F];
    assert_eq!(addresses, expected);
}

/// Whether two lanes of `target` of the width of `place` look alike in `word`: `place`'s, and another, of which at
/// least one has a field.
fn lanes_alike(target: Target, place: Place, word: u32) -> bool {
    let fields = target
        .register
        .fields
        .iter()
        .filter(|f| f.kind != Kind::Kept);
    let fields =
        fields.fold(0, |all, f| all | f.mask()) & target.register.implemented(target.index);
    let mut others = Place::all().filter(|p| p.bytes == place.bytes && p.aligned() && *p != place);
    others.any(|other| {
        fields & (place.lanes() | other.lanes()) != 0 && other.part(word) == place.part(word)
    })
}

/// A load that doesn't fault finds a word whose other lanes of its width differ from its own, in one program at
/// least, but of `SYST_CVR`, which holds 0 once written, and of the constant MVFR1, whose outer bytes are equal.
#[test]
fn every_load_shows_its_lane() {
    let mut shown: BTreeMap<(String, Mode, Place), bool> = BTreeMap::new();
    for s in all_sweeps().iter().filter(|s| s.faults().is_none()) {
        for a in s.accesses.iter().filter(|a| a.stored.is_none()) {
            let word = s.target.word(a.before, s.mode);
            let access = (s.target.name(), s.mode, a.place);
            *shown.entry(access).or_default() |= !lanes_alike(s.target, a.place, word);
        }
    }
    let hidden: BTreeSet<&str> = shown
        .iter()
        .filter(|(_, by_lane)| !**by_lane)
        .map(|((name, ..), _)| name.as_str())
        .collect();
    assert_eq!(hidden, BTreeSet::from(["MVFR1", "SYST_CVR"]));
}

/// A store that doesn't fault changes the lane that it writes, where the lane has a field that a store can change,
/// and no other lane, but of `SYST_CVR`, which every store clears whole.
#[test]
fn every_store_shows_its_lane() {
    let sweeps = all_sweeps();
    let places = sweeps.iter().filter(|s| !s.name.ends_with("-fields"));
    for s in places.filter(|s| s.faults().is_none()) {
        for a in s.accesses.iter().filter(|a| a.stored.is_some()) {
            let changed = s.after(a) ^ a.before;
            let id = format!("{} {a:x?}", s.name);
            let writable = s.target.writable() & a.place.lanes();
            if s.target.of(Kind::Zeroed) == 0 {
                assert_eq!(changed & a.place.lanes() != 0, writable != 0, "{id}");
                assert_eq!(changed & !a.place.lanes(), 0, "{id}");
            } else {
                assert!(changed != 0, "{id}");
            }
        }
    }
}

/// A field of a register, by their names.
type Named = (String, &'static str);

/// What `access` of `s` shows of each field that the board implements: whether it isn't 0 before and after, and,
/// where a store of the word changes a field that holds what it writes, whether that is ones.
fn fields_shown(s: &Sweep, access: &Access) -> Vec<(Named, [bool; 2], Option<bool>)> {
    let implemented = s.target.register.implemented(s.target.index);
    let words = [access.before, s.after(access)].map(|state| s.target.word(state, s.mode));
    let fields = s.target.register.fields.iter();
    let masks = fields.map(|f| (f, f.mask() & implemented));
    let of_field = |(f, mask): (&'static Field, u32)| {
        let values = words.map(|w| w & mask);
        let word = access.stored.filter(|_| access.place.bytes == 4);
        let changed = f.kind == Kind::Held && values[0] != values[1];
        let written = word.filter(|_| changed).map(|v| v & mask != 0);
        ((s.target.name(), f.name), values.map(|v| v != 0), written)
    };
    masks.filter(|(_, mask)| *mask != 0).map(of_field).collect()
}

/// Every field that a store can change is written with ones and with zeros by a word, from a state in which each
/// changes it; and every field is seen 0 and not 0, but CLKSOURCE, the NMI's bits, and ISRPREEMPT, which no program
/// changes or which only the debugger reads, `ICSR`'s clear bits, which read as 0, and the fields of the constants MVFR0
/// to MVFR2.
#[test]
fn every_field_is_shown() {
    let mut seen: BTreeMap<Named, BTreeSet<bool>> = BTreeMap::new();
    let mut changed: BTreeMap<Named, BTreeSet<bool>> = BTreeMap::new();
    let sweeps = all_sweeps();
    let sweeps = sweeps.iter().filter(|s| s.faults().is_none());
    let accesses = sweeps.flat_map(|s| s.accesses.iter().flat_map(|a| fields_shown(s, a)));
    for (field, values, written) in accesses {
        seen.entry(field.clone()).or_default().extend(values);
        changed.entry(field).or_default().extend(written);
    }
    let both = BTreeSet::from([false, true]);
    let one: Vec<&(String, &str)> = seen
        .iter()
        .filter(|((register, _), v)| **v != both && !register.starts_with("MVFR"))
        .map(|(k, _)| k)
        .collect();
    let names: BTreeSet<&str> = one.iter().map(|(_, name)| *name).collect();
    // [DDI0553 rB.z §D1.2.126 p.1676-1678]
    let still = [
        "CLKSOURCE",
        "ISRPREEMPT",
        "PENDNMICLR",
        "PENDNMISET",
        "PENDSTCLR",
        "PENDSVCLR",
    ];
    assert_eq!(names, BTreeSet::from(still));
    for target in Target::all() {
        let held = target
            .register
            .fields
            .iter()
            .filter(|f| f.kind == Kind::Held);
        for f in held.filter(|f| f.mask() & target.register.implemented(target.index) != 0) {
            assert_eq!(
                changed[&(target.name(), f.name)],
                both,
                "{} {}",
                target.name(),
                f.name
            );
        }
    }
}

/// `ICSR`'s set and clear bits of each exception, in stores of one word: each alone over both states, and together
/// over both, whose claims are open.
#[test]
fn icsrs_set_and_clear_bits_stand_alone_and_together() {
    let sweeps = sweeps(Need::Scb);
    let icsr = sweeps
        .iter()
        .find(|s| s.name == "icsr-fields")
        .expect("the program");
    let stores: Vec<(u32, u32)> = icsr
        .accesses
        .iter()
        .filter_map(|a| a.stored.map(|v| (a.before, v)))
        .collect();
    for (set, clear) in [(1 << 28, 1 << 27), (1 << 26, 1 << 25)] {
        for store in [
            (0, set),
            (set, clear),
            (0, clear),
            (set, 0),
            (0, set | clear),
            (set, set | clear),
        ] {
            assert!(stores.contains(&store), "{store:x?}");
        }
    }
    assert!(stores.iter().all(|(_, v)| v >> 30 == 0), "an NMI bit");
}

/// The bits of the interrupts 126 and 127, which the board doesn't have, are written with ones in each array's last
/// register, and the claims have them 0.
#[test]
fn the_bits_of_no_interrupt_are_written() {
    let sweeps = sweeps(Need::Nvic);
    for (name, bits) in [
        ("nvic_iser3", 3 << 30),
        ("nvic_icer3", 3 << 30),
        ("nvic_ispr3", 3 << 30),
        ("nvic_icpr3", 3 << 30),
        ("nvic_ipr31", 0xFFFF_0000),
    ] {
        let fields = format!("{name}-fields");
        let s = sweeps.iter().find(|s| s.name == fields).expect(name);
        assert!(
            s.accesses
                .iter()
                .any(|a| a.stored.is_some_and(|v| v & bits == bits)),
            "{name}"
        );
        assert!(
            s.accesses
                .iter()
                .all(|a| (a.before | s.after(a)) & bits == 0),
            "{name}"
        );
    }
}

// ---- the statements ----

/// A line of `rules.txt`.
#[derive(Debug)]
struct Line {
    section: String,
    label: String,
    disposition: String,
    cases: Vec<String>,
    tests: Vec<String>,
    text: String,
}

impl Line {
    /// The line of `text`.
    fn parse(text: &str) -> Self {
        let fields: Vec<&str> = text.split('|').collect();
        let [section, label, disposition, cases, tests, about] = fields[..] else {
            panic!("not 6 fields: {text}");
        };
        let names = |f: &str| -> Vec<String> {
            let names = f.split(", ").filter(|n| !n.is_empty());
            names.map(String::from).collect()
        };
        Self {
            section: section.into(),
            label: label.into(),
            disposition: disposition.into(),
            cases: names(cases),
            tests: names(tests),
            text: about.into(),
        }
    }

    /// Fails unless its fields are those of its disposition.
    fn holds(&self) {
        let (cases, tests) = (!self.cases.is_empty(), !self.tests.is_empty());
        let right = match self.disposition.as_str() {
            "cases" => cases && !tests,
            "exceptions" => tests && !cases,
            "definition" | "not-built" => !tests && !cases && !self.text.is_empty(),
            test => {
                let feature = test.strip_prefix("test ").expect(&self.label);
                assert!(FEATURES.contains(&feature), "{self:?}");
                !self.text.is_empty() && (tests || !BUILT.contains(&feature))
            }
        };
        assert!(right, "{self:?}");
    }
}

/// The lines of `rules.txt`.
fn statements() -> Vec<Line> {
    let text = text("tests/vectors/programs/rules.txt");
    let lines = text.lines().filter(|l| !l.starts_with('#'));
    lines.map(Line::parse).collect()
}

/// Every program of the plan by its group and name.
fn programs() -> BTreeMap<String, Case> {
    let all = groups().into_iter().flat_map(|g| {
        let id = move |c: Case| (format!("{g}/{}", c.name), c);
        of(g).into_iter().map(id)
    });
    all.collect()
}

/// Every statement has one line with a disposition and what that needs; the count of the sections, the rules, and the
/// information statements is the manual's, which tools/vectors/rules.py holds label by label.
#[test]
fn every_statement_has_a_disposition() {
    let lines = statements();
    lines.iter().for_each(Line::holds);
    let labels: BTreeSet<&str> = lines.iter().map(|l| l.label.as_str()).collect();
    assert_eq!(labels.len(), lines.len(), "a label twice");
    let sections: BTreeSet<&str> = lines.iter().map(|l| l.section.as_str()).collect();
    assert_eq!(sections.len(), 21);
    let rules = labels.iter().filter(|l| l.starts_with('R')).count();
    assert_eq!((rules, labels.len() - rules), (167, 78));
}

/// Each case that a line names exists and names the statement, and each statement that a program names has a line with
/// cases.
#[test]
fn the_statements_and_the_programs_name_each_other() {
    let programs = programs();
    let lines = statements();
    for l in &lines {
        for name in &l.cases {
            let program = programs
                .get(name)
                .unwrap_or_else(|| panic!("{}: no program {name}", l.label));
            assert!(
                program.shows.contains(&l.label.as_str()),
                "{name} doesn't name {}",
                l.label
            );
        }
    }
    let shown: BTreeSet<&str> = programs.values().flat_map(|c| c.shows.clone()).collect();
    let with_cases = lines.iter().filter(|l| !l.cases.is_empty());
    let labelled: BTreeSet<&str> = with_cases.map(|l| l.label.as_str()).collect();
    assert_eq!(shown, labelled);
}

/// Each test that a line names is a test of the architecture's crate.
#[test]
fn the_statements_tests_exist() {
    let files = [
        "main",
        "derived",
        "asynchronous",
        "registers",
        "interrupts",
        "systick",
        "waking",
        "limits",
        "fp",
        "fp_frame",
        "lazy",
        "reset",
        "system",
    ]
    .map(|file| {
        let dir = match file {
            "reset" | "system" => "unit",
            _ => "exceptions",
        };
        let path = format!("crates/sim-arch-armv8m/tests/{dir}/{file}.rs");
        (file, text(&path))
    });
    for l in statements() {
        for name in &l.tests {
            let (file, test) = name.split_once("::").expect(name);
            let (_, tests) = files.iter().find(|(f, _)| *f == file).expect(name);
            assert!(
                tests.contains(&format!("#[test]\nfn {test}(")),
                "{}: no test {name}",
                l.label
            );
        }
    }
}

// ---- the families ----

/// Fails unless `rows` hold every pair of levels of every two columns of `counts`.
fn holds_every_pair(rows: &[Vec<usize>], counts: &[usize]) {
    let shown: BTreeSet<Pair> = rows.iter().flat_map(|r| pairs_of(r)).collect();
    for (i, a) in counts.iter().enumerate() {
        for (j, b) in counts.iter().enumerate().skip(i + 1) {
            for (x, y) in (0..*a).flat_map(|x| (0..*b).map(move |y| (x, y))) {
                assert!(
                    shown.contains(&(i, x, j, y)),
                    "column {i} at {x}, {j} at {y}"
                );
            }
        }
    }
}

/// The rows of the due decision show every pair, and `PendSV` alone every mask in every mode; of one priority, the
/// second exception's number lies below the first's and above it, for the system's exceptions and for the interrupts.
#[test]
fn the_due_decisions_rows_show_every_pair() {
    let rows = due_rows();
    holds_every_pair(
        &rows,
        &[FIRSTS.len(), SECONDS.len(), MASKS.len(), MODES.len()],
    );
    let full = rows.iter().filter(|r| r[..2] == [0, 0]).count();
    assert_eq!(full, MASKS.len() * MODES.len());
    assert_eq!(rows.iter().collect::<BTreeSet<_>>().len(), rows.len());
    let mut ties = BTreeSet::new();
    for e in rows.iter().map(|r| exceptions(r)) {
        if let [first, second] = e[..] {
            assert_eq!(first.number < 16, second.number < 16, "of one block");
            if first.priority == second.priority && first.enabled {
                ties.insert((first.number < 16, second.number < first.number));
            }
        }
    }
    assert_eq!(ties.len(), 4);
}

/// Two masks at once stand in the due decision and in waking: PRIMASK and FAULTMASK, each with BASEPRI below, at, and
/// above the exception's priority, from Thread mode and from a handler, for `PendSV` and for an interrupt.
#[test]
fn two_masks_stand_at_once() {
    assert_eq!(two_mask_rows().len(), 24);
    let names = |group| -> BTreeSet<String> { of(group).into_iter().map(|c| c.name).collect() };
    let (due, wake) = (names("due"), names("wake"));
    let sides = ["lower", "equal", "higher"];
    let masks = ["primask", "faultmask"].map(|m| sides.map(|s| format!("{m}-basepri-{s}")));
    let modes = ["thread", "handler-lower"];
    let rows = masks
        .iter()
        .flatten()
        .flat_map(|m| modes.map(|mode| format!("{m}-{mode}")));
    for row in rows {
        for first in ["pendsv", "interrupt"] {
            assert!(
                due.contains(&format!("{first}-alone-{row}")),
                "{first} {row}"
            );
            for sleep in SLEEPS {
                let name = format!("{sleep}-{first}-{row}");
                assert!(wake.contains(&name), "{name}");
            }
        }
    }
    let shared = [MODES[0].0, MODES[1].0];
    assert_eq!((shared, TWO_MASKS.len()), (modes, 6));
}

/// Waking has every mask in every mode for both instructions, and two masks. WFI wakes where the exception would preempt
/// but for PRIMASK, also in a handler of lower priority and beside a BASEPRI that lets it pass; WFE, whose events are
/// those of an exception taken before it, wakes where no mask held that.
#[test]
fn waking_has_every_mask_in_every_mode() {
    let programs = of("wake");
    assert_eq!(
        programs.len(),
        SLEEPS.len() * (WAKE_MASKS.len() * WAKE_MODES.len() + 24)
    );
    let names: BTreeSet<&str> = programs.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names.len(), programs.len());
    let asleep = |c: &Case| matches!(c.claim, Claimed::Log(End::Sleep, ..));
    let awake = programs
        .iter()
        .filter(|c| !asleep(c))
        .map(|c| c.name.as_str());
    let expected = [
        "wfi-primask-thread",
        "wfi-primask-handler-lower",
        "wfi-pendsv-primask-basepri-lower-thread",
        "wfi-pendsv-primask-basepri-lower-handler-lower",
        "wfi-interrupt-primask-basepri-lower-thread",
        "wfi-interrupt-primask-basepri-lower-handler-lower",
        "wfe-open-thread",
        "wfe-open-handler-lower",
    ];
    assert_eq!(awake.collect::<Vec<_>>(), expected);
}

/// What changes while an exception is active: each interrupt that its handler disables; each exception that its handler
/// pends again, twice in the log; each change of priority for a system exception and for an interrupt, on both sides of
/// a pending one; and each mask that a handler sets.
#[test]
fn every_change_of_an_active_exception_has_its_program() {
    let programs = of("active");
    let names: BTreeSet<String> = programs.iter().map(|c| c.name.clone()).collect();
    let disabled = active::INTERRUPTS.map(|n| format!("disabled-{n:03}"));
    let again = active::pended_again().into_iter();
    let again = again.map(|(name, _, _)| format!("again-{name}"));
    let changes = active::PAIRS.iter().flat_map(|[(x, _), (y, _)]| {
        active::CHANGES.map(|(change, ..)| format!("{change}-{x}-{y}"))
    });
    let masks = active::MASKS
        .iter()
        .flat_map(|(mask, _)| ["pendsv", "interrupt"].map(|x| format!("mask-{mask}-{x}")));
    let all = disabled
        .into_iter()
        .chain(again)
        .chain(changes)
        .chain(masks);
    assert_eq!(names, all.collect());
    assert_eq!(names.len(), 3 + 5 + 12 + 10);
    let entries = |name: &str| {
        let c = programs.iter().find(|c| c.name == name).expect(name);
        marks(c, |n| (0x100..0x700).contains(&n))
    };
    // SysTick's exception waits for PendSV's return where PendSV is raised above it, and preempts it once it is lowered.
    assert_eq!(
        entries("raised-pendsv-systick"),
        [0x10E, 0x30E, 0x40E, 0x10F]
    );
    assert_eq!(
        entries("lowered-pendsv-systick"),
        [0x10E, 0x30E, 0x10F, 0x40E]
    );
    assert_eq!(
        entries("lowered-first-pendsv-systick"),
        [0x10E, 0x30E, 0x10F, 0x40E]
    );
    // PRIMASK, FAULTMASK, and BASEPRI behind the return and behind their end.
    let masks = |name: &str| {
        let c = programs.iter().find(|c| c.name == name).expect(name);
        let Claimed::Log(_, log, _) = &c.claim else {
            panic!("{name}: a claim of its log");
        };
        let at = log
            .iter()
            .position(|w| *w == Word::Is(2))
            .expect("the mark");
        log[at + 1..at + 4].to_vec()
    };
    let is = |values: [u32; 3]| values.map(Word::Is).to_vec();
    assert_eq!(masks("mask-primask-basepri-pendsv"), is([1, 0, 0x40]));
    assert_eq!(masks("mask-faultmask-basepri-interrupt"), is([0, 0, 0x40]));
    assert_eq!(masks("mask-faultmask-pendsv"), is([0, 0, 0]));
}

/// Every interrupt of the board has its program, whose handler is its own; between them they take every one of the 16
/// priority levels in every byte of a priority's word.
#[test]
fn every_interrupt_is_taken() {
    let programs = of("interrupts");
    assert_eq!(programs.len(), 126);
    for (n, c) in (0u32..).zip(&programs) {
        let text = c.text().expect("the plan writes it");
        assert!(text.contains(&format!("HANDLER h_irq{n}\n")), "{}", c.name);
        let Claimed::Log(End::Bkpt(0), log, None) = &c.claim else {
            panic!("{}: a claim of its log", c.name);
        };
        assert!(log.contains(&Word::Is(16 + n)), "{}", c.name);
    }
    let levels: BTreeSet<u32> = (0..126).map(priority).collect();
    assert_eq!(levels, (0..16).map(|l| l << 4).collect());
    let pairs: BTreeSet<(u32, u32)> = (0..126).map(|n| (n % 4, priority(n))).collect();
    assert_eq!(pairs.len(), 64);
}

/// Every word of the five arrays between the first and the last has the sweep's three programs without a fault.
#[test]
fn every_word_of_the_arrays_is_swept() {
    let sweeps = sweeps(Need::Nvic);
    let names: BTreeSet<&str> = sweeps.iter().map(|s| s.name.as_str()).collect();
    let words = |name: &str, count| (0..count).map(|n| format!("{name}{n}")).collect::<Vec<_>>();
    let arrays = ["nvic_iser", "nvic_icer", "nvic_ispr", "nvic_icpr"].map(|name| words(name, 4));
    let all = arrays.concat().into_iter().chain(words("nvic_ipr", 32));
    let all: Vec<String> = all.collect();
    assert_eq!(all.len(), 48);
    for (word, kind) in all
        .iter()
        .flat_map(|w| ["fields", "thread", "handler"].map(|k| (w, k)))
    {
        assert!(
            names.contains(format!("{word}-{kind}").as_str()),
            "{word} {kind}"
        );
    }
}

/// The marks of a program's log, of which `kept` takes the ones to look at.
fn marks(c: &Case, kept: impl Fn(u32) -> bool) -> Vec<u32> {
    let Claimed::Log(_, log, _) = &c.claim else {
        panic!("{}: a claim of its log", c.name);
    };
    let marks = log.iter().filter_map(|w| match w {
        Word::Is(n) => Some(*n),
        _ => None,
    });
    marks.filter(|n| kept(*n)).collect()
}

/// The marks of the program `name` of the levels, but the first and the last.
fn level_marks(name: &str) -> Vec<u32> {
    let programs = of("levels");
    assert_eq!(programs.len(), 64);
    let c = programs.iter().find(|c| c.name == name).expect(name);
    marks(c, |n| n >= 0x100)
}

/// Two exceptions pend together at each pair of the 16 levels, 256 for each kind, and in each the one of the lower
/// value runs first, of one value the lower number.
#[test]
fn every_pair_of_levels_has_its_order() {
    for (kind, lower, higher) in [("system", 0x10E, 0x10F), ("interrupt", 0x138, 0x139)] {
        for first in levels() {
            let of_pair = |second| {
                // By priority, then by number, as the marks are.
                let mut order = [(first, lower), (second, higher)];
                order.sort_unstable();
                [order[0].1, order[1].1, 0x200 + u32::from(second)]
            };
            let expected: Vec<u32> = levels().flat_map(of_pair).collect();
            assert_eq!(level_marks(&format!("{kind}-pair-{first:02x}")), expected);
        }
    }
}

/// An exception pends at each of the 16 levels under each of the 16 values of BASEPRI, 256 for each kind: it runs
/// before the mark where BASEPRI is 0 or a higher value than its priority, else behind it.
#[test]
fn every_level_meets_every_basepri() {
    for (kind, handler) in [("system", 0x10E), ("interrupt", 0x138)] {
        for level in levels() {
            let of_boost = |boost| match (boost == 0 || level < boost, 0x200 + u32::from(boost)) {
                (true, mark) => [handler, mark],
                (false, mark) => [mark, handler],
            };
            let expected: Vec<u32> = levels().flat_map(of_boost).collect();
            assert_eq!(
                level_marks(&format!("{kind}-basepri-{level:02x}")),
                expected
            );
        }
    }
}

/// The sequences three deep hold the six orders of three priorities and every tie, nested and tail-chained: three deep
/// where each exception preempts the one that pends it, and all on one frame in a chain.
#[test]
fn the_sequences_hold_every_order() {
    let all: BTreeSet<[u8; 3]> = patterns().collect();
    assert_eq!(all.len(), 27);
    let orders = all
        .iter()
        .filter(|p| p.iter().collect::<BTreeSet<_>>().len() == 3);
    assert_eq!(orders.count(), 6);
    let programs = of("deep");
    assert_eq!(programs.len(), 54);
    let entries = |name: &str| {
        let c = programs.iter().find(|c| c.name == name).expect(name);
        marks(c, |n| (0x100..0x400).contains(&n) || n >> 16 == 0x2001)
    };
    let frames = [0x2001_CFE0, 0x2001_CFC0, 0x2001_CFA0];
    let deep = [
        0x138, frames[0], 0x10F, frames[1], 0x10E, frames[2], 0x30F, 0x338,
    ];
    assert_eq!(entries("nested-c0-80-40"), deep);
    let chain = [
        0x138, frames[0], 0x338, 0x10F, frames[0], 0x30F, 0x10E, frames[0],
    ];
    assert_eq!(entries("nested-40-80-c0"), chain);
    let tail = [0x10E, frames[0], 0x10F, frames[0], 0x138, frames[0]];
    assert_eq!(entries("tail-80-80-80"), tail);
}

/// `SysTick` runs at each reload with its exception, without it, and with it masked, and stands with ENABLE 0.
#[test]
fn the_timer_runs_at_every_reload() {
    let names: BTreeSet<String> = of("ticks").into_iter().map(|c| c.name).collect();
    let kinds = ["exceptions", "flags", "masked"];
    let running = RELOADS
        .iter()
        .flat_map(|(r, _)| kinds.map(|k| format!("{k}-{r:x}")));
    let standing = ["off-1", "off-tickint-1"].map(String::from);
    assert_eq!(names, running.chain(standing).collect());
    let reloads: Vec<u32> = RELOADS.iter().map(|(r, _)| *r).collect();
    assert!([1, 2, 3].iter().all(|r| reloads.contains(r)));
    assert!(reloads.iter().any(|r| *r > 0xFFFF), "the third byte");
}

// ---- the claims, the files, and the shared file ----

/// How many words of the log that `c` claims are `word`.
fn count(c: &Case, word: Word) -> usize {
    match &c.claim {
        Claimed::Log(_, log, _) => log.iter().filter(|w| **w == word).count(),
        _ => 0,
    }
}

/// A claim leaves a word open where the manual does alone: what a narrow access of a word-only register loads and
/// leaves, and what a set and a clear bit of `ICSR` leave together. A fault has the address of its instruction.
#[test]
fn a_claim_is_open_where_the_manual_is_alone() {
    let word_only = |s: &Sweep| {
        !s.target.name().starts_with("SHPR") && !s.target.name().starts_with("NVIC_IPR")
    };
    let sweeps = all_sweeps();
    let groups = ["sweep-scb", "sweep-nvic", "sweep-systick", "sweep-fp"];
    let cases: BTreeMap<(Need, String), Case> = [Need::Scb, Need::Nvic, Need::Systick, Need::Fp]
        .into_iter()
        .zip(groups)
        .flat_map(|(block, g)| of(g).into_iter().map(move |c| ((block, c.name.clone()), c)))
        .collect();
    let mut all = 0;
    for s in &sweeps {
        let faults = s.faults().is_some();
        let open = |a: &Access| {
            let both = |v: u32| {
                [28, 26]
                    .iter()
                    .any(|bit| v >> bit & 1 & (v >> (bit - 1)) != 0)
            };
            match a.stored {
                _ if faults => 0,
                None if a.place.bytes < 4 && word_only(s) => 2,
                Some(_) if a.place.bytes < 4 && word_only(s) => 1,
                Some(v) if s.name == "icsr-fields" => usize::from(both(v)),
                _ => 0,
            }
        };
        let c = &cases[&(s.target.register.block, s.name.clone())];
        let expected: usize = s.accesses.iter().map(open).sum();
        assert_eq!(count(c, Word::Open), expected, "{}", s.name);
        let addresses = if faults { s.accesses.len() } else { 0 };
        assert_eq!(count(c, Word::Code), addresses, "{}", s.name);
        all += expected;
    }
    assert!(all > 0);
    for group in [
        "due",
        "wake",
        "interrupts",
        "levels",
        "deep",
        "ticks",
        "active",
    ] {
        for c in of(group) {
            let open = count(&c, Word::Open) + count(&c, Word::Code);
            assert_eq!(
                (open, matches!(c.claim, Claimed::Log(..))),
                (0, true),
                "{}",
                c.name
            );
        }
    }
}

/// The address of an instruction is even and in the code window.
#[test]
fn an_address_outside_the_code_is_no_instructions() {
    assert!(Word::Code.holds(0x2000_0242));
    for word in [0x2000_0243, 0x1FFF_FFFE, 0x2001_8002, 0x1111_1110] {
        assert!(!Word::Code.holds(word), "{word:#x}");
    }
}

/// The outcome of its text, of a program with a table alone.
fn outcome(text: &str) -> Outcome {
    let table = [0x2001_D000_u32, 0x2000_0239];
    let image: Vec<u8> = table.iter().flat_map(|w| w.to_le_bytes()).collect();
    let start = start(&image).expect("the image has a table");
    Outcome::parse(text, &start).expect("the fields parse")
}

/// A claim of the end alone, and one of nothing, against an outcome that holds each and one that doesn't.
#[test]
fn a_claim_of_the_end_alone_leaves_the_rest_open() {
    let end = Claimed::End(End::Bkpt(0));
    assert_eq!(
        end.check(&outcome("bkpt 0|r1=5|CFSR=8200 BFAR=e000ed04")),
        Ok(())
    );
    assert_eq!(
        end.check(&outcome("sleep||")),
        Err("the end sleep, not bkpt 0".into())
    );
    assert_eq!(Claimed::Open.check(&outcome("lockup||")), Ok(()));
    let faults = |bfar| {
        let faults = super::claim::Faults { cfsr: 0x8200, bfar };
        Claimed::log(Vec::new(), Some(faults))
    };
    let at_icsr = outcome("bkpt 0||CFSR=8200 BFAR=e000ed04");
    assert_eq!(faults(None).check(&at_icsr), Ok(()));
    assert_eq!(faults(Some(0xE000_ED04)).check(&at_icsr), Ok(()));
    let wrong = faults(Some(0xE000_ED05)).check(&at_icsr);
    assert_eq!(wrong, Err("BFAR e000ed04, not e000ed05".into()));
    let none = faults(None).check(&outcome("bkpt 0||"));
    assert_eq!(none, Err("CFSR 0, not 8200".into()));
}

/// `inputs` writes the plan's programs, and a file that isn't the plan's text is refused; `expect` needs the file of
/// the accesses that they include, and `inputs` a directory that it can write.
#[test]
fn a_generated_file_is_the_plans_text() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/sim-vectors-tests")
        .join(format!("{}-generated", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let run = |command: &str| {
        let args = [command, "--group", "unprivileged", "--root"].map(String::from);
        let args = [args.to_vec(), vec![root.display().to_string()]].concat();
        let mut out = Vec::new();
        super::cli::dispatch(&args, &mut out).map(|_| String::from_utf8(out).expect("utf-8"))
    };
    assert_eq!(
        run("inputs"),
        Ok("inputs unprivileged: 2 programs\n".into())
    );
    let path = root.join("inputs/unprivileged/thread.s");
    let written = std::fs::read_to_string(&path).expect("the program is there");
    assert_eq!(Some(written.as_str()), of("unprivileged")[0].text());
    let other = written.replace("cpsid i\n", "cpsid f\n");
    std::fs::write(&path, other).expect("the file is written");
    let refused = super::cli::inputs(&root, "unprivileged");
    assert_eq!(
        refused,
        Err("unprivileged/thread: not the plan's text".into())
    );
    std::fs::create_dir_all(root.join("results")).expect("the directory is created");
    for file in ["common.inc", "link.ld", "results/unprivileged.txt"] {
        let committed = text(&format!("tests/vectors/programs/{file}"));
        std::fs::write(root.join(file), committed).expect("the file is written");
    }
    let missing = run("expect").expect_err("no accesses.inc");
    assert!(missing.contains("accesses.inc: "), "{missing}");
    std::fs::remove_dir_all(root.join("inputs")).expect("the inputs are removed");
    std::fs::write(root.join("inputs"), "").expect("the file is written");
    let blocked = run("inputs").expect_err("a file is in the way");
    assert!(blocked.contains("thread.s: "), "{blocked}");
}

/// The tests of the expected outcomes, one per group, are of every group of the plan.
#[test]
fn every_group_has_its_test_of_the_expected_outcomes() {
    let source = include_str!("tests.rs");
    let (_, list) = source
        .split_once("test_each!(check_expected; [")
        .expect("the tests are there");
    let (list, _) = list.split_once("]);").expect("the list ends");
    let tested: Vec<&str> = list.split('"').skip(1).step_by(2).collect();
    assert_eq!(tested, groups());
}

/// The instructions of the macro `name` of `accesses.inc`.
fn body(name: &str) -> Vec<String> {
    let text = text("tests/vectors/programs/accesses.inc");
    let head = |l: &&str| l.split_whitespace().take(2).eq([".macro", name]);
    let lines = text.lines().map(str::trim).skip_while(|l| !head(l)).skip(1);
    lines
        .take_while(|l| *l != ".endm")
        .map(String::from)
        .collect()
}

/// Each macro that stores to a built register ends in the barriers, and each access is one instruction of 4 bytes,
/// which `STEP_OVER` leaves by 4; none has a literal pool.
#[test]
fn the_accesses_hold_the_barriers() {
    for name in ["WRITE", "WRITE_UNPRIVILEGED", "STM_TWO", "STRD_TWO"] {
        let body = body(name);
        assert_eq!(body[body.len() - 2..], ["dsb", "isb"], "{name}");
    }
    assert!(body("STEP_OVER").contains(&"add r2, r2, #4".to_owned()));
    let text = text("tests/vectors/programs/accesses.inc");
    assert!(text.lines().all(|l| !l.contains(", =")), "a literal");
    assert!(text.contains("\n    .include \"common.inc\"\n"));
}

/// The rules of the lines of `accesses.inc`: a program that keeps them, and lines that don't.
#[test]
fn the_rules_know_the_accesses() {
    let program = |line: &str| format!(".include \"accesses.inc\"\nPROGRAM\n{line}\nEND 0\n");
    for (line, needs) in [
        ("READ ldrb.w, SHPR3, 3", &[Need::Scb][..]),
        ("WRITE strh.w, NVIC_IPR31, 1, 0xFFFFFFFF", &[Need::Nvic]),
        ("READ_UNPRIVILEGED ldrsbt, ICSR, 3", &[Need::Scb]),
        ("WRITE_UNPRIVILEGED strbt, ICSR, 0, 0xFF", &[Need::Scb]),
        ("LDM_TWO SHPR1\nLDRD_TWO SHPR2", &[Need::Scb]),
        (
            "STM_TWO SHPR1, 1, 0xF0000000\nSTRD_TWO SHPR2, 1, 2",
            &[Need::Scb],
        ),
        (
            "NONZERO SYST_CVR\nWRITE str.w, SYST_RVR, 0, 5",
            &[Need::Systick],
        ),
        ("WRAP\nSTOP_TIMER", &[Need::Scb, Need::Systick]),
        (
            "WRITE strb.w, SYST_CSR, 1, 0\nSTOP_TIMER",
            &[Need::Scb, Need::Systick],
        ),
    ] {
        let facts = check(&program(line)).expect(line);
        assert_eq!(facts.needs, needs.iter().copied().collect(), "{line}");
    }
    for (line, why) in [
        ("READ ldr, SHPR3, 0", "isn't One"),
        ("READ ldr.w, CFSR, 0", "isn't Built"),
        ("READ ldr.w, SHPR3, 4", "isn't One"),
        ("WRITE ldr.w, SHPR3, 0, 1", "isn't One"),
        ("WRITE str.w, SHPR3, 0, 1 << 4", "isn't Stored"),
        ("LDM_TWO SHPR3", "isn't One"),
        ("WRITE str.w, ICSR, 0, 0x80000000", "an NMI bit"),
        ("WRITE strh.w, ICSR, 2, 0x4000", "an NMI bit"),
        ("WRITE_UNPRIVILEGED strbt, ICSR, 3, 0x80", "an NMI bit"),
        ("WRITE strb.w, SYST_CSR, 0, 1\nSTOP_TIMER", "CLKSOURCE 0"),
        ("WRITE str.w, SYST_CSR, 0, 5", "STOP_TIMER doesn't stop"),
        ("WRAP", "STOP_TIMER doesn't stop"),
        ("HOLD_COUNT", "STOP_TIMER doesn't stop"),
    ] {
        let e = check(&program(line)).expect_err(line);
        assert!(e.contains(why), "{line}: {e}");
    }
}
