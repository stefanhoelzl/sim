//! Tests of the block code and the emitters that need the crate's own items: the flag liveness, read in the code a
//! block gets, and each emitter against its effects, read through the emitter's seam.

use dynasmrt::{DynasmApi as _, dynasm};
use sim::memory::{Bus, BusFault, Chip, Code, MapAccess, MemoryView, Shape, Target, Width};
use sim::time::Cycles1;
use sim::{
    AccessForm, AccessTable, BlockKey, BlockOut, Direction, HostReg, Layout, MapRange, MapReg,
    RoutineSlots, Translate,
};
use sim::{AccessKind, Align, Fault, FaultKind, Fetch};
use sim_model_bench::memory::{Flash, Ram};

use super::effects::Writes;
use super::{Colds, Effects, Emitter, Flags, Instance, Options, Site};
use crate::descriptions::DESCRIBED;
use crate::it::ItState;
use crate::unpredictable::undefined;
use crate::{Armv8m, Armv8mConfig, PriorityBits, Unpredictable};

mod carry;
mod encodings;
mod flag_words;
mod less_code;
mod quiet;
mod site;
mod stops;
mod verdicts;

const CODE: u32 = 0x0800_0000;
/// Where the test's block is written.
const BASE: usize = 0x10_0000;

/// The memories of a test's chip: the flash of `N` bytes that holds the code, the RAM, and a second RAM of `S` bytes,
/// which only a chip with a window for it reaches.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Memories<const N: u32 = SIZE, const S: u32 = 0> {
    pub(super) code: Flash<N>,
    pub(super) ram: Ram<SIZE>,
    pub(super) second: Ram<S>,
}

/// The bytes of the test chip's flash and of its RAM: every test's code, zero after it.
const SIZE: u32 = 0x1000;

/// The RAM `K` of a test chip's state: 0 the RAM, 1 the second RAM.
pub(super) trait RamOf<const K: usize> {
    /// The RAM's model.
    type Model: MemoryView;
    /// The RAM.
    fn ram_of(&mut self) -> &mut Self::Model;
}

impl<const N: u32, const S: u32> RamOf<0> for Memories<N, S> {
    type Model = Ram<SIZE>;
    fn ram_of(&mut self) -> &mut Ram<SIZE> {
        &mut self.ram
    }
}

impl<const N: u32, const S: u32> RamOf<1> for Memories<N, S> {
    type Model = Ram<S>;
    fn ram_of(&mut self) -> &mut Ram<S> {
        &mut self.second
    }
}

/// The flash of `N` bytes at [`CODE`]: the target of a chip whose state is `Memories<N, S>`.
pub(super) const fn flash<const N: u32, const S: u32>() -> Target<Memories<N, S>> {
    Target {
        base: CODE,
        shape: Shape::of::<Flash<N>>(),
        read: |m, view, access| sim::memory::read(&mut m.code, view, access),
        write: |m, view, access, value| sim::memory::write(&mut m.code, view, access, value),
    }
}

/// The RAM at `0x2000_0000`, [`SIZE`] bytes: the target of a chip whose state is `Memories<N, S>`.
pub(super) const fn ram<const N: u32, const S: u32>() -> Target<Memories<N, S>> {
    ram_at::<N, S, 0>(0x2000_0000)
}

/// The RAM `K` of `Memories<N, S>` ([`RamOf`]) at `base`: every RAM's target shares these functions, so that an access
/// to one covers them for all.
pub(super) const fn ram_at<const N: u32, const S: u32, const K: usize>(
    base: u32,
) -> Target<Memories<N, S>>
where
    Memories<N, S>: RamOf<K>,
{
    Target {
        base,
        shape: Shape::of::<<Memories<N, S> as RamOf<K>>::Model>(),
        read: |m, view, access| sim::memory::read(RamOf::<K>::ram_of(m), view, access),
        write: |m, view, access, value| {
            sim::memory::write(RamOf::<K>::ram_of(m), view, access, value)
        },
    }
}

/// The test chip: the flash at [`CODE`] and the RAM at `0x2000_0000`, [`SIZE`] bytes each.
const CHIP: &[Target<Memories>] = &[flash::<SIZE, 0>(), ram::<SIZE, 0>()];

impl Chip for Memories {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = CHIP;
}

/// The test chip with `code` and `ram` at the starts of its flash and its RAM, zero after them.
pub(super) fn chip(code: Vec<u8>, ram: Vec<u8>) -> Bus<Memories> {
    let mut bus = Bus::new(Memories {
        code: Flash,
        ram: Ram,
        second: Ram,
    });
    for (base, bytes) in [(CODE, code), (0x2000_0000, ram)] {
        assert!(bytes.len() <= SIZE as usize, "{} bytes", bytes.len());
        bus.view_mut(base)
            .expect("each window of the chip has a view")[..bytes.len()]
            .copy_from_slice(&bytes);
    }
    bus
}

/// The tests' `Fetch`: it fetches from `memory`, a bus, and records the address of each halfword it fetched, in place
/// of the engine's fetch, which marks them in a core. Its list holds a block of the cap without an allocation.
pub(crate) struct Recorder<'a> {
    memory: &'a dyn Code,
    /// The address of each fetch, in order.
    pub(crate) fetched: Vec<u32>,
}

impl<'a> Recorder<'a> {
    /// A recorder of `memory` that fetched nothing yet.
    pub(crate) fn new(memory: &'a dyn Code) -> Self {
        Self {
            memory,
            fetched: Vec::with_capacity(256),
        }
    }
}

impl Fetch for Recorder<'_> {
    fn fetch(&mut self, addr: u32, width: Width) -> Result<u32, Fault> {
        let word = self
            .memory
            .fetch(addr, width)
            .map_err(|BusFault { .. }| Fault {
                kind: FaultKind::Bus,
                addr,
                access: AccessKind::Fetch,
            })?;
        self.fetched.push(addr);
        Ok(word)
    }
}

/// The chip of a flash that holds `code` at its start, zero after it: the stop tests' samples (stops.rs).
pub(super) fn code_only(code: &[u8]) -> Bus<CodeOnly> {
    assert!(
        code.len() <= CODE_ONLY[0].shape.size() as usize,
        "{} bytes",
        code.len()
    );
    let mut bus = Bus::new(Memories {
        code: Flash,
        ram: Ram,
        second: Ram,
    });
    bus.view_mut(CODE).expect("the code window has a view")[..code.len()].copy_from_slice(code);
    bus
}

/// The code-only chip: a flash at [`CODE`], its window that of the longest sample.
const CODE_ONLY: &[Target<Memories<192>>] = &[flash::<192, 0>()];

/// The code-only chip's type.
pub(super) struct CodeOnly;

impl Chip for CodeOnly {
    type State = Memories<192>;
    const TARGETS: &'static [Target<Memories<192>>] = CODE_ONLY;
}

/// The samples' lengths in bytes: an instruction of one or two halfwords alone, with the instructions around it
/// (stops.rs `programs`, stops/native.rs, and the flag tests), or 48 times (stops/allocations.rs).
const LENGTHS: [u32; 8] = [2, 6, 8, 10, 12, 14, 96, 192];

/// Sorted and apart, checked at compile time; the code-only chip: one window, its base and size multiples of 4, each
/// sample's length even and no longer than the window, the sample at the flash's start.
#[test]
fn the_code_only_chip_is_one_window_of_even_ends() {
    assert_eq!(CODE_ONLY.len(), 1);
    assert_eq!(
        (CODE_ONLY[0].base % 4, CODE_ONLY[0].shape.size() % 4),
        (0, 0)
    );
    for size in LENGTHS {
        assert!(size <= CODE_ONLY[0].shape.size() && size % 2 == 0, "{size}");
        let soc = code_only(&vec![0xA5; size as usize]);
        let bytes = soc.view(CODE).expect("the code window has a view");
        assert_eq!(
            bytes.iter().take_while(|&&b| b == 0xA5).count(),
            size as usize
        );
    }
}

// The route of each access around the window's ends and the 16 MB boundaries (slow-path.md, "The route tests").
sim_test_support::test_routes!(each_access_takes_its_route_of_the_code_only_chip = CODE_ONLY);

/// Sorted and apart, checked at compile time; the test chip's ends are multiples of 4; each description's ranges are
/// its models' (`shape-is-the-model-s`).
#[test]
fn the_test_chip_s_description_is_sorted_and_its_ends_are_even() {
    assert!(CHIP[0].base + CHIP[0].shape.size() <= CHIP[1].base);
    let soc = chip(Vec::new(), Vec::new());
    let lengths = [CODE, 0x2000_0000].map(|base| {
        soc.view(base)
            .expect("each window of the chip has a view")
            .len()
    });
    for target in CHIP {
        assert_eq!((target.base % 4, target.shape.size() % 4), (0, 0));
    }
    assert_eq!(lengths.map(|n| n % 2), [0, 0]);
    assert_eq!(
        [CHIP[0].shape, CHIP[1].shape],
        [Shape::of::<Flash<SIZE>>(), Shape::of::<Ram<SIZE>>()]
    );
    assert_eq!(CODE_ONLY[0].shape, Shape::of::<Flash<192>>());
}

// The route of each access around the windows' ends and the 16 MB boundaries (slow-path.md, "The route tests").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = CHIP);

/// A layout of a context the test never runs: offsets and addresses that only have to be distinct.
fn layout() -> Layout {
    Layout {
        pc: 8,
        reason: 16,
        patch: 24,
        table: 64,
        table_mask: 0xFF,
        exit: BASE + 0x8000,
        access: AccessTable::new(core::array::from_fn(|k| BASE + 0x9000 + 0x100 * k)),
        changed_exit: 32,
        reads_change: false,
        word: 36,
        saved: vec![
            MapReg::RSI,
            MapReg::RDI,
            MapReg::R8,
            MapReg::R9,
            MapReg::R10,
            MapReg::R11,
        ],
        map: vec![RAM_MEMORY, FLASH_MEMORY],
        routines: Some(ROUTINES),
        region: REGION,
    }
}

/// The test layout's offset of the region's address, past 8 bits of displacement.
const REGION: i32 = 0x1_0000;

/// The test layout's offsets of the routines' addresses.
const ROUTINES: RoutineSlots = RoutineSlots {
    read: [0x1_0040, 0x1_0048, 0x1_0050],
    write: [0x1_0058, 0x1_0060, 0x1_0068],
};

/// The memories of the test layout, the context's words of each past 8 bits of displacement: a RAM, read-write, then a
/// flash, read-only.
const RAM_MEMORY: MapRange = MapRange {
    base: 0x2000_0000,
    len: 0x1_0000,
    access: MapAccess::ReadWrite,
    at: 0x100,
    read_limit: [0x1_0010, 0x1_0014, 0x1_0018],
    write_limit: [0x1_001C, 0x1_0020, 0x1_0024],
};
const FLASH_MEMORY: MapRange = MapRange {
    base: 0x0800_0000,
    len: 0x2_0000,
    access: MapAccess::Read,
    at: 0x1_0100,
    read_limit: [0x1_0028, 0x1_002C, 0x1_0030],
    write_limit: [0x1_0034, 0x1_0038, 0x1_003C],
};

fn isa() -> Armv8m {
    let priority_bits = PriorityBits::Four;
    Armv8m::new(
        Armv8mConfig {
            priority_bits,
            dsp: true,
        },
        |_| Cycles1::ONE,
    )
    .expect("a valid Armv8-M configuration")
}

/// The options the emitter tests write with: the DSP extension, BASEPRI's top four bits, the cases resolved by
/// `resolutions`.
const fn options(resolutions: crate::Resolutions) -> Options {
    Options {
        resolutions,
        dsp: true,
        basepri_mask: 0xF0,
    }
}

/// The code of the block at the start of `code`, in Thumb state outside an IT block.
fn block(code: &[u16]) -> Vec<u8> {
    let mut bytes: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    bytes.resize(0x1000, 0);
    let space = chip(bytes, Vec::new());
    let mut out = BlockOut::new(layout());
    let key = BlockKey {
        pc: CODE,
        word: 1 << 8,
    };
    isa()
        .translate(&mut Recorder::new(&space), key, &mut out)
        .expect("the block translates");
    out.finish().expect("the block's code assembles").collect()
}

/// A block written into a `BlockOut` that wrote another before, finished or not, then was cleared, has the bytes of
/// the block written into a fresh one. The first: `LDR r1, [r2]` (T1, §C2.4.78); `STR r1, [r3]` (T1, §C2.4.224);
/// `ITE EQ` (§C2.4.66); `MOVEQ r7, #1`; `MOVNE r7, #2` (T1, §C2.4.119); `BEQ` to the next (T1, §C2.4.19). The
/// second, at `CODE + 0x100`: `CMP r6, #1` (T1, §C2.4.40); `STMDB r0, {r0-r12, lr}` (T1, §C2.4.223); `LDR r1, [r2]`;
/// `B .` (T2).
#[test]
fn a_cleared_block_out_writes_the_bytes_of_a_fresh_one() {
    let mut bytes = vec![0; 0x1000];
    let first: [u16; 6] = [0x6811, 0x6019, 0xBF0C, 0x2701, 0x2702, 0xD0FF];
    let second: [u16; 5] = [0x2E01, 0xE900, 0x5FFF, 0x6811, 0xE7FE];
    for (at, code) in [(0, &first[..]), (0x100, &second[..])] {
        let code: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
        bytes[at..at + code.len()].copy_from_slice(&code);
    }
    let mut space = chip(bytes, Vec::new());
    let key = |pc| BlockKey { pc, word: 1 << 8 };
    let write_second = |space: &mut Bus<Memories>, out: &mut BlockOut| -> Vec<u8> {
        out.clear();
        isa()
            .translate(&mut Recorder::new(space), key(CODE + 0x100), out)
            .expect("the second block translates");
        out.finish()
            .expect("the second block's code assembles")
            .collect()
    };
    let fresh = write_second(&mut space, &mut BlockOut::new(layout()));
    let mut reused = BlockOut::new(layout());
    isa()
        .translate(&mut Recorder::new(&space), key(CODE), &mut reused)
        .expect("the first block translates");
    assert_ne!(
        reused
            .finish()
            .expect("the first block's code assembles")
            .collect::<Vec<u8>>(),
        fresh
    );
    assert_eq!(write_second(&mut space, &mut reused), fresh);
    isa()
        .translate(&mut Recorder::new(&space), key(CODE), &mut reused)
        .expect("the first block translates again");
    assert_eq!(write_second(&mut space, &mut reused), fresh);
}

/// The cold paths `instance` writes.
fn cold_paths(instance: &Instance) -> usize {
    let (mut out, mut cold) = (BlockOut::new(layout()), super::Colds::new());
    let key = BlockKey {
        pc: CODE,
        word: 1 << 8,
    };
    let mut x = Emitter::new(&mut out, &mut cold, key, options(undefined));
    x.instruction(
        instance.word(),
        instance.emit(),
        &instance.effects(),
        &Site::default(),
    );
    x.cold.len()
}

/// Each instance of `encoding` writes at most `COLDS_PER_INSTRUCTION` cold paths, the bound of a block's cold list.
fn check_cold_paths(encoding: &str) {
    for (name, instance) in instances_of(encoding) {
        assert!(
            cold_paths(&instance) <= super::COLDS_PER_INSTRUCTION,
            "{name}"
        );
    }
}

/// A load of the pc, `LDM.W r0, {r0-r12, pc}` (T2, §C2.4.75), writes the bound of cold paths, one per access of its
/// 14 registers, the most a load names, which no instance passes (each encoding's test).
#[test]
fn a_load_of_the_pc_writes_the_bound_of_cold_paths() {
    let Ok(ldm) = super::decode(0xE890, 0x9FFF) else {
        panic!("LDM.W r0, {{r0-r12, pc}} decodes");
    };
    assert_eq!(cold_paths(&ldm), super::COLDS_PER_INSTRUCTION);
}

/// Whether `needle` occurs in `code`.
fn holds(code: &[u8], needle: &[u8]) -> bool {
    code.windows(needle.len()).any(|w| w == needle)
}

/// `lea esi, [rsi + 1]` and `add esi, 1`: R0 plus 1 into R0, which the map keeps in esi; the displacement and the
/// immediate of 8 bits, since they fit, and no REX prefix, which no register needs.
fn lea_and_add() -> (Vec<u8>, Vec<u8>) {
    (lea(R0, R0, 1), op_imm8(0x83, 0, R0, 1))
}

#[test]
fn adds_whose_flags_die_unread_becomes_lea() {
    // ADDS r0, r0, #1 (T1, §C2.4.5); CMP r1, #0 (T1, §C2.4.40) writes every flag before any read; B . (T2).
    let code = block(&[0x1C40, 0x2900, 0xE7FE]);
    let (lea, add) = lea_and_add();
    assert!(holds(&code, &lea), "{code:02x?}");
    assert!(!holds(&code, &add), "{code:02x?}");
}

#[test]
fn adds_whose_flags_live_out_of_the_block_writes_them() {
    // ADDS r0, r0, #1; B .: the flags are stored at the block's end.
    let code = block(&[0x1C40, 0xE7FE]);
    let (lea, add) = lea_and_add();
    assert!(holds(&code, &add), "{code:02x?}");
    assert!(!holds(&code, &lea), "{code:02x?}");
}

/// The `k`th sample of the words of a pattern: its fixed bits, the rest from a multiplicative hash of `k`.
fn sample(mask: u32, value: u32, bits: u8, k: u32) -> u32 {
    let random = k.wrapping_mul(0x9E37_79B9).rotate_left(k % 32) ^ k;
    let word = random & !mask | value;
    if bits == 16 { word & 0xFFFF } else { word }
}

/// Each encoding of the descriptions with its name, as `ADD (immediate) T3`, and the instances of every `step`th of 256
/// pattern, each with its word.
fn encodings(step: usize) -> impl Iterator<Item = (String, impl Iterator<Item = (u32, Instance)>)> {
    DESCRIBED.iter().flat_map(move |(entry, lowerings)| {
        entry
            .encodings()
            .iter()
            .zip(*lowerings)
            .map(move |(encoding, lower)| {
                let p = encoding.pattern();
                let words = (0..256)
                    .step_by(step)
                    .map(move |k| sample(p.mask(), p.value(), p.bits(), k));
                let decoded = words.filter_map(|w| lower(w).ok().map(|i| (w, i)));
                (format!("{} {}", entry.name(), encoding.name()), decoded)
            })
    })
}

/// Every instance of every encoding, from every `step`th of 256 samples of each pattern, without its name: what the
/// tests across the instances read.
fn instances(step: usize) -> impl Iterator<Item = Instance> {
    encodings(step).flat_map(|(_, decoded)| decoded.map(|(_, i)| i))
}

/// The instances of the encoding named `encoding`, as `ADD (immediate) T3`, from 256 samples of its pattern, each with
/// its name.
fn instances_of(encoding: &str) -> Vec<(String, Instance)> {
    encodings(1)
        .filter(|(name, _)| name == encoding)
        .flat_map(|(name, decoded)| decoded.map(move |(w, i)| (format!("{name} {w:#010x}"), i)))
        .collect()
}

/// What `instance`'s emitter did and the block's code, written at the block's start with ITSTATE `itstate`, in
/// `layout`, with `live` flags read after it.
fn emit_at(instance: &Instance, live: Flags, itstate: u8, layout: Layout) -> (Effects, Vec<u8>) {
    let key = BlockKey {
        pc: CODE,
        word: u32::from(itstate) | 1 << 8,
    };
    let mut out = BlockOut::new(layout);
    let mut cold = Colds::new();
    let mut x = Emitter::new(&mut out, &mut cold, key, options(undefined));
    let site = Site {
        pc: CODE,
        next: CODE + 4,
        live,
        cycles: 0,
        cost: 1,
        refill: 2,
        exception: 3,
    };
    x.instruction(instance.word(), instance.emit(), &instance.effects(), &site);
    x.end(CODE + 4, 1);
    let did = x.observed();
    (
        did,
        x.into_out()
            .finish()
            .expect("the instruction's code assembles")
            .collect(),
    )
}

/// What `instance`'s emitter did, written outside an IT block at the block's start with `live` flags read after it.
fn emitted(instance: &Instance, live: Flags) -> Effects {
    emit_at(instance, live, 0, layout()).0
}

/// The flags `effects` writes outside an IT block.
fn written(effects: Effects) -> Flags {
    if effects.writes.1 == Writes::Never {
        Flags::NONE
    } else {
        effects.writes.0
    }
}

/// The emitter of each instance of `encoding`, written outside an IT block with every flag live after it, does what its
/// effects say: the flags it reads and writes, a memory access, a write of memory, which is one, and after which the block
/// tests whether a store changed translated code (specs/planned/memory-access/code-in-ram.md), a write of the pc, a write
/// of ITSTATE.
fn check_effects(encoding: &str) {
    for (name, instance) in instances_of(encoding) {
        let (said, did) = (instance.effects(), emitted(&instance, Flags::ALL));
        assert_eq!(did.reads, said.reads, "{name}: the flags read");
        assert_eq!(did.writes.0, written(said), "{name}: the flags written");
        assert_eq!(did.memory, said.memory, "{name}: a memory access");
        let writes = said.writes_memory;
        assert_eq!(did.writes_memory, writes, "{name}: a write of memory");
        let accesses = !writes || said.memory;
        assert!(accesses, "{name}: a write that isn't an access");
        assert_eq!(did.writes_pc, said.writes_pc, "{name}: a write of the pc");
        assert_eq!(did.sets_itstate, said.sets_itstate, "{name}: ITSTATE");
    }
}

/// Across all instances each effect an emitter is checked against (each encoding's test) happens: a read and a write
/// of the flags, a memory access, a write of memory, a write of the pc, a write of ITSTATE.
#[test]
fn across_the_instances_each_effect_happens() {
    let mut seen = [false; 6];
    for instance in instances(1) {
        let said = instance.effects();
        let happened = [
            said.reads != Flags::NONE,
            written(said) != Flags::NONE,
            said.memory,
            said.writes_memory,
            said.writes_pc,
            said.sets_itstate.is_some(),
        ];
        for (s, h) in seen.iter_mut().zip(happened) {
            *s |= h;
        }
    }
    assert_eq!(seen, [true; 6]);
}

/// The case of the instance at `name` in an IT block whatever else it does: IT, MOV without a shift (MOV T2 with
/// op and imm5 0), B T1 and T3, CBZ and CBNZ, CPS; and inside but the last, every write of the pc (DDI0553 rB.z §C2.4).
fn misplaced(name: &str, effects: Effects, last: bool) -> Option<Unpredictable> {
    let word =
        u32::from_str_radix(name.rsplit("0x").next().unwrap_or_default(), 16).unwrap_or_default();
    if name.starts_with("IT ") {
        Some(Unpredictable::NestedIt)
    } else if name.starts_with("MOV (register) T2") && word & 0x1FC0 == 0 {
        Some(Unpredictable::UnshiftedMovInItBlock)
    } else if name.starts_with("B T1") || name.starts_with("B T3") {
        Some(Unpredictable::ConditionalBranchInItBlock)
    } else if name.starts_with("CBNZ, CBZ ") {
        Some(Unpredictable::CompareBranchInItBlock)
    } else if name.starts_with("CPS ") {
        Some(Unpredictable::CpsInItBlock)
    } else if ["CSDB ", "SSBB ", "PSSBB "]
        .iter()
        .any(|n| name.starts_with(n))
    {
        Some(Unpredictable::BarrierInItBlock)
    } else {
        (!last && effects.writes_pc).then_some(Unpredictable::PcWriteInItBlock)
    }
}

/// Encodings whose UNPREDICTABLE case the core model resolves, with the case: writeback of the transfer register
/// [DDI0553 rB.z §C2.4.78 p.668, §C2.4.224 p.912], a list of no register [DDI0553 rB.z §C2.4.76 p.660, §C2.4.223
/// p.908], a 32-bit list of one register, and writeback of a listed base [DDI0553 rB.z §C2.4.76 p.660, §C2.4.223
/// p.908].
const RESOLVED: [([u16; 2], Unpredictable); 11] = [
    ([0xF851, 0x1F04], Unpredictable::BaseIsTransfer), // LDR (immediate) T4 of r1 with writeback of r1
    ([0xF841, 0x1F04], Unpredictable::BaseIsTransfer), // STR (immediate) T4 of r1 with writeback of r1
    ([0xC900, 0], Unpredictable::EmptyList),           // LDM T1 of no register
    ([0xBC00, 0], Unpredictable::EmptyList),           // POP of no register
    ([0xB400, 0], Unpredictable::EmptyList),           // PUSH of no register
    ([0xE8B1, 0x0006], Unpredictable::BaseInList),     // LDM T2 of r1, r2 from r1 with writeback
    ([0xE921, 0x0006], Unpredictable::BaseInList),     // STMDB T1 of r1, r2 to r1 with writeback
    ([0xE891, 0x0002], Unpredictable::OneRegister),    // LDM T2 of r1
    ([0xE901, 0x0002], Unpredictable::OneRegister),    // STMDB T1 of r1
    ([0xE891, 0x0000], Unpredictable::EmptyList),      // LDM T2 of no register
    ([0xE8A1, 0x0000], Unpredictable::EmptyList),      // STM T2 of no register
];

/// The encodings of `RESOLVED` decode to an instance that names their case.
#[test]
fn an_encoding_the_core_model_resolves_decodes_with_its_case() {
    for (halfwords, case) in RESOLVED {
        let Ok(instance) = super::decode(halfwords[0], halfwords[1]) else {
            panic!("{halfwords:x?} decodes");
        };
        assert_eq!(instance.effects().case, Some(case), "{halfwords:x?}");
    }
}

/// `LDR.W pc, [r0]` (T3, §C2.4.78) tests its address in rcx, `test ecx, 3`, unless the core executes a load of
/// the pc from an unaligned address; a NOP leaves to the next instruction, a raise writes UNDEFINSTR.
#[test]
fn a_load_of_the_pc_tests_its_alignment_unless_the_core_executes_it() {
    let Ok(load) = super::decode(0xF8D0, 0xF000) else {
        panic!("LDR.W pc, [r0] decodes");
    };
    let mut test = dynasmrt::VecAssembler::<dynasmrt::x64::X64Relocation>::new(0);
    let address = HostReg::Rcx.id();
    dynasm!(test ; .arch x64 ; test Rd(address), 3);
    let test = test.finalize().expect("the test instruction assembles");
    let written = |resolutions: crate::Resolutions| {
        let key = BlockKey {
            pc: CODE,
            word: 1 << 8,
        };
        let mut out = BlockOut::new(layout());
        let mut cold = Colds::new();
        let mut x = Emitter::new(&mut out, &mut cold, key, options(resolutions));
        x.instruction(load.word(), load.emit(), &load.effects(), &Site::default());
        x.into_out()
            .finish()
            .expect("the load's code assembles")
            .collect::<Vec<u8>>()
    };
    let (nop, raise) = (written(|_| crate::Resolution::Nop), written(undefined));
    let executed = written(|_| crate::Resolution::Execute);
    assert!(holds(&nop, &test) && holds(&raise, &test), "{nop:02x?}");
    assert!(!holds(&executed, &test), "{executed:02x?}");
    assert_ne!(nop, raise);
}

/// The encodings of `RESOLVED`, each with its name.
fn resolved() -> impl Iterator<Item = (String, Instance)> {
    RESOLVED.iter().filter_map(|&([hw1, hw2], _)| {
        let name = format!("resolved {:#010x}", u32::from(hw1) << 16 | u32::from(hw2));
        super::decode(hw1, hw2)
            .ok()
            .map(|instance| (name, instance))
    })
}

/// Outside an IT block `instance` has only its encoding's UNPREDICTABLE case; inside one, at ITT EQ's first instruction
/// (ITSTATE 0x04) and its last (0x08), the case of its place exactly where it is misplaced: the cases of the two places.
fn cases_of_its_places(name: &str, instance: &Instance) -> [Option<Unpredictable>; 2] {
    let effects = instance.effects();
    assert_eq!(
        super::case(&effects, ItState::new(0)),
        effects.case,
        "{name}"
    );
    [(0x04, false), (0x08, true)].map(|(itstate, last)| {
        let expected = misplaced(name, effects, last).or(effects.case);
        let case = super::case(&effects, ItState::new(itstate));
        assert_eq!(case, expected, "{name} at ITSTATE {itstate:#04x}");
        case
    })
}

/// A misplaced instance of `encoding` in an IT block has the case of its place.
fn check_cases_in_an_it_block(encoding: &str) {
    for (name, instance) in instances_of(encoding) {
        cases_of_its_places(&name, &instance);
    }
}

/// A misplaced instruction of `RESOLVED` in an IT block has the case of its place; across them and all instances (each
/// encoding's test checks its own), every case an instance can have happens: `Encoding` has none, and
/// `UnalignedPcLoad` is known only at run time.
#[test]
fn a_misplaced_instruction_in_an_it_block_has_the_case_of_its_place() {
    let mut seen = Vec::new();
    let resolved = resolved().map(|(name, instance)| cases_of_its_places(&name, &instance));
    let all = instances(1).map(|instance| {
        let effects = instance.effects();
        [0x04, 0x08].map(|itstate| super::case(&effects, ItState::new(itstate)))
    });
    for case in resolved.chain(all).flatten().flatten() {
        if !seen.contains(&case) {
            seen.push(case);
        }
    }
    // Hw-oracle feature 4 added ten that instances have in an IT block, which the board's results resolve: LowCompare,
    // SecondRm, WideBitfield, ReversedBitfield, StatusOverlap, Preload, ReservedSpecialRegister, MsrMask, LoadPcAndLr,
    // BranchSpPc (ReservedItCondition and CpsNoMask are NestedIt and CpsInItBlock there).
    assert_eq!(seen.len(), 22, "{seen:?}");
}

/// With no flag read after it, the emitter of no instance of `encoding` writes a flag.
fn check_no_flag_nothing_reads(encoding: &str) {
    for (name, instance) in instances_of(encoding) {
        assert_eq!(
            emitted(&instance, Flags::NONE).writes.0,
            Flags::NONE,
            "{name}"
        );
    }
}

/// An emitter at the start of a block outside an IT block, every flag live, writing into `out` and `cold`.
fn emitter_in<'o>(out: &'o mut BlockOut, cold: &'o mut Colds) -> Emitter<'o> {
    let key = BlockKey {
        pc: CODE,
        word: 1 << 8,
    };
    let mut x = Emitter::new(out, cold, key, options(undefined));
    let site = Site {
        pc: CODE,
        live: Flags::ALL,
        ..Site::default()
    };
    x.begin(&site);
    x
}

/// AL has no test: its body runs unconditionally, with no jump around it.
#[test]
fn a_condition_of_al_runs_its_body() {
    let mut out = BlockOut::new(layout());
    let mut cold = Colds::new();
    let mut x = emitter_in(&mut out, &mut cold);
    let mut ran = false;
    x.if_condition(crate::it::Cond::AL, |_| ran = true);
    assert!(ran);
}

/// A store whose address is in rdx and whose value is in rax swaps them into the registers of the call, the address
/// in eax and the value in edx, then calls the engine's access.
#[test]
fn a_store_of_rax_at_rdx_swaps_them() {
    let mut out = BlockOut::new(layout());
    let mut cold = Colds::new();
    let mut x = emitter_in(&mut out, &mut cold);
    let (rax, _, rdx) = (x.scratch(), x.scratch(), x.scratch());
    x.store(sim::memory::Width::W32, sim::Align::Any, rdx, rax);
    let code: Vec<u8> = x
        .into_out()
        .finish()
        .expect("the store's code assembles")
        .collect();
    let swap = x64(|a| dynasm!(a ; .arch x64 ; xchg eax, edx));
    assert_access(&code, &[swap], false, 4);
}

/// `ConditionHolds` by its table [DDI0553 rB.z §E2.1.56 p.1945], each test where it holds and where it fails.
#[test]
fn each_test_holds_as_the_pseudocode_says() {
    use super::flags::holds;
    use crate::it::Test;
    let (t, f) = (true, false);
    for (test, yes, no) in [
        (Test::Eq, [f, t, f, f], [t, f, t, t]),
        (Test::Cs, [f, f, t, f], [t, t, f, t]),
        (Test::Mi, [t, f, f, f], [f, t, t, t]),
        (Test::Vs, [f, f, f, t], [t, t, t, f]),
        (Test::Hi, [f, f, t, f], [f, t, t, f]),
        (Test::Ge, [t, f, f, t], [t, f, f, f]),
        (Test::Gt, [f, f, f, f], [f, t, f, f]),
    ] {
        assert!(holds(test, yes) && !holds(test, no), "{test:?}");
    }
}

// ---- the address of an access, computed without a dead copy of the base ----

/// The assembler the expected bytes are written with.
type X64 = dynasmrt::VecAssembler<dynasmrt::x64::X64Relocation>;

const RAX: HostReg = HostReg::Rax;
const RCX: HostReg = HostReg::Rcx;
const RDX: HostReg = HostReg::Rdx;
/// R0, R1, R2, and SP in the register map.
const R0: HostReg = HostReg::Rsi;
const R1: HostReg = HostReg::Rdi;
const R2: HostReg = HostReg::R8;
const SP: HostReg = HostReg::R12;

/// The bytes `write` assembles, with the operands dynamic as an emitter writes them.
fn x64(write: impl FnOnce(&mut X64)) -> Vec<u8> {
    let mut a = X64::new(0);
    write(&mut a);
    a.finalize().expect("the expected bytes assemble")
}

/// The REX prefix of a 32-bit instruction whose `ModRM` reg is `reg`, whose SIB index is `index`, and whose r/m or SIB
/// base is `base`: 0100 0RXB, R, X, and B bit 3 of their numbers, and none where all three are 0 (Intel SDM 325462-093
/// vol. 2A §2.2.1, p.2-8).
fn rex(reg: HostReg, index: Option<HostReg>, base: HostReg) -> Vec<u8> {
    let bits = (reg.id() >> 3) << 2 | index.map_or(0, |i| i.id() >> 3) << 1 | base.id() >> 3;
    if bits == 0 { vec![] } else { vec![0x40 | bits] }
}

/// The low 3 bits of `r`'s number, which `ModRM` and SIB carry.
fn low(r: HostReg) -> u8 {
    r.id() & 7
}

/// `lea d, [b + offset]`: 8D /r; `ModRM` mod 00 for no displacement but on rbp and r13, whose mod 00 is a 32-bit
/// displacement without a base, else mod 01 and 8 bits; a SIB 24 (no index) only on rsp and r12, whose r/m 100 is a SIB
/// (vol. 2A, LEA p.3-547, table 2-2 p.2-6, table 2-5 p.2-10).
fn lea(d: HostReg, b: HostReg, offset: i8) -> Vec<u8> {
    let mode = u8::from(offset != 0 || low(b) == 5);
    let mut code = rex(d, None, b);
    code.extend([0x8D, mode << 6 | low(d) << 3 | low(b)]);
    if low(b) == 4 {
        code.push(0x24);
    }
    if mode == 1 {
        code.push(offset.cast_unsigned());
    }
    code
}

/// `lea d, [b + i * scale]`, `scale` 1 or 2: 8D /r, `ModRM` r/m 100 and a SIB of scale 00 or 01, index `i`, base `b`;
/// mod 00, but mod 01 and a displacement of 0 on rbp and r13 (table 2-2, table 2-3 p.2-7, table 2-5).
fn lea_index(d: HostReg, b: HostReg, i: HostReg, scale: u8) -> Vec<u8> {
    let mode = u8::from(low(b) == 5);
    let mut code = rex(d, Some(i), b);
    code.extend([
        0x8D,
        mode << 6 | low(d) << 3 | 4,
        (scale >> 1) << 6 | low(i) << 3 | low(b),
    ]);
    if mode == 1 {
        code.push(0);
    }
    code
}

/// `mov d, s`: 89 /r, `ModRM` 11 s d (vol. 2B, MOV p.4-28).
fn mov(d: HostReg, s: HostReg) -> Vec<u8> {
    [rex(s, None, d), vec![0x89, 0xC0 | low(s) << 3 | low(d)]].concat()
}

/// `op r, n` of 32 bits by an immediate that fits 8 bits: 83 /digit ib, `ModRM` 11 digit r (`add` 0, `sub` 5); and the
/// shifts' C1 /digit ib (`shl` 4, `shr` 5, `sar` 7) (vol. 2A, ADD p.3-14; vol. 2B, SUB p.4-685, SAL/SAR/SHL/SHR p.4-603).
fn op_imm8(opcode: u8, digit: u8, r: HostReg, n: i8) -> Vec<u8> {
    [
        rex(RAX, None, r),
        vec![opcode, 0xC0 | digit << 3 | low(r), n.cast_unsigned()],
    ]
    .concat()
}

/// `mov d, imm`.
fn mov_imm(d: HostReg, imm: u32) -> Vec<u8> {
    let imm = imm.cast_signed();
    x64(|a| dynasm!(a ; .arch x64 ; mov Rd(d.id()), imm))
}

/// `mov d, [r14 + at]`: R`n`, 8 to 12, from its state word.
fn mov_field(d: HostReg, n: u32) -> Vec<u8> {
    let at = super::reg_field(n);
    x64(|a| dynasm!(a ; .arch x64 ; mov Rd(d.id()), DWORD [BYTE r14 + at]))
}

/// The code of the instruction `hw1:hw2` (`hw2` 0 for a 16-bit one) alone at the block's start, outside an IT
/// block.
fn access_code(hw1: u16, hw2: u16) -> Vec<u8> {
    let Ok(instance) = super::decode(hw1, hw2) else {
        panic!("{hw1:04x} {hw2:04x} decodes");
    };
    emit_at(&instance, Flags::NONE, 0, layout()).1
}

/// Asserts that `code` starts with `head`, which leaves the address in eax, then, past the access's inline test of the
/// memories and in its cold path, the call of the engine's access: a store's value moved from edx into ecx, the
/// layout's saved registers pushed, the address moved into esi, into edx the access word, its constant: the
/// block's max less the cycles before the instruction, 0 at its site, the max `BlockCycles::MAX` of a block the test
/// doesn't begin; the context's base into rdi and the budget into r8; and into rax the address of the form of an access
/// `bytes` wide, natural alignment if `aligned`, a write where the value moved.
fn assert_access(code: &[u8], head: &[Vec<u8>], aligned: bool, bytes: u32) {
    let head = head.concat();
    assert_eq!(code.get(..head.len()), Some(&head[..]), "{code:02x?}");
    let mut saved: Vec<u8> = layout()
        .saved
        .iter()
        .flat_map(|r| x64(|a| dynasm!(a ; .arch x64 ; push Rq(r.host().id()))))
        .collect();
    saved.extend(x64(|a| dynasm!(a ; .arch x64 ; mov esi, eax)));
    let Some(call) = code[head.len()..]
        .windows(saved.len())
        .position(|w| w == saved)
        .map(|k| head.len() + k)
    else {
        panic!("the access's call follows its head: {code:02x?}");
    };
    let value = x64(|a| dynasm!(a ; .arch x64 ; mov ecx, edx));
    let write = code.get(call.saturating_sub(value.len())..call) == Some(&value[..]);
    let mut at = call + saved.len();
    // `mov edx, imm32`: BA and the word, little-endian.
    assert_eq!(code.get(at), Some(&0xBA), "{code:02x?}");
    let word = code
        .get(at + 1..at + 5)
        .and_then(|w| <[u8; 4]>::try_from(w).ok())
        .map(u32::from_le_bytes);
    assert_eq!(word, Some(sim::BlockCycles::MAX.get()), "{code:02x?}");
    // `lea rdi, [rsp + disp8]`, 5 bytes, and `mov r8, r15`, 3 bytes.
    at += 5 + 5 + 3;
    let width = [Width::W8, Width::W16, Width::W32][bytes.ilog2() as usize];
    let direction = if write {
        Direction::Write
    } else {
        Direction::Read
    };
    let align = if aligned { Align::Natural } else { Align::Any };
    let address = layout()
        .access
        .address(AccessForm::new(width, direction, align));
    // `mov rax, imm64`: 48 B8 and the address, little-endian.
    let load = [&[0x48, 0xB8][..], &(address as u64).to_le_bytes()].concat();
    assert_eq!(
        code.get(at..at + load.len()),
        Some(&load[..]),
        "{code:02x?}"
    );
}

/// Asserts that `code` writes `b + offset` back into the base's register `b` through `d`, `lea d, [b + offset]`
/// then `mov b, d`, with no copy `mov d, b` before the `lea`.
fn assert_writeback(code: &[u8], d: HostReg, b: HostReg, offset: i8) {
    let (lea, write, copy) = (lea(d, b, offset), mov(b, d), mov(d, b));
    assert!(holds(code, &[&lea[..], &write[..]].concat()), "{code:02x?}");
    assert!(!holds(code, &[copy, lea].concat()), "{code:02x?}");
}

/// `LDR r0, [r1, #4]` (T1, §C2.4.78): the address straight into eax.
#[test]
fn a_load_with_an_offset_computes_its_address_in_eax() {
    let code = access_code(0x6848, 0);
    assert_access(&code, &[lea(RAX, R1, 4)], false, 4);
}

/// `STR r0, [r1, #4]` (T1, §C2.4.224): the address straight into eax, the value into edx.
#[test]
fn a_store_with_an_offset_computes_its_address_in_eax() {
    let code = access_code(0x6048, 0);
    assert_access(&code, &[lea(RAX, R1, 4), mov(RDX, R0)], false, 4);
}

/// `LDR r0, [r1, #4]!` (T4): the address in eax, the writeback in ecx, eax holding the loaded value.
#[test]
fn a_pre_indexed_load_computes_its_address_and_its_writeback_without_a_copy() {
    let code = access_code(0xF851, 0x0F04);
    assert_access(&code, &[lea(RAX, R1, 4)], false, 4);
    assert_writeback(&code, RCX, R1, 4);
}

/// `STR r0, [r1, #4]!` (T4): the address in eax, the writeback in eax after the store.
#[test]
fn a_pre_indexed_store_computes_its_address_and_its_writeback_without_a_copy() {
    let code = access_code(0xF841, 0x0F04);
    assert_access(&code, &[lea(RAX, R1, 4), mov(RDX, R0)], false, 4);
    assert_writeback(&code, RAX, R1, 4);
}

/// `LDR r0, [r1], #4` (T4): the base the address, the writeback in ecx.
#[test]
fn a_post_indexed_load_computes_its_writeback_without_a_copy() {
    let code = access_code(0xF851, 0x0B04);
    assert_access(&code, &[mov(RAX, R1)], false, 4);
    assert_writeback(&code, RCX, R1, 4);
}

/// `STR r0, [r1], #4` (T4): the base the address, the writeback in eax after the store.
#[test]
fn a_post_indexed_store_computes_its_writeback_without_a_copy() {
    let code = access_code(0xF841, 0x0B04);
    assert_access(&code, &[mov(RAX, R1), mov(RDX, R0)], false, 4);
    assert_writeback(&code, RAX, R1, 4);
}

/// `LDR r0, [r1, r2]` and `STR r0, [r1, r2]` (T1): the sum straight into eax.
#[test]
fn the_register_forms_compute_their_address_in_eax() {
    let load = access_code(0x5888, 0);
    assert_access(&load, &[lea_index(RAX, R1, R2, 1)], false, 4);
    let store = access_code(0x5088, 0);
    assert_access(&store, &[lea_index(RAX, R1, R2, 1), mov(RDX, R0)], false, 4);
}

/// `LDR r0, [pc, #4]` (T1, §C2.4.79): the address a constant, `Align(PC, 4) + 4`.
#[test]
fn the_literal_form_moves_its_address_into_eax() {
    let code = access_code(0x4801, 0);
    assert_access(&code, &[mov_imm(RAX, ((CODE + 4) & !3) + 4)], false, 4);
}

/// `LDRD r0, r1, [r2, #8]!` (T1, §C2.4.85): the stage, the first address in eax, the writeback in eax after the
/// staged loads.
#[test]
fn a_load_dual_with_writeback_computes_it_without_a_copy() {
    let code = access_code(0xE9F2, 0x0102);
    let stage = -64_i8;
    let stage = x64(|a| dynasm!(a ; .arch x64 ; lea rsp, [BYTE rsp + stage]));
    assert_access(&code, &[stage, lea(RAX, R2, 8)], true, 4);
    assert_writeback(&code, RAX, R2, 8);
}

/// `STRD r0, r1, [r2, #8]!` (T1, §C2.4.227): each address in eax, the writeback in eax after the stores.
#[test]
fn a_store_dual_with_writeback_computes_its_addresses_without_a_copy() {
    let code = access_code(0xE9E2, 0x0102);
    assert_access(&code, &[lea(RAX, R2, 8), mov(RDX, R0)], true, 4);
    assert_writeback(&code, RAX, R2, 8);
    let second = [lea(RAX, R2, 8), lea(RAX, RAX, 4), mov(RDX, R1)].concat();
    assert!(holds(&code, &second), "{code:02x?}");
}

/// `LDREX r0, [r1, #4]` (T1, §C2.4.87): the address straight into eax, its form of natural alignment.
#[test]
fn an_exclusive_load_with_an_offset_computes_its_address_in_eax() {
    let code = access_code(0xE851, 0x0F01);
    assert_access(&code, &[lea(RAX, R1, 4)], true, 4);
}

/// `STREX r2, r0, [r1, #4]` (T1, §C2.4.216): the address straight into eax, then copied for the monitor's test.
#[test]
fn an_exclusive_store_with_an_offset_computes_its_address_in_eax() {
    let code = access_code(0xE841, 0x0201);
    // The copy is sync.rs's own, which dynasm writes: `mov ecx, eax` with its REX prefix.
    let copy = x64(|a| dynasm!(a ; .arch x64 ; mov Rd(RCX.id()), Rd(RAX.id())));
    let head = [lea(RAX, R1, 4), copy].concat();
    assert_eq!(code.get(..head.len()), Some(&head[..]), "{code:02x?}");
}

/// `LDA r0, [r1]` and `STL r0, [r1]` (T1, §C2.4.68, §C2.4.203): no offset, the base the address.
#[test]
fn the_acquire_and_release_forms_take_the_base_as_the_address() {
    let load = access_code(0xE8D1, 0x0FAF);
    assert_access(&load, &[mov(RAX, R1)], true, 4);
    let store = access_code(0xE8C1, 0x0FAF);
    assert_access(&store, &[mov(RAX, R1), mov(RDX, R0)], true, 4);
}

/// `TBB [r1, r2]` and `TBH [r1, r2, LSL #1]` (T1, §C2.4.249): the entry's address straight into eax.
#[test]
fn the_table_branches_compute_their_address_in_eax() {
    let tbb = access_code(0xE8D1, 0xF002);
    assert_access(&tbb, &[lea_index(RAX, R1, R2, 1)], false, 1);
    let tbh = access_code(0xE8D1, 0xF012);
    assert_access(&tbh, &[lea_index(RAX, R1, R2, 2)], false, 2);
}

/// `LDRT r0, [r1, #4]` and `STRT r0, [r1, #4]` (T1, §C2.4.102, §C2.4.236): the address straight into eax.
#[test]
fn the_unprivileged_forms_compute_their_address_in_eax() {
    let load = access_code(0xF851, 0x0E04);
    assert_access(&load, &[lea(RAX, R1, 4)], false, 4);
    let store = access_code(0xF841, 0x0E04);
    assert_access(&store, &[lea(RAX, R1, 4), mov(RDX, R0)], false, 4);
}

/// `LDR r0, [r8, #4]` (T3) and `LDR r0, [r1, r8]` (T2): R8 read into eax, the address computed in eax.
#[test]
fn a_base_or_an_index_in_a_state_word_computes_the_address_in_its_scratch() {
    let base = access_code(0xF8D8, 0x0004);
    assert_access(&base, &[mov_field(RAX, 8), lea(RAX, RAX, 4)], false, 4);
    let index = access_code(0xF851, 0x0008);
    assert_access(
        &index,
        &[mov_field(RAX, 8), lea_index(RAX, R1, RAX, 1)],
        false,
        4,
    );
}

/// `LDR r0, [sp, #4]` (T2): the address straight into eax.
#[test]
fn a_load_from_the_stack_computes_its_address_in_eax() {
    let code = access_code(0x9801, 0);
    assert_access(&code, &[lea(RAX, SP, 4)], false, 4);
}

/// No test of a change of code, `cmp BYTE [rsp + changed], 0`, follows an access: a store's call, `STRH r1, [r2]` (T1,
/// §C2.4.228), in and outside an IT block, and a load's where a load may change code, `LDRH r1, [r2]` (T1,
/// §C2.4.82), pass their instruction's exit into the context, `lea rcx, [rip + exit]` (48 8D 0D) and `mov [rsp +
/// changed], rcx`; a load's elsewhere none.
#[test]
fn a_store_and_no_load_tests_for_a_change_of_code() {
    let changed = layout().changed_exit;
    let test = x64(|a| dynasm!(a ; .arch x64 ; cmp BYTE [rsp + changed], 0));
    let pass = x64(|a| dynasm!(a ; .arch x64 ; mov QWORD [rsp + changed], rcx));
    let passes = |code: &[u8]| holds(code, &[0x48, 0x8D, 0x0D]) && holds(code, &pass);
    let (store, load) = (
        super::decode(0x8011, 0).expect("STRH r1, [r2] decodes"),
        super::decode(0x8811, 0).expect("LDRH r1, [r2] decodes"),
    );
    for itstate in [0, 0x08] {
        let (_, code) = emit_at(&store, Flags::ALL, itstate, layout());
        assert!(
            passes(&code) && !holds(&code, &test),
            "{itstate:#x}: {code:02x?}"
        );
    }
    let (_, code) = emit_at(&load, Flags::ALL, 0, layout());
    assert!(!passes(&code) && !holds(&code, &test), "{code:02x?}");
    let reads_change = Layout {
        reads_change: true,
        ..layout()
    };
    let (_, code) = emit_at(&load, Flags::ALL, 0, reads_change);
    assert!(passes(&code) && !holds(&code, &test), "{code:02x?}");
}

/// No span of a stop holds an instruction that writes memory, so no block run by `once` changes code: liveness keeps
/// every flag live before an access, so the boundaries before and after a store hold every flag, span 0 (code-in-ram.md,
/// "Changes by the author"). Each program: `ADDS r0, #1` twice (T2, §C2.4.5), the first one's flags dead; a store, `STR
/// r0, [r1]` (T1, §C2.4.224), `STRH r0, [r1]` (T1, §C2.4.228), `PUSH {r0}` (T1, §C2.4.155), or `STM r1!, {r0}` (T1,
/// §C2.4.222); `ADDS r0, #1` twice; `B .` (T2, §C2.4.19). The boundary after the first ADDS has span 1.
#[test]
fn no_span_holds_a_store() {
    for store in [0x6008, 0x8008, 0xB401, 0xC101] {
        let program: [u16; 6] = [0x3001, 0x3001, store, 0x3001, 0x3001, 0xE7FE];
        let bytes = program.iter().flat_map(|h| h.to_le_bytes()).collect();
        let space = chip(bytes, Vec::new());
        let mut out = BlockOut::new(layout());
        let key = BlockKey {
            pc: CODE,
            word: 1 << 8,
        };
        isa()
            .translate(&mut Recorder::new(&space), key, &mut out)
            .expect("the block translates");
        let span = |pc: u32| out.boundaries().iter().find(|b| b.pc == pc).map(|b| b.span);
        let spans = [span(CODE + 2), span(CODE + 4), span(CODE + 6)];
        assert_eq!(spans, [Some(1), Some(0), Some(0)], "{store:#06x}");
    }
}
