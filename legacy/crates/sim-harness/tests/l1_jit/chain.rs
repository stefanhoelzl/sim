//! Blocks the block cap cuts, on the real Thumb front end (crates/sim-engine/README.md "Block chaining"): a cut in
//! the default entry state chains its fall-through, a cut inside an IT block returns to the dispatcher. Every
//! program runs compiled with chaining on and off and interpreted, whole and in short slices, and must end as the
//! IR evaluator runs it one instruction at a time (registers, xPSR with the IT state, the trap and its PC).

use std::collections::BTreeSet;

use sim_ir::RegId;
use sim_ir::eval::{EvalState, Exit as EvalExit, eval};
use sim_types::{AccessKind, Addr, Size as IrSize};

use super::*;

/// Where the programs run.
const BASE: u32 = layout::RAM_BASE;

/// Every `(PC, ITSTATE)` an instruction ran at.
type Seen = BTreeSet<(u32, u8)>;

/// An engine's block statistics: `(blocks, chained)`.
type Blocks = (u64, u64);

/// How a program ended: r0-r14, xPSR, the trap and the PC it stopped at.
#[derive(Debug, PartialEq, Eq)]
struct End {
    regs: [u32; 15],
    xpsr: u32,
    trap: TrapId,
    pc: u32,
}

impl End {
    fn of(regs: &CortexMRegisters, trap: TrapId, pc: u32) -> Self {
        let mut r = [0; 15];
        r.copy_from_slice(&regs.r[..15]);
        Self {
            regs: r,
            xpsr: regs.xpsr(0),
            trap,
            pc,
        }
    }
}

/// The initial registers: Thumb state, `r2 = iterations`.
fn initial(iterations: u32) -> CortexMRegisters {
    let mut regs = CortexMRegisters::default();
    regs.set_xpsr_flags(1 << 24);
    regs.r[2] = iterations;
    regs
}

/// The evaluator's state: the register block through the core's layout; the programs make no access and call
/// no helper.
struct Reference(CortexMRegisters);

impl EvalState for Reference {
    type Fault = ();

    fn reg(&mut self, reg: RegId) -> u64 {
        <CpuModel as CoreModel>::LAYOUT.read(&self.0, reg).unwrap()
    }

    fn set_reg(&mut self, reg: RegId, value: u64) {
        <CpuModel as CoreModel>::LAYOUT.write(&mut self.0, reg, value);
    }

    fn load(&mut self, _: Addr, _: IrSize, _: (AccessKind, bool)) -> Result<u32, ()> {
        Err(())
    }

    fn store(&mut self, _: Addr, _: IrSize, _: u32, _: (AccessKind, bool)) -> Result<(), ()> {
        Err(())
    }

    fn helper(&mut self, _: HelperId, _: &[u64]) -> Result<u64, ()> {
        Err(())
    }
}

/// `code` run by the evaluator one instruction at a time (each translated at the entry state it runs in) up to
/// its trap; also every `(PC, ITSTATE)` an instruction ran at.
fn reference(code: &[u16], regs: CortexMRegisters) -> (End, Seen) {
    let cpu = CortexM::builder()
        .spec(CortexMSpec::CORTEX_M33)
        .build()
        .create();
    let isa = cpu.instruction_set();
    let mut state = Reference(regs);
    let mut seen = BTreeSet::new();
    let mut pc = BASE;
    for _ in 0..10_000 {
        let entry = cpu.entry_state(&state.0);
        seen.insert((pc, entry.bits()));
        let mut fetch = |a: u32| code.get(usize::try_from((a - BASE) / 2).ok()?).copied();
        let start = BlockStart { pc, entry };
        let config = cpu.translation_config(&state.0);
        let t = isa.translate(&mut fetch, start, config, 1).unwrap();
        match eval(&t.block, &mut state).unwrap() {
            EvalExit::Jump(next) => pc = next,
            EvalExit::Trap(trap) => return (End::of(&state.0, trap, pc), seen),
            other => panic!("unexpected exit {other:?} at {pc:#x}"),
        }
    }
    panic!("no trap within 10 000 instructions");
}

/// `code` run by an engine of `config` up to its trap, in runs of at most `slice` cycles; the end, the cycles
/// and the engine's statistics `(blocks, chained)`.
fn run(
    config: EngineConfig,
    code: &[u16],
    regs: CortexMRegisters,
    slice: i64,
) -> (End, u64, Blocks) {
    // The chained transitions are counted by code hooks that act at the `Chained` site (profiling.md "Code hooks").
    let hooks = testing::ChainCount::new();
    let (mut jit, mut env) = engine_with(config, Arc::<testing::ChainCount>::clone(&hooks));
    let bytes: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    assert!(jit.write_memory(BASE, &bytes));
    *env.core.registers_mut() = regs;
    let (mut pc, mut cycles) = (BASE, 0);
    for _ in 0..100_000 {
        let r = jit.run(pc, &mut env, slice).unwrap();
        cycles += r.cycles;
        match r.exit {
            Exit::Budget => pc = r.pc,
            Exit::Trap(trap) => {
                let s = hooks.tally();
                return (
                    End::of(env.core.registers(), trap, r.pc),
                    cycles,
                    (s.blocks, s.chained),
                );
            }
            other => panic!("unexpected exit {other:?} at {:#x}", r.pc),
        }
    }
    panic!("no trap within 100 000 runs");
}

/// The engine configurations with block cap `cap`.
fn configs(cap: u16) -> [(&'static str, EngineConfig); 3] {
    [
        ("chained", EngineConfig::compile_first()),
        ("unchained", EngineConfig::compile_first().with_chain(false)),
        ("interpreted", EngineConfig::interpret_only()),
    ]
    .map(|(name, config)| (name, config.with_max_block_instrs(cap)))
}

/// Runs `code` from `regs` with block cap `cap` in every configuration, whole and in slices of 1 to 3 cycles:
/// each ends as the evaluator, and the whole runs take the same cycles. Returns the reference's `(PC, ITSTATE)`
/// set and the statistics of the whole runs, by configuration.
fn agree(code: &[u16], regs: CortexMRegisters, cap: u16) -> (Seen, Vec<Blocks>) {
    let (expected, seen) = reference(code, regs);
    let mut stats = Vec::new();
    let mut whole_cycles = BTreeSet::new();
    for (name, config) in configs(cap) {
        for slice in [1_000_000, 1, 2, 3] {
            let (end, cycles, s) = run(config, code, regs, slice);
            assert_eq!(end, expected, "{name}, cap {cap}, slices of {slice}");
            if slice == 1_000_000 {
                whole_cycles.insert(cycles);
                stats.push(s);
            }
        }
    }
    assert_eq!(whole_cycles.len(), 1, "cap {cap}: cycles {whole_cycles:?}");
    (seen, stats)
}

const ADDS_R0_1: u16 = 0x3001;
const EORS_R1_R0: u16 = 0x4041;
const SUBS_R2_1: u16 = 0x3A01;
const UDF: u16 = 0xDE00;

/// `bne` from the halfword at `index` to the one at `target`.
fn bne(index: usize, target: usize) -> u16 {
    let offset = (i32::try_from(target).unwrap() - i32::try_from(index).unwrap() - 2) & 0xFF;
    0xD100 | u16::try_from(offset).unwrap()
}

/// A loop of 70 straight-line instructions (`r2` iterations): with the block cap of 32 every iteration is two
/// blocks the cap cuts and one ending in the loop branch. Chained, a run dispatches the first iteration's
/// three blocks and the trap block; the other twelve blocks are entered by chaining, eight of them through a
/// cap cut's fall-through.
#[test]
fn cap_cuts_outside_it_blocks_chain_their_fall_through() {
    let mut code: Vec<u16> = (0..70)
        .map(|i| if i % 2 == 0 { ADDS_R0_1 } else { EORS_R1_R0 })
        .collect();
    code.push(SUBS_R2_1);
    code.push(bne(code.len(), 0));
    code.push(UDF);
    let (seen, stats) = agree(&code, initial(5), 32);
    assert_eq!(seen.len(), code.len(), "every instruction ran");
    assert_eq!(stats[0], (16, 12), "chained");
    assert_eq!(stats[1], (16, 0), "unchained");
}

/// A loop whose IT block (`ITTEE EQ` on the low bit of the iteration count) is entered once in the middle, in
/// the default entry state, before it runs from its start: the block at the middle is then linked for the default
/// state. With a block cap of 2 the block at the `IT` ends inside the IT block, right before that middle: it
/// must return to the dispatcher (which enters the middle with its ITSTATE), not chain into the linked block,
/// which would run the conditional instructions unconditionally. Every other cap cuts elsewhere or before the
/// IT block; all must agree.
#[test]
fn cap_cuts_inside_it_blocks_return_to_the_dispatcher() {
    let code = [
        0x2000, // 0: movs r0, #0
        0xE003, // 2: b 12 (the middle of the IT block)
        0x3001, // 4 (top): adds r0, #1
        0x07C3, // 6: lsls r3, r0, #31 (Z: r0 even)
        0xBF07, // 8: ittee eq
        0x3101, // 10: adds r1, #1
        0x3102, // 12 (middle): adds r1, #2
        0x3404, // 14: adds r4, #4
        0x4061, // 16: eors r1, r4
        0x3A01, // 18: subs r2, #1
        0xD1F6, // 20: bne 4
        UDF,    // 22
    ];
    let middle = BASE + 12;
    for cap in [1, 2, 3, 4, 5, 6, 32] {
        let (seen, stats) = agree(&code, initial(6), cap);
        assert!(
            seen.contains(&(middle, 0)) && seen.iter().any(|&(pc, it)| pc == middle && it != 0),
            "the middle runs in the default state and inside the IT block: {seen:?}"
        );
        assert_eq!(stats[1].1, 0, "cap {cap}: unchained");
        if cap == 2 {
            assert!(stats[0].1 > 0, "cap 2: chained elsewhere: {stats:?}");
        }
    }
}
