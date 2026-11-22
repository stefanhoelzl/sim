//! Separate load and store page tables (jit-memory.md "Dynamic addresses", deviation (b)): a load entry carries only load
//! flags, a store entry the store-only flags (`READONLY`, `CODE`), so a load from a flash or code page stays on
//! the fast path while a store there takes the slow path, and `NEXT_*` edge flags are kept per access kind.
//! Every test runs the access with the address in a register (the page-table lookup) and as a constant (the
//! plan's specialized path), in every execution mode, and counts the accesses that left the fast path
//! (the [`EngineProbe::At`](sim_engine::EngineProbe::At) probes of slow loads and stores).

use sim_engine::{EngineConfig, Exit, PageBits};
use sim_ir::{RegId, TrapId};

use crate::support::{MODES, Machine, RAM, ROM, in_mode};
use crate::toy::{LDW, STW, TRAP, ins, li};

/// One JIT page.
const PAGE: u32 = 1 << sim_engine::PAGE_BITS;
/// A translated block (trap 7) at the start of a code page.
const VICTIM: u32 = RAM + 2 * PAGE;
/// The page before the code page, whose `NEXT_*` flags reflect it.
const BEFORE: u32 = VICTIM - PAGE;
/// Where the access block goes: a page of its own.
const PROGRAM: u32 = RAM + 6 * PAGE;
/// A plain RAM page.
const PLAIN: u32 = RAM + 8 * PAGE;
/// The last page of RAM, followed by unmapped memory.
const LAST: u32 = RAM + 0x1_0000 - PAGE;

const TRAP1: Exit<u32> = Exit::Trap(TrapId(1));

/// r1 for stores: its high half keeps the first two bytes of the victim block (trap 7) unchanged.
const R1: u64 = 0x0707_1234;
/// r1 for a store over the victim block that leaves it unchanged.
const TRAP7: u64 = 0x0000_0707;

/// How an access gets its address.
#[derive(Clone, Copy, Debug)]
enum Via {
    /// A register the translator knows nothing about.
    Register,
    /// A constant (two `MOVW`).
    Constant,
}

/// What one access did: how it ended, the loads and stores that left the fast path, and whether the victim
/// block was invalidated (the next run of it translates it again).
#[derive(Debug, PartialEq, Eq)]
struct Outcome {
    exit: Exit<u32>,
    slow_loads: u64,
    slow_stores: u64,
    victim_invalidated: bool,
}

const fn outcome(exit: Exit<u32>, slow_loads: u64, slow_stores: u64, victim: bool) -> Outcome {
    Outcome {
        exit,
        slow_loads,
        slow_stores,
        victim_invalidated: victim,
    }
}

/// A machine whose victim block is translated.
fn machine(mode: EngineConfig) -> Machine {
    let mut m = Machine::new(in_mode(mode), VICTIM, &[ins(TRAP, 7, 0, 0)]);
    assert_eq!(m.run(VICTIM, 100).exit, Exit::Trap(TrapId(7)));
    m
}

/// One word load or store (of r1) at `addr`: runs a block (`LDW r1` / `STW r1` through `r4`, then trap 1).
fn access(m: &mut Machine, store: bool, addr: u32, via: Via) -> Outcome {
    let mut code = Vec::new();
    match via {
        Via::Register => m.set_reg(RegId(4), u64::from(addr)),
        Via::Constant => code.extend(li(4, addr)),
    }
    code.push(ins(if store { STW } else { LDW }, 1, 4, 0));
    code.push(ins(TRAP, 1, 0, 0));
    assert!(m.jit.write_memory(PROGRAM, &code.concat()));
    let before = m.stats();
    let exit = m.run(PROGRAM, 1000).exit;
    let after = m.stats();
    // The victim: translated again if the access invalidated it.
    assert_eq!(m.run(VICTIM, 100).exit, Exit::Trap(TrapId(7)));
    Outcome {
        exit,
        slow_loads: after.slow_loads - before.slow_loads,
        slow_stores: after.slow_stores - before.slow_stores,
        victim_invalidated: m.stats().translations > after.translations,
    }
}

fn word(m: &Machine, addr: u32) -> u32 {
    let mut b = [0; 4];
    assert!(m.jit.memory().read(addr, &mut b));
    u32::from_le_bytes(b)
}

#[test]
fn a_load_from_a_code_page_stays_on_the_fast_path() {
    for mode in MODES {
        for via in [Via::Register, Via::Constant] {
            let mut m = machine(mode);
            // Inside the victim's page, past the block.
            let addr = VICTIM + 0x100;
            let expected = word(&m, addr);
            assert_eq!(
                access(&mut m, false, addr, via),
                outcome(TRAP1, 0, 0, false),
                "{mode:?} {via:?}"
            );
            assert_eq!(m.reg(1), u64::from(expected), "{mode:?} {via:?}");
        }
    }
}

#[test]
fn a_store_to_a_code_page_takes_the_slow_path_and_invalidates_the_block_there() {
    for mode in MODES {
        for via in [Via::Register, Via::Constant] {
            let mut m = machine(mode);
            m.set_reg(RegId(1), TRAP7);
            assert_eq!(
                access(&mut m, true, VICTIM, via),
                outcome(TRAP1, 0, 1, true),
                "{mode:?} {via:?}"
            );
            assert_eq!(word(&m, VICTIM) & 0xFFFF, 0x0707, "{mode:?} {via:?}");
            // Elsewhere on the page it is slow too, but nothing there is invalidated.
            assert_eq!(
                access(&mut m, true, VICTIM + 0x100, via),
                outcome(TRAP1, 0, 1, false),
                "{mode:?} {via:?}"
            );
        }
    }
}

#[test]
fn a_load_from_flash_stays_on_the_fast_path_and_a_store_to_it_faults() {
    for mode in MODES {
        for via in [Via::Register, Via::Constant] {
            let mut m = machine(mode);
            let addr = ROM + 0x40;
            let expected = word(&m, addr);
            assert_eq!(
                access(&mut m, false, addr, via),
                outcome(TRAP1, 0, 0, false),
                "{mode:?} {via:?}"
            );
            assert_eq!(m.reg(1), u64::from(expected), "{mode:?} {via:?}");
            assert_eq!(
                access(&mut m, true, addr, via),
                outcome(Exit::Fault(addr), 0, 1, false),
                "{mode:?} {via:?}: the store reaches the bus"
            );
            assert_eq!(word(&m, addr), expected, "{mode:?} {via:?}");
        }
    }
}

/// `NEXT_*` flags per kind: a word access running into the next page needs the slow path only if the next page
/// needs it for that kind.
#[test]
fn a_crossing_access_into_a_code_page_is_slow_for_stores_only() {
    for mode in MODES {
        for via in [Via::Register, Via::Constant] {
            let mut m = machine(mode);
            m.set_reg(RegId(1), R1);
            let addr = BEFORE + PAGE - 2;
            assert_eq!(
                access(&mut m, false, addr, via),
                outcome(TRAP1, 0, 0, false),
                "{mode:?} {via:?} load"
            );
            m.set_reg(RegId(1), R1);
            assert_eq!(
                access(&mut m, true, addr, via),
                outcome(TRAP1, 0, 1, true),
                "{mode:?} {via:?} store"
            );
        }
    }
}

#[test]
fn a_crossing_access_into_a_slow_store_page_is_slow_for_stores_only() {
    for mode in MODES {
        for via in [Via::Register, Via::Constant] {
            let mut m = machine(mode);
            let addr = PLAIN + PAGE - 2;
            m.jit.set_page_bits(PLAIN + PAGE, PageBits::SlowStore);
            assert_eq!(
                access(&mut m, false, addr, via),
                outcome(TRAP1, 0, 0, false),
                "{mode:?} {via:?} load"
            );
            assert_eq!(
                access(&mut m, true, addr, via),
                outcome(TRAP1, 0, 1, false),
                "{mode:?} {via:?} store"
            );
            assert_eq!(
                m.env.machine_seen.last(),
                Some(&(addr, true)),
                "{mode:?} {via:?}"
            );
        }
    }
}

#[test]
fn a_crossing_access_into_a_slow_access_page_is_slow_for_both_kinds_until_the_bits_clear() {
    for mode in MODES {
        for via in [Via::Register, Via::Constant] {
            let mut m = machine(mode);
            let addr = PLAIN + PAGE - 2;
            m.jit.set_page_bits(PLAIN + PAGE, PageBits::SlowAccess);
            assert_eq!(
                access(&mut m, false, addr, via),
                outcome(TRAP1, 1, 0, false),
                "{mode:?} {via:?} load"
            );
            assert_eq!(
                access(&mut m, true, addr, via),
                outcome(TRAP1, 0, 1, false),
                "{mode:?} {via:?} store"
            );
            // Clearing the bits clears the flags of the page before, in both tables.
            m.jit.set_page_bits(PLAIN + PAGE, PageBits::Fast);
            assert_eq!(
                access(&mut m, false, addr, via),
                outcome(TRAP1, 0, 0, false),
                "{mode:?} {via:?} load after"
            );
            assert_eq!(
                access(&mut m, true, addr, via),
                outcome(TRAP1, 0, 0, false),
                "{mode:?} {via:?} store after"
            );
        }
    }
}

#[test]
fn a_crossing_access_off_the_end_of_ram_is_slow_for_both_kinds() {
    for mode in MODES {
        for via in [Via::Register, Via::Constant] {
            let mut m = machine(mode);
            let addr = LAST + PAGE - 2;
            assert_eq!(
                access(&mut m, false, addr, via),
                outcome(Exit::Fault(addr), 1, 0, false),
                "{mode:?} {via:?} load"
            );
            assert_eq!(
                access(&mut m, true, addr, via),
                outcome(Exit::Fault(addr), 0, 1, false),
                "{mode:?} {via:?} store"
            );
        }
    }
}

/// An access on the last page of a region that stays inside the page is on the fast path for both kinds (the
/// page carries `NEXT_*` flags, which only an access running over the edge must act on).
#[test]
fn accesses_inside_a_page_with_edge_flags_stay_fast() {
    for mode in MODES {
        for via in [Via::Register, Via::Constant] {
            let mut m = machine(mode);
            let addr = LAST + PAGE - 4;
            let expected = word(&m, addr);
            assert_eq!(
                access(&mut m, false, addr, via),
                outcome(TRAP1, 0, 0, false),
                "{mode:?} {via:?}"
            );
            assert_eq!(m.reg(1), u64::from(expected), "{mode:?} {via:?}");
            m.set_reg(RegId(1), 0x0102_0304);
            assert_eq!(
                access(&mut m, true, addr, via),
                outcome(TRAP1, 0, 0, false),
                "{mode:?} {via:?}"
            );
            assert_eq!(word(&m, addr), 0x0102_0304, "{mode:?} {via:?}");
        }
    }
}

/// Invalidation clears the code flag of the store table: once the page's last block is killed by a write,
/// stores to the page are fast again.
#[test]
fn killing_the_last_block_of_a_page_makes_its_stores_fast_again() {
    for mode in MODES {
        let mut m = machine(mode);
        m.set_reg(RegId(1), R1);
        let addr = VICTIM + 0x100;
        assert_eq!(
            access(&mut m, true, addr, Via::Register),
            outcome(TRAP1, 0, 1, false),
            "{mode:?} code page"
        );
        assert!(m.jit.write_memory(VICTIM, &ins(TRAP, 7, 0, 0)));
        assert!(!m.jit.memory().has_code(VICTIM, PAGE));
        assert_eq!(
            access(&mut m, true, addr, Via::Register),
            // The victim was killed by the write above and is translated again by the access's run.
            outcome(TRAP1, 0, 0, true),
            "{mode:?} no code"
        );
    }
}
