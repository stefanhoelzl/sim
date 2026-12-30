//! The oracle against a fake core: a [`Target`] that plays the runner's side of the protocol (its halt at a BKPT, the
//! step, the NMI's collect, the batches with halting debug off, a lockup, a stuck run) and asks a model what each run
//! gives.

use super::*;
use crate::board::{Got, Owned, Seen, Step};
use crate::debug::{AIRCR, DBGMCU_IDCODE, DCRDR, DCRSR, DEMCR, DHCSR, FLASH_OPTR, ICSR, reg};
use sim_vectors_format::{Expected, Input, Insn, Recorded, ResultFile, layout};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;
use vectors_protocol::{
    Fault, Out, Record, Status, Values, end_final, header, map, msg, write_final, write_other,
};

/// The debug registers' fields as the fake reads them, from the Armv8-M ARM, not the oracle's constants: `DHCSR`'s key
/// on a write, its control bits, and its status bits [DDI0553 rB.z §D1.2.39 p.1531-1537].
const KEY: u32 = 0xA05F_0000;
const C_DEBUGEN: u32 = 1;
const C_HALT: u32 = 1 << 1;
const C_STEP: u32 = 1 << 2;
const C_MASKINTS: u32 = 1 << 3;
const S_REGRDY: u32 = 1 << 16;
const S_HALT: u32 = 1 << 17;
const S_SLEEP: u32 = 1 << 18;
const S_LOCKUP: u32 = 1 << 19;
const S_RESET_ST: u32 = 1 << 25;
/// `DCRSR.REGWnR` [DDI0553 rB.z §D1.2.34 p.1513].
const REGWNR: u32 = 1 << 16;
/// `DEMCR.VC_CORERESET` [DDI0553 rB.z §D1.2.37 p.1528].
const VC_CORERESET: u32 = 1;
/// `AIRCR`: `VECTKEY` 0x05FA, without which a write takes no effect, and `SYSRESETREQ` [DDI0553 rB.z §D1.2.3 p.1458].
const VECTKEY_SYSRESETREQ: u32 = 0x05FA_0004;
/// `ICSR.PENDNMISET` [DDI0553 rB.z §D1.2.126 p.1675].
const PENDNMISET: u32 = 1 << 31;
/// `EPSR.T`, bit 24 of the xPSR; 0 makes any instruction an INVSTATE `UsageFault` [DDI0553 rB.z §B3.5.2 p.75].
const T: u32 = 1 << 24;

/// What the model gives a run.
#[derive(Clone, Debug)]
enum End {
    /// Completes with these values changed (index of [`Values`], value) and these bytes written.
    Final(Vec<(usize, u32)>, Vec<(u32, u8)>),
    /// A fault the runner's handler records.
    Fault(Fault),
    /// The runner records a lockup (the pc `0xEFFF_FFFE` after the step).
    Lockup,
    /// The core locks up where no handler records it.
    HardLockup,
    /// The core sleeps, as a WFI with no interrupt pending.
    Sleep,
    /// The run never comes back.
    Stuck,
    /// The collect's stacking faulted.
    Redo,
    /// The runner appends no record for the run.
    Missing,
    /// A BKPT the debugger stepped: the pc didn't move.
    Bkpt,
    /// Completes unchanged, the collect's frame 0x20 bytes under SP.
    Stacked,
}

type Model = dyn Fn(&Record, Mode) -> End;

/// A fake core's quirks, each a way a board goes wrong: the runner not ready after its load.
const NOT_READY: u32 = 1;
/// A halt request that doesn't halt.
const NO_HALT: u32 = 1 << 1;
/// A reset that doesn't reset.
const NO_RESET: u32 = 1 << 2;
/// A core that stays halted where the debugger lets it run.
const STAY_HALTED: u32 = 1 << 3;
/// A step after which the core runs on.
const STEP_RUNS: u32 = 1 << 4;
/// A halting batch's message of no kind the host knows.
const BAD_MESSAGE: u32 = 1 << 5;
/// A halting run's message, and an outcome record, naming a record the batch hasn't.
const BAD_INDEX: u32 = 1 << 6;
/// The runner's error in the batch header.
const ERROR_HEADER: u32 = 1 << 7;
/// Outcome words that aren't records.
const BAD_OUT: u32 = 1 << 8;
/// `DHCSR` without `S_REGRDY`.
const NO_REGRDY: u32 = 1 << 9;
/// SP outside the windows after the step.
const WILD_SP: u32 = 1 << 10;
/// A runner that never halts ready after its load.
const RUNNER_HANGS: u32 = 1 << 11;

/// The fake core: its memory, its debug registers, the runner's state, and the log of the runs (pc, mode).
struct Fake {
    /// The accesses so far, the one that fails (0: none), and the address it failed at.
    ops: usize,
    fail_at: usize,
    failed: Option<u32>,
    quirks: u32,
    mem: BTreeMap<u32, u8>,
    optr: u32,
    halted: bool,
    /// `S_LOCKUP` or `S_SLEEP` where the core stopped on its own, else 0.
    stopped: u32,
    reset: u8,
    /// `DHCSR` reads left until the core leaves a reset with `VC_CORERESET` set: the first reads `S_RESET_ST`, the
    /// second nothing, the third the core out of reset, halted where `DEMCR` still catches the reset.
    in_reset: u8,
    demcr: u32,
    /// Whether the core left a reset without its catch and ran the flash image.
    flash_ran: bool,
    /// Reads of the batch header that show [`header::RUNNING`] before the batch.
    slow: u32,
    /// SP after the step with [`WILD_SP`].
    wild_sp: u32,
    dcrdr: u32,
    regs: BTreeMap<u32, u32>,
    nmi: bool,
    i: u32,
    out: Vec<u32>,
    pending: Option<End>,
    model: Rc<Model>,
    log: Rc<RefCell<Vec<(u32, Mode)>>>,
    xpsr_writes: Rc<RefCell<Vec<u32>>>,
    /// The words written to `DHCSR`, `DCRSR`, `DCRDR`, `DEMCR`, `AIRCR`, and `ICSR`, in order, with when.
    debug_writes: Rc<RefCell<Vec<(u32, u32, Since)>>>,
}

impl Fake {
    fn new(model: Rc<Model>) -> Self {
        Self {
            ops: 0,
            fail_at: 0,
            failed: None,
            quirks: 0,
            mem: BTreeMap::new(),
            optr: 0x1BEF_F8AA,
            halted: false,
            stopped: 0,
            reset: 0,
            in_reset: 0,
            demcr: 0,
            flash_ran: false,
            slow: 0,
            wild_sp: 0x3000_0000,
            dcrdr: 0,
            regs: BTreeMap::new(),
            nmi: false,
            i: 0,
            out: Vec::new(),
            pending: None,
            model,
            log: Rc::default(),
            xpsr_writes: Rc::default(),
            debug_writes: Rc::default(),
        }
    }

    fn word(&self, a: u32) -> u32 {
        u32::from_le_bytes([0, 1, 2, 3].map(|n| self.mem.get(&(a + n)).copied().unwrap_or(0)))
    }

    fn set_word(&mut self, a: u32, v: u32) {
        for (n, b) in (0..4).zip(v.to_le_bytes()) {
            self.mem.insert(a + n, b);
        }
    }

    fn record(&self, i: u32) -> Record {
        let w: [u32; 32] = core::array::from_fn(|n| {
            self.word(
                map::INPUTS
                    + i * 128
                    + 4 * u32::try_from(n).expect("the value fits the integer type"),
            )
        });
        Record::from_words(&w).expect("the words form a record")
    }

    fn mode(&self) -> Mode {
        Mode::of(self.word(map::BATCH + 4 * header::MODE)).expect("the mode word is valid")
    }

    /// Appends the outcome record of the run `i` that gave `e`.
    #[expect(
        clippy::many_single_char_names,
        reason = "the run, its record, its end, and the outcome words, as the protocol names them"
    )]
    fn append(&mut self, i: u32, r: &Record, e: &End) {
        let i = if self.quirks & BAD_INDEX != 0 {
            i + 64
        } else {
            i
        };
        let mut words = vec![0u32; 64];
        let mut o = Out::new(&mut words, 0);
        match e {
            End::Final(changes, bytes) => {
                let before = Values::of(r);
                let mut after = before;
                for &(n, v) in changes {
                    after.0[n] = v;
                }
                let at = write_final(&mut o, (i, 0), 0, &before, &after)
                    .expect("the final record fits the buffer");
                for &(a, b) in bytes {
                    o.push((a - 0x2000_0000) << 8 | u32::from(b))
                        .expect("the word fits the buffer");
                }
                end_final(
                    &mut o,
                    at,
                    u32::try_from(bytes.len()).expect("the value fits the integer type"),
                );
            }
            End::Fault(f) => write_other(&mut o, (i, 0), Status::Exception, Some(f))
                .expect("the record fits the buffer"),
            End::Lockup => {
                write_other(&mut o, (i, 0), Status::Lockup, Some(&Fault::default()))
                    .expect("the record fits the buffer");
            }
            End::Redo => {
                write_other(&mut o, (i, 0), Status::Redo, None)
                    .expect("the record fits the buffer");
            }
            End::Bkpt => {
                write_other(&mut o, (i, 0), Status::Bkpt, None)
                    .expect("the record fits the buffer");
            }
            End::Stacked => {
                let v = Values::of(r);
                let at = write_final(&mut o, (i, 0), sp_of(r) - 0x20, &v, &v)
                    .expect("the final record fits the buffer");
                end_final(&mut o, at, 0);
            }
            End::HardLockup | End::Sleep | End::Stuck | End::Missing => {}
        }
        let n = o.len();
        self.out.extend_from_slice(&words[..n]);
    }

    fn write_out(&mut self) {
        let mut out = std::mem::take(&mut self.out);
        if self.quirks & BAD_OUT != 0 {
            out[0] = 0;
        }
        for (n, w) in (0u32..).zip(&out) {
            self.set_word(map::OUT + 4 * n, *w);
        }
        self.set_word(
            map::BATCH + 4 * header::OUT_WORDS,
            u32::try_from(out.len()).expect("the value fits the integer type"),
        );
        self.set_word(map::BATCH + 4 * header::CMD, header::DONE);
    }

    /// The next halting run at its BKPT, or the batch done.
    fn next_case(&mut self) {
        let n = self.word(map::BATCH + 4 * header::N);
        self.halted = true;
        if self.quirks & BAD_MESSAGE != 0 {
            self.dcrdr = msg::make(msg::READY, 0);
        } else if self.i < n {
            let i = self.i + if self.quirks & BAD_INDEX != 0 { n } else { 0 };
            self.dcrdr = msg::make(msg::CASE, i);
        } else {
            let words = u32::try_from(self.out.len()).expect("the value fits the integer type");
            self.write_out();
            self.dcrdr = msg::make(msg::DONE, words);
        }
    }

    /// A batch with halting debug off: every run on the runner, until one is stuck or locks up.
    fn run_alone(&mut self) {
        let mode = self.mode();
        let n = self.word(map::BATCH + 4 * header::N);
        self.out.clear();
        if self.quirks & ERROR_HEADER != 0 {
            self.set_word(map::BATCH + 4 * header::CMD, msg::ERROR << 20 | 0x103);
            for (n, w) in (0..10).zip(0xD0..) {
                self.set_word(map::BATCH + 24 + 4 * n, w);
            }
            return;
        }
        self.set_word(map::BATCH + 4 * header::CMD, header::RUNNING);
        for i in 0..n {
            self.set_word(map::BATCH + 4 * header::PROGRESS, i);
            let r = self.record(i);
            self.log.borrow_mut().push((r.regs[15], mode));
            let e = (self.model)(&r, mode);
            match e {
                End::Stuck => return,
                End::HardLockup => {
                    self.stopped = S_LOCKUP;
                    return;
                }
                End::Sleep => {
                    self.stopped = S_SLEEP;
                    return;
                }
                _ => self.append(i, &r, &e),
            }
        }
        self.write_out();
    }

    fn dhcsr(&mut self, v: u32) {
        if v & C_DEBUGEN == 0 {
            self.halted &= self.quirks & STAY_HALTED != 0;
            if self.word(map::BATCH + 4 * header::CMD) == header::START {
                self.run_alone();
            }
            return;
        }
        if v & C_HALT != 0 {
            self.halted |= self.quirks & NO_HALT == 0;
            self.stopped &= !S_SLEEP;
            return;
        }
        if v & C_STEP != 0 {
            self.halted &= self.quirks & STEP_RUNS == 0;
            let r = self.record(self.i);
            self.log.borrow_mut().push((r.regs[15], Mode::Halting));
            self.pending = Some((self.model)(&r, Mode::Halting));
            return;
        }
        // A resume.
        let pc = self.regs.get(&reg::PC).copied().unwrap_or(0);
        if self.nmi {
            self.nmi = false;
            let r = self.record(self.i);
            let e = self.pending.take().expect("an event is pending");
            match e {
                End::Stuck => {
                    self.halted = false;
                    return;
                }
                _ => self.append(self.i, &r, &e),
            }
            self.i += 1;
            self.next_case();
        } else if pc == 0x2003_0500 {
            self.halted = self.quirks & RUNNER_HANGS == 0;
            let ready = if self.quirks & NOT_READY != 0 {
                msg::DONE
            } else {
                msg::READY
            };
            self.dcrdr = msg::make(ready, 0);
        } else if pc == 0x2003_0600 && self.word(map::BATCH + 4 * header::CMD) == header::START {
            self.i = 0;
            self.out.clear();
            self.next_case();
        }
    }
}

/// An error of the fake port.
type Failed = Box<dyn std::error::Error + Send + Sync>;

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
        self.access(a)?;
        let v = u32::from_le_bytes([0, 1, 2, 3].map(|n| data.get(n).copied().unwrap_or(0)));
        if matches!(a, DHCSR | DCRSR | DCRDR | DEMCR | AIRCR | ICSR) {
            self.debug_writes.borrow_mut().push((a, v, Since::now()));
        }
        match a {
            // A write without the key is ignored [DDI0553 rB.z §D1.2.39 p.1531].
            DHCSR if v & 0xFFFF_0000 != KEY => {}
            DHCSR => self.dhcsr(v),
            DEMCR => self.demcr = v,
            DCRDR => self.dcrdr = v,
            DCRSR => self.dcrsr(v),
            AIRCR => self.aircr(v),
            ICSR if v & PENDNMISET != 0 => self.nmi = true,
            _ => {
                for (n, b) in (0..).zip(data) {
                    self.mem.insert(a + n, *b);
                }
            }
        }
        Ok(())
    }

    fn read(&mut self, a: u32, data: &mut [u8]) -> Result<(), Failed> {
        self.access(a)?;
        // A batch that never ends: the host's wait for its header costs wall time, not the test's CPU.
        if a == map::BATCH && self.word(map::BATCH + 4 * header::CMD) == header::RUNNING {
            std::thread::sleep(Duration::from_millis(1));
        }
        for (n, chunk) in (0..).zip(data.chunks_mut(4)) {
            let at = a + 4 * n;
            let v = match at {
                DHCSR => self.dhcsr_word(),
                map::BATCH if self.slow > 0 => {
                    self.slow -= 1;
                    header::RUNNING
                }
                DCRDR => self.dcrdr,
                FLASH_OPTR => self.optr,
                DBGMCU_IDCODE => 0x2001_6482,
                _ => self.word(at),
            };
            chunk.copy_from_slice(&v.to_le_bytes()[..chunk.len()]);
        }
        Ok(())
    }
}

/// A fake runner image: one segment, and the symbols at the addresses the fake knows.
fn image() -> Image {
    Image {
        segments: vec![(map::GATE, vec![0; 8])],
        reset_entry: 0x2003_0500,
        thread_entry: 0x2003_0600,
        launch: 0x2003_0200,
        scratch_top: 0x2003_0300,
    }
}

/// The keys of the special registers, in the order of a line's `special` numbers.
const SPECIAL: [&str; 7] = [
    "xpsr",
    "msp",
    "psp",
    "primask",
    "faultmask",
    "basepri",
    "control",
];

/// Inputs of `lines` (an id, an instruction, the special registers, and the monitor each; R0 to R12 1 to 13, R14 14,
/// R13 the stack pointer CONTROL selects, the pc `0x2000_8000`, the memory 0).
fn inputs(lines: &[(&str, &str, &str, &str)]) -> InputFile {
    let mut text = String::from("I|TEST|armv8m.main+dsp\n");
    for (id, insn, special, monitor) in lines {
        let (encoding, row) = id.split_once(' ').expect("an id is an encoding and a row");
        let _ = write!(text, "enc={encoding},i={row},insn={insn}");
        for r in 0..13 {
            let _ = write!(text, ",r{r}={:x}", r + 1);
        }
        let _ = write!(text, ",r14=e,r15=20008000");
        for (k, v) in SPECIAL.iter().zip(special.split(' ')) {
            let _ = write!(text, ",{k}={v}");
        }
        if !monitor.is_empty() {
            let _ = write!(text, ",mon={monitor}");
        }
        text.push('\n');
    }
    InputFile::parse(&text).expect("the inputs parse")
}

const PLAIN: &str = "1000000 2001b840 2001b984 0 0 0 0";

/// Records `i` on a fake with `model`; the result, the log of the runs, and the board's counts.
fn record(
    i: &InputFile,
    model: Rc<Model>,
    old: Option<&ResultFile>,
    verify: bool,
) -> (Result<ResultFile, Error>, Vec<(u32, Mode)>, Counts) {
    let mut fake = Fake::new(model);
    let log = Rc::clone(&fake.log);
    let mut b = Board::open(&mut fake, image()).expect("the board opens");
    let r = b
        .record(&Request {
            inputs: i,
            old,
            all: false,
            verify,
        })
        .map(|(r, _)| r);
    let counts = b.counts;
    (r, log.borrow().clone(), counts)
}

/// r0 + 1 and the pc moved on.
fn adds(r: &Record, _: Mode) -> End {
    End::Final(vec![(0, r.regs[0] + 1), (15, r.regs[15] + 2)], vec![])
}

/// A batch: each input on its route, its outcome the record's values with the masks; the masked run where it
/// completed; the results in the inputs' order with their hashes.
#[test]
fn a_batch_gives_each_input_its_outcomes() {
    let i = inputs(&[
        ("T1 000", "3001", PLAIN, ""),
        ("T1 001", "3001", "1000000 2001b840 2001b984 1 1 0 0", ""),
    ]);
    let (r, log, _) = record(&i, Rc::new(adds), None, false);
    let r = r.expect("the recording succeeds");
    assert_eq!(r.results.len(), 2);
    let Outcome::Final(end) = &r.results[0].plain else {
        panic!("{:?}", r.results[0].plain)
    };
    assert_eq!((end.regs[0], end.regs[15]), (2, 0x2000_8002));
    assert!(r.results[0].masked.is_none());
    assert!(
        matches!(&r.results[1].masked, Some(Outcome::Final(m)) if m.primask == 1 && m.faultmask == 1)
    );
    assert_eq!(
        r.results[1].hash,
        i.inputs[1].hash().expect("the input hashes")
    );
    // Both unmasked runs on the DebugMonitor step, the masked one on the debugger's.
    assert_eq!(
        log.iter().map(|(_, m)| *m).collect::<Vec<_>>(),
        [Mode::Monitor, Mode::Monitor, Mode::Halting]
    );
}

/// A fault and an SVC are the exceptions their status registers say.
#[test]
fn a_fault_and_an_svc_are_their_exceptions() {
    let i = inputs(&[("T1 000", "de00", PLAIN, ""), ("T1 001", "df00", PLAIN, "")]);
    let model = |r: &Record, _: Mode| {
        let svc = r.insn == 0xDF00;
        End::Fault(Fault {
            ipsr: if svc { 11 } else { 6 },
            cfsr: if svc { 0 } else { 1 << 16 },
            pc: r.regs[15],
            ..Fault::default()
        })
    };
    let r = record(&i, Rc::new(model), None, false)
        .0
        .expect("the recording runs");
    assert_eq!(
        r.results[0].plain,
        Outcome::Exception(Exception::UndefInstr)
    );
    assert_eq!(r.results[1].plain, Outcome::Exception(Exception::Svc));
}

/// A BKPT runs on its own route: halting debug and `DebugMonitor` off, its `HardFault` with `HFSR.DEBUGEVT` and `DFSR.BKPT`
/// is the BKPT; a BKPT inside the `HardFault` handler locks up, recorded as a lockup, and the board resets.
#[test]
fn a_bkpt_runs_on_its_own_route() {
    let i = inputs(&[("T1 000", "be00", PLAIN, "")]);
    let model = |r: &Record, _: Mode| {
        End::Fault(Fault {
            ipsr: 3,
            hfsr: 1 << 31,
            dfsr: 2,
            pc: r.regs[15],
            ..Fault::default()
        })
    };
    let (r, log, _) = record(&i, Rc::new(model), None, false);
    assert_eq!(
        r.expect("the recording succeeds").results[0].plain,
        Outcome::Exception(Exception::Bkpt)
    );
    assert_eq!(log, [(0x2000_8000, Mode::Bkpt)]);
    let mut fake = Fake::new(Rc::new(|_: &Record, _: Mode| End::HardLockup));
    let mut b = Board::open(&mut fake, image()).expect("the board opens");
    let rec = record_of(&i.inputs[0], (0, 0));
    let resets = b.counts.resets;
    assert_eq!(
        b.batch(&[rec], Mode::Bkpt, BKPT_IN_HARDFAULT, &[Step::default()])
            .expect("the batch runs"),
        [Got::Lockup]
    );
    assert_eq!(b.counts.resets, resets + 1);
}

/// A WFI that executes runs on the BKPT's route, halting debug off and no step: the core sleeps, which `DHCSR.S_SLEEP`
/// shows after the wait, and the debugger ends it with a halt and a reset. A WFI its IT block skips is stepped.
#[test]
fn a_wfi_sleeps_on_its_own_route() {
    let i = inputs(&[
        ("T1 000", "bf30", PLAIN, ""),
        ("T1 001", "bf30", "41011800 2001b840 2001b984 0 0 0 0", ""),
        ("T2 000", "f3af 8003", PLAIN, ""),
    ]);
    let model = |r: &Record, m: Mode| match m {
        Mode::Bkpt => End::Sleep,
        _ => End::Final(vec![(15, r.regs[15] + 2)], vec![]),
    };
    let (r, log, counts) = record(&i, Rc::new(model), None, false);
    let r = r.expect("the recording succeeds");
    let sleep = Outcome::Exception(Exception::Sleep);
    assert_eq!((&r.results[0].plain, &r.results[2].plain), (&sleep, &sleep));
    assert!(matches!(r.results[1].plain, Outcome::Final(_)));
    assert_eq!(
        log.iter().map(|(_, m)| *m).collect::<Vec<_>>(),
        [Mode::Bkpt, Mode::Bkpt, Mode::Monitor]
    );
    assert_eq!(counts.resets, 3);
}

/// A `b .` completes with the pc where it was.
#[test]
fn a_branch_to_itself_completes_in_place() {
    let i = inputs(&[("T1 000", "e7fe", PLAIN, "")]);
    let r = record(
        &i,
        Rc::new(|_: &Record, _: Mode| End::Final(vec![], vec![])),
        None,
        false,
    )
    .0
    .expect("the recording succeeds");
    let Outcome::Final(end) = &r.results[0].plain else {
        panic!()
    };
    assert_eq!(end.regs[15], 0x2000_8000);
}

/// A case in an IT block on the debugger's step: the debugger writes its xPSR, `ITSTATE` included; one outside a block,
/// none.
#[test]
fn an_it_state_is_written_by_the_debugger() {
    let i = inputs(&[
        (
            "T1 000",
            "e842 1000",
            "41000800 2001b840 2001b984 0 0 0 0",
            "20018100:4",
        ),
        ("T1 001", "e842 1000", PLAIN, "20018100:4"),
    ]);
    let mut fake = Fake::new(Rc::new(|_: &Record, _: Mode| End::Final(vec![], vec![])));
    let writes = Rc::clone(&fake.xpsr_writes);
    let mut b = Board::open(&mut fake, image()).expect("the board opens");
    b.record(&Request {
        inputs: &i,
        old: None,
        all: false,
        verify: false,
    })
    .expect("the recording run succeeds");
    assert_eq!(
        writes
            .borrow()
            .iter()
            .filter(|x| **x == 0x4100_0800)
            .count(),
        1
    );
}

/// A lockup the runner records is the outcome a lockup is, and the board resets after it.
#[test]
fn a_lockup_is_recorded_and_the_board_resets() {
    let i = inputs(&[("T1 000", "3001", "1000000 2001b840 2001b984 0 1 0 0", "")]);
    let model = |_: &Record, m: Mode| {
        if m == Mode::Halting {
            End::Lockup
        } else {
            End::Final(vec![], vec![])
        }
    };
    let (r, _, counts) = record(&i, Rc::new(model), None, false);
    assert_eq!(
        r.expect("the recording succeeds").results[0].masked,
        Some(Outcome::Exception(Exception::Lockup))
    );
    assert_eq!(counts.resets, 2);
}

/// Under `--verify` every run runs twice, an unmasked `DebugMonitor` run on the debugger the second time; two runs that
/// differ fail the call with the case's id.
#[test]
fn verify_runs_each_run_on_both_mechanisms_and_fails_on_a_difference() {
    let i = inputs(&[("T1 000", "3001", PLAIN, "")]);
    let (r, log, _) = record(&i, Rc::new(adds), None, true);
    r.expect("the recording succeeds");
    assert_eq!(
        log.iter().map(|(_, m)| *m).collect::<Vec<_>>(),
        [Mode::Monitor, Mode::Halting]
    );
    let differ =
        |_: &Record, m: Mode| End::Final(vec![(0, if m == Mode::Monitor { 1 } else { 2 })], vec![]);
    let (r, _, _) = record(&i, Rc::new(differ), None, true);
    assert!(matches!(r, Err(Error::Case(id, why)) if id == "T1 000" && why.contains("differ")));
}

/// A run the `DebugMonitor` step can't finish (stuck, or the collect's stacking faulted) runs again on the debugger's
/// careful path, which reads SP and the bytes under it.
#[test]
fn a_stuck_or_redone_run_goes_to_the_careful_path() {
    let i = inputs(&[("T1 000", "3001", PLAIN, ""), ("T1 001", "3001", PLAIN, "")]);
    let model = |r: &Record, m: Mode| match m {
        Mode::Monitor => End::Stuck,
        _ => adds(r, m),
    };
    let (r, log, counts) = record(&i, Rc::new(model), None, false);
    assert_eq!(r.expect("the recording succeeds").results.len(), 2);
    assert!(log.iter().filter(|(_, m)| *m == Mode::Halting).count() >= 1);
    assert!(counts.resets >= 2);
    let redo = |r: &Record, m: Mode| {
        if m == Mode::Monitor {
            End::Redo
        } else {
            adds(r, m)
        }
    };
    let (r, log, _) = record(&i, Rc::new(redo), None, false);
    assert!(matches!(
        &r.expect("the recording succeeds").results[0].plain,
        Outcome::Final(_)
    ));
    assert_eq!(log.iter().filter(|(_, m)| *m == Mode::Halting).count(), 2);
}

/// An access outside the windows (a `MemManage` or a `BusFault`) fails the call with the case's id.
#[test]
fn an_escape_fails_with_the_cases_id() {
    let i = inputs(&[("T1 000", "6011", PLAIN, "")]);
    let model = |_: &Record, _: Mode| {
        End::Fault(Fault {
            ipsr: 4,
            cfsr: 0x82,
            mmfar: 0x2003_1000,
            ..Fault::default()
        })
    };
    let (r, _, _) = record(&i, Rc::new(model), None, false);
    assert!(
        matches!(r, Err(Error::Case(id, why)) if id == "T1 000" && why.contains("outside the windows"))
    );
}

/// A result of a current hash stays; a stale one's input runs again.
#[test]
fn a_stale_input_runs_again_and_a_current_one_stays() {
    let i = inputs(&[("T1 000", "3001", PLAIN, ""), ("T1 001", "3001", PLAIN, "")]);
    let kept = Outcome::Exception(Exception::Svc);
    let old = ResultFile {
        class: i.class.clone(),
        results: vec![
            Recorded {
                id: "T1 000".into(),
                hash: i.inputs[0].hash().expect("the input hashes"),
                plain: kept.clone(),
                masked: None,
            },
            Recorded {
                id: "T1 001".into(),
                hash: 0,
                plain: kept.clone(),
                masked: None,
            },
        ],
    };
    let text = old.to_text(&i).expect("the file renders");
    let parsed = ResultFile::parse(&text, &i).expect("the results parse");
    let (r, log, _) = record(&i, Rc::new(adds), Some(&parsed), false);
    let r = r.expect("the recording succeeds");
    assert_eq!(r.results[0].plain, kept);
    assert!(matches!(r.results[1].plain, Outcome::Final(_)));
    assert_eq!(log.len(), 1);
}

/// A board with TZEN 1 or an RDP level other than 0 is refused before any write.
#[test]
fn a_board_with_tzen_or_rdp_is_refused() {
    for optr in [0x9BEF_F8AA, 0x1BEF_F8BB] {
        let mut fake = Fake::new(Rc::new(adds));
        fake.optr = optr;
        assert!(matches!(Board::open(&mut fake, image()), Err(Error::Refused(o)) if o == optr));
        assert!(fake.mem.is_empty());
    }
}

/// An outcome's writes are the runner's changed bytes against the input's baseline; the layout's windows hold them.
#[test]
fn an_outcomes_writes_are_the_changed_bytes() {
    let i = inputs(&[("T1 000", "6011", PLAIN, "")]);
    let model = |_: &Record, _: Mode| End::Final(vec![], vec![(layout::DATA + 0x100, 0x78)]);
    let r = record(&i, Rc::new(model), None, false)
        .0
        .expect("the recording runs");
    let Outcome::Final(end) = &r.results[0].plain else {
        panic!()
    };
    assert_eq!(
        (end.writes[0].addr, end.writes[0].data.clone()),
        (layout::DATA + 0x100, vec![0x78])
    );
    let _: &Input = &i.inputs[0];
}

/// The stack pointer CONTROL.SPSEL selects in `r`.
fn sp_of(r: &Record) -> u32 {
    if r.control & 2 != 0 { r.psp } else { r.msp }
}

impl Fake {
    /// DHCSR as read: `S_RESET_ST` once after a reset, then `S_HALT` where halted; `S_REGRDY`; `S_LOCKUP` where locked up;
    /// `S_SLEEP` where asleep.
    fn dhcsr_word(&mut self) -> u32 {
        // Where the host waits for the core, the wait costs wall time, not the test's CPU.
        if !self.halted || self.quirks != 0 || self.failed.is_some() {
            std::thread::sleep(Duration::from_millis(1));
        }
        if self.in_reset > 1 {
            self.in_reset -= 1;
            let reset = if self.reset == 2 { S_RESET_ST } else { 0 };
            self.reset = 0;
            return reset;
        }
        if self.in_reset == 1 {
            // The reset clears C_HALT; the catch halts the core before its first instruction [DDI0553 rB.z §D1.2.39
            // p.1537] [DDI0553 rB.z §D1.2.37 p.1528].
            self.in_reset = 0;
            self.halted = self.demcr & VC_CORERESET != 0;
            self.flash_ran |= !self.halted;
        }
        let reset = if self.reset == 2 { S_RESET_ST } else { 0 };
        self.reset = u8::from(self.reset == 2);
        let halt = if self.halted { S_HALT } else { 0 };
        let regrdy = if self.quirks & NO_REGRDY == 0 {
            S_REGRDY
        } else {
            0
        };
        reset | regrdy | halt | self.stopped
    }

    /// A write of `v` to `DCRSR`: `DCRDR` to the register, or the register (SP, else 0) to `DCRDR`.
    fn dcrsr(&mut self, v: u32) {
        if v & REGWNR != 0 {
            if v & 0x7F == reg::XPSR {
                self.xpsr_writes.borrow_mut().push(self.dcrdr);
            }
            self.regs.insert(v & 0x7F, self.dcrdr);
            return;
        }
        let sp = if self.quirks & WILD_SP != 0 {
            self.wild_sp
        } else {
            sp_of(&self.record(self.i))
        };
        // SP the case's, another register what the debugger wrote last.
        self.dcrdr = if v & 0x7F == reg::SP {
            sp
        } else {
            self.regs.get(&(v & 0x7F)).copied().unwrap_or(0)
        };
    }

    /// A write of `v` to `AIRCR`: with its key and `SYSRESETREQ`, a reset [DDI0553 rB.z §D1.2.3 p.1458], caught where
    /// `DEMCR.VC_CORERESET` is set.
    fn aircr(&mut self, v: u32) {
        if self.quirks & NO_RESET != 0 || v != VECTKEY_SYSRESETREQ {
            return;
        }
        self.reset = 2;
        self.stopped = 0;
        if self.demcr & VC_CORERESET != 0 {
            self.in_reset = 3;
            self.halted = false;
        } else {
            self.halted = true;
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
}

/// Records `i` on `fake`, the board opened on it first.
fn record_on(fake: &mut Fake, i: &InputFile, verify: bool) -> Result<ResultFile, Error> {
    let mut b = Board::open(fake, image())?;
    b.record(&Request {
        inputs: i,
        old: None,
        all: false,
        verify,
    })
    .map(|(r, _)| r)
}

/// A BKPT's escalation on its route, else r0 + 1.
fn bkpt_or_adds(r: &Record, m: Mode) -> End {
    if m == Mode::Bkpt {
        End::Fault(Fault {
            ipsr: 3,
            hfsr: 1 << 31,
            pc: r.regs[15],
            ..Fault::default()
        })
    } else {
        adds(r, m)
    }
}

/// How a scenario of [`fails_at_each_access`] runs: its model, `--verify`, and the fake's quirks.
#[derive(Clone, Copy)]
struct Scenario {
    model: fn(&Record, Mode) -> End,
    verify: bool,
    quirks: u32,
}

const ADDS: Scenario = Scenario {
    model: adds,
    verify: false,
    quirks: 0,
};

/// Records `i` on `s` once for each of its accesses, that access failing: the record fails with the port's error, but
/// where the protocol lets the access fail (the reset's `AIRCR` write, which the reset may cut, and the polls of
/// `DHCSR` that wait for it), or where the record fails anyway; a run that ended before its access k is none.
fn fails_at_each_access(i: &InputFile, s: Scenario) {
    let run = |fail_at: usize| {
        let mut fake = Fake::new(Rc::new(s.model));
        fake.quirks = s.quirks;
        fake.fail_at = fail_at;
        let r = record_on(&mut fake, i, s.verify);
        (r, fake.ops, fake.failed)
    };
    let (baseline, accesses, _) = run(0);
    let (mut ports, mut tried) = (0, 0);
    for k in 1..=accesses {
        let (r, _, failed) = run(k);
        // A wait the wall clock ends (a stuck batch's) polls fewer times on a slower run: its access k never came.
        if failed.is_none() {
            continue;
        }
        tried += 1;
        let lenient = matches!(failed, Some(AIRCR | DHCSR));
        match r {
            Err(Error::Port(e)) => {
                assert_eq!(e, "the port failed");
                ports += 1;
            }
            Err(e) if baseline.as_ref().err() == Some(&e) => {}
            other => assert!(lenient, "access {k} at {failed:#x?}: {other:?}"),
        }
    }
    assert!(ports > tried / 2, "{ports} of {tried}");
}

/// A port error in a `DebugMonitor` run and its second run on the debugger fails the record.
#[test]
fn a_port_error_in_a_verified_run_fails_the_record() {
    let i = inputs(&[("T1 000", "3001", PLAIN, "")]);
    fails_at_each_access(
        &i,
        Scenario {
            verify: true,
            ..ADDS
        },
    );
}

/// A port error on the careful path, the debugger writing the xPSR of an IT block, fails the record.
#[test]
fn a_port_error_on_the_careful_path_fails_the_record() {
    let i = inputs(&[("T1 000", "9001", "41000800 2001b840 2001b984 0 0 0 0", "")]);
    fails_at_each_access(&i, ADDS);
}

/// A port error in a masked run fails the record.
#[test]
fn a_port_error_in_a_masked_run_fails_the_record() {
    let i = inputs(&[("T1 000", "3001", "1000000 2001b840 2001b984 1 1 0 0", "")]);
    fails_at_each_access(&i, ADDS);
}

/// A port error around a lockup and its reset fails the record.
#[test]
fn a_port_error_around_a_lockup_fails_the_record() {
    let i = inputs(&[("T1 000", "be00", PLAIN, "")]);
    let model = |_: &Record, _: Mode| End::HardLockup;
    fails_at_each_access(&i, Scenario { model, ..ADDS });
}

/// A port error where SP left the windows fails the record.
#[test]
fn a_port_error_around_a_wild_sp_fails_the_record() {
    let near = inputs(&[("T1 000", "9001", PLAIN, "")]);
    let model = |_: &Record, _: Mode| End::Stacked;
    fails_at_each_access(
        &near,
        Scenario {
            model,
            quirks: WILD_SP,
            ..ADDS
        },
    );
}

/// A port error where a batch runs again after a stuck run fails the record.
#[test]
fn a_port_error_around_a_stuck_run_fails_the_record() {
    let two = inputs(&[("T1 000", "3001", PLAIN, ""), ("T1 001", "3002", PLAIN, "")]);
    let model = |r: &Record, m: Mode| match (m, r.insn) {
        (Mode::Monitor, 0x3002) => End::Stuck,
        _ => adds(r, m),
    };
    fails_at_each_access(&two, Scenario { model, ..ADDS });
}

/// A port error where the runner reports an error fails the record.
#[test]
fn a_port_error_around_an_error_fails_the_record() {
    let one = inputs(&[("T1 000", "3001", PLAIN, "")]);
    fails_at_each_access(
        &one,
        Scenario {
            quirks: ERROR_HEADER,
            ..ADDS
        },
    );
}

/// A port error in the release fails it, but where the reset may cut the `AIRCR` write.
#[test]
fn a_port_error_in_the_release_fails_it() {
    let mut fake = Fake::new(Rc::new(adds));
    Board::open(&mut fake, image())
        .expect("the board opens")
        .release()
        .expect("the board opens");
    let accesses = fake.ops;
    for k in 1..=accesses {
        let mut fake = Fake::new(Rc::new(adds));
        fake.fail_at = k;
        let r = Board::open(&mut fake, image()).and_then(Board::release);
        if !matches!(fake.failed, Some(AIRCR | DHCSR)) {
            assert!(matches!(r, Err(Error::Port(_))), "access {k}: {r:?}");
        }
    }
}

/// A port error at the self-test's end, in the BKPT inside the `HardFault` handler or the reset after it, fails it.
#[test]
fn a_port_error_in_the_selftests_bkpt_fails_it() {
    let inputs = "I|TEST|armv8m.main+dsp\nenc=T1,i=000,insn=be00,r0=0,r1=0,r2=0,r3=0,r4=0,r5=0,r6=0,r7=0,r8=0,r9=0,r10=0,r11=0,r12=0,r14=0,r15=20008000,xpsr=1000000\n";
    let expected = "E|TEST|stm32u575\nT1 000|0 0|!bkpt\n";
    let mut fake = Fake::new(Rc::new(bkpt_or_adds));
    let mut b = Board::open(&mut fake, image()).expect("the board opens");
    assert_eq!(
        selftest_of(&mut b, inputs, expected)
            .expect("the self test runs")
            .len(),
        1
    );
    let accesses = fake.ops;
    for k in 1..=accesses {
        let mut fake = Fake::new(Rc::new(bkpt_or_adds));
        fake.fail_at = k;
        let r =
            Board::open(&mut fake, image()).and_then(|mut b| selftest_of(&mut b, inputs, expected));
        if !matches!(fake.failed, Some(AIRCR | DHCSR)) {
            assert!(matches!(r, Err(Error::Port(_))), "access {k}: {r:?}");
        }
    }
}

/// The self-test's files that don't parse fail it; one without a BKPT runs no BKPT inside the `HardFault` handler; a
/// record that fails fails it.
#[test]
fn a_selftest_of_other_files_says_why_it_fails() {
    let mut fake = Fake::new(Rc::new(adds));
    let mut b = Board::open(&mut fake, image()).expect("the board opens");
    let e = selftest_of(&mut b, "nope", "")
        .expect_err("unknown inputs are an error")
        .to_string();
    assert!(e.starts_with("runner image: self-test inputs"), "{e}");
    let inputs = "I|TEST|armv8m.main+dsp\nenc=T1,i=000,insn=3001,r0=0,r1=0,r2=0,r3=0,r4=0,r5=0,r6=0,r7=0,r8=0,r9=0,r10=0,r11=0,r12=0,r14=0,r15=20008000,xpsr=1000000\n";
    let e = selftest_of(&mut b, inputs, "nope")
        .expect_err("an unknown expectation is an error")
        .to_string();
    assert!(e.starts_with("runner image: self-test expected"), "{e}");
    let expected = "E|TEST|stm32u575\nT1 000|0 0|r0=1 pc=20008002\n";
    assert_eq!(selftest_of(&mut b, inputs, expected), Ok(vec![]));
    let mut fake = Fake::new(Rc::new(adds));
    fake.quirks = BAD_OUT;
    let mut b = Board::open(&mut fake, image()).expect("the board opens");
    assert!(selftest_of(&mut b, inputs, expected).is_err());
}

/// What the board answered where it answers wrong, with `quirks`, recording `insn`.
fn answer(quirks: u32, insn: &str) -> String {
    let i = inputs(&[("T1 000", insn, PLAIN, "")]);
    let mut fake = Fake::new(Rc::new(adds));
    fake.quirks = quirks;
    record_on(&mut fake, &i, false)
        .expect_err("the recording fails")
        .to_string()
}

/// A board that answers wrong fails the record with what it answered.
#[test]
fn a_board_that_answers_wrong_fails_with_what_it_answered() {
    for (quirks, insn, says) in [
        (NOT_READY, "3001", "the runner isn't ready"),
        (
            RUNNER_HANGS,
            "3001",
            "the runner doesn't halt after its load",
        ),
        (NO_RESET, "3001", "no halt after the reset"),
        (NO_HALT, "3001", "the core doesn't halt"),
        (STEP_RUNS, "9001", "the step didn't halt"),
        (BAD_MESSAGE, "9001", "runner message"),
        (BAD_INDEX, "9001", "no record 1"),
        (
            BAD_INDEX,
            "3001",
            "an outcome record of record 64 in a batch of 1",
        ),
        (ERROR_HEADER, "3001", "runner error 0x5af00103"),
        (BAD_OUT, "3001", "outcome records"),
        (NO_REGRDY, "9001", "no S_REGRDY"),
    ] {
        let got = answer(quirks, insn);
        assert!(got.contains(says), "{quirks:#x}: {got}");
    }
}

/// A released board runs its flash image, and one whose core stays halted fails the release.
#[test]
fn a_released_core_runs_or_the_release_fails() {
    let mut fake = Fake::new(Rc::new(adds));
    let b = Board::open(&mut fake, image()).expect("the board opens");
    assert!(format!("{b:?}").starts_with("Board { counts: Counts { batches: 0, resets: 1"));
    b.release().expect("the board releases");
    let mut fake = Fake::new(Rc::new(adds));
    fake.quirks = STAY_HALTED;
    let b = Board::open(&mut fake, image()).expect("the board opens");
    assert_eq!(
        b.release(),
        Err(Error::Board("the core didn't run after the release".into()))
    );
}

/// A halting run that never halts again is lost, and lost again on the careful path fails with its id.
#[test]
fn a_halting_run_lost_twice_fails_with_its_id() {
    let i = inputs(&[("T1 000", "9001", PLAIN, "")]);
    let (r, _, _) = record(&i, Rc::new(|_: &Record, _: Mode| End::Stuck), None, false);
    assert_eq!(
        r.expect_err("the recording fails"),
        Error::Case("T1 000".into(), "lost on the careful path".into())
    );
    let mut fake = Fake::new(Rc::new(|_: &Record, _: Mode| End::Stuck));
    fake.quirks = NO_HALT;
    assert_eq!(
        record_on(&mut fake, &i, false),
        Err(Error::Board("the core doesn't halt".into()))
    );
}

/// A run without a record goes to the careful path; a stuck run after a good one runs the good one again; a BKPT the
/// debugger stepped is the BKPT.
#[test]
fn a_run_without_a_record_or_after_a_stuck_one_runs_again() {
    let i = inputs(&[("T1 000", "3001", PLAIN, ""), ("T1 001", "3002", PLAIN, "")]);
    let model = |r: &Record, m: Mode| match (m, r.insn) {
        (Mode::Monitor, 0x3001) => End::Missing,
        (Mode::Monitor, _) => End::Stuck,
        _ => End::Bkpt,
    };
    let (r, log, _) = record(&i, Rc::new(model), None, false);
    let r = r.expect("the recording succeeds");
    assert!(
        r.results
            .iter()
            .all(|x| x.plain == Outcome::Exception(Exception::Bkpt))
    );
    assert_eq!(log.iter().filter(|(_, m)| *m == Mode::Halting).count(), 2);
}

/// Where SP left the windows the debugger puts it in the mailbox; where it didn't, the bytes under SP the collect's
/// frame covers are the host's.
#[test]
fn a_wild_sp_goes_to_the_mailbox_and_the_frame_under_sp_is_the_hosts() {
    let near = inputs(&[("T1 000", "9001", PLAIN, "")]);
    let mut fake = Fake::new(Rc::new(|_: &Record, _: Mode| End::Stacked));
    fake.quirks = WILD_SP;
    record_on(&mut fake, &near, false).expect("the recording runs");
    assert_eq!(
        (fake.word(0x2003_0200 + 108), fake.word(0x2003_0200 + 112)),
        (1, 0x3000_0000)
    );
    assert_eq!(fake.regs.get(&reg::SP), Some(&0x2003_0300));
    let mut fake = Fake::new(Rc::new(|_: &Record, _: Mode| End::Stacked));
    let sp = 0x2001_B840;
    fake.set_word(sp - 0x20, 0x5A5A_5A5A);
    let r = record_on(&mut fake, &near, false).expect("the recording runs");
    let Outcome::Final(end) = &r.results[0].plain else {
        panic!("{:?}", r.results[0].plain)
    };
    assert!(
        end.writes.iter().any(|w| w.addr <= sp - 0x20),
        "{:?}",
        end.writes
    );
}

/// A fault's exception: an SVC escalated to a `HardFault`, a bus fault; a fault of no known kind, a redo, and a
/// completion short of its values are errors.
#[test]
fn classify_names_each_fault() {
    let svc = Fault {
        ipsr: 3,
        hfsr: 1 << 30,
        ..Fault::default()
    };
    assert_eq!(classify(&svc, Insn::Narrow(0xDF01)), Ok(Exception::Svc));
    let unknown = classify(&svc, Insn::Narrow(0x4700))
        .expect_err("an unknown narrow instruction is an error");
    assert!(
        unknown.starts_with("a fault of no known kind: ipsr=3"),
        "{unknown}"
    );
    let bus = Fault {
        ipsr: 5,
        cfsr: 1 << 9,
        ..Fault::default()
    };
    assert_eq!(
        classify(&bus, Insn::Narrow(0x6800)),
        Ok(Exception::BusFault)
    );
    let i = inputs(&[("T1 000", "3001", PLAIN, "")]);
    assert_eq!(
        crate::board::outcome(&i.inputs[0], (0, 0), &Owned::Redo, &Seen::default()),
        Err("a redo, not an outcome".into())
    );
    let short = Owned::Final {
        frame: 0,
        mask: 1,
        values: vec![],
        bytes: vec![],
    };
    assert_eq!(
        crate::board::outcome(&i.inputs[0], (0, 0), &short, &Seen::default()),
        Err("a completion with fewer values than its mask names".into())
    );
}

/// Writes `v` at `at` in `b`, growing it.
fn put32(b: &mut Vec<u8>, at: usize, v: u32) {
    if b.len() < at + 4 {
        b.resize(at + 4, 0);
    }
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// An ELF32 file of one loaded segment of 4 bytes at `0x2003_0000`, an empty one, and the runner's symbols but `skip`.
fn elf(skip: &str) -> Vec<u8> {
    let mut b = vec![0x7F, b'E', b'L', b'F', 1, 1];
    put32(&mut b, 16, 2 | 40 << 16);
    put32(&mut b, 28, 52);
    put32(&mut b, 32, 400);
    put32(&mut b, 40, 32 << 16);
    put32(&mut b, 44, 2 | 40 << 16);
    put32(&mut b, 48, 2);
    for (n, (offset, size)) in [(116, 4), (0, 0)].into_iter().enumerate() {
        let at = 52 + 32 * n;
        put32(&mut b, at, 1);
        put32(&mut b, at + 4, offset);
        put32(&mut b, at + 12, 0x2003_0000);
        put32(&mut b, at + 16, size);
    }
    put32(&mut b, 116, 0x0403_0201);
    let names = [
        "reset_entry",
        "thread_entry",
        "LAUNCH",
        "SCRATCH_TOP",
        "other",
    ];
    let (mut strtab, mut name_at) = (vec![0u8], Vec::new());
    for name in names.into_iter().filter(|n| *n != skip) {
        name_at.push((
            u32::try_from(strtab.len()).expect("the value fits the integer type"),
            name,
        ));
        strtab.extend_from_slice(name.as_bytes());
        strtab.push(0);
    }
    b.resize(120, 0);
    b.extend_from_slice(&strtab);
    for (n, (at, name)) in name_at.iter().enumerate() {
        let value = if *name == "reset_entry" {
            0x2003_0501
        } else {
            0x2003_0200
        };
        put32(&mut b, 300 + 16 * n, *at);
        put32(&mut b, 304 + 16 * n, value);
    }
    let sections = [(3, 120, strtab.len()), (2, 300, 16 * name_at.len())];
    for (n, (kind, offset, size)) in sections.into_iter().enumerate() {
        let at = 400 + 40 * n;
        put32(&mut b, at + 4, kind);
        put32(&mut b, at + 16, offset);
        put32(
            &mut b,
            at + 20,
            u32::try_from(size).expect("the value fits the integer type"),
        );
        put32(&mut b, at + 36, 16);
    }
    b
}

/// `elf("")` with the word `v` at `at`.
fn elf_with(at: usize, v: u32) -> Vec<u8> {
    let mut b = elf("");
    put32(&mut b, at, v);
    b
}

/// The runner's image is its loaded segments and its four symbols, the Thumb bit cleared.
#[test]
fn an_image_is_read_from_its_elf() {
    let image = Image::parse(&elf("")).expect("the image parses");
    assert_eq!(image.segments, [(0x2003_0000, vec![1, 2, 3, 4])]);
    assert_eq!(
        (
            image.reset_entry,
            image.thread_entry,
            image.launch,
            image.scratch_top
        ),
        (0x2003_0500, 0x2003_0200, 0x2003_0200, 0x2003_0200)
    );
}

/// A file that isn't the runner's ELF32 little-endian ARM image, or one cut short anywhere, fails with why.
#[test]
fn a_file_that_isnt_an_image_fails_with_why() {
    let cut = |n: usize| elf("")[..n].to_vec();
    let mut cases = vec![
        (b"nope".to_vec(), "not an ELF32 little-endian file"),
        (elf_with(16, 2 | 3 << 16), "not an ARM file"),
        (elf_with(52 + 16, 0x1000), "short segment"),
        (elf("reset_entry"), "no symbol reset_entry"),
        (elf("thread_entry"), "no symbol thread_entry"),
        (elf("LAUNCH"), "no symbol LAUNCH"),
        (elf("SCRATCH_TOP"), "no symbol SCRATCH_TOP"),
        (cut(54), "short program header"),
        (cut(58), "short program header"),
        (cut(70), "short program header"),
        (cut(60), "short program header"),
        // The symbol table's link to a string table past the end; then its entries past the end, by name and by value.
        (elf_with(440 + 24, 99), "short section header"),
        (elf_with(440 + 20, 16 * 13), "short symbol table"),
    ];
    let mut misaligned = elf_with(440 + 16, 302);
    put32(&mut misaligned, 440 + 20, 16 * 12);
    cases.push((misaligned, "short symbol table"));
    // Each field of the header, and of the section headers, cut short.
    for n in [6, 19, 30, 34, 43, 45, 47, 49] {
        cases.push((cut(n), "short header"));
    }
    for n in [405, 445, 458, 462, 466, 478] {
        cases.push((cut(n), "short section header"));
    }
    for (b, why) in cases {
        assert_eq!(
            Image::parse(&b),
            Err(Error::Image(why.into())),
            "{why} {}",
            b.len()
        );
    }
}

/// The self-test reports each case whose outcome differs from its expected one, and the BKPT inside the `HardFault`
/// handler where the core didn't lock up.
#[test]
fn the_selftest_reports_the_cases_that_differ() {
    let mut fake = Fake::new(Rc::new(bkpt_or_adds));
    let mut b = Board::open(&mut fake, image()).expect("the board opens");
    let wrong = selftest(&mut b).expect("the self test runs");
    assert!(!wrong.iter().any(|w| w.starts_with("F 002")), "{wrong:?}");
    assert!(
        wrong
            .last()
            .expect("the self test reports a line")
            .starts_with("BKPT inside the HardFault handler")
    );
    let lockup = |r: &Record, m: Mode| match m {
        Mode::Bkpt => End::HardLockup,
        _ => adds(r, m),
    };
    let mut fake = Fake::new(Rc::new(lockup));
    let mut b = Board::open(&mut fake, image()).expect("the board opens");
    let wrong = selftest(&mut b).expect("the self test runs");
    assert!(wrong.iter().any(|w| w.starts_with("F 002")), "{wrong:?}");
    assert!(!wrong.iter().any(|w| w.starts_with("BKPT")), "{wrong:?}");
    assert!(is_lockup(&Outcome::Exception(Exception::Lockup)));
}

/// Each error says what stopped the oracle; the time since a start doesn't go back.
#[test]
fn each_error_says_what_stopped_the_oracle() {
    let says = [
        (Error::Port("p".into()), "debugger: p"),
        (Error::Board("b".into()), "board: b"),
        (Error::Image("i".into()), "runner image: i"),
        (Error::Case("T1 000".into(), "c".into()), "T1 000: c"),
    ];
    for (e, text) in says {
        assert_eq!(e.to_string(), text);
    }
    assert!(Error::Refused(0x1BEF_F8AB).to_string().contains("1beff8ab"));
    assert!(Since::now().seconds() >= 0.0);
}

/// An input whose id can't be written fails with it; a masked input that didn't complete has no masked run; a result
/// of an id the inputs no longer have goes.
#[test]
fn a_record_keeps_only_what_its_inputs_name() {
    let mut i = inputs(&[("T1 000", "3001", PLAIN, "")]);
    i.inputs[0].row = "0|0".into();
    let (r, _, _) = record(&i, Rc::new(adds), None, false);
    assert!(matches!(r, Err(Error::Case(..))));
    let i = inputs(&[("T1 000", "de00", "1000000 2001b840 2001b984 1 0 0 0", "")]);
    let fault = |r: &Record, _: Mode| {
        End::Fault(Fault {
            ipsr: 6,
            cfsr: 1 << 16,
            pc: r.regs[15],
            ..Fault::default()
        })
    };
    let r = record(&i, Rc::new(fault), None, false)
        .0
        .expect("the recording runs");
    assert!(r.results[0].masked.is_none());
    let mut old = r.clone();
    old.results[0].id = "T1 999".into();
    let (r, _, _) = record(&i, Rc::new(fault), Some(&old), false);
    assert_eq!(r.expect("the recording succeeds").results.len(), 1);
}

/// What recording `insn` with `model` fails with.
fn fails_with(insn: &str, model: fn(&Record, Mode) -> End) -> Error {
    let i = inputs(&[("T1 000", insn, PLAIN, "")]);
    record(&i, Rc::new(model), None, false)
        .0
        .expect_err("the recording fails")
}

/// A sleep or a lockup no handler recorded where it can't arise fails the record with the case's id.
#[test]
fn an_outcome_that_cant_arise_fails_with_the_cases_id() {
    let case = |why: &str| Error::Case("T1 000".into(), why.into());
    assert_eq!(
        fails_with("3001", |_, _| End::Sleep),
        case("Sleep on the Monitor route, where it can't arise")
    );
    assert_eq!(
        fails_with("3001", |_, _| End::HardLockup),
        case("Lockup on the Monitor route, where it can't arise")
    );
    assert_eq!(
        fails_with("bf30", |_, _| End::HardLockup),
        case("Lockup on the Bkpt route, where it can't arise")
    );
    assert_eq!(
        fails_with("be00", |_, _| End::Sleep),
        case("Sleep on the Bkpt route, where it can't arise")
    );
}

/// A run lost on its own route, and a fault of no known kind on its route or the careful path, fail the record with the
/// case's id.
#[test]
fn a_run_lost_on_its_own_route_or_an_unknown_fault_fails_with_the_cases_id() {
    let case = |why: &str| Error::Case("T1 000".into(), why.into());
    assert_eq!(
        fails_with("bf30", |_, _| End::Stuck),
        case("lost on its own route")
    );
    assert_eq!(
        fails_with("be00", |_, _| End::Redo),
        case("lost on its own route")
    );
    // Stuck on the DebugMonitor step, then a fault of no known kind on the careful path.
    let careful = |r: &Record, m: Mode| match m {
        Mode::Monitor => End::Stuck,
        _ => End::Fault(Fault {
            ipsr: 3,
            pc: r.regs[15],
            ..Fault::default()
        }),
    };
    assert!(matches!(fails_with("3001", careful), Error::Case(..)));
    let unknown = |r: &Record, _: Mode| {
        End::Fault(Fault {
            ipsr: 3,
            pc: r.regs[15],
            ..Fault::default()
        })
    };
    assert!(
        matches!(fails_with("3001", unknown), Error::Case(id, why) if id == "T1 000" && why.starts_with("a fault of no known kind"))
    );
}

/// The words of a core register write: `DCRDR` the value, then `DCRSR` with `REGWnR` and the register's REGSEL
/// [DDI0553 rB.z §D1.2.34 p.1513-1516].
fn reg_write(regsel: u32, v: u32) -> [(u32, u32); 2] {
    [(DCRDR, v), (DCRSR, REGWNR | regsel)]
}

/// The debugger's part of a careful halting run, the limits 0.
const CAREFUL: Step = Step {
    careful: true,
    limits: (0, 0),
};

/// The debug-register words the fake saw, without when.
fn words_of(log: &RefCell<Vec<(u32, u32, Since)>>) -> Vec<(u32, u32)> {
    log.borrow().iter().map(|&(a, v, _)| (a, v)).collect()
}

/// The debugger's words, as the Armv8-M ARM lays them out: the reset caught by `DEMCR.VC_CORERESET` [DDI0553 rB.z
/// §D1.2.37 p.1528] and requested by `AIRCR` with its key [DDI0553 rB.z §D1.2.3 p.1458], each `DHCSR` write with
/// its key and its control bits [DDI0553 rB.z §D1.2.39 p.1531-1537], `C_MASKINTS` set with `C_HALT` kept, then
/// changed only while halted [DDI0553 rB.z §D1.2.39 p.1536]; the registers by `DCRDR` and `DCRSR` (REGSEL 0x0F the
/// pc, 0x10 the xPSR with `EPSR.T` set, 0x14 CONTROL to PRIMASK, 0x0D SP, 0x1E and 0x1F the stack limits)
/// [DDI0553 rB.z §D1.2.34 p.1514-1516]; the NMI pended by `ICSR.PENDNMISET` [DDI0553 rB.z §D1.2.126 p.1675]. The
/// reset never runs the flash image; a halting run writes the case's limits other than 0, steps, reads the limits,
/// and clears those other than 0, a careful one reads SP too, a batch with halting debug off ends at a halt.
#[test]
fn the_debugger_writes_the_armv8m_words() {
    let i = inputs(&[("T1 000", "3001", PLAIN, ""), ("T1 001", "3002", PLAIN, "")]);
    let records: Vec<Record> = i
        .inputs
        .iter()
        .map(|x| crate::board::record_of(x, (0, 0)))
        .collect();
    let mut fake = Fake::new(Rc::new(adds));
    let log = Rc::clone(&fake.debug_writes);
    let mut b = Board::open(&mut fake, image()).expect("the board opens");
    let limited = Step {
        careful: false,
        limits: (0x2001_B000, 0x2001_B988),
    };
    b.batch(&records[..1], Mode::Halting, 0, &[limited])
        .expect("the batch runs");
    b.batch(&records[..1], Mode::Halting, 0, &[CAREFUL])
        .expect("the batch runs");
    b.batch(&records, Mode::Monitor, 0, &[Step::default(); 2])
        .expect("the batch runs");
    let counts = b.counts;
    b.release().expect("the board releases");
    assert!(!fake.flash_ran);
    assert_eq!((counts.resets, counts.batches, counts.steps), (1, 3, 2));
    let halt = [
        (DHCSR, KEY | C_DEBUGEN | C_HALT),
        (DHCSR, KEY | C_DEBUGEN | C_HALT | C_MASKINTS),
    ];
    let resume = (DHCSR, KEY | C_DEBUGEN | C_MASKINTS);
    let start = [reg_write(0x0F, 0x2003_0600), reg_write(0x10, T)].concat();
    let mut want = vec![
        (DHCSR, KEY | C_DEBUGEN | C_HALT),
        (DEMCR, VC_CORERESET),
        (AIRCR, VECTKEY_SYSRESETREQ),
        halt[1],
        (DEMCR, 0),
    ];
    want.extend(reg_write(0x10, T));
    want.extend(reg_write(0x14, 0));
    want.extend(reg_write(0x0F, 0x2003_0500));
    want.push(resume);
    // The plain halting run, then the careful one, which reads SP, in the stack window.
    want.extend(halting_words(limited));
    want.extend(halting_words(CAREFUL));
    // The batch with halting debug off.
    want.extend(&start);
    want.push((DHCSR, KEY));
    want.extend(halt);
    // The release.
    want.extend(halt);
    want.extend([(DEMCR, 0), (AIRCR, VECTKEY_SYSRESETREQ), (DHCSR, KEY)]);
    assert_eq!(words_of(&log), want);
}

/// The debugger's words of a halting run of `step` whose case the fake leaves its limits: the batch's start, the resume
/// to the BKPT, the case's limits written where they aren't 0, the step, SP read on the careful path, the limits read and
/// set to 0 where they aren't, and the NMI's collect.
fn halting_words(step: Step) -> Vec<(u32, u32)> {
    let resume = (DHCSR, KEY | C_DEBUGEN | C_MASKINTS);
    let mut want = [reg_write(0x0F, 0x2003_0600), reg_write(0x10, T)].concat();
    want.push(resume);
    let limited = step.limits != (0, 0);
    if limited {
        want.extend(reg_write(0x1E, step.limits.0));
        want.extend(reg_write(0x1F, step.limits.1));
    }
    want.push((DHCSR, KEY | C_DEBUGEN | C_STEP | C_MASKINTS));
    if step.careful {
        want.push((DCRSR, 0x0D));
    }
    want.extend([(DCRSR, 0x1E), (DCRSR, 0x1F)]);
    if limited {
        want.extend(reg_write(0x1E, 0));
        want.extend(reg_write(0x1F, 0));
    }
    want.extend([(ICSR, PENDNMISET), resume]);
    want
}

/// A careful run whose SP is too near the data window's start for the 0x24 bytes under it goes to the mailbox: the
/// case's SP, and SP set to the gate's scratch.
#[test]
fn an_sp_too_near_the_windows_start_goes_to_the_mailbox() {
    let i = inputs(&[("T1 000", "3001", PLAIN, "")]);
    let rec = crate::board::record_of(&i.inputs[0], (0, 0));
    let mut fake = Fake::new(Rc::new(adds));
    fake.quirks = WILD_SP;
    fake.wild_sp = layout::DATA + 0x20;
    let log = Rc::clone(&fake.debug_writes);
    let mut b = Board::open(&mut fake, image()).expect("the board opens");
    let image = image();
    b.batch(&[rec], Mode::Halting, 0, &[CAREFUL])
        .expect("the batch runs");
    drop(b);
    let w = words_of(&log);
    let at = w
        .iter()
        .position(|x| *x == (DCRSR, 0x0D))
        .expect("the register write is recorded");
    assert_eq!(w[at + 1..at + 3], reg_write(0x0D, image.scratch_top));
    let mailbox = image.launch + 108;
    assert_eq!(
        (fake.word(mailbox), fake.word(mailbox + 4)),
        (1, layout::DATA + 0x20)
    );
}

/// A batch with halting debug off waits 30 ms and 5 ms a record for the runner before it calls a run stuck; a runner
/// still running is polled until it's done.
#[test]
fn a_batch_waits_for_its_runner() {
    let lines: Vec<(String, String)> = (0..30)
        .map(|n| (format!("T1 {n:03}"), format!("{:x}", 0x3001 + n)))
        .collect();
    let refs: Vec<(&str, &str, &str, &str)> = lines
        .iter()
        .map(|(id, insn)| (id.as_str(), insn.as_str(), PLAIN, ""))
        .collect();
    let i = inputs(&refs);
    let records: Vec<Record> = i
        .inputs
        .iter()
        .map(|x| crate::board::record_of(x, (0, 0)))
        .collect();
    let last = records[29].insn;
    let model = move |r: &Record, m: Mode| {
        if r.insn == last {
            End::Stuck
        } else {
            adds(r, m)
        }
    };
    let mut fake = Fake::new(Rc::new(model));
    let log = Rc::clone(&fake.debug_writes);
    let mut b = Board::open(&mut fake, image()).expect("the board opens");
    let got = b
        .batch(&records, Mode::Monitor, 0, &[Step::default(); 30])
        .expect("the batch runs");
    assert!(matches!(got[29], Got::Lost(_)), "{:?}", got[29]);
    let log = log.borrow();
    let off = log
        .iter()
        .position(|&(a, v, _)| (a, v) == (DHCSR, KEY))
        .expect("the key write is logged");
    let waited = Duration::from_secs_f64(log[off].2.seconds() - log[off + 1].2.seconds());
    assert!(
        waited >= Duration::from_millis(180) && waited < Duration::from_millis(600),
        "{waited:?}"
    );
    let mut fake = Fake::new(Rc::new(adds));
    fake.slow = 3;
    let mut b = Board::open(&mut fake, image()).expect("the board opens");
    let got = b
        .batch(&records[..1], Mode::Monitor, 0, &[Step::default()])
        .expect("the batch runs");
    assert!(
        matches!(got[..], [Got::Run(Owned::Final { .. }, _)]),
        "{got:?}"
    );
    assert_eq!(b.counts.resets, 1);
}

/// A runner's error says the words of its diagnosis, after the header.
#[test]
fn a_runners_error_says_its_diagnosis() {
    let i = inputs(&[("T1 000", "3001", PLAIN, "")]);
    let mut fake = Fake::new(Rc::new(adds));
    fake.quirks = ERROR_HEADER;
    let e = record_on(&mut fake, &i, false)
        .expect_err("the recording fails")
        .to_string();
    let diag: Vec<String> = (0xD0..0xDA).map(|w| format!("{w:08x}")).collect();
    assert!(e.ends_with(&format!("[{}]", diag.join(", "))), "{e}");
}

/// A BKPT's `HardFault` is the BKPT only with `HFSR.DEBUGEVT`, an SVC's only with `HFSR.FORCED` [DDI0553 rB.z §D1.2.123 p.1671];
/// the BKPT's encoding with another fault is that fault.
#[test]
fn a_hardfault_is_a_bkpt_or_an_svc_only_by_its_hfsr() {
    let undef = Fault {
        ipsr: 6,
        cfsr: 1 << 16,
        ..Fault::default()
    };
    assert_eq!(
        classify(&undef, Insn::Narrow(0xBE00)),
        Ok(Exception::UndefInstr)
    );
    let unforced = Fault {
        ipsr: 3,
        ..Fault::default()
    };
    assert!(classify(&unforced, Insn::Narrow(0xDF01)).is_err());
}

/// A completed run's CONTROL, PRIMASK, FAULTMASK, and BASEPRI come from the record's word of them; the bytes under SP
/// the host read count only where the collect's frame covered them.
#[test]
fn an_outcome_takes_the_masks_word_and_the_frames_bytes() {
    let i = inputs(&[("T1 000", "3001", PLAIN, "")]);
    let input = &i.inputs[0];
    let extra = 2 | 1 << 8 | 1 << 16 | 0x20 << 24;
    let o = Owned::Final {
        frame: 0,
        mask: 1 << 19,
        values: vec![extra],
        bytes: vec![],
    };
    let Ok(Outcome::Final(f)) = crate::board::outcome(input, (0, 0), &o, &Seen::default()) else {
        panic!()
    };
    assert_eq!(
        (f.control, f.primask, f.faultmask, f.basepri),
        (2, 1, 1, 0x20)
    );
    let sp = 0x2001_B840;
    let frame = sp - 0x20;
    let seen = Seen {
        frame: Some((sp - 0x24, vec![0xEE; 0x24])),
        limits: None,
    };
    let o = Owned::Final {
        frame,
        mask: 0,
        values: vec![],
        bytes: vec![],
    };
    let Ok(Outcome::Final(f)) = crate::board::outcome(input, (0, 0), &o, &seen) else {
        panic!()
    };
    let bytes: Vec<u32> = f
        .writes
        .iter()
        .flat_map(|w| (w.addr..).take(w.data.len()))
        .collect();
    assert!(
        !bytes.is_empty() && bytes.iter().all(|a| (frame..sp).contains(a)),
        "{bytes:x?}"
    );
}

/// An image's loaded segment may follow another program header, and its symbol table may come before its string table.
#[test]
fn an_images_segment_and_symbols_may_come_anywhere() {
    let mut b = elf("");
    let first: Vec<u8> = b[52..84].to_vec();
    b[84..116].copy_from_slice(&first);
    put32(&mut b, 52, 6);
    let mut sections = b[440..480].to_vec();
    sections.extend_from_slice(&b[400..440]);
    b[400..480].copy_from_slice(&sections);
    put32(&mut b, 400 + 24, 1);
    let image = Image::parse(&b).expect("the image parses");
    assert_eq!(image.segments, [(0x2003_0000, vec![1, 2, 3, 4])]);
    assert_eq!(image.reset_entry, 0x2003_0500);
}

/// The self-test takes a line's masked outcome where its masks aren't 0, else its plain one; an outcome other than a
/// lockup isn't one.
#[test]
fn the_selftest_takes_the_outcome_its_masks_name() {
    let text = "I|TEST|armv8m.main+dsp\nenc=T1,i=000,insn=3001,r0=0,r1=0,r2=0,r3=0,r4=0,r5=0,r6=0,r7=0,r8=0,r9=0,r10=0,r11=0,r12=0,r14=0,r15=20008000,xpsr=1000000,primask=1,faultmask=1\n";
    let inputs = InputFile::parse(text).expect("the inputs parse");
    let mut fake = Fake::new(Rc::new(adds));
    let mut b = Board::open(&mut fake, image()).expect("the board opens");
    let (results, _) = b
        .record(&Request {
            inputs: &inputs,
            old: None,
            all: true,
            verify: false,
        })
        .expect("the recording run succeeds");
    let r = &results.results[0];
    let masked = r.masked.clone().expect("the masked outcome exists");
    assert_ne!(masked, r.plain);
    for (masks, outcome) in [((1, 1), masked), ((0, 0), r.plain.clone())] {
        let expected = ExpectedFile {
            class: "TEST".into(),
            lines: vec![Expected {
                id: "T1 000".into(),
                masks,
                outcome,
            }],
        };
        let expected = expected.to_text(&inputs).expect("the file renders");
        assert_eq!(
            selftest_of(&mut b, text, &expected),
            Ok(vec![]),
            "{masks:?}"
        );
    }
    assert!(!is_lockup(&Outcome::Exception(Exception::Bkpt)));
}

/// A record's halting run reads SP only where the case is near it: a masked `ADDS` runs on the debugger without the
/// careful path's `DCRSR` read of SP (REGSEL 0x0D) [DDI0553 rB.z §D1.2.34 p.1514].
#[test]
fn a_halting_run_away_from_sp_reads_no_sp() {
    let i = inputs(&[("T1 000", "3001", "1000000 2001b840 2001b984 1 1 0 0", "")]);
    let mut fake = Fake::new(Rc::new(adds));
    let log = Rc::clone(&fake.debug_writes);
    let r = record_on(&mut fake, &i, false).expect("the recording runs");
    assert!(r.results[0].masked.is_some());
    let w = words_of(&log);
    assert!(w.contains(&(DHCSR, KEY | C_DEBUGEN | C_STEP | C_MASKINTS)));
    assert!(!w.contains(&(DCRSR, 0x0D)), "{w:x?}");
}

/// A halting run's outcome has the limits the debugger read after its step, a run it didn't step the input's; a case
/// with a limit takes the debugger's step, which writes the case's limits before the step and clears them after it.
#[test]
fn an_outcome_has_the_limits_the_debugger_read() {
    let mut input = inputs(&[("T1 000", "3001", PLAIN, "")]).inputs.remove(0);
    input.state.msplim = 0x2001_B000;
    input.state.psplim = 0x2001_B988;
    let owned = Owned::Final {
        frame: 0,
        mask: 0,
        values: vec![],
        bytes: vec![],
    };
    let limits = |seen: &Seen| match crate::board::outcome(&input, (0, 0), &owned, seen) {
        Ok(Outcome::Final(end)) => (end.msplim, end.psplim),
        other => panic!("{other:?}"),
    };
    assert_eq!(limits(&Seen::default()), (0x2001_B000, 0x2001_B988));
    let seen = Seen {
        frame: None,
        limits: Some((8, 0x10)),
    };
    assert_eq!(limits(&seen), (8, 0x10));
    let file = InputFile {
        class: "TEST".into(),
        inputs: vec![input],
    };
    let mut fake = Fake::new(Rc::new(adds));
    let log = Rc::clone(&fake.debug_writes);
    let recorded = record_on(&mut fake, &file, false).expect("the recording runs");
    let Outcome::Final(end) = &recorded.results[0].plain else {
        panic!("{:?}", recorded.results[0].plain)
    };
    assert_eq!((end.msplim, end.psplim), (0x2001_B000, 0x2001_B988));
    let words = words_of(&log);
    let step = words
        .iter()
        .position(|&(at, v)| at == DHCSR && v & C_STEP != 0)
        .expect("the run is stepped");
    let written = [reg_write(0x1E, 0x2001_B000), reg_write(0x1F, 0x2001_B988)].concat();
    assert_eq!(words[step - 4..step], written);
    let cleared = [reg_write(0x1E, 0), reg_write(0x1F, 0)].concat();
    assert_eq!(words[step + 3..step + 7], cleared);
}

/// A port error in the write, the read, or the clear of a case's limits fails the record.
#[test]
fn a_port_error_around_the_limits_fails_the_record() {
    let mut input = inputs(&[("T1 000", "3001", PLAIN, "")]).inputs.remove(0);
    input.state.msplim = 0x2001_B000;
    input.state.psplim = 0x2001_B988;
    let file = InputFile {
        class: "TEST".into(),
        inputs: vec![input],
    };
    fails_at_each_access(&file, ADDS);
}
