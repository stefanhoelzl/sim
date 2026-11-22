//! QEMU 11 adapter against the real `qemu-system-arm` of the dev container.

use sim_harness::l1::conformance;
use sim_harness::l1::oracle::{InstrOracle, OracleError, layout};
use sim_harness::l1::qemu::{QemuConfig, QemuOracle};
use sim_harness::l1::state::{
    CpuSnapshot, Exception, Exclusive, FinalState, FixedContext, FpState, Outcome, XPSR_T,
};
use sim_harness::l1::vector::insn_bytes;

/// Needs `qemu-system-arm` in `PATH` (run inside `./x env`).
fn qemu() -> Result<QemuOracle, OracleError> {
    QemuOracle::spawn(&QemuConfig::default())
}

#[test]
fn passes_the_conformance_cases_twice() {
    let mut q = qemu().unwrap();
    assert_eq!(q.name(), "qemu");
    let n = conformance::cases().len();
    assert_eq!(conformance::check(&mut q), Ok(n));
    assert_eq!(conformance::check(&mut q), Ok(n));
}

#[test]
fn unaligned_ldrd_is_a_usage_fault_and_bad_prelude_is_an_error() {
    let mut q = qemu().unwrap();
    let mut regs = [0; 16];
    regs[1] = layout::DATA + 2;
    regs[13] = layout::STACK_TOP - 0x100;
    regs[15] = layout::CODE;
    let ldrd = [0xd1, 0xe9, 0x00, 0x23];
    let snap = CpuSnapshot {
        regs,
        xpsr: XPSR_T,
        mem: vec![],
        exclusive: None,
        fp: None,
        fixed: None,
    };
    assert_eq!(
        q.step(&snap, &ldrd),
        Ok(Outcome::Exception(Exception::Unaligned))
    );
    let bad = CpuSnapshot {
        exclusive: Some(Exclusive {
            addr: layout::DATA + 1,
            size: 4,
        }),
        ..snap.clone()
    };
    assert!(matches!(q.step(&bad, &ldrd), Err(OracleError::Protocol(m)) if m.contains("prelude")));
    assert_eq!(conformance::check(&mut q), Ok(conformance::cases().len()));
}

fn insn(text: &str) -> Vec<u8> {
    insn_bytes(text).unwrap_or_else(|e| panic!("bad instruction text {text:?}: {e:?}"))
}

fn plain() -> CpuSnapshot {
    let mut regs = [0; 16];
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
        ..plain()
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

/// r0 after `LDR r0, [r1]` with r1 = `addr` (a system control space register), from `init`.
fn load_word(q: &mut QemuOracle, init: &CpuSnapshot, addr: u32) -> u32 {
    let mut init = init.clone();
    init.regs[1] = addr;
    completed(
        q.step(&init, &insn("6808"))
            .unwrap_or_else(|e| panic!("step failed: {e:?}")),
    )
    .regs[0]
}

#[test]
fn fp_registers_map_to_s_registers_and_come_back() {
    let mut q = qemu().unwrap();
    // VADD.F32 s0, s2, s4: only s0 changes, FPSCR (FZ, DN, no flags) stays
    let fin = completed(q.step(&with_fp(), &insn("ee31 0a02")).unwrap());
    let mut want = fp_state();
    want.s[0] = 0x4040_0000;
    assert_eq!(fin.fp, Some(want));
    // VMOV r0, s31 / VMRS r0, FPSCR: the registers reach the instruction
    let fin = completed(q.step(&with_fp(), &insn("ee1f 0a90")).unwrap());
    assert_eq!((fin.regs[0], fin.fp), (0x1000_001F, Some(fp_state())));
    let fin = completed(q.step(&with_fp(), &insn("eef1 0a10")).unwrap());
    assert_eq!(fin.regs[0], 0x0300_0000);
}

#[test]
fn an_inactive_fp_context_takes_fpscr_from_fpdscr() {
    let mut q = qemu().unwrap();
    let inactive = FixedContext {
        control_fpca: Some(false),
        fpdscr: Some(0x0400_0000),
        ..FixedContext::default()
    };
    let init = with_fixed(with_fp(), inactive);
    // VMOV r0, s0
    let fin = completed(q.step(&init, &insn("ee10 0a10")).unwrap());
    assert_eq!(fin.fp.map(|fp| fp.fpscr), Some(0x0400_0000));
    // the active context of the next step keeps its own FPSCR
    let fin = completed(q.step(&with_fp(), &insn("ee10 0a10")).unwrap());
    assert_eq!(fin.fp, Some(fp_state()));
}

#[test]
fn cpacr_zero_is_no_cp_and_the_next_step_gets_its_own_context() {
    let mut q = qemu().unwrap();
    let off = with_fixed(
        with_fp(),
        FixedContext {
            cpacr: Some(0),
            ..FixedContext::default()
        },
    );
    let vadd = insn("ee31 0a02");
    assert_eq!(q.step(&off, &vadd), Ok(Outcome::Exception(Exception::NoCp)));
    assert!(matches!(q.step(&with_fp(), &vadd), Ok(Outcome::Final(_))));
    assert_eq!(
        q.step(&plain(), &vadd),
        Ok(Outcome::Exception(Exception::NoCp))
    );
}

#[test]
fn context_registers_are_written_and_restored() {
    const CPACR: u32 = 0xE000_ED88;
    const FPDSCR: u32 = 0xE000_EF3C;
    let mut q = qemu().unwrap();
    assert_eq!(load_word(&mut q, &plain(), CPACR), 0);
    assert_eq!(load_word(&mut q, &with_fp(), CPACR), 0x00F0_0000);
    let fixed = FixedContext {
        fpdscr: Some(0x0400_0000),
        ..FixedContext::default()
    };
    let init = with_fixed(plain(), fixed);
    assert_eq!(load_word(&mut q, &init, FPDSCR), 0x0400_0000);
    // the plain context follows: FPDSCR is back at its reset value
    assert_eq!(load_word(&mut q, &plain(), FPDSCR), 0);
}

#[test]
fn the_stack_limit_applies_only_in_the_context_that_sets_it() {
    const LIMIT: u32 = layout::STACK_TOP - 0x800;
    let mut q = qemu().unwrap();
    let sub_sp = insn("b082");
    let mut limited = with_fixed(
        plain(),
        FixedContext {
            msplim: Some(LIMIT),
            ..FixedContext::default()
        },
    );
    limited.regs[13] = LIMIT + 8;
    assert!(matches!(q.step(&limited, &sub_sp), Ok(Outcome::Final(_))));
    limited.regs[13] = LIMIT + 4;
    assert_eq!(
        q.step(&limited, &sub_sp),
        Ok(Outcome::Exception(Exception::StackOverflow))
    );
    // no limit in a plain context, also right after a step that left the limit set
    let mut unlimited = plain();
    unlimited.regs[13] = LIMIT + 4;
    limited.regs[13] = LIMIT + 8;
    assert!(matches!(q.step(&limited, &sub_sp), Ok(Outcome::Final(_))));
    assert!(matches!(q.step(&unlimited, &sub_sp), Ok(Outcome::Final(_))));
}

#[test]
fn spawn_failures() {
    let cfg = |binary: &str, connect_attempts| QemuConfig {
        binary: binary.into(),
        connect_attempts,
        ..QemuConfig::default()
    };
    let err = |c: &QemuConfig| QemuOracle::spawn(c).unwrap_err().to_string();
    assert!(err(&cfg("/nonexistent/qemu", 1)).contains("/nonexistent/qemu"));
    assert!(err(&cfg("true", 300)).contains("exited early"));
    assert!(err(&cfg("sleep", 0)).contains("did not open"));
    let no_tmp = QemuConfig {
        tmp: "/dev/null".into(),
        ..QemuConfig::default()
    };
    assert!(err(&no_tmp).starts_with("oracle I/O"));
    let no_timeout = QemuConfig {
        timeout: std::time::Duration::ZERO,
        ..QemuConfig::default()
    };
    assert!(err(&no_timeout).starts_with("oracle I/O"));
}
