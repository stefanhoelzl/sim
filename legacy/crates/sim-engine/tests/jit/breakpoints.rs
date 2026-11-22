//! Breakpoints as translate-time hooks (debug.md "Breakpoints"): blocks end before a breakpoint, no block starts at
//! one, so reaching one ends the run before its instruction: in the middle of a block, in a non-default entry
//! state, at the first block of a run (also after a used-up budget), at a step. A run or step resuming from
//! Debug state runs the instruction at the breakpoint once. Changing a breakpoint invalidates the blocks around
//! it. The same in every execution mode, with chaining on and off (debug checks on). A cut block's fall-through never
//! enters a block chained: its target is a breakpoint PC, whose cell is never linked (no block starts there), and
//! the blocks ending at it are invalidated with the breakpoint.

use sim_engine::{EngineConfig, Exit};
use sim_ir::{RegId, TrapId};

use crate::support::{MODES, Machine, RAM, in_mode};
use crate::toy::*;

/// Every execution mode with chaining on and off.
fn configs() -> Vec<EngineConfig> {
    MODES
        .into_iter()
        .flat_map(|mode| [true, false].map(|chain| in_mode(mode).with_chain(chain)))
        .collect()
}

/// RAM: r1 = 10; RAM + 4: loop: r1 -= 1; RAM + 8: r2 += 3; RAM + 12: bnz r1 loop; RAM + 16: trap 1. The entry
/// block covers RAM .. RAM + 16, the loop body RAM + 4 .. RAM + 16.
fn counting_loop() -> Vec<[u8; 4]> {
    vec![
        ins(ADDI, 1, 1, 10),
        ins(ADDI, 1, 1, 0xFF),
        ins(ADDI, 2, 2, 3),
        ins(BNZ, 1, 0xFE, 0),
        ins(TRAP, 1, 0, 0),
    ]
}

/// A breakpoint in the middle of the entry block and of the loop body: both end before it, the run stops before
/// its instruction, also as the first block of the next run; a resumed run executes it once and stops at its
/// next arrival; without it the loop runs to its end.
#[test]
fn blocks_end_before_a_breakpoint_and_runs_stop_before_its_instruction() {
    for config in configs() {
        let mut m = Machine::new(config, RAM, &counting_loop());
        m.jit.set_breakpoint(RAM + 8, true);
        let r = m.run(RAM, 1_000);
        assert_eq!(
            (r.exit, r.pc, r.cycles, m.reg(1), m.reg(2)),
            (Exit::Breakpoint, RAM + 8, 4, 9, 0),
            "{config:?}"
        );
        let r = m.run(RAM + 8, 1_000);
        assert_eq!((r.exit, r.pc, r.cycles), (Exit::Breakpoint, RAM + 8, 0));
        m.env.resumed = true;
        let r = m.run(RAM + 8, 1_000);
        assert_eq!(
            (r.exit, r.pc, r.cycles, m.reg(1), m.reg(2)),
            (Exit::Breakpoint, RAM + 8, 2 + 6 + 2, 8, 3),
            "the instruction at the breakpoint ran once"
        );
        m.env.resumed = false;
        m.jit.set_breakpoint(RAM + 8, false);
        let r = m.run(RAM + 8, 1_000);
        assert_eq!((r.exit, m.reg(2)), (Exit::Trap(TrapId(1)), 30));
    }
}

/// A run that resumes elsewhere than at a breakpoint checks every instruction.
#[test]
fn a_resumed_run_away_from_a_breakpoint_checks_its_first_block() {
    for config in configs() {
        let mut m = Machine::new(config, RAM, &counting_loop());
        m.jit.set_breakpoint(RAM + 8, true);
        m.env.resumed = true;
        let r = m.run(RAM, 1_000);
        assert_eq!((r.exit, r.pc, m.reg(2)), (Exit::Breakpoint, RAM + 8, 0));
    }
}

/// A step at a breakpoint stops before its instruction, unless it resumes from Debug state.
#[test]
fn steps_stop_at_a_breakpoint_unless_resumed() {
    for config in configs() {
        let mut m = Machine::new(config, RAM, &counting_loop());
        m.jit.set_breakpoint(RAM + 8, true);
        let r = m.step(RAM + 8);
        assert_eq!((r.exit, r.pc, r.cycles), (Exit::Breakpoint, RAM + 8, 0));
        m.env.resumed = true;
        let r = m.step(RAM + 8);
        assert_eq!((r.exit, r.pc, m.reg(2)), (Exit::Stepped, RAM + 12, 3));
        let r = m.step(RAM + 4);
        assert_eq!(
            (r.exit, r.pc),
            (Exit::Stepped, RAM + 8),
            "no breakpoint at RAM + 4"
        );
    }
}

/// At a used-up budget the run ends before the breakpoint (`Budget` first, also after a block cut before it); the
/// next run, starting at the breakpoint, stops there.
#[test]
fn a_used_up_budget_ends_the_run_before_the_breakpoint_and_the_next_run_stops() {
    for config in configs() {
        let mut m = Machine::new(config, RAM, &counting_loop());
        m.jit.set_breakpoint(RAM + 8, true);
        let r = m.run(RAM, 3);
        assert_eq!((r.exit, r.pc, r.cycles), (Exit::Budget, RAM + 8, 4));
        let r = m.run(r.pc, 1_000);
        assert_eq!((r.exit, r.pc, r.cycles), (Exit::Breakpoint, RAM + 8, 0));
    }
}

/// A block cut before a breakpoint in a non-default entry state (the toy `ENT`, like a Thumb IT block): the run
/// stops there with the entry state kept (the fall-through returns to the dispatcher: the breakpoint PC's cell is
/// never linked, and the blocks ending at it are invalidated with the breakpoint), and the resumed instruction
/// runs in it.
#[test]
fn a_block_cut_in_a_non_default_entry_state_stops_with_its_state() {
    // RAM: ent 1; RAM + 4: r2 += 1; RAM + 8: ent 0; RAM + 12: b RAM (a whole block leaving the default state).
    let code = [
        ins(ENT, 1, 0, 0),
        ins(ADDI, 2, 2, 1),
        ins(ENT, 0, 0, 0),
        ins(B, 0xFD, 0, 0),
    ];
    for config in configs() {
        let mut m = Machine::new(config, RAM, &code);
        m.jit.set_breakpoint(RAM + 4, true);
        let r = m.run(RAM, 1_000);
        assert_eq!(
            (r.exit, r.pc, m.reg(15), m.reg(2)),
            (Exit::Breakpoint, RAM + 4, 1, 0)
        );
        m.env.resumed = true;
        let r = m.run(RAM + 4, 1_000);
        assert_eq!(
            (r.exit, r.pc, m.reg(15), m.reg(2)),
            (Exit::Breakpoint, RAM + 4, 1, 1)
        );
    }
}

/// Setting a breakpoint on blocks that are cached (and linked) invalidates them; removing it invalidates the
/// blocks cut before it, so they are formed whole again (two translations, then none).
#[test]
fn changing_a_breakpoint_invalidates_the_blocks_around_it() {
    for config in configs() {
        let mut m = Machine::new(config, RAM, &counting_loop());
        assert_eq!(m.run(RAM, 1_000).exit, Exit::Trap(TrapId(1)));
        m.set_reg(RegId(2), 0);
        m.jit.set_breakpoint(RAM + 4, true);
        let r = m.run(RAM, 1_000);
        assert_eq!((r.exit, r.pc, m.reg(1)), (Exit::Breakpoint, RAM + 4, 10));
        m.jit.set_breakpoint(RAM + 4, true);
        m.jit.set_breakpoint(RAM + 0x100, false);
        let before = m.stats().translations;
        assert_eq!(m.run(RAM, 1_000).exit, Exit::Breakpoint, "unchanged");
        assert_eq!(m.stats().translations, before);
        m.jit.set_breakpoint(RAM + 4, false);
        assert_eq!(m.run(RAM, 1_000).exit, Exit::Trap(TrapId(1)));
        assert_eq!(m.stats().translations, before + 2);
        assert_eq!(m.run(RAM, 1_000).exit, Exit::Trap(TrapId(1)));
        assert_eq!(m.stats().translations, before + 2);
    }
}

/// Breakpoints changed after a code reset (the cache not yet cleared) take effect at the next run.
#[test]
fn breakpoints_changed_after_a_flush() {
    for config in configs() {
        let mut m = Machine::new(config, RAM, &counting_loop());
        assert_eq!(m.run(RAM, 1_000).exit, Exit::Trap(TrapId(1)));
        m.jit.flush();
        m.jit.set_breakpoint(RAM + 4, true);
        assert_eq!(m.run(RAM, 1_000).exit, Exit::Breakpoint);
        m.jit.flush();
        m.jit.set_breakpoint(RAM + 4, false);
        assert_eq!(m.run(RAM + 4, 1_000).exit, Exit::Trap(TrapId(1)));
    }
}
