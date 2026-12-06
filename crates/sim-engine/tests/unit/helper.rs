//! The engine's access (specs/planned/memory-access/helper.md, "How it works"): every load and store of the generated
//! code, the RAM's and the flash's among them, calls it, and it reaches its target at the edge of the accessing
//! instruction's first cycle, as the instant tests (instants.rs) work out; a warm run of accesses allocates nothing.
//! Each count and instant is worked out by hand from the test's costs (main.rs, `cost`) at 160 MHz, 6 250 ps a cycle.

use sim::memory::{
    Access, Bus, BusFault, MemoryMapped, Peek, ReadResponse, Target, Width, WriteResponse,
};
use sim::time::{Clock, CycleAt, Freq, Instant};
use sim::{CycleBudget, RunEnd};
use sim_engine::Core;
use sim_engine::Translator;
use sim_isa_armv8m::{Armv8m, Armv8mState};
use sim_model_bench::memory::{Flash, Ram};
use sim_test_support::allocations;

use crate::{B_SELF, CODE, RAM, isa, run};

/// The picoseconds of a cycle at 160 MHz.
const PERIOD: u64 = 6_250;
const CHIP_CODE: u32 = 0x100;
const CHIP_RAM: u32 = 0x100;

/// What a recording model saw: a read's access, or a write's access and value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    Read(Access),
    Write(Access, u32),
}

/// A model that records each access before its model answers it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Recording<M> {
    model: M,
    seen: Vec<Seen>,
}

impl<M: MemoryMapped> Recording<M> {
    fn read(&mut self, access: Access) -> Result<ReadResponse, BusFault> {
        self.seen.push(Seen::Read(access));
        self.model.read(access)
    }

    fn write(&mut self, access: Access, value: u32) -> Result<WriteResponse, BusFault> {
        self.seen.push(Seen::Write(access, value));
        self.model.write(access, value)
    }
}

/// The test chip: the code in a recording flash at `CODE`, a recording RAM at `RAM`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Chip {
    flash: Recording<Flash>,
    ram: Recording<Ram>,
}

const CHIP: &[Target<Chip>] = &[
    Target {
        base: CODE,
        size: CHIP_CODE,
        peek: Some(|c, offset, width| c.flash.model.peek(offset, width)),
        read: |c, access| c.flash.read(access),
        write: |c, access, value| c.flash.write(access, value),
    },
    Target {
        base: RAM,
        size: CHIP_RAM,
        peek: None,
        read: |c, access| c.ram.read(access),
        write: |c, access, value| c.ram.write(access, value),
    },
];

/// Sorted and apart, checked at compile time; `even-ends` of the test chip.
#[test]
fn the_chip_s_description_is_sorted_and_its_ends_are_even() {
    assert!(CHIP[0].base + CHIP[0].size <= CHIP[1].base);
    let chip = chip(&[]);
    let lengths = [chip.flash.model.bytes().len(), chip.ram.model.bytes().len()];
    for target in CHIP {
        assert_eq!((target.base % 4, target.size % 4), (0, 0));
    }
    assert_eq!(lengths.map(|n| n % 2), [0, 0]);
}

impl sim::memory::Chip for Chip {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = CHIP;
}

// The route of each access around the windows' ends and the 16 MB boundaries (slow-path.md, "The route tests").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = CHIP);

fn chip(code: &[u16]) -> Chip {
    let mut bytes: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    bytes.resize(CHIP_CODE as usize, 0);
    Chip {
        flash: Recording {
            model: Flash::new(bytes),
            seen: Vec::new(),
        },
        ram: Recording {
            model: Ram::new(vec![0; CHIP_RAM as usize]),
            seen: Vec::new(),
        },
    }
}

/// A core at 160 MHz at the start of `code` on the chip, r2 at `base`.
fn core(code: &[u16], base: u32) -> Core<Armv8m, Bus<Chip>> {
    let mut state = Armv8mState {
        t: 1,
        pc: CODE,
        sp: RAM + CHIP_RAM,
        ..Armv8mState::default()
    };
    state.r[2] = base;
    Core::new(
        isa(48),
        state,
        Clock::new(Freq::from_hz(160_000_000).unwrap()).unwrap(),
        CycleBudget::new(CycleAt::ZERO),
        Bus::new(chip(code)),
    )
}

fn state(core: &Core<Armv8m, Bus<Chip>>) -> &Chip {
    core.bus().state()
}

/// `MOVS r0, #1` (§C2.4.119), Alu 1; `LDR r1, [r2]` (T1, §C2.4.78) at cycle 1, Load 3; `STR r0, [r2, #4]` (T1,
/// §C2.4.183) at cycle 4, Store 4; `MOVS r3, #2` at 8; `STRH r3, [r2, #8]` (T1, §C2.4.193) at cycle 9; `B .`: the
/// instant tests' program (instants.rs).
const PROGRAM: [u16; 6] = [0x2001, 0x6811, 0x6050, 0x2302, 0x8113, B_SELF];

/// What [`PROGRAM`] gives the target at r2, at its offset `offset`: a read at cycle 1, writes at 4 and 9.
fn expected(offset: u32) -> [Seen; 3] {
    let at = |n: u64| Instant::from_ps(n * PERIOD);
    [
        Seen::Read(Access::new(offset, Width::W32, at(1))),
        Seen::Write(Access::new(offset + 4, Width::W32, at(4)), 1),
        Seen::Write(Access::new(offset + 8, Width::W16, at(9)), 2),
    ]
}

/// The RAM and the flash take the path: each access reaches the model at its instruction's first edge, a write with
/// its value.
#[test]
fn a_read_and_a_write_reach_the_ram_and_the_flash_at_their_instants() {
    let mut translator = Translator::new().unwrap();
    let mut ram = core(&PROGRAM, RAM + 0x10);
    assert_eq!(run(&mut translator, &mut ram, 200), RunEnd::BudgetSpent);
    assert_eq!(state(&ram).ram.seen, expected(0x10));
    assert_eq!(state(&ram).flash.seen, []);
    let mut translator = Translator::new().unwrap();
    let mut flash = core(&PROGRAM, CODE + 0x40);
    assert_eq!(run(&mut translator, &mut flash, 200), RunEnd::BudgetSpent);
    assert_eq!(state(&flash).flash.seen, expected(0x40));
    assert_eq!(state(&flash).ram.seen, []);
}

/// `LDR r1, [r2]`; `LDR r3, [r2, #4]` (T1, §C2.4.78); `STR r1, [r2, #8]` (T1, §C2.4.183); `SUBS r0, #1` (T2,
/// §C2.4.230); `BNE` back to the first `LDR` (T1, §C2.4.19: -12 from the pc of 4 past it); `B .`: two loads and a
/// store each loop.
const LOOP: [u16; 6] = [0x6811, 0x6853, 0x6091, 0x3801, 0xD1FA, B_SELF];

/// The loops of a run of [`LOOP`].
const LOOPS: u32 = 100;

fn looping() -> Core<Armv8m, Bus<Chip>> {
    let mut core = core(&LOOP, RAM);
    core.state.r[0] = LOOPS;
    core
}

fn reads_and_writes(core: &Core<Armv8m, Bus<Chip>>) -> (usize, usize) {
    let seen = &state(core).ram.seen;
    let reads = seen.iter().filter(|s| matches!(s, Seen::Read(_))).count();
    (reads, seen.len() - reads)
}

/// A guest loop of N loads and M stores on a recording RAM gives N reads and M writes: no access passes the RAM by.
#[test]
fn every_load_and_store_of_the_generated_code_reaches_the_ram() {
    let mut translator = Translator::new().unwrap();
    let mut core = looping();
    assert_eq!(
        run(&mut translator, &mut core, 100_000),
        RunEnd::BudgetSpent
    );
    assert_eq!(core.state.pc, CODE + 10);
    let loops = LOOPS as usize;
    assert_eq!(reads_and_writes(&core), (2 * loops, loops));
}

/// A run over a warm cache whose every access takes the engine's access allocates nothing: the record's room reserved
/// before it.
#[test]
fn a_warm_run_of_accesses_allocates_nothing() {
    let mut translator = Translator::new().unwrap();
    let mut warm = looping();
    run(&mut translator, &mut warm, 100_000);
    let mut core = looping();
    let chip = core.bus_mut().state_mut();
    chip.ram.seen.reserve(3 * LOOPS as usize);
    core.budget.set_deadline(CycleAt::new(100_000));
    let mut end = None;
    let counted = allocations(|| end = Some(translator.run(&mut core)));
    assert_eq!(end, Some(RunEnd::BudgetSpent));
    assert_eq!(
        reads_and_writes(&core),
        (2 * LOOPS as usize, LOOPS as usize)
    );
    assert_eq!(counted, 0);
}
