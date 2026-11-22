//! Loop regions on the engine (crate docs "Loop regions"): the observation of interpreted dispatches
//! (predecessors only from an interpreted previous dispatch of the same run, the back-edge bit only over constant
//! exits), the former at the region threshold (inner loops first, untranslated ends, the counters, no decoding),
//! no regions under breakpoints or without an interpreter, missed headers at the install dispatch, and lockstep
//! determinism (a slowed real worker forms the same regions).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use sim_ir::{
    AccessKind, BinOp, Block, BlockStart, Builder, CmpOp, HelperId, RegId, Terminator, Translation,
    TrapId, Ty,
};

use super::{engine, execution, layout, locked, once};
use crate::exit::word::{self, Reason};
use crate::hybrid::former::{OBSERVED, Preds, REGION_THRESHOLD, Seen};
use crate::hybrid::{Job, Observer, Upgrade};
use crate::lower::Chain;
use crate::plan::{PlanCx, plan};
use crate::runtime::Runtime;
use sim_types::Size;

use crate::{Access, BusCx, ConstTarget, Engine, EngineConfig, Env, Exit, LoopRegionStats};

pub(super) const OUTER: u32 = 0x2000_0000;
pub(super) const INNER: u32 = 0x2000_0010;
pub(super) const LATCH: u32 = 0x2000_0020;
pub(super) const EXIT: u32 = 0x2000_0030;
pub(super) const FUNC: u32 = 0x2000_0040;
/// The block after [`OUTER`] in [`Loops::call`].
pub(super) const RETURN: u32 = OUTER + 4;
/// How far [`End::ReturnSkewed`] skips: the second return site of [`Loops::call_skewed`] is [`RETURN`] + this.
pub(super) const SKEW: u32 = 0x100;
/// The address [`End::Fault`] loads from.
pub(super) const UNMAPPED: u32 = 0x4000_0000;
/// The device register [`End::Read`] reads (through the environment's bus).
pub(super) const DEVICE: u32 = 0x5000_0000;
/// The link register of [`End::Call`] and [`End::Return`].
const LINK: RegId = RegId(1);

/// How a block of [`Loops`] ends.
#[derive(Clone, Copy)]
pub(super) enum End {
    Jump(u32),
    /// A load from the unmapped constant [`UNMAPPED`] (a constant fault), then a jump to the target.
    Fault(u32),
    /// A read of [`DEVICE`] (a slow path) into [`LINK`] by its instruction, then a jump to the target: the read
    /// requests an exit while [`Loops::stop`] is set, so the instruction's rest runs as a `Resume` exit.
    Read(u32),
    /// A call: the address after the block into [`LINK`], then to the target.
    Call(u32),
    /// A return: to the address in [`LINK`] (an indirect exit).
    Return,
    /// A return that skips ahead by [`SKEW`] on odd values of register 0: to [`LINK`] plus `(reg0 & 1) * SKEW`.
    ReturnSkewed,
    /// `reg += 1`, then to `taken` while `reg & mask != 0`, else to `not_taken`.
    Count {
        reg: RegId,
        mask: u64,
        taken: u32,
        not_taken: u32,
    },
    Trap,
}

/// Two registers and a program of blocks by PC: `instrs` two-byte instructions, then the end; and the PC the
/// environment calls an exit target (none at first); whether a device read requests an exit (no at first);
/// whether [`DEVICE`] resolves to memory (no at first: to the bus).
pub(super) struct Loops {
    pub(super) regs: [u32; 2],
    program: BTreeMap<u32, (u32, End)>,
    pub(super) stop: bool,
    pub(super) device_ram: bool,
}

impl Loops {
    pub(super) fn new(program: &[(u32, u32, End)]) -> Self {
        Self {
            regs: [0; 2],
            program: program.iter().map(|&(pc, n, end)| (pc, (n, end))).collect(),
            stop: false,
            device_ram: false,
        }
    }

    /// An outer loop of eight iterations around an inner self-loop of four.
    pub(super) fn nested() -> Self {
        Self::new(&[
            (OUTER, 2, End::Jump(INNER)),
            (INNER, 3, count(0, 3, INNER, LATCH)),
            (LATCH, 2, count(1, 7, OUTER, EXIT)),
            (EXIT, 1, End::Trap),
        ])
    }

    /// A loop of two blocks, eight iterations.
    pub(super) fn pair() -> Self {
        Self::new(&[
            (OUTER, 2, End::Jump(LATCH)),
            (LATCH, 2, count(1, 7, OUTER, EXIT)),
            (EXIT, 1, End::Trap),
        ])
    }

    /// A loop of eight iterations that calls a leaf (the crc32 shape): [`OUTER`] calls [`FUNC`], which returns
    /// to the block after the call, [`RETURN`], the loop's latch.
    pub(super) fn call() -> Self {
        Self::new(&[
            (OUTER, 2, End::Call(FUNC)),
            (RETURN, 2, count(0, 7, OUTER, EXIT)),
            (FUNC, 1, End::Return),
            (EXIT, 1, End::Trap),
        ])
    }

    /// [`Loops::call`] whose leaf returns to [`RETURN`] on even iterations and to a longer copy of it (one more instruction), [`RETURN`] + [`SKEW`],
    /// on odd ones: the guard of the leaf's return misses every second iteration.
    pub(super) fn call_skewed() -> Self {
        Self::new(&[
            (OUTER, 2, End::Call(FUNC)),
            (RETURN, 2, count(0, 7, OUTER, EXIT)),
            (RETURN + SKEW, 3, count(0, 7, OUTER, EXIT)),
            (FUNC, 1, End::ReturnSkewed),
            (EXIT, 1, End::Trap),
        ])
    }

    /// A rotated loop of eight iterations (the S1 list walk): the pre-header [`OUTER`] jumps to the test at
    /// [`LATCH`], which loops back to the body at [`INNER`] below it, which falls through to the test.
    pub(super) fn rotated() -> Self {
        Self::new(&[
            (OUTER, 1, End::Jump(LATCH)),
            (INNER, 3, End::Jump(LATCH)),
            (LATCH, 2, count(0, 7, INNER, EXIT)),
            (EXIT, 1, End::Trap),
        ])
    }
}

pub(super) const fn count(reg: u16, mask: u64, taken: u32, not_taken: u32) -> End {
    End::Count {
        reg: RegId(reg),
        mask,
        taken,
        not_taken,
    }
}

/// The block at `pc` with `instrs` instructions and its `end`.
fn block(pc: u32, instrs: u32, end: End) -> Block {
    let mut b = Builder::new(pc);
    for k in 0..instrs {
        b.instr(pc + 2 * k, 1);
    }
    let exit = match end {
        End::Jump(target) => Terminator::Jump(target),
        End::Call(target) => {
            let site = b.constant(Ty::I32, u64::from(pc + 2 * instrs));
            b.set_reg(LINK, site);
            Terminator::Jump(target)
        }
        End::Fault(target) => {
            let addr = b.constant(Ty::I32, u64::from(UNMAPPED));
            b.load(Ty::I32, addr, Size::Word, (AccessKind::Data, false));
            Terminator::Jump(target)
        }
        End::Read(target) => {
            let addr = b.constant(Ty::I32, u64::from(DEVICE));
            let v = b.load(Ty::I32, addr, Size::Word, (AccessKind::Data, false));
            b.set_reg(LINK, v);
            Terminator::Jump(target)
        }
        End::Return => Terminator::Indirect(b.get_reg(Ty::I32, LINK)),
        End::ReturnSkewed => {
            let link = b.get_reg(Ty::I32, LINK);
            let count = b.get_reg(Ty::I32, RegId(0));
            let one = b.constant(Ty::I32, 1);
            let odd = b.bin(BinOp::And, count, one);
            let skew = b.constant(Ty::I32, u64::from(SKEW));
            let by = b.bin(BinOp::Mul, odd, skew);
            Terminator::Indirect(b.bin(BinOp::Add, link, by))
        }
        End::Trap => Terminator::Trap(TrapId(1)),
        End::Count {
            reg,
            mask,
            taken,
            not_taken,
        } => {
            let r = b.get_reg(Ty::I32, reg);
            let one = b.constant(Ty::I32, 1);
            let next = b.bin(BinOp::Add, r, one);
            b.set_reg(reg, next);
            let mask = b.constant(Ty::I32, mask);
            let low = b.bin(BinOp::And, next, mask);
            let zero = b.constant(Ty::I32, 0);
            let cond = b.cmp(CmpOp::Ne, low, zero);
            Terminator::Branch {
                cond,
                taken,
                not_taken,
            }
        }
    };
    b.finish(exit).unwrap()
}

impl Env for Loops {
    type Fault = u32;
    type State = [u32; 2];
    type Config = ();
    type Entry = ();

    fn probe(&mut self, probe: crate::EngineProbe<'_>) {
        crate::testing::probe(probe);
    }

    fn registers(&mut self) -> &mut [u32; 2] {
        &mut self.regs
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
        let &(instrs, end) = self.program.get(&start.pc).ok_or(start.pc)?;
        // A block cut by the cap jumps to its next instruction.
        let (n, end) = if instrs > max {
            (max, End::Jump(start.pc + 2 * max))
        } else {
            (instrs, end)
        };
        Ok(Translation {
            block: block(start.pc, n, end),
            len: 2 * n,
            leaves_default: true,
        })
    }

    /// Only [`End::Read`] reads through the bus.
    fn read(&mut self, _: Access, cx: &mut BusCx<'_>) -> Result<u32, u32> {
        if self.stop {
            cx.request_exit();
        }
        Ok(DEVICE)
    }

    fn write(&mut self, a: Access, _: u32, _: &mut BusCx<'_>) -> Result<(), u32> {
        Err(a.addr.get())
    }

    fn helper(&mut self, id: HelperId, _: &[u64], _: &mut BusCx<'_>) -> Result<u64, u32> {
        Err(u32::from(id.0))
    }

    fn resolve(&self, a: Access, _: bool) -> ConstTarget<u32> {
        if a.addr.get() == UNMAPPED {
            ConstTarget::Unmapped(UNMAPPED)
        } else if self.device_ram && a.addr.get() == DEVICE {
            ConstTarget::Memory
        } else {
            ConstTarget::Bus
        }
    }
}

/// Runs `env` from [`OUTER`] to its trap; the registers.
pub(super) fn run_to_trap(jit: &mut Engine<u32, (), (), [u32; 2]>, env: &mut Loops) -> [u32; 2] {
    let r = jit.run(OUTER, env, 1 << 20).unwrap();
    assert_eq!((r.exit, r.pc), (Exit::Trap(TrapId(1)), EXIT));
    env.regs
}

/// Every block stays interpreted (the threshold is never reached), compiled on the main thread.
pub(super) fn interpreted() -> EngineConfig {
    execution(1000, 0)
}

/// Inner loops form first: the inner self-loop forms at its second execution, before the outer latch is
/// translated (an untranslated end); the outer header's walk ends at the inner region and finds no cycle. The former
/// decodes nothing, and only the two headers attempt (each once).
///
/// PROF1-15-region-counters (with the tests below): the counts reach the probe through `EngineProbe::Formed`, each
/// field summed over the attempts as main's `Engine::loop_regions` summed them.
#[test]
fn inner_loops_form_first_and_the_former_decodes_nothing() {
    let mut jit = engine(interpreted());
    let mut env = Loops::nested();
    assert_eq!(run_to_trap(&mut jit, &mut env), [32, 8]);
    let stats = LoopRegionStats {
        attempts: 2,
        regions: 1,
        members: 1,
        instructions: 3,
        internal_edges: 1,
        ..LoopRegionStats::default()
    };
    assert_eq!(crate::testing::tally().loop_regions, stats.counts());
    assert_eq!(jit.region_members(), [(INNER, INNER)]);
    // Later runs of the same loops attempt nothing again.
    env.regs = [0; 2];
    run_to_trap(&mut jit, &mut env);
    assert_eq!(crate::testing::tally().loop_regions, stats.counts());
}

/// A loop of two blocks is one region: the exit the latch takes later is not translated yet.
#[test]
fn a_loop_of_two_blocks_is_one_region() {
    let mut jit = engine(interpreted());
    run_to_trap(&mut jit, &mut Loops::pair());
    let stats = LoopRegionStats {
        attempts: 1,
        regions: 1,
        members: 2,
        instructions: 4,
        internal_edges: 2,
        ..LoopRegionStats::default()
    };
    assert_eq!(crate::testing::tally().loop_regions, stats.counts());
    assert_eq!(jit.region_members(), [(OUTER, OUTER), (LATCH, OUTER)]);
}

/// A loop that calls a leaf is one region: the call and its return site are owned members, the leaf a callee copy
/// (no member) whose indirect exit is a guarded edge to the return site.
#[test]
fn a_call_in_a_loop_is_followed_through_its_guarded_return() {
    let mut jit = engine(interpreted());
    assert_eq!(run_to_trap(&mut jit, &mut Loops::call()), [8, RETURN]);
    let stats = LoopRegionStats {
        attempts: 1,
        regions: 1,
        members: 2,
        copies: 1,
        instructions: 5,
        internal_edges: 3,
        guarded_edges: 1,
        ..LoopRegionStats::default()
    };
    assert_eq!(crate::testing::tally().loop_regions, stats.counts());
    assert_eq!(jit.region_members(), [(OUTER, OUTER), (RETURN, OUTER)]);
}

/// A rotated loop's members join the region of its entry (the test block), not of the trigger (the body); a later
/// entry at the body (a run start: unobserved) runs the body's own block and forms nothing again.
#[test]
fn a_rotated_loop_joins_its_entry_and_a_late_side_entry_runs_the_member() {
    let mut jit = engine(interpreted());
    let mut env = Loops::rotated();
    assert_eq!(run_to_trap(&mut jit, &mut env), [8, 0]);
    let stats = LoopRegionStats {
        attempts: 1,
        regions: 1,
        members: 2,
        instructions: 5,
        internal_edges: 2,
        rotated: 1,
        ..LoopRegionStats::default()
    };
    assert_eq!(crate::testing::tally().loop_regions, stats.counts());
    let members = [(LATCH, LATCH), (INNER, LATCH)];
    assert_eq!(jit.region_members(), members);
    env.regs = [0; 2];
    let r = jit.run(INNER, &mut env, 1 << 20).unwrap();
    assert_eq!(
        (r.exit, r.pc, env.regs),
        (Exit::Trap(TrapId(1)), EXIT, [8, 0])
    );
    assert_eq!(crate::testing::tally().loop_regions, stats.counts());
    assert_eq!(jit.region_members(), members);
}

/// With breakpoints set (a debugger attached) a header attempts but forms no region.
#[test]
fn no_region_forms_while_breakpoints_are_set() {
    let mut jit = engine(interpreted());
    jit.set_breakpoint(OUTER + 0x800, true);
    run_to_trap(&mut jit, &mut Loops::pair());
    let stats = LoopRegionStats {
        attempts: 1,
        ..LoopRegionStats::default()
    };
    assert_eq!(crate::testing::tally().loop_regions, stats.counts());
    assert_eq!(jit.region_members(), []);
}

/// Compile-first and interpret-only have no background compilation: nothing is observed or formed.
#[test]
fn without_background_compilation_no_region_forms() {
    for mode in [
        EngineConfig::compile_first(),
        EngineConfig::interpret_only(),
    ] {
        let mut jit = engine(mode);
        run_to_trap(&mut jit, &mut Loops::nested());
        assert_eq!(crate::testing::tally().loop_regions, [0; 21]);
    }
}

/// A latency shorter than the loop: both headers get their code at their second dispatch, before their region
/// threshold. The install dispatch notes the back edge they entered through: two missed headers. The latch has no
/// back-edge bit (its predecessor, the inner loop, was compiled by then and records nothing).
#[test]
fn headers_compiled_before_their_threshold_are_missed() {
    let mut jit = engine(locked(1, 1, 1));
    run_to_trap(&mut jit, &mut Loops::nested());
    let stats = LoopRegionStats {
        missed_headers: 2,
        ..LoopRegionStats::default()
    };
    assert_eq!(crate::testing::tally().loop_regions, stats.counts());
}

/// Formation reads only main-thread state: two lockstep runs, and one with a slowed real worker, form the same
/// regions (and run the same), for nested, rotated and calling loops.
#[test]
fn lockstep_forms_the_same_regions_in_every_run() {
    for program in [Loops::nested, Loops::rotated, Loops::call] {
        lockstep_forms_the_same_regions(program);
    }
}

fn lockstep_forms_the_same_regions(program: fn() -> Loops) {
    let observe = |slow: bool| {
        let mut jit = engine(locked(1, 1, 16));
        if slow {
            let mut compile = jit.own_compile_fn();
            jit.set_compile_fn(once(Box::new(move |job| {
                std::thread::sleep(Duration::from_millis(2));
                compile(job)
            })));
        }
        let before = crate::testing::tally();
        let regs = run_to_trap(&mut jit, &mut program());
        let ran = crate::testing::tally().since(&before);
        (regs, ran.loop_regions, jit.region_members(), ran)
    };
    let first = observe(false);
    assert_eq!(first.1[1], 1, "regions formed: {:?}", first.1);
    assert_eq!(observe(false), first);
    assert_eq!(observe(true), first);
}

/// An upgrade for block `index` at `pc`, chaining to `targets` (`None`: it does not chain).
fn upgrade(index: u32, pc: u32, targets: Option<&[u32]>) -> Upgrade {
    let rt = Runtime::new();
    let block = block(pc, 1, End::Trap);
    let cx = PlanCx {
        layout: &layout(),
        mem: rt.memory(),
        sticky: &BTreeSet::new(),
        env: &Loops::new(&[]),
        specialize: true,
        images: true,
    };
    let planned = plan(block, &cx).unwrap();
    let chain = targets.map(|targets| Chain {
        table: 0,
        unlinked: 0,
        cells: targets.iter().map(|&t| (t, 0)).collect(),
    });
    Upgrade::new(Arc::new(Job::new(
        index,
        planned.block,
        planned.plan,
        chain,
    )))
}

const JUMP: u64 = word::pack(Reason::Jump, 0, 0);
const INDIRECT: u64 = word::pack(Reason::Indirect, 0, 0);

fn preds(idx: &[u32]) -> Preds {
    idx.iter().fold(Preds::default(), |p, &i| p.with(i))
}

/// A block's predecessor is the interpreted block of the previous dispatch of the run: not after a gap in the
/// dispatch numbers (a compiled block ran), not after a run start or a code reset (`forget`).
#[test]
fn predecessors_come_from_the_previous_interpreted_dispatch_of_the_run() {
    let o = Observer::default();
    let [a, b, c] = [(0, 0x100), (1, 0x200), (2, 0x300)].map(|(i, pc)| upgrade(i, pc, None));
    o.interpreted(&a, 1, 1, JUMP);
    o.interpreted(&b, 1, 2, JUMP);
    assert_eq!(b.seen.get().preds, preds(&[0]));
    // A gap: dispatch 3 was a compiled block.
    o.interpreted(&c, 1, 4, JUMP);
    assert_eq!(c.seen.get().preds, preds(&[]));
    o.forget();
    o.interpreted(&a, 2, 5, JUMP);
    assert_eq!(a.seen.get(), Seen::default());
    // Consecutive again: c after a.
    o.interpreted(&c, 2, 6, JUMP);
    assert_eq!(c.seen.get().preds, preds(&[0]));
}

/// Only the first `OBSERVED` executions of a block note its entry; every execution is the next block's
/// predecessor.
#[test]
fn only_the_first_executions_of_a_block_note_its_entry() {
    let o = Observer::default();
    let [a, b] = [(0, 0x100), (1, 0x200)].map(|(i, pc)| upgrade(i, pc, None));
    o.interpreted(&a, 1, 1, JUMP);
    o.interpreted(&b, OBSERVED + 1, 2, JUMP);
    assert_eq!(b.seen.get(), Seen::default());
    o.interpreted(&a, 2, 3, JUMP);
    assert_eq!(a.seen.get().preds, preds(&[1]));
    o.interpreted(&b, OBSERVED, 4, JUMP);
    assert_eq!(b.seen.get().preds, preds(&[0]));
}

/// The back-edge bit: a predecessor at or above the block's PC that left through a constant exit.
#[test]
fn the_back_edge_bit_needs_a_constant_exit_at_or_above_the_block() {
    let o = Observer::default();
    let [low, mid, high] = [(0, 0x100), (1, 0x200), (2, 0x300)].map(|(i, pc)| upgrade(i, pc, None));
    // Below: no bit.
    o.interpreted(&low, 1, 1, JUMP);
    o.interpreted(&mid, 1, 2, JUMP);
    assert!(!mid.seen.get().back_edge);
    // Above, but an indirect exit (a return): no bit.
    o.interpreted(&high, 1, 3, INDIRECT);
    o.interpreted(&mid, 2, 4, JUMP);
    assert!(!mid.seen.get().back_edge);
    // Itself, through a constant exit: the bit.
    o.interpreted(&mid, 3, 5, JUMP);
    assert!(mid.seen.get().back_edge);
    assert_eq!(mid.seen.get().preds, preds(&[0, 2, 1]));
}

/// A region is due at exactly the threshold-th execution of a chaining block with the back-edge bit, in no
/// region.
#[test]
fn a_region_is_due_at_the_threshold_with_the_bit() {
    let o = Observer::default();
    let h = upgrade(0, 0x100, Some(&[0x100, 0x200]));
    let plain = upgrade(1, 0x100, None);
    assert!(!o.interpreted(&h, 1, 1, JUMP));
    assert!(o.interpreted(&h, REGION_THRESHOLD, 2, JUMP));
    assert!(!o.interpreted(&h, REGION_THRESHOLD + 1, 3, JUMP));
    // Not chaining (not at the default entry state): never due.
    o.interpreted(&plain, 1, 4, JUMP);
    assert!(!o.interpreted(&plain, REGION_THRESHOLD, 5, JUMP));
    // A member of a region: never due.
    h.join(7);
    assert!(!o.interpreted(&h, REGION_THRESHOLD, 6, JUMP));
    assert_eq!(h.seen.get().region, Some(7));
}

/// Only an interpreted whole block with background compilation has an upgrade to change (a region's entry adopts
/// its region job through it); an interpreted block without one has none.
#[test]
fn only_a_block_with_background_compilation_has_an_upgrade_to_change() {
    let entry = upgrade(0, OUTER, None);
    let unit = &entry.job.unit;
    let program = || {
        Box::new(crate::interp::Program::new(
            &unit.block,
            &unit.plan,
            0,
            &crate::NoHooks,
        ))
    };
    let mut plain = crate::cache::Body::Interpreted(program(), None);
    assert!(plain.upgrade_mut().is_none());
    let mut upgraded =
        crate::cache::Body::Interpreted(program(), Some(Box::new(upgrade(1, OUTER, None))));
    assert!(upgraded.upgrade_mut().is_some());
}
