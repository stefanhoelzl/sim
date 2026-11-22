//! The register image on the engine's paths (execution.md "Register image"): a constant-address word access tests its kind byte inline
//! (`Path::Image`), a run-time-address one and every one of the interpreter reach the slow path, whose handler
//! serves the image by the same byte; every other access is a call, and a kind flip ends no block.

use std::sync::Arc;

use sim_engine::testing::{self, Tally};
use sim_engine::{Actions, CodeHooks, EngineConfig, Exit, MappingId, Site, Unit};
use sim_ir::{AccessKind, BinOp, Block, Builder, RegId, Terminator, TrapId, Ty, Val};
use sim_types::Size;
use sim_types::image::{
    ALLOW_APART, ALLOW_FORMULA, ALLOW_LOAD, ALLOW_STORE, ALLOW_VIEW, FormulaRecord, ImageLayout,
    KIND_FORMULA, KIND_LOAD, KIND_STORE, MappedLayout, RegisterImage, RunTimes,
};

use crate::support::{
    ENTRY, Event, KIND_HELPER, MMIO, OneBlock, RAM, RAM_SIZE, TestEnv, initial_byte, jit, jit_with,
};

/// The JIT and the interpreter.
const MODES: [EngineConfig; 2] = [
    EngineConfig::compile_first(),
    EngineConfig::interpret_only(),
];

const ALL: u8 = ALLOW_LOAD | ALLOW_STORE | ALLOW_VIEW | ALLOW_FORMULA | ALLOW_APART;
/// Three registers: a plain one at word 0 (store mask `0xFF`), one with a `&self` read method at word 1 (view
/// slot 3 + 1 = 4), a plain one at word 2 (every bit writable).
static BLOCK: ImageLayout = ImageLayout::new(3, &[3, 4, 5], &[0xFF, u32::MAX, u32::MAX], &[ALL; 3]);
static HOOKS: [u8; 3] = [
    ALLOW_LOAD | ALLOW_STORE,
    ALLOW_VIEW | ALLOW_APART,
    ALLOW_LOAD | ALLOW_STORE,
];
const LAYOUT: MappedLayout = MappedLayout::new(&BLOCK, std::borrow::Cow::Borrowed(&HOOKS));
const VIEW: u16 = 4;

/// The register holding the base of run-time addresses.
const BASE_REG: RegId = RegId(15);

/// What a run left: the registers r0 to r7, the MMIO events, the probes counted, and the image.
struct Ran {
    regs: [u64; 8],
    mmio: Vec<Event>,
    tally: Tally,
    image: RegisterImage<1>,
}

/// A word load at `MMIO + offset`, at a constant address or at a run-time one (`BASE_REG` plus the offset).
fn load(b: &mut Builder, offset: u32, size: Size, constant: bool) -> Val {
    let addr = address(b, offset, constant);
    b.load(Ty::I32, addr, size, (AccessKind::Data, false))
}

fn address(b: &mut Builder, offset: u32, constant: bool) -> Val {
    if constant {
        b.constant(Ty::I32, u64::from(MMIO + offset))
    } else {
        let base = b.get_reg(Ty::I32, BASE_REG);
        let off = b.constant(Ty::I32, u64::from(offset));
        b.bin(BinOp::Add, base, off)
    }
}

/// A block of word, halfword, or byte loads of `accesses` (offset, size) into r0, r1, ...
fn loads(accesses: &[(u32, Size)], constant: bool) -> Block {
    block(|b| {
        for (r, &(offset, size)) in (0..).zip(accesses) {
            let v = load(b, offset, size, constant);
            b.set_reg(RegId(r), v);
        }
    })
}

/// A block of one instruction that runs `body` and traps (so a run ends without another translation).
fn block(body: impl FnOnce(&mut Builder)) -> Block {
    let mut b = Builder::new(ENTRY);
    b.instr(ENTRY, 2);
    body(&mut b);
    b.finish(Terminator::Trap(TrapId(1))).unwrap()
}

/// The word the test MMIO answers at `addr` (its initial pattern).
fn mmio_word(addr: u32) -> u64 {
    u64::from(u32::from_le_bytes(
        [0, 1, 2, 3].map(|i| initial_byte(addr + i)),
    ))
}

/// Runs `block` once in `mode` on an engine with the layout's image mapped at `MMIO`, its words `words` and its
/// kinds `kinds` set before the run.
fn run(mode: EngineConfig, block: &Block, words: &[(usize, u32)], kinds: &[(u16, u8)]) -> Ran {
    run_repeated(mode, block, words, kinds, 1)
}

/// [`run`], with the block run `runs` times.
fn run_repeated(
    mode: EngineConfig,
    block: &Block,
    words: &[(usize, u32)],
    kinds: &[(u16, u8)],
    runs: usize,
) -> Ran {
    let mut jit = jit::<u8, u8>(mode);
    let mut image = RegisterImage::<1>::new();
    for &(slot, value) in words {
        image.set(slot, value);
    }
    let id = jit.add_image(MMIO, image.pages(), LAYOUT);
    for &(slot, kind) in kinds {
        jit.set_word_kind(id, slot, kind);
    }
    let mut env = TestEnv::new(OneBlock(block.clone()));
    env.image = Some(id);
    env.layout.write(&mut *env.core, BASE_REG, u64::from(MMIO));
    for _ in 0..runs {
        let r = jit.run(ENTRY, &mut env, 100).unwrap();
        assert_eq!(r.exit, Exit::Trap(TrapId(1)), "{mode:?}");
    }
    let mut regs = [0; 8];
    for (r, out) in regs.iter_mut().enumerate() {
        *out = env.reg(u16::try_from(r).unwrap());
    }
    Ran {
        regs,
        mmio: env.mmio.log,
        tally: testing::tally(),
        image,
    }
}

fn reads(ran: &Ran) -> Vec<u32> {
    let read = |e: &Event| match *e {
        Event::Read(addr, ..) => Some(addr),
        _ => None,
    };
    ran.mmio.iter().filter_map(read).collect()
}

/// An image word whose kind byte says `KIND_LOAD` is served from the image at a constant address (inline,
/// no probe) and at a run-time address (the handler, `ImageServed`, no `At`): a plain register's stored word,
/// a hooked register's view slot. A word without a kind and an offset without a register on the mapped page
/// take the call path with the MMIO's answer; `mmio` sees only those.
#[test]
fn an_image_page_serves_its_direct_words_and_nothing_else() {
    for mode in MODES {
        for constant in [true, false] {
            let words4 = [0, 4, 8, 12].map(|offset| (offset, Size::Word));
            let b = loads(&words4, constant);
            let words = [(0, 0xAAAA_5555), (1, 0x1111), (2, 0x3333), (4, 0x2222)];
            let ran = run(mode, &b, &words, &[(0, KIND_LOAD), (VIEW, KIND_LOAD)]);
            assert_eq!(
                ran.regs[..4],
                [
                    0xAAAA_5555,
                    0x2222,
                    mmio_word(MMIO + 8),
                    mmio_word(MMIO + 12)
                ],
                "{mode:?} {constant}"
            );
            assert_eq!(reads(&ran), [MMIO + 8, MMIO + 12], "{mode:?} {constant}");
            let inline = constant && mode == EngineConfig::compile_first();
            let served = if inline { 0 } else { 2 };
            assert_eq!(
                (ran.tally.image_served, ran.tally.slow_loads),
                (served, 2),
                "{mode:?} {constant}"
            );
        }
    }
}

/// A byte, a halfword, and an unaligned word access to a word with a load kind take the call path, at a
/// constant and at a run-time address.
#[test]
fn sub_word_and_unaligned_accesses_to_a_kinded_word_are_calls() {
    for mode in MODES {
        for constant in [true, false] {
            let b = loads(
                &[(0, Size::Byte), (0, Size::Half), (2, Size::Word)],
                constant,
            );
            let ran = run(mode, &b, &[(0, 0xAAAA_5555)], &[(0, KIND_LOAD)]);
            assert_eq!(reads(&ran), [MMIO, MMIO, MMIO + 2], "{mode:?} {constant}");
            assert_eq!(ran.regs[2], mmio_word(MMIO + 2));
            assert_eq!(ran.tally.image_served, 0);
        }
    }
}

/// The store mask on both paths: a store kind writes the register's writable bits and keeps the others
/// (`0x1234_5678` under `0xFF` over `0xAAAA_5555` gives `0xAAAA_5578`) inline and in the handler; an
/// all-ones mask stores the whole word; no MMIO write happens.
#[test]
fn a_masked_store_keeps_read_only_and_reserved_bits_on_both_paths() {
    for mode in MODES {
        for constant in [true, false] {
            let b = block(|b| {
                let v = b.constant(Ty::I32, 0x1234_5678);
                let (first, second) = (address(b, 0, constant), address(b, 8, constant));
                b.store(first, v, Size::Word, (AccessKind::Data, false));
                b.store(second, v, Size::Word, (AccessKind::Data, false));
            });
            let words = [(0, 0xAAAA_5555), (2, 0xAAAA_5555)];
            let ran = run(mode, &b, &words, &[(0, KIND_STORE), (2, KIND_STORE)]);
            assert_eq!(
                (ran.image.get(0), ran.image.get(2)),
                (0xAAAA_5578, 0x1234_5678),
                "{mode:?} {constant}"
            );
            assert_eq!(ran.mmio, Vec::new(), "{mode:?} {constant}");
            assert_eq!(ran.tally.slow_stores, 0);
        }
    }
}

/// A kind flip from a slow path inside a block (the test's kind helper, `BusCx::set_word_kind`): the next
/// access in the same block takes the new kind, at a constant and at a run-time address, and no block is
/// invalidated (the second run translates nothing).
#[test]
fn a_kind_flip_inside_a_block_takes_effect_at_the_next_access() {
    for mode in MODES {
        let b = block(|b| {
            let first = load(b, 0, Size::Word, true);
            b.set_reg(RegId(0), first);
            let (slot, off, on) = (
                b.constant(Ty::I64, 0),
                b.constant(Ty::I64, 0),
                b.constant(Ty::I64, u64::from(KIND_LOAD)),
            );
            b.call(KIND_HELPER, &[slot, off]);
            let (constant, runtime) = (load(b, 0, Size::Word, true), load(b, 0, Size::Word, false));
            b.set_reg(RegId(1), constant);
            b.set_reg(RegId(2), runtime);
            b.call(KIND_HELPER, &[slot, on]);
            let (constant, runtime) = (load(b, 0, Size::Word, true), load(b, 0, Size::Word, false));
            b.set_reg(RegId(3), constant);
            b.set_reg(RegId(4), runtime);
        });
        let ran = run_repeated(mode, &b, &[(0, 0xAAAA_5555)], &[(0, KIND_LOAD)], 2);
        let call = mmio_word(MMIO);
        assert_eq!(
            ran.regs[..5],
            [0xAAAA_5555, call, call, 0xAAAA_5555, 0xAAAA_5555],
            "{mode:?}"
        );
        assert_eq!(reads(&ran), [MMIO; 4], "two calls per run");
        assert_eq!(ran.tally.translations, 1, "{mode:?}: no block invalidated");
    }
}

/// A flip between runs through `Engine::set_word_kind` serves the next run's accesses from the image without
/// a new translation.
#[test]
fn a_kind_flip_between_runs_takes_effect_in_the_next_run() {
    for mode in MODES {
        let b = block(|b| {
            let (c, r) = (load(b, 0, Size::Word, true), load(b, 0, Size::Word, false));
            b.set_reg(RegId(0), c);
            b.set_reg(RegId(1), r);
        });
        let mut jit = jit::<u8, u8>(mode);
        let mut image = RegisterImage::<1>::new();
        image.set(0, 0xAAAA_5555);
        let id = jit.add_image(MMIO, image.pages(), LAYOUT);
        let mut env = TestEnv::new(OneBlock(b));
        env.layout.write(&mut *env.core, BASE_REG, u64::from(MMIO));
        let pair = |jit: &mut sim_engine::Engine<u32, u8, u8, _>, env: &mut TestEnv| {
            jit.run(ENTRY, env, 100).unwrap();
            (env.reg(0), env.reg(1))
        };
        let call = mmio_word(MMIO);
        assert_eq!(pair(&mut jit, &mut env), (call, call));
        jit.set_word_kind(id, 0, KIND_LOAD);
        assert_eq!(pair(&mut jit, &mut env), (0xAAAA_5555, 0xAAAA_5555));
        jit.set_word_kind(id, 0, 0);
        assert_eq!(pair(&mut jit, &mut env), (call, call));
        assert_eq!(testing::tally().translations, 1, "{mode:?}");
    }
}

/// `DP1b-shared-pages`: three windows 1 KiB apart on one page (TIM2, TIM3, TIM4) each serve their own direct
/// words through the page's chain, at a constant address (the planner bakes the chained mapping's slot) and at
/// a run-time one; a word no image maps takes the call path.
#[test]
fn a_page_shared_by_three_windows_serves_each_through_the_chain() {
    for mode in MODES {
        for constant in [true, false] {
            let b = loads(&[0, 0x400, 0x800, 0x40C].map(|o| (o, Size::Word)), constant);
            let mut jit = jit::<u8, u8>(mode);
            let images = [0, 1, 2].map(|_| RegisterImage::<1>::new());
            for (k, image) in images.iter().enumerate() {
                let base = MMIO + 0x400 * u32::try_from(k).unwrap();
                let id: MappingId = jit.add_image(base, image.pages(), LAYOUT);
                image.pages()[0].set_word(0, 10 + u32::try_from(k).unwrap());
                jit.set_word_kind(id, 0, KIND_LOAD);
            }
            let mut env = TestEnv::new(OneBlock(b));
            env.layout.write(&mut *env.core, BASE_REG, u64::from(MMIO));
            jit.run(ENTRY, &mut env, 100).unwrap();
            let regs = [0, 1, 2, 3].map(|r| env.reg(r));
            assert_eq!(
                regs,
                [10, 11, 12, mmio_word(MMIO + 0x40C)],
                "{mode:?} {constant}"
            );
            let inline = constant && mode == EngineConfig::compile_first();
            let served = if inline { 0 } else { 3 };
            assert_eq!(testing::tally().image_served, served, "{mode:?} {constant}");
        }
    }
}

/// Coding guidelines "Runtime hygiene": the handler's image serve (a load and a store at a run-time address)
/// and a kind flip (from a slow path and between runs) allocate nothing once the block is translated.
#[test]
fn the_image_serve_and_a_kind_flip_do_not_allocate() {
    for mode in MODES {
        let b = block(|b| {
            let r = load(b, 0, Size::Word, false);
            b.set_reg(RegId(0), r);
            let addr = address(b, 0, false);
            b.store(addr, r, Size::Word, (AccessKind::Data, false));
            let (slot, kind) = (b.constant(Ty::I64, 0), b.constant(Ty::I64, 0));
            b.call(KIND_HELPER, &[slot, kind]);
        });
        let mut jit = jit::<u8, u8>(mode);
        let image = RegisterImage::<1>::new();
        let id = jit.add_image(MMIO, image.pages(), LAYOUT);
        let mut env = TestEnv::new(OneBlock(b));
        env.image = Some(id);
        env.layout.write(&mut *env.core, BASE_REG, u64::from(MMIO));
        let both = KIND_LOAD | KIND_STORE;
        jit.set_word_kind(id, 0, both);
        jit.run(ENTRY, &mut env, 100).unwrap();
        let before = testing::tally();
        let info = allocation_counter::measure(|| {
            for _ in 0..100 {
                jit.set_word_kind(id, 0, both);
                let _ = jit.run(ENTRY, &mut env, 100);
            }
        });
        assert_eq!(info.count_total, 0, "{mode:?}: {info:?}");
        let tally = testing::tally().since(&before);
        assert_eq!(
            (tally.image_served, tally.translations),
            (200, 0),
            "{mode:?}"
        );
        assert_eq!(env.mmio.log, Vec::new());
    }
}

/// Code hooks that keep image words off the inline path ([`CodeHooks::plans_image`], a full recorder's).
struct NoInline;

impl CodeHooks for NoInline {
    fn at(&self, _: Site, _: &mut Actions) {}

    fn installed(&self, _: Unit, _: u32, _: u64) {}

    fn worker_clock(&self) -> Option<fn() -> u64> {
        None
    }

    fn plans_image(&self) -> bool {
        false
    }
}

/// With hooks whose `plans_image` is false, a constant-address word load of a load-direct word is planned as a
/// slow call, which the handler serves from the image (`ImageServed`, no `At`, no MMIO access); with the default
/// hooks generated code serves it inline (no probe).
#[test]
fn hooks_that_plan_no_image_send_constant_image_words_to_the_handler() {
    let b = block(|b| {
        let v = load(b, 0, Size::Word, true);
        b.set_reg(RegId(0), v);
    });
    for (hooks, served) in [(testing::no_hooks(), 0), (Arc::new(NoInline) as _, 1)] {
        let mut jit = jit_with::<u8, u8>(EngineConfig::compile_first(), hooks, |_| false);
        let mut image = RegisterImage::<1>::new();
        image.set(0, 0xAAAA_5555);
        let id = jit.add_image(MMIO, image.pages(), LAYOUT);
        jit.set_word_kind(id, 0, KIND_LOAD);
        let mut env = TestEnv::new(OneBlock(b.clone()));
        jit.run(ENTRY, &mut env, 100).unwrap();
        assert_eq!(env.reg(0), 0xAAAA_5555);
        let tally = testing::tally();
        assert_eq!((tally.image_served, tally.slow_loads), (served, 0));
        assert_eq!(env.mmio.log, Vec::new());
    }
}

/// The handler's image test leaves host memory alone: with an image mapped, a run-time-address word load that
/// crosses from RAM into a region of another base (so it leaves the fast path) is served by the slow path from
/// host memory, without the image and without the bus, in the JIT and in the interpreter.
#[test]
fn a_host_memory_load_on_the_slow_path_is_no_image_serve() {
    for mode in MODES {
        let b = block(|b| {
            let addr = b.get_reg(Ty::I32, BASE_REG);
            let v = b.load(Ty::I32, addr, Size::Word, (AccessKind::Data, false));
            b.set_reg(RegId(0), v);
        });
        let mut jit = jit::<u8, u8>(mode);
        let image = RegisterImage::<1>::new();
        let id = jit.add_image(MMIO, image.pages(), LAYOUT);
        jit.set_word_kind(id, 0, KIND_LOAD);
        let next = RAM + RAM_SIZE;
        jit.add_region(next, 0x1000, sim_engine::RegionKind::Ram)
            .unwrap();
        assert!(jit.write_memory(next, &[0xAB, 0xCD]));
        let mut env = TestEnv::new(OneBlock(b));
        env.layout
            .write(&mut *env.core, BASE_REG, u64::from(next - 2));
        jit.run(ENTRY, &mut env, 100).unwrap();
        let low = [next - 2, next - 1].map(initial_byte);
        let want = u32::from_le_bytes([low[0], low[1], 0xAB, 0xCD]);
        assert_eq!(env.reg(0), u64::from(want), "{mode:?}");
        let tally = testing::tally();
        assert_eq!((tally.image_served, tally.slow_loads), (0, 1), "{mode:?}");
        assert_eq!(env.mmio.log, Vec::new());
    }
}

/// A view's word written between runs through `Engine::set_image_word` is what a load of its register reads once
/// its view slot has the load kind, at a constant and at a run-time address; a slot no mapped word reaches takes
/// no word.
#[test]
fn a_view_word_written_between_runs_is_served_once_its_slot_has_the_load_kind() {
    for mode in MODES {
        let b = block(|b| {
            let (c, r) = (load(b, 4, Size::Word, true), load(b, 4, Size::Word, false));
            b.set_reg(RegId(0), c);
            b.set_reg(RegId(1), r);
        });
        let mut jit = jit::<u8, u8>(mode);
        let image = RegisterImage::<1>::new();
        let id = jit.add_image(MMIO, image.pages(), LAYOUT);
        jit.set_image_word(id, VIEW, 0x1234);
        jit.set_image_word(id, 1_000, 0x5678);
        jit.set_word_kind(id, VIEW, KIND_LOAD);
        let mut env = TestEnv::new(OneBlock(b));
        env.layout.write(&mut *env.core, BASE_REG, u64::from(MMIO));
        jit.run(ENTRY, &mut env, 100).unwrap();
        assert_eq!((env.reg(0), env.reg(1)), (0x1234, 0x1234), "{mode:?}");
        assert_eq!(image.get(usize::from(VIEW)), 0x1234);
        assert!(
            (0..1024).all(|s| s == usize::from(VIEW) || image.get(s) == 0),
            "{mode:?}: no other word"
        );
        assert!(env.mmio.log.is_empty(), "{mode:?}");
    }
}

/// One counter register at word 0: a `&self` read method returning an anchored counter (view slot 1 + 0 = 1).
static COUNTER_BLOCK: ImageLayout = ImageLayout::new(1, &[1], &[u32::MAX], &[ALL]);
static COUNTER_HOOKS: [u8; 1] = [ALLOW_FORMULA | ALLOW_APART];
const COUNTER: MappedLayout =
    MappedLayout::new(&COUNTER_BLOCK, std::borrow::Cow::Borrowed(&COUNTER_HOOKS));
const COUNTER_SLOT: u16 = 1;

/// Two instructions (2 and 3 cycles) that load the counter register into r0 and r1, at a constant address (MOVW
/// and MOVT style) or at a run-time one.
fn counter_reads(constant: bool) -> Block {
    let mut b = Builder::new(ENTRY);
    for (r, cost) in [(0u16, 2), (1, 3)] {
        b.instr(ENTRY + 2 * u32::from(r), cost);
        let v = load(&mut b, 0, Size::Word, constant);
        b.set_reg(RegId(r), v);
    }
    b.finish(Terminator::Trap(TrapId(1))).unwrap()
}

/// The record of a count of 1 at 0 ps, one more per picosecond, in the field `mask` from bit `lsb` beside the
/// other bits `other`: the count is the instant plus one.
fn every_ps((lsb, mask, other): (u64, u64, u64)) -> FormulaRecord {
    FormulaRecord::new([0, 1, 0, u64::MAX, 1, 0, 0, 0, lsb, mask, other]).unwrap()
}

/// The whole register of [`every_ps`].
fn every_ps_whole() -> FormulaRecord {
    every_ps((0, 0xFFFF_FFFF, 0))
}

/// What a run of [`counter_reads`] left, with run times `times`, after the counter got its formula (if
/// `formula`, through `Engine::set_formula`) and then the kind `kind` (through `Engine::set_word_kind`): r0, r1,
/// the MMIO reads, and the probes.
fn count_run(
    mode: EngineConfig,
    constant: bool,
    (formula, kind): (Option<FormulaRecord>, u8),
    times: Option<RunTimes>,
) -> Ran {
    let mut jit = jit::<u8, u8>(mode);
    let image = RegisterImage::<1>::new();
    let id = jit.add_image(MMIO, image.pages(), COUNTER);
    if let Some(record) = formula {
        jit.set_formula(id, COUNTER_SLOT, &record);
    }
    jit.set_word_kind(id, COUNTER_SLOT, kind);
    jit.set_run_times(times);
    let mut env = TestEnv::new(OneBlock(counter_reads(constant)));
    env.layout.write(&mut *env.core, BASE_REG, u64::from(MMIO));
    let before = testing::tally();
    let r = jit.run(ENTRY, &mut env, 100).unwrap();
    assert_eq!(r.exit, Exit::Trap(TrapId(1)), "{mode:?}");
    Ran {
        regs: std::array::from_fn(|r| env.reg(u16::try_from(r).unwrap())),
        mmio: env.mmio.log,
        tally: testing::tally().since(&before),
        image,
    }
}

/// A counter register with `KIND_FORMULA` reads its formula at each access's cycle, `n0 - budget - rest`
/// (the run's first cycle 1 000, one cycle per picosecond from 0 ps): inline at a constant address in generated
/// code, through the handler at a run-time address and in the interpreter (`ImageServed`, no `At`), the two the
/// same; no model call.
#[test]
fn a_formula_register_reads_its_count_at_the_access_cycle_on_every_path() {
    let times = RunTimes::new([1, 1_000 + 100, 1, 0, 1, 0, 0, 0]);
    for mode in MODES {
        for constant in [true, false] {
            let ran = count_run(
                mode,
                constant,
                (Some(every_ps_whole()), KIND_FORMULA),
                times,
            );
            assert_eq!(ran.regs[..2], [1_001, 1_003], "{mode:?} {constant}");
            assert_eq!(reads(&ran), [], "{mode:?} {constant}");
            let inline = constant && mode == EngineConfig::compile_first();
            let served = if inline { 0 } else { 2 };
            assert_eq!(
                (ran.tally.image_served, ran.tally.slow_loads),
                (served, 0),
                "{mode:?} {constant}"
            );
        }
    }
}

/// A formula in a field reads the count shifted to the field's lowest bit (4) and cut to its 9 bits
/// (`0x1FF0`), beside the register's other bits (`0xA000_0005`), on every path: the counts 1 001 (`0x3E9`) and
/// 1 003 (`0x3EB`) lose their bit 9.
#[test]
fn a_formula_in_a_field_reads_its_count_beside_the_other_bits_on_every_path() {
    let times = RunTimes::new([1, 1_000 + 100, 1, 0, 1, 0, 0, 0]);
    let field = Some(every_ps((4, 0x1FF0, 0xA000_0005)));
    for mode in MODES {
        for constant in [true, false] {
            let ran = count_run(mode, constant, (field, KIND_FORMULA), times);
            let expected = [0xA000_1E95, 0xA000_1EB5];
            assert_eq!(ran.regs[..2], expected, "{mode:?} {constant}");
            assert_eq!(reads(&ran), [], "{mode:?} {constant}");
        }
    }
}

/// Without run times (a step, a run without a run clock), without the kind (cleared after `set_formula` set
/// it), or without the record (the kind asked for through `set_word_kind` alone, which never sets
/// `KIND_FORMULA`, so generated code never divides by a record's zero period), a counter register's load takes the
/// call path and the MMIO answers it, at a constant and at a run-time address; no run traps.
#[test]
fn a_formula_register_without_run_times_its_kind_or_its_record_is_a_call() {
    let times = RunTimes::new([1, 1_100, 1, 0, 1, 0, 0, 0]);
    for mode in MODES {
        for constant in [true, false] {
            let setups = [
                ((Some(every_ps_whole()), KIND_FORMULA), None),
                ((Some(every_ps_whole()), 0), times),
                ((None, KIND_FORMULA), times),
            ];
            for (setup, times) in setups {
                let ran = count_run(mode, constant, setup, times);
                let word = mmio_word(MMIO);
                assert_eq!(ran.regs[..2], [word, word], "{mode:?} {constant}");
                assert_eq!(reads(&ran), [MMIO, MMIO]);
                assert_eq!(ran.tally.image_served, 0);
            }
        }
    }
}
