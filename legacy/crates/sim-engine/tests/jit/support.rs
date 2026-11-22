//! Shared test machine: memory map, MMIO model, helpers, a JIT environment and the evaluator reference
//! state. The JIT side and the reference side use the same MMIO/helper code, so they can only differ in
//! what the JIT itself does.

use std::collections::BTreeMap;
use std::hash::Hash;
use std::num::{NonZeroU16, NonZeroU32};

use std::sync::Arc;

use sim_engine::testing::{self, ChainCount, Tally};
use sim_engine::{
    Access, BusCx, CodeHooks, Compiler, ConstTarget, Engine, EngineConfig, EngineProbe, Env,
    Execution, GuestMemory, MappingId, PageBits, RegionKind, RunResult, Warmup,
};
use sim_ir::Translation;
use sim_ir::eval::EvalState;
use sim_ir::testgen::mix;
use sim_ir::{AccessKind, Block, BlockStart, HelperId, RegId, Size, Ty};
use sim_types::{Addr, StateLayout, StateSlot};

use crate::testgen::Space;

pub(crate) use crate::toy::ENTRY_REG;

pub(crate) const RAM: u32 = 0x2000_0000;
pub(crate) const RAM_SIZE: u32 = 0x1_0000;
pub(crate) const ROM: u32 = 0x0800_0000;
pub(crate) const ROM_SIZE: u32 = 0x1_0000;
pub(crate) const MMIO: u32 = 0x4000_0000;
pub(crate) const MMIO_SIZE: u32 = 0x1000;
/// Addresses at or above this fault (like everything else that is not mapped).
pub(crate) const FAULT_BASE: u32 = 0xF000_0000;
/// This helper faults.
pub(crate) const FAULTING_HELPER: HelperId = HelperId(0xFFFF);
/// This helper requests an exit.
pub(crate) const EXIT_HELPER: HelperId = HelperId(0xFFFE);
/// This helper acts as a bus master (only called by toy programs, never generated): it writes its argument
/// as a word to [`TestEnv::dma_target`] through the lent guest memory and returns the word it replaced.
pub(crate) const DMA_HELPER: HelperId = HelperId(0xFD);
/// This helper changes the translation configuration (only called by toy programs, never generated): it
/// sets [`TestEnv::config`] to the low byte of its argument and requests an exit, as the environment
/// contract demands.
pub(crate) const CONFIG_HELPER: HelperId = HelperId(0xFC);
/// This helper changes the machine bits (only called by toy programs, never generated): it gives the page of
/// its argument [`PageBits::SlowAccess`] through the lent memory, as a machine would when an access adds a
/// tap or a dynamic layer, and returns 0.
pub(crate) const PAGE_BITS_HELPER: HelperId = HelperId(0xFB);
/// This helper sets a kind byte of the image mapping [`TestEnv::image`] (only called by the image tests, never
/// generated): slot `args[0]`, kind `args[1]`, through the lent memory, as a machine does from a slow path; it
/// returns 0. Without a mapping it is an ordinary helper.
pub(crate) const KIND_HELPER: HelperId = HelperId(0xFA);
/// The production mode with threshold `threshold` and `workers` compile threads (0: the main thread compiles).
const fn hybrid(threshold: u32, workers: u16) -> EngineConfig {
    let compiler = match NonZeroU16::new(workers) {
        None => Compiler::MainThread,
        Some(count) => Compiler::Workers {
            count,
            lockstep: None,
        },
    };
    EngineConfig::production().with_execution(Execution::Compile {
        warmup: Some(Warmup {
            threshold: NonZeroU32::new(threshold).unwrap(),
            compiler,
        }),
    })
}
/// Every execution mode the equivalence tests run (specs/architecture/execution.md "Concepts", "Guarantees"):
/// the presets, the production mode compiling on the main thread (K = 1, K = 3) and with a pool of two.
pub(crate) const MODES: [EngineConfig; 6] = [
    EngineConfig::compile_first(),
    EngineConfig::interpret_only(),
    EngineConfig::production(),
    hybrid(1, 0),
    hybrid(3, 0),
    hybrid(1, 2),
];
/// The modes without background compilation: their tier-dependent counters are deterministic, and their run
/// loop never allocates (the hybrid mode allocates when it queues blocks and installs their code).
pub(crate) const SYNC_MODES: [EngineConfig; 2] = [
    EngineConfig::compile_first(),
    EngineConfig::interpret_only(),
];
/// The default configuration in execution mode `mode`.
pub(crate) fn in_mode(mode: EngineConfig) -> EngineConfig {
    mode
}

/// Generated instructions cost `1 ..= MAX_CYCLES` cycles.
pub(crate) const MAX_CYCLES: u16 = 64;

/// Register types of the 16 test registers.
pub(crate) const REG_TYPES: [Ty; 16] = [
    Ty::I32,
    Ty::I32,
    Ty::I32,
    Ty::I32,
    Ty::I32,
    Ty::I32,
    Ty::I32,
    Ty::I32,
    Ty::I1,
    Ty::I1,
    Ty::I1,
    Ty::I1,
    Ty::I8,
    Ty::I16,
    Ty::I64,
    Ty::I32,
];

/// Entry PC of generated blocks.
pub(crate) const ENTRY: u32 = 0x100;

/// Generated blocks: the test registers and instruction cycles; addresses in RAM (also at a page end), flash,
/// MMIO (incl. exit-requesting registers), faulting and unmapped memory; faulting and exit-requesting
/// helpers.
pub(crate) const SPACE: Space = Space {
    entry: ENTRY,
    reg_types: &REG_TYPES,
    max_cycles: MAX_CYCLES,
    addresses: &[
        (FAULT_BASE, 0xF),
        (RAM, 0xF),
        (RAM, 0xF),
        (RAM + 0xFFC, 0xF),
        (ROM, 0xF),
        (MMIO, 0xFF),
        (0x1000_0000, 0xF),
    ],
    special_helpers: &[FAULTING_HELPER, EXIT_HELPER],
    max_instrs: 5,
    max_ops: 7,
};

/// Initial content of every guest byte.
pub(crate) fn initial_byte(a: u32) -> u8 {
    mix(u64::from(a)).to_le_bytes()[0]
}

/// The test state: one 8-byte word per register.
pub(crate) type TestState = [u64; 16];

pub(crate) fn layout() -> StateLayout {
    let slots: Vec<StateSlot> = (0u32..)
        .zip(REG_TYPES)
        .map(|(i, t)| StateSlot {
            name: "r",
            offset: 8 * i,
            width: u8::try_from(t.bits().max(8) / 8).unwrap(),
        })
        .collect();
    StateLayout::from_vec(slots).unwrap()
}

const fn bytes(size: Size) -> u32 {
    size.bits() / 8
}

/// Observable bus and helper events in order, with the access time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Read(u32, Size, (AccessKind, bool), u64),
    Write(u32, Size, u32, (AccessKind, bool), u64),
    Helper(HelperId, Vec<u64>, u64),
}

fn in_range(a: u32, n: u32, base: u32, size: u32) -> bool {
    a >= base && u64::from(a) + u64::from(n) <= u64::from(base) + u64::from(size)
}

/// One MMIO access with its time.
#[derive(Clone, Copy)]
pub(crate) struct MmioAccess {
    pub(crate) addr: u32,
    pub(crate) size: Size,
    pub(crate) kind: (AccessKind, bool),
    pub(crate) at: u64,
}

impl MmioAccess {
    fn of(a: Access, at: u64) -> Self {
        Self {
            addr: a.addr.get(),
            size: a.size,
            kind: (a.kind, a.unprivileged),
            at,
        }
    }
}

/// The MMIO page (sparse bytes over the initial pattern) and the event log. Accesses with address bits
/// 4..8 all set request an exit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Mmio {
    pub(crate) bytes: BTreeMap<u32, u8>,
    pub(crate) log: Vec<Event>,
}

impl Mmio {
    pub(crate) fn read(&mut self, acc: MmioAccess) -> Result<(u32, bool), u32> {
        let MmioAccess {
            addr: a,
            size,
            kind,
            at,
        } = acc;
        let n = bytes(size);
        if !in_range(a, n, MMIO, MMIO_SIZE) {
            return Err(a);
        }
        self.log.push(Event::Read(a, size, kind, at));
        let v = (0..n).fold(0u32, |acc, i| {
            let b = self
                .bytes
                .get(&(a + i))
                .copied()
                .unwrap_or(initial_byte(a + i));
            acc | u32::from(b) << (8 * i)
        });
        Ok((v, a & 0xF0 == 0xF0))
    }

    pub(crate) fn write(&mut self, acc: MmioAccess, v: u32) -> Result<bool, u32> {
        let MmioAccess {
            addr: a,
            size,
            kind,
            at,
        } = acc;
        let n = bytes(size);
        if !in_range(a, n, MMIO, MMIO_SIZE) {
            return Err(a);
        }
        self.log.push(Event::Write(a, size, v, kind, at));
        for i in 0..n {
            self.bytes.insert(a + i, v.to_le_bytes()[i as usize]);
        }
        Ok(a & 0xF0 == 0xF0)
    }

    /// Helper semantics: returns (result, new r0, exit request). Faults for `FAULTING_HELPER`.
    pub(crate) fn helper(
        &mut self,
        id: HelperId,
        args: &[u64],
        regs: &[u64],
        at: u64,
    ) -> Result<(u64, u64, bool), u32> {
        if id == FAULTING_HELPER {
            return Err(0xDEAD);
        }
        self.log.push(Event::Helper(id, args.to_vec(), at));
        let seed = args
            .iter()
            .chain(regs)
            .fold(u64::from(id.0), |acc, x| mix(acc ^ x));
        Ok((seed, seed & 0xFFFF_FFFF, id == EXIT_HELPER))
    }
}

/// The JIT's environment: the register block (boxed, like a core inside a machine), MMIO, helpers, address
/// resolution; blocks come from a front-end.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent switches of the test environment (relocation, address resolution, exit on translation, resume from Debug state)"
)]
pub(crate) struct TestEnv {
    pub(crate) layout: StateLayout,
    /// The register block. Every helper call (except [`DMA_HELPER`]) replaces it as a whole, by default
    /// with a new box (see `relocate`), so generated code must find it at its new address afterwards.
    pub(crate) core: Box<TestState>,
    /// Whether helpers move the register block to a new box (default) or overwrite it in place.
    pub(crate) relocate: bool,
    pub(crate) mmio: Mmio,
    pub(crate) frontend: Box<dyn Frontend>,
    /// Host-memory accesses the machine bits sent here, `(address, store)`: done through the lent memory,
    /// as a machine's memory would answer them.
    pub(crate) machine_seen: Vec<(u32, bool)>,
    /// The translation configuration (the entry state is the low byte of [`ENTRY_REG`]).
    pub(crate) config: u8,
    /// `(pc, entry state, configuration)` of every translation.
    pub(crate) translations: Vec<(u32, u8, u8)>,
    /// Where [`DMA_HELPER`] writes.
    pub(crate) dma_target: u32,
    /// Whether constant addresses are resolved by the memory map (default); otherwise every one goes through
    /// the page table ([`ConstTarget::Bus`]).
    pub(crate) resolve: bool,
    /// Whether a translation requests an exit (as a machine does when a fetch through it made an event due).
    pub(crate) exit_on_translate: bool,
    /// Whether the runs resume from Debug state ([`Env::resumed_from_debug`]).
    pub(crate) resumed: bool,
    /// The image mapping [`KIND_HELPER`] sets kinds of.
    pub(crate) image: Option<MappingId>,
}

pub(crate) trait Frontend: Send {
    fn translate(
        &mut self,
        mem: &GuestMemory,
        start: BlockStart<u8>,
        max_instrs: u32,
    ) -> Result<Translation, u32>;
}

/// A front-end that returns one prepared block for its entry PC and fetch-faults elsewhere.
pub(crate) struct OneBlock(pub Block);

impl Frontend for OneBlock {
    fn translate(
        &mut self,
        _: &GuestMemory,
        start: BlockStart<u8>,
        _: u32,
    ) -> Result<Translation, u32> {
        if start.pc == self.0.entry_pc() {
            Ok(Translation {
                block: self.0.clone(),
                len: 2,
                leaves_default: true,
            })
        } else {
            Err(start.pc)
        }
    }
}

impl Frontend for crate::toy::Toy {
    fn translate(
        &mut self,
        mem: &GuestMemory,
        start: BlockStart<u8>,
        max: u32,
    ) -> Result<Translation, u32> {
        Self::decode(mem, start.pc, start.entry, max)
    }
}

impl TestEnv {
    pub(crate) fn new(frontend: impl Frontend + 'static) -> Self {
        Self {
            layout: layout(),
            core: Box::default(),
            relocate: true,
            mmio: Mmio::default(),
            frontend: Box::new(frontend),
            machine_seen: Vec::new(),
            config: 0,
            translations: Vec::new(),
            dma_target: 0,
            resolve: true,
            exit_on_translate: false,
            resumed: false,
            image: None,
        }
    }

    pub(crate) fn reg(&self, r: u16) -> u64 {
        self.layout.read(&*self.core, RegId(r)).unwrap()
    }

    /// [`DMA_HELPER`]: writes `args[0]` to the DMA target, returns the word it replaced.
    fn dma(&self, args: &[u64], cx: &mut BusCx<'_>) -> u64 {
        let mut old = [0; 4];
        assert!(cx.memory().read(self.dma_target, &mut old));
        let word = u32::try_from(args[0]).unwrap();
        assert!(cx.write_memory(self.dma_target, &word.to_le_bytes()));
        u64::from(u32::from_le_bytes(old))
    }

    /// [`CONFIG_HELPER`]: a slow path changing the translation configuration to the argument's low byte
    /// ends the run, unless bit 8 is set (an environment breaking the contract).
    fn configure(&mut self, args: &[u64], cx: &mut BusCx<'_>) -> u64 {
        self.config = args[0].to_le_bytes()[0];
        if args[0] & 0x100 == 0 {
            cx.request_exit();
        }
        0
    }
}

impl Env for TestEnv {
    type Fault = u32;
    type State = TestState;
    type Config = u8;
    type Entry = u8;

    fn probe(&mut self, probe: EngineProbe<'_>) {
        testing::probe(probe);
    }

    fn registers(&mut self) -> &mut TestState {
        &mut self.core
    }

    fn config(&self) -> u8 {
        self.config
    }

    fn entry(&self) -> u8 {
        self.reg(ENTRY_REG.0).to_le_bytes()[0]
    }

    fn resumed_from_debug(&self) -> bool {
        self.resumed
    }

    fn translate(
        &mut self,
        cx: &mut BusCx<'_>,
        start: BlockStart<u8>,
        config: u8,
        max: u32,
    ) -> Result<Translation, u32> {
        self.translations.push((start.pc, start.entry, config));
        if self.exit_on_translate {
            cx.request_exit();
        }
        self.frontend.translate(cx.memory(), start, max)
    }

    fn read(&mut self, a: Access, cx: &mut BusCx<'_>) -> Result<u32, u32> {
        let (addr, n) = (a.addr.get(), bytes(a.size));
        let mut b = [0; 4];
        if cx.memory().read(addr, &mut b[..n as usize]) {
            self.machine_seen.push((addr, false));
            return Ok(u32::from_le_bytes(b));
        }
        let (v, exit) = self.mmio.read(MmioAccess::of(a, cx.at()))?;
        if exit {
            cx.request_exit();
        }
        Ok(v)
    }

    fn write(&mut self, a: Access, value: u32, cx: &mut BusCx<'_>) -> Result<(), u32> {
        let (addr, n) = (a.addr.get(), bytes(a.size));
        if in_range(addr, n, RAM, RAM_SIZE) {
            self.machine_seen.push((addr, true));
            assert!(cx.write_memory(addr, &value.to_le_bytes()[..n as usize]));
            return Ok(());
        }
        if self.mmio.write(MmioAccess::of(a, cx.at()), value)? {
            cx.request_exit();
        }
        Ok(())
    }

    fn helper(&mut self, id: HelperId, args: &[u64], cx: &mut BusCx<'_>) -> Result<u64, u32> {
        match id {
            DMA_HELPER => return Ok(self.dma(args, cx)),
            CONFIG_HELPER => return Ok(self.configure(args, cx)),
            PAGE_BITS_HELPER => {
                cx.set_page_bits(u32::try_from(args[0]).unwrap(), PageBits::SlowAccess);
                return Ok(0);
            }
            KIND_HELPER if self.image.is_some() => {
                let (slot, kind) = (
                    u16::try_from(args[0]).unwrap(),
                    u8::try_from(args[1]).unwrap(),
                );
                cx.set_word_kind(self.image.unwrap(), slot, kind);
                return Ok(0);
            }
            _ => {}
        }
        let regs = regs_of(&self.core);
        let (r, r0, exit) = self.mmio.helper(id, args, &regs, cx.at())?;
        let mut next = *self.core;
        self.layout.write(&mut next, RegId(0), r0);
        if self.relocate {
            // The new box is allocated while the old one still exists, so the address changes.
            drop(std::mem::replace(&mut self.core, Box::new(next)));
        } else {
            *self.core = next;
        }
        if exit {
            cx.request_exit();
        }
        Ok(r)
    }

    fn resolve(&self, a: Access, _store: bool) -> ConstTarget<u32> {
        let addr = a.addr.get();
        if !self.resolve {
            ConstTarget::Bus
        } else if in_range(addr, 1, RAM, RAM_SIZE) || in_range(addr, 1, ROM, ROM_SIZE) {
            ConstTarget::Memory
        } else if in_range(addr, 1, MMIO, MMIO_SIZE) {
            ConstTarget::Mmio
        } else if addr & 1 == 1 {
            // Exercise both: odd unmapped addresses are resolved, even ones use the generic path.
            ConstTarget::Unmapped(addr)
        } else {
            ConstTarget::Bus
        }
    }
}

/// A JIT with the test memory map, RAM and ROM filled with the initial pattern.
pub(crate) fn jit<C: Copy + Eq, E: Copy + Eq + Hash + Default>(
    config: EngineConfig,
) -> Engine<u32, C, E, TestState> {
    jit_with(config, testing::no_hooks(), |_| false)
}

/// [`jit`] with the code `hooks` and the exit targets `exit_targets`.
pub(crate) fn jit_with<C: Copy + Eq, E: Copy + Eq + Hash + Default>(
    config: EngineConfig,
    hooks: Arc<dyn CodeHooks>,
    exit_targets: fn(u32) -> bool,
) -> Engine<u32, C, E, TestState> {
    testing::reset();
    let mut jit = Engine::with_exit_targets(
        sim_types::LayoutOf::fit(layout()).unwrap(),
        config,
        hooks,
        exit_targets,
    );
    jit.add_region(RAM, RAM_SIZE, RegionKind::Ram).unwrap();
    jit.add_region(ROM, ROM_SIZE, RegionKind::Rom).unwrap();
    for (base, size) in [(RAM, RAM_SIZE), (ROM, ROM_SIZE)] {
        let data: Vec<u8> = (base..base + size).map(initial_byte).collect();
        assert!(jit.write_memory(base, &data));
    }
    jit
}

/// A JIT with the test memory map and a toy program at `base`, its environment, and code hooks that count chained
/// transitions.
pub(crate) struct Machine {
    pub(crate) jit: Engine<u32, u8, u8, TestState>,
    pub(crate) env: TestEnv,
    pub(crate) hooks: Arc<ChainCount>,
}

impl Machine {
    pub(crate) fn new(config: EngineConfig, base: u32, code: &[[u8; 4]]) -> Self {
        Self::with_exit_targets(config, base, code, |_| false)
    }

    /// [`Machine::new`] with the exit targets `exit_targets`.
    pub(crate) fn with_exit_targets(
        config: EngineConfig,
        base: u32,
        code: &[[u8; 4]],
        exit_targets: fn(u32) -> bool,
    ) -> Self {
        let hooks = ChainCount::new();
        let mut jit = jit_with(config, Arc::<ChainCount>::clone(&hooks), exit_targets);
        assert!(jit.write_memory(base, &crate::toy::program(code)));
        Self {
            jit,
            env: TestEnv::new(crate::toy::Toy),
            hooks,
        }
    }

    /// [`Machine::new`] with code hooks that add nothing: chained transitions are not counted.
    pub(crate) fn uncounted(config: EngineConfig, base: u32, code: &[[u8; 4]]) -> Self {
        let mut jit = jit_with(config, testing::no_hooks(), |_| false);
        assert!(jit.write_memory(base, &crate::toy::program(code)));
        Self {
            jit,
            env: TestEnv::new(crate::toy::Toy),
            hooks: ChainCount::new(),
        }
    }

    /// What this thread's runs counted since its engine was made, the chained transitions of its hooks included.
    pub(crate) fn stats(&self) -> Tally {
        self.hooks.tally()
    }

    pub(crate) fn run(&mut self, pc: u32, budget: i64) -> RunResult<u32> {
        self.jit.run(pc, &mut self.env, budget).unwrap()
    }

    pub(crate) fn step(&mut self, pc: u32) -> RunResult<u32> {
        self.jit.step(pc, &mut self.env).unwrap()
    }

    pub(crate) fn reg(&self, r: u16) -> u64 {
        self.env.reg(r)
    }

    pub(crate) fn set_reg(&mut self, r: RegId, v: u64) {
        self.env.layout.write(&mut *self.env.core, r, v);
    }
}

/// Seeded registers, masked to their types.
pub(crate) fn seeded_regs(seed: u64) -> Vec<u64> {
    REG_TYPES
        .iter()
        .zip(0u64..)
        .map(|(t, i)| mix(seed ^ i) & t.mask())
        .collect()
}

pub(crate) fn state_from(regs: &[u64]) -> TestState {
    let l = layout();
    let mut s = TestState::default();
    for (i, v) in (0u16..).zip(regs) {
        l.write(&mut s, RegId(i), *v);
    }
    s
}

pub(crate) fn regs_of(state: &TestState) -> Vec<u64> {
    let l = layout();
    (0..16).map(|i| l.read(state, RegId(i)).unwrap()).collect()
}

pub(crate) fn ram_of(mem: &GuestMemory) -> (Vec<u8>, Vec<u8>) {
    let mut ram = vec![0; RAM_SIZE as usize];
    let mut rom = vec![0; ROM_SIZE as usize];
    assert!(mem.read(RAM, &mut ram) && mem.read(ROM, &mut rom));
    (ram, rom)
}

/// The evaluator-side machine: same memory map, MMIO and helpers; counts cycles like the JIT.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RefState {
    pub(crate) regs: Vec<u64>,
    pub(crate) ram: Vec<u8>,
    pub(crate) rom: Vec<u8>,
    pub(crate) mmio: Mmio,
    pub(crate) cycles: u64,
    instr_start_cycles: u64,
    /// Index of the current instruction in the block, and of the first one that requested an exit.
    pub(crate) instr: Option<usize>,
    pub(crate) exit_at: Option<usize>,
}

impl RefState {
    pub(crate) fn new(regs: Vec<u64>) -> Self {
        Self {
            regs,
            ram: (RAM..RAM + RAM_SIZE).map(initial_byte).collect(),
            rom: (ROM..ROM + ROM_SIZE).map(initial_byte).collect(),
            mmio: Mmio::default(),
            cycles: 0,
            instr_start_cycles: 0,
            instr: None,
            exit_at: None,
        }
    }

    fn byte_mut(&mut self, a: u32, store: bool) -> Option<&mut u8> {
        if in_range(a, 1, RAM, RAM_SIZE) {
            Some(&mut self.ram[(a - RAM) as usize])
        } else if !store && in_range(a, 1, ROM, ROM_SIZE) {
            Some(&mut self.rom[(a - ROM) as usize])
        } else {
            None
        }
    }

    fn host_backed(&mut self, a: u32, n: u32, store: bool) -> bool {
        (0..n).all(|i| self.byte_mut(a.wrapping_add(i), store).is_some())
    }

    fn request_exit(&mut self, exit: bool) {
        if exit && self.exit_at.is_none() {
            self.exit_at = self.instr;
        }
    }
}

impl EvalState for RefState {
    type Fault = u32;

    fn instr_start(&mut self, _pc: u32, cycles: u16) {
        self.instr = Some(self.instr.map_or(0, |i| i + 1));
        self.instr_start_cycles = self.cycles;
        self.cycles += u64::from(cycles);
    }

    fn reg(&mut self, reg: RegId) -> u64 {
        self.regs[usize::from(reg.0)]
    }

    fn set_reg(&mut self, reg: RegId, value: u64) {
        self.regs[usize::from(reg.0)] = value;
    }

    fn load(&mut self, addr: Addr, size: Size, kind: (AccessKind, bool)) -> Result<u32, u32> {
        let (a, n) = (addr.get(), bytes(size));
        if self.host_backed(a, n, false) {
            return Ok((0..n).fold(0, |acc, i| {
                acc | u32::from(*self.byte_mut(a.wrapping_add(i), false).unwrap()) << (8 * i)
            }));
        }
        let acc = MmioAccess {
            addr: a,
            size,
            kind,
            at: self.instr_start_cycles,
        };
        let (v, exit) = self.mmio.read(acc)?;
        self.request_exit(exit);
        Ok(v)
    }

    fn store(
        &mut self,
        addr: Addr,
        size: Size,
        value: u32,
        kind: (AccessKind, bool),
    ) -> Result<(), u32> {
        let (a, n) = (addr.get(), bytes(size));
        if self.host_backed(a, n, true) {
            for i in 0..n {
                *self.byte_mut(a.wrapping_add(i), true).unwrap() = value.to_le_bytes()[i as usize];
            }
            return Ok(());
        }
        let acc = MmioAccess {
            addr: a,
            size,
            kind,
            at: self.instr_start_cycles,
        };
        let exit = self.mmio.write(acc, value)?;
        self.request_exit(exit);
        Ok(())
    }

    fn helper(&mut self, id: HelperId, args: &[u64]) -> Result<u64, u32> {
        let regs = self.regs.clone();
        let (r, r0, exit) = self.mmio.helper(id, args, &regs, self.instr_start_cycles)?;
        self.regs[0] = r0;
        self.request_exit(exit);
        Ok(r)
    }
}
