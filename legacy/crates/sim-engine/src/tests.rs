//! Unit tests for what the integration tests cannot reach: Cranelift errors and the default `Env` methods.
#![forbid(unsafe_code)]

use cranelift_codegen::ir::{Function, Signature, UserFuncName};
use std::num::{NonZeroU16, NonZeroU32};

use sim_ir::AccessKind;
use sim_ir::{BlockStart, Builder, HelperId, RegId, Terminator, Translation, Ty};
use sim_types::{Size, StateLayout, StateSlot};

use crate::cache::Blocks;
use crate::exit::word::{self, Reason};
use crate::runtime::Runtime;
use crate::*;

#[test]
fn codegen_errors_convert() {
    let mut code = Runtime::new();
    let bad = Function::with_name_signature(
        UserFuncName::default(),
        Signature::new(code.isa().default_call_conv()),
    );
    let e = JitError::from(code.install(bad).unwrap_err());
    assert!(e.to_string().contains("wrong signature"), "{e}");
}

/// A state of one 32-bit register.
pub(crate) fn r0_layout() -> StateLayout {
    StateLayout::from_vec(vec![StateSlot {
        name: "r0",
        offset: 0,
        width: 4,
    }])
    .unwrap()
}

#[test]
fn reason_codes_round_trip() {
    for (code, reason) in (0u8..).zip(Reason::ALL) {
        assert_eq!(reason as u8, code);
        let (c, pc, payload) = word::unpack(word::pack(reason, 0x1234_5678, 0xAB));
        assert_eq!(
            (Reason::of(c, pc).unwrap(), pc, payload),
            (reason, 0x1234_5678, 0xAB)
        );
    }
    assert!(Reason::of(9, 0).is_err());
    // A `Resume` word is no reason (the decoder meets it in the error branch of `Reason::of`).
    let (c, block, exit) = word::unpack(word::pack_resume(3, 7));
    assert_eq!((c, block, exit), (word::RESUME, 3, 7));
    assert!(Reason::of(c, block).is_err());
    assert!(word::only_resume(c, Reason::of(c, block).unwrap_err()).is_ok());
    let unknown = Reason::of(9, 0).unwrap_err();
    assert!(matches!(
        word::only_resume(9, unknown),
        Err(JitError::UnknownExit { reason: 9, pc: 0 })
    ));
}

/// An exit word with a reason the lowering never emits is a JIT bug.
#[test]
fn unknown_exit_reasons_are_invariant_errors() {
    let mut jit = Engine::<(), (), (), u32>::new(
        sim_types::LayoutOf::fit(r0_layout()).unwrap(),
        EngineConfig::default(),
        crate::testing::no_hooks(),
    );
    let unknown = jit.decode_word((0x42 << 32) | 0x0800_0010, &mut Plain(0));
    let e = unknown.err().unwrap();
    assert!(matches!(
        e,
        JitError::UnknownExit {
            reason: 0x42,
            pc: 0x0800_0010
        }
    ));
    assert_eq!(
        e.to_string(),
        "JIT bug: exit word with unknown reason 66 at 0x08000010"
    );
}

/// A `Resume` word of a block that keeps no program for its exits is a JIT bug too, reported with the block's identity
/// (no block is cached here, so none keeps one).
#[test]
fn a_resume_without_a_kept_program_is_an_invariant_error() {
    let mut jit = Engine::<(), (), (), u32>::new(
        sim_types::LayoutOf::fit(r0_layout()).unwrap(),
        EngineConfig::default(),
        crate::testing::no_hooks(),
    );
    let e = jit
        .decode_word(word::pack_resume(3, 1), &mut Plain(0))
        .err()
        .unwrap();
    assert!(matches!(e, JitError::UnknownResume { block: 3, exit: 1 }));
    assert_eq!(
        e.to_string(),
        "JIT bug: Resume exit 1 of block 3 keeps no program"
    );
}

/// Where the flash window of [`Plain`] starts (16 MiB).
pub(crate) const FLASH: u32 = 0x0800_0000;

/// An environment (with a one-register block) relying on the default `resolve`, except that the flash window
/// [`FLASH`] is memory (as in a machine).
pub(crate) struct Plain(pub(crate) u32);

impl Env for Plain {
    type Fault = ();
    type State = u32;
    type Config = ();
    type Entry = ();

    fn registers(&mut self) -> &mut u32 {
        &mut self.0
    }

    fn config(&self) {}

    fn entry(&self) {}

    fn translate(
        &mut self,
        _: &mut BusCx<'_>,
        start: BlockStart<()>,
        (): (),
        _: u32,
    ) -> Result<Translation, ()> {
        let pc = start.pc;
        let mut b = Builder::new(pc);
        b.instr(pc, 1);
        let a = b.constant(Ty::I32, 0x2000_0000);
        let v = b.load(Ty::I32, a, Size::Word, (AccessKind::Data, false));
        b.set_reg(RegId(0), v);
        let block = b.finish(Terminator::Indirect(v)).unwrap();
        Ok(Translation {
            block,
            len: 4,
            leaves_default: true,
        })
    }

    fn read(&mut self, _: Access, _: &mut BusCx<'_>) -> Result<u32, ()> {
        Err(())
    }

    fn write(&mut self, _: Access, _: u32, _: &mut BusCx<'_>) -> Result<(), ()> {
        Err(())
    }

    fn helper(&mut self, _: HelperId, _: &[u64], _: &mut BusCx<'_>) -> Result<u64, ()> {
        Err(())
    }

    fn resolve(&self, access: Access, _: bool) -> ConstTarget<()> {
        if access.addr.get() >> 24 == FLASH >> 24 {
            ConstTarget::Memory
        } else {
            ConstTarget::Bus
        }
    }
}

#[test]
fn default_env_methods() {
    let layout = r0_layout();
    let mut jit = Engine::new(
        sim_types::LayoutOf::fit(layout.clone()).unwrap(),
        EngineConfig::default(),
        crate::testing::no_hooks(),
    );
    jit.add_region(0x2000_0000, 0x1000, RegionKind::Ram)
        .unwrap();
    assert!(jit.write_memory(0x2000_0000, &0x2000_0000u32.to_le_bytes()));
    let mut env = Plain(0);
    let r = jit.step(0x2000_0000, &mut env).unwrap();
    assert_eq!((r.exit, r.pc), (Exit::Stepped, 0x2000_0000));
    assert_eq!(layout.read(&env.0, RegId(0)), Some(0x2000_0000));
}

#[test]
fn bus_contexts_carry_time_and_exit_requests() {
    let mut rt = Runtime::new();
    let mut blocks = Blocks::default();
    let mut cx = BusCx::new(3, rt.memory_mut(), &mut blocks, Some(0));
    assert!(!cx.exit_requested());
    cx.request_exit();
    assert_eq!((cx.at(), cx.exit_requested()), (3, true));
}

#[test]
fn debug_of_the_engine_shows_options_counters_and_breakpoints() {
    let mut jit = Engine::<(), (), (), u32>::new(
        sim_types::LayoutOf::fit(r0_layout()).unwrap(),
        EngineConfig::default(),
        crate::testing::no_hooks(),
    );
    jit.set_breakpoint(0x0800_0000, true);
    let text = format!("{jit:?}");
    assert!(
        text.starts_with("Engine { config: EngineConfig {"),
        "{text}"
    );
    assert!(text.contains("dispatches: 0"), "{text}");
    assert!(text.ends_with("breakpoints: {134217728}, .. }"), "{text}");
}

#[test]
fn debug_of_the_bus_context_shows_time_exit_and_block() {
    let mut rt = Runtime::new();
    let mut blocks = Blocks::default();
    let cx = BusCx::new(3, rt.memory_mut(), &mut blocks, Some(7));
    assert_eq!(
        format!("{cx:?}"),
        "BusCx { at: 3, exit: false, running: Some(7), .. }"
    );
}

/// A constant load from a page without host memory when translated tests `MAPPED` at run time: the slow path
/// (the bus faults) while the page has none, the fast path through the same code once a region maps it.
#[test]
fn a_constant_access_translated_unmapped_goes_fast_once_mapped() {
    let mut jit = Engine::new(
        sim_types::LayoutOf::fit(r0_layout()).unwrap(),
        EngineConfig::default(),
        crate::testing::no_hooks(),
    );
    let r = jit.step(0x0800_0000, &mut Plain(0)).unwrap();
    assert!(matches!(r.exit, Exit::Fault(())), "{:?}", r.exit);
    jit.add_region(0x2000_0000, 0x1000, RegionKind::Ram)
        .unwrap();
    assert!(jit.write_memory(0x2000_0000, &0x0800_0040_u32.to_le_bytes()));
    assert_eq!(
        jit.step(0x0800_0000, &mut Plain(0)).unwrap().pc,
        0x0800_0040
    );
}

/// Production-like mode (execution.md "Concepts"): interpret first, compile after `threshold` executions with
/// `workers` background threads (0: the main thread compiles; `latency` needs workers).
pub(crate) fn warmup(threshold: u32, workers: u16, latency: Option<u32>) -> EngineConfig {
    let compiler = match NonZeroU16::new(workers) {
        None => {
            assert_eq!(latency, None, "lockstep needs workers");
            Compiler::MainThread
        }
        Some(count) => Compiler::Workers {
            count,
            lockstep: latency.map(|latency| Lockstep { latency }),
        },
    };
    EngineConfig::production().with_execution(Execution::Compile {
        warmup: Some(Warmup {
            threshold: NonZeroU32::new(threshold).unwrap(),
            compiler,
        }),
    })
}

/// Loop regions are on in every named default and switchable off (execution.md "Concepts").
#[test]
fn regions_are_on_in_every_named_default() {
    for config in [
        EngineConfig::production(),
        EngineConfig::compile_first(),
        EngineConfig::interpret_only(),
        EngineConfig::default(),
    ] {
        assert!(config.regions());
        assert!(!config.with_regions(false).regions());
    }
}

/// The three presets (execution.md "Concepts") map to their execution modes, differ, and
/// `EngineConfig::default()` is compile-first.
#[test]
fn config_presets() {
    let (production, compile_first, interpret_only) = (
        EngineConfig::production(),
        EngineConfig::compile_first(),
        EngineConfig::interpret_only(),
    );
    assert_eq!(production.execution(), warmup(1, 1, None).execution());
    assert_eq!(
        compile_first.execution(),
        Execution::Compile { warmup: None }
    );
    assert_eq!(interpret_only.execution(), Execution::Interpret);
    assert_eq!(
        [
            production.compiles_first(),
            compile_first.compiles_first(),
            interpret_only.compiles_first()
        ],
        [false, true, false]
    );
    assert_eq!(
        [
            production.warmup(),
            compile_first.warmup(),
            interpret_only.warmup()
        ],
        [
            Some(Warmup {
                threshold: NonZeroU32::MIN,
                compiler: Compiler::Workers {
                    count: NonZeroU16::MIN,
                    lockstep: None
                }
            }),
            None,
            None
        ]
    );
    assert!(
        production != compile_first
            && compile_first != interpret_only
            && production != interpret_only
    );
    assert_eq!(EngineConfig::default(), compile_first);
}

/// Each `with_*` changes its option and nothing else, and the getters read it back; the presets share the
/// defaults of the free switches.
#[test]
fn config_adjustments() {
    let base = EngineConfig::compile_first();
    assert_eq!(
        (
            base.specialize(),
            base.max_block_instrs(),
            base.garbage_limit(),
            base.chain(),
            base.regions()
        ),
        (true, 32, 1 << 20, true, true)
    );
    for preset in [EngineConfig::production(), EngineConfig::interpret_only()] {
        assert_eq!(preset.with_execution(base.execution()), base);
    }
    let changed = base
        .with_specialize(false)
        .with_max_block_instrs(5)
        .with_garbage_limit(7)
        .with_chain(false)
        .with_regions(false)
        .with_execution(Execution::Interpret);
    assert_eq!(
        (
            changed.specialize(),
            changed.max_block_instrs(),
            changed.garbage_limit(),
            changed.chain(),
            changed.regions(),
            changed.execution()
        ),
        (false, 5, 7, false, false, Execution::Interpret)
    );
}

/// Background compilation exists only for an interpreter-first mode with a warm-up, and carries its threshold
/// and compiler; every mode builds an engine.
#[test]
fn engine_new_builds_an_engine_for_every_mode() {
    let modes = [
        (EngineConfig::production(), Some((1, 1))),
        (warmup(3, 0, None), Some((3, 0))),
        (warmup(2, 4, Some(10)), Some((2, 4))),
        (EngineConfig::compile_first(), None),
        (EngineConfig::interpret_only(), None),
    ];
    for (config, background) in modes {
        let found = config.warmup().map(|w| {
            let workers = match w.compiler {
                Compiler::MainThread => 0,
                Compiler::Workers { count, .. } => count.get(),
            };
            (w.threshold.get(), workers)
        });
        assert_eq!(found, background, "{config:?}");
        let jit = Engine::<(), (), (), u32>::new(
            sim_types::LayoutOf::fit(r0_layout()).unwrap(),
            config,
            crate::testing::no_hooks(),
        );
        assert_eq!(jit.worker_busy(), 0);
    }
}

/// The cache size counts a block and its code once translated, keeps counting an invalidated block (garbage)
/// and its retranslation, and falls back to the blocks of the new code generation at a flush. Each
/// retranslation adds its own code: the code of the block at identity 0 can be shorter than at the identities
/// after it (x64 materializes the identity constant 0 with a shorter instruction), so the sizes are compared
/// between the retranslations at identities 1 and 2.
#[test]
fn cache_size_is_a_gauge_of_the_code_generation() {
    const RAM: u32 = 0x2000_0000;
    let mut jit = Engine::new(
        sim_types::LayoutOf::fit(r0_layout()).unwrap(),
        EngineConfig::default(),
        crate::testing::no_hooks(),
    );
    assert_eq!(jit.cache_size(), CacheSize::default());
    jit.add_region(RAM, 0x1000, RegionKind::Ram).unwrap();
    assert!(jit.write_memory(RAM, &RAM.to_le_bytes()));
    let mut env = Plain(0);
    jit.step(RAM, &mut env).unwrap();
    let one = jit.cache_size();
    assert_eq!(one.blocks, 1);
    assert!(one.code_bytes > 0);
    jit.invalidate(RAM, 4);
    assert_eq!(jit.cache_size(), one);
    let [two, three] = [(); 2].map(|()| {
        jit.step(RAM, &mut env).unwrap();
        let size = jit.cache_size();
        jit.invalidate(RAM, 4);
        size
    });
    assert_eq!((two.blocks, three.blocks), (2, 3));
    assert!(two.code_bytes > one.code_bytes);
    assert_eq!(
        three.code_bytes - two.code_bytes,
        two.code_bytes - one.code_bytes
    );
    jit.flush();
    jit.step(RAM, &mut env).unwrap();
    assert_eq!(jit.cache_size(), one);
}

/// An engine with 8 KiB of flash and 4 KiB of RAM holding one instruction at its start.
fn memory_engine(config: EngineConfig) -> Engine<(), (), (), u32> {
    let mut jit = Engine::new(
        sim_types::LayoutOf::fit(r0_layout()).unwrap(),
        config,
        crate::testing::no_hooks(),
    );
    jit.add_region(0x0800_0000, 0x2000, RegionKind::Rom)
        .unwrap();
    jit.add_region(0x2000_0000, 0x1000, RegionKind::Ram)
        .unwrap();
    assert!(jit.write_memory(0x2000_0000, &0x2000_0000_u32.to_le_bytes()));
    jit
}

/// `memory_use` splits the host memory: the regions by kind, the page tables, the code of live blocks, and what an
/// invalidation leaves as garbage until a flush.
#[test]
fn memory_use_splits_the_host_memory_by_what_it_is_for() {
    const RAM: u32 = 0x2000_0000;
    let mut env = Plain(0);
    let mut jit = memory_engine(EngineConfig::compile_first());
    let empty = jit.memory_use();
    assert_eq!((empty.guest_rom, empty.guest_ram), (0x2000, 0x1000));
    assert_eq!(
        empty.page_tables,
        2 * (1 << (32 - crate::PAGE_BITS)) * size_of::<usize>()
    );
    assert_eq!((empty.code, empty.programs, empty.garbage), (0, 0, 0));
    jit.step(RAM, &mut env).unwrap();
    let live = jit.memory_use();
    assert_eq!(live.code, jit.cache_size().code_bytes);
    assert!(live.code > 0 && live.block_cache > empty.block_cache);
    jit.invalidate(RAM, 4);
    let dead = jit.memory_use();
    assert_eq!((dead.code, dead.garbage), (0, live.code));
    jit.flush();
    jit.step(RAM, &mut env).unwrap();
    assert_eq!(jit.memory_use(), live);
}

/// An interpreted block's host memory is its program, not code.
#[test]
fn interpreted_blocks_are_programs_not_code() {
    let mut jit = memory_engine(EngineConfig::interpret_only());
    jit.step(0x2000_0000, &mut Plain(0)).unwrap();
    let size = jit.memory_use();
    assert_eq!(size.code, 0);
    assert_eq!(size.programs, jit.cache_size().code_bytes);
    assert!(size.programs > 0);
}

/// The inspection seam lowers a block without installing it: a function Cranelift's verifier accepts, the
/// adapter choice of an integer block, and the planner's error for a block it rejects.
#[test]
fn inspect_lowers_without_installing() {
    let mut jit = Engine::new(
        sim_types::LayoutOf::fit(r0_layout()).unwrap(),
        EngineConfig::default(),
        crate::testing::no_hooks(),
    );
    let (mut rt, mut blocks) = (Runtime::new(), Blocks::default());
    let mut cx = BusCx::new(0, rt.memory_mut(), &mut blocks, None);
    let t = Plain(0)
        .translate(&mut cx, BlockStart::default(), (), 1)
        .unwrap();
    let i = jit.inspect(&t, &Plain(0)).unwrap();
    cranelift_codegen::verify_function(&i.func, i.isa).unwrap();
    assert!(i.int_only);
    assert!(format!("{i:?}").starts_with("Inspection { func: "));
    assert_eq!(crate::testing::tally().translations, 0);
    let mut free = Builder::new(0);
    free.instr(0, 0);
    let free = Translation {
        block: free.finish(Terminator::Jump(2)).unwrap(),
        len: 2,
        leaves_default: true,
    };
    let e = jit.inspect(&free, &Plain(0)).unwrap_err();
    assert!(matches!(e, JitError::ZeroCost { pc: 0 }), "{e}");
}

/// The engine options are plain values (Rust API Guidelines C-COMMON-TRAITS): equal options hash alike and every
/// field takes part (each variant differs from the default in one setting; `DefaultHasher::new` is deterministic).
#[test]
fn options_hash_by_value() {
    use std::hash::{DefaultHasher, Hash, Hasher};

    fn hash<T: Hash>(value: &T) -> u64 {
        let mut hasher = DefaultHasher::new();
        value.hash(&mut hasher);
        hasher.finish()
    }

    let default = EngineConfig::default();
    let variants = [
        default,
        warmup(1, 1, Some(3)),
        EngineConfig::interpret_only(),
        default.with_chain(false),
    ];
    let hashes = variants.map(|config| hash(&config));
    assert_eq!(hash(&EngineConfig::default()), hashes[0]);
    for (i, a) in hashes.iter().enumerate() {
        for b in &hashes[i + 1..] {
            assert_ne!(a, b);
        }
    }
    assert_ne!(
        hash(&Execution::Interpret),
        hash(&Execution::Compile { warmup: None })
    );
}

/// Restoring the regions sets their bytes from a snapshot's and frees the code translated from the old ones.
#[test]
fn restoring_the_regions_sets_their_bytes_and_flushes() {
    let mut jit = Engine::<(), (), (), u32>::new(
        sim_types::LayoutOf::fit(r0_layout()).unwrap(),
        EngineConfig::default(),
        crate::testing::no_hooks(),
    );
    jit.add_region(FLASH, 0x1000, RegionKind::Rom).unwrap();
    let generation = jit.code_generation();
    jit.restore_regions([[0xAB; 4]]);
    let mut out = [0; 5];
    assert!(jit.memory().read(FLASH, &mut out));
    assert_eq!(
        (out, jit.code_generation() == generation),
        ([0xAB, 0xAB, 0xAB, 0xAB, 0], false)
    );
}
