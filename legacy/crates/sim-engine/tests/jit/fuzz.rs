//! Fuzz test of the JIT trust boundary (specs/architecture/engine.md): the public API takes only `sim-ir`
//! blocks, so the residual trust is in the lowering and in Cranelift. Random valid blocks are lowered (through the
//! read-only seam `Engine::inspect`: Cranelift's verifier accepts the function, and a block on the int-only
//! adapters has no float or vector value and its machine code names no vector register) and executed. The addresses sit at the edges of regions, pages and the
//! 32-bit address space (wrap-around), and the environment claims that every constant address is memory,
//! so translation-time specialization cannot rely on an honest environment either. Raw op sequences, which
//! may break any IR rule, reach the JIT only through the `sim_ir::Builder`; every accepted one passes the same
//! lowering checks and matches the evaluator.

use crate::testgen::{Space, edited, edits};
use cranelift_codegen::control::ControlPlane;
use cranelift_codegen::{Context, verify_function};
use proptest::prelude::*;
use proptest::test_runner::RngSeed;
use sim_engine::{Access, BusCx, ConstTarget, EngineConfig, Env, JitError, RegionKind};
use sim_ir::Translation;
use sim_ir::{Block, BlockStart, HelperId};

use crate::diff::{CONFIGS, actual, differences, expected};
use crate::support::{
    ENTRY, MMIO, MMIO_SIZE, OneBlock, RAM, RAM_SIZE, ROM, ROM_SIZE, SPACE, TestEnv, TestState, jit,
    seeded_regs, state_from,
};

/// The first and the last page of the address space, mapped as RAM in addition to the test memory map.
const LOW: u32 = 0;
const HIGH: u32 = 0xFFFF_F000;
const PAGE: u32 = 0x1000;

/// Addresses across the edges of regions (into unmapped memory and MMIO), of pages and of the address
/// space (accesses at the top wrap to `LOW`).
const EDGES: Space = Space {
    addresses: &[
        (HIGH + (PAGE - 8), 0xF),
        (LOW, 0xF),
        (RAM + 0xFF8, 0xF),
        (RAM + RAM_SIZE - 8, 0xF),
        (ROM + ROM_SIZE - 8, 0xF),
        (MMIO - 8, 0xF),
        (MMIO + MMIO_SIZE - 8, 0xF),
    ],
    ..SPACE
};

/// The test environment, except that every constant address is claimed to be RAM or flash.
struct Liar(TestEnv);

impl Env for Liar {
    type Fault = u32;
    type State = TestState;
    type Config = u8;
    type Entry = u8;

    fn registers(&mut self) -> &mut TestState {
        self.0.registers()
    }

    fn config(&self) -> u8 {
        self.0.config()
    }

    fn entry(&self) -> u8 {
        self.0.entry()
    }

    fn translate(
        &mut self,
        cx: &mut BusCx<'_>,
        start: BlockStart<u8>,
        config: u8,
        max: u32,
    ) -> Result<Translation, u32> {
        self.0.translate(cx, start, config, max)
    }

    fn read(&mut self, a: Access, cx: &mut BusCx<'_>) -> Result<u32, u32> {
        self.0.read(a, cx)
    }

    fn write(&mut self, a: Access, value: u32, cx: &mut BusCx<'_>) -> Result<(), u32> {
        self.0.write(a, value, cx)
    }

    fn helper(&mut self, id: HelperId, args: &[u64], cx: &mut BusCx<'_>) -> Result<u64, u32> {
        self.0.helper(id, args, cx)
    }

    fn resolve(&self, _: Access, _: bool) -> ConstTarget<u32> {
        ConstTarget::Memory
    }
}

/// The fuzz memory map: the test map plus the first and the last page.
fn engine(specialize: bool) -> sim_engine::Engine<u32, u8, u8, TestState> {
    let mut j = jit(EngineConfig::default().with_specialize(specialize));
    for base in [LOW, HIGH] {
        j.add_region(base, PAGE, RegionKind::Ram).unwrap();
    }
    j
}

/// Optimizes `block` as the engine does (the passes keep it well-formed: it replays unchanged), lowers it through
/// the inspection seam and checks the function: Cranelift's verifier accepts it, and if
/// it calls the int-only adapters, none of its values is a float or a vector and its machine code names no
/// vector register (`runtime::int_adapters`).
fn check_lowering(block: &Block, specialize: bool) -> Result<(), String> {
    let mut j = engine(specialize);
    let env = Liar(TestEnv::new(OneBlock(block.clone())));
    let mut t = Translation {
        block: block.clone(),
        len: 4,
        leaves_default: true,
    };
    sim_ir::optimize(&mut t.block);
    t.block.assert_well_formed();
    let i = j.inspect(&t, &env).map_err(|e| e.to_string())?;
    verify_function(&i.func, i.isa).map_err(|e| e.to_string())?;
    if i.int_only {
        let dfg = &i.func.dfg;
        if let Some(v) = dfg.values().find(|&v| {
            let ty = dfg.value_type(v);
            ty.is_float() || ty.is_vector()
        }) {
            return Err(format!("int-only block with the float or vector value {v}"));
        }
        let mut cx = Context::for_function(i.func);
        cx.set_disasm(true);
        let code = cx
            .compile(i.isa, &mut ControlPlane::default())
            .map_err(|e| format!("{:?}", e.inner))?;
        let listing = code.vcode.as_deref().unwrap_or_default();
        if listing.contains("xmm") {
            return Err(format!("int-only block uses a vector register:\n{listing}"));
        }
    }
    Ok(())
}

/// Lowers and executes `block` once.
fn run(block: &Block, regs: &[u64], specialize: bool) -> Result<(), JitError> {
    let mut j = engine(specialize);
    let mut env = Liar(TestEnv::new(OneBlock(block.clone())));
    *env.0.core = state_from(regs);
    j.step(ENTRY, &mut env).map(drop)
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: crate::cases::cases(300),
        rng_seed: RngSeed::Fixed(0x5EED_0004),
        ..ProptestConfig::default()
    })]

    #[test]
    fn generated_code_stays_in_guest_memory(program in EDGES.program(), seed in any::<u64>()) {
        let block = EDGES.build(&program).unwrap();
        let regs = seeded_regs(seed);
        for specialize in [true, false] {
            let lowered = check_lowering(&block, specialize);
            prop_assert!(lowered.is_ok(), "specialize {}: {}\n{:#?}", specialize, lowered.unwrap_err(), block);
            let r = run(&block, &regs, specialize);
            prop_assert!(r.is_ok(), "specialize {}: {}\n{:#?}", specialize, r.unwrap_err(), block);
        }
    }

    /// Raw op sequences (generated blocks after random edits, which may break any IR rule) reach the JIT only
    /// through the builder: every sequence it accepts passes the lowering checks ([`check_lowering`]) and,
    /// lowered and interpreted, matches the evaluator.
    #[test]
    fn accepted_raw_sequences_match_the_evaluator(
        program in SPACE.program(),
        edits in edits(),
        seed in any::<u64>(),
    ) {
        let (ops, exit) = edited(&SPACE.build(&program).unwrap(), &edits);
        if let Ok(block) = Block::replay(ENTRY, ops, exit) {
            for specialize in [true, false] {
                let lowered = check_lowering(&block, specialize);
                prop_assert!(lowered.is_ok(), "specialize {}: {}\n{:#?}", specialize, lowered.unwrap_err(), block);
            }
            let regs = seeded_regs(seed);
            let want = expected(&block, &regs);
            for config in CONFIGS {
                let d = differences(&actual(&block, &regs, config), &want);
                prop_assert!(d.is_empty(), "jit vs eval with {:?}:\n{}{:#?}", config, d, block);
            }
        }
    }
}
