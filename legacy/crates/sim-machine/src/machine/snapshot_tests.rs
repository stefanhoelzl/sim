//! Unit tests of machine snapshots: quiet points only, the description check, and a refused restore changes
//! nothing.

use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_periph::{Freq, SampledInputs, SimDuration, Size};
use sim_periph_generic::FixedClock;

use crate::machine::join_tests::pinned::Pinned as LonePin;
use crate::{
    BusMatrix, Composite, HostPin, Interest, Machine, Memory, MemoryBlock, PinNet, SnapshotError,
    Tap,
};
use echo::Echo;
use sim_iface::Drive;

/// The register list of an [`Echo`]: a write to `SET` raises its level.
macro_rules! echo_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            SET @ 0x0 reset 0x0 { V @ 0 rw; }
        } }
    };
}

/// Counts the reactions of its sampled input `echo`, which its own value output `level` drives; a write to `SET`
/// raises the level, so the reaction is deferred to the input's sampling after the write's instant (a register
/// access never masters the bus).
#[sim_regs_macro::model(regs = echo_regs)]
pub mod echo {
    use sim_periph::{Level, Sampled, State};

    /// The echo's description.
    pub struct Echo {}

    struct Model {
        pub echo: Sampled<Level>,
        high: State<bool>,
        reacted: State<u32>,
    }

    impl Model {
        #[write(SET)]
        fn set(&mut self) {
            *self.high = true;
        }

        /// The level `SET` raised.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn level(&self) -> Level {
            Level::from(*self.high)
        }

        #[on(echo)]
        fn echoed(&mut self) {
            *self.reacted += 1;
        }

        /// The reactions of `echo`.
        pub(crate) fn reacted(&self) -> u32 {
            *self.reacted
        }
    }
}

/// Where the echo's registers are.
const DEV: u32 = 0x4000_0000;

/// The bus matrix of a test board, which attaches both of `cpu`'s ports.
fn matrix(cpu: &CortexM) -> BusMatrix {
    let matrix = BusMatrix::new();
    matrix.input(cpu.port(CorePort::CAhb));
    matrix.input(cpu.port(CorePort::SAhb));
    matrix
}

/// A CPU with its clock, flash of `flash` bytes, and the echo.
#[derive(Composite)]
struct Board {
    hclk: FixedClock,
    cpu: CortexM,
    matrix: BusMatrix,
    flash: MemoryBlock,
    dev: Echo,
}

fn board(size: u32) -> Machine {
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).unwrap())
        .build();
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let matrix = matrix(&cpu);
    let flash = MemoryBlock::new(Memory::flash(size));
    let dev = Echo::default();
    hclk.clock().to(cpu.processor_clock());
    dev.level().to(dev.echo());
    matrix.output(0x0800_0000..0x0800_0000 + size).to(&flash);
    matrix.output(DEV..DEV + 0x400).to(&dev);
    Machine::build(&Board {
        hclk,
        cpu,
        matrix,
        flash,
        dev,
    })
    .unwrap()
}

fn reacted(m: &Machine) -> u32 {
    m.model(m.find::<Echo>("dev").unwrap()).reacted()
}

#[test]
fn a_snapshot_is_refused_while_a_deferred_input_reaction_is_pending() {
    let mut m = board(0x1000);
    m.run_for(SimDuration::from_ps(5)).unwrap();
    let before = reacted(&m);
    // A debugger's write between runs (as while the core is halted): its instant has not run.
    let written = m.with_cx(|sys, cx| sys.debug(cx, (DEV, Size::Word), Some(1)));
    assert_eq!(written, Ok(0));
    assert_eq!(
        m.sys.sh.state.book.agenda.next(),
        None,
        "the reaction waits for the sampling the write's commit places"
    );
    match m.snapshot() {
        Err(SnapshotError::NotQuiet(t)) => assert_eq!(t, m.now()),
        other => panic!("{other:?}"),
    }
    let written_at = m.now();
    m.run_for(SimDuration::ZERO).unwrap();
    assert_eq!(
        m.sys.sh.state.book.agenda.next().map(|(at, _)| at),
        Some(written_at + SimDuration::from_ps(1)),
        "committed: the root-sampled input reacts 1 ps after the write"
    );
    assert!(
        m.snapshot().is_ok(),
        "a sampling in flight is snapshot state"
    );
    m.run_for(SimDuration::from_ps(1)).unwrap();
    assert_eq!(
        (before, reacted(&m)),
        (0, 1),
        "the input reacted in the next run"
    );
    assert!(m.snapshot().is_ok());
}

/// A damage to a snapshot, given the number of the machine's slots.
type Damage = fn(&mut super::Snapshot, u32);

/// A snapshot with the machine's fingerprint whose parts are not the machine's is refused before anything is
/// restored: one damage each.
#[test]
fn a_snapshot_whose_parts_are_not_the_machines_is_refused_and_changes_nothing() {
    let mut m = board(0x1000);
    m.run_for(SimDuration::from_ps(3)).unwrap();
    let snapshot = m.snapshot().unwrap();
    m.run_for(SimDuration::from_ps(4)).unwrap();
    let now = m.now();
    let slots = u32::try_from(m.names.slots().len()).unwrap();
    let cases: [(&str, Damage); 6] = [
        ("a slot more", |s, _| s.slots.push(Vec::new())),
        ("a slot less", |s, _| drop(s.slots.pop())),
        ("a net more", |s, _| s.nets.push(Vec::new())),
        ("a lone pin resolution more", |s, _| {
            s.resolutions.push(sim_periph::Instant::ZERO);
        }),
        ("a sampling of a slot past the last", |s, slots| {
            s.sampled
                .push((slots, sim_periph::SampledInputs::default()));
        }),
        ("a sampling of the last slot", |s, slots| {
            s.sampled
                .push((slots - 1, sim_periph::SampledInputs::default()));
        }),
    ];
    for (what, damage) in &cases[..5] {
        let mut damaged = snapshot.clone();
        damage(&mut damaged, slots);
        assert!(
            matches!(m.restore(&damaged), Err(SnapshotError::Mismatch)),
            "{what}"
        );
        assert_eq!(m.now(), now, "{what}: nothing restored");
    }
    let mut last = snapshot.clone();
    (cases[5].1)(&mut last, slots);
    m.restore(&last).unwrap();
    assert_eq!(
        m.now(),
        snapshot.now(),
        "a sampling of a slot of the machine fits"
    );
}

/// The samplings in flight fit only as the machine's own: of its slots, each once and in slot order, each of a port
/// its slot's model samples. A sampling of the echo's input moved to the clock's slot (a model with no sampled input)
/// would place an entry the clock has not; refused, nothing is restored.
#[test]
fn a_sampling_of_a_port_the_slots_model_does_not_sample_is_refused() {
    let mut m = board(0x1000);
    m.run_for(SimDuration::from_ps(5)).unwrap();
    let written = m.with_cx(|sys, cx| sys.debug(cx, (DEV, Size::Word), Some(1)));
    assert_eq!(written, Ok(0));
    m.run_for(SimDuration::ZERO).unwrap();
    let snapshot = m.snapshot().unwrap();
    let slot_of = |name| m.names.slots().iter().position(|n| n == name).unwrap();
    let (dev, hclk) = (slot_of("dev"), slot_of("hclk"));
    assert!(hclk < dev);
    let [(slot, inputs)] = &snapshot.sampled[..] else {
        panic!("one sampling in flight: {:?}", snapshot.sampled)
    };
    assert_eq!(*slot as usize, dev, "the echo's");
    m.run_for(SimDuration::from_ps(4)).unwrap();
    let now = m.now();
    let at = |s: usize, inputs: &SampledInputs| (u32::try_from(s).unwrap(), inputs.clone());
    let none = SampledInputs::default();
    let cases = [
        ("on the clock's slot", vec![at(hclk, inputs)]),
        ("on the core's slot", vec![at(0, inputs)]),
        ("twice", vec![at(dev, inputs), at(dev, inputs)]),
        ("out of slot order", vec![at(dev, inputs), at(hclk, &none)]),
    ];
    for (what, sampled) in cases {
        let mut damaged = snapshot.clone();
        damaged.sampled = sampled;
        assert!(
            matches!(m.restore(&damaged), Err(SnapshotError::Mismatch)),
            "{what}"
        );
        assert_eq!(m.now(), now, "{what}: nothing restored");
    }
    let mut ordered = snapshot.clone();
    ordered.sampled = vec![at(hclk, &none), at(dev, inputs)];
    m.restore(&ordered).unwrap();
    assert_eq!(m.now(), snapshot.now(), "the machine's own samplings fit");
}

#[test]
fn a_snapshot_of_another_description_is_refused() {
    let mut small = board(0x1000);
    let mut large = board(0x2000);
    let snapshot = small.snapshot().unwrap();
    assert!(matches!(
        large.restore(&snapshot),
        Err(SnapshotError::Mismatch)
    ));
    assert!(matches!(
        crate::machine::tests::machine().restore(&snapshot),
        Err(SnapshotError::Mismatch)
    ));
    small.restore(&snapshot).unwrap();
}

/// The core part `core` with the bytes of the core's instance (the first field, a byte string: its length as a
/// varint, then its bytes) left empty, so the part reads back and the instance in it does not.
fn without_core_instance(core: &[u8]) -> Vec<u8> {
    let (mut len, mut shift, mut at) = (0_usize, 0, 0);
    loop {
        let byte = core[at];
        len |= usize::from(byte & 0x7F) << shift;
        (shift, at) = (shift + 7, at + 1);
        if byte & 0x80 == 0 {
            break;
        }
    }
    [&[0][..], &core[at + len..]].concat()
}

#[test]
fn a_part_that_does_not_read_back_is_refused_and_changes_nothing() {
    let mut m = board(0x1000);
    m.run_for(SimDuration::from_ps(3)).unwrap();
    let snapshot = m.snapshot().unwrap();
    m.run_for(SimDuration::from_ps(4)).unwrap();
    let now = m.now();
    let refused = |m: &mut Machine, damaged: &super::Snapshot| match m.restore(damaged) {
        Err(SnapshotError::State(e)) => e.what,
        other => panic!("{other:?}"),
    };
    let mut slot = snapshot.clone();
    let dev = m.names.slots().iter().position(|n| n == "dev").unwrap();
    slot.slots[dev - 1] = vec![0xFF; 3];
    assert_eq!(
        refused(&mut m, &slot),
        std::any::type_name::<sim_periph::Level>(),
        "the first value of the slot's state, its `echo` input's, does not read back"
    );
    let mut core = snapshot.clone();
    core.core.truncate(3);
    assert!(refused(&mut m, &core).contains("CorePart"));
    // The core part of a machine with more flash, under this machine's fingerprint.
    let mut memory = snapshot.clone();
    memory.core = board(0x2000).snapshot().unwrap().core;
    assert_eq!(refused(&mut m, &memory), "guest memory");
    let mut instance = snapshot.clone();
    instance.core = without_core_instance(&snapshot.core);
    let what = refused(&mut m, &instance);
    assert_eq!(
        what,
        std::any::type_name::<sim_periph::Anchored<sim_periph::Clock>>(),
        "the core part reads back, the first value of the core's instance, its clock's, does not"
    );
    assert_eq!(m.now(), now, "nothing restored");
    m.restore(&snapshot).unwrap();
    assert_eq!(m.now(), snapshot.now());
}

/// A CPU with its clock, flash, a host pin in a net, and a lone pin (a `#[model]` pin in no net).
#[derive(Composite)]
struct Pinned {
    hclk: FixedClock,
    cpu: CortexM,
    matrix: BusMatrix,
    flash: MemoryBlock,
    button: HostPin<Drive>,
    lone: LonePin,
}

/// A machine of [`Pinned`]: one pin net (`btn`) and one lone pin.
fn pinned() -> Machine {
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).unwrap())
        .build();
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let matrix = matrix(&cpu);
    let flash = MemoryBlock::new(Memory::flash(0x1000));
    hclk.clock().to(cpu.processor_clock());
    matrix.output(0x0800_0000..0x0800_1000).to(&flash);
    let button = HostPin::new();
    button.join(&PinNet::new("btn"));
    let pinned = Pinned {
        hclk,
        cpu,
        matrix,
        flash,
        button,
        lone: LonePin::of(Drive::Weak(sim_periph::Level::High)),
    };
    Machine::build(&pinned).unwrap()
}

/// A snapshot with fewer net states or fewer lone pin resolutions than the machine has is refused before anything
/// is restored, as one with more is.
#[test]
fn a_snapshot_with_a_net_or_a_lone_pin_less_is_refused() {
    let mut m = pinned();
    let snapshot = m.snapshot().unwrap();
    assert_eq!((snapshot.nets.len(), snapshot.resolutions.len()), (1, 1));
    m.run_for(SimDuration::from_ps(4)).unwrap();
    let now = m.now();
    let cases: [(&str, Damage); 2] = [
        ("a net less", |s, _| s.nets.clear()),
        ("a lone pin resolution less", |s, _| s.resolutions.clear()),
    ];
    for (what, damage) in cases {
        let mut damaged = snapshot.clone();
        damage(&mut damaged, 0);
        assert!(
            matches!(m.restore(&damaged), Err(SnapshotError::Mismatch)),
            "{what}"
        );
        assert_eq!(m.now(), now, "{what}: nothing restored");
    }
    m.restore(&snapshot).unwrap();
    assert_eq!(m.now(), snapshot.now());
}

#[test]
fn a_net_state_that_does_not_read_back_is_refused() {
    let mut m = pinned();
    let mut damaged = m.snapshot().unwrap();
    // A net state ends with its pending host inputs: none (length 0). A length of 5 has no inputs to read.
    let net = &mut damaged.nets[0];
    assert_eq!(net.last(), Some(&0));
    *net.last_mut().unwrap() = 5;
    match m.restore(&damaged) {
        Err(SnapshotError::State(e)) => assert!(e.what.contains("NetState"), "{e}"),
        other => panic!("{other:?}"),
    }
    let snapshot = m.snapshot().unwrap();
    m.restore(&snapshot).unwrap();
    assert_eq!(m.snapshot().unwrap().nets, snapshot.nets);
}

/// Taps are the host's: a tap added after the snapshot still observes after the restore.
#[test]
fn the_taps_stay_across_a_restore() {
    let mut m = board(0x1000);
    let snapshot = m.snapshot().unwrap();
    m.add_tap(Tap {
        range: DEV..DEV + 4,
        interest: Interest::Accesses,
        master: None,
    });
    m.restore(&snapshot).unwrap();
    let read = m.with_cx(|sys, cx| sys.debug(cx, (DEV, Size::Word), None));
    assert_eq!(read, Ok(0));
    assert_eq!(m.take_tap_hits().len(), 1);
}

#[test]
fn the_debug_form_shows_the_time_and_the_parts() {
    let snapshot = board(0x1000).snapshot().unwrap();
    let shown = format!("{snapshot:?}");
    assert!(
        shown.starts_with("Snapshot { system: SystemPart { now: Instant(0)"),
        "{shown}"
    );
    assert!(shown.contains("slots: 2"), "hclk and the echo: {shown}");
}

/// A store of 5 and one of 7 to the storage word at `0x4000_0000`, then a loop of loads of it, at the flash's base:
/// the vectors (the stack, the reset at the code), then `movs r0, #1`, `lsls r0, r0, #30`, `movs r1, #5`,
/// `str r1, [r0]`, `movs r1, #7`, `str r1, [r0]`, and the loop `ldr r2, [r0]`, `b` back to it.
const STORES_THEN_LOADS: [u16; 12] = [
    0x1000, 0x2000, 0x0009, 0x0800, 0x2001, 0x0780, 0x2105, 0x6001, 0x2107, 0x6001, 0x6802, 0xE7FD,
];

/// What a refused restore must leave: the kind bits of the stored word's load and store entries, the word in the
/// model's registered image, and the kind flips and `mmio`.
fn image_state(m: &mut Machine) -> ([u8; 2], u32, u64, u64) {
    let images = &m.sys.sh.state.book.cache.images;
    let kinds = [images.kinds(0), images.kinds(1)];
    let registered = m.registered_images();
    let (_, pages) = registered.iter().find(|(n, _)| *n == "stored").unwrap();
    let word = pages[0][0].word(0);
    let counts = m.profiler().counts();
    let counted = |c| counts[c];
    (
        kinds,
        word,
        counted(sim_profile::Counter::KindFlips),
        counted(sim_profile::Counter::Mmio),
    )
}

/// A refused restore changes nothing of the register image: the store kind and the load kind of a storage word
/// (the first store's learn and the first load's learn set them; the second store and every later load are
/// inline), the word the inline store wrote into the registered image, and the counts stay; the loads after it stay
/// inline (no call, no kind flip).
#[test]
fn a_refused_restore_leaves_the_kinds_the_image_words_and_the_inline_loads() {
    use sim_types::image::{KIND_LOAD, KIND_STORE};
    let mut m = crate::machine::tests::with_stored(&STORES_THEN_LOADS);
    let run = |m: &mut Machine| m.run_for(SimDuration::from_ps(100_000_000)).unwrap();
    run(&mut m);
    let set = image_state(&mut m);
    assert_eq!(set, ([KIND_LOAD, KIND_STORE], 7, 2, 2), "both kinds set");
    let mut damaged = m.snapshot().unwrap();
    let stored = m.names.slots().iter().position(|n| n == "stored").unwrap();
    damaged.slots[stored - 1] = vec![0xFF; 3];
    assert!(matches!(m.restore(&damaged), Err(SnapshotError::State(_))));
    assert_eq!(image_state(&mut m), set, "refused: nothing changed");
    run(&mut m);
    assert_eq!(image_state(&mut m), set, "the loads stay inline");
}
