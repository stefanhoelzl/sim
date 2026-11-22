//! Unit tests of [`Machine`]'s switches.

use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_periph::{Freq, Size};
use sim_periph_generic::FixedClock;

use sim_profile::{Counter, RunCounts};

use crate::{BusMatrix, Component, Composite, Machine, Memory, MemoryBlock};
use stored::Stored;

/// A CPU with its clock and 4 KiB of flash, on a matrix that attaches both of the core's ports.
#[derive(Composite)]
struct Cpu4k {
    hclk: FixedClock,
    cpu: CortexM,
    matrix: BusMatrix,
    flash: MemoryBlock,
}

/// A CPU with 4 KiB of flash.
pub(super) fn machine() -> Machine {
    recorded(crate::Recorder::off())
}

/// [`machine`] built with `recorder`.
pub(super) fn recorded(recorder: crate::Recorder) -> Machine {
    let mut options = crate::BuildOptions::new();
    options.profiler(recorder);
    Machine::build_with(&cpu4k(), options).unwrap()
}

#[test]
fn a_boxed_description_builds_the_machine_of_the_description_in_the_box() {
    let boxed: Box<dyn Component> = Box::new(cpu4k());
    let m = Machine::build(&boxed).unwrap();
    assert!(m.find::<CortexM>("cpu").is_some(), "the core");
    assert!(m.find::<FixedClock>("hclk").is_some(), "its clock");
}

fn cpu4k() -> Cpu4k {
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).unwrap())
        .build();
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let matrix = BusMatrix::new();
    matrix.input(cpu.port(CorePort::CAhb));
    matrix.input(cpu.port(CorePort::SAhb));
    let flash = MemoryBlock::new(Memory::flash(0x1000));
    hclk.clock().to(cpu.processor_clock());
    matrix.output(0x0800_0000..0x0800_1000).to(&flash);
    Cpu4k {
        hclk,
        cpu,
        matrix,
        flash,
    }
}

/// The start learns the page view of the one placement of guest memory, a flash fast for loads after it, and counts
/// nothing else of the cache.
#[test]
fn the_start_learns_the_page_view_of_guest_memory() {
    let mut m = recorded(crate::Recorder::counting());
    let cache = |m: &mut Machine| {
        let c = m.profiler().counts();
        let mut cache = RunCounts::default();
        for k in &Counter::ALL[12..15] {
            cache.0[k.index()] = c[*k];
        }
        cache
    };
    let mut page_learn = RunCounts::default();
    page_learn.0[Counter::CachePageLearns.index()] = 1;
    assert_eq!(
        cache(&mut m),
        page_learn,
        "the start learns the page view of the one placement of guest memory"
    );
    let flash = 0x0800_0000 >> 12;
    // A plain output of flash teaches its pages fast for loads, and its stores stay slow (`learn_plain_run`: fast
    // for stores only where the memory is writable).
    assert!(
        m.sys.sh.state.book.cache.bits(flash) == sim_engine::PageBits::SlowStore,
        "flash is fast for loads after the start"
    );
}

/// `DHCSR`, `DCRSR` and `DCRDR` [DDI0553 rB.z §D1.2.34 p.1513] [DDI0553 rB.z §D1.2.39 p.1531].
const DHCSR: u32 = 0xE000_EDF0;
const DCRSR: u32 = 0xE000_EDF4;
const DCRDR: u32 = 0xE000_EDF8;
/// `DCRSR.REGWnR`.
const REGWNR: u32 = 1 << 16;

/// A debugger word access at `addr` (a read, or a write of `value`), as a probe makes it.
fn debug(m: &mut Machine, addr: u32, value: Option<u32>) -> u32 {
    m.with_cx(|sys, cx| sys.debug(cx, (addr, Size::Word), value))
        .unwrap()
}

/// core-machine.md "The run loop", debug.md "Run control": a debugger's `DCRSR` write to the halted core transfers the
/// register before the debugger's next access, on the guest registers lent beside the core; outside Debug state it
/// transfers nothing.
#[test]
fn a_debugger_transfers_registers_of_the_halted_core_at_once() {
    let mut m = machine();
    debug(&mut m, DCRDR, Some(0x1234));
    debug(&mut m, DCRSR, Some(REGWNR));
    assert_eq!(
        m.core::<CortexM>().unwrap().registers().r[0],
        0,
        "not halted: nothing transferred"
    );
    debug(&mut m, DHCSR, Some(0xA05F_0003));
    let exit = m.run_for(sim_periph::SimDuration::from_ps(1_000_000));
    assert_eq!(exit.unwrap(), crate::Exit::Halted);
    debug(&mut m, DCRSR, Some(REGWNR));
    assert_eq!(m.core::<CortexM>().unwrap().registers().r[0], 0x1234);
    debug(&mut m, DCRSR, Some(14));
    assert_eq!(debug(&mut m, DCRDR, None), 0xFFFF_FFFF, "LR after reset");
}

/// debug.md "Run control": a halting step (`DHCSR` with `C_STEP` set and `C_HALT` clear [DDI0553 rB.z §D1.2.34
/// p.1513]) runs one instruction of the halted core, which halts again after it.
#[test]
fn a_halting_step_runs_one_instruction_and_halts_again() {
    const NOPS: [u8; 4] = [0x00, 0xBF, 0x00, 0xBF];
    let mut m = machine();
    assert!(m.write_memory(0x0800_0000, &NOPS));
    debug(&mut m, DHCSR, Some(0xA05F_0003));
    let ms = sim_periph::SimDuration::from_ps(1_000_000_000);
    assert_eq!(m.run_for(ms).unwrap(), crate::Exit::Halted);
    for (reg, value) in [(15, 0x0800_0000), (16, 0x0100_0000)] {
        debug(&mut m, DCRDR, Some(value));
        debug(&mut m, DCRSR, Some(REGWNR | reg));
    }
    debug(&mut m, DHCSR, Some(0xA05F_0005));
    assert_eq!(m.run_for(ms).unwrap(), crate::Exit::Halted);
    debug(&mut m, DCRSR, Some(15));
    assert_eq!(debug(&mut m, DCRDR, None), 0x0800_0002, "one nop ran");
}

/// The tools' peek reads a register window only: a word of guest memory has no register (`None`, as where nothing
/// is placed), and a register of the core's window reads through its read view.
#[test]
fn a_peek_reads_a_register_and_nothing_in_guest_memory() {
    let m = machine();
    assert_eq!(m.peek(0x0800_0000, Size::Word), None, "the flash");
    assert_eq!(m.peek(0x0010_0000, Size::Word), None, "nothing placed");
    assert_eq!(
        m.peek(0xE000_ED00, Size::Word),
        Some(0x411F_D210),
        "CPUID of the Cortex-M33"
    );
}

/// The transfer is a handler of the core only while it is halted: a debugger's memory access to a running core
/// runs no handler of it (`Book::changed` stays clear).
#[test]
fn a_debugger_memory_access_to_a_running_core_runs_no_core_handler() {
    let mut m = machine();
    m.sys.sh.state.book.changed = false;
    debug(&mut m, 0x0800_0000, None);
    assert!(!m.sys.sh.state.book.changed);
}

/// The calls of the samples of `m`'s profile with exactly the frames `names`.
fn calls_of(m: &mut Machine, names: &[&str]) -> u64 {
    let profile = m.profiler().collect();
    profile
        .samples()
        .filter(|(stack, _)| {
            let frames = stack.frames.iter().map(|f| f.name.as_str());
            frames.eq(names.iter().copied())
        })
        .map(|(_, values)| u64::try_from(values[1]).unwrap())
        .sum()
}

/// profiling.md "Roots": a halted core's wait is rooted at `idle`, not at the stopped core's PC.
#[test]
fn a_halted_core_is_idle_time() {
    let mut m = recorded(crate::Recorder::full());
    debug(&mut m, DHCSR, Some(0xA05F_0003));
    let exit = m.run_for(sim_periph::SimDuration::from_ps(1_000_000));
    assert_eq!(exit.unwrap(), crate::Exit::Halted);
    assert!(calls_of(&mut m, &["idle", "reconcile"]) > 0);
}

/// A probe that handles every event and does nothing.
struct Quiet;

impl sim_types::Probe for Quiet {
    fn on_event(
        &mut self,
        _: sim_types::DebugEvent<'_>,
        _: &mut dyn sim_types::DebugAccess,
    ) -> sim_types::ProbeAction {
        sim_types::ProbeAction::Continue
    }
}

/// A probe that keeps the host requests it gets.
#[derive(Default)]
struct Requests(Vec<Vec<u8>>);

impl sim_types::Probe for Requests {
    fn on_event(
        &mut self,
        ev: sim_types::DebugEvent<'_>,
        _: &mut dyn sim_types::DebugAccess,
    ) -> sim_types::ProbeAction {
        if let sim_types::DebugEvent::HostRequest(bytes) = ev {
            self.0.push(bytes.to_vec());
        }
        sim_types::ProbeAction::Continue
    }
}

/// `Machine::host_request`: a logged host request reaches its probe at the next step of a run, in the order of the
/// log, on a machine that records nothing.
#[test]
fn host_requests_reach_their_probe_in_the_order_of_the_log() {
    let mut options = crate::BuildOptions::new();
    let probe = options.probe(Requests::default());
    let mut m = Machine::build_with(&cpu4k(), options).unwrap();
    m.host_request(probe, b"one");
    m.host_request(probe, b"two");
    let seen = |m: &Machine| m.probe::<Requests>(probe).unwrap().0.clone();
    assert!(seen(&m).is_empty(), "not before a run");
    m.run_for(sim_periph::SimDuration::from_ps(10_000)).unwrap();
    assert_eq!(seen(&m), [b"one".to_vec(), b"two".to_vec()]);
}

/// profiling.md "Roots": the wait for a host request to reach its probe is rooted at `idle` too.
#[test]
fn a_host_request_is_idle_time() {
    let mut options = crate::BuildOptions::new();
    let probe = options.probe(Quiet);
    options.profiler(crate::Recorder::full());
    let mut m = Machine::build_with(&cpu4k(), options).unwrap();
    m.host_request(probe, b"go");
    m.run_for(sim_periph::SimDuration::from_ps(10_000)).unwrap();
    assert!(calls_of(&mut m, &["idle", "reconcile"]) > 0);
}

/// The register list of a [`Stored`]: `WORD` (0x0), a storage word.
macro_rules! stored_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            WORD @ 0x0 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A model with one storage word.
#[sim_regs_macro::model(regs = stored_regs)]
pub mod stored {
    /// The description of the storage word.
    pub struct Stored {}

    struct Model {}

    impl Model {
        /// The storage word.
        pub(crate) fn word(&self) -> u32 {
            *self.word.v
        }
    }
}

/// [`Cpu4k`] with a [`Stored`] model at `0x4000_0000`.
#[derive(Composite)]
struct WithStored {
    chip: Cpu4k,
    stored: Stored,
}

/// Two word stores of 5 to the [`Stored`] model's word at `0x4000_0000`, then a spin loop, at the flash's base:
/// the vectors (the stack, the reset at the code), then `movs r0, #1`, `lsls r0, r0, #30`, `movs r1, #5`,
/// `str r1, [r0]` twice, `b .`.
const TWO_STORES: [u16; 10] = [
    0x1000, 0x2000, 0x0009, 0x0800, 0x2001, 0x0780, 0x2105, 0x6001, 0x6001, 0xE7FE,
];

/// A counting machine of [`WithStored`] with `code` at the flash's base.
pub(super) fn with_stored(code: &[u16]) -> Machine {
    let chip = cpu4k();
    let stored = Stored::default();
    chip.matrix.output(0x4000_0000..0x4000_0400).to(&stored);
    let mut options = crate::BuildOptions::new();
    options.profiler(crate::Recorder::counting());
    let mut m = Machine::build_with(&WithStored { chip, stored }, options).unwrap();
    let image: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    assert!(m.write_memory(0x0800_0000, &image));
    m
}

/// mmio.md "Register image": the place of a word store whose word has a store entry of the register image tries
/// the store kind (`crate::path::learn_place_kind`), so the store kind is set at once, and the second store is
/// inline: one call, one kind flip.
#[test]
fn a_word_store_to_a_storage_word_sets_its_store_kind_at_once() {
    let mut m = with_stored(&TWO_STORES);
    m.run_for(sim_periph::SimDuration::from_ps(100_000_000))
        .unwrap();
    let counts = m.profiler().counts();
    assert_eq!(
        (counts[Counter::Mmio], counts[Counter::KindFlips]),
        (1, 1),
        "the first store a call, the second inline"
    );
    let handle = m.find::<Stored>("stored").unwrap();
    assert_eq!(m.model(handle).word(), 5);
}

/// A probe that writes 5 to the [`Stored`] word at each `Attached`, the value [`TWO_STORES`] leaves there.
struct Rewrites;

impl sim_types::Probe for Rewrites {
    fn on_event(
        &mut self,
        ev: sim_types::DebugEvent<'_>,
        t: &mut dyn sim_types::DebugAccess,
    ) -> sim_types::ProbeAction {
        if matches!(ev, sim_types::DebugEvent::Attached) {
            t.write_word(0x4000_0000, 5).unwrap();
        }
        sim_types::ProbeAction::Pass
    }
}

/// snapshots.md "Restoring" step 8: a probe's access at the re-attach of a restore is part of the restore, so it
/// takes no place in the order of the restore instant, and the slot's state is the snapshot's; the same access
/// outside a restore (a debugger's write between runs) takes one. The value stays 5, so only the place can
/// differ.
#[test]
fn a_probe_access_of_a_restore_takes_no_place_and_one_outside_a_restore_does() {
    let chip = cpu4k();
    let stored = Stored::default();
    chip.matrix.output(0x4000_0000..0x4000_0400).to(&stored);
    let mut options = crate::BuildOptions::new();
    options.probe(Rewrites);
    let mut m = Machine::build_with(&WithStored { chip, stored }, options).unwrap();
    let image: Vec<u8> = TWO_STORES.iter().flat_map(|h| h.to_le_bytes()).collect();
    assert!(m.write_memory(0x0800_0000, &image));
    m.run_for(sim_periph::SimDuration::from_ps(100_000_000))
        .unwrap();
    let slot = m.find::<Stored>("stored").unwrap().slot();
    let saved = m.slot(slot).save_state();
    let snapshot = m.snapshot().unwrap();
    m.restore(&snapshot).unwrap();
    assert_eq!(
        m.slot(slot).save_state(),
        saved,
        "restored, the re-attach's write took no place"
    );
    let written = m.with_cx(|sys, cx| sys.debug(cx, (0x4000_0000, Size::Word), Some(5)));
    assert_eq!(written, Ok(0), "a write answers 0");
    assert_eq!(m.model(m.find::<Stored>("stored").unwrap()).word(), 5);
    assert_ne!(
        m.slot(slot).save_state(),
        saved,
        "a debugger's write between runs takes a place"
    );
}
