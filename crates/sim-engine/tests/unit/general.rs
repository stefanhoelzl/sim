//! The general path by a tail call (specs/planned/connections/spikes/general-tail-call.md at caefe55d3): a load
//! and a store of translated code reach a target with a model (watched), a producer of a connection (wired), and a
//! consumer of one, each through the helpers' cold `read_general` and `write_general`, at the instant of their
//! instruction's first edge, as a plain target's do; and a load and a store that the target refuses enter `HardFault`
//! as at a plain one.
//!
//! The cycles: the test's costs (main.rs, `cost`) at 160 MHz; the encodings follow DDI0553 rB.z, each at its
//! instruction.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connect, Connection, MemoryView, Model, Producer,
    Shape, Target, View, Width,
};
use sim::signal::{Digital, Input, Level, Outputs};
use sim::time::{Instant, SimDuration};
use sim_arch_armv8m::{Armv8m, Armv8mState};
use sim_engine::__private::stats;
use sim_engine::Translator;

use crate::{B_SELF, HARD_FAULT, Timed, arch, halted};

/// The code's window: the code, the handler, the vector table, and the stack.
const BASE: u32 = 0x2000_0000;
const SIZE: u32 = 0x400;
const HANDLER: u32 = 0x100;
const TABLE: u32 = 0x200;
/// The four devices: plain, with a model, a connection's producer, and its consumer.
const PLAIN: u32 = 0x4000_0000;
const WATCHED: u32 = 0x4000_1000;
const WIRED: u32 = 0x4000_2000;
const CONSUMING: u32 = 0x4000_3000;
/// A plain target whose read of its first word stores into its second, a change the load answers.
const STAMP: u32 = 0x4000_4000;
/// Code with a model: a store to its last word rewrites its second halfword and moves its slot 1 ps on.
const EXEC: u32 = 0x2000_1000;
/// No window: an access there is a bus fault before any leaf.
const NOWHERE: u32 = 0x5000_0000;
/// A device's register that refuses every access, and the one whose read, on the device with a model, moves its slot
/// 1 ps on, which ends the run at the boundary after the access's instruction.
const REFUSE: u32 = 0x14;
const MOVE: u32 = 0xC;
/// The picoseconds of a cycle at 160 MHz.
const PERIOD: u64 = 6_250;

/// `LDM r2!, {r0, r1}` (T1, §C2.4.72), a load of two words into a stage; `MOVS r0, #1` (T1, §C2.4.119); `BKPT #0`
/// (§C2.4.25); `LDR r1, [r2]` (T1, §C2.4.78); `STR r0, [r2, #4]` (T1,
/// §C2.4.183); `LDR r1, [r2, #0x14]` and `STR r0, [r2, #0x14]`, the refusing register.
const LDM_2: u16 = 0xCA03;
const MOVS_1: u16 = 0x2001;
const BKPT: u16 = 0xBE00;
const LDR: u16 = 0x6811;
const STR_4: u16 = 0x6050;
const LDR_R: u16 = 0x6951;
const STR_R: u16 = 0x6150;

/// The code's bytes.
#[derive(Clone, Debug, PartialEq)]
struct Code;

impl MemoryView for Code {
    const SIZE: u32 = SIZE;
    const BACKED: u32 = SIZE;
    const RANGES: &'static [CallbackRange] = &[];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// A device of no bytes that records each access, its offset, width, and instant, and refuses [`REFUSE`]; a write
/// sets its line, a producer's output.
#[derive(Clone, Debug, PartialEq)]
struct Device {
    /// Whether a read of [`MOVE`] moves the slot: the device with a model only.
    moves: bool,
    seen: Seen,
    line: Outputs<Digital, 1>,
    input: Input<Digital>,
}

impl Device {
    fn new(moves: bool) -> Self {
        Self {
            moves,
            seen: Vec::new(),
            line: Outputs::new([Digital::LOW]),
            input: Input::new(Digital::LOW),
        }
    }

    fn record(&mut self, access: &Access) -> Result<(), BusFault> {
        self.seen
            .push((access.offset(), access.width(), access.instant().as_ps()));
        if access.offset() == REFUSE {
            return Err(BusFault::new());
        }
        Ok(())
    }
}

impl MemoryView for Device {
    const SIZE: u32 = 0x20;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x20,
        read: true,
        write: true,
    }];

    fn read(&mut self, view: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        if access.offset() == MOVE && self.moves {
            view.wake_at(Some(access.instant() + SimDuration::from_ps(1)));
        }
        self.record(&access).map(|()| 0x100 + access.offset())
    }

    fn write(
        &mut self,
        _: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        self.line.set(0, Level::from(value != 0).into());
        self.record(&access)
    }
}

/// Eight bytes: a read of the first word stores 1 into the second, so the load's answer is a change.
#[derive(Clone, Debug, PartialEq)]
struct Stamp;

impl MemoryView for Stamp {
    const SIZE: u32 = 8;
    const BACKED: u32 = 8;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 4,
        read: true,
        write: false,
    }];

    fn read(&mut self, view: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        view.store(4, Width::W32, 1).map(|()| 3)
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// Code whose own store rewrites it: a write of [`Exec::REWRITE`] stores its low halfword over the second halfword,
/// translated code, and moves the target's slot 1 ps on, so that the store both changes code and ends the run; a read
/// of [`Exec::MOVE`] answers `target` and, where `moves`, moves the slot alone. Its model's wake-up stores `MOVS r3,
/// #7` (T1, §C2.4.119) over the second halfword.
#[derive(Clone, Debug, PartialEq)]
struct Exec {
    target: u32,
    moves: bool,
}

impl Exec {
    const MOVE: u32 = 0x38;
    const REWRITE: u32 = 0x3C;
}

impl MemoryView for Exec {
    const SIZE: u32 = 0x40;
    const BACKED: u32 = 0x40;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: Self::MOVE,
        end: Self::REWRITE + 4,
        read: true,
        write: true,
    }];

    fn read(&mut self, view: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        if access.offset() != Self::MOVE {
            return Ok(0);
        }
        if self.moves {
            view.wake_at(Some(access.instant() + SimDuration::from_ps(1)));
        }
        Ok(self.target)
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        view.wake_at(Some(access.instant() + SimDuration::from_ps(1)));
        view.store(2, Width::W16, value & 0xFFFF)
    }
}

/// The chip's state: the code, the four devices, the stamp, and the code that rewrites itself.
#[derive(Clone, Debug, PartialEq)]
struct Four {
    code: Code,
    devices: [Device; 4],
    stamp: Stamp,
    exec: Exec,
}

/// The wired device's output, its line.
struct FromWired;

impl Producer<FourChip> for FromWired {
    type Outputs = Outputs<Digital, 1>;
    const BASE: Option<u32> = Some(WIRED);
    const OUTPUTS: fn(&mut Four) -> &mut Self::Outputs = |f| &mut f.devices[2].line;
}

/// The wired device's line into the consuming one, with no reaction.
struct Line;

impl Connect<FourChip> for Line {
    type Value = Digital;
    type From = FromWired;
    const LINE: usize = 0;
    const TO: Option<u32> = Some(CONSUMING);
    const INPUT: fn(&mut Four) -> &mut Input<Digital> = |f| &mut f.devices[3].input;
}

/// The device `N` at its base.
const fn device<const N: usize>(base: u32) -> Target<Four> {
    Target {
        base,
        shape: Shape::of::<Device>(),
        read: |f, view, access| sim::memory::read(&mut f.devices[N], view, access),
        write: |f, view, access, value| sim::memory::write(&mut f.devices[N], view, access, value),
    }
}

/// The chip: the code at [`BASE`], the devices at their bases, a model of the watched one, which never wakes, and the
/// line from the wired one to the consuming one.
struct FourChip;

impl Chip for FourChip {
    type State = Four;
    const TARGETS: &'static [Target<Four>] = &[
        Target {
            base: BASE,
            shape: Shape::of::<Code>(),
            read: |f: &mut Four, view, access| sim::memory::read(&mut f.code, view, access),
            write: |f: &mut Four, view, access, value| {
                sim::memory::write(&mut f.code, view, access, value)
            },
        },
        Target {
            base: EXEC,
            shape: Shape::of::<Exec>(),
            read: |f: &mut Four, view, access| sim::memory::read(&mut f.exec, view, access),
            write: |f: &mut Four, view, access, value| {
                sim::memory::write(&mut f.exec, view, access, value)
            },
        },
        device::<0>(PLAIN),
        device::<1>(WATCHED),
        device::<2>(WIRED),
        device::<3>(CONSUMING),
        Target {
            base: STAMP,
            shape: Shape::of::<Stamp>(),
            read: |f: &mut Four, view, access| sim::memory::read(&mut f.stamp, view, access),
            write: |f: &mut Four, view, access, value| {
                sim::memory::write(&mut f.stamp, view, access, value)
            },
        },
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Line>()];
    const MODELS: &'static [Model<Four>] = &[
        Model {
            target: WATCHED,
            wake: |_, _, _: Instant| {},
        },
        Model {
            target: EXEC,
            wake: |_, view, _: Instant| {
                let _ = view.store(2, Width::W16, 0x2307);
            },
        },
    ];
}

/// A core on the chip whose code at its start is `code`, `r2` the device at `device`, its `HardFault` handler `MOVS r0,
/// #1; BKPT` at [`HANDLER`], its stack at the code's end.
fn core(code: &[u16], device: u32) -> Timed<FourChip> {
    let mut bus = Bus::<FourChip>::new(Four {
        code: Code,
        devices: [
            Device::new(false),
            Device::new(true),
            Device::new(false),
            Device::new(false),
        ],
        stamp: Stamp,
        exec: Exec {
            target: 0,
            moves: true,
        },
    });
    let bytes = bus.view_mut(BASE).expect("the code has a view");
    let mut put = |at: u32, halfwords: &[u16]| {
        for (k, halfword) in halfwords.iter().enumerate() {
            let at = at as usize + 2 * k;
            bytes[at..at + 2].copy_from_slice(&halfword.to_le_bytes());
        }
    };
    put(0, code);
    put(HANDLER, &[MOVS_1, BKPT]);
    let vector = (TABLE + 4 * HARD_FAULT) as usize;
    bytes[vector..vector + 4].copy_from_slice(&((BASE + HANDLER) | 1).to_le_bytes());
    let mut state = Armv8mState {
        t: 1,
        pc: BASE,
        sp: BASE + SIZE,
        vtor: BASE + TABLE,
        ..Armv8mState::default()
    };
    state.r[2] = device;
    crate::timed_of(arch(48), state, bus)
}

/// What a device saw: each access's offset, width, and instant in ps.
type Seen = Vec<(u32, Width, u64)>;

/// The run of `code` on the device at `base` for 200 cycles: its end and what each device saw.
fn run(code: &[u16], base: u32) -> (crate::End, [Seen; 4]) {
    let mut translator = Translator::<Armv8m, FourChip>::new().expect("the translator builds");
    let mut machine = core(code, base);
    let end = crate::run(&mut translator, &mut machine, 200);
    let seen = machine.bus().state().devices.clone().map(|d| d.seen);
    (end, seen)
}

/// The index of the device at `base`.
fn index(base: u32) -> usize {
    [PLAIN, WATCHED, WIRED, CONSUMING]
        .iter()
        .position(|&b| b == base)
        .expect("a device's base")
}

/// `MOVS r0, #1`, Alu 1; `LDR r1, [r2]` at cycle 1, Load 3; `STR r0, [r2, #4]` at cycle 4; `B .`: each device, the
/// general ones by their tail call, sees the load at cycle 1's edge and the store at cycle 4's, as the plain one, and
/// the load reads its value.
#[test]
fn a_load_and_a_store_reach_each_kind_of_target_at_their_instants() {
    const { assert!(Bus::<FourChip>::ENDS_RUNS) };
    for base in [PLAIN, WATCHED, WIRED, CONSUMING] {
        let mut translator = Translator::<Armv8m, FourChip>::new().expect("the translator builds");
        let mut machine = core(&[MOVS_1, LDR, STR_4, B_SELF], base);
        crate::run(&mut translator, &mut machine, 200);
        let seen = &machine.bus().state().devices[index(base)].seen;
        assert_eq!(
            seen,
            &[(0, Width::W32, PERIOD), (4, Width::W32, 4 * PERIOD)],
            "{base:#x}"
        );
        assert_eq!(machine.state().r[1], 0x100, "{base:#x}");
    }
}

/// The wired device's store sets its line, which the consuming device's input takes at the store's instant: the
/// delivery of the general path.
#[test]
fn the_wired_device_s_store_delivers_at_its_instant() {
    let mut translator = Translator::<Armv8m, FourChip>::new().expect("the translator builds");
    let mut machine = core(&[MOVS_1, LDR, STR_4, B_SELF], WIRED);
    crate::run(&mut translator, &mut machine, 200);
    let input = machine.bus().state().devices[3].input;
    assert_eq!(
        (input.value(), input.last().at.as_ps()),
        (Digital::HIGH, 4 * PERIOD)
    );
}

/// `LDR r1, [r2, #0x14]` and `STR r0, [r2, #0x14]` of the refusing register: on each kind of device the access reaches it at
/// its instant, cycle 0's edge, and its bus fault, at its address, enters `HardFault`, whose handler sets r0 and halts,
/// as on the plain device.
#[test]
fn a_refused_load_and_store_enter_hard_fault_on_each_kind_of_target() {
    for access in [LDR_R, STR_R] {
        for base in [PLAIN, WATCHED, WIRED, CONSUMING] {
            let mut translator =
                Translator::<Armv8m, FourChip>::new().expect("the translator builds");
            let mut machine = core(&[access, MOVS_1, BKPT], base);
            machine.state_mut().r[0] = 0;
            let end = crate::run(&mut translator, &mut machine, 200);
            assert_eq!(
                (end, machine.state().ipsr, machine.state().r[0]),
                (halted(BASE + HANDLER + 2), HARD_FAULT, 1),
                "{access:#x} {base:#x}"
            );
            let seen = &machine.bus().state().devices[index(base)].seen;
            assert_eq!(seen, &[(REFUSE, Width::W32, 0)], "{access:#x} {base:#x}");
            assert_eq!(machine.state().bfar, base + REFUSE, "{access:#x} {base:#x}");
        }
    }
}

/// The plain device and a general one give the same end and the same accesses for the same program.
#[test]
fn a_general_target_runs_as_a_plain_one() {
    for code in [&[MOVS_1, LDR, STR_4, B_SELF][..], &[LDR_R, MOVS_1, BKPT]] {
        let (plain_end, plain) = run(code, PLAIN);
        for base in [WATCHED, WIRED, CONSUMING] {
            let (end, seen) = run(code, base);
            assert_eq!(
                (end, &seen[index(base)]),
                (plain_end, &plain[0]),
                "{base:#x}"
            );
        }
    }
}

/// The helpers' other paths on the same chip, so that one chip's helpers take each of their arms
/// (`tools/gate/coverage.py`, `uncovered`): a load of the stamp, whose read stores into its target, answers its value and a
/// change, and a store into the code's plain bytes, neither ending the run; an unaligned load and store in the code's window, Normal memory, split into transfers; and a load and a
/// store where no window is, each a bus fault that enters `HardFault`.
#[test]
fn the_helpers_other_paths_on_a_chip_with_general_targets() {
    const { assert!(Bus::<FourChip>::READS_CHANGE) };
    let mut translator = Translator::<Armv8m, FourChip>::new().expect("the translator builds");
    let mut machine = core(&[LDR, B_SELF], STAMP);
    crate::run(&mut translator, &mut machine, 200);
    assert_eq!(machine.state().r[1], 3);
    assert_eq!(machine.bus().fetch(STAMP + 4, Width::W32), Ok(1));
    // The load's change ends no run: the run reaches its deadline.
    assert!(machine.now().get() >= 200, "{:?}", machine.now());
    // A store into the code's bytes, outside its translated code, is a change that ends no run either.
    let mut translator = Translator::<Armv8m, FourChip>::new().expect("the translator builds");
    let mut machine = core(&[MOVS_1, STR_4, B_SELF], BASE + 0x380);
    crate::run(&mut translator, &mut machine, 200);
    assert_eq!(machine.bus().fetch(BASE + 0x384, Width::W32), Ok(1));
    assert!(machine.now().get() >= 200, "{:?}", machine.now());
    for access in [LDR, STR_4] {
        let mut translator = Translator::<Armv8m, FourChip>::new().expect("the translator builds");
        let mut machine = core(&[MOVS_1, access, B_SELF], BASE + 0x301);
        crate::run(&mut translator, &mut machine, 200);
        assert_eq!(
            (machine.state().ipsr, machine.state().pc),
            (0, BASE + 4),
            "{access:#x}"
        );
    }
    for access in [LDR, STR_4] {
        let mut translator = Translator::<Armv8m, FourChip>::new().expect("the translator builds");
        let mut machine = core(&[access, MOVS_1, BKPT], NOWHERE);
        machine.state_mut().r[0] = 0;
        let end = crate::run(&mut translator, &mut machine, 200);
        assert_eq!(
            (end, machine.state().ipsr, machine.state().r[0]),
            (halted(BASE + HANDLER + 2), HARD_FAULT, 1),
            "{access:#x}"
        );
    }
}

/// `LDM r2!, {r0, r1}` from `MOVE` of the device with a model: the first load moves the slot, so the run ends at the
/// boundary after the instruction, from inside it, by a copy whose entry puts the staged first word back; the second
/// load reads the next register. The registers, the cycles, and the accesses equal the same `LDM` on the plain device,
/// whose run ends nowhere, each run to cycle 200.
#[test]
fn an_ldm_whose_first_load_ends_the_run_keeps_its_staged_word() {
    let run = |base: u32| {
        let mut translator = Translator::<Armv8m, FourChip>::new().expect("the translator builds");
        let mut machine = core(&[LDM_2, B_SELF], base + MOVE);
        let mut runs = 0;
        while machine.now().get() < 200 {
            crate::run(&mut translator, &mut machine, 200);
            runs += 1;
        }
        let state = machine.state();
        let seen = machine.bus().state().devices[index(base)].seen.clone();
        (
            (state.r[0], state.r[1], state.r[2], machine.now()),
            seen,
            runs,
        )
    };
    let (plain, plain_seen, plain_runs) = run(PLAIN);
    let (watched, watched_seen, watched_runs) = run(WATCHED);
    assert_eq!(
        (plain.0, plain.1, plain.2),
        (0x10C, 0x110, PLAIN + MOVE + 8)
    );
    assert_eq!(
        (watched.0, watched.1, watched.2 - WATCHED),
        (plain.0, plain.1, plain.2 - PLAIN)
    );
    assert_eq!(watched.3, plain.3);
    assert_eq!(watched_seen, plain_seen);
    assert_eq!((plain_runs, watched_runs), (1, 2));
}

/// `CMP r0, r0` (T1, §C2.4.30), Z set; `ITE EQ` (§C2.4.63); `LDR r1, [r2]` (EQ) from `MOVE` of the device with a
/// model, whose read ends the run inside the IT block; `MOVS r3, #5` (NE, so skipped); `B .`. The run ends after the
/// load and goes on in the copy with ITSTATE kept, so that the `MOVS` stays skipped: the state, the cycles, and the
/// accesses equal those on the plain device, whose run ends nowhere.
#[test]
fn a_load_that_ends_the_run_inside_an_it_block_keeps_itstate() {
    let run = |base: u32| {
        let mut translator = Translator::<Armv8m, FourChip>::new().expect("the translator builds");
        let mut machine = core(&[0x4280, 0xBF0C, LDR, 0x2305, B_SELF], base + MOVE);
        let mut runs = 0;
        while machine.now().get() < 200 {
            crate::run(&mut translator, &mut machine, 200);
            runs += 1;
        }
        let state = machine.state();
        let seen = machine.bus().state().devices[index(base)].seen.clone();
        (
            (state.r[1], state.r[3], state.pc, machine.now()),
            seen,
            runs,
        )
    };
    let (plain, plain_seen, plain_runs) = run(PLAIN);
    let (watched, watched_seen, watched_runs) = run(WATCHED);
    assert_eq!((plain.0, plain.1, plain.2), (0x10C, 0, BASE + 8));
    assert_eq!(watched, plain);
    assert_eq!(watched_seen, plain_seen);
    assert_eq!((plain_runs, watched_runs), (1, 2));
}

/// A store to the wired device changes the consuming device's input, a target's, not the core's: the run goes on to
/// its deadline in one run, as on the plain device.
#[test]
fn a_store_that_changes_a_target_s_input_ends_no_run() {
    for base in [PLAIN, WIRED] {
        let mut translator = Translator::<Armv8m, FourChip>::new().expect("the translator builds");
        let mut machine = core(&[MOVS_1, STR_4, B_SELF], base);
        crate::run(&mut translator, &mut machine, 200);
        assert!(machine.now().get() >= 200, "{base:#x} {:?}", machine.now());
    }
}

/// `store`, `MOVS r3, #1` (T1, §C2.4.119), `B .`, run from [`EXEC`] with `r0` `MOVS r3, #7` and `r2` [`EXEC`] to cycle
/// 200: the runs, `r3`, and the arena's flushes, the first run's at its key and the store's.
fn rewrite(store: u16) -> (u32, u32, u64) {
    let mut translator = Translator::<Armv8m, FourChip>::new().expect("the translator builds");
    let mut machine = core(&[], EXEC);
    let bytes: Vec<u8> = [store, 0x2301, B_SELF]
        .iter()
        .flat_map(|h| h.to_le_bytes())
        .collect();
    machine
        .bus_mut()
        .view_mut(EXEC)
        .expect("the code has a view")[..6]
        .copy_from_slice(&bytes);
    machine.state_mut().pc = EXEC;
    machine.state_mut().r[0] = 0x2307;
    let flushes = stats(&translator).flushes;
    let mut runs = 0;
    while machine.now().get() < 200 {
        crate::run(&mut translator, &mut machine, 200);
        runs += 1;
    }
    (
        runs,
        machine.state().r[3],
        stats(&translator).flushes - flushes,
    )
}

/// `STR r0, [r2, #0x3C]` (T1, §C2.4.183): its callback rewrites the next instruction and moves the target's slot, so
/// the store both changes translated code and ends the run: the run ends after it, and the next one runs the new
/// `MOVS r3, #7` of a new translation.
#[test]
fn a_store_that_changes_code_and_ends_the_run() {
    assert_eq!(rewrite(0x63D0), (2, 7, 2));
}

/// `STRH r0, [r2, #2]` (T1, §C2.4.185) over the next instruction, by the target's bytes alone, on the chip whose runs
/// can end: it changes code and ends no run, one run, and the next instruction the new one.
#[test]
fn a_store_that_changes_only_code_ends_no_run() {
    assert_eq!(rewrite(0x8050), (1, 7, 2));
}

/// `code` on the device at `base`, `r2` its `MOVE` and `r3` 0, run on until cycle 200 or a halt: the state's
/// registers, IPSR, and BFAR less the device's base where it is past it, the end, the cycles, what the device saw, and the runs.
fn on_copy(code: &[u16], base: u32) -> ([u32; 6], crate::End, u64, Seen, u32) {
    let mut translator = Translator::<Armv8m, FourChip>::new().expect("the translator builds");
    let mut machine = core(code, base + MOVE);
    machine.state_mut().r[0] = 0;
    machine.state_mut().r[3] = 0;
    let mut runs = 0;
    let end = loop {
        let end = crate::run(&mut translator, &mut machine, 200);
        runs += 1;
        if end != sim::CoreState::Running || machine.now().get() >= 200 {
            break end;
        }
    };
    let state = machine.state();
    (
        [
            state.r[0],
            state.r[1],
            state.r[2].wrapping_sub(base),
            state.r[3],
            state.ipsr,
            state.bfar.checked_sub(base).unwrap_or(state.bfar),
        ],
        end,
        machine.now().get(),
        machine.bus().state().devices[index(base)].seen.clone(),
        runs,
    )
}

/// `code`, whose access at `MOVE` ends the run on the device with a model, runs as on the plain device, its end in the
/// copy: the same state, end, cycles, and accesses, in two runs where the plain device's take one; `expected`, the
/// plain run's registers, IPSR, and BFAR.
fn copy_as_plain(code: &[u16], expected: [u32; 6]) {
    let plain = on_copy(code, PLAIN);
    let watched = on_copy(code, WATCHED);
    assert_eq!(plain.0, expected, "{code:x?}");
    assert_eq!(
        (&watched.0, &watched.1, watched.2, &watched.3),
        (&plain.0, &plain.1, plain.2, &plain.3),
        "{code:x?}"
    );
    assert_eq!((plain.4, watched.4), (1, 2), "{code:x?}");
}

/// `CMP r0, r0` (T1, §C2.4.30) and `IT EQ` (§C2.4.63), which make the next instruction the last of an IT block.
const IT_EQ: [u16; 2] = [0x4280, 0xBF08];

/// `LDM r2!, {r0, r1, r3}` (T1, §C2.4.72) from `MOVE`: its first load ends the run, and its third, at the refusing
/// register, is refused inside the copy, which enters `HardFault` as on the plain device, in an IT block and out of
/// one, with no register loaded; the handler sets r0 and halts.
#[test]
fn an_exception_inside_a_copy() {
    for prefix in [&[][..], &IT_EQ] {
        let code = [prefix, &[0xCA0B, B_SELF]].concat();
        copy_as_plain(&code, [1, 0, MOVE, 0, HARD_FAULT, REFUSE]);
    }
}

/// `TBB [r2, r3]` (T1, §C2.4.199) from `MOVE`, whose byte, 0x0C, branches 24 bytes past its pc: the load ends the run,
/// and the copy takes the branch, to `MOVS r3, #5; B .`, as on the plain device, in an IT block and out of one.
#[test]
fn a_branch_inside_a_copy() {
    for prefix in [&[][..], &IT_EQ] {
        let target = prefix.len() + 2 + 12;
        let mut code = [prefix, &[0xE8D2, 0xF003]].concat();
        code.resize(target, BKPT);
        code.extend([0x2305, B_SELF]);
        copy_as_plain(&code, [0, 0, MOVE, 5, 0, 0]);
    }
}

/// `code` at [`BASE`] and `NOP; MOVS r3, #1; BX r4` at [`EXEC`], from [`EXEC`] with `r2` `EXEC + offset`, `r4`
/// [`BASE`], and `r5` [`EXEC`], run on to a halt with `translator`: the end and `r3`.
fn two_targets(
    translator: &mut Translator<Armv8m, FourChip>,
    machine: &mut Timed<FourChip>,
    offset: u32,
) -> (crate::End, u32) {
    let state = machine.state_mut();
    (state.pc, state.r[2], state.r[4], state.r[5]) = (EXEC, EXEC + offset, BASE | 1, EXEC | 1);
    let mut end = sim::CoreState::Running;
    for _ in 0..8 {
        end = crate::run(translator, machine, machine.now().get() + 1_000);
        if end != sim::CoreState::Running {
            break;
        }
    }
    (end, machine.state().r[3])
}

/// Code translated from two targets, the code's and [`EXEC`]'s: `NOP; MOVS r3, #1; BX r4` at [`EXEC`] goes to `LDR r0,
/// [r2]; LDR r1, [r2, #4]; MOVS r4, #0; BX r5` at [`BASE`] (T1, §C2.4.78, §C2.4.119, §C2.4.29), and `BX r5` back to
/// [`EXEC`], whose `BX r4` goes to address 0, whose fault the handler halts at. A first round, its loads of plain bytes,
/// translates both blocks; in the second, from the same state, the first load, of [`Exec::MOVE`], moves [`EXEC`]'s
/// slot, which comes due at the second: the wake-up inside that access stores `MOVS r3, #7` over [`EXEC`]'s code, a
/// recorded change of one of the two targets, which changes the code, one flush, so that [`EXEC`] runs the new
/// instruction.
#[test]
fn a_wake_up_inside_an_access_changes_code_of_the_second_target() {
    let mut translator = Translator::<Armv8m, FourChip>::new().expect("the translator builds");
    let mut machine = core(&[0x6810, 0x6851, 0x2400, 0x4728], EXEC);
    let bytes: Vec<u8> = [0xBF00_u16, 0x2301, 0x4720]
        .iter()
        .flat_map(|h| h.to_le_bytes())
        .collect();
    machine
        .bus_mut()
        .view_mut(EXEC)
        .expect("the code has a view")[..6]
        .copy_from_slice(&bytes);
    let start = *machine.state();
    let halt = halted(BASE + HANDLER + 2);
    assert_eq!(two_targets(&mut translator, &mut machine, 0x30), (halt, 1));
    *machine.state_mut() = start;
    let flushes = stats(&translator).flushes;
    assert_eq!(
        two_targets(&mut translator, &mut machine, Exec::MOVE),
        (halt, 7)
    );
    assert_eq!(stats(&translator).flushes, flushes + 1);
}

/// `code` from [`BASE`], `r2` at `EXEC + offset`, [`Exec::MOVE`]'s read answering `target`, moving the slot where
/// `moves`, run on until cycle 1 000 or a halt: r0, r1, r2, r3, IPSR, pc, the end, the cycles, and the runs.
fn on_exec(
    code: &[u16],
    offset: u32,
    target: u32,
    moves: bool,
) -> ([u32; 6], crate::End, u64, u32) {
    let mut translator = Translator::<Armv8m, FourChip>::new().expect("the translator builds");
    let mut machine = core(code, EXEC + offset);
    machine.bus_mut().state_mut().exec = Exec { target, moves };
    let mut runs = 0;
    let end = loop {
        let end = crate::run(&mut translator, &mut machine, 1_000);
        runs += 1;
        if end != sim::CoreState::Running || machine.now().get() >= 1_000 {
            break end;
        }
    };
    let state = machine.state();
    (
        [
            state.r[0], state.r[1], state.r[2], state.r[3], state.ipsr, state.pc,
        ],
        end,
        machine.now().get(),
        runs,
    )
}

/// `code` whose load of [`Exec::MOVE`] ends the run runs as where the load ends none, in two runs where that one
/// takes one; `expected`, r0 to r3, IPSR, and pc.
fn ended_as_not(code: &[u16], offset: u32, target: u32, expected: [u32; 6]) {
    let not = on_exec(code, offset, target, false);
    let ended = on_exec(code, offset, target, true);
    assert_eq!(not.0, expected, "{code:x?}");
    assert_eq!(
        (ended.0, ended.1, ended.2),
        (not.0, not.1, not.2),
        "{code:x?}"
    );
    assert_eq!((not.3, ended.3), (1, 2), "{code:x?}");
}

/// `LDR pc, [r2]` (T3, §C2.4.78) of [`Exec::MOVE`], `BASE + 0x40` with its Thumb bit: the load ends the run and the
/// instruction branches to a register, whose run ends at the target, `MOVS r3, #5; B .`, in an IT block and out of
/// one. With the Thumb bit clear, the branch's target raises `INVSTATE`, a `HardFault`, whose handler halts.
#[test]
fn a_branch_to_a_loaded_register_that_ends_the_run() {
    for prefix in [&[][..], &IT_EQ] {
        let mut code = [prefix, &[0xF8D2, 0xF000]].concat();
        code.resize(0x20, BKPT);
        code.extend([0x2305, B_SELF]);
        ended_as_not(
            &code,
            Exec::MOVE,
            BASE + 0x41,
            [0, 0, EXEC + Exec::MOVE, 5, 0, BASE + 0x42],
        );
        ended_as_not(
            &code,
            Exec::MOVE,
            BASE + 0x40,
            [1, 0, EXEC + Exec::MOVE, 0, HARD_FAULT, BASE + HANDLER + 2],
        );
    }
}

/// `LDM r2!, {r0, r1}` from `EXEC + 0x34`: its first load, of plain bytes, ends nothing, its second, of
/// [`Exec::MOVE`], ends the run, so that the copy goes on after its second access: r1 the target, r2 past both.
#[test]
fn an_ldm_whose_second_load_ends_the_run() {
    ended_as_not(
        &[LDM_2, B_SELF],
        0x34,
        0x77,
        [0, 0x77, EXEC + 0x3C, 0, 0, BASE + 2],
    );
}

/// A flush forgets the cold copies with the code: a core whose `LDM` ends the run on its first load compiles the copy
/// of its rest; another core's 120 `ADDS` (T2, §C2.4.5), whose first run flushes the arena at its key, write over the
/// copy's code; a third core of the first one's program, which flushes again, compiles the copy anew, and ends as the
/// first: a copy kept across the flush would jump into the `ADDS`.
#[test]
fn a_flush_forgets_the_copies() {
    let mut translator = Translator::<Armv8m, FourChip>::new().expect("the translator builds");
    let ldm = |translator: &mut Translator<Armv8m, FourChip>| {
        let mut machine = core(&[LDM_2, B_SELF], WATCHED + MOVE);
        while machine.now().get() < 200 {
            crate::run(translator, &mut machine, 200);
        }
        let state = machine.state();
        (state.r[0], state.r[1], state.r[2], state.pc, machine.now())
    };
    let first = ldm(&mut translator);
    let mut adds = vec![0x3001; 120];
    adds.push(B_SELF);
    let mut filler = core(&adds, PLAIN);
    let _ = crate::run(&mut translator, &mut filler, 1_000);
    assert_eq!(filler.state().r[0], 120);
    assert_eq!(ldm(&mut translator), first);
    assert_eq!(first.0, 0x10C);
}

/// Code with a model on a chip of no connection: 0x40 bytes, whose read of [`Lone::MOVE`] moves its slot 1 ps on where
/// `moves`, and whose read of [`Lone::REFUSE`] it refuses; its model's wake-up stores `MOVS r3, #7` over its second
/// halfword.
#[derive(Clone, Debug, PartialEq)]
struct Lone {
    moves: bool,
}

impl Lone {
    const MOVE: u32 = 0x38;
    const REFUSE: u32 = 0x3C;
}

impl MemoryView for Lone {
    const SIZE: u32 = 0x40;
    const BACKED: u32 = 0x40;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: Self::MOVE,
        end: Self::REFUSE + 4,
        read: true,
        write: false,
    }];

    fn read(&mut self, view: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        if access.offset() == Self::REFUSE {
            return Err(BusFault::new());
        }
        if self.moves {
            view.wake_at(Some(access.instant() + SimDuration::from_ps(1)));
        }
        Ok(0)
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// The lone chip's state: the vector table's bytes and the code with a model.
#[derive(Clone, Debug, PartialEq)]
struct LoneState {
    table: Code,
    lone: Lone,
}

/// A chip with a model and no connection: the vector table at [`BASE`], the code with its model at [`EXEC`].
struct LoneChip;

impl Chip for LoneChip {
    type State = LoneState;
    const TARGETS: &'static [Target<LoneState>] = &[
        Target {
            base: BASE,
            shape: Shape::of::<Code>(),
            read: |s: &mut LoneState, view, access| sim::memory::read(&mut s.table, view, access),
            write: |s: &mut LoneState, view, access, value| {
                sim::memory::write(&mut s.table, view, access, value)
            },
        },
        Target {
            base: EXEC,
            shape: Shape::of::<Lone>(),
            read: |s: &mut LoneState, view, access| sim::memory::read(&mut s.lone, view, access),
            write: |s: &mut LoneState, view, access, value| {
                sim::memory::write(&mut s.lone, view, access, value)
            },
        },
    ];
    const MODELS: &'static [Model<LoneState>] = &[Model {
        target: EXEC,
        wake: |_, view, _: Instant| {
            let _ = view.store(2, Width::W16, 0x2307);
        },
    }];
}

/// On a chip with a model and no connection, all code at [`EXEC`]: `NOP; MOVS r3, #1; CMP r6, #0; BEQ; BKPT` at 0,
/// `LDR r0, [r2]; LDR r1, [r2, #4]; B .` at 0x0A (`LDR r0, [r2]` T1, §C2.4.78; `CMP` T1, §C2.4.30; `BEQ` T1,
/// §C2.4.18), and `HardFault`'s handler `MOVS r6, #1; BX r5` at 0x20, `r5` [`EXEC`]. A first round, its slot left alone,
/// translates every block: the second load is refused, the handler goes back to 0, and `BKPT` halts. In the second,
/// from the same state, the first load moves the slot, which comes due at the second: its wake-up stores
/// `MOVS r3, #7` over the code, and the load faults, so that only the fault's test of the bus's record sees the
/// change, which changes the code, a flush: the handler's way back runs the new instruction.
#[test]
fn a_faulting_access_s_wake_up_changes_code_on_a_chip_of_no_connection() {
    let mut bus = Bus::<LoneChip>::new(LoneState {
        table: Code,
        lone: Lone { moves: false },
    });
    let code: [u16; 18] = [
        0xBF00, 0x2301, 0x2E00, 0xD000, BKPT, 0x6810, 0x6851, B_SELF, 0, 0, 0, 0, 0, 0, 0, 0,
        0x2601, 0x4728,
    ];
    let bytes: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    bus.view_mut(EXEC).expect("the code has a view")[..bytes.len()].copy_from_slice(&bytes);
    let vector = (TABLE + 4 * HARD_FAULT) as usize;
    bus.view_mut(BASE).expect("the table has a view")[vector..vector + 4]
        .copy_from_slice(&((EXEC + 0x20) | 1).to_le_bytes());
    let mut state = Armv8mState {
        t: 1,
        pc: EXEC,
        sp: BASE + SIZE,
        vtor: BASE + TABLE,
        ..Armv8mState::default()
    };
    (state.r[2], state.r[4], state.r[5]) = (EXEC + Lone::MOVE, (EXEC + 0x0A) | 1, EXEC | 1);
    // `BEQ` goes on to 0x0A by `BX r4`: the halfword at 0x08 is `BKPT`, so the first pass, r6 0, takes the branch.
    let mut machine = crate::timed_of(arch(48), state, bus);
    let mut translator = Translator::<Armv8m, LoneChip>::new().expect("the translator builds");
    let round = |translator: &mut Translator<Armv8m, LoneChip>, machine: &mut Timed<LoneChip>| {
        let mut end = sim::CoreState::Running;
        for _ in 0..8 {
            end = crate::run(translator, machine, machine.now().get() + 1_000);
            if end != sim::CoreState::Running {
                break;
            }
        }
        (end, machine.state().r[3])
    };
    let start = *machine.state();
    let halt = halted(EXEC + 8);
    assert_eq!(round(&mut translator, &mut machine), (halt, 1));
    *machine.state_mut() = start;
    machine.bus_mut().state_mut().lone.moves = true;
    let flushes = stats(&translator).flushes;
    assert_eq!(round(&mut translator, &mut machine), (halt, 7));
    assert!(stats(&translator).flushes > flushes);
}
