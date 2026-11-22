//! Differential tests: random blocks executed by the reference evaluator, by the JIT (specialization on/off,
//! debug checks on/off) and by the interpreter (specialization on/off) must give identical exits, faults,
//! cycles, registers, memory, MMIO events (with access times).

use std::fmt::Write as _;

use proptest::prelude::*;
use proptest::test_runner::RngSeed;
use sim_engine::testing::{self, EverySite};
use sim_engine::{EngineConfig, Exit, RunResult};
use sim_ir::eval::{Exit as EvalExit, eval};
use sim_ir::{AccessKind, Block, Builder, Op, RegId, Size, Terminator, Ty, Val};

use crate::support::{
    ENTRY, EXIT_HELPER, MMIO, Mmio, OneBlock, RefState, SPACE, TestEnv, jit_with, ram_of, regs_of,
    seeded_regs, state_from,
};

/// Everything observable after one block.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Outcome {
    pub(crate) exit: Exit<u32>,
    pub(crate) pc: u32,
    pub(crate) cycles: u64,
    pub(crate) regs: Vec<u64>,
    pub(crate) ram: Vec<u8>,
    pub(crate) rom: Vec<u8>,
    pub(crate) mmio: Mmio,
}

fn instr_pcs(block: &Block) -> Vec<(usize, u32)> {
    block
        .ops()
        .iter()
        .enumerate()
        .filter_map(|(i, op)| match op {
            Op::InstrStart { pc, .. } => Some((i, *pc)),
            _ => None,
        })
        .collect()
}

/// The block cut before instruction `k`, continuing at its PC (a prefix ending at an instruction start is
/// well-formed).
fn truncated(block: &Block, k: usize) -> Block {
    let (at, pc) = instr_pcs(block)[k];
    let prefix = block.ops()[..at].to_vec();
    Block::replay(block.entry_pc(), prefix, Terminator::Jump(pc)).unwrap()
}

/// The reference outcome: evaluator semantics plus the JIT's exit rules (an exit request ends the block
/// after the requesting instruction).
pub(crate) fn expected(block: &Block, regs: &[u64]) -> Outcome {
    let pcs = instr_pcs(block);
    let mut st = RefState::new(regs.to_vec());
    let mut r = eval(block, &mut st);
    let requested = st.exit_at;
    if let Some(k) = requested.filter(|k| k + 1 < pcs.len()) {
        st = RefState::new(regs.to_vec());
        r = eval(&truncated(block, k + 1), &mut st);
    }
    let last_pc = pcs.last().unwrap().1;
    let (exit, pc) = match r {
        Ok(EvalExit::Jump(t) | EvalExit::Indirect(t)) if requested.is_some() => {
            (Exit::ExitRequested, t)
        }
        Ok(EvalExit::Jump(t) | EvalExit::Indirect(t)) => (Exit::Stepped, t),
        Ok(EvalExit::Trap(id)) => (Exit::Trap(id), last_pc),
        Ok(EvalExit::Wait(k)) => (Exit::Wait(k), last_pc),
        Err(a) => (Exit::Fault(a.fault), a.pc),
    };
    Outcome {
        exit,
        pc,
        cycles: st.cycles,
        regs: st.regs,
        ram: st.ram,
        rom: st.rom,
        mmio: st.mmio,
    }
}

/// The JIT outcome of one `step` from the block's entry (the front-end returns the whole block; random
/// registers enter most blocks in a state other than the default, every helper call moves the register
/// block).
pub(crate) fn actual(block: &Block, regs: &[u64], (config, acts): Config) -> Outcome {
    actual_with(block, regs, (config, acts), true)
}

/// [`actual`], with constant addresses resolved by the memory map or (`resolve` false) all through the page
/// table.
fn actual_with(block: &Block, regs: &[u64], (config, acts): Config, resolve: bool) -> Outcome {
    let hooks = if acts {
        EverySite::new()
    } else {
        testing::no_hooks()
    };
    let mut j = jit_with(config, hooks, |_| false);
    let mut env = TestEnv::new(OneBlock(block.clone()));
    env.resolve = resolve;
    *env.core = state_from(regs);
    let RunResult {
        exit, pc, cycles, ..
    } = j.step(ENTRY, &mut env).unwrap();
    let (ram, rom) = ram_of(j.memory());
    Outcome {
        exit,
        pc,
        cycles,
        regs: regs_of(&env.core),
        ram,
        rom,
        mmio: env.mmio,
    }
}

/// The first differences between two outcomes (empty if equal); memory as first differing address.
pub(crate) fn differences(a: &Outcome, b: &Outcome) -> String {
    let mut d = String::new();
    if (&a.exit, a.pc, a.cycles) != (&b.exit, b.pc, b.cycles) {
        let _ = writeln!(
            d,
            "exit {:?}@{:#x} {} vs {:?}@{:#x} {}",
            a.exit, a.pc, a.cycles, b.exit, b.pc, b.cycles
        );
    }
    if a.regs != b.regs {
        let _ = writeln!(d, "regs {:x?} vs {:x?}", a.regs, b.regs);
    }
    for (name, x, y) in [("ram", &a.ram, &b.ram), ("rom", &a.rom, &b.rom)] {
        if let Some(i) = x.iter().zip(y).position(|(p, q)| p != q) {
            let _ = writeln!(d, "{name}[{i:#x}] {} vs {}", x[i], y[i]);
        }
    }
    if a.mmio != b.mmio {
        let _ = writeln!(d, "mmio {:x?} vs {:x?}", a.mmio, b.mmio);
    }
    d
}

/// An engine configuration and whether the engine's code hooks act at every site ([`EverySite`]; else none).
pub(crate) type Config = (EngineConfig, bool);

/// The options of the configurations of [`CONFIGS`] with `execution` and `specialize`.
const fn options(execution: EngineConfig, specialize: bool) -> EngineConfig {
    execution
        .with_specialize(specialize)
        .with_max_block_instrs(32)
        .with_garbage_limit(1 << 20)
        .with_chain(true)
        .with_regions(false)
}

/// The configurations every block runs under: the JIT with specialization on and off and with code hooks acting at
/// every site (PROF1-4-boundary-identical-work: the actions change nothing), and the interpreter with specialization
/// on and off and with hooks acting.
pub(crate) const CONFIGS: [Config; 6] = [
    (options(EngineConfig::compile_first(), true), false),
    (options(EngineConfig::compile_first(), false), false),
    (options(EngineConfig::compile_first(), true), true),
    (options(EngineConfig::interpret_only(), true), false),
    (options(EngineConfig::interpret_only(), false), false),
    (options(EngineConfig::interpret_only(), true), true),
];

/// The interpreter with specialization on (a configuration of [`CONFIGS`]).
pub(crate) const INTERPRETED: Config = CONFIGS[3];

proptest! {
    // Fixed seed: the coverage gate counts the best single instantiation of each generic lowering
    // function, and some lowering paths are rare in random blocks; a fixed seed keeps the covered set
    // deterministic. Random exploration of the lowering happens in the fuzz test (fuzz.rs).
    #![proptest_config(ProptestConfig {
        cases: crate::cases::cases(400),
        rng_seed: RngSeed::Fixed(0x5EED_0001),
        ..ProptestConfig::default()
    })]

    #[test]
    fn jit_matches_the_evaluator(program in SPACE.program(), seed in any::<u64>()) {
        let block = SPACE.build(&program).unwrap();
        let mut optimized = block.clone();
        sim_ir::optimize(&mut optimized);
        let regs = seeded_regs(seed);
        for block in [block, optimized] {
            let want = expected(&block, &regs);
            for config in CONFIGS {
                let d = differences(&actual(&block, &regs, config), &want);
                prop_assert!(d.is_empty(), "jit vs eval with {:?}:\n{}{:#?}", config, d, block);
            }
            let paged = actual_with(&block, &regs, CONFIGS[0], false);
            let d = differences(&paged, &want);
            prop_assert!(d.is_empty(), "jit vs eval, page-table constants:\n{}{:#?}", d, block);
        }
    }
}

/// A slow path that requests an exit ends the block after its instruction with all of that instruction's
/// register writes done, also those the next instruction overwrites unread (the dead-write pass the JIT runs
/// must keep them): after an exit-requesting load, helper call and store.
#[test]
fn exit_requests_keep_writes_the_next_instruction_overwrites() {
    // MMIO addresses with bits 4..8 set request an exit.
    let exiting = u64::from(MMIO + 0xF0);
    let accesses: [fn(&mut Builder, Val) -> Val; 3] = [
        |b, a| b.load(Ty::I32, a, Size::Word, (AccessKind::Data, false)),
        |b, _| b.call_ret(Ty::I32, EXIT_HELPER, &[]),
        |b, a| {
            b.store(a, a, Size::Word, (AccessKind::Data, false));
            b.bin(sim_ir::BinOp::Add, a, a)
        },
    ];
    for access in accesses {
        let mut b = Builder::new(ENTRY);
        b.instr(ENTRY, 2);
        let addr = b.constant(Ty::I32, exiting);
        let value = access(&mut b, addr);
        b.set_reg(RegId(1), value);
        b.instr(ENTRY + 4, 3);
        let seven = b.constant(Ty::I32, 7);
        b.set_reg(RegId(1), seven);
        let block = b.finish(Terminator::Jump(ENTRY + 8)).unwrap();
        let regs = seeded_regs(1);
        let want = expected(&block, &regs);
        assert_eq!((&want.exit, want.pc), (&Exit::ExitRequested, ENTRY + 4));
        assert_ne!(want.regs[1], 7);
        for config in CONFIGS {
            let d = differences(&actual(&block, &regs, config), &want);
            assert!(d.is_empty(), "{config:?}: {d}");
        }
    }
}

/// An exit-requesting MMIO address and a quiet one.
const EXITING: u64 = MMIO as u64 + 0xF0;
const QUIET: u64 = MMIO as u64 + 0x10;

fn load_from(b: &mut Builder, addr: u64) -> Val {
    let a = b.constant(Ty::I32, addr);
    b.load(Ty::I32, a, Size::Word, (AccessKind::Data, false))
}

/// First instructions for [`stops_complete_the_instruction`]: several slow ops in one instruction (the first,
/// the second or both requesting an exit), a slow op inside a conditional region, a conditional region in the
/// rest of the instruction, and a memory write in the rest.
fn stop_bodies() -> [fn(&mut Builder); 6] {
    [
        |b| {
            let x = load_from(b, EXITING);
            b.set_reg(RegId(1), x);
            let y = load_from(b, EXITING + 4);
            let sum = b.bin(sim_ir::BinOp::Add, x, y);
            b.set_reg(RegId(2), sum);
        },
        |b| {
            let x = load_from(b, QUIET);
            b.set_reg(RegId(1), x);
            let y = load_from(b, EXITING);
            b.set_reg(RegId(2), y);
        },
        |b| {
            let x = load_from(b, EXITING);
            let y = load_from(b, QUIET);
            b.set_reg(RegId(1), x);
            b.set_reg(RegId(2), y);
        },
        |b| {
            let r0 = b.get_reg(Ty::I32, RegId(0));
            let skip = b.cmp(sim_ir::CmpOp::Ne, r0, r0);
            let l = b.label();
            b.branch_if(skip, l);
            let x = load_from(b, EXITING);
            b.set_reg(RegId(1), x);
            b.bind(l);
            b.set_reg(RegId(3), r0);
        },
        |b| {
            let x = load_from(b, EXITING);
            b.set_reg(RegId(1), x);
            let zero = b.constant(Ty::I32, 0);
            let nonzero = b.cmp(sim_ir::CmpOp::Ne, x, zero);
            let l = b.label();
            b.branch_if(nonzero, l);
            b.set_reg(RegId(4), zero);
            b.bind(l);
            b.set_reg(RegId(5), x);
        },
        |b| {
            let x = b.call_ret(Ty::I32, EXIT_HELPER, &[]);
            let a = b.constant(Ty::I32, u64::from(crate::support::RAM + 0x40));
            b.store(a, x, Size::Word, (AccessKind::Data, false));
            b.set_reg(RegId(1), x);
        },
    ]
}

/// More first instructions for [`stops_complete_the_instruction`], for the values the rest of the instruction
/// gets: a helper call without result before a register write, a value of an earlier op (also a constant), and
/// a sign-extended load result.
fn value_stop_bodies() -> [fn(&mut Builder); 3] {
    [
        |b| {
            b.call(EXIT_HELPER, &[]);
            let r0 = b.get_reg(Ty::I32, RegId(0));
            b.set_reg(RegId(1), r0);
        },
        |b| {
            let r0 = b.get_reg(Ty::I32, RegId(0));
            let five = b.constant(Ty::I32, 5);
            let x = load_from(b, EXITING);
            let sum = b.bin(sim_ir::BinOp::Add, r0, five);
            b.set_reg(RegId(1), sum);
            b.set_reg(RegId(2), x);
        },
        |b| {
            let a = b.constant(Ty::I32, EXITING);
            let x = b.load_signed(Ty::I32, a, Size::Byte, (AccessKind::Data, false));
            b.set_reg(RegId(1), x);
        },
    ]
}

/// A stop (a slow path requested an exit) completes the rest of the instruction in every shape
/// ([`stop_bodies`]): generated code exits at once if the rest has no effect, else it leaves the rest to the
/// interpreter (tail-less Stop). The next instruction overwrites every register the first one writes, so a
/// value spilled to the wrong slot, a rest run without the stop state or one that is not run shows.
#[test]
fn stops_complete_the_instruction() {
    let bodies = stop_bodies().into_iter().chain(value_stop_bodies());
    for (i, body) in bodies.enumerate() {
        let mut b = Builder::new(ENTRY);
        b.instr(ENTRY, 2);
        body(&mut b);
        b.instr(ENTRY + 4, 3);
        let seven = b.constant(Ty::I32, 7);
        for r in 1..=5 {
            b.set_reg(RegId(r), seven);
        }
        let block = b.finish(Terminator::Jump(ENTRY + 8)).unwrap();
        let regs = seeded_regs(2);
        let want = expected(&block, &regs);
        assert_eq!(
            (&want.exit, want.pc),
            (&Exit::ExitRequested, ENTRY + 4),
            "body {i}"
        );
        for config in CONFIGS {
            let d = differences(&actual(&block, &regs, config), &want);
            assert!(d.is_empty(), "body {i}, {config:?}: {d}");
        }
    }
}

/// A stop in the block's last instruction, with a rest without effect (the exit is the terminator's word if it
/// is a constant: jump, trap, wait) or with a register write, before every kind of terminator (a branch on a
/// value of the rest, an indirect jump to a value defined before the slow op).
#[test]
fn stops_in_the_last_instruction_end_at_the_terminator() {
    let exits: [fn(&mut Builder, Val, Val) -> Terminator; 5] = [
        |_, _, _| Terminator::Jump(ENTRY + 4),
        |b, x, _| {
            let zero = b.constant(Ty::I32, 0);
            let cond = b.cmp(sim_ir::CmpOp::Ne, x, zero);
            Terminator::Branch {
                cond,
                taken: ENTRY + 8,
                not_taken: ENTRY + 4,
            }
        },
        |_, _, target| Terminator::Indirect(target),
        |_, _, _| Terminator::Trap(sim_ir::TrapId(3)),
        |_, _, _| Terminator::Wait(sim_ir::WaitKind(1)),
    ];
    for (i, exit) in exits.into_iter().enumerate() {
        for writes in [false, true] {
            let mut b = Builder::new(ENTRY);
            b.instr(ENTRY, 2);
            let target = b.constant(Ty::I32, u64::from(ENTRY + 12));
            let x = load_from(&mut b, EXITING);
            if writes {
                b.set_reg(RegId(1), x);
            }
            let t = exit(&mut b, x, target);
            let block = b.finish(t).unwrap();
            let regs = seeded_regs(4);
            let want = expected(&block, &regs);
            for config in CONFIGS {
                let d = differences(&actual(&block, &regs, config), &want);
                assert!(d.is_empty(), "exit {i}, writes {writes}, {config:?}: {d}");
            }
        }
    }
}

/// The JIT and the interpreter run `block` from `regs` as the evaluator does.
fn assert_matches(block: &Block, regs: &[u64]) {
    for config in [CONFIGS[0], INTERPRETED] {
        let d = differences(&actual(block, regs, config), &expected(block, regs));
        assert!(d.is_empty(), "{config:?}: {d}{block:#?}");
    }
}

/// Shifts and rotates by constant amounts (in range, at and beyond the width) at every width.
#[test]
fn constant_shifts_match_the_evaluator() {
    use sim_ir::BinOp::{AShr, LShr, RotL, RotR, Shl};
    let regs = seeded_regs(3);
    for (reg, ty) in [(0, Ty::I32), (12, Ty::I8), (13, Ty::I16), (14, Ty::I64)] {
        let width = u64::from(ty.bits());
        for op in [Shl, LShr, AShr, RotR, RotL] {
            for amount in [0, 1, width - 1, width, width + 3] {
                let mut b = Builder::new(ENTRY);
                b.instr(ENTRY, 2);
                let value = b.get_reg(ty, RegId(reg));
                let by = b.constant(ty, amount);
                let shifted = b.bin(op, value, by);
                b.set_reg(RegId(reg), shifted);
                assert_matches(&b.finish(Terminator::Jump(ENTRY + 4)).unwrap(), &regs);
            }
        }
    }
}

/// Carry arithmetic with a constant carry input of 0, with and without its flags in use.
#[test]
fn carry_arithmetic_without_carry_input_matches_the_evaluator() {
    for seed in 0..8 {
        let state = seeded_regs(seed);
        for (add, flags) in [(true, true), (false, true), (true, false), (false, false)] {
            let mut b = Builder::new(ENTRY);
            b.instr(ENTRY, 2);
            let lhs = b.get_reg(Ty::I32, RegId(0));
            let rhs = b.get_reg(Ty::I32, RegId(1));
            let zero = b.constant(Ty::I1, 0);
            let (sum, carry, overflow) = if add {
                b.add_carry(lhs, rhs, zero)
            } else {
                b.sub_borrow(lhs, rhs, zero)
            };
            b.set_reg(RegId(2), sum);
            if flags {
                b.set_reg(RegId(8), carry);
                b.set_reg(RegId(9), overflow);
            }
            assert_matches(&b.finish(Terminator::Jump(ENTRY + 4)).unwrap(), &state);
        }
    }
}
