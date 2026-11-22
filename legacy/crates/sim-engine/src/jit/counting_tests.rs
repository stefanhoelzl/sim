//! The sites of compiled code and of interpreter programs (profiling.md "Code hooks"): a block's entry site comes
//! before its budget check, each fast access is a site, the interpreter runs the actions of its sites, the hooks
//! learn each installed translation's hot code, and the cells the actions update belong to the hooks, so they keep
//! their counts across every code reset. Hooks without actions translate the code of an engine without hooks.
#![forbid(unsafe_code)]

use std::sync::{Arc, Mutex};

use sim_ir::{
    AccessKind, BinOp, Block, BlockStart, Builder, CmpOp, HelperId, RegId, Terminator, Translation,
    TrapId, Ty,
};
use sim_types::{Size, StateLayout, StateSlot};

use super::{Engine, EngineConfig, Env};
use crate::hooks::{Action, Actions, CellBlock, CodeHooks, Site, Unit};
use crate::testing::{self, Tally};
use crate::tests::warmup;
use crate::{Access, BusCx, EngineProbe, Exit, RegionKind};

/// The loop block: `r0 += 1`, a load and a store through `r1` (RAM), again while `r0 != r2`.
const LOOP: u32 = 0x2000_0000;
/// The block after the loop: a trap.
const EXIT: u32 = 0x2000_0010;
/// The word the loop reads and writes (in a page without code, whose stores are fast).
const WORD: u32 = 0x2000_2000;

/// Three registers: the count, the address of the word, the limit.
struct Walker([u32; 3]);

impl Walker {
    const fn new() -> Self {
        Self([0, WORD, 0])
    }
}

fn walker_block(pc: u32) -> Block {
    let mut b = Builder::new(pc);
    b.instr(pc, 1);
    if pc != LOOP {
        return b.finish(Terminator::Trap(TrapId(1))).unwrap();
    }
    let (n, addr, limit) = (
        b.get_reg(Ty::I32, RegId(0)),
        b.get_reg(Ty::I32, RegId(1)),
        b.get_reg(Ty::I32, RegId(2)),
    );
    let _ = b.load(Ty::I32, addr, Size::Word, (AccessKind::Data, false));
    let one = b.constant(Ty::I32, 1);
    let next = b.bin(BinOp::Add, n, one);
    b.store(addr, next, Size::Word, (AccessKind::Data, false));
    b.set_reg(RegId(0), next);
    let again = b.cmp(CmpOp::Ne, next, limit);
    b.finish(Terminator::Branch {
        cond: again,
        taken: LOOP,
        not_taken: EXIT,
    })
    .unwrap()
}

impl Env for Walker {
    type Fault = u32;
    type State = [u32; 3];
    type Config = ();
    type Entry = ();

    fn probe(&mut self, probe: EngineProbe<'_>) {
        testing::probe(probe);
    }

    fn registers(&mut self) -> &mut [u32; 3] {
        &mut self.0
    }

    fn config(&self) {}

    fn entry(&self) {}

    fn translate(
        &mut self,
        _: &mut BusCx<'_>,
        start: BlockStart<()>,
        (): (),
        _: u32,
    ) -> Result<Translation, u32> {
        Ok(Translation {
            block: walker_block(start.pc),
            len: 2,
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

fn layout() -> StateLayout {
    let slot = |offset| StateSlot {
        name: "r",
        offset,
        width: 4,
    };
    StateLayout::from_vec(vec![slot(0), slot(4), slot(8)]).unwrap()
}

/// What the sites of one block counted: entries, fast loads, fast stores.
type Counted = [u64; 3];

/// Code hooks that count the entries and fast accesses of [`LOOP`] and [`EXIT`] (by their units' start PC) and the
/// chained transitions, and keep what they learn at installs.
struct ByStart {
    cells: Arc<CellBlock>,
    installed: Mutex<Vec<(Unit, u32, u64)>>,
}

impl ByStart {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            cells: CellBlock::new(7),
            installed: Mutex::new(Vec::new()),
        })
    }

    /// What the sites of the block at `pc` counted.
    fn counted(&self, pc: u32) -> Counted {
        let base = if pc == LOOP { 0 } else { 3 };
        [0, 1, 2].map(|i| self.cells.get(base + i).unwrap_or(0))
    }

    /// The chained transitions.
    fn chained(&self) -> u64 {
        self.cells.get(6).unwrap_or(0)
    }
}

impl CodeHooks for ByStart {
    fn at(&self, site: Site, out: &mut Actions) {
        let at = |unit: Unit, field: usize| if unit.start == LOOP { field } else { 3 + field };
        let i = match site {
            Site::BlockEntry { unit } | Site::MemberEntry { unit, .. } => at(unit, 0),
            Site::FastAccess { unit, store } => at(unit, 1 + usize::from(store)),
            Site::Chained { .. } => 6,
            Site::SlowCall { .. } | Site::EarlyExit { .. } => return,
        };
        out.extend(CellBlock::cell(&self.cells, i).map(|c| Action::Add(c, 1)));
    }

    fn installed(&self, unit: Unit, hot: u32, cycles: u64) {
        self.installed.lock().unwrap().push((unit, hot, cycles));
    }

    fn worker_clock(&self) -> Option<fn() -> u64> {
        None
    }
}

/// An engine of `config` with `hooks` and RAM at the loop.
fn engine_with(config: EngineConfig, hooks: Arc<dyn CodeHooks>) -> Engine<u32, (), (), [u32; 3]> {
    let mut jit = Engine::new(sim_types::LayoutOf::fit(layout()).unwrap(), config, hooks);
    jit.add_region(LOOP, 0x4000, RegionKind::Ram).unwrap();
    jit
}

/// Compiled blocks.
fn compiled() -> EngineConfig {
    EngineConfig::default()
}

/// Blocks interpreted until their second execution, then compiled on the main thread.
fn hybrid() -> EngineConfig {
    warmup(2, 0, None)
}

/// Runs the loop `n` times from [`LOOP`] to the trap; what the run's probes counted.
fn run(jit: &mut Engine<u32, (), (), [u32; 3]>, n: u32) -> Tally {
    let mut env = Walker::new();
    env.registers()[2] = n;
    let before = testing::tally();
    let r = jit.run(LOOP, &mut env, 1 << 30).unwrap();
    assert_eq!((r.exit, r.pc), (Exit::Trap(TrapId(1)), EXIT));
    testing::tally().since(&before)
}

/// PROF1-6-each-hook (engine side): every run of a compiled block is its entry site, chained or dispatched; with the
/// chained transitions they are the blocks entered, and each fast access is its site once.
#[test]
fn compiled_entries_and_fast_accesses_are_counted() {
    let hooks = ByStart::new();
    let mut jit = engine_with(compiled(), Arc::<ByStart>::clone(&hooks));
    let ran = run(&mut jit, 7);
    assert_eq!(
        (hooks.counted(LOOP), hooks.counted(EXIT)),
        ([7, 7, 7], [1, 0, 0])
    );
    assert_eq!(ran.blocks + hooks.chained(), 8);
    assert_eq!(ran.translations, 2);
}

/// Q6: at each install the hooks learn the translation's hot-path instructions (fewer than the bytes of its code,
/// which also hold the cold stubs) and the cycles of its block.
#[test]
fn the_hooks_learn_the_hot_instructions_of_each_install() {
    let hooks = ByStart::new();
    let mut jit = engine_with(compiled(), Arc::<ByStart>::clone(&hooks));
    run(&mut jit, 7);
    let bytes = jit.cache_size().code_bytes as u64;
    let installed = hooks.installed.lock().unwrap().clone();
    let starts: Vec<u32> = installed.iter().map(|(u, ..)| u.start).collect();
    assert_eq!(starts, [LOOP, EXIT]);
    assert!(
        installed
            .iter()
            .all(|&(_, hot, cycles)| hot > 0 && cycles == 1)
    );
    let hot: u64 = installed.iter().map(|&(_, hot, _)| u64::from(hot)).sum();
    assert!(hot < bytes, "{hot} of {bytes}");
    assert!(
        installed[0].0.id != installed[1].0.id,
        "a unit per translation"
    );
}

/// Hooks without actions translate no action code: the code is smaller than with actions, for the same blocks.
#[test]
fn hooks_without_actions_add_no_code() {
    let (mut off, mut on) = (
        engine_with(compiled(), testing::no_hooks()),
        engine_with(compiled(), ByStart::new()),
    );
    run(&mut off, 5);
    run(&mut on, 5);
    assert!(off.cache_size().code_bytes < on.cache_size().code_bytes);
    assert_eq!(off.cache_size().blocks, on.cache_size().blocks);
}

/// PROF1-20-restore-keeps-counts (engine side): the garbage limit's flush (a `Flushed` probe), an explicit flush and a
/// reset of the code behind the engine's back (a failed install does it) all end a code generation; the counts of
/// the blocks they free stay in the hooks' cells.
#[test]
fn every_code_reset_keeps_the_counts() {
    let hooks = ByStart::new();
    let mut jit = engine_with(
        compiled().with_garbage_limit(0),
        Arc::<ByStart>::clone(&hooks),
    );
    run(&mut jit, 2);
    // A write into the loop's code makes garbage: the next lookup flushes.
    jit.invalidate(LOOP, 2);
    assert_eq!(run(&mut jit, 3).flushes, 1);
    jit.flush();
    assert_eq!(
        run(&mut jit, 4).flushes,
        0,
        "a flush between runs is the caller's"
    );
    jit.rt.reset_code();
    run(&mut jit, 5);
    assert_eq!(hooks.counted(LOOP), [14, 14, 14]);
    assert_eq!(hooks.counted(EXIT)[0], 4);
}

/// PROF1-19-interp-actions: interpreted runs are the `Interpret` frame's (a program has no entry site); the compiled
/// entries and the interpreted runs together are every block entered. The programs run the actions of their fast
/// accesses too: every iteration counts once, in whichever tier it ran.
#[test]
fn compiled_entries_and_interpreted_runs_make_the_blocks_entered() {
    let hooks = ByStart::new();
    let mut jit = engine_with(hybrid(), Arc::<ByStart>::clone(&hooks));
    let ran = run(&mut jit, 6);
    let entries = hooks.counted(LOOP)[0] + hooks.counted(EXIT)[0];
    assert!(ran.interpreted > 0 && entries > 0);
    assert_eq!(entries + ran.interpreted, ran.blocks + hooks.chained());
    assert_eq!(hooks.counted(LOOP)[1..], [6, 6]);
}

/// PROF1-19-interp-actions: an interpreter program built with hooks that give no actions has no action
/// instructions (it is no larger than one built without hooks); one with actions is.
#[test]
fn programs_without_actions_have_no_action_instructions() {
    let size = |hooks: Arc<dyn CodeHooks>| {
        let mut jit = engine_with(EngineConfig::interpret_only(), hooks);
        run(&mut jit, 2);
        jit.cache_size().code_bytes
    };
    let (off, on) = (size(testing::no_hooks()), size(ByStart::new()));
    assert!(off < on, "{off} < {on}");
}

/// More actions at one site than a 16-bit range holds.
const MANY: u64 = 70_000;

/// Code hooks that give [`MANY`] actions at each fast load and one at each fast store, each kind counting into a
/// cell of its own.
struct Many(Arc<CellBlock>);

impl CodeHooks for Many {
    fn at(&self, site: Site, out: &mut Actions) {
        let Site::FastAccess { store, .. } = site else {
            return;
        };
        let cell = CellBlock::cell(&self.0, usize::from(store));
        let n = if store { 1 } else { MANY };
        for _ in 0..n {
            out.extend(cell.clone().map(|c| Action::Add(c, 1)));
        }
    }

    fn installed(&self, _: Unit, _: u32, _: u64) {}

    fn worker_clock(&self) -> Option<fn() -> u64> {
        None
    }
}

/// PROF1-19-interp-actions: a program indexes its actions by ranges as wide as its action table: with more than
/// 65,535 actions before a site, that site still runs its own actions and every action of the site before it.
#[test]
fn a_program_runs_every_action_of_sites_past_a_16_bit_range() {
    let cells = CellBlock::new(2);
    let mut jit = engine_with(
        EngineConfig::interpret_only(),
        Arc::new(Many(Arc::clone(&cells))),
    );
    run(&mut jit, 3);
    assert_eq!([cells.get(0), cells.get(1)], [Some(3 * MANY), Some(3)]);
}

/// The code ranges are the live compiled blocks: an interpreted block has none, a compiled one has its start PC and the
/// bytes it takes in the cache, and an invalidated one is gone from the list.
#[test]
fn code_ranges_list_the_live_compiled_blocks() {
    let mut jit = engine_with(hybrid(), testing::no_hooks());
    run(&mut jit, 1);
    assert_eq!(jit.code_ranges(), [], "interpreted so far");
    let mut jit = engine_with(compiled(), testing::no_hooks());
    run(&mut jit, 3);
    let ranges = jit.code_ranges();
    let pcs: Vec<u32> = ranges.iter().map(|r| r.pc).collect();
    assert_eq!(pcs, [LOOP, EXIT]);
    assert_eq!(
        ranges.iter().map(|r| r.bytes).sum::<usize>(),
        jit.cache_size().code_bytes
    );
    let (a, b) = (ranges[0], ranges[1]);
    assert!(a.address + a.bytes <= b.address || b.address + b.bytes <= a.address);
    jit.invalidate(LOOP, 2);
    let pcs: Vec<u32> = jit.code_ranges().iter().map(|r| r.pc).collect();
    assert_eq!(pcs, [EXIT], "the invalidated block is not live");
}

/// [`Walker`] whose block after the loop is free (no instruction costs a cycle): its translation fails with
/// [`super::JitError::ZeroCost`], which ends the run with an error.
struct FreeExit(Walker);

impl Env for FreeExit {
    type Fault = u32;
    type State = [u32; 3];
    type Config = ();
    type Entry = ();

    fn probe(&mut self, probe: EngineProbe<'_>) {
        testing::probe(probe);
    }

    fn registers(&mut self) -> &mut [u32; 3] {
        self.0.registers()
    }

    fn config(&self) {}

    fn entry(&self) {}

    fn translate(
        &mut self,
        cx: &mut BusCx<'_>,
        start: BlockStart<()>,
        (): (),
        max: u32,
    ) -> Result<Translation, u32> {
        if start.pc != EXIT {
            return self.0.translate(cx, start, (), max);
        }
        let mut free = Builder::new(EXIT);
        free.instr(EXIT, 0);
        Ok(Translation {
            block: free.finish(Terminator::Trap(TrapId(1))).unwrap(),
            len: 2,
            leaves_default: true,
        })
    }

    fn read(&mut self, a: Access, cx: &mut BusCx<'_>) -> Result<u32, u32> {
        self.0.read(a, cx)
    }

    fn write(&mut self, a: Access, v: u32, cx: &mut BusCx<'_>) -> Result<(), u32> {
        self.0.write(a, v, cx)
    }

    fn helper(&mut self, id: HelperId, args: &[u64], cx: &mut BusCx<'_>) -> Result<u64, u32> {
        self.0.helper(id, args, cx)
    }
}

/// PROF1-22-ran-on-error: a run that ends in a [`super::JitError`] sends [`EngineProbe::Ran`] once, with the blocks
/// it dispatched before the error (interpreted: every block is a dispatch).
#[test]
fn prof1_22_a_run_ending_in_an_error_reports_its_dispatches_once() {
    let mut jit = engine_with(EngineConfig::interpret_only(), testing::no_hooks());
    let mut env = FreeExit(Walker::new());
    env.registers()[2] = 3;
    let before = testing::tally();
    let e = jit.run(LOOP, &mut env, 1 << 30).unwrap_err();
    assert!(matches!(e, super::JitError::ZeroCost { pc: EXIT }), "{e}");
    let ran = testing::tally().since(&before);
    assert_eq!((ran.runs, ran.blocks, ran.interpreted), (1, 3, 3));
}

/// PROF1-29-interpreter-only: with the interpreter only, the blocks entered are the dispatched ones, each an
/// interpreted run, nothing chains, and only the actions of the interpreter's sites run (fast accesses; no block
/// entry, no chain site).
#[test]
fn prof1_29_the_interpreter_alone_counts_its_blocks_through_the_runs() {
    let hooks = testing::EverySite::new();
    let mut jit = engine_with(
        EngineConfig::interpret_only(),
        Arc::clone(&hooks) as Arc<dyn CodeHooks>,
    );
    let ran = run(&mut jit, 4);
    assert_eq!((ran.blocks, ran.interpreted, ran.runs), (5, 5, 1));
    assert!(ran.translations > 0);
    assert_eq!(hooks.count(testing::SiteKind::FastLoad), 4);
    assert_eq!(hooks.count(testing::SiteKind::FastStore), 4);
    for site in [testing::SiteKind::BlockEntry, testing::SiteKind::Chained] {
        assert_eq!(hooks.count(site), 0, "{site:?}");
    }
}
