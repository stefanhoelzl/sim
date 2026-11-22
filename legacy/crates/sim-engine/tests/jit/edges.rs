//! Accesses that run into the next page (jit-memory.md "Dynamic addresses", revised 2026-10-21): there is no per-access
//! page-crossing test; a page whose next page needs the slow path for an access kind carries that kind's
//! flag. Random blocks of loads and stores of every size at page, region and address-space edges run in the
//! JIT and in a byte-level reference of the same memory map. Results, bus accesses, faults, the accesses the
//! machine bits send to the environment and code invalidation must agree; with the page table on every access (no specialization) the JIT must take
//! the slow path where the reference needs it and nowhere else (except crossings between two regions, where
//! either is correct). Reach: every kind of neighbor page is met by crossing loads and stores.

use std::cell::RefCell;
use std::collections::BTreeMap;

use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed, TestRunner};
use sim_engine::{
    Access, BusCx, ConstTarget, Engine, EngineConfig, Env, Exit, PageBits, RegionKind, RunResult,
};
use sim_ir::testgen::mix;
use sim_ir::{
    AccessKind, BinOp, Block, BlockStart, Builder, HelperId, RegId, Size, Terminator, Translation,
    Ty,
};

use crate::diff::CONFIGS;
use crate::support::{TestState, initial_byte, layout, regs_of, state_from};

/// One JIT page.
const PAGE: u32 = 1 << sim_engine::PAGE_BITS;
/// A host allocation unit: a region is whole units (4 KiB), whatever the page size.
const UNIT: u32 = 0x1000;
/// RAM of six pages: plain, plain, code ([`VICTIM`]), `SLOW_ACCESS`, `SLOW_STORE`, plain, then plain pages up to
/// a whole unit; unmapped memory follows.
const A: u32 = 0x2000_0000;
const A_SIZE: u32 = (6 * PAGE).next_multiple_of(UNIT);
const CODE_PAGE: u32 = A + 2 * PAGE;
/// The machine sees every access of this page ([`PageBits::SlowAccess`]) ...
const ACCESSES: u32 = A + 3 * PAGE;
/// ... and the stores of this one ([`PageBits::SlowStore`]).
const STORES: u32 = A + 4 * PAGE;
/// A translated 4-byte block in the code page.
const VICTIM: u32 = CODE_PAGE + PAGE / 2;
/// RAM followed by flash ([`C`]), followed by the bus window [`W`], followed by unmapped memory.
const B: u32 = 0x3000_0000;
const C: u32 = B + UNIT;
const W: u32 = C + UNIT;
/// Two RAM regions back to back.
const D: u32 = 0x3800_0000;
const E: u32 = D + UNIT;
/// RAM at both ends of the address space (accesses at the top wrap to the bottom).
const TOP: u32 = 0u32.wrapping_sub(UNIT);
const LOW: u32 = 0;
/// The block under test (unmapped).
const BLOCK_PC: u32 = 0x1000_0000;

const REGIONS: [(u32, u32, RegionKind); 7] = [
    (A, A_SIZE, RegionKind::Ram),
    (B, UNIT, RegionKind::Ram),
    (C, UNIT, RegionKind::Rom),
    (D, UNIT, RegionKind::Ram),
    (E, UNIT, RegionKind::Ram),
    (TOP, UNIT, RegionKind::Ram),
    (LOW, UNIT, RegionKind::Ram),
];

/// Page boundaries the accesses are placed around.
const EDGES: [u32; 14] = [
    A,
    A + PAGE,
    CODE_PAGE,
    ACCESSES,
    STORES,
    A + 5 * PAGE,
    A + A_SIZE,
    C,
    W,
    W + PAGE,
    E,
    E + UNIT,
    0,
    LOW + UNIT,
];

/// Registers: r0..r3 hold store values, loads go to r4..r6, r7 is 0 (added to constant addresses so
/// that they reach the page table at run time).
const ZERO_REG: RegId = RegId(7);

/// One access of a generated block.
#[derive(Clone, Copy, Debug)]
struct Acc {
    addr: u32,
    size: Size,
    store: bool,
    /// Address through a register (generic page-table path) instead of a constant.
    via_reg: bool,
    /// Store value register (`store`) or destination register (load).
    reg: u16,
}

const fn bytes(size: Size) -> u32 {
    size.bits() / 8
}

fn region(a: u32) -> Option<usize> {
    REGIONS
        .iter()
        .position(|&(base, size, _)| a.wrapping_sub(base) < size)
}

fn in_window(a: u32) -> bool {
    a.wrapping_sub(W) < PAGE
}

/// Accesses starting in this page (after [`A`]) fault on the bus, with their address.
const FAULTING: u32 = A + A_SIZE;

fn faulting(a: u32) -> bool {
    a.wrapping_sub(FAULTING) < PAGE
}

/// The bus behind everything that is not host memory (also accesses only partly in host memory): faults
/// for accesses starting in the [`FAULTING`] page, answers everything else (stores are ignored). Most
/// unmapped memory answers so that blocks rarely end early.
fn bus(a: u32, size: Size) -> Result<u32, u32> {
    if faulting(a) {
        return Err(a);
    }
    let mask = u32::MAX >> (32 - size.bits());
    #[expect(clippy::cast_possible_truncation, reason = "low bits of a hash")]
    let v = mix(u64::from(a) ^ (u64::from(size.bits()) << 40)) as u32;
    Ok(v & mask)
}

/// Bus events (address, size, store, value) and the host-memory accesses the machine bits send to the
/// environment (address, store).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Observed {
    bus: Vec<(u32, u32, bool, u32)>,
    machine: Vec<(u32, bool)>,
}

/// Whether the access of `n` bytes at `a` runs into the next page.
const fn crosses(a: u32, n: u32) -> bool {
    (a % PAGE) + n > PAGE
}

/// What a crossing access meets in the next page (reach categories).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Next {
    Plain,
    Code,
    /// The `SLOW_ACCESS` page.
    Accesses,
    /// The `SLOW_STORE` page (stores; loads meet a plain page there).
    Stores,
    Flash,
    Window,
    Unmapped,
    OtherRegion,
    Wrap,
    /// Crossing from a page without host memory (everything there takes the slow path).
    FromNoHost,
    /// No crossing, on a page whose next page needs the slow path for the kind (the edge check).
    Inside,
}

/// The reference: the memory map byte by byte.
struct Reference {
    mem: BTreeMap<u32, u8>,
    victim_alive: bool,
    seen: Observed,
    /// Accesses the JIT must take the slow path for, and those (crossings between regions) it may.
    must_slow: u64,
    may_slow: u64,
    reach: BTreeMap<(Next, bool), u64>,
}

impl Reference {
    fn new() -> Self {
        let mut mem = BTreeMap::new();
        for (base, size, _) in REGIONS {
            for i in 0..size {
                let a = base.wrapping_add(i);
                mem.insert(a, initial_byte(a));
            }
        }
        Self {
            mem,
            victim_alive: true,
            seen: Observed::default(),
            must_slow: 0,
            may_slow: 0,
            reach: BTreeMap::new(),
        }
    }

    fn writable(a: u32) -> bool {
        region(a).is_some_and(|r| REGIONS[r].2 == RegionKind::Ram)
    }

    fn code(&self, a: u32) -> bool {
        self.victim_alive && a & !(PAGE - 1) == CODE_PAGE
    }

    /// Whether the machine sees an access of the kind to byte `a` (by the machine bits of its page).
    fn machine(a: u32, store: bool) -> bool {
        let page = a & !(PAGE - 1);
        page == ACCESSES || (store && page == STORES)
    }

    /// Whether a page needs the slow path for the kind (by its own flags).
    fn page_slow(&self, a: u32, store: bool) -> bool {
        let host = if store {
            Self::writable(a)
        } else {
            region(a).is_some()
        };
        !host || Self::machine(a, store) || (store && self.code(a))
    }

    /// The reach category of an access (`None`: not crossing and not on an edge page).
    fn category(&self, a: u32, n: u32, store: bool) -> Option<Next> {
        let next = a.wrapping_add(PAGE) & !(PAGE - 1);
        if region(a).is_none() {
            return crosses(a, n).then_some(Next::FromNoHost);
        }
        if !crosses(a, n) {
            let edge = self.page_slow(next, store) || region(next) != region(a) || next == 0;
            return (edge && !self.page_slow(a, store)).then_some(Next::Inside);
        }
        Some(if next == 0 {
            Next::Wrap
        } else if in_window(next) {
            Next::Window
        } else if region(next).is_none() {
            Next::Unmapped
        } else if region(next) != region(a) && REGIONS[region(next)?].2 == RegionKind::Rom {
            Next::Flash
        } else if region(next) != region(a) {
            Next::OtherRegion
        } else {
            self.same_region(next, store)
        })
    }

    /// The reach category of an access crossing into page `next` of the same region.
    fn same_region(&self, next: u32, store: bool) -> Next {
        if next == ACCESSES {
            Next::Accesses
        } else if store && next == STORES {
            Next::Stores
        } else if store && self.code(next) {
            Next::Code
        } else {
            Next::Plain
        }
    }

    /// Counts the access: whether the JIT must (or may) take the slow path, its reach category.
    fn count(&mut self, acc: Acc, addrs: &[u32]) {
        let (a, n) = (acc.addr, bytes(acc.size));
        let slow = addrs.iter().any(|&b| self.page_slow(b, acc.store));
        let wraps = a.checked_add(n - 1).is_none();
        let between = addrs.iter().any(|&b| region(b) != region(a));
        if slow || wraps {
            self.must_slow += 1;
        } else if between {
            self.may_slow += 1;
        }
        if let Some(c) = self.category(a, n, acc.store) {
            *self.reach.entry((c, acc.store)).or_default() += 1;
        }
    }

    /// Executes one access; `Err` is a fault.
    fn access(&mut self, acc: Acc, regs: &mut [u64]) -> Result<(), u32> {
        let (a, n) = (acc.addr, bytes(acc.size));
        let addrs: Vec<u32> = (0..n).map(|i| a.wrapping_add(i)).collect();
        self.count(acc, &addrs);
        let host = addrs.iter().all(|&b| {
            if acc.store {
                Self::writable(b)
            } else {
                region(b).is_some()
            }
        });
        let r = usize::from(acc.reg);
        if !host {
            let value = u32::try_from(regs[r] & 0xFFFF_FFFF).unwrap() & (u32::MAX >> (32 - n * 8));
            let v = bus(a, acc.size)?;
            let shown = if acc.store { value } else { v };
            self.seen.bus.push((a, n, acc.store, shown));
            if !acc.store {
                regs[r] = u64::from(v);
            }
            return Ok(());
        }
        if acc.store {
            let value = regs[r].to_le_bytes();
            for (&b, v) in addrs.iter().zip(value) {
                self.mem.insert(b, v);
            }
            if addrs.iter().any(|&b| b.wrapping_sub(VICTIM) < 4) {
                self.victim_alive = false;
            }
        } else {
            let mut v = [0u8; 4];
            for (i, &b) in addrs.iter().enumerate() {
                v[i] = self.mem[&b];
            }
            regs[r] = u64::from(u32::from_le_bytes(v));
        }
        if addrs.iter().any(|&b| Self::machine(b, acc.store)) {
            self.seen.machine.push((a, acc.store));
        }
        Ok(())
    }
}

/// The environment: the [`bus`], host memory for the accesses the machine bits send here (recorded), the
/// block under test and the victim from a fixed front-end.
struct EdgeEnv {
    core: Box<TestState>,
    block: Block,
    seen: Observed,
    /// Constant addresses resolved by the memory map; otherwise all through the page table.
    resolve: bool,
}

impl Env for EdgeEnv {
    type Fault = u32;
    type State = TestState;
    type Config = u8;
    type Entry = u8;

    fn probe(&mut self, probe: sim_engine::EngineProbe<'_>) {
        sim_engine::testing::probe(probe);
    }

    fn registers(&mut self) -> &mut TestState {
        &mut self.core
    }

    fn config(&self) -> u8 {
        0
    }

    fn entry(&self) -> u8 {
        0
    }

    fn translate(
        &mut self,
        _: &mut BusCx<'_>,
        start: BlockStart<u8>,
        _: u8,
        _: u32,
    ) -> Result<Translation, u32> {
        if start.pc == VICTIM {
            let mut b = Builder::new(VICTIM);
            b.instr(VICTIM, 2);
            let block = b.finish(Terminator::Jump(VICTIM + 4)).unwrap();
            return Ok(Translation {
                block,
                len: 4,
                leaves_default: true,
            });
        }
        Ok(Translation {
            block: self.block.clone(),
            len: 4,
            leaves_default: true,
        })
    }

    fn read(&mut self, a: Access, cx: &mut BusCx<'_>) -> Result<u32, u32> {
        let mut b = [0; 4];
        if cx
            .memory()
            .read(a.addr.get(), &mut b[..bytes(a.size) as usize])
        {
            self.seen.machine.push((a.addr.get(), false));
            return Ok(u32::from_le_bytes(b));
        }
        let v = bus(a.addr.get(), a.size)?;
        self.seen.bus.push((a.addr.get(), bytes(a.size), false, v));
        Ok(v)
    }

    fn write(&mut self, a: Access, value: u32, cx: &mut BusCx<'_>) -> Result<(), u32> {
        let n = bytes(a.size);
        if (0..n).all(|i| Reference::writable(a.addr.get().wrapping_add(i))) {
            self.seen.machine.push((a.addr.get(), true));
            assert!(cx.write_memory(a.addr.get(), &value.to_le_bytes()[..n as usize]));
            return Ok(());
        }
        bus(a.addr.get(), a.size)?;
        let shown = value & (u32::MAX >> (32 - a.size.bits()));
        self.seen
            .bus
            .push((a.addr.get(), bytes(a.size), true, shown));
        Ok(())
    }

    fn helper(&mut self, _: HelperId, _: &[u64], _: &mut BusCx<'_>) -> Result<u64, u32> {
        Ok(0)
    }

    fn resolve(&self, a: Access, _: bool) -> ConstTarget<u32> {
        let addr = a.addr.get();
        if !self.resolve {
            ConstTarget::Bus
        } else if region(addr).is_some() {
            ConstTarget::Memory
        } else if faulting(addr) {
            ConstTarget::Unmapped(addr)
        } else {
            ConstTarget::Mmio
        }
    }
}

/// The block of `accesses`, one instruction each.
fn block_of(accesses: &[Acc]) -> Block {
    let mut b = Builder::new(BLOCK_PC);
    let mut pc = BLOCK_PC;
    for acc in accesses {
        b.instr(pc, 2);
        let mut addr = b.constant(Ty::I32, u64::from(acc.addr));
        if acc.via_reg {
            let zero = b.get_reg(Ty::I32, ZERO_REG);
            addr = b.bin(BinOp::Add, addr, zero);
        }
        if acc.store {
            let v = b.get_reg(Ty::I32, RegId(acc.reg));
            b.store(addr, v, acc.size, (AccessKind::Data, false));
        } else {
            let v = b.load(Ty::I32, addr, acc.size, (AccessKind::Data, false));
            b.set_reg(RegId(acc.reg), v);
        }
        pc += 4;
    }
    b.finish(Terminator::Jump(pc)).unwrap()
}

/// What one run shows.
#[derive(Debug, PartialEq, Eq)]
struct Outcome {
    exit: Exit<u32>,
    pc: u32,
    regs: Vec<u64>,
    mem: Vec<(u32, u8)>,
    seen: Observed,
    victim_alive: bool,
}

fn initial_regs(seed: u64) -> Vec<u64> {
    let mut regs = vec![0u64; 16];
    for (r, v) in regs.iter_mut().enumerate().take(4) {
        *v = mix(seed ^ r as u64) & 0xFFFF_FFFF;
    }
    regs
}

fn expected(accesses: &[Acc], seed: u64) -> (Outcome, Reference) {
    let mut reference = Reference::new();
    let mut regs = initial_regs(seed);
    let mut result = (
        Exit::Stepped,
        BLOCK_PC + 4 * u32::try_from(accesses.len()).unwrap(),
    );
    for (pc, acc) in (BLOCK_PC..).step_by(4).zip(accesses) {
        if let Err(f) = reference.access(*acc, &mut regs) {
            result = (Exit::Fault(f), pc);
            break;
        }
    }
    let outcome = Outcome {
        exit: result.0,
        pc: result.1,
        regs,
        mem: reference.mem.iter().map(|(&a, &v)| (a, v)).collect(),
        seen: reference.seen.clone(),
        victim_alive: reference.victim_alive,
    };
    (outcome, reference)
}

fn memory(jit: &Engine<u32, u8, u8, TestState>) -> Vec<(u32, u8)> {
    let mut all = Vec::new();
    for (base, size, _) in REGIONS {
        let mut b = vec![0; size as usize];
        assert!(jit.memory().read(base, &mut b));
        all.extend((0..size).map(|i| base.wrapping_add(i)).zip(b));
    }
    all.sort_unstable();
    all
}

/// The JIT outcome and the slow-path accesses of the block under test.
fn actual(accesses: &[Acc], seed: u64, config: EngineConfig) -> (Outcome, u64) {
    let mut jit = Engine::new(
        sim_types::LayoutOf::fit(layout()).unwrap(),
        config,
        sim_engine::testing::no_hooks(),
    );
    for (base, size, kind) in REGIONS {
        jit.add_region(base, size, kind).unwrap();
        let data: Vec<u8> = (0..size)
            .map(|i| initial_byte(base.wrapping_add(i)))
            .collect();
        assert!(jit.write_memory(base, &data));
    }
    jit.set_page_bits(ACCESSES, PageBits::SlowAccess);
    jit.set_page_bits(STORES, PageBits::SlowStore);
    let mut env = EdgeEnv {
        core: Box::new(state_from(&initial_regs(seed))),
        block: block_of(accesses),
        seen: Observed::default(),
        resolve: config.specialize(),
    };
    assert_eq!(jit.step(VICTIM, &mut env).unwrap().exit, Exit::Stepped);
    let before = sim_engine::testing::tally();
    let RunResult { exit, pc, .. } = jit.step(BLOCK_PC, &mut env).unwrap();
    let after = sim_engine::testing::tally();
    let slow = slow_paths(&after) - slow_paths(&before);
    jit.step(VICTIM, &mut env).unwrap();
    let victim_alive = sim_engine::testing::tally().translations == after.translations;
    let outcome = Outcome {
        exit,
        pc,
        regs: regs_of(&env.core),
        mem: memory(&jit),
        seen: env.seen,
        victim_alive,
    };
    (outcome, slow)
}

const fn slow_paths(s: &sim_engine::testing::Tally) -> u64 {
    s.slow_loads + s.slow_stores
}

/// An access at an edge: mostly across it (words and halfwords), sometimes just before or after it, or well
/// inside the page before it (no crossing on a page whose next page needs the slow path).
fn access() -> impl Strategy<Value = Acc> {
    let delta = prop_oneof![6 => -3i32..=-1, 2 => -5i32..=2, 1 => Just(-0x40)];
    (
        0..EDGES.len(),
        delta,
        prop_oneof![1 => Just(Size::Byte), 1 => Just(Size::Half), 2 => Just(Size::Word)],
        any::<bool>(),
        any::<bool>(),
        0u16..3,
    )
        .prop_map(|(edge, delta, size, store, via_reg, r)| Acc {
            addr: EDGES[edge].wrapping_add_signed(delta),
            size,
            store,
            via_reg,
            reg: if store { r } else { 4 + r },
        })
}

#[test]
fn accesses_across_page_and_region_edges_match_the_reference() {
    const FULL_CASES: u32 = 150;
    let cases = crate::cases::cases(FULL_CASES);
    let mut runner = TestRunner::new(Config {
        cases,
        rng_seed: RngSeed::Fixed(0xED6E_0001),
        ..Config::default()
    });
    let reach: RefCell<BTreeMap<(Next, bool), u64>> = RefCell::default();
    let strategy = (prop::collection::vec(access(), 1..16), any::<u64>());
    runner
        .run(&strategy, |(accesses, seed)| {
            let (want, reference) = expected(&accesses, seed);
            for (k, n) in &reference.reach {
                *reach.borrow_mut().entry(*k).or_default() += n;
            }
            for (config, _) in CONFIGS {
                let (got, slow) = actual(&accesses, seed, config);
                prop_assert_eq!(&got, &want, "{:?}\n{:#x?}", config, accesses);
                if !config.specialize() {
                    let (lo, hi) = (
                        reference.must_slow,
                        reference.must_slow + reference.may_slow,
                    );
                    prop_assert!(
                        (lo..=hi).contains(&slow),
                        "slow paths {} not in {}..={}\n{:#x?}",
                        slow,
                        lo,
                        hi,
                        accesses
                    );
                }
            }
            Ok(())
        })
        .unwrap();
    let reach = reach.into_inner();
    if cases < FULL_CASES {
        return; // a reduced run (lower PROPTEST_CASES) is a smoke test; the reach counts below are for the full run
    }
    // Reach: crossing loads and stores meet every kind of neighbor page, and accesses on pages before such
    // a neighbor that stay in their page (the edge check) are met as well.
    for next in [
        Next::Plain,
        Next::Accesses,
        Next::Flash,
        Next::Window,
        Next::Unmapped,
        Next::OtherRegion,
        Next::Wrap,
        Next::FromNoHost,
        Next::Inside,
    ] {
        for store in [false, true] {
            let n = reach.get(&(next, store)).copied().unwrap_or(0);
            assert!(n >= 10, "{next:?} store {store}: reached {n} times");
        }
    }
    for next in [Next::Code, Next::Stores] {
        let n = reach.get(&(next, true)).copied().unwrap_or(0);
        assert!(n >= 10, "crossing stores into {next:?}: {n}");
    }
}
