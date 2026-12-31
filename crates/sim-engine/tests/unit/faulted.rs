//! A faulted access patches no exit (`patched-exit`, specs/architecture/access-site.md): on a chip whose loads pass no
//! exit (`Bus::READS_CHANGE` false), a load that faults finds in the bus's record the store that changed a routine
//! before, the routine translated again since, and in the context the exit that this store left, whose block a flush has
//! dropped. Loads and stores, whole and split; the fault at an address no window holds, at a target that refuses, in
//! the second transfer of a split access, and the core's own after both transfers; on chips with no reaction and no
//! wake-up, a model, a connection, both, and a master. After the fault the routine runs the bytes that it holds.
//!
//! Two that complete: a load that delivers an output which host code left pending, and so changes code with no exit of
//! its own; and a split store that changes no code, which patches nothing.
//!
//! The encodings follow DDI0553 rB.z, each at its instruction.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connection, Consumer, Master, MemoryView, Model,
    ModelId, Producer, Shape, Target, View, Width,
};
use sim::signal::{Change, Digital, Input, Outputs};
use sim::time::{Instant, SimDuration};
use sim::{AccessKind, CoreState, Fault, FaultKind};
use sim_arch_armv8m::Armv8m;
use sim_engine::__private::stats;
use sim_engine::Translator;
use sim_model_bench::memory::{Flash, Ram};

use crate::{B_SELF, CODE, End, RAM, Timed, halted, handler, vectors};

const FLASH_SIZE: u32 = 0x400;
/// The two windows of a routine: one with a target after it that refuses, one at the end of the Normal memory below
/// the Device region [DDI0553 rB.z §B8.1], where a split access ends in the core's own fault.
const STAMP: u32 = 0x3000_0000;
const REFUSER: u32 = STAMP + Stamp::SIZE;
const EDGE: u32 = 0x4000_0000 - Stamp::SIZE;
/// The target of the model, the master, and the connection.
const SOURCE: u32 = 0x5000_0000;
/// No window, in Normal memory, so that an unaligned access splits.
const NOWHERE: u32 = 0x6000_0000;

/// `MOVS r0, #n` (T1, §C2.4.119).
const fn movs(n: u16) -> u16 {
    0x2000 | n
}

#[derive(Clone, Debug, PartialEq)]
struct Toy {
    out: Outputs<Digital, 1>,
    input: Input<Digital>,
}

/// 64 bytes that hold a routine at 0; a write from 0x30 on stores its low halfword at 0, and one at 0x34 has the model
/// store it a picosecond later instead.
struct Stamp;

impl MemoryView for Stamp {
    const SIZE: u32 = 0x40;
    const BACKED: u32 = 0x40;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0x30,
        end: 0x40,
        read: false,
        write: true,
    }];

    fn read(&mut self, view: &mut View<'_>, _: usize, a: Access) -> Result<u32, BusFault> {
        view.load(a.offset(), a.width())
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        if access.offset() == 0x34 {
            view.wake_at(Some(access.instant() + SimDuration::from_ps(1)));
            return Ok(());
        }
        view.store(0, Width::W16, value)
    }
}

/// A window of no bytes that refuses every access: reads by a callback where `READS`.
struct Refuses<const READS: bool>;

impl<const READS: bool> MemoryView for Refuses<READS> {
    const SIZE: u32 = 4;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 4,
        read: READS,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// The target at `$base` of the model `$model`, a value.
macro_rules! target {
    ($base:expr, $of:ty, $model:expr) => {
        Target {
            base: $base,
            shape: Shape::of::<$of>(),
            read: |_, view, access| sim::memory::read(&mut $model, view, access),
            write: |_, view, access, value| sim::memory::write(&mut $model, view, access, value),
        }
    };
}

const TARGETS: &[Target<Toy>] = &[
    target!(CODE, Flash<FLASH_SIZE>, Flash::<FLASH_SIZE>),
    target!(RAM, Ram<0x100>, Ram::<0x100>),
    target!(STAMP, Stamp, Stamp),
    target!(REFUSER, Refuses<true>, Refuses::<true>),
    target!(EDGE, Stamp, Stamp),
    target!(SOURCE, Refuses<false>, Refuses::<false>),
];

/// The source's output, its line.
struct FromSource;

impl<C: Chip<State = Toy>> Producer<C> for FromSource {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(SOURCE));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |toy| &mut toy.out;
}

struct Wire;

/// A chip of [`TARGETS`] with the models, the masters, and the connections given.
macro_rules! chip {
    ($name:ident, $models:expr, $masters:expr, $connections:expr) => {
        struct $name;

        impl Chip for $name {
            type State = Toy;
            const TARGETS: &'static [Target<Toy>] = TARGETS;
            const MODELS: &'static [Model<Toy>] = $models;
            const MASTERS: &'static [Master<Toy>] = $masters;
            const CONNECTIONS: &'static [Connection<Self>] = $connections;
        }

        impl Consumer<$name> for Wire {
            type Value = Digital;
            const MODEL: Option<ModelId> = Some(ModelId::Target(SOURCE));
            const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.input;
            const REACTION: fn(&mut Toy, &mut View<'_>, Change<Digital>) = |_, _, _| {};
        }
    };
}

const MODEL: &[Model<Toy>] = &[Model::at(&[SOURCE], |_, _, _| {})];
const MASTER: &[Master<Toy>] = &[Master {
    target: SOURCE,
    wake: |_, _, _| None,
    answer: |_, _, _, _| None,
}];
chip!(Bare, &[], &[], &[]);
chip!(Woken, MODEL, &[], &[]);
chip!(Wired, &[], &[], &[Connection::of::<FromSource, 0, Wire>()]);
chip!(Both, MODEL, &[], &[Connection::of::<FromSource, 0, Wire>()]);
chip!(Mastered, &[], MASTER, &[]);
// The model is the routine's: its wake-up stores `MOVS r0, #7`.
chip!(
    Stamped,
    &[Model::at(&[STAMP], |_, view, _| {
        let _ = view.store(0, Width::W16, u32::from(movs(7)));
    })],
    &[],
    &[]
);

/// `BLX r5` (T1, §C2.4.27), `STR r1, [r7, #0x30]` (T1, §C2.4.224), `LDR r3, [r2]` (T1, §C2.4.78), `STR r3, [r2]`
/// (T1, §C2.4.224), `BX lr` (T1, §C2.4.29).
const BLX_R5: u16 = 0x47A8;
const STR_R1_R7: u16 = 0x6339;
const LDR: u16 = 0x6813;
const STR: u16 = 0x6013;
const BX_LR: u16 = 0x4770;

/// The pc of the access that faults.
const FAULTS: u32 = CODE + 6;

/// The machine of `C` before the program: the routine at `base`, `MOVS r0, #1; BX lr`, called, changed to `MOVS r0, #7`
/// by a store at `stamp` past `base`, called again, then `access` at `at`.
fn machine<C: Chip<State = Toy>>((base, stamp): (u32, u32), (access, at): (u16, u32)) -> Timed<C> {
    let mut bus = Bus::<C>::new(Toy {
        out: Outputs::new([Digital::LOW]),
        input: Input::new(Digital::LOW),
    });
    let program = [BLX_R5, STR_R1_R7, BLX_R5, access, B_SELF];
    for (window, code) in [(CODE, &program[..]), (base, &[movs(1), BX_LR])] {
        let bytes: Vec<u8> = code.iter().flat_map(|half| half.to_le_bytes()).collect();
        bus.view_mut(window).expect("the window has bytes")[..bytes.len()].copy_from_slice(&bytes);
    }
    crate::timed_on(
        bus,
        &[
            (access!(r[1]), u32::from(movs(7))),
            (access!(r[2]), at),
            (access!(r[3]), u32::from(movs(9))),
            (access!(r[5]), base | 1),
            (access!(r[7]), base + stamp - 0x30),
        ],
    )
}

/// The end of `core`, run in steps of `step` cycles, its bus woken between two runs where a wake-up is due.
fn stopped<C: Chip>(translator: &mut Translator<Armv8m, C>, core: &mut Timed<C>, step: u64) -> End {
    let mut end = CoreState::Running;
    while end == CoreState::Running && core.now().get() < 10_000 {
        let deadline = core.now().get().saturating_add(step).min(10_000);
        end = crate::run(translator, core, deadline);
        let (now, head) = (core.instant(), core.bus().head());
        if head.is_some_and(|head| head <= now) {
            core.bus.wake(now, Instant::MAX);
        }
    }
    end
}

/// The program of [`machine`], in one run and in a run split at every cycle: the fault `kind` of its access, whose
/// `HardFault` handler halts; then the routine again, which gives `last`.
fn faults<C: Chip<State = Toy>>(
    (base, stamp): (u32, u32),
    (access, at): (u16, u32),
    kind: FaultKind,
    last: u32,
) {
    assert!(!Bus::<C>::READS_CHANGE);
    let by = if access == LDR {
        AccessKind::Read
    } else {
        AccessKind::Write
    };
    for step in [u64::MAX, 1] {
        let mut core = machine::<C>((base, stamp), (access, at));
        let mut translator = Translator::<Armv8m, C>::new().expect("the translator builds");
        let end = stopped(&mut translator, &mut core, step);
        assert_eq!(core.state().r[0], 7);
        let fault = Fault {
            kind,
            addr: at,
            access: by,
        };
        assert_eq!(end, core.faulted(FAULTS, fault));
        core.jump(base);
        let back = handler(vectors(FLASH_SIZE), 0);
        core.state_mut().lr = back | 1;
        assert_eq!(stopped(&mut translator, &mut core, step), halted(back));
        assert_eq!(core.state().r[0], last);
    }
}

/// Each access that faults on the chip `$chip`, as a module of tests.
macro_rules! cases {
    ($($name:ident: $chip:ty),*) => {$(
        mod $name {
            use super::*;

            #[test]
            fn a_load_nowhere() {
                faults::<$chip>((STAMP, 0x30), (LDR, NOWHERE), FaultKind::Bus, 7);
            }
            #[test]
            fn a_load_refused() {
                faults::<$chip>((STAMP, 0x30), (LDR, REFUSER), FaultKind::Bus, 7);
            }
            #[test]
            fn a_split_load_nowhere() {
                faults::<$chip>((STAMP, 0x30), (LDR, NOWHERE + 1), FaultKind::Bus, 7);
            }
            #[test]
            fn a_split_load_refused() {
                faults::<$chip>((STAMP, 0x30), (LDR, REFUSER + 1), FaultKind::Bus, 7);
            }
            #[test]
            fn a_split_load_whose_second_transfer_is_nowhere() {
                faults::<$chip>((STAMP, 0x30), (LDR, CODE + FLASH_SIZE - 2), FaultKind::Bus, 7);
            }
            #[test]
            fn a_split_load_whose_second_transfer_is_refused() {
                faults::<$chip>((STAMP, 0x30), (LDR, REFUSER - 2), FaultKind::Bus, 7);
            }
            #[test]
            fn a_split_load_into_the_device_region() {
                faults::<$chip>((EDGE, 0x30), (LDR, EDGE + 0x3E), FaultKind::Unaligned, 7);
            }
            #[test]
            fn a_store_nowhere() {
                faults::<$chip>((STAMP, 0x30), (STR, NOWHERE), FaultKind::Bus, 7);
            }
            #[test]
            fn a_store_refused() {
                faults::<$chip>((STAMP, 0x30), (STR, REFUSER), FaultKind::Bus, 7);
            }
            #[test]
            fn a_split_store_nowhere() {
                faults::<$chip>((STAMP, 0x30), (STR, NOWHERE + 1), FaultKind::Bus, 7);
            }
            #[test]
            fn a_split_store_refused() {
                faults::<$chip>((STAMP, 0x30), (STR, REFUSER + 1), FaultKind::Bus, 7);
            }
            #[test]
            fn a_split_store_whose_first_transfer_changes_code_and_whose_second_is_refused() {
                faults::<$chip>((STAMP, 0x30), (STR, REFUSER - 2), FaultKind::Bus, 9);
            }
            #[test]
            fn a_split_store_that_changes_code_into_the_device_region() {
                faults::<$chip>((EDGE, 0x30), (STR, EDGE + 0x3E), FaultKind::Unaligned, 9);
            }
        }
    )*};
}

cases!(bare: Bare, woken: Woken, wired: Wired, both: Both, mastered: Mastered);

/// The record is a wake-up's before the run, not a store's callback in it.
#[test]
fn a_load_nowhere_after_a_wake_up_that_changed_code() {
    faults::<Stamped>((STAMP, 0x34), (LDR, NOWHERE), FaultKind::Bus, 7);
}

/// A producer of plain bytes: its last word's write is a callback, and no read is.
struct Written;

impl MemoryView for Written {
    const SIZE: u32 = 0x10;
    const BACKED: u32 = 0x10;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0xC,
        end: 0x10,
        read: false,
        write: true,
    }];

    fn read(&mut self, view: &mut View<'_>, _: usize, a: Access) -> Result<u32, BusFault> {
        view.load(a.offset(), a.width())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Ok(())
    }
}

const PRODUCER: u32 = 0x3000_1000;

/// A chip whose one connection leads from the producer to the routine's window: its reaction stores `MOVS r0, #5` at
/// `AT`.
struct Pending<const AT: u32>;

/// The producer's output, its line.
struct FromProducer;

impl<const AT: u32> Producer<Pending<AT>> for FromProducer {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(PRODUCER));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |toy| &mut toy.out;
}

struct Rewrites;

impl<const AT: u32> Chip for Pending<AT> {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = &[
        target!(CODE, Flash<FLASH_SIZE>, Flash::<FLASH_SIZE>),
        target!(RAM, Ram<0x100>, Ram::<0x100>),
        target!(STAMP, Stamp, Stamp),
        target!(PRODUCER, Written, Written),
    ];
    const CONNECTIONS: &'static [Connection<Self>] =
        &[Connection::of::<FromProducer, 0, Rewrites>()];
}

impl<const AT: u32> Consumer<Pending<AT>> for Rewrites {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(STAMP));
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.input;
    const REACTION: fn(&mut Toy, &mut View<'_>, Change<Digital>) = |_, view, _| {
        let _ = view.store(AT, Width::W16, u32::from(movs(5)));
    };
}

/// The routine changed by a store, as in [`machine`]; then host code sets the output without a delivery
/// (`Bus::state_mut`), and an unaligned load of the producer delivers it. The reaction changes the routine again, on a
/// chip whose loads pass no exit, after a flush that dropped the block of the store's: the load completes, and the
/// routine called after it is the new one.
#[test]
fn a_split_load_that_delivers_a_pending_output_changes_code_and_patches_no_dropped_exit() {
    const { assert!(!Bus::<Pending<0>>::READS_CHANGE) };
    let mut core = machine::<Pending<0>>((STAMP, 0x30), (B_SELF, PRODUCER + 1));
    let program: Vec<u8> = [BLX_R5, LDR, BLX_R5, B_SELF]
        .iter()
        .flat_map(|half| half.to_le_bytes())
        .collect();
    let flash = core.bus_mut().view_mut(CODE).expect("the flash has bytes");
    flash[0x20..][..program.len()].copy_from_slice(&program);
    let mut translator = Translator::new().expect("the translator builds");
    crate::run(&mut translator, &mut core, 1_000);
    assert_eq!(core.state().r[0], 7);
    core.bus_mut().state_mut().out.set(0, Digital::HIGH);
    core.jump(CODE + 0x20);
    crate::run(&mut translator, &mut core, 2_000);
    assert_eq!((core.state().pc, core.state().r[0]), (CODE + 0x26, 5));
}

/// `STR r3, [r2]` (T1, §C2.4.224) of an unaligned word in the RAM, which holds no code, and `B` back to it (T2,
/// §C2.4.19): the store changes no code and patches nothing, so the loop stays in its chained block.
#[test]
fn a_split_store_that_changes_no_code_keeps_its_loop_in_the_block() {
    let mut bus = Bus::<Woken>::new(Toy {
        out: Outputs::new([Digital::LOW]),
        input: Input::new(Digital::LOW),
    });
    let program = [STR, 0xE7FD].map(u16::to_le_bytes).concat();
    bus.view_mut(CODE).expect("the flash has bytes")[..4].copy_from_slice(&program);
    let regs = [(access!(r[2]), RAM + 1), (access!(r[3]), 0x0102_0304)];
    let mut core = crate::timed_on(bus, &regs);
    let mut translator = Translator::new().expect("the translator builds");
    assert_eq!(
        crate::run(&mut translator, &mut core, 10_000),
        CoreState::Running
    );
    // The first entry, the one after the back edge's patch, and the stepping version's at the run's end.
    assert_eq!(stats(&translator).entries, 3);
}
