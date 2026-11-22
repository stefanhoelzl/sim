//! Machine bits (machine-description.md "JIT view"): `SLOW_ACCESS` / `SLOW_STORE` pages send their host-memory
//! accesses to the environment; a page that gets `SLOW_ACCESS` invalidates exactly the blocks with loads baked
//! to host addresses on it (also loads crossing in from the previous page) and stays on the flag-checking path
//! (sticky); a change of the bits inside a block ends the block.

use std::collections::BTreeMap;

use sim_engine::{Engine, EngineConfig, Exit, GuestMemory, PageBits};
use sim_ir::{
    AccessKind, Block, BlockStart, Builder, Op, RegId, Size, Terminator, Translation, TrapId, Ty,
};

use crate::support::{
    Frontend, MODES, Machine, PAGE_BITS_HELPER, RAM, TestEnv, TestState, in_mode, jit,
};
use crate::toy::{LDW, STW, TRAP, ins, li};

/// One JIT page.
const PAGE: u32 = 1 << sim_engine::PAGE_BITS;
/// The page whose bits change.
const DATA: u32 = RAM + 8 * PAGE;
/// Another RAM page.
const OTHER: u32 = RAM + 10 * PAGE;
/// Where the prepared blocks start (no memory: the front-end does not fetch).
const CODE: u32 = 0x1000_0000;

/// A front-end of prepared blocks by PC; fetch faults elsewhere.
struct Prepared(BTreeMap<u32, Block>);

impl Frontend for Prepared {
    fn translate(
        &mut self,
        _: &GuestMemory,
        start: BlockStart<u8>,
        _: u32,
    ) -> Result<Translation, u32> {
        let block = self.0.get(&start.pc).ok_or(start.pc)?.clone();
        let instrs = block
            .ops()
            .iter()
            .filter(|op| matches!(op, Op::InstrStart { .. }));
        let len = 4 * u32::try_from(instrs.count()).unwrap();
        Ok(Translation {
            block,
            len,
            leaves_default: true,
        })
    }
}

/// What an instruction of a prepared block does.
#[derive(Clone, Copy)]
enum Step {
    /// A word load from a constant address into r1.
    Load(u32),
    /// A word load from the address in r2 (the page-table path) into r1.
    LoadVia,
    /// A word store of r3 to a constant address.
    Store(u32),
    /// Gives the page of the address `SLOW_ACCESS` from inside the block (a helper call).
    Slow(u32),
    /// [`Step::Slow`], then [`Step::Load`] from the same address in the same instruction.
    SlowThenLoad(u32),
}

/// The block at `pc`: one instruction per step, then trap `trap`.
fn block(pc: u32, steps: &[Step], trap: u16) -> Block {
    let mut b = Builder::new(pc);
    for (at, &step) in (pc..).step_by(4).zip(steps) {
        b.instr(at, 1);
        match step {
            Step::Load(a) => {
                let a = b.constant(Ty::I32, u64::from(a));
                let v = b.load(Ty::I32, a, Size::Word, (AccessKind::Data, false));
                b.set_reg(RegId(1), v);
            }
            Step::LoadVia => {
                let a = b.get_reg(Ty::I32, RegId(2));
                let v = b.load(Ty::I32, a, Size::Word, (AccessKind::Data, false));
                b.set_reg(RegId(1), v);
            }
            Step::Store(a) => {
                let a = b.constant(Ty::I32, u64::from(a));
                let v = b.get_reg(Ty::I32, RegId(3));
                b.store(a, v, Size::Word, (AccessKind::Data, false));
            }
            Step::Slow(a) => {
                let a = b.constant(Ty::I32, u64::from(a));
                b.call(PAGE_BITS_HELPER, &[a]);
            }
            Step::SlowThenLoad(a) => {
                let a = b.constant(Ty::I32, u64::from(a));
                b.call(PAGE_BITS_HELPER, &[a]);
                let v = b.load(Ty::I32, a, Size::Word, (AccessKind::Data, false));
                b.set_reg(RegId(1), v);
            }
        }
    }
    b.finish(Terminator::Trap(TrapId(trap))).unwrap()
}

/// A JIT and an environment with the prepared programs `(pc, steps)`; program `i` ends in trap `i`; r2 = DATA.
fn rig(
    mode: EngineConfig,
    programs: &[(u32, &[Step])],
) -> (Engine<u32, u8, u8, TestState>, TestEnv) {
    let mut blocks = BTreeMap::new();
    for (i, &(pc, steps)) in (0u16..).zip(programs) {
        blocks.insert(pc, block(pc, steps, i));
        // Every suffix too: a run ended inside a block continues at a later instruction.
        for (k, at) in (1..steps.len()).zip((pc + 4..).step_by(4)) {
            blocks.insert(at, block(at, &steps[k..], i));
        }
    }
    let mut env = TestEnv::new(Prepared(blocks));
    env.layout.write(&mut *env.core, RegId(2), u64::from(DATA));
    (jit(in_mode(mode)), env)
}

/// Runs the program at `pc` to its trap; the trap.
fn run(jit: &mut Engine<u32, u8, u8, TestState>, env: &mut TestEnv, pc: u32) -> Exit<u32> {
    jit.run(pc, env, 1000).unwrap().exit
}

fn trap(n: u16) -> Exit<u32> {
    Exit::Trap(TrapId(n))
}

#[test]
fn machine_bits_send_host_accesses_to_the_environment() {
    for mode in MODES {
        let [ah, al] = li(4, DATA);
        let code = [
            ah,
            al,
            ins(LDW, 1, 4, 0),
            ins(STW, 1, 4, 4),
            ins(TRAP, 1, 0, 0),
        ];
        let mut m = Machine::new(in_mode(mode), RAM, &code);
        let word = |m: &Machine, a| {
            let mut b = [0; 4];
            assert!(m.jit.memory().read(a, &mut b));
            u32::from_le_bytes(b)
        };
        let before = word(&m, DATA);
        for (bits, seen) in [
            (PageBits::SlowAccess, vec![(DATA, false), (DATA + 4, true)]),
            (PageBits::SlowStore, vec![(DATA + 4, true)]),
            (PageBits::Fast, vec![]),
        ] {
            m.jit.set_page_bits(DATA, bits);
            m.env.machine_seen.clear();
            assert_eq!(m.run(RAM, 1000).exit, trap(1), "{bits:?}");
            assert_eq!(m.env.machine_seen, seen, "{bits:?}");
            assert_eq!(
                word(&m, DATA + 4),
                before,
                "{bits:?}: the store reached memory"
            );
        }
    }
}

/// Runs every program to its trap; the translations so far and the accesses the environment saw (taken).
fn run_all(
    jit: &mut Engine<u32, u8, u8, TestState>,
    env: &mut TestEnv,
    programs: &[(u32, &[Step])],
) -> (u64, Vec<(u32, bool)>) {
    for (i, &(pc, _)) in (0..).zip(programs) {
        assert_eq!(run(jit, env, pc), trap(i));
    }
    (
        sim_engine::testing::tally().translations,
        std::mem::take(&mut env.machine_seen),
    )
}

#[test]
fn slow_access_invalidates_exactly_the_blocks_with_loads_baked_on_its_page() {
    for mode in MODES {
        let programs: [(u32, &[Step]); 4] = [
            (CODE, &[Step::Load(DATA)]),
            (CODE + 0x100, &[Step::Load(OTHER)]),
            (CODE + 0x200, &[Step::Store(DATA)]),
            (CODE + 0x300, &[Step::LoadVia]),
        ];
        let (mut jit, mut env) = rig(mode, &programs);
        assert_eq!(run_all(&mut jit, &mut env, &programs), (4, vec![]));
        // Store bits: no load sees them, nothing is invalidated.
        jit.set_page_bits(OTHER, PageBits::SlowStore);
        assert_eq!(run_all(&mut jit, &mut env, &programs), (4, vec![]));
        // SLOW_ACCESS on DATA: only the block with the baked load on it is translated again (no flush); every
        // access to DATA reaches the environment, the other page's load does not.
        let all = vec![(DATA, false), (DATA, true), (DATA, false)];
        jit.set_page_bits(DATA, PageBits::SlowAccess);
        assert_eq!(run_all(&mut jit, &mut env, &programs), (5, all.clone()));
        assert_eq!(sim_engine::testing::tally().flushes, 0);
        // Sticky: back to fast and slow again, the load stays on the flag-checking path (no translation).
        jit.set_page_bits(DATA, PageBits::Fast);
        assert_eq!(run_all(&mut jit, &mut env, &programs), (5, vec![]));
        jit.set_page_bits(DATA, PageBits::SlowAccess);
        jit.set_page_bits(DATA, PageBits::SlowAccess);
        assert_eq!(run_all(&mut jit, &mut env, &programs), (5, all.clone()));
        // A new code generation keeps the sticky pages: the load is translated on the checking path again.
        jit.set_page_bits(DATA, PageBits::Fast);
        jit.flush();
        assert_eq!(run_all(&mut jit, &mut env, &programs), (9, vec![]));
        jit.set_page_bits(DATA, PageBits::SlowAccess);
        assert_eq!(run_all(&mut jit, &mut env, &programs), (9, all));
    }
}

#[test]
fn a_load_crossing_into_a_slowed_page_is_invalidated_with_it() {
    for mode in MODES {
        let crossing = DATA - 2;
        let programs: [(u32, &[Step]); 2] = [
            (CODE, &[Step::Load(crossing)]),
            (CODE + 0x100, &[Step::Load(DATA - PAGE)]),
        ];
        let (mut jit, mut env) = rig(mode, &programs);
        assert_eq!(run_all(&mut jit, &mut env, &programs), (2, vec![]));
        // Only the crossing load's block is translated again.
        jit.set_page_bits(DATA, PageBits::SlowAccess);
        let seen = run_all(&mut jit, &mut env, &programs);
        assert_eq!(seen, (3, vec![(crossing, false)]));
        // The page it starts in invalidates the other one (the crossing load checks the flags already).
        jit.set_page_bits(DATA - PAGE, PageBits::SlowAccess);
        let seen = run_all(&mut jit, &mut env, &programs);
        assert_eq!(seen, (4, vec![(crossing, false), (DATA - PAGE, false)]));
    }
}

#[test]
fn a_change_of_the_bits_inside_a_block_ends_the_block() {
    for mode in MODES {
        let steps = [Step::Slow(DATA), Step::Load(DATA)];
        let (mut jit, mut env) = rig(mode, &[(CODE, &steps)]);
        let r = jit.run(CODE, &mut env, 1000).unwrap();
        assert_eq!((r.exit, r.pc), (Exit::ExitRequested, CODE + 4));
        assert_eq!(jit.memory().page_bits(DATA), PageBits::SlowAccess);
        // The block baked the load before the change; the run goes on in a new block, whose load the
        // environment sees.
        assert_eq!(run(&mut jit, &mut env, r.pc), trap(0));
        assert_eq!(env.machine_seen, [(DATA, false)]);
    }
}

/// The rest of an instruction after a change of the bits sees them: its load at a constant address, baked
/// when the block was translated, reaches the environment (generated code leaves the rest to the interpreter,
/// which does every access after a stop request through the slow path).
#[test]
fn the_rest_of_the_instruction_sees_a_change_of_the_bits() {
    for mode in MODES {
        let steps = [Step::SlowThenLoad(DATA), Step::Load(OTHER)];
        let (mut jit, mut env) = rig(mode, &[(CODE, &steps)]);
        let r = jit.run(CODE, &mut env, 1000).unwrap();
        assert_eq!((r.exit, r.pc), (Exit::ExitRequested, CODE + 4), "{mode:?}");
        assert_eq!(env.machine_seen, [(DATA, false)], "{mode:?}");
    }
}

/// A page that gets `SLOW_ACCESS` before any block baked a load on it (a machine's start, which makes every page slow
/// until a place teaches it) invalidates nothing and stays bakeable: once fast, its load is baked, and the next
/// `SLOW_ACCESS` invalidates that block, which makes the page sticky: after a flush, the load translated on the fast
/// page stays on the flag-checking path, so the next `SLOW_ACCESS` translates nothing.
#[test]
fn a_page_slowed_before_any_baked_load_stays_bakeable() {
    for mode in MODES {
        let programs: [(u32, &[Step]); 1] = [(CODE, &[Step::Load(DATA)])];
        let (mut jit, mut env) = rig(mode, &programs);
        jit.set_page_bits(DATA, PageBits::SlowAccess);
        jit.set_page_bits(DATA, PageBits::Fast);
        assert_eq!(run_all(&mut jit, &mut env, &programs), (1, vec![]), "baked");
        jit.set_page_bits(DATA, PageBits::SlowAccess);
        let slowed = run_all(&mut jit, &mut env, &programs);
        assert_eq!(slowed, (2, vec![(DATA, false)]), "invalidated");
        jit.set_page_bits(DATA, PageBits::Fast);
        jit.flush();
        assert_eq!(run_all(&mut jit, &mut env, &programs), (3, vec![]));
        jit.set_page_bits(DATA, PageBits::SlowAccess);
        assert_eq!(
            run_all(&mut jit, &mut env, &programs),
            (3, vec![(DATA, false)]),
            "sticky: not baked again, nothing to invalidate"
        );
    }
}
