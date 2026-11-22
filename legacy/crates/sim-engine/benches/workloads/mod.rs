//! The JIT benchmark workloads with the toy ISA of the tests: block-to-block transitions (flash and RAM PCs,
//! direct and indirect branches; chained, and through the dispatcher without chaining) and the memory fast
//! path, with `compile_first()`; the same ring and load loop with `interpret_only()`
//! (specs/architecture/execution.md: the perf gate measures `compile_first()` and `interpret_only()`). Shared by the criterion bench (`benches/jit.rs`) and the
//! fixed-iteration runner of the gate's speed check (`examples/perf_runner.rs`); a new workload is one
//! entry in [`WORKLOADS`].

#[expect(
    dead_code,
    reason = "shared with the tests, which use all of it; the workloads use a subset"
)]
#[path = "../../tests/jit/toy.rs"]
mod toy;

use std::hint::black_box;

use sim_engine::{Access, BusCx, Engine, EngineConfig, Env, Execution, Exit, RegionKind};
use sim_ir::Translation;
use sim_ir::{BlockStart, HelperId};
use sim_types::{StateLayout, StateSlot};
use toy::{ADDI, B, BNZ, JR, LDW, Toy, ins, program};

const ROM: u32 = 0x0800_0000;
const RAM: u32 = 0x2000_0000;
const DATA: u32 = RAM + 0x8000;
const BLOCKS: u64 = 10_000;
const ITERATIONS: u64 = 1_000;

/// One benchmark: `setup` builds the JIT and loads the program, [`Prepared::iteration`] is the measured unit.
pub(crate) struct Workload {
    pub(crate) group: &'static str,
    pub(crate) name: &'static str,
    /// Throughput elements (blocks, loads) of one iteration.
    pub(crate) elements: u64,
    pub(crate) setup: fn() -> Prepared,
}

/// Every workload, in report order.
pub(crate) const WORKLOADS: &[Workload] = &[
    Workload {
        group: "dispatch",
        name: "direct_flash",
        elements: BLOCKS,
        setup: || ring(ROM),
    },
    Workload {
        group: "dispatch",
        name: "direct_ram",
        elements: BLOCKS,
        setup: || ring(RAM),
    },
    Workload {
        group: "dispatch",
        name: "indirect_flash",
        elements: BLOCKS,
        setup: indirect,
    },
    Workload {
        group: "dispatch",
        name: "unchained_flash",
        elements: BLOCKS,
        setup: || {
            let config = EngineConfig::default().with_chain(false);
            ring_with(config, ROM)
        },
    },
    Workload {
        group: "fast_path_load",
        name: "loop_with_0_loads",
        elements: ITERATIONS,
        setup: || load_loop(0),
    },
    Workload {
        group: "fast_path_load",
        name: "loop_with_32_loads",
        elements: ITERATIONS * 32,
        setup: || load_loop(32),
    },
    Workload {
        group: "interpreted",
        name: "direct_flash",
        elements: BLOCKS,
        setup: || ring_with(interpreted(EngineConfig::default()), ROM),
    },
    Workload {
        group: "interpreted",
        name: "loop_with_32_loads",
        elements: ITERATIONS * 32,
        setup: || load_loop_with(interpreted(load_loop_config()), 32),
    },
];

/// `config` in the execution mode of `interpret_only()`.
const fn interpreted(config: EngineConfig) -> EngineConfig {
    config.with_execution(Execution::Interpret)
}

/// The register block; one translation configuration and entry state.
struct BenchEnv([u32; 8]);

impl Env for BenchEnv {
    type Fault = u32;
    type State = [u32; 8];
    type Config = ();
    type Entry = ();

    fn registers(&mut self) -> &mut [u32; 8] {
        &mut self.0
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
        Toy::decode(cx.memory(), start.pc, 0, max)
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

/// A JIT with its program loaded, the entry PC and the cycle budget of one iteration.
pub(crate) struct Prepared {
    /// The JIT (the runner of the speed check reads its code cache size after the run).
    pub(crate) jit: Engine<u32, (), (), [u32; 8]>,
    env: BenchEnv,
    pc: u32,
    budget: i64,
}

impl Prepared {
    fn new(config: EngineConfig, base: u32, code: &[[u8; 4]], budget: i64) -> Self {
        let slots: Vec<StateSlot> = (0..8)
            .map(|i| StateSlot {
                name: "r",
                offset: 4 * i,
                width: 4,
            })
            .collect();
        let layout = StateLayout::from_vec(slots).unwrap();
        let mut jit = Engine::new(
            sim_types::LayoutOf::fit(layout).unwrap(),
            config,
            std::sync::Arc::new(sim_engine::NoHooks),
        );
        jit.add_region(ROM, 0x1_0000, RegionKind::Rom).unwrap();
        jit.add_region(RAM, 0x1_0000, RegionKind::Ram).unwrap();
        assert!(jit.write_memory(base, &program(code)));
        Self {
            jit,
            env: BenchEnv([0; 8]),
            pc: base,
            budget,
        }
    }

    fn set_register(&mut self, reg: u8, value: u32) {
        self.env.0[usize::from(reg)] = value;
    }

    /// Runs one iteration: until the budget is used up (any other exit is a benchmark bug).
    pub(crate) fn iteration(&mut self) {
        let r = self.jit.run(self.pc, &mut self.env, self.budget).unwrap();
        assert_eq!(black_box(r).exit, Exit::Budget);
    }
}

/// Cycle cost of one toy instruction (cost table `1..=16`, class = opcode).
fn cost(op: u8) -> i64 {
    i64::from(op) + 1
}

/// 128 one-instruction blocks `B +1` in a ring at `base`: every block exit is a chained transition.
fn ring(base: u32) -> Prepared {
    ring_with(EngineConfig::default(), base)
}

/// The ring of [`ring`] under `config` (without chaining, every block exit is a dispatch).
fn ring_with(config: EngineConfig, base: u32) -> Prepared {
    let mut code = vec![ins(B, 1, 0, 0); 127];
    code.push(ins(B, 0u8.wrapping_sub(127), 0, 0));
    Prepared::new(config, base, &code, cost(B) * BLOCKS.cast_signed())
}

/// A self-loop `JR r4`: an indirect branch to the same block.
fn indirect() -> Prepared {
    let mut p = Prepared::new(
        EngineConfig::default(),
        ROM,
        &[ins(JR, 4, 0, 0)],
        cost(JR) * BLOCKS.cast_signed(),
    );
    p.set_register(4, ROM);
    p
}

/// The configuration of the load loops: blocks long enough for 32 loads.
fn load_loop_config() -> EngineConfig {
    EngineConfig::default().with_max_block_instrs(64)
}

/// A one-block loop of `loads` word loads from RAM through a register (page-table fast path), with a budget
/// of exactly [`ITERATIONS`] loop iterations (the block cost is charged at entry).
fn load_loop(loads: u8) -> Prepared {
    load_loop_with(load_loop_config(), loads)
}

/// [`load_loop`] under `config`.
fn load_loop_with(config: EngineConfig, loads: u8) -> Prepared {
    let mut code: Vec<[u8; 4]> = (0..loads).map(|i| ins(LDW, 1, 4, 4 * (i % 16))).collect();
    code.push(ins(ADDI, 2, 2, 0xFF));
    code.push(ins(BNZ, 2, 0u8.wrapping_sub(loads + 1), 0));
    let per_iteration = i64::from(loads) * cost(LDW) + cost(ADDI) + cost(BNZ);
    let mut p = Prepared::new(config, RAM, &code, per_iteration * ITERATIONS.cast_signed());
    p.set_register(4, DATA);
    p
}
