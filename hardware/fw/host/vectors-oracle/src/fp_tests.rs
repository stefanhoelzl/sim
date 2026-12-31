//! The oracle's runs of FP cases against a fake runner: the FP part of each record it is given, the FP registers of each
//! run it records, the bytes under SP that a frame with an FP context covers, and the largest batch.

use super::*;
use crate::board::{Batch, Got, Owned, Seen, Step};
use crate::debug::{AIRCR, DBGMCU_IDCODE, DCRDR, DCRSR, DEMCR, DHCSR, FLASH_OPTR, reg};
use sim_vectors_format::{Fp, FpEnd, layout};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;
use vectors_protocol::{
    FP, FP_WORDS, Fault, Out, Record, Status, Values, end_final, fp_at, fp_of, header, map, msg,
    write_final, write_fp, write_other,
};

/// What the model gives a run: its values changed by index, or another end with its fault, and the FP registers it
/// leaves, which the runner records or, where none, doesn't.
struct End {
    changes: Result<Vec<(usize, u32)>, Other>,
    fp: Option<FpEnd>,
}

/// An end but a completion: its status, and its fault where the status has one.
type Other = (Status, Option<Fault>);

type Model = fn(&Record, Option<Fp>, Mode) -> End;

/// A core that halts, resets, and steps at once, and the runner's side of the protocol. The debugger's other registers
/// read 0.
struct Fake {
    model: Model,
    mem: BTreeMap<u32, u8>,
    halted: bool,
    /// Reads of `DHCSR` that show the reset.
    reset: u32,
    dcrdr: u32,
    pc: u32,
    /// The record of a halting batch under way, and whether it was stepped.
    at: u32,
    stepped: bool,
    out: Vec<u32>,
    /// The records of each batch, and the mechanism of each run.
    batches: Vec<u32>,
    modes: Vec<Mode>,
    /// The accesses so far, the one that fails (0: none), and the address it failed at.
    ops: usize,
    fail_at: usize,
    failed: Option<u32>,
    wrong: Option<Wrong>,
}

/// What the runner does wrong in a batch.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wrong {
    /// It stops with its error in the header.
    Stops,
    /// It gives a word that is no record's.
    NoRecord,
    /// It gives a record past the batch's.
    PastTheBatch,
    /// It gives the FP registers of a run alone.
    NoRun,
    /// It never ends, `DHCSR` showing these bits.
    Hangs(u32),
}

type Failed = Box<dyn std::error::Error + Send + Sync>;

impl Fake {
    fn new(model: Model) -> Self {
        Self {
            model,
            mem: BTreeMap::new(),
            halted: false,
            reset: 0,
            dcrdr: 0,
            pc: 0,
            at: 0,
            stepped: false,
            out: Vec::new(),
            batches: Vec::new(),
            modes: Vec::new(),
            ops: 0,
            fail_at: 0,
            failed: None,
            wrong: None,
        }
    }

    /// Counts an access at `a`; the one at `fail_at` fails.
    fn access(&mut self, a: u32) -> Result<(), Failed> {
        self.ops += 1;
        if self.ops == self.fail_at {
            self.failed = Some(a);
            return Err("the port failed".into());
        }
        Ok(())
    }

    fn word(&self, a: u32) -> u32 {
        let byte = |n| self.mem.get(&(a + n)).copied().unwrap_or(0);
        u32::from_le_bytes([0, 1, 2, 3].map(byte))
    }

    fn words<const N: usize>(&self, a: u32) -> [u32; N] {
        let mut at = (a..).step_by(4);
        std::array::from_fn(|_| self.word(at.next().expect("an address")))
    }

    fn header(&self, word: u32) -> u32 {
        self.word(map::BATCH + 4 * word)
    }

    fn put(&mut self, a: u32, v: u32) {
        self.mem.extend((a..).zip(v.to_le_bytes()));
    }

    fn mode(&self) -> Mode {
        Mode::of(self.header(header::MODE)).expect("a mode")
    }

    fn record(&self, i: u32) -> Record {
        let words = self.words(map::INPUTS + i * vectors_protocol::RECORD_BYTES);
        Record::from_words(&words).expect("a record")
    }

    /// Runs the record `i` by the model and appends its outcome.
    fn run(&mut self, i: u32) {
        let (r, mode) = (self.record(i), self.mode());
        let part = self.header(header::MODE) & FP != 0;
        let fp = part.then(|| fp_of(&self.words::<FP_WORDS>(fp_at(i))));
        let end = (self.model)(&r, fp, mode);
        self.modes.push(mode);
        let mut words = vec![0; 256];
        let mut o = Out::new(&mut words, 0);
        match end.changes {
            _ if self.wrong == Some(Wrong::NoRun) => {}
            Ok(changes) => {
                let before = Values::of(&r);
                let mut after = before;
                for (n, v) in changes {
                    after.0[n] = v;
                }
                let sp = if r.control & 2 == 0 { r.msp } else { r.psp };
                let at = write_final(&mut o, (i, 0), sp - 0x68, &before, &after);
                end_final(&mut o, at.expect("it fits"), 0);
            }
            Err((status, f)) => {
                write_other(&mut o, (i, 0), status, f.as_ref()).expect("it fits");
            }
        }
        if let Some(after) = end.fp {
            let before = fp.map_or(after, FpEnd::from);
            write_fp(&mut o, i, &before, &after).expect("it fits");
        }
        let n = o.len();
        self.out.extend_from_slice(&words[..n]);
    }

    /// Starts the batch, or ends it: halted at the next record's BKPT, or done.
    fn next(&mut self) {
        let n = self.header(header::N);
        self.halted = true;
        if self.mode() == Mode::Halting && self.at < n {
            self.dcrdr = msg::make(msg::CASE, self.at);
            return;
        }
        match self.wrong {
            Some(Wrong::Stops) => {
                self.put(map::BATCH + 4 * header::CMD, msg::ERROR << 20 | 0x103);
                return;
            }
            Some(Wrong::NoRecord) => self.out[0] = 0,
            Some(Wrong::PastTheBatch) => self.out[0] += n,
            Some(Wrong::Hangs(_)) => return,
            Some(Wrong::NoRun) | None => {}
        }
        let words = u32::try_from(self.out.len()).expect("a small count");
        for (a, w) in (map::OUT..).step_by(4).zip(std::mem::take(&mut self.out)) {
            self.put(a, w);
        }
        self.put(map::BATCH + 4 * header::OUT_WORDS, words);
        self.put(map::BATCH + 4 * header::CMD, header::DONE);
        self.dcrdr = msg::make(msg::DONE, words);
    }

    /// The core runs on: from the reset to the ready runner, a new batch, or the collect of a stepped run.
    fn resume(&mut self) {
        if self.pc == image().reset_entry {
            (self.halted, self.pc) = (true, 0);
            self.dcrdr = msg::make(msg::READY, 0);
        } else if self.header(header::CMD) == header::START {
            self.put(map::BATCH + 4 * header::CMD, header::RUNNING);
            self.batches.push(self.header(header::N));
            self.at = 0;
            if self.mode() != Mode::Halting {
                (0..self.header(header::N)).for_each(|i| self.run(i));
            }
            self.next();
        } else if std::mem::take(&mut self.stepped) {
            self.run(self.at);
            self.at += 1;
            self.next();
        }
    }
}

impl Target for Fake {
    type Error = Failed;

    fn khz(&self) -> u32 {
        24_000
    }

    fn dpidr(&mut self) -> Result<u32, Failed> {
        Ok(0)
    }

    fn flash_elf(&mut self, _: &Path) -> Result<(), Failed> {
        Err("no flash".into())
    }

    fn flash_data(&mut self, _: u32, _: &[u8]) -> Result<Duration, Failed> {
        Err("no flash".into())
    }

    fn reset(&mut self) -> Result<(), Failed> {
        Err("no reset".into())
    }

    fn run(&mut self) -> Result<(), Failed> {
        Err("no run".into())
    }

    fn halt(&mut self) -> Result<(), Failed> {
        Err("no halt".into())
    }

    fn step(&mut self) -> Result<(), Failed> {
        Err("no step".into())
    }

    fn pc(&mut self) -> Result<u32, Failed> {
        Err("no pc".into())
    }

    fn read_u32(&mut self, a: u32) -> Result<u32, Failed> {
        let mut b = [0; 4];
        self.read(a, &mut b)?;
        Ok(u32::from_le_bytes(b))
    }

    fn write(&mut self, a: u32, data: &[u8]) -> Result<(), Failed> {
        // The reset may cut its own write.
        if a == AIRCR {
            (self.reset, self.halted) = (1, true);
        }
        self.access(a)?;
        let v = data.first_chunk().map_or(0, |b| u32::from_le_bytes(*b));
        match a {
            DHCSR if v & 0b110 == 0b100 => self.stepped = true,
            DHCSR if v & 0b10 != 0 => self.halted = true,
            DHCSR => self.resume(),
            DCRDR => self.dcrdr = v,
            DCRSR if v == 1 << 16 | reg::PC => self.pc = self.dcrdr,
            DCRSR if v == reg::SP => self.dcrdr = self.record(self.at).msp,
            DCRSR if v >> 16 == 0 => self.dcrdr = 0,
            DCRSR | DEMCR | AIRCR => {}
            _ => self.mem.extend((a..).zip(data.iter().copied())),
        }
        Ok(())
    }

    fn read(&mut self, a: u32, data: &mut [u8]) -> Result<(), Failed> {
        self.access(a)?;
        for (at, chunk) in (a..).step_by(4).zip(data.chunks_mut(4)) {
            let v = match at {
                DHCSR => {
                    let reset = std::mem::take(&mut self.reset);
                    let hangs = match self.wrong {
                        Some(Wrong::Hangs(shows)) => shows,
                        _ => 0,
                    };
                    hangs | reset << 25 | 1 << 16 | u32::from(self.halted) << 17
                }
                DCRDR => self.dcrdr,
                FLASH_OPTR => 0x1BEF_F8AA,
                DBGMCU_IDCODE => 0x2001_6482,
                _ => self.word(at),
            };
            chunk.copy_from_slice(&v.to_le_bytes()[..chunk.len()]);
        }
        Ok(())
    }
}

fn image() -> Image {
    Image {
        segments: vec![],
        reset_entry: 0x2003_0500,
        thread_entry: 0x2003_0600,
        launch: 0x2003_0200,
        scratch_top: 0x2003_0300,
    }
}

/// The inputs of an FP class: a line each of the keys after the instruction.
fn inputs(lines: &[&str]) -> InputFile {
    let mut text = String::from("I|TEST|armv8m.main+dsp+fp\n");
    for (n, line) in lines.iter().enumerate() {
        let (insn, keys) = line.split_once(',').expect("an instruction and its keys");
        let state = "r15=20008000,xpsr=1000000";
        let _ = writeln!(text, "enc=T1,i={n:03},insn={insn},{state},{keys}");
    }
    InputFile::parse(&text).expect("the inputs parse")
}

/// The results' text of `i` on `fake`, each run twice.
fn recorded(i: &InputFile, fake: &mut Fake) -> Result<String, Error> {
    let mut board = Board::open(fake, image())?;
    let request = Request {
        inputs: i,
        old: None,
        all: true,
        verify: true,
    };
    let (results, _) = board.record(&request)?;
    let text = results.to_text(i).expect("the results render");
    let lines = text.lines().skip(1);
    // Without the ids and the hashes.
    let lines: Vec<&str> = lines
        .map(|l| l.splitn(3, '|').nth(2).expect("a line's outcomes"))
        .collect();
    Ok(lines.join("\n"))
}

/// The pc of the next instruction, 4 on.
fn moved_on(r: &Record) -> (usize, u32) {
    (15, r.regs[15] + 4)
}

/// S2 takes S0, and a new context FPSCR of FPDSCR; with CP10 off, NOCP.
fn vmov(r: &Record, fp: Option<Fp>, _: Mode) -> End {
    let fp = fp.expect("an FP part");
    let mut end = FpEnd::from(fp);
    if fp.cp10 == 0 {
        let fault = Fault {
            ipsr: 6,
            cfsr: 1 << 19,
            pc: r.regs[15],
            ..Fault::default()
        };
        return End {
            changes: Err((Status::Exception, Some(fault))),
            fp: Some(end),
        };
    }
    if fp.fpca == 0 {
        (end.fpscr, end.fpca) = (fp.fpdscr, 1);
    }
    end.s[2] = fp.s[0];
    End {
        changes: Ok(vec![moved_on(r)]),
        fp: Some(end),
    }
}

/// Each case reaches the runner with its FP state on both mechanisms, unmasked and masked, and its outcome names the FP
/// registers the run left, also behind an exception.
#[test]
fn an_fp_case_s_outcome_has_the_fp_registers_it_left() {
    let i = inputs(&[
        "eeb0 1a40,s0=7",
        "eeb0 1a40,primask=1,s0=7,fpscr=10,fpdscr=2000000,cp10=1,fpca=0",
        "eeb0 1a40,s0=7,cp10=0",
    ]);
    let mut fake = Fake::new(vmov);
    let text = recorded(&i, &mut fake).expect("the record");
    let context = "s2=7 fpscr=2000000 fpca=1";
    assert_eq!(text, format!("s2=7|-\n{context}|{context}\n!no_cp|-"));
    let count = |mode| fake.modes.iter().filter(|&&m| m == mode).count();
    assert_eq!((count(Mode::Monitor), count(Mode::Halting)), (3, 5));
}

/// A batch of FP cases has at most as many as their outcomes fit, one of integer cases more, without the FP option.
#[test]
fn a_batch_of_fp_cases_is_no_larger_than_its_outcomes_fit() {
    let input = &inputs(&["eeb0 1a40,s0=7"]).inputs[0];
    let n = vectors_protocol::FP_MAX_INPUTS + 1;
    let records = vec![record_of(input, (0, 0)); n];
    let parts = vec![input.state.fp.expect("an FP state"); n];
    let mut fake = Fake::new(vmov);
    let mut board = Board::open(&mut fake, image()).expect("the board opens");
    let got = board.batch_of(&Batch {
        records: &records,
        parts: &parts,
        steps: &vec![Step::default(); n],
        mode: Mode::Monitor,
        options: 0,
    });
    let got = got.expect("the batches run");
    let with_fp = |g: &Got| matches!(g, Got::Run(Owned::Fp(run, end), _) if matches!(**run, Owned::Final { .. }) && end.s[2] == 7);
    assert!(got.len() == n && got.iter().all(with_fp));
    assert_eq!(fake.batches, [160, 1]);
    let mut fake = Fake::new(|r, fp, _| End {
        changes: Ok(vec![moved_on(r), (0, u32::from(fp.is_some()))]),
        fp: None,
    });
    let mut board = Board::open(&mut fake, image()).expect("the board opens");
    let steps = vec![Step::default(); n];
    let got = board.batch(&records, Mode::Monitor, 0, &steps);
    let plain = |g: &Got| matches!(g, Got::Run(Owned::Final { values, .. }, _) if values[0] == 0);
    assert!(got.expect("the batch runs").iter().all(plain));
    assert_eq!(fake.batches, [161]);
}

/// Behind the largest batch a record keeps its own part and its own step: the last of 161 is the one whose S0 is 160,
/// and the one on the careful path, on which the host reads the 0x6C bytes under SP, here the stack's top, the highest.
#[test]
fn a_record_behind_a_batch_keeps_its_part_and_its_step() {
    let input = &inputs(&["eeb0 1a40,s0=7"]).inputs[0];
    let last = vectors_protocol::FP_MAX_INPUTS;
    let mut record = record_of(input, (0, 0));
    record.msp = layout::STACK_TOP;
    let part = |n: usize| {
        let mut fp = input.state.fp.expect("an FP state");
        fp.s[0] = u32::try_from(n).expect("small");
        fp
    };
    let step = |n| Step {
        careful: n == last,
        ..Step::default()
    };
    let low = layout::STACK_TOP - 0x6C;
    let mut fake = Fake::new(vmov);
    let bytes: Vec<u8> = (1..=0x6C).collect();
    fake.mem.extend((low..).zip(bytes.iter().copied()));
    let mut board = Board::open(&mut fake, image()).expect("the board opens");
    let got = board.batch_of(&Batch {
        records: &vec![record; last + 1],
        parts: &(0..=last).map(part).collect::<Vec<Fp>>(),
        steps: &(0..=last).map(step).collect::<Vec<Step>>(),
        mode: Mode::Halting,
        options: 0,
    });
    let got = got.expect("the batches run");
    assert_eq!(got.len(), last + 1);
    for (n, g) in got.iter().enumerate() {
        let Got::Run(Owned::Fp(_, end), seen) = g else {
            panic!("{g:?}")
        };
        assert_eq!(end.s[2], part(n).s[0]);
        let frame = (n == last).then(|| (low, bytes.clone()));
        assert_eq!(seen.frame, frame, "record {n}");
    }
}

/// A batch's options reach the runner's mode word, beside its mode.
#[test]
fn a_batch_s_options_reach_the_runner() {
    let input = &inputs(&["eeb0 1a40,s0=7"]).inputs[0];
    let mut fake = Fake::new(|r, _, _| End {
        changes: Ok(vec![moved_on(r)]),
        fp: None,
    });
    let mut board = Board::open(&mut fake, image()).expect("the board opens");
    let records = [record_of(input, (0, 0))];
    board
        .batch(
            &records,
            Mode::Monitor,
            BKPT_IN_HARDFAULT,
            &[Step::default()],
        )
        .expect("the batch runs");
    let expected = Mode::Monitor as u32 | BKPT_IN_HARDFAULT;
    assert_eq!(fake.header(header::MODE), expected);
}

/// An FP case that locks the core up has its outcome without FP registers, which no handler could record.
#[test]
fn a_lockup_of_an_fp_case_is_its_outcome() {
    let i = inputs(&["eeb0 1a40,s0=7"]);
    let lockup = Owned::Lockup(Fault::default());
    let got = crate::board::outcome(&i.inputs[0], (0, 0), &lockup, &Seen::default());
    assert_eq!(got, Ok(Outcome::Exception(Exception::Lockup)));
}

/// An FP store near SP goes to the careful path, whose bytes under SP the host reads: those that the basic part of the
/// collect's frame covers, 0x68 bytes under SP, are the store's.
#[test]
fn the_careful_path_reads_the_bytes_of_an_fp_frame() {
    let i = inputs(&["ed0d 0a1a,s0=44332211"]);
    let at = layout::STACK + 0x840 - 0x68;
    let mut fake = Fake::new(|r, fp, _| End {
        changes: Ok(vec![moved_on(r)]),
        fp: fp.map(FpEnd::from),
    });
    fake.put(at, 0x4433_2211);
    let text = recorded(&i, &mut fake).expect("the record");
    assert_eq!(text, format!("w={at:x}:11223344|-"));
    assert_eq!(fake.modes, [Mode::Halting; 2]);
}

/// A run of an FP case without its FP registers' record fails with its id, and FP registers of an integer case's run fail
/// the batch.
#[test]
fn fp_registers_belong_to_an_fp_case_s_run() {
    let i = inputs(&["eeb0 1a40,s0=7"]);
    let mut fake = Fake::new(|r, _, _| End {
        changes: Ok(vec![moved_on(r)]),
        fp: None,
    });
    let error = recorded(&i, &mut fake).expect_err("no FP registers");
    assert!(
        matches!(&error, Error::Case(id, why) if id == "T1 000" && why.contains("without its FP")),
        "{error}"
    );
    let mut integer = i;
    integer.inputs[0].state.fp = None;
    let mut fake = Fake::new(|r, _, _| End {
        changes: Ok(vec![moved_on(r)]),
        fp: Some(FpEnd::from(sim_vectors_format::FP_DEFAULT)),
    });
    let error = recorded(&integer, &mut fake).expect_err("FP registers of no FP case");
    assert!(
        matches!(&error, Error::Board(why) if why.contains("FP registers")),
        "{error}"
    );
}

/// The self-test's FP cases parse, each with an outcome, and a board that does nothing fails those that change something
/// and those that raise.
#[test]
fn the_fp_selftest_reports_the_cases_that_differ() {
    let mut fake = Fake::new(|r, fp, _| End {
        changes: Ok(vec![(15, r.regs[15] + r.size)]),
        fp: fp.map(FpEnd::from),
    });
    let mut board = Board::open(&mut fake, image()).expect("the board opens");
    let wrong = selftest_fp(&mut board).expect("the self-test runs");
    let expected = SELFTEST_FP_EXPECTED.lines().skip(1);
    let unchanged = expected.clone().filter(|l| l.ends_with('|')).count();
    assert_ne!(unchanged, 0);
    // The BKPT inside the HardFault handler, which doesn't lock this core up, too.
    assert_eq!(wrong.len(), expected.count() - unchanged + 1, "{wrong:?}");
}

/// A port error at every eighth access of a record of FP cases from its access `first`, 1 to 8, fails it, but where the
/// reset lets the access fail: its `AIRCR` write, which it may cut, and the polls of `DHCSR` that wait for it.
fn a_port_error_fails_the_record(first: usize) {
    let i = inputs(&["eeb0 1a40,s0=7", "ed0d 0a1a,s0=44332211"]);
    let run = |fail_at| {
        let mut fake = Fake::new(vmov);
        fake.fail_at = fail_at;
        let r = recorded(&i, &mut fake);
        (r, fake.ops, fake.failed)
    };
    let (baseline, accesses, _) = run(0);
    assert!(baseline.is_ok(), "{baseline:?}");
    for k in (first..=accesses).step_by(8) {
        match run(k) {
            (Err(Error::Port(e)), ..) => assert_eq!(e, "the port failed"),
            (other, _, failed) => {
                assert!(
                    matches!(failed, Some(AIRCR | DHCSR)),
                    "access {k} at {failed:#x?}: {other:?}"
                );
            }
        }
    }
}

mod a_port_error_in_a_run_of_fp_cases {
    use super::a_port_error_fails_the_record;

    sim_test_support::test_each!(a_port_error_fails_the_record; [first = 1, second = 2, third = 3, fourth = 4, fifth = 5, sixth = 6, seventh = 7, eighth = 8]);
}

/// The host's port fails while it polls a batch of FP cases that never ends, or while it reads what stopped the runner:
/// the record fails with the port's error.
#[test]
fn a_port_error_behind_a_wrong_answer_fails_the_record() {
    let i = inputs(&["eeb0 1a40,s0=7"]);
    let run = |wrong, fail_at| {
        let mut fake = Fake::new(vmov);
        (fake.wrong, fake.fail_at) = (Some(wrong), fail_at);
        let error = recorded(&i, &mut fake).expect_err("the record fails");
        (error, fake.ops)
    };
    let failed = Error::Port("the port failed".into());
    // The read of the runner's error is the last access; a batch that hangs is polled there.
    let (_, last) = run(Wrong::Stops, 0);
    assert_eq!(run(Wrong::Stops, last).0, failed);
    assert_eq!(run(Wrong::Hangs(0), last).0, failed);
}

/// The runs of a batch that end without FP registers are their own.
#[test]
fn a_run_that_ends_otherwise_has_no_fp_registers() {
    let input = &inputs(&["eeb0 1a40,s0=7"]).inputs[0];
    let batch = |model| {
        let mut fake = Fake::new(model);
        let mut board = Board::open(&mut fake, image()).expect("the board opens");
        board.batch_of(&Batch {
            records: &[record_of(input, (0, 0))],
            parts: &[input.state.fp.expect("an FP state")],
            steps: &[Step::default()],
            mode: Mode::Monitor,
            options: 0,
        })
    };
    let lockup = batch(|_, _, _| End {
        changes: Err((Status::Lockup, Some(Fault::default()))),
        fp: None,
    });
    assert!(matches!(
        lockup.expect("the batch runs")[..],
        [Got::Run(Owned::Lockup(_), _)]
    ));
    let bkpt = batch(|_, _, _| End {
        changes: Err((Status::Bkpt, None)),
        fp: None,
    });
    assert!(matches!(
        bkpt.expect("the batch runs")[..],
        [Got::Run(Owned::Bkpt, _)]
    ));
    let redo = batch(|_, _, _| End {
        changes: Err((Status::Redo, None)),
        fp: None,
    });
    assert!(matches!(
        redo.expect("the batch runs")[..],
        [Got::Run(Owned::Redo, _)]
    ));
}

/// A runner that answers wrong fails a batch of FP cases with what it answered, and so do FP registers with no run before
/// them.
#[test]
fn a_wrong_answer_to_fp_cases_fails_the_record() {
    let i = inputs(&["eeb0 1a40,s0=7"]);
    for (wrong, says) in [
        (Wrong::Stops, "runner error 0x5af00103"),
        (Wrong::NoRecord, "outcome records"),
        (
            Wrong::PastTheBatch,
            "an outcome record of record 1 in a batch of 1",
        ),
        (Wrong::NoRun, "FP registers of no FP run: record 0"),
    ] {
        let mut fake = Fake::new(vmov);
        fake.wrong = Some(wrong);
        let error = recorded(&i, &mut fake).expect_err("the record fails");
        assert!(error.to_string().contains(says), "{error}");
    }
}

/// A batch of FP cases that never ends loses its run, by what the core shows, and an FP case that ends in an
/// exception that is no fault's fails with its id.
#[test]
fn an_fp_case_that_ends_no_batch_is_lost() {
    let input = &inputs(&["eeb0 1a40,s0=7"]).inputs[0];
    for (shows, lost) in [
        (1 << 19, Got::Lockup),
        (1 << 18, Got::Sleep),
        (0, Got::Lost("Monitor run stuck, record 0".into())),
    ] {
        let mut fake = Fake::new(vmov);
        fake.wrong = Some(Wrong::Hangs(shows));
        let mut board = Board::open(&mut fake, image()).expect("the board opens");
        let got = board.batch_of(&Batch {
            records: &[record_of(input, (0, 0))],
            parts: &[input.state.fp.expect("an FP state")],
            steps: &[Step::default()],
            mode: Mode::Monitor,
            options: 0,
        });
        assert_eq!(got, Ok(vec![lost]));
    }
    let mut fake = Fake::new(|r, fp, _| End {
        changes: Err((
            Status::Exception,
            Some(Fault {
                ipsr: 15,
                pc: r.regs[15],
                ..Fault::default()
            }),
        )),
        fp: fp.map(FpEnd::from),
    });
    let error = recorded(&inputs(&["ed90 1a00,s0=7"]), &mut fake).expect_err("the record fails");
    assert!(
        matches!(&error, Error::Case(id, _) if id == "T1 000"),
        "{error}"
    );
}

/// `--class fp` is every class whose inputs have an FP header; `all` and no class are every one, and another name is a
/// slug's.
#[test]
fn a_class_option_names_its_classes() {
    let all = || ["adr", "vabs", "vadd"].map(str::to_owned).to_vec();
    let text = |class: &str| match class {
        "adr" => Ok("I|ADR|armv8m.main+dsp\n".to_owned()),
        "unread" => Err("unreadable".to_owned()),
        _ => Ok(format!("I|{class}|armv8m.main+dsp+fp\n")),
    };
    let named = |spec| classes_of(spec, all(), text);
    assert_eq!(named(Some("fp")), Ok(all()[1..].to_vec()));
    assert_eq!((named(None), named(Some("all"))), (Ok(all()), Ok(all())));
    let two = ["nop", "vabs"].map(str::to_owned).to_vec();
    assert_eq!(named(Some("nop,vabs")), Ok(two));
    let unread = vec!["unread".to_owned()];
    assert_eq!(
        classes_of(Some("fp"), unread, text),
        Err("unreadable".into())
    );
}
