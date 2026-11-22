//! Hand-checked cases every instruction oracle must reproduce (adapter self-test).
//!
//! They exercise the
//! adapter mechanics rather than instruction coverage: flags, memory writes, zeroing of memory written by
//! an earlier step, the exclusive-monitor prelude, ITSTATE inside an IT block, faults followed by a normal
//! step, and Thumb-bit clearing by an interworking branch.

use super::oracle::{InstrOracle, layout};
use super::state::{CpuSnapshot, Exception, Exclusive, FinalState, MemBlock, Outcome, XPSR_T};

/// One self-test case.
#[derive(Clone, Debug)]
pub struct Case {
    /// What it checks.
    pub name: &'static str,
    /// State before.
    pub init: CpuSnapshot,
    /// Instruction bytes.
    pub insn: Vec<u8>,
    /// Required outcome.
    pub expect: Outcome,
}

const PC: u32 = layout::CODE + 0x1000;
const SP: u32 = layout::STACK_TOP - 0x100;
const DATA: u32 = layout::DATA + 0x100;
const EXCL: u32 = layout::DATA + 0x200;

fn snap(
    regs: &[(usize, u32)],
    xpsr: u32,
    mem: Vec<MemBlock>,
    exclusive: Option<Exclusive>,
) -> CpuSnapshot {
    let mut r = [0; 16];
    r[13] = SP;
    r[15] = PC;
    for &(i, v) in regs {
        r[i] = v;
    }
    CpuSnapshot {
        regs: r,
        xpsr,
        mem,
        exclusive,
        fp: None,
        fixed: None,
    }
}

fn done(init: &CpuSnapshot, changes: &[(usize, u32)], xpsr: u32, writes: Vec<MemBlock>) -> Outcome {
    let mut regs = init.regs;
    regs[15] += 2;
    for &(i, v) in changes {
        regs[i] = v;
    }
    Outcome::Final(Box::new(FinalState {
        regs,
        xpsr,
        writes,
        fp: None,
    }))
}

fn case(
    name: &'static str,
    init: CpuSnapshot,
    insn: &[u8],
    expect: impl FnOnce(&CpuSnapshot) -> Outcome,
) -> Case {
    let expect = expect(&init);
    Case {
        name,
        init,
        insn: insn.to_vec(),
        expect,
    }
}

fn word(addr: u32, data: &[u8]) -> Vec<MemBlock> {
    vec![MemBlock {
        addr,
        data: data.to_vec(),
    }]
}

/// xPSR with Z, T and ITSTATE[7:2] = `it` (condition EQ).
const fn it_eq(it: u32) -> u32 {
    0x4000_0000 | XPSR_T | (it << 10)
}

/// The cases, in the order they must run (the zeroing case depends on its predecessor).
#[must_use]
pub fn cases() -> Vec<Case> {
    let mut all = memory_cases();
    all.extend(exclusive_cases());
    all.extend(control_cases());
    all
}

/// Flags, a memory write, and memory zeroed after the step that wrote it.
fn memory_cases() -> Vec<Case> {
    vec![
        case(
            "ADDS r0, r1, r2 sets N and V",
            snap(&[(1, 0x7FFF_FFFF), (2, 1)], XPSR_T, vec![], None),
            &[0x88, 0x18],
            |i| done(i, &[(0, 0x8000_0000)], 0x9000_0000 | XPSR_T, vec![]),
        ),
        case(
            "STR r1, [r2] writes a word",
            snap(
                &[(1, 0xAABB_CCDD), (2, DATA)],
                XPSR_T,
                word(DATA, &[0x11; 4]),
                None,
            ),
            &[0x11, 0x60],
            |i| done(i, &[], XPSR_T, word(DATA, &[0xDD, 0xCC, 0xBB, 0xAA])),
        ),
        case(
            "LDR r0, [r2] reads memory zeroed after the previous step",
            snap(&[(0, 9), (2, DATA)], XPSR_T, vec![], None),
            &[0x10, 0x68],
            |i| done(i, &[(0, 0)], XPSR_T, vec![]),
        ),
    ]
}

/// The exclusive-monitor prelude: STREX with the monitor set and open.
fn exclusive_cases() -> Vec<Case> {
    let strex = [0x42, 0xe8, 0x00, 0x10];
    vec![
        case(
            "STREX r0, r1, [r2] succeeds with the monitor set",
            snap(
                &[(0, 0xFF), (1, 0x1234_5678), (2, EXCL)],
                XPSR_T,
                word(EXCL, &[0; 4]),
                Some(Exclusive {
                    addr: EXCL,
                    size: 4,
                }),
            ),
            &strex,
            |i| {
                done(
                    i,
                    &[(0, 0), (15, PC + 4)],
                    XPSR_T,
                    word(EXCL, &[0x78, 0x56, 0x34, 0x12]),
                )
            },
        ),
        case(
            "STREX r0, r1, [r2] fails with the monitor open",
            snap(
                &[(0, 0xFF), (1, 1), (2, EXCL)],
                XPSR_T,
                word(EXCL, &[0; 4]),
                None,
            ),
            &strex,
            |i| done(i, &[(0, 1), (15, PC + 4)], XPSR_T, vec![]),
        ),
    ]
}

/// Exceptions, ITSTATE inside an IT block, and Thumb-bit clearing by an interworking branch.
fn control_cases() -> Vec<Case> {
    vec![
        case(
            "UDF is UNDEFINSTR",
            snap(&[], XPSR_T, vec![], None),
            &[0xff, 0xde],
            |_| Outcome::Exception(Exception::UndefInstr),
        ),
        case(
            "MOVS r2 inside an IT block keeps flags and advances ITSTATE",
            snap(&[], it_eq(0b0001), vec![], None),
            &[0xe7, 0x22],
            |i| done(i, &[(2, 0xE7)], it_eq(0b0010), vec![]),
        ),
        case(
            "MOVS r2 as last IT instruction ends the block",
            snap(&[], it_eq(0b0010), vec![], None),
            &[0xe7, 0x22],
            |i| done(i, &[(2, 0xE7)], 0x4000_0000 | XPSR_T, vec![]),
        ),
        case(
            "SVC is a supervisor call",
            snap(&[], XPSR_T, vec![], None),
            &[0x00, 0xdf],
            |_| Outcome::Exception(Exception::Svc),
        ),
        case(
            "BX to an even address clears EPSR.T",
            snap(&[(1, layout::CODE + 0x2000)], XPSR_T, vec![], None),
            &[0x08, 0x47],
            |i| done(i, &[(15, layout::CODE + 0x2000)], 0, vec![]),
        ),
    ]
}

/// Runs all cases in order; returns how many passed, or a description of the first mismatch.
///
/// # Errors
/// The first case whose outcome differs (or whose step failed).
pub fn check(oracle: &mut dyn InstrOracle) -> Result<usize, String> {
    let all = cases();
    for c in &all {
        let got = oracle
            .step(&c.init, &c.insn)
            .map_err(|e| format!("{}: {e}", c.name))?;
        if got != c.expect {
            return Err(format!(
                "{} [{}]: expected {:?}, got {got:?}",
                c.name,
                oracle.name(),
                c.expect
            ));
        }
    }
    Ok(all.len())
}

#[cfg(test)]
mod tests {
    use super::super::oracle::OracleError;
    use super::*;

    /// Replays the expected outcomes, optionally breaking one case.
    struct Replay {
        expected: Vec<Outcome>,
        n: usize,
        fail_at: Option<usize>,
        error_at: Option<usize>,
    }

    impl InstrOracle for Replay {
        fn name(&self) -> &'static str {
            "replay"
        }
        fn step(&mut self, _: &CpuSnapshot, _: &[u8]) -> Result<Outcome, OracleError> {
            let i = self.n;
            self.n += 1;
            if self.error_at == Some(i) {
                return Err(OracleError::Io("gone".into()));
            }
            Ok(if self.fail_at == Some(i) {
                Outcome::Exception(Exception::Bkpt)
            } else {
                self.expected[i].clone()
            })
        }
    }

    fn replay(fail_at: Option<usize>, error_at: Option<usize>) -> Replay {
        Replay {
            expected: cases().into_iter().map(|c| c.expect).collect(),
            n: 0,
            fail_at,
            error_at,
        }
    }

    #[test]
    fn check_passes_and_reports_first_mismatch() {
        assert_eq!(check(&mut replay(None, None)), Ok(cases().len()));
        let err = check(&mut replay(Some(1), None)).unwrap_err();
        assert!(
            err.starts_with("STR r1, [r2] writes a word [replay]: expected"),
            "{err}"
        );
        assert_eq!(
            check(&mut replay(None, Some(0))).unwrap_err(),
            "ADDS r0, r1, r2 sets N and V: oracle I/O: gone"
        );
    }
}
