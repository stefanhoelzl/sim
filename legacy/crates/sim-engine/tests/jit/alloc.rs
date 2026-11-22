//! Zero allocation in the run loop (coding-guidelines.md, "Runtime hygiene"): a translated loop whose slow
//! paths cross pages, store into a code page (invalidating a block there), access a page the machine sees
//! (its `SLOW_ACCESS` machine bit sends the accesses to the environment) and call a
//! helper that writes guest memory as a bus master, and whose blocks alternate between two entry states (the
//! second one not the default, so its lookups go through the map).

use sim_engine::testing::{self, Tally};
use sim_engine::{Access, BusCx, Engine, EngineConfig, EngineProbe, Env, Exit, PageBits, TableKey};
use sim_ir::Translation;
use sim_ir::{BlockStart, HelperId, RegId, TrapId};

use crate::support::{ENTRY_REG, RAM, SYNC_MODES, TestState, in_mode, jit, layout};
use crate::toy::{ADDI, B, BNZ, ENT, HLP, LDW, STW, TRAP, Toy, ins, program};

/// Only host memory is accessed; the accesses the machine bits send here are done through the lent memory and
/// counted without allocating. The entry state is the low byte of `ENTRY_REG`; the translation configuration
/// never changes.
struct CountingEnv {
    regs: TestState,
    machine_hits: u64,
    /// Whether each access sent here evicts a view ([`BusCx::evict_table`]).
    evicts: bool,
}

impl Env for CountingEnv {
    type Fault = u32;
    type State = TestState;
    type Config = ();
    type Entry = u8;

    fn probe(&mut self, probe: EngineProbe<'_>) {
        testing::probe(probe);
    }

    fn registers(&mut self) -> &mut TestState {
        &mut self.regs
    }

    fn config(&self) {}

    fn entry(&self) -> u8 {
        self.regs[usize::from(ENTRY_REG.0)].to_le_bytes()[0]
    }

    fn translate(
        &mut self,
        cx: &mut BusCx<'_>,
        start: BlockStart<u8>,
        (): (),
        max: u32,
    ) -> Result<Translation, u32> {
        Toy::decode(cx.memory(), start.pc, start.entry, max)
    }

    fn read(&mut self, a: Access, cx: &mut BusCx<'_>) -> Result<u32, u32> {
        let mut b = [0; 4];
        if !cx.memory().read(a.addr.get(), &mut b) {
            return Err(a.addr.get());
        }
        self.machine_hits += 1;
        if self.evicts {
            cx.evict_table(TableKey::from(7));
        }
        Ok(u32::from_le_bytes(b))
    }

    fn write(&mut self, a: Access, value: u32, cx: &mut BusCx<'_>) -> Result<(), u32> {
        if !cx.write_memory(a.addr.get(), &value.to_le_bytes()) {
            return Err(a.addr.get());
        }
        self.machine_hits += 1;
        Ok(())
    }

    /// A bus master: writes the low word of the argument to `DMA_DATA` and returns the argument.
    fn helper(&mut self, _: HelperId, args: &[u64], cx: &mut BusCx<'_>) -> Result<u64, u32> {
        assert!(cx.write_memory(DMA_DATA, &args[0].to_le_bytes()[..4]));
        Ok(args[0])
    }
}

const ITERATIONS: u64 = 100;
/// One JIT page.
const PAGE: u32 = 1 << sim_engine::PAGE_BITS;
/// Data in the loop's code page, not covered by any block.
const CODE_PAGE_DATA: u32 = VICTIM + PAGE / 16;
/// A one-instruction block in the loop's code page that the loop's stores invalidate.
const VICTIM: u32 = RAM + PAGE / 2;
const VICTIM_CODE: [u8; 4] = [TRAP, 2, 0, 0];
/// The page the machine sees.
const WATCHED: u32 = RAM + 5 * PAGE;
/// A word crossing from a RAM page into the watched one (slow because of the next page: a crossing into
/// plain RAM of the same region takes the fast path, jit-memory.md "Dynamic addresses").
const CROSSING: u32 = WATCHED - 2;
const DMA_DATA: u32 = RAM + 6 * PAGE;

/// r1 iterations of: load and store across a page boundary (r5), store into the code page (r4), load
/// and store a watched page (r6), a helper call; then a switch to entry state 1 for the second block of
/// the loop, which switches back. The code-page store writes r7, the victim's own instruction.
fn slow_path_loop() -> Vec<[u8; 4]> {
    vec![
        ins(LDW, 2, 5, 0),
        ins(STW, 2, 5, 0),
        ins(STW, 7, 4, 0),
        ins(LDW, 3, 6, 0),
        ins(STW, 3, 6, 4),
        ins(HLP, 2, 0, 0),
        ins(ENT, 1, 0, 0),
        ins(B, 1, 0, 0),
        ins(ENT, 0, 0, 0),
        ins(ADDI, 1, 1, 0xFF),
        ins(BNZ, 1, 0xF6, 0),
        ins(TRAP, 1, 0, 0),
    ]
}

fn env(code_page_store: u32) -> CountingEnv {
    let l = layout();
    let mut regs = TestState::default();
    for (r, v) in [
        (1, ITERATIONS),
        (4, u64::from(code_page_store)),
        (5, u64::from(CROSSING)),
        (6, u64::from(WATCHED)),
        (7, u64::from(u32::from_le_bytes(VICTIM_CODE))),
    ] {
        l.write(&mut regs, RegId(r), v);
    }
    CountingEnv {
        regs,
        machine_hits: 0,
        evicts: false,
    }
}

/// The loop and the victim, translated in execution mode `mode`: the loop ran once storing next to the
/// victim.
fn warmed_up(mode: EngineConfig) -> Engine<u32, (), u8, TestState> {
    let mut jit = jit(in_mode(mode));
    assert!(jit.write_memory(RAM, &program(&slow_path_loop())));
    assert!(jit.write_memory(VICTIM, &VICTIM_CODE));
    jit.set_page_bits(WATCHED, PageBits::SlowAccess);
    let warm = jit.run(RAM, &mut env(CODE_PAGE_DATA), 1 << 20);
    assert_eq!(warm.unwrap().exit, Exit::Trap(TrapId(1)));
    let victim = jit.run(VICTIM, &mut env(0), 1 << 20);
    assert_eq!(victim.unwrap().exit, Exit::Trap(TrapId(2)));
    jit
}

/// The blocks among `blocks` the interpreter runs in `mode` (all or none of them).
fn interpreted_blocks(mode: EngineConfig, blocks: u64) -> u64 {
    if mode == EngineConfig::interpret_only() {
        blocks
    } else {
        0
    }
}

#[test]
fn steady_state_slow_paths_do_not_allocate() {
    for mode in SYNC_MODES {
        let mut jit = warmed_up(mode);
        let before = testing::tally();
        let mut e = env(VICTIM);
        let mut result = None;
        let info = allocation_counter::measure(|| {
            result = Some(jit.run(RAM, &mut e, 1 << 20));
        });
        assert_eq!(result.unwrap().unwrap().exit, Exit::Trap(TrapId(1)));
        assert_eq!(info.count_total, 0, "{info:?}");
        // Two loads and two stores on the watched page per iteration (one each crossing into it).
        assert_eq!(e.machine_hits, 4 * ITERATIONS);
        let mut dma = [0; 4];
        assert!(jit.memory().read(DMA_DATA, &mut dma));
        assert_eq!(u64::from(u32::from_le_bytes(dma)), e.regs[2] & 0xFFFF_FFFF);
        // The loop's first store killed the victim; nothing was retranslated during the measured run. Every
        // iteration dispatched two blocks (one per entry state) plus the final trap block; per iteration two
        // loads (crossing, watched), three stores (crossing, code page, watched) and one helper call.
        let n = ITERATIONS;
        assert_eq!(
            testing::tally().since(&before),
            Tally {
                blocks: 2 * n + 1,
                runs: 1,
                slow_loads: 2 * n,
                slow_stores: 3 * n,
                helper_calls: n,
                interpreted: interpreted_blocks(mode, 2 * n + 1),
                ..Tally::default()
            }
        );
        let rerun = jit.run(VICTIM, &mut env(0), 1 << 20);
        assert_eq!(rerun.unwrap().exit, Exit::Trap(TrapId(2)));
        assert_eq!(testing::tally().translations, before.translations + 1);
    }
}

/// Runs that end inside blocks (shortened variants at both entry states, through the map) do not allocate
/// once their variants are cached.
#[test]
fn steady_state_shortened_variants_do_not_allocate() {
    for mode in SYNC_MODES {
        let mut jit = warmed_up(mode);
        // The loop's first block costs 46 cycles, the second (entry state 1) 20: these budgets end inside the
        // first, at its end, inside the second and later.
        let budgets = [1, 4, 10, 30, 45, 46, 50, 60, 200];
        // Every run starts from the same state (environments are built outside the measurement).
        let run_all = |jit: &mut Engine<u32, (), u8, TestState>,
                       envs: &mut [CountingEnv],
                       ends: &mut [(u32, u64)]| {
            for ((&b, e), end) in budgets.iter().zip(envs).zip(ends) {
                let r = jit.run(RAM, e, b).unwrap();
                assert_eq!(r.exit, Exit::Budget);
                *end = (r.pc, r.cycles);
            }
        };
        let mut first = [(0, 0); 9];
        run_all(
            &mut jit,
            &mut budgets.map(|_| env(CODE_PAGE_DATA)),
            &mut first,
        );
        let before = testing::tally().translations;
        let mut again = [(0, 0); 9];
        let mut envs = budgets.map(|_| env(CODE_PAGE_DATA));
        let info = allocation_counter::measure(|| run_all(&mut jit, &mut envs, &mut again));
        assert_eq!(info.count_total, 0, "{info:?}");
        assert_eq!((again, testing::tally().translations), (first, before));
        let cycles = first.map(|(_, c)| c);
        assert_eq!(cycles, [3, 7, 11, 41, 46, 46, 58, 60, 201]);
    }
}

/// A slow path that evicts a view in each run (a CPU port's lost key, `BusCx::evict_table`): the run's end applies the
/// eviction and drains the list of evictions in place, so once a run evicted, the next runs allocate nothing.
#[test]
fn a_slow_path_that_evicts_each_run_allocates_nothing() {
    for mode in SYNC_MODES {
        let mut jit = jit(in_mode(mode));
        assert!(jit.write_memory(RAM, &program(&[ins(LDW, 2, 6, 0), ins(TRAP, 1, 0, 0)])));
        jit.set_page_bits(WATCHED, PageBits::SlowAccess);
        let mut e = env(0);
        e.evicts = true;
        let first = jit.run(RAM, &mut e, 1 << 20).unwrap();
        assert_eq!(
            first.exit,
            Exit::ExitRequested,
            "the eviction ends the run after the load"
        );
        let mut requested = 0;
        let info = allocation_counter::measure(|| {
            for _ in 0..10 {
                let exit = jit.run(RAM, &mut e, 1 << 20).unwrap().exit;
                requested += u32::from(exit == Exit::ExitRequested);
            }
        });
        assert_eq!(info.count_total, 0, "{info:?}");
        assert_eq!(requested, 10, "every run's eviction ends it after the load");
        assert_eq!(e.machine_hits, 11);
    }
}

/// Invalidating many blocks at once (GDB or flash programming writes) does not allocate either.
#[test]
fn invalidating_blocks_does_not_allocate() {
    for mode in SYNC_MODES {
        let mut jit = jit(in_mode(mode));
        let traps: Vec<[u8; 4]> = (0..64).map(|i| ins(TRAP, i, 0, 0)).collect();
        assert!(jit.write_memory(RAM, &program(&traps)));
        for i in 0..64 {
            jit.run(RAM + 4 * i, &mut env(0), 100).unwrap();
        }
        let info = allocation_counter::measure(|| jit.invalidate(RAM, 0x1000));
        assert_eq!(info.count_total, 0, "{info:?}");
        jit.run(RAM, &mut env(0), 100).unwrap();
        assert_eq!(testing::tally().translations, 65);
    }
}
