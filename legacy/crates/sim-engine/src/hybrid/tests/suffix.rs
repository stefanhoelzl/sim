//! Slice-stop suffixes (execution.md "Slice-stop suffixes"): a run that starts where the previous one stopped at its
//! budget inside a block begins with the rest of that block, which does no background work; the execution counted
//! when the budget cut it. A loop of four one-cycle instructions, so that budgets stop runs inside it.

use sim_ir::{BinOp, Block, BlockStart, Builder, CmpOp, HelperId, RegId, Terminator, Translation};
use sim_ir::{TrapId, Ty};

use super::{EXIT, LOOP, built, engine, execution, locked, needs_relocation, once};
use crate::runtime::{Compiler, Runtime};
use crate::{Access, BusCx, EngineConfig, Env, Exit, JitError};

/// The distance of the loop's instructions.
const STRIDE: u32 = 4;
/// The loop's last instruction: `r0 += 1`, back to [`LOOP`] while `r0 != r1`, else on to [`EXIT`].
const LAST: u32 = EXIT - STRIDE;

/// Two registers; blocks come from [`strided_block`].
struct Strided([u32; 2]);

/// The block at `pc` of at most `max` instructions: from `pc` on to the loop's branch at [`LAST`] (one that starts
/// in the loop's middle is the rest of the loop), cut by `max` with a jump to the next instruction; a trap from
/// [`EXIT`] on. Its length in guest bytes.
fn strided_block(pc: u32, max: u32) -> (Block, u32) {
    let mut b = Builder::new(pc);
    if pc >= EXIT {
        b.instr(pc, 1);
        return (b.finish(Terminator::Trap(TrapId(1))).unwrap(), STRIDE);
    }
    let mut at = pc;
    for _ in 1..max {
        if at == LAST {
            break;
        }
        b.instr(at, 1);
        at += STRIDE;
    }
    b.instr(at, 1);
    if at != LAST {
        return (
            b.finish(Terminator::Jump(at + STRIDE)).unwrap(),
            at + STRIDE - pc,
        );
    }
    let r0 = b.get_reg(Ty::I32, RegId(0));
    let one = b.constant(Ty::I32, 1);
    let next = b.bin(BinOp::Add, r0, one);
    b.set_reg(RegId(0), next);
    let limit = b.get_reg(Ty::I32, RegId(1));
    let again = b.cmp(CmpOp::Ne, next, limit);
    let branch = Terminator::Branch {
        cond: again,
        taken: LOOP,
        not_taken: EXIT,
    };
    (b.finish(branch).unwrap(), EXIT - pc)
}

impl Env for Strided {
    type Fault = u32;
    type State = [u32; 2];
    type Config = ();
    type Entry = ();

    fn registers(&mut self) -> &mut [u32; 2] {
        &mut self.0
    }

    fn config(&self) {}

    fn entry(&self) {}

    fn translate(
        &mut self,
        _: &mut BusCx<'_>,
        start: BlockStart<()>,
        (): (),
        max: u32,
    ) -> Result<Translation, u32> {
        let (block, len) = strided_block(start.pc, max);
        Ok(Translation {
            block,
            len,
            leaves_default: true,
        })
    }

    fn read(&mut self, a: Access, _: &mut BusCx<'_>) -> Result<u32, u32> {
        Err(a.addr.get())
    }

    fn write(&mut self, a: Access, _: u32, _: &mut BusCx<'_>) -> Result<(), u32> {
        Err(a.addr.get())
    }

    fn helper(&mut self, id: HelperId, _: &[u64], _: &mut BusCx<'_>) -> Result<u64, u32> {
        Err(u32::from(id.0))
    }
}

/// Runs the loop to `limit` in `mode` in runs of `budget` cycles each (budgets that are no multiple of the loop's
/// four cycles stop runs inside it); the virtual worker's idle time, the compile jobs and the compiled blocks.
fn split_strided(mode: EngineConfig, limit: u32, budget: i64) -> (u64, u64, usize) {
    let mut jit = engine(mode);
    let mut env = Strided([0, limit]);
    let mut pc = LOOP;
    loop {
        let r = jit.run(pc, &mut env, budget).unwrap();
        match r.exit {
            Exit::Budget => pc = r.pc,
            exit => {
                assert_eq!(exit, Exit::Trap(TrapId(1)));
                break;
            }
        }
    }
    assert_eq!(env.0, [limit, limit]);
    let blocks = u32::try_from(jit.cache_size().blocks).unwrap();
    let compiled = (0..blocks).filter(|&idx| jit.is_compiled(idx)).count();
    (jit.lockstep_idle_at(), jit.compile_jobs(), compiled)
}

/// A run split anywhere, also inside a block, installs exactly as one run, in lockstep and with the main thread's
/// compiler: the execution a budget cuts counts at its entry, and the rest of it in the next run (a suffix block)
/// is no execution of its own, so no suffix block is ever scheduled or compiled (counted, every suffix would get a
/// job, and the cut executions would count late or not at all).
#[test]
fn runs_split_inside_a_block_install_as_one_run() {
    let modes = [
        locked(3, 1, 1000),
        locked(2, 1, 9),
        locked(1, 1, 30),
        locked(5, 1, 3),
        execution(1, 0),
        execution(4, 0),
    ];
    for mode in modes {
        let one = split_strided(mode, 20, 100_000);
        for budget in 1..=9 {
            assert_eq!(
                split_strided(mode, 20, budget),
                one,
                "{mode:?}, budget {budget}"
            );
        }
    }
    // The 3rd execution of the loop is at guest time 8: scheduled from there; nothing installed.
    assert_eq!(split_strided(locked(3, 1, 1000), 20, 1), (1008, 0, 0));
    // Installed: the loop only (scheduled at 0 for 30); the block after it runs once, at 80, scheduled for 110.
    assert_eq!(split_strided(locked(1, 1, 30), 20, 3), (110, 1, 1));
}

/// Runs of an engine, each from a PC with a budget.
type Runs = &'static [(u32, i64)];

/// Which run starts with a suffix: the one that starts at the PC inside a block where the previous run stopped at its
/// budget (also after runs without budget, which stop where they start). A run that starts there otherwise (an
/// exception return, a jump of the owner) dispatches the block there as any other: it counts.
#[test]
fn only_a_run_that_resumes_a_cut_block_starts_with_a_suffix() {
    // K = 1, L = 1000: every counted block is scheduled at once, so the worker's idle time names them. With `cut`,
    // run 1 (budget 2) cuts the loop's first execution (time 0, ready at 1000) after two instructions, at LOOP + 8.
    // Then the runs `between` (PC, budget), and a run from LOOP + 8 to the trap after the loop; the worker's idle
    // time. Runs without budget run nothing; one at EXIT with budget runs the block after the loop.
    let resumed = |cut: bool, between: &[(u32, i64)]| {
        let mut jit = engine(locked(1, 1, 1000));
        let mut env = Strided([0, 1]);
        if cut {
            let r = jit.run(LOOP, &mut env, 2).unwrap();
            let stopped = (r.exit, r.pc, jit.lockstep_idle_at());
            assert_eq!(stopped, (Exit::Budget, LOOP + 8, 1000));
        }
        for &(pc, budget) in between {
            jit.run(pc, &mut env, budget).unwrap();
        }
        let r = jit.run(LOOP + 8, &mut env, 100).unwrap();
        assert_eq!((r.exit, env.0), (Exit::Trap(TrapId(1)), [1, 1]));
        jit.lockstep_idle_at()
    };
    // (cut, runs between, idle time): the run that resumes the cut: its suffix is not scheduled, only the block after
    // the loop (from 2000); a run without budget at the cut keeps it; a run elsewhere (with budget: the block after
    // the loop is scheduled for 2000) drops it, so the later run counts the block at LOOP + 8 (from 2000 or 3000);
    // without a cut that run counts it (from 1000), then the block after it.
    let table: [(bool, Runs, u64); 5] = [
        (true, &[], 2000),
        (true, &[(LOOP + 8, 0)], 2000),
        (true, &[(EXIT, 100)], 3000),
        (true, &[(EXIT, 0)], 3000),
        (false, &[], 2000),
    ];
    for (cut, between, idle) in table {
        assert_eq!(resumed(cut, between), idle, "cut {cut}, {between:x?}");
    }
}

/// A run that ends at a block boundary leaves no cut: the next run's first block counts.
#[test]
fn a_run_that_stops_between_blocks_leaves_no_suffix() {
    // A run that ends at a block boundary leaves no cut: with K = 2, budget 4 runs the whole loop block once (time
    // 0), the next run at LOOP counts its second execution (time 4: scheduled for 1004).
    let mut jit = engine(locked(2, 1, 1000));
    let mut env = Strided([0, 2]);
    assert_eq!(jit.run(LOOP, &mut env, 4).unwrap().pc, LOOP);
    assert_eq!(jit.lockstep_idle_at(), 0);
    assert_eq!(
        jit.run(LOOP, &mut env, 100).unwrap().exit,
        Exit::Trap(TrapId(1))
    );
    assert_eq!(jit.lockstep_idle_at(), 1004);
}

/// A suffix whose block has a scheduled job (the guest also reaches it otherwise) does not release it, even when the
/// virtual worker has finished it: the next ordinary dispatch of the block does, as in one run (K = 1, L = 10).
#[test]
fn a_suffix_releases_no_job() {
    let mut jit = engine(locked(1, 1, 10));
    // Time 0..3: the block at LOOP + 8, entered directly, is scheduled for 10, the block after the loop for 20.
    let mut env = Strided([0, 1]);
    assert_eq!(
        jit.run(LOOP + 8, &mut env, 100).unwrap().exit,
        Exit::Trap(TrapId(1))
    );
    // Time 3..5: the loop block is cut at LOOP + 8 (scheduled for 30).
    env.0 = [0, 3];
    assert_eq!(jit.run(LOOP, &mut env, 2).unwrap().pc, LOOP + 8);
    assert_eq!(jit.lockstep_idle_at(), 30);
    // Time 15..17: the suffix at LOOP + 8 is due, but releases nothing; the loop block (refused) is not due.
    jit.set_guest_time(15);
    assert_eq!(jit.run(LOOP + 8, &mut env, 2).unwrap().pc, LOOP);
    assert_eq!(jit.compile_jobs(), 0);
    // Time 17..: entered directly again, the block at LOOP + 8 releases its job; the loop block runs at 19 (before
    // 30), the block after the loop at 23 releases its job.
    assert_eq!(
        jit.run(LOOP + 8, &mut env, 100).unwrap().exit,
        Exit::Trap(TrapId(1))
    );
    assert_eq!((env.0, jit.compile_jobs()), ([3, 3], 2));
}

/// A run that resumes a cut and then fails reports the failure of the block after the suffix: the suffix released
/// nothing, the loop block's job (K = 1, L = 1, scheduled at 0) is released at its dispatch and fails to compile.
#[test]
fn a_run_with_a_suffix_reports_a_failed_compile() {
    let rt = Runtime::new();
    let mut compiler: Compiler = rt.compiler();
    let func = needs_relocation(&rt);
    let mut jit = engine(locked(1, 1, 1));
    jit.set_compile_fn(once(Box::new(move |_| built(&mut compiler, &func))));
    let mut env = Strided([0, 2]);
    assert_eq!(jit.run(LOOP, &mut env, 2).unwrap().pc, LOOP + 8);
    let e = jit.run(LOOP + 8, &mut env, 100).unwrap_err();
    assert!(matches!(e, JitError::Codegen(_)), "{e}");
    assert_eq!((env.0, jit.compile_jobs()), ([1, 2], 1));
}
