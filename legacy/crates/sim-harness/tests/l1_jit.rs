//! The L1 vectors (tests/vectors/README.md) through the engine: every stored vector of `thumb/*.json` and the
//! QEMU outcome of every disagreement record, run as one instruction of the real Thumb front-end on the real
//! Cortex-M register block, compiled by the JIT and interpreted, against the same oracle expectation the
//! front-end's evaluator test (`sim-isa-thumb`, tests/thumb/vectors.rs) checks (`sim-l1-format`'s replay:
//! exit or fault, r0-r15, xPSR with every flag incl. V, Q, GE and the IT state, S0-S31 and FPSCR, memory;
//! the FP context registers CPACR and FPDSCR go through the core's window, FPCA through CONTROL, as software
//! sets them, so the soft-float helpers' `u64` results pass the int-only adapters). The evaluator test
//! cannot see the lowering; before this test no Thumb-level test failed when V or a saturation flag was
//! dropped from it (`FAILED_APPROACHES.md`, A-jit-flags). It lives here because the engine and the Cortex-M
//! core are dev-dependencies of this crate only (`tools/layers/layers.toml`).
//!
//! Three ways to run the instruction:
//! - `Engine::step` with `compile_first()`: a one-instruction block, compiled (the lowering);
//! - `Engine::step` with `interpret_only()`: a one-instruction program;
//! - `Engine::run` with a budget of one cycle with `interpret_only()`: the shortened prefix of the block at the
//!   PC, as the machine runs short slices (engine.md "Exact budget"; the
//!   `compile_first()` execution mode runs the same prefix program after compiling the whole block, which adds no coverage and
//!   costs ~30 s in an unoptimized build).
//!
//! Module `chain`: Thumb programs through the same environment, chaining the blocks the block cap cuts.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

#[path = "l1_jit/chain.rs"]
mod chain;

use std::sync::{Arc, OnceLock};

use sim_cortex_m::{CortexM, CortexMRegisters, CortexMSpec};
use sim_engine::{
    Access, BusCx, CodeHooks, Engine, EngineConfig, EngineProbe, Env, Exit, RegionKind, RunResult,
    testing,
};
use sim_harness::l1::oracle::layout;
use sim_harness::l1::replay::{self, Actual, Case, Cases};
use sim_harness::l1::state::FpState;
use sim_ir::{HelperId, Translation, TrapId};
use sim_isa::{BlockStart, InstructionSet, TranslateError};
use sim_isa_thumb::{Config, Helper, ItState};
use sim_periph::model::{Description, ModelDef};
use sim_periph::{Attrs, CoreInstance, Cpu, Instant, Mmio, Size, StandInHost};
use sim_types::{BusFault, CoreAccess, CoreBus, CoreModel};

/// The model of the Cortex-M core.
type CpuModel = <CortexM as Description>::Model;
/// The core in its instance (as in slot 0 of a machine), its guest registers beside it.
type CpuCore = CoreInstance<CpuModel>;

/// Why a block stopped, other than by a trap terminator.
#[derive(Clone, Debug)]
enum Fault {
    /// A helper call raised a trap.
    Trap(TrapId),
    /// An access or fetch outside the oracles' memory (the vectors have none: such candidates are not stored).
    Bus(u32),
    /// An invalid block (a front-end bug).
    Front(String),
}

/// The environment of the engine under a Cortex-M core: the core in its instance with its register block (beside the
/// core, as in the machine), its configuration and helpers, and the oracles' memory (`l1::oracle::layout`) as the only
/// memory.
struct ThumbEnv {
    core: CpuCore,
}

impl ThumbEnv {
    /// The core runs helper `id` with `args`, a call of the machine at 0 ps (its instance books it, its warnings
    /// are kept with the model's).
    fn call(&mut self, id: Helper, args: &[u64]) -> Result<u64, TrapId> {
        let host = &mut StandInHost::default();
        let env = &mut sim_periph::Env {
            now: Instant::ZERO,
            host,
        };
        let call = sim_periph::HelperCall { id, args };
        (self.core).with_core(env, |core, fx, regs, _| {
            Cpu::helper(core, fx, regs, call, &mut NoBus)
        })
    }
}

/// The core's bus for helper calls: Thumb helpers make no bus access, so every access is a fault.
struct NoBus;

impl CoreBus for NoBus {
    fn read(&mut self, access: CoreAccess) -> Result<u32, BusFault> {
        Err(BusFault {
            addr: access.addr,
            kind: access.attrs.kind.into(),
        })
    }

    fn write(&mut self, access: CoreAccess, _: u32) -> Result<(), BusFault> {
        Err(BusFault {
            addr: access.addr,
            kind: access.attrs.kind.into(),
        })
    }
}

impl Env for ThumbEnv {
    type Fault = Fault;
    type State = CortexMRegisters;
    type Config = Config;
    type Entry = ItState;

    fn registers(&mut self) -> &mut CortexMRegisters {
        self.core.registers_mut()
    }

    fn config(&self) -> Config {
        self.core.model().translation_config(self.core.registers())
    }

    fn entry(&self) -> ItState {
        self.core.model().entry_state(self.core.registers())
    }

    fn translate(
        &mut self,
        cx: &mut BusCx<'_>,
        start: BlockStart<ItState>,
        config: Config,
        max_instrs: u32,
    ) -> Result<Translation, Fault> {
        let mut fetch = |a: u32| {
            let mut b = [0; 2];
            cx.memory().read(a, &mut b).then_some(u16::from_le_bytes(b))
        };
        self.core
            .model()
            .instruction_set()
            .translate(&mut fetch, start, config, max_instrs)
            .map_err(|e| match e {
                TranslateError::Fetch { addr } => Fault::Bus(addr),
                TranslateError::Invalid(e) => Fault::Front(format!("{e:?}")),
            })
    }

    fn read(&mut self, access: Access, _: &mut BusCx<'_>) -> Result<u32, Fault> {
        Err(Fault::Bus(access.addr.get()))
    }

    fn write(&mut self, access: Access, _: u32, _: &mut BusCx<'_>) -> Result<(), Fault> {
        Err(Fault::Bus(access.addr.get()))
    }

    /// As the machine's executor: the core runs the helper; one that changes the translation configuration or
    /// raises an event ends the block.
    fn helper(&mut self, id: HelperId, args: &[u64], cx: &mut BusCx<'_>) -> Result<u64, Fault> {
        let helper = self.core.model().instruction_set().helper(id);
        if matches!(helper, Helper::SendEvent | Helper::ArmStateBranch) {
            cx.request_exit();
        }
        self.call(helper, args).map_err(Fault::Trap)
    }

    /// Counts the probes in this thread's tally (the interpreted blocks the test checks).
    fn probe(&mut self, probe: EngineProbe<'_>) {
        testing::probe(probe);
    }
}

/// How the instruction is run.
#[derive(Clone, Copy)]
enum Drive {
    /// `Engine::step`.
    Step,
    /// `Engine::run` with a budget of one cycle.
    Prefix,
}

/// A way to run an instruction: its name in failure messages, the execution mode and the drive.
#[derive(Clone, Copy)]
struct Way {
    name: &'static str,
    execution: EngineConfig,
    drive: Drive,
}

const JIT_STEP: Way = Way {
    name: "jit step",
    execution: EngineConfig::compile_first(),
    drive: Drive::Step,
};
const INTERPRETER_STEP: Way = Way {
    name: "interpreter step",
    execution: EngineConfig::interpret_only(),
    drive: Drive::Step,
};
const PREFIX: Way = Way {
    name: "interpreter prefix (budget 1)",
    execution: EngineConfig::interpret_only(),
    drive: Drive::Prefix,
};

type Core = Engine<Fault, Config, ItState, CortexMRegisters>;

/// An engine of `execution` with the oracles' memory (zero) mapped, and its environment.
fn engine(execution: EngineConfig) -> (Core, ThumbEnv) {
    engine_with(execution, testing::no_hooks())
}

/// [`engine`] built with the code hooks `hooks`.
fn engine_with(execution: EngineConfig, hooks: Arc<dyn CodeHooks>) -> (Core, ThumbEnv) {
    testing::reset();
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let mut core = CoreInstance::of_model(sim_types::track::Row::FIRST, cpu.create());
    core.instance_mut::<StandInHost>()
        .start(&mut sim_periph::Env {
            now: Instant::ZERO,
            host: &mut StandInHost::default(),
        });
    let mut jit = Engine::with_exit_targets(
        <CpuModel as CoreModel>::LAYOUT.clone(),
        execution,
        hooks,
        <CpuModel as Cpu>::is_exit_target,
    );
    jit.add_region(layout::RAM_BASE, layout::RAM_SIZE, RegionKind::Ram)
        .unwrap();
    (jit, ThumbEnv { core })
}

/// Puts the case's initial state into the engine: the blocks and the instruction (the memory is zero
/// otherwise, [`clear`]), registers, xPSR and the exclusive monitor.
fn load(jit: &mut Core, env: &mut ThumbEnv, case: &Case) -> Result<(), String> {
    for (addr, data) in case.memory() {
        if !jit.write_memory(addr, &data) {
            return Err(format!("memory at {addr:#x} outside the oracles' memory"));
        }
    }
    let init = &case.initial;
    let registers = env.core.registers_mut();
    *registers = CortexMRegisters::default();
    registers.r = init.regs;
    registers.set_xpsr_flags(init.xpsr);
    registers.excl_valid = u32::from(init.exclusive.is_some());
    if let Some(fp) = &init.fp {
        (registers.s, registers.fpscr) = (fp.s, fp.fpscr);
    }
    let context = case.context();
    let control = if context.control_fpca {
        CONTROL_FPCA
    } else {
        0
    };
    // As software sets them: MSR (CONTROL; the limits also make the core translate with stack limit checks).
    for (sysm, value) in [
        (MSR_CONTROL, control),
        (MSR_MSPLIM, context.msplim),
        (MSR_PSPLIM, context.psplim),
    ] {
        env.call(Helper::WriteSpecial, &[sysm, u64::from(value)])
            .unwrap();
    }
    write_core(&mut env.core, CPACR, context.cpacr);
    write_core(&mut env.core, FPDSCR, context.fpdscr);
    Ok(())
}

/// CPACR and FPDSCR in the core's window (the System Control Space).
/// `SYSm` of MSPLIM and PSPLIM.
const MSR_MSPLIM: u64 = 10;
const MSR_PSPLIM: u64 = 11;
const CPACR: u32 = 0xE000_ED88;
const FPDSCR: u32 = 0xE000_EF3C;
/// CONTROL.FPCA.
const CONTROL_FPCA: u32 = 4;
/// `SYSm` of CONTROL.
const MSR_CONTROL: u64 = 20;

/// A privileged word write by software to the core's window at 0 ps, through the core's instance (a handler of it,
/// as the machine writes the window).
fn write_core(core: &mut CpuCore, addr: u32, value: u32) {
    let offset = addr - <CpuModel as Cpu>::WINDOW.0;
    let table = CpuModel::REGISTERS.unwrap();
    let access = (table.locate)(offset, Size::Word).unwrap().unwrap();
    let mmio = Mmio::new(offset, Size::Word, Instant::ZERO).with(Attrs::PRIVILEGED);
    let env = &mut sim_periph::Env {
        now: Instant::ZERO,
        host: &mut StandInHost::default(),
    };
    (core.instance_mut::<StandInHost>())
        .write(access, mmio, value, env)
        .unwrap();
}

/// Where the instruction ended, as the machine's executor sets the PC: the next instruction, or why it raised
/// an exception.
fn finish(env: &mut ThumbEnv, exit: &Exit<Fault>, pc: u32) -> Result<u32, String> {
    match exit {
        Exit::Stepped | Exit::Budget | Exit::ExitRequested => Ok(pc),
        // An EXC_RETURN candidate in Thread mode is an ordinary interworking branch.
        Exit::IndirectBranch => {
            env.core.registers_mut().t &= u8::from(pc < 0xFF00_0000 || pc & 1 == 1);
            Ok(pc & !1)
        }
        Exit::Trap(id) | Exit::Fault(Fault::Trap(id)) => Err(env
            .core
            .model()
            .instruction_set()
            .trap(*id)
            .kind()
            .to_owned()),
        Exit::Fault(Fault::Bus(a)) => Err(format!("bus fault at {a:#x}")),
        Exit::Fault(Fault::Front(e)) => Err(format!("invalid block: {e}")),
        Exit::Wait(k) => Err(format!("wait {k:?}")),
        Exit::Breakpoint => Err("breakpoint".into()),
    }
}

/// Zeroes what [`load`] wrote (a store outside the case's blocks is not part of the test, as for the
/// oracles, which hold all other memory at zero).
fn clear(jit: &mut Core, case: &Case) {
    for (addr, data) in case.memory() {
        jit.write_memory(addr, &vec![0; data.len()]);
    }
}

/// Runs one case; returns a description of the first mismatch.
fn run_case(jit: &mut Core, env: &mut ThumbEnv, case: &Case, way: Way) -> Result<(), String> {
    let result = load(jit, env, case).and_then(|()| execute(jit, env, case, way));
    clear(jit, case);
    result
}

fn execute(jit: &mut Core, env: &mut ThumbEnv, case: &Case, way: Way) -> Result<(), String> {
    let pc = case.initial.regs[15];
    let run = match way.drive {
        Drive::Step => jit.step(pc, env),
        Drive::Prefix => jit.run(pc, env, 1),
    };
    let RunResult { exit, pc, .. } = run.map_err(|e| format!("engine error: {e}"))?;
    match finish(env, &exit, pc) {
        Err(exception) => case.check(&Actual::Exception(&exception)),
        Ok(next) => {
            let registers = env.core.registers_mut();
            registers.r[15] = next;
            let memory = jit.memory();
            let byte = |a: u32| {
                let mut b = [0];
                memory.read(a, &mut b);
                b[0]
            };
            case.check(&Actual::Completed {
                regs: registers.r,
                xpsr: registers.xpsr(0),
                fp: &FpState {
                    s: registers.s,
                    fpscr: registers.fpscr,
                },
                byte: &byte,
            })
        }
    }
}

fn cases() -> &'static Cases {
    static CASES: OnceLock<Cases> = OnceLock::new();
    CASES.get_or_init(|| replay::load(&replay::vectors_root()).unwrap())
}

/// The `shard`-th of `shards` slices of every vector and disagreement record, on one engine (the compiled way
/// is slow in an unoptimized build: the shards run in parallel). Fails naming each failing case, the way and
/// the first differing field, and checks that the instructions went the way's path (compiled or interpreted).
fn run_shard(way: Way, shard: usize, shards: usize) {
    let cases = cases();
    assert!(cases.vectors.len() >= 4800 && cases.disagreements.len() >= 25);
    let (mut jit, mut env) = engine(way.execution);
    let all = cases.vectors.iter().chain(&cases.disagreements);
    let mine: Vec<&Case> = all.skip(shard).step_by(shards).collect();
    let failures: Vec<String> = mine
        .iter()
        .filter_map(|c| {
            let e = run_case(&mut jit, &mut env, c, way).err()?;
            Some(format!("{} [{}]: {e}", c.name, way.name))
        })
        .collect();
    for f in failures.iter().take(20) {
        eprintln!("{f}");
    }
    assert!(
        failures.is_empty(),
        "{} of {} cases failed ({}, shard {shard} of {shards})",
        failures.len(),
        mine.len(),
        way.name
    );
    let interpreted = testing::tally().interpreted;
    if way.execution == EngineConfig::compile_first() {
        assert_eq!(interpreted, 0, "{}: compiled blocks only", way.name);
    } else {
        assert!(
            interpreted >= mine.len() as u64,
            "{}: interpreted",
            way.name
        );
    }
}

/// One test per shard of the compiled way.
macro_rules! jit_shards {
    ($($name:ident: $shard:expr),+) => {$(
        #[test]
        fn $name() {
            run_shard(JIT_STEP, $shard, 4);
        }
    )+};
}

jit_shards!(l1_vectors_through_the_jit_0: 0, l1_vectors_through_the_jit_1: 1,
    l1_vectors_through_the_jit_2: 2, l1_vectors_through_the_jit_3: 3);

#[test]
fn l1_vectors_through_the_interpreter() {
    run_shard(INTERPRETER_STEP, 0, 1);
}

#[test]
fn l1_vectors_through_an_interpreted_prefix() {
    run_shard(PREFIX, 0, 1);
}
