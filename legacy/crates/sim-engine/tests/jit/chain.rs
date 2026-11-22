//! Block chaining (crates/sim-engine/README.md "Block chaining"): whole blocks at the default entry state enter their successors
//! through the entry cells. Chaining must not change behavior: runs with and without it give the same exits,
//! PCs, cycles, registers, memory and MMIO events, also when runs are split at every cycle, around
//! self-modifying stores and bus-master writes into linked blocks, code resets, and for random programs
//! (breakpoints: breakpoints.rs). Chained blocks do not grow the stack.

use std::sync::Arc;

use proptest::prelude::*;
use proptest::test_runner::{RngSeed, TestRunner};
use sim_engine::{EngineConfig, Execution, Exit, RegionKind, RunResult};
use sim_ir::{RegId, TrapId};

use crate::support::{DMA_HELPER, MMIO, Machine, RAM, ROM, TestEnv, jit_with, ram_of, regs_of};
use crate::toy::*;
use sim_engine::testing::ChainCount;

const DATA: u32 = RAM + 0x8000;
/// A second RAM region right after the first one: programs cross the 64 KiB chunk edge of the entry table.
const RAM2: u32 = RAM + 0x1_0000;

const CHAINED: EngineConfig = EngineConfig::compile_first()
    .with_specialize(true)
    .with_max_block_instrs(32)
    .with_garbage_limit(1 << 20)
    .with_chain(true)
    .with_regions(false);

const UNCHAINED: EngineConfig = CHAINED.with_chain(false);

/// The interpreter (no chaining whatever `chain` says): the same behavior again (execution.md "Concepts").
const INTERPRETED: EngineConfig = CHAINED.with_execution(Execution::Interpret);

/// Everything observable after a run.
#[derive(Debug, PartialEq, Eq)]
struct Outcome {
    exit: Exit<u32>,
    pc: u32,
    cycles: u64,
    regs: Vec<u64>,
    ram: Vec<u8>,
    rom: Vec<u8>,
    mmio: crate::support::Mmio,
}

impl Machine {
    fn outcome(&self, r: RunResult<u32>) -> Outcome {
        let (ram, rom) = ram_of(self.jit.memory());
        Outcome {
            exit: r.exit,
            pc: r.pc,
            cycles: r.cycles,
            regs: regs_of(&self.env.core),
            ram,
            rom,
            mmio: self.env.mmio.clone(),
        }
    }
}

/// r1 = 10; loop: r1 -= 1; r2 += 3; bnz r1 loop; r4 = RAM + 0x20; jr r4 | 0x20: trap 1
fn loop_and_indirect() -> Vec<[u8; 4]> {
    let [h, l] = li(4, RAM + 0x24);
    vec![
        ins(ADDI, 1, 1, 10),
        ins(ADDI, 1, 1, 0xFF), // RAM + 4
        ins(ADDI, 2, 2, 3),
        ins(BNZ, 1, 0xFE, 0),
        h, // RAM + 16
        l,
        ins(JR, 4, 0, 0),
        ins(0, 0, 0, 0),
        ins(B, 0xFF, 0, 0), // RAM + 32, never reached
        ins(TRAP, 1, 0, 0), // RAM + 36
    ]
}

/// Cycles of `loop_and_indirect` (costs are opcode + 1).
const LOOP_CYCLES: u64 = 2 + 10 * (2 + 2 + 6) + 2 * 10 + 7 + 8;

#[test]
fn chained_runs_match_unchained_runs() {
    let mut outcomes = Vec::new();
    for config in [CHAINED, UNCHAINED] {
        let mut m = Machine::new(config, RAM, &loop_and_indirect());
        let r = m.run(RAM, 1_000);
        assert_eq!(
            (r.exit.clone(), r.pc, r.cycles),
            (Exit::Trap(TrapId(1)), RAM + 36, LOOP_CYCLES)
        );
        let s = m.stats();
        // The entry block (with the first iteration), the loop body 9 times, the block after the loop, the
        // trap block.
        assert_eq!(s.blocks, 12, "{config:?}");
        // Chained: the loop body to itself after its first run; every other target was not translated yet.
        assert_eq!(s.chained, if config.chain() { 8 } else { 0 }, "{config:?}");
        outcomes.push(m.outcome(r));
    }
    assert_eq!(outcomes[0], outcomes[1]);
}

/// PROF1-12-chain-site: with code hooks that give the `Chained` site no actions, chain sites do not count: the probes
/// see only the blocks the dispatcher entered (12 blocks, 8 of them chained to); the run is the same.
#[test]
fn uncounted_chaining_counts_dispatched_blocks_only() {
    let counted = Machine::new(CHAINED, RAM, &loop_and_indirect()).run(RAM, 1_000);
    let mut m = Machine::uncounted(CHAINED, RAM, &loop_and_indirect());
    let r = m.run(RAM, 1_000);
    assert_eq!(r, counted);
    let s = m.stats();
    assert_eq!((s.blocks, s.chained), (12 - 8, 0));
}

/// PROF1-12-chain-site: a second run enters only its first block through the dispatcher; every other block is chained
/// to, also indirect targets.
#[test]
fn warm_runs_chain_every_transition() {
    let mut m = Machine::new(CHAINED, RAM, &loop_and_indirect());
    m.run(RAM, 1_000);
    let before = m.stats();
    m.set_reg(RegId(2), 0);
    let r = m.run(RAM, 1_000);
    assert_eq!((r.exit, m.reg(2)), (Exit::Trap(TrapId(1)), 30));
    let s = m.stats();
    assert_eq!(
        (s.blocks - before.blocks, s.chained - before.chained),
        (12, 11)
    );
    assert_eq!(s.translations, before.translations);
}

/// Per-cycle run split (`FAILED_APPROACHES.md`: bugs visible only across run slices): a run cut at every cycle
/// and continued gives the state of one run, with and without chaining, and the cut runs agree.
#[test]
fn runs_split_at_every_cycle_match_one_run() {
    let one = |config| {
        let mut m = Machine::new(config, RAM, &loop_and_indirect());
        let r = m.run(RAM, 1_000);
        m.outcome(r)
    };
    let whole = one(CHAINED);
    assert_eq!(whole, one(UNCHAINED));
    assert_eq!(whole, one(INTERPRETED));
    for cut in 0..=LOOP_CYCLES {
        let mut firsts = Vec::new();
        for config in [CHAINED, UNCHAINED, INTERPRETED] {
            let mut m = Machine::new(config, RAM, &loop_and_indirect());
            let first = m.run(RAM, cut.cast_signed());
            let rest = 1_000 - first.cycles.cast_signed();
            firsts.push(m.outcome(first.clone()));
            // A cut inside the last instruction ends at the trap already.
            let (end, before) = if first.exit == Exit::Budget {
                let r = m.run(first.pc, rest);
                (m.outcome(r), first.cycles)
            } else {
                (m.outcome(first), 0)
            };
            assert_eq!(
                (&end.exit, end.pc, end.cycles + before, &end.regs),
                (&whole.exit, whole.pc, whole.cycles, &whole.regs),
                "cut at {cut}, {config:?}"
            );
        }
        assert_eq!(firsts[0], firsts[1], "cut at {cut}");
        assert_eq!(firsts[0], firsts[2], "cut at {cut}");
    }
}

/// Runs a toy program with chaining on, off, and interpreted; all outcomes must agree.
fn agree(code: &[[u8; 4]], max_block_instrs: u16, prepare: impl Fn(&mut Machine)) -> Outcome {
    let mut all: Vec<Outcome> = [CHAINED, UNCHAINED, INTERPRETED]
        .into_iter()
        .map(|config| {
            let config = config.with_max_block_instrs(max_block_instrs);
            let mut m = Machine::new(config, RAM, code);
            prepare(&mut m);
            let r = m.run(RAM, 1_000);
            m.outcome(r)
        })
        .collect();
    let first = all.remove(0);
    for o in all {
        assert_eq!(first, o);
    }
    first
}

/// Runs the program from `pc` once (translating and linking its blocks), then restores the registers.
fn link_from(m: &mut Machine, pc: u32) {
    assert_eq!(m.run(pc, 1_000).exit, Exit::Trap(TrapId(1)));
    *m.env.core = Default::default();
}

/// A store into the linked next block as the last instruction of a block (`STX` ends the block): the chain
/// site does not enter the stale code. A store into the running block as its last instruction ends it.
#[test]
fn self_modifying_stores_as_the_last_instruction() {
    // r3 = ADDI r5, r5, 7; r4 = RAM + 0x14; [r4] = r3 (block end) | RAM + 0x14: ADDI r5, r5, 1; trap
    let [h, l] = li(3, u32::from_le_bytes(ins(ADDI, 5, 5, 7)));
    let [ah, al] = li(4, RAM + 0x14);
    let code = [
        h,
        l,
        ah,
        al,
        ins(STX, 3, 4, 0),
        ins(ADDI, 5, 5, 1), // RAM + 0x14, overwritten
        ins(TRAP, 1, 0, 0),
    ];
    let o = agree(&code, 32, |m| link_from(m, RAM + 0x14));
    assert_eq!((o.exit, o.regs[5]), (Exit::Trap(TrapId(1)), 7));
    // The store overwrites itself (the running block's last instruction); the successor is linked.
    let into_running = [h, l, ah, al, ins(STX, 3, 4, 0xFC), ins(TRAP, 1, 0, 0)];
    let o = agree(&into_running, 32, |m| link_from(m, RAM + 0x14));
    assert_eq!((o.exit, o.pc), (Exit::Trap(TrapId(1)), RAM + 0x14));
    assert_eq!(&o.ram[0x10..0x14], &ins(ADDI, 5, 5, 7)[..]);
}

/// An exit request by the last instruction of a block (an MMIO store) ends the run before the successor,
/// also when the successor is linked.
#[test]
fn exit_requests_in_the_last_instruction_stop_before_a_linked_successor() {
    let [ah, al] = li(4, MMIO + 0xF0);
    let code = [ah, al, ins(STX, 1, 4, 0), ins(TRAP, 1, 0, 0)];
    let o = agree(&code, 32, |m| link_from(m, RAM + 12));
    assert_eq!((o.exit, o.pc), (Exit::ExitRequested, RAM + 12));
}

/// A block cut by the block cap may end in an entry state other than the default (here the toy `ENT`; in
/// Thumb inside an IT block): it returns to the dispatcher, which asks the entry state, instead of entering
/// the default-state block linked at the next PC.
#[test]
fn blocks_cut_by_the_cap_do_not_chain_their_fall_through() {
    let code = [ins(ENT, 1, 0, 0), ins(ADDI, 1, 1, 1), ins(TRAP, 1, 0, 0)];
    let config = CHAINED.with_max_block_instrs(1);
    let mut m = Machine::new(config, RAM, &code);
    link_from(&mut m, RAM + 4);
    assert_eq!(m.run(RAM, 100).exit, Exit::Trap(TrapId(1)));
    assert_eq!(
        m.env.translations,
        [
            (RAM + 4, 0, 0),
            (RAM + 8, 0, 0),
            (RAM, 0, 0),
            (RAM + 4, 1, 0),
            (RAM + 8, 1, 0)
        ]
    );
}

/// A block cut by the block cap in the default entry state (its translation leaves it) chains its fall-through
/// like a jump: a warm run enters every block after the first by chaining, and the outcome is that of the
/// unchained and the interpreted runs.
#[test]
fn blocks_cut_by_the_cap_in_the_default_state_chain_their_fall_through() {
    let mut code = vec![ins(ADDI, 1, 1, 1); 6];
    code.push(ins(TRAP, 1, 0, 0));
    let o = agree(&code, 2, |_| {});
    assert_eq!((o.exit, o.regs[1]), (Exit::Trap(TrapId(1)), 6));
    for (config, chained) in [(CHAINED, 3), (UNCHAINED, 0)] {
        let mut m = Machine::new(config.with_max_block_instrs(2), RAM, &code);
        m.run(RAM, 1_000);
        let before = m.stats();
        let r = m.run(RAM, 1_000);
        assert_eq!(r.exit, Exit::Trap(TrapId(1)), "{config:?}");
        let s = m.stats();
        // Three blocks of two instructions cut by the cap, then the trap block.
        assert_eq!(
            (s.blocks - before.blocks, s.chained - before.chained),
            (4, chained),
            "{config:?}"
        );
    }
}

/// A block cut by a fetch failure (its next instruction is not memory yet) may end in an entry state other
/// than the default too: once memory is added there and a default-state block is linked at that PC, the cut
/// block still returns to the dispatcher instead of entering it.
#[test]
fn blocks_cut_by_a_fetch_failure_do_not_chain_their_fall_through() {
    let code = [ins(ENT, 1, 0, 0), ins(ADDI, 1, 1, 1)];
    let mut outcomes = Vec::new();
    for config in [CHAINED, UNCHAINED] {
        let mut m = Machine::new(config, RAM2 - 8, &code);
        // The block at the end of RAM ends where the fetch fails.
        assert_eq!(m.run(RAM2 - 8, 100).exit, Exit::Fault(RAM2));
        m.jit.add_region(RAM2, 0x1000, RegionKind::Ram).unwrap();
        assert!(m.jit.write_memory(RAM2, &ins(TRAP, 1, 0, 0)));
        m.set_reg(ENTRY_REG, 0);
        link_from(&mut m, RAM2);
        let r = m.run(RAM2 - 8, 100);
        assert_eq!(
            (r.exit.clone(), r.pc),
            (Exit::Trap(TrapId(1)), RAM2),
            "{config:?}"
        );
        assert_eq!(
            m.env.translations,
            [(RAM2 - 8, 0, 0), (RAM2, 1, 0), (RAM2, 0, 0), (RAM2, 1, 0)],
            "{config:?}"
        );
        outcomes.push(m.outcome(r));
    }
    assert_eq!(outcomes[0], outcomes[1]);
}

/// A block cut by a fetch failure does not chain its fall-through even when it leaves the default entry state
/// (orchestrator decision 2026-10-21): it returns to the dispatcher instead of entering the block linked there
/// once memory is added.
#[test]
fn blocks_cut_by_a_fetch_failure_in_the_default_state_do_not_chain_their_fall_through() {
    let mut m = Machine::new(CHAINED, RAM2 - 4, &[ins(ADDI, 1, 1, 1)]);
    assert_eq!(m.run(RAM2 - 4, 100).exit, Exit::Fault(RAM2));
    m.jit.add_region(RAM2, 0x1000, RegionKind::Ram).unwrap();
    assert!(m.jit.write_memory(RAM2, &ins(TRAP, 1, 0, 0)));
    link_from(&mut m, RAM2);
    let before = m.stats();
    let r = m.run(RAM2 - 4, 100);
    assert_eq!((r.exit, r.pc), (Exit::Trap(TrapId(1)), RAM2));
    let s = m.stats();
    assert_eq!(
        (s.blocks - before.blocks, s.chained - before.chained),
        (2, 0)
    );
}

/// A block entered by chaining stores into itself: the store hits the running block (identified by the
/// chained block's prologue, not by the dispatched block), which ends after the store.
#[test]
fn self_modifying_store_in_a_chained_successor() {
    let [h, l] = li(3, u32::from_le_bytes(ins(ADDI, 5, 5, 7)));
    let [ah, al] = li(4, RAM + 0x1C);
    let code = [
        h,
        l,
        ah,
        al,
        ins(B, 1, 0, 0),
        ins(STW, 3, 4, 0), // RAM + 0x14: chained successor, stores into itself
        ins(ADDI, 6, 6, 1),
        ins(ADDI, 5, 5, 1), // RAM + 0x1C, overwritten
        ins(TRAP, 1, 0, 0),
    ];
    let o = agree(&code, 32, |m| {
        // Link the successor first: run it once, storing elsewhere.
        m.set_reg(RegId(4), u64::from(DATA));
        link_from(m, RAM + 0x14);
    });
    assert_eq!(
        (o.exit, o.regs[5], o.regs[6]),
        (Exit::Trap(TrapId(1)), 7, 1)
    );
}

/// A bus master (DMA helper) writes over a linked block: the block that would chain to it returns to the
/// dispatcher instead, which runs the new code.
#[test]
fn bus_master_writes_into_a_linked_block() {
    let [h, l] = li(3, u32::from_le_bytes(ins(TRAP, 9, 0, 0)));
    let code = [
        h,
        l,
        ins(HLP, 3, DMA_HELPER.0.to_le_bytes()[0], 0),
        ins(B, 1, 0, 0),
        ins(TRAP, 1, 0, 0), // RAM + 0x10, overwritten
    ];
    let o = agree(&code, 32, |m| {
        m.env.dma_target = RAM + 0x10;
        link_from(m, RAM + 0x10);
    });
    assert_eq!((o.exit, o.pc), (Exit::Trap(TrapId(9)), RAM + 0x10));
}

/// Code resets while blocks are linked (flushes, configuration changes) unlink or empty the cells: the next runs
/// retranslate and never enter freed code.
#[test]
fn code_resets_while_linked() {
    let mut m = Machine::new(CHAINED, ROM, &[ins(ADDI, 1, 1, 1), ins(B, 0xFF, 0, 0)]);
    for round in 1..=3u64 {
        let before = m.stats().chained;
        let r = m.run(ROM, 100);
        // 14 whole blocks (13 chained), a 15th chained to that does not fit, and a shortened one.
        assert_eq!((r.exit, m.reg(1)), (Exit::Budget, 15 * round));
        assert_eq!(m.stats().chained - before, 14);
        match round {
            1 => m.jit.flush(),
            _ => m.env.config ^= 1,
        }
    }
    // Per round: the loop block, its shortened variant and the block after that (its budget check ends the
    // run).
    assert_eq!(m.stats().translations, 3 * 3);
}

/// Invalidating a linked block (a host write into it, `Engine::invalidate`) unlinks its cell: blocks that exit to it
/// enter the unlinked stub, which returns to the dispatcher (exact statistics do not count that transition),
/// never the old block (the loop's increment changed) and never a null cell. The retranslated block is linked
/// again.
#[test]
fn invalidated_blocks_return_to_the_dispatcher_through_the_unlinked_stub() {
    let mut m = Machine::new(CHAINED, RAM, &loop_and_indirect());
    assert_eq!(
        (m.run(RAM, 1_000).exit, m.reg(2)),
        (Exit::Trap(TrapId(1)), 30)
    );
    // The block at RAM chains to the loop body (RAM + 4), which chains to itself; both cover the changed
    // instruction and the invalidated range, so both are retranslated, and the transition between them is the
    // one the dispatcher makes.
    let warm = |m: &mut Machine, sum: u64, chained: u64, translations: u64| {
        let before = m.stats();
        m.set_reg(RegId(2), 0);
        let r = m.run(RAM, 1_000);
        assert_eq!((r.exit, m.reg(2)), (Exit::Trap(TrapId(1)), sum));
        let s = m.stats();
        assert_eq!(s.blocks - before.blocks, 12);
        assert_eq!(s.chained - before.chained, chained);
        assert_eq!(s.translations - before.translations, translations);
    };
    warm(&mut m, 30, 11, 0);
    assert!(m.jit.write_memory(RAM + 8, &ins(ADDI, 2, 2, 5)));
    warm(&mut m, 50, 10, 2);
    warm(&mut m, 50, 11, 0);
    m.jit.invalidate(RAM + 4, 4);
    warm(&mut m, 50, 10, 2);
    warm(&mut m, 50, 11, 0);
}

/// Odd PCs have no entry cell: blocks there and jumps to them go through the dispatcher.
#[test]
fn odd_pcs_are_not_chained() {
    let code = [ins(ADDI, 1, 1, 1), ins(B, 0xFF, 0, 0)];
    let mut m = Machine::new(CHAINED, ROM + 0x101, &code);
    let r = m.run(ROM + 0x101, 100);
    assert_eq!((r.exit, m.stats().chained), (Exit::Budget, 0));
    assert_eq!(m.reg(1), 100 / 7 + 1);
    // Setting and removing a breakpoint (each invalidates the blocks around it) does not make them chain.
    for pc in [ROM + 0x101, ROM + 0x200] {
        m.jit.set_breakpoint(pc, true);
        m.jit.set_breakpoint(pc, false);
    }
    m.run(ROM + 0x101, 100);
    assert_eq!(m.stats().chained, 0);
}

/// PLAN7-3: the constant exit targets of a block at an odd PC are odd: they get no entry cell, so neither the
/// taken nor the not-taken exit chains.
#[test]
fn plan7_3_odd_exit_targets_have_no_cell() {
    let code = [ins(ADDI, 1, 1, 1), ins(BNZ, 1, 0xFF, 0)];
    let mut m = Machine::new(CHAINED, ROM + 0x101, &code);
    let r = m.run(ROM + 0x101, 100);
    assert_eq!((r.exit, m.stats().chained), (Exit::Budget, 0));
    let mut unchained = Machine::new(UNCHAINED, ROM + 0x101, &code);
    unchained.run(ROM + 0x101, 100);
    assert!(m.reg(1) > 1);
    assert_eq!(m.reg(1), unchained.reg(1));
}

/// Blocks at exit targets are never entered by chaining.
#[test]
fn exit_targets_are_not_linked() {
    let mut m = Machine::with_exit_targets(CHAINED, RAM, &loop_and_indirect(), |pc| pc >= RAM + 36);
    // The trap block at the exit target is translated by a run that starts there.
    assert_eq!(m.run(RAM + 36, 100).exit, Exit::Trap(TrapId(1)));
    let r = m.run(RAM, 1_000);
    assert_eq!((r.exit, r.pc), (Exit::IndirectBranch, RAM + 36));
}

/// 10^7 chained transitions in one run on a 64 KiB thread: chained blocks tail-call each other, so the
/// stack does not grow.
#[test]
fn chained_blocks_do_not_grow_the_stack() {
    const TRANSITIONS: u64 = 10_000_000;
    let mut ring = vec![ins(B, 1, 0, 0); 15];
    ring.push(ins(B, 0u8.wrapping_sub(15), 0, 0));
    let mut m = Box::new(Machine::new(CHAINED, ROM, &ring));
    // Translate (and link) the ring on this thread: translation needs more stack than running. Boxed: the
    // machine is too large for the small stack.
    assert_eq!(m.run(ROM, 5 * 32).exit, Exit::Budget);
    let before = m.stats().chained;
    let budget = 5 * (TRANSITIONS + 1);
    let worker = std::thread::Builder::new()
        .stack_size(64 << 10)
        .spawn(move || {
            let r = m.run(ROM, budget.cast_signed());
            (r, m.stats().chained)
        })
        .unwrap();
    let (r, after) = worker.join().unwrap();
    assert_eq!((r.exit, r.cycles), (Exit::Budget, budget));
    // The last transition enters the block whose budget check ends the run.
    assert_eq!(after - before, TRANSITIONS + 1);
}

/// Words of branches back to the program before and after it.
const PAD: u8 = 16;

/// The machine of [`fuzz_programs`]: the test map plus RAM across the chunk edge, a cost for every toy
/// opcode (targets inside instructions decode bytes of other fields as opcodes), the program at `base`
/// between branches back to its start (so that runs loop through it).
fn fuzz_machine(config: EngineConfig, base: u32, code: &[[u8; 4]]) -> Machine {
    let hooks = ChainCount::new();
    let mut m = Machine {
        jit: jit_with(config, Arc::<ChainCount>::clone(&hooks), |pc| {
            pc >= 0xF000_0000
        }),
        env: TestEnv::new(Toy),
        hooks,
    };
    m.jit.add_region(RAM2, 0x1000, RegionKind::Ram).unwrap();
    let back = |words: u8| ins(B, 0u8.wrapping_sub(words), 0, 0);
    let before: Vec<_> = (1..=PAD).rev().map(|i| ins(B, i, 0, 0)).collect();
    let len = u8::try_from(code.len()).unwrap();
    let after: Vec<_> = (len..len + PAD).map(back).collect();
    let all = [before, code.to_vec(), after].concat();
    assert!(
        m.jit
            .write_memory(base - 4 * u32::from(PAD), &program(&all))
    );
    m
}

/// Program bases: RAM, across the chunk edge into the second RAM region, flash at a halfword (not word)
/// boundary, and an odd base (no entry cells).
const BASES: [u32; 4] = [RAM + 0x100, RAM2 - 0x20, ROM + 0x102, RAM + 0x301];
/// Toy opcodes, control flow more often than the rest (programs that loop and branch chain more).
const OPS: [u8; 16] = [
    ADDI, ADDI, LDW, STW, STX, B, B, B, BNZ, BNZ, BNZ, JR, JR, MOVW, HLP, TRAP,
];

/// A random toy instruction (no `ENT`: entry states follow the chaining contract).
fn instr() -> impl Strategy<Value = [u8; 4]> {
    (0..OPS.len(), any::<u8>(), any::<u8>(), any::<u8>()).prop_map(|(op, a, b, c)| {
        let op = OPS[op];
        match op {
            // Short branches: loops and jumps inside, before and after the program.
            B => [op, (a % 24).wrapping_sub(12), b, c],
            BNZ => [op, a % 8, (b % 24).wrapping_sub(12), c],
            // Helpers: two plain ones and the bus master (DMA into the program).
            HLP => [
                op,
                a,
                [0, 1, DMA_HELPER.0.to_le_bytes()[0]][usize::from(b % 3)],
                c,
            ],
            LDW | STW | STX => [op, a, b, c % 32],
            _ => [op, a, b, c],
        }
    })
}

/// Register values: targets inside the program (also halfword and odd ones), at the chunk edge, MMIO,
/// unmapped addresses and exit targets.
fn target(base: u32, k: u8) -> u32 {
    match k % 16 {
        0..=7 => base + 4 * u32::from(k / 16 % 16),
        8 | 9 => base + 2 + 4 * u32::from(k / 16 % 4),
        10 => base + 1,
        11 => RAM2,
        12 => RAM2 - 4,
        13 => MMIO + 0xF0,
        _ => 0xF000_0000,
    }
}

/// One random program of [`fuzz_programs`].
type FuzzCase = (Vec<[u8; 4]>, usize, [u8; 8], i64, u16);

/// Runs one fuzz case with chaining on, off, and interpreted; whether the chaining runs
/// chained.
fn fuzz_case((code, base, regs, budget, cap): FuzzCase) -> Result<bool, TestCaseError> {
    let base = BASES[base];
    let mut outcomes = Vec::new();
    let mut chained = false;
    for config in [CHAINED, UNCHAINED, INTERPRETED] {
        let config = config.with_max_block_instrs(cap);
        let mut m = fuzz_machine(config, base, &code);
        // DMA into the program (the helper needs host memory).
        m.env.dma_target = (base + 4 * u32::from(regs[0] % 16)) & !3;
        for (r, &k) in (0u16..).zip(&regs) {
            m.set_reg(RegId(r), u64::from(target(base, k)));
        }
        m.set_reg(ENTRY_REG, 0);
        let r = m.jit.run(base, &mut m.env, budget);
        prop_assert!(r.is_ok(), "{:?}: {}", config, r.unwrap_err());
        chained |= m.stats().chained > 0;
        outcomes.push(m.outcome(r.unwrap()));
    }
    prop_assert_eq!(&outcomes[0], &outcomes[1]);
    prop_assert_eq!(&outcomes[0], &outcomes[2]);
    Ok(chained)
}

/// Random toy programs (random direct and indirect targets inside, outside, at odd addresses, at the chunk
/// edge; stores and DMA into code): chaining on and off, and the interpreter
/// agree. Reach: enough
/// runs actually chain (about half of them when written), so the comparison cannot pass trivially.
#[test]
fn fuzz_programs() {
    let cases = crate::cases::cases(200);
    let strategy = (
        prop::collection::vec(instr(), 1..24),
        0..BASES.len(),
        prop::array::uniform8(any::<u8>()),
        1i64..3_000,
        1u16..8,
    );
    let mut runner = TestRunner::new(ProptestConfig {
        cases,
        rng_seed: RngSeed::Fixed(0x5EED_0005),
        ..ProptestConfig::default()
    });
    let chaining = std::cell::Cell::new(0u32);
    let result = runner.run(&strategy, |case| {
        chaining.set(chaining.get() + u32::from(fuzz_case(case)?));
        Ok(())
    });
    assert!(result.is_ok(), "{}", result.unwrap_err());
    // At least 20 % of the cases chained.
    assert!(
        chaining.get() >= cases / 5,
        "only {} of {cases} fuzz runs chained",
        chaining.get()
    );
}
