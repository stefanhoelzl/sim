//! Table keys in the engine (memory-access.md "Places and `within`"): one view per key, its page table, its blocks,
//! and the entry cells they chain through; a switch swaps the views by pointer, an eviction drops a key's blocks.
#![forbid(unsafe_code)]

use std::sync::Arc;

use sim_ir::{
    AccessKind, BinOp, BlockStart, Builder, HelperId, RegId, Terminator, Translation, Ty,
};
use sim_types::Size;

use crate::testing::ChainCount;
use crate::tests::r0_layout;
use crate::*;

/// Flash, which holds [`FLASH_WORD`].
const FLASH: u32 = 0x0800_0000;
/// RAM: the two blocks, then [`RAM_WORD`] on the same page.
const RAM: u32 = 0x2000_0000;
/// The first block: `r0 = [FLASH_WORD]`, then a jump to [`TAIL`].
const HEAD: u32 = RAM;
/// The second block: `r0 += [RAM_WORD]`, then a trap.
const TAIL: u32 = RAM + 0x10;
const FLASH_WORD: u32 = FLASH + 0x10;
const RAM_WORD: u32 = RAM + 0x800;
/// What the flash word and the RAM word hold.
const IN_FLASH: u32 = 0x10;
const IN_RAM: u32 = 0x20;
/// What the bus answers a load the page bits send to it: a slow load shows in `r0`.
const ON_BUS: u32 = 0x1000;
/// A synthetic key `n`, as a selector's value would name one; 0 is [`TableKey::UNSELECTED`].
fn key(n: u32) -> TableKey {
    TableKey::from(n)
}

/// [`HEAD`] and [`TAIL`]: two constant loads of RAM and flash, which the engine bakes where their page is fast at
/// translation and checks at run time otherwise.
struct Keyed {
    r0: u32,
    /// The key a load through the bus evicts during the run.
    evict: Option<TableKey>,
    /// The key a load through the bus switches to when the run ends.
    switch: Option<TableKey>,
}

impl Keyed {
    const fn new() -> Self {
        Self {
            r0: 0,
            evict: None,
            switch: None,
        }
    }
}

impl Env for Keyed {
    type Fault = ();
    type State = u32;
    type Config = ();
    type Entry = ();

    fn registers(&mut self) -> &mut u32 {
        &mut self.r0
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
        let mut b = Builder::new(start.pc);
        b.instr(start.pc, 1);
        let load = |b: &mut Builder, addr| {
            let a = b.constant(Ty::I32, u64::from(addr));
            b.load(Ty::I32, a, Size::Word, (AccessKind::Data, false))
        };
        let end = match start.pc {
            HEAD => {
                let v = load(&mut b, FLASH_WORD);
                b.set_reg(RegId(0), v);
                Terminator::Jump(TAIL)
            }
            TAIL => {
                let v = load(&mut b, RAM_WORD);
                let r0 = b.get_reg(Ty::I32, RegId(0));
                let sum = b.bin(BinOp::Add, r0, v);
                b.set_reg(RegId(0), sum);
                Terminator::Trap(sim_ir::TrapId(1))
            }
            _ => return Err(()),
        };
        Ok(Translation {
            block: b.finish(end).unwrap(),
            len: 2,
            leaves_default: true,
        })
    }

    fn read(&mut self, _: Access, cx: &mut BusCx<'_>) -> Result<u32, ()> {
        if let Some(key) = self.evict {
            cx.evict_table(key);
        }
        if let Some(key) = self.switch {
            cx.switch_table(key);
        }
        Ok(ON_BUS)
    }

    fn write(&mut self, _: Access, _: u32, _: &mut BusCx<'_>) -> Result<(), ()> {
        Err(())
    }

    fn helper(&mut self, _: HelperId, _: &[u64], _: &mut BusCx<'_>) -> Result<u64, ()> {
        Err(())
    }

    fn resolve(&self, _: Access, _: bool) -> ConstTarget<()> {
        ConstTarget::Memory
    }
}

/// An engine that compiles every block, with the flash and the RAM of [`Keyed`], and the hooks that count chained
/// transitions.
fn engine() -> (Engine<(), (), (), u32>, Arc<ChainCount>) {
    let chains = ChainCount::new();
    let hooks: Arc<dyn CodeHooks> = Arc::<ChainCount>::clone(&chains);
    let layout = sim_types::LayoutOf::fit(r0_layout()).unwrap();
    let mut jit = Engine::new(layout, EngineConfig::compile_first(), hooks);
    jit.add_region(FLASH, 0x1000, RegionKind::Rom).unwrap();
    jit.add_region(RAM, 0x1000, RegionKind::Ram).unwrap();
    assert!(jit.write_memory(FLASH_WORD, &IN_FLASH.to_le_bytes()));
    assert!(jit.write_memory(RAM_WORD, &IN_RAM.to_le_bytes()));
    (jit, chains)
}

/// Runs [`HEAD`] and [`TAIL`] under the current key: `r0` and how the run ended.
fn run(jit: &mut Engine<(), (), (), u32>, env: &mut Keyed) -> (u32, Exit<()>) {
    let r = jit.run(HEAD, env, 1 << 20).unwrap();
    (env.r0, r.exit)
}

const TRAP: Exit<()> = Exit::Trap(sim_ir::TrapId(1));

/// [`engine`] after a run under [`TableKey::UNSELECTED`], then under key 1, whose fresh view has the RAM's page
/// made fast after its first run.
fn on_two_keys() -> (Engine<(), (), (), u32>, Arc<ChainCount>, Keyed) {
    let (mut jit, chains) = engine();
    let mut env = Keyed::new();
    assert_eq!(run(&mut jit, &mut env), (IN_FLASH + IN_RAM, TRAP));
    jit.switch_table(key(1));
    assert_eq!(
        jit.memory().page_bits(RAM),
        PageBits::SlowAccess,
        "a fresh view has every page of host memory slow"
    );
    assert_eq!(run(&mut jit, &mut env), (2 * ON_BUS, TRAP));
    assert_eq!(
        jit.cache_size().blocks,
        4,
        "the first key's blocks are not found under the second: its own are translated, and its head chains only to \
         its own tail"
    );
    jit.set_page_bits(RAM, PageBits::Fast);
    assert_eq!(run(&mut jit, &mut env).0, ON_BUS + IN_RAM);
    (jit, chains, env)
}

#[test]
fn a_key_switch_rewrites_no_page_bits() {
    let (mut jit, chains, mut env) = on_two_keys();
    let (writes, chained) = (jit.memory().table_writes(), chains.chained());
    jit.switch_table(TableKey::UNSELECTED);
    assert_eq!(run(&mut jit, &mut env).0, IN_FLASH + IN_RAM);
    assert_eq!(jit.memory().page_bits(FLASH), PageBits::Fast);
    jit.switch_table(key(1));
    assert_eq!(run(&mut jit, &mut env).0, ON_BUS + IN_RAM);
    assert_eq!(jit.memory().page_bits(FLASH), PageBits::SlowAccess);
    assert_eq!(
        jit.memory().table_writes(),
        writes,
        "two switches between known keys write no page-table entry"
    );
    assert_eq!(
        (jit.cache_size().blocks, chains.chained() - chained),
        (4, 2),
        "each key's blocks run again, chained in their own entry table, with nothing translated"
    );
}

#[test]
fn an_evicted_key_loses_its_blocks() {
    let (mut jit, _) = engine();
    let mut env = Keyed::new();
    run(&mut jit, &mut env);
    let unselected = jit.memory_use().code;
    jit.switch_table(key(1));
    jit.set_page_bits(RAM, PageBits::Fast);
    run(&mut jit, &mut env);
    jit.switch_table(TableKey::UNSELECTED);
    let both = jit.memory_use().code;
    jit.evict_table(key(1));
    assert_eq!(
        (jit.memory_use().code, jit.memory_use().garbage),
        (unselected, both - unselected),
        "the evicted key's two blocks are invalidated, the current key's two stay"
    );
    assert_eq!(run(&mut jit, &mut env).0, IN_FLASH + IN_RAM);
    assert_eq!(
        jit.cache_size().blocks,
        4,
        "the current key translates nothing"
    );
    jit.switch_table(key(1));
    assert_eq!(
        jit.memory().page_bits(RAM),
        PageBits::SlowAccess,
        "the key's view starts over: its page bits went with it"
    );
    assert_eq!(run(&mut jit, &mut env).0, 2 * ON_BUS);
    assert_eq!(
        jit.cache_size().blocks,
        6,
        "its blocks are translated again"
    );
}

/// The current key's view starts over in place: its blocks go and its pages of host memory are slow again.
#[test]
fn evicting_the_current_key_starts_its_view_over() {
    let (mut jit, _) = engine();
    let mut env = Keyed::new();
    run(&mut jit, &mut env);
    jit.evict_table(TableKey::UNSELECTED);
    assert_eq!(jit.memory_use().code, 0);
    assert_eq!(jit.memory().page_bits(FLASH), PageBits::SlowAccess);
    assert_eq!(run(&mut jit, &mut env).0, 2 * ON_BUS);
    assert_eq!(jit.cache_size().blocks, 4);
}

/// A key the engine holds no view of has nothing to evict; a switch to the current key changes nothing.
#[test]
fn a_key_without_a_view_evicts_nothing() {
    let (mut jit, _) = engine();
    let mut env = Keyed::new();
    run(&mut jit, &mut env);
    let (code, writes) = (jit.memory_use().code, jit.memory().table_writes());
    jit.evict_table(key(1));
    jit.switch_table(TableKey::UNSELECTED);
    assert_eq!(jit.memory_use().code, code);
    assert_eq!(jit.memory().table_writes(), writes);
}

/// During a run, a slow path evicts through its bus context: the running block ends after its instruction, and the
/// view goes when the run ends. A parked view frees its slot for the next new key; the current one starts over.
#[test]
fn a_slow_path_evicts_when_its_run_ends() {
    let (mut jit, _) = engine();
    let mut env = Keyed::new();
    run(&mut jit, &mut env);
    jit.switch_table(key(1));
    env.evict = Some(TableKey::UNSELECTED);
    assert_eq!(
        run(&mut jit, &mut env),
        (ON_BUS, Exit::ExitRequested),
        "the head's slow flash load asks for the eviction, and the run ends after the head"
    );
    env.evict = None;
    let tables = jit.memory_use().page_tables;
    jit.switch_table(key(2));
    assert_eq!(
        jit.memory_use().page_tables,
        tables,
        "the evicted parked view's slot takes the next new key"
    );
    jit.switch_table(key(1));
    jit.set_page_bits(RAM, PageBits::Fast);
    env.evict = Some(key(1));
    assert_eq!(run(&mut jit, &mut env).1, Exit::ExitRequested);
    assert_eq!(
        jit.memory().page_bits(RAM),
        PageBits::SlowAccess,
        "the current view started over when the run ended"
    );
}

/// A view whose key was evicted takes the next new key, and the views of every key keep the regions and the code
/// pages of the memory.
#[test]
fn an_evicted_view_s_slot_takes_the_next_key() {
    let (mut jit, _) = engine();
    let mut env = Keyed::new();
    jit.switch_table(key(1));
    jit.switch_table(TableKey::UNSELECTED);
    let tables = jit.memory_use().page_tables;
    jit.evict_table(key(1));
    jit.switch_table(key(2));
    assert_eq!(jit.memory_use().page_tables, tables, "the slot is reused");
    jit.add_region(0x3000_0000, 0x1000, RegionKind::Ram)
        .unwrap();
    run(&mut jit, &mut env);
    assert!(jit.memory().has_code(HEAD, 2));
    jit.switch_table(TableKey::UNSELECTED);
    assert!(
        jit.memory().has_code(HEAD, 2),
        "a parked view sees the code pages"
    );
    assert!(jit.write_memory(0x3000_0000, &[1]), "and the regions");
}

/// A flush forgets the blocks of every key: a parked view's lookups name no block of the next code generation.
#[test]
fn a_flush_forgets_every_key_s_blocks() {
    let (mut jit, _, mut env) = on_two_keys();
    jit.switch_table(TableKey::UNSELECTED);
    jit.flush();
    assert_eq!(run(&mut jit, &mut env).0, IN_FLASH + IN_RAM);
    jit.switch_table(key(1));
    assert_eq!(run(&mut jit, &mut env).0, ON_BUS + IN_RAM);
    assert_eq!(
        jit.cache_size().blocks,
        4,
        "both keys translate their blocks again"
    );
}

/// A flash region gets a direct array of block slots in the lookups of every view, a parked one's too.
#[test]
fn a_flash_region_gets_a_direct_array_in_every_view() {
    let (mut jit, _) = engine();
    jit.switch_table(key(1));
    let before = jit.memory_use().block_cache;
    jit.add_region(0x0900_0000, 0x1000, RegionKind::Rom)
        .unwrap();
    let slots = 0x1000 / 2 * size_of::<u32>();
    assert_eq!(jit.memory_use().block_cache, before + 2 * slots);
}

/// A write to translated code invalidates the blocks of every key there, each unlinked in its own key's entry table:
/// the head of a parked key no longer chains to its dead tail, and each key translates its tail again.
#[test]
fn a_write_to_code_unlinks_every_key_s_blocks_in_their_own_tables() {
    let (mut jit, _, mut env) = on_two_keys();
    assert!(jit.write_memory(TAIL, &[0; 2]));
    assert_eq!(run(&mut jit, &mut env).0, ON_BUS + IN_RAM);
    jit.switch_table(TableKey::UNSELECTED);
    assert_eq!(run(&mut jit, &mut env).0, IN_FLASH + IN_RAM);
    assert_eq!(
        jit.cache_size().blocks,
        6,
        "each key's tail is translated again"
    );
}

/// A page that turns slow in the current view invalidates the current key's blocks with loads baked on it, and no
/// other key's: their loads read their own key's page table, where the page stays fast.
#[test]
fn a_slow_page_invalidates_only_the_current_key_s_baked_blocks() {
    let (mut jit, _, mut env) = on_two_keys();
    // Key 1's tail was translated while the RAM's page was slow in its view: translated again now that it is fast,
    // its load is baked on the page, as the current key's is.
    jit.invalidate(TAIL, 2);
    run(&mut jit, &mut env);
    jit.switch_table(TableKey::UNSELECTED);
    run(&mut jit, &mut env);
    let blocks = jit.cache_size().blocks;
    jit.set_page_bits(RAM, PageBits::SlowAccess);
    assert_eq!(run(&mut jit, &mut env).0, IN_FLASH + ON_BUS);
    jit.switch_table(key(1));
    assert_eq!(run(&mut jit, &mut env).0, ON_BUS + IN_RAM);
    assert_eq!(
        jit.cache_size().blocks,
        blocks + 1,
        "only the current key's tail, baked on the RAM's page, is translated again"
    );
}

/// During a run, a slow path switches the view through its bus context: the block completes its instruction under the
/// old view, the run ends there, and the next run runs under the new view.
#[test]
fn a_slow_path_switches_the_view_when_its_run_ends() {
    let (mut jit, _) = engine();
    let mut env = Keyed::new();
    jit.set_page_bits(FLASH, PageBits::SlowAccess);
    env.switch = Some(key(1));
    assert_eq!(
        run(&mut jit, &mut env),
        (ON_BUS, Exit::ExitRequested),
        "the head's slow flash load asks for the switch: the run ends after the head, under the first view"
    );
    env.switch = None;
    assert_eq!(
        run(&mut jit, &mut env),
        (2 * ON_BUS, TRAP),
        "the next run is under key 1's fresh view, whose RAM page is slow too"
    );
    jit.switch_table(TableKey::UNSELECTED);
    assert_eq!(
        [FLASH, RAM].map(|page| jit.memory().page_bits(page)),
        [PageBits::SlowAccess, PageBits::Fast],
        "the first view kept its bits"
    );
}

/// A run's evictions take effect after its switch: one run switches to key 1 and evicts the current view, which the
/// switch has parked by then, so it goes with its slot. The next new key takes that slot, and the evicted key gets a
/// fresh view.
#[test]
fn a_run_s_switch_comes_before_its_evictions() {
    let (mut jit, _) = engine();
    let mut env = Keyed::new();
    jit.set_page_bits(FLASH, PageBits::SlowAccess);
    (env.switch, env.evict) = (Some(key(1)), Some(TableKey::UNSELECTED));
    assert_eq!(run(&mut jit, &mut env), (ON_BUS, Exit::ExitRequested));
    let tables = jit.memory_use().page_tables;
    jit.switch_table(key(2));
    assert_eq!(
        jit.memory_use().page_tables,
        tables,
        "the evicted view's slot takes the next new key"
    );
    jit.switch_table(TableKey::UNSELECTED);
    assert_eq!(
        jit.memory().page_bits(RAM),
        PageBits::SlowAccess,
        "the evicted key has no view: it gets a fresh one"
    );
}
