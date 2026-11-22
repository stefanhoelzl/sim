//! Unicorn adapter: conformance cases plus Unicorn-specific fault paths; the `l1` binary end to end.

use std::cell::Cell;
use std::process::Command;

use oracle_unicorn::l1::{
    Engine, Mode, RegisterARM, UcEngine, UnicornOracle, create_engine, uc_error,
};
use sim_harness::l1::conformance;
use sim_harness::l1::oracle::{Access, InstrOracle, OracleError, layout};

/// Delegates to a real engine but fails the `fail_at`-th call (runs included); optionally reports a
/// fake write outside RAM.
struct Faulty {
    inner: UcEngine,
    calls: Cell<usize>,
    fail_at: usize,
    fake_write: bool,
    acc: Vec<Access>,
}

impl Faulty {
    fn tick(&self) -> Result<(), uc_error> {
        let n = self.calls.get();
        self.calls.set(n + 1);
        if n == self.fail_at {
            Err(uc_error::NOMEM)
        } else {
            Ok(())
        }
    }
}

impl Engine for Faulty {
    fn write_mem(&mut self, addr: u32, data: &[u8]) -> Result<(), uc_error> {
        self.tick()?;
        self.inner.write_mem(addr, data)
    }
    fn read_mem(&self, addr: u32, len: usize) -> Result<Vec<u8>, uc_error> {
        self.tick()?;
        self.inner.read_mem(addr, len)
    }
    fn write_reg(&mut self, reg: RegisterARM, value: u32) -> Result<(), uc_error> {
        self.tick()?;
        self.inner.write_reg(reg, value)
    }
    fn read_reg(&self, reg: RegisterARM) -> Result<u32, uc_error> {
        self.tick()?;
        self.inner.read_reg(reg)
    }
    fn run(&mut self, pc: u32, len: u64) -> Result<(Result<(), uc_error>, Option<u32>), uc_error> {
        self.tick()?;
        let r = self.inner.run(pc, len)?;
        self.acc = self.inner.accesses().to_vec();
        if self.fake_write {
            self.acc.push(Access {
                addr: 0x2000_0000,
                size: 4,
                write: true,
            });
        }
        Ok(r)
    }
    fn accesses(&self) -> &[Access] {
        &self.acc
    }
}

fn faulty(fail_at: usize, fake_write: bool) -> Result<UnicornOracle, uc_error> {
    let inner = create_engine(Mode::THUMB | Mode::MCLASS, 11)?;
    Ok(UnicornOracle::with_engine(Faulty {
        inner,
        calls: Cell::new(0),
        fail_at,
        fake_write,
        acc: vec![],
    }))
}

#[test]
fn every_engine_failure_surfaces_as_an_error() {
    let cases = conformance::cases();
    // STR then LDR: the second step zeroes the first one's writes, then reads a memory block
    let (store, load) = (&cases[1], &cases[2]);
    let mut load_with_block = load.init.clone();
    load_with_block.mem = store.init.mem.clone();
    let mut failures = 0;
    for fail_at in 0..120 {
        let mut u = faulty(fail_at, false).unwrap();
        let first = u.step(&store.init, &store.insn);
        match first.and_then(|_| u.step(&load_with_block, &load.insn)) {
            Ok(_) => assert!(fail_at > 60, "{fail_at}: no failure injected"),
            Err(e) => {
                assert!(e.to_string().contains("NOMEM"), "{e}");
                failures += 1;
            }
        }
    }
    assert!(failures > 60, "{failures}");
    let mut u = faulty(usize::MAX, true).unwrap();
    for _ in 0..2 {
        assert_eq!(u.step(&store.init, &store.insn), Ok(store.expect.clone()));
    }
    assert!(format!("{u:?}").contains("536870912"));
}
use oracle_unicorn::l1::oracles;
use sim_harness::l1::probe;
use sim_harness::l1::state::{
    CpuSnapshot, Exception, Exclusive, FinalState, FixedContext, FpState, Outcome, XPSR_T,
};
use sim_harness::l1::vector::{FORMAT_FP, Vector, VectorFile, insn_bytes};

fn snapshot(r1: u32) -> CpuSnapshot {
    let mut regs = [0; 16];
    regs[1] = r1;
    regs[13] = layout::STACK_TOP - 0x100;
    regs[15] = layout::CODE;
    CpuSnapshot {
        regs,
        xpsr: XPSR_T,
        mem: vec![],
        exclusive: None,
        fp: None,
        fixed: None,
    }
}

#[test]
fn passes_the_conformance_cases_twice() {
    let mut u = UnicornOracle::new().unwrap();
    assert_eq!(u.name(), "unicorn");
    assert!(format!("{u:?}").starts_with("UnicornOracle"));
    let n = conformance::cases().len();
    assert_eq!(conformance::check(&mut u), Ok(n));
    assert_eq!(conformance::check(&mut u), Ok(n));
}

#[test]
fn unicorn_faults_map_to_exceptions() {
    let mut u = UnicornOracle::new().unwrap();
    // LDR r0, [r1] from unmapped memory
    assert_eq!(
        u.step(&snapshot(0x2000_0000), &[0x08, 0x68]),
        Ok(Outcome::Exception(Exception::BusFault))
    );
    // LDREX r0, [r1] at an unaligned address: QEMU 5 raises a data abort
    assert_eq!(
        u.step(&snapshot(layout::DATA + 2), &[0x51, 0xe8, 0x00, 0x0f]),
        Ok(Outcome::Exception(Exception::Unaligned))
    );
}

#[test]
fn stores_are_traced() {
    let mut u = UnicornOracle::new().unwrap();
    // LDR r0, [r1] from unmapped memory: no access traced
    u.step(&snapshot(0x2000_0000), &[0x08, 0x68]).unwrap();
    let accesses = u.accesses().unwrap().to_vec();
    // STR r1, [r1]: the write is traced
    let mut store = snapshot(layout::DATA);
    store.mem = vec![sim_harness::l1::state::MemBlock {
        addr: layout::DATA,
        data: vec![0; 4],
    }];
    assert!(matches!(
        u.step(&store, &[0x09, 0x60]),
        Ok(Outcome::Final(_))
    ));
    assert_eq!(accesses.len(), 0);
    assert_eq!(u.accesses().unwrap().len(), 1);
    assert!(u.accesses().unwrap()[0].write);
}

#[test]
fn an_exclusive_monitor_outside_memory_fails_the_prelude() {
    let mut u = UnicornOracle::new().unwrap();
    let bad = CpuSnapshot {
        exclusive: Some(Exclusive {
            addr: 0x2000_0000,
            size: 4,
        }),
        ..snapshot(0)
    };
    assert!(
        matches!(u.step(&bad, &[0x08, 0x68]), Err(OracleError::Engine(m)) if m.contains("prelude"))
    );
}

#[test]
fn l1_binary_generates_and_checks() {
    let root = std::env::temp_dir().join(format!("sim-l1-bin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let l1 = env!("CARGO_BIN_EXE_l1");
    let run = |args: &[&str]| {
        let out = Command::new(l1).args(args).output().unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    };
    let root_arg = root.to_str().unwrap();
    let (code, out) = run(&[
        "gen",
        "--class",
        "divide,ldst_dual",
        "--count",
        "10",
        "--root",
        root_arg,
    ]);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("gen divide: 10 vectors"), "{out}");
    let (code, out) = run(&["check", "--root", root_arg]);
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.ends_with("OK l1 check: 20 vectors, 0 failures\n"),
        "{out}"
    );
    assert_eq!(run(&["list"]).0, Some(0));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn engine_creation_failures() {
    assert_eq!(create_engine(Mode::MODE_64, 0).err(), Some(uc_error::MODE));
    assert!(create_engine(Mode::THUMB | Mode::MCLASS, 9999).is_err());
}

fn insn(text: &str) -> Vec<u8> {
    insn_bytes(text).unwrap_or_else(|e| panic!("bad instruction text {text:?}: {e:?}"))
}

/// S<n> = `0x1000_0000` | n, except S2 = 1.0 and S4 = 2.0; FPSCR = FZ | DN.
fn fp_state() -> FpState {
    let mut s = [0; 32];
    for (n, word) in (0..).zip(&mut s) {
        *word = 0x1000_0000 | n;
    }
    s[2] = 0x3F80_0000;
    s[4] = 0x4000_0000;
    FpState {
        s,
        fpscr: 0x0300_0000,
    }
}

fn with_fp() -> CpuSnapshot {
    CpuSnapshot {
        fp: Some(fp_state()),
        ..snapshot(0)
    }
}

fn with_fixed(init: CpuSnapshot, fixed: FixedContext) -> CpuSnapshot {
    CpuSnapshot {
        fixed: Some(fixed),
        ..init
    }
}

fn completed(outcome: Outcome) -> FinalState {
    match outcome {
        Outcome::Final(fin) => *fin,
        Outcome::Exception(e) => panic!("exception {e:?}"),
    }
}

#[test]
fn fp_registers_map_to_s_registers_and_come_back() {
    let mut u = UnicornOracle::new().unwrap();
    // VADD.F32 s0, s2, s4: only s0 changes, FPSCR (FZ, DN, no flags) stays
    let fin = completed(u.step(&with_fp(), &insn("ee31 0a02")).unwrap());
    let mut want = fp_state();
    want.s[0] = 0x4040_0000;
    assert_eq!(fin.fp, Some(want));
    // VMOV r0, s31 / VMRS r0, FPSCR: the registers reach the instruction
    let fin = completed(u.step(&with_fp(), &insn("ee1f 0a90")).unwrap());
    assert_eq!((fin.regs[0], fin.fp), (0x1000_001F, Some(fp_state())));
    let fin = completed(u.step(&with_fp(), &insn("eef1 0a10")).unwrap());
    assert_eq!(fin.regs[0], 0x0300_0000);
}

#[test]
fn an_inactive_fp_context_takes_fpscr_from_a_zero_fpdscr() {
    let mut u = UnicornOracle::new().unwrap();
    let inactive = FixedContext {
        control_fpca: Some(false),
        fpdscr: Some(0x0400_0000),
        ..FixedContext::default()
    };
    // Unicorn cannot set FPDSCR: the new context's FPSCR is its reset value, not the requested one
    let init = with_fixed(with_fp(), inactive);
    let fin = completed(u.step(&init, &insn("ee10 0a10")).unwrap());
    assert_eq!(fin.fp.map(|fp| fp.fpscr), Some(0));
    // the active context of the next step keeps its own FPSCR
    let fin = completed(u.step(&with_fp(), &insn("ee10 0a10")).unwrap());
    assert_eq!(fin.fp, Some(fp_state()));
}

#[test]
fn unicorn_ignores_cpacr_so_nocp_cannot_be_produced() {
    let mut u = UnicornOracle::new().unwrap();
    let off = with_fixed(
        with_fp(),
        FixedContext {
            cpacr: Some(0),
            ..FixedContext::default()
        },
    );
    assert!(matches!(
        u.step(&off, &insn("ee31 0a02")),
        Ok(Outcome::Final(_))
    ));
    // the format 1 context has CPACR = 0 as well
    assert!(matches!(
        u.step(&snapshot(0), &insn("ee31 0a02")),
        Ok(Outcome::Final(_))
    ));
}

#[test]
fn the_stack_limit_applies_only_in_the_context_that_sets_it() {
    const LIMIT: u32 = layout::STACK_TOP - 0x800;
    let mut u = UnicornOracle::new().unwrap();
    let sub_sp = insn("b082");
    let mut limited = with_fixed(
        snapshot(0),
        FixedContext {
            msplim: Some(LIMIT),
            ..FixedContext::default()
        },
    );
    limited.regs[13] = LIMIT + 8;
    assert!(matches!(u.step(&limited, &sub_sp), Ok(Outcome::Final(_))));
    limited.regs[13] = LIMIT + 4;
    assert_eq!(
        u.step(&limited, &sub_sp),
        Ok(Outcome::Exception(Exception::StackOverflow))
    );
    // no limit in a plain context, also right after a step that left the limit set
    let mut unlimited = snapshot(0);
    unlimited.regs[13] = LIMIT + 4;
    limited.regs[13] = LIMIT + 8;
    assert!(matches!(u.step(&limited, &sub_sp), Ok(Outcome::Final(_))));
    assert!(matches!(u.step(&unlimited, &sub_sp), Ok(Outcome::Final(_))));
}

/// The oracles agree on every probe except the ones that need a register Unicorn cannot set (CPACR = 0,
/// FPDSCR), where QEMU answers as the architecture says and Unicorn as if CPACR were full and FPDSCR zero.
#[test]
fn the_probes_agree_except_where_unicorn_cannot_set_the_context() {
    let mut both = oracles().unwrap();
    let cases = probe::cases();
    let answers = probe::run(&mut both, &cases);
    let mut differing = Vec::new();
    for (case, answer) in cases.iter().zip(&answers) {
        let unicorn_blind = case.group == "ExecuteFPCheck"
            || (case.group == "NOCP" && case.init.context().cpacr == 0)
            || (case.group == "context readback" && case.insn == "6808");
        assert_eq!(
            !probe::agree(answer),
            unicorn_blind,
            "{}: {answer:?}",
            case.question
        );
        if unicorn_blind {
            differing.push(case.question.clone());
        }
    }
    assert_eq!(differing.len(), 9, "{differing:?}");
    // what QEMU answers where the design assumed NOCP and a context readback
    let qemu = |question: &str| {
        let at = cases
            .iter()
            .position(|c| c.question.starts_with(question))
            .unwrap();
        answers[at][1].clone()
    };
    assert_eq!(
        qemu("VADD.F64 d0, d1, d2 (no double precision on the M33), CPACR = 0"),
        "no_cp"
    );
    assert_eq!(
        qemu("VCVTB.F32.F16 s0, s0 (half-precision conversion), CPACR = 0"),
        "no_cp"
    );
    assert_eq!(qemu("MCR p0, CPACR = 0"), "no_cp");
    assert_eq!(qemu("MCR p8, CPACR full"), "no_cp");
    assert_eq!(qemu("LDR r0, [r1] from FPDSCR"), "completed r0=0x4000000");
}

#[test]
fn l1_binary_replays_format_2_files_and_writes_the_probe_report() {
    let root = std::env::temp_dir().join(format!("sim-l1-fp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("thumb")).unwrap();
    // VADD.F32 s0, s2, s4 from the format 2 default context (CPACR full, FPCA = 1)
    let init = with_fp();
    let mut regs = init.regs;
    regs[15] += 4;
    let mut fp = fp_state();
    fp.s[0] = 0x4040_0000;
    let outcome = Outcome::Final(Box::new(FinalState {
        regs,
        xpsr: XPSR_T,
        writes: vec![],
        fp: Some(fp),
    }));
    let file = VectorFile {
        format: FORMAT_FP,
        class: "fp_arith".into(),
        isa: "armv8m.main+dsp+fp".into(),
        seed: 1,
        oracles: vec!["unicorn".into(), "qemu".into()],
        tests: vec![Vector {
            name: "fp_arith/0000 VADD_T2 ee31 0a02".into(),
            encoding: "VADD_T2".into(),
            insn: "ee31 0a02".into(),
            initial: init,
            outcome,
        }],
    };
    std::fs::write(root.join("thumb/fp_arith.json"), file.to_json().unwrap()).unwrap();
    let l1 = env!("CARGO_BIN_EXE_l1");
    let run = |args: &[&str]| {
        let out = Command::new(l1).args(args).output().unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    };
    let root_arg = root.to_str().unwrap();
    let (code, out) = run(&["check", "--root", root_arg]);
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.ends_with("OK l1 check: 1 vectors, 0 failures\n"),
        "{out}"
    );
    let report = root.join("probe.md");
    let (code, out) = run(&["probe", "--out", report.to_str().unwrap()]);
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.contains("50 cases on unicorn + qemu, 9 with differing answers"),
        "{out}"
    );
    let text = std::fs::read_to_string(report).unwrap();
    assert!(text.contains("| Group | Question | Insn | Expects | unicorn | qemu | Verdict |"));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn every_engine_failure_in_a_step_with_fp_state_and_context_surfaces() {
    let init = with_fixed(
        with_fp(),
        FixedContext {
            msplim: Some(0x2000_0100),
            ..FixedContext::default()
        },
    );
    let vadd = insn("ee31 0a02");
    let mut fail_at = 0;
    loop {
        let mut u = faulty(fail_at, false).unwrap();
        match u.step(&init, &vadd) {
            Err(e) => assert!(e.to_string().contains("NOMEM"), "{fail_at}: {e}"),
            Ok(outcome) => {
                assert!(completed(outcome).fp.is_some());
                break;
            }
        }
        fail_at += 1;
    }
    assert!(fail_at > 100, "{fail_at}");
}
