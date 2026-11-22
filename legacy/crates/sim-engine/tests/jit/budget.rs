//! Exact budget (engine.md "Exact budget", jit-memory.md "Machine bits"): a run ends at the first instruction boundary at
//! or after its budget, through shortened variants of the block the budget ends in, cached by their length.
//! The reference is the same program executed one instruction per step.

use proptest::prelude::*;
use proptest::test_runner::RngSeed;
use sim_engine::{EngineConfig, Exit, RunResult};
use sim_ir::{RegId, TrapId};

use crate::support::{MMIO, MODES, Machine, RAM, in_mode, initial_byte, regs_of};
use crate::toy::*;

const DATA: u32 = RAM + 0x8000;
const ITERATIONS: u8 = 6;
/// Bytes the program stores to (one word per iteration).
const DATA_LEN: u32 = 4 * ITERATIONS as u32;
/// Cycles up to the trap (costs are opcode + 1): setup ADDI + 2 MOVW, per iteration ADDI, MOVW, STW, LDW,
/// 2 ADDI, BNZ.
const PROGRAM_CYCLES: u64 = 2 + 2 * 10 + ITERATIONS as u64 * (2 + 10 + 4 + 3 + 2 + 2 + 6);
/// Cycles of the trap instruction.
const TRAP_CYCLES: u64 = 8;

/// Instructions of mixed costs: r1 = ITERATIONS; r4 = DATA; loop: r2 += 3; r3 = r3 << 16 | 0x1234;
/// [r4] = r2; r5 = [r4]; r4 += 4; r1 -= 1; bnz r1 loop; trap 1.
fn mixed() -> Vec<[u8; 4]> {
    let [h, l] = li(4, DATA);
    vec![
        ins(ADDI, 1, 1, ITERATIONS),
        h,
        l,
        ins(ADDI, 2, 2, 3), // loop: RAM + 12
        ins(MOVW, 3, 0x34, 0x12),
        ins(STW, 2, 4, 0),
        ins(LDW, 5, 4, 0),
        ins(ADDI, 4, 4, 4),
        ins(ADDI, 1, 1, 0xFF),
        ins(BNZ, 1, 0xFA, 0),
        ins(TRAP, 1, 0, 0),
    ]
}

/// Block caps: one block per loop iteration, and blocks cut by the cap.
const CAPS: [u16; 2] = [32, 3];

fn machine(max_block_instrs: u16) -> Machine {
    machine_in(EngineConfig::compile_first(), max_block_instrs)
}

/// [`machine`] in execution mode `mode`.
fn machine_in(mode: EngineConfig, max_block_instrs: u16) -> Machine {
    let config = mode.with_max_block_instrs(max_block_instrs);
    Machine::new(config, RAM, &mixed())
}

/// What a run leaves behind besides its result.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Snapshot {
    regs: Vec<u64>,
    data: Vec<u8>,
}

impl Machine {
    fn snapshot(&self) -> Snapshot {
        let mut data = vec![0; DATA_LEN as usize];
        assert!(self.jit.memory().read(DATA, &mut data));
        Snapshot {
            regs: regs_of(&self.env.core),
            data,
        }
    }

    /// Back to the program's initial state (translated code stays cached).
    fn restart(&mut self) {
        *self.env.core = Default::default();
        let data: Vec<u8> = (DATA..DATA + DATA_LEN).map(initial_byte).collect();
        assert!(self.jit.write_memory(DATA, &data));
    }
}

/// An instruction boundary of the stepped reference: cycles from the start, the next PC and the state.
struct Boundary {
    cycles: u64,
    pc: u32,
    state: Snapshot,
}

/// Every instruction boundary of the program up to the trap, stepped one instruction at a time.
fn boundaries() -> Vec<Boundary> {
    let mut m = machine(32);
    let mut at = Boundary {
        cycles: 0,
        pc: RAM,
        state: m.snapshot(),
    };
    let mut all = Vec::new();
    loop {
        let r = m.step(at.pc);
        if r.exit != Exit::Stepped {
            assert_eq!((r.exit, r.cycles), (Exit::Trap(TrapId(1)), TRAP_CYCLES));
            break;
        }
        let next = Boundary {
            cycles: at.cycles + r.cycles,
            pc: r.pc,
            state: m.snapshot(),
        };
        all.push(std::mem::replace(&mut at, next));
    }
    all.push(at);
    assert_eq!(all.last().unwrap().cycles, PROGRAM_CYCLES);
    all
}

/// Every budget from 0 to past the program end, for blocks of mixed instruction costs (whole blocks, blocks
/// cut by the cap, and shortened variants of both): the run ends at the first instruction boundary at or
/// after the budget (`cycles >= budget` and `cycles - cost of the last instruction < budget`), in the state
/// the stepped reference has there. Budgets past the last boundary end at the trap. In every execution mode.
#[test]
fn runs_end_at_the_first_instruction_boundary_at_or_after_the_budget() {
    let reference = boundaries();
    // One thread per (mode, cap): the checks are independent and instrumented builds run them for seconds.
    std::thread::scope(|s| {
        for (mode, cap) in MODES.into_iter().flat_map(|m| CAPS.map(|c| (m, c))) {
            let reference = &reference;
            s.spawn(move || budgets_end_at_the_first_boundary(reference, mode, cap));
        }
    });
}

fn budgets_end_at_the_first_boundary(reference: &[Boundary], mode: EngineConfig, cap: u16) {
    let mut m = machine_in(mode, cap);
    for budget in 0..=PROGRAM_CYCLES + TRAP_CYCLES {
        m.restart();
        let r = m.run(RAM, budget.cast_signed());
        let k = reference.partition_point(|b| b.cycles < budget);
        let Some(end) = reference.get(k) else {
            let trap = (Exit::Trap(TrapId(1)), PROGRAM_CYCLES + TRAP_CYCLES);
            assert_eq!(
                (r.exit, r.cycles),
                trap,
                "budget {budget}, cap {cap}, {mode:?}"
            );
            continue;
        };
        let last = k
            .checked_sub(1)
            .map_or(0, |i| end.cycles - reference[i].cycles);
        assert!(r.cycles >= budget && r.cycles - last < budget || budget == 0);
        let want = (Exit::Budget, end.pc, end.cycles, &end.state);
        let got = (r.exit, r.pc, r.cycles, &m.snapshot());
        assert_eq!(got, want, "budget {budget}, cap {cap}, {mode:?}");
    }
}

/// A budget of zero or below executes nothing.
#[test]
fn runs_without_budget_execute_nothing() {
    let mut m = machine(32);
    m.set_reg(RegId(2), 7);
    for budget in [0, -5] {
        let r = m.run(RAM + 12, budget);
        assert_eq!((r.exit, r.pc, r.cycles), (Exit::Budget, RAM + 12, 0));
        assert_eq!(m.reg(2), 7);
    }
}

/// A shortened variant is translated once per length; whole blocks and other lengths stay cached next to it.
#[test]
fn shortened_variants_are_cached_by_length() {
    let mut m = machine(32);
    // The first block: ADDI (2), MOVW (10), MOVW (10), ... Budgets 1 and 2 end after the first instruction,
    // budget 3 after the second.
    let runs = [(1, 1), (1, 1), (2, 1), (3, 2), (2, 1), (3, 2), (1_000, 0)];
    for (budget, prefix) in runs {
        m.restart();
        let r = m.run(RAM, budget);
        if prefix > 0 {
            let at = RAM + 4 * prefix;
            assert_eq!((r.exit, r.pc), (Exit::Budget, at), "budget {budget}");
        }
    }
    // Each run continues after the variant to the next block, whose budget check ends it there: the first
    // block, its prefix of one instruction and the block after it, its prefix of two and the block after
    // that; then the loop block and the trap.
    assert_eq!(m.stats().translations, 7);
    assert_eq!(
        m.env.translations,
        [
            (RAM, 0, 0),
            (RAM, 0, 0),
            (RAM + 4, 0, 0),
            (RAM, 0, 0),
            (RAM + 8, 0, 0),
            (RAM + 12, 0, 0),
            (RAM + 40, 0, 0)
        ]
    );
}

/// With `compile_first()` only whole blocks are compiled (engine.md "Exact budget"):
/// a run ending mid-block runs its shortened variant in the interpreter (the only interpreted block of the
/// mode), however often the length recurs, with the results of the `interpreted` mode.
#[test]
fn jit_mode_interprets_shortened_variants() {
    let mut jit = machine_in(EngineConfig::compile_first(), 32);
    let mut reference = machine_in(EngineConfig::interpret_only(), 32);
    // Budget 3 ends after the second instruction of the first block; the whole block is never run.
    for round in 1..=3 {
        jit.restart();
        reference.restart();
        let before = jit.stats();
        let a = jit.run(RAM, 3);
        let interpreted = jit.stats().since(&before).interpreted;
        assert_eq!(interpreted, 1, "one prefix run in round {round}");
        let b = reference.run(RAM, 3);
        assert_eq!((a.exit, a.pc, a.cycles), (b.exit, b.pc, b.cycles));
        assert_eq!(jit.snapshot(), reference.snapshot());
        assert_eq!(a.pc, RAM + 8);
    }
    // A run to the trap executes whole compiled blocks only: no further interpreted block.
    jit.restart();
    let before = jit.stats();
    assert_eq!(jit.run(RAM, 1_000).exit, Exit::Trap(TrapId(1)));
    assert_eq!(jit.stats().interpreted, before.interpreted);
    // A step's instruction stays compiled, also when a shortened variant of one instruction is cached.
    jit.restart();
    jit.run(RAM, 1);
    let interpreted = jit.stats().interpreted;
    jit.restart();
    assert_eq!(jit.step(RAM).exit, Exit::Stepped);
    assert_eq!(jit.stats().interpreted, interpreted);
}

/// A slow path in a shortened variant that requests an exit ends the run after its instruction, before the
/// budget end, as in a whole block.
#[test]
fn exit_requests_in_shortened_variants_end_the_run() {
    for mode in MODES {
        let [ah, al] = li(4, MMIO + 0xF0);
        let code = [
            ah,
            al,
            ins(ADDI, 2, 2, 1),
            ins(LDW, 1, 4, 0),
            ins(ADDI, 2, 2, 1),
            ins(ADDI, 2, 2, 1),
            ins(TRAP, 1, 0, 0),
        ];
        let mut m = Machine::new(in_mode(mode), RAM, &code);
        // Instruction ends at 10, 20, 22, 25, 27, 29: budget 26 runs the first five, the load ends the run.
        let r = m.run(RAM, 26);
        assert_eq!(
            (r.exit, r.pc, r.cycles),
            (Exit::ExitRequested, RAM + 16, 25)
        );
        assert_eq!(m.reg(2), 1);
    }
}

/// A shortened variant that stores into its own code ends after the store; the run continues with the new
/// code (shortened again) up to the first instruction boundary at or after the budget end.
#[test]
fn shortened_variants_may_modify_themselves() {
    for mode in MODES {
        let [h, l] = li(3, u32::from_le_bytes(ins(ADDI, 5, 5, 7)));
        let [ah, al] = li(4, RAM + 24);
        let code = [
            h,
            l,
            ah,
            al,
            ins(STW, 3, 4, 0),
            ins(ADDI, 6, 6, 1),
            ins(ADDI, 5, 5, 1), // RAM + 24, overwritten by the store
            ins(ADDI, 6, 6, 1),
            ins(TRAP, 1, 0, 0),
        ];
        let mut m = Machine::new(in_mode(mode), RAM, &code);
        // Instruction ends at 10, 20, 30, 40, 44, 46, 48, 50: budget 47 ends after the instruction at RAM + 24.
        let r = m.run(RAM, 47);
        assert_eq!((r.exit, r.pc, r.cycles), (Exit::Budget, RAM + 28, 48));
        assert_eq!((m.reg(5), m.reg(6)), (7, 1));
    }
}

/// The state and time of a run with budget `b1 + .. + bk` from the program start (in the JIT).
fn one_run(cap: u16, total: u64) -> (RunResult<u32>, Snapshot) {
    let mut m = machine(cap);
    let r = m.run(RAM, total.cast_signed());
    (r, m.snapshot())
}

proptest! {
    // Fixed seed: deterministic coverage (FAILED_APPROACHES.md, A-jit-trust).
    #![proptest_config(ProptestConfig {
        cases: crate::cases::cases(64),
        rng_seed: RngSeed::Fixed(0x5EED_0003),
        ..ProptestConfig::default()
    })]

    /// Split-run invariance: runs back to back up to the absolute times `b1`, `b1 + b2`, .. (each budget is
    /// the time left to the next target, as the machine computes it, so overshoot is not lost) end in the
    /// same state, PC, exit and total cycles as one run with the sum of the budgets, in every execution mode.
    #[test]
    fn split_runs_match_one_run(budgets in prop::collection::vec(0u64..40, 1..10)) {
        for (mode, cap) in MODES.into_iter().flat_map(|m| CAPS.map(|c| (m, c))) {
            let mut m = machine_in(mode, cap);
            let (mut now, mut target, mut pc) = (0u64, 0u64, RAM);
            let mut exit = Exit::Budget;
            for b in &budgets {
                target += b;
                let r = m.run(pc, target.cast_signed() - now.cast_signed());
                (now, pc, exit) = (now + r.cycles, r.pc, r.exit);
                if exit != Exit::Budget {
                    break;
                }
            }
            let (one, state) = one_run(cap, target);
            prop_assert_eq!((one.exit, one.pc, one.cycles), (exit, pc, now));
            prop_assert_eq!(state, m.snapshot());
        }
    }
}
