//! The instant of a slow-path access (specs/planned/memory-access/models.md, "How it works"): a recording target outside
//! the inline windows gets the edge of the first cycle of the accessing instruction, in one run, in a run entered at a
//! boundary, and in a run split at every cycle; every access of an `STM` gets the same; and a block whose cycles
//! saturate gives the instant of the saturated count. Each instant is worked out by hand from the test's costs (main.rs,
//! `cost`) at 160 MHz, 6 250 ps a cycle.

use sim::RegionAccess;
use sim::memory::{
    Access, BusFault, ExecutableMemory, Flash, Inline, MemoryMapped, Ram, ReadResponse, Soc,
    Target, Width, WriteResponse,
};
use sim::time::{Clock, CycleAt, Cycles1, Freq};
use sim::{Core, CycleBudget};
use sim_engine::Translator;
use sim_isa_armv8m::{Armv8m, Armv8mConfig, Armv8mState, CostClass, PriorityBits};

use crate::{B_SELF, CODE, RAM, isa, run};

/// The recording target's base: outside the inline windows, so each access takes the slow path.
const DEVICE: u32 = 0x4000_0000;
const CHIP_CODE: u32 = 0x100;
const CHIP_RAM: u32 = 0x100;
const DEVICE_SIZE: u32 = 0x100;
/// The picoseconds of a cycle at 160 MHz.
const PERIOD: u64 = 6_250;

/// A target that records each access: its offset, its width, and its instant. A read answers 0.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Recorder {
    seen: Vec<Access>,
}

impl MemoryMapped for Recorder {
    fn read(&mut self, access: Access) -> Result<ReadResponse, BusFault> {
        self.seen.push(access);
        Ok(ReadResponse::new(0))
    }

    fn write(&mut self, access: Access, _: u32) -> Result<WriteResponse, BusFault> {
        self.seen.push(access);
        Ok(WriteResponse::new())
    }
}

/// The test chip: the code in a flash at `CODE`, a RAM at `RAM`, both inline, and the recorder at `DEVICE`.
#[derive(Clone, Debug, PartialEq)]
struct Chip {
    flash: Flash,
    ram: Ram,
    device: Recorder,
}

const CHIP: &[Target<Chip>] = &[
    Target {
        base: CODE,
        size: CHIP_CODE,
        peek: Some(|c, offset, width| c.flash.peek(offset, width)),
        read: |c, access| c.flash.read(access),
        write: |c, access, value| c.flash.write(access, value),
        inline: Some(Inline {
            access: RegionAccess::ReadOnly,
            bytes: |c| c.flash.bytes_mut(),
        }),
    },
    Target {
        base: RAM,
        size: CHIP_RAM,
        peek: None,
        read: |c, access| c.ram.read(access),
        write: |c, access, value| c.ram.write(access, value),
        inline: Some(Inline {
            access: RegionAccess::ReadWrite,
            bytes: |c| c.ram.bytes_mut(),
        }),
    },
    Target {
        base: DEVICE,
        size: DEVICE_SIZE,
        peek: None,
        read: |c, access| c.device.read(access),
        write: |c, access, value| c.device.write(access, value),
        inline: None,
    },
];

/// Invariants `description-sorted` and `window-is-bytes` of the test chip.
#[test]
fn the_chip_s_description_is_sorted_and_its_windows_are_its_models_bytes() {
    let ends = CHIP.windows(2).all(|w| w[0].base + w[0].size <= w[1].base);
    assert!(ends);
    let chip = chip(&[]);
    assert_eq!(CHIP[0].size as usize, chip.flash.bytes().len());
    assert_eq!(CHIP[1].size as usize, chip.ram.bytes().len());
}

fn chip(code: &[u16]) -> Chip {
    let mut bytes: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    bytes.resize(CHIP_CODE as usize, 0);
    Chip {
        flash: Flash::new(bytes),
        ram: Ram::new(vec![0; CHIP_RAM as usize]),
        device: Recorder::default(),
    }
}

/// A core at 160 MHz on the chip, at the start of `code`, r2 the recorder's base, with the ISA `isa`.
fn core_with(code: &[u16], isa: Armv8m) -> Core<Armv8m> {
    let mut state = Armv8mState {
        t: 1,
        pc: CODE,
        sp: RAM + CHIP_RAM,
        ..Armv8mState::default()
    };
    state.r[2] = DEVICE;
    Core {
        isa,
        state,
        soc: Soc::new(CHIP, chip(code)),
        clock: Clock::new(Freq::from_hz(160_000_000).unwrap()).unwrap(),
        budget: CycleBudget::new(CycleAt::ZERO),
    }
}

fn core(code: &[u16]) -> Core<Armv8m> {
    core_with(code, isa(48))
}

/// What the recorder saw: each access's offset, width, and instant in ps.
fn seen(core: &Core<Armv8m>) -> Vec<(u32, Width, u64)> {
    let chip = core.soc.state::<Chip>().unwrap();
    chip.device
        .seen
        .iter()
        .map(|a| (a.offset(), a.width(), a.instant().as_ps()))
        .collect()
}

/// `MOVS r0, #1` (§C2.4.119), Alu 1; `LDR r1, [r2]` (T1, §C2.4.78) at cycle 1, Load 3; `STR r0, [r2, #4]` (T1,
/// §C2.4.183) at cycle 4, Store 4; `MOVS r3, #2` at 8; `STRH r3, [r2, #8]` (T1, §C2.4.193) at cycle 9; `B .`.
const PROGRAM: [u16; 6] = [0x2001, 0x6811, 0x6050, 0x2302, 0x8113, B_SELF];

/// The accesses of [`PROGRAM`] at the edges of cycles 1, 4, and 9.
const EXPECTED: [(u32, Width, u64); 3] = [
    (0, Width::W32, PERIOD),
    (4, Width::W32, 4 * PERIOD),
    (8, Width::W16, 9 * PERIOD),
];

#[test]
fn each_slow_access_reaches_its_target_at_its_instruction_s_first_edge() {
    let mut translator = Translator::new().unwrap();
    let mut core = core(&PROGRAM);
    run(&mut translator, &mut core, 200);
    assert_eq!(seen(&core), EXPECTED);
}

/// The second run enters the cached block at the boundary of the `STR`, past the block's start and its check.
#[test]
fn a_run_entered_at_a_boundary_gives_the_same_instants() {
    let mut translator = Translator::new().unwrap();
    let mut whole = core(&PROGRAM);
    run(&mut translator, &mut whole, 200);
    let mut split = core(&PROGRAM);
    run(&mut translator, &mut split, 2);
    assert_eq!(
        (split.budget.now(), split.state.pc),
        (CycleAt::new(4), CODE + 4)
    );
    run(&mut translator, &mut split, 200);
    assert_eq!(seen(&split), EXPECTED);
}

#[test]
fn a_run_split_at_every_cycle_gives_the_same_instants() {
    let mut translator = Translator::new().unwrap();
    let mut core = core(&PROGRAM);
    for deadline in 1..=200 {
        run(&mut translator, &mut core, deadline);
    }
    assert_eq!(seen(&core), EXPECTED);
}

/// `MOVS r0, #1`, Alu 1; `STM r2!, {r0, r1, r3}` (T1, §C2.4.181) at cycle 1: its three writes at one instant.
#[test]
fn every_access_of_one_stm_has_the_same_instant() {
    let mut translator = Translator::new().unwrap();
    let mut core = core(&[0x2001, 0xC20B, B_SELF]);
    run(&mut translator, &mut core, 200);
    assert_eq!(
        seen(&core),
        [
            (0, Width::W32, PERIOD),
            (4, Width::W32, PERIOD),
            (8, Width::W32, PERIOD)
        ]
    );
}

/// An Alu class of 2^24 cycles: the block's cycles before the `LDR` saturate at 2^23 - 1, the most a block's cycles
/// hold, and the access's instant is the edge of that count.
#[test]
fn a_block_whose_cycles_saturate_gives_the_instant_of_the_saturated_count() {
    let config = Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp: true,
    };
    let cost = |class| {
        let cycles = if class == CostClass::Alu { 1 << 24 } else { 1 };
        Cycles1::new(cycles).unwrap()
    };
    let isa = Armv8m::new(config, cost).unwrap();
    let mut translator = Translator::new().unwrap();
    // MOVS r0, #1; LDR r1, [r2]; B .
    let mut core = core_with(&[0x2001, 0x6811, B_SELF], isa);
    run(&mut translator, &mut core, 1 << 26);
    let saturated = (1 << 23) - 1;
    assert_eq!(seen(&core), [(0, Width::W32, saturated * PERIOD)]);
}
