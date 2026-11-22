//! The CPU's slow path (`System::cpu_access`) on a core whose ports a matrix attaches: the block-end rules of its
//! paths, the full path's and the place index's (mmio.md "Block end"), the booking of slow accesses with their reason
//! (profiling.md "MMIO and slow-path reasons"), the machine cells outside every operation's row, and the CPU position's
//! cycle times kept across runs (`System::cpu_time`, `System::access_time`).

use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_engine::PAGE_BITS;
use sim_periph::{BusError, CellRef, Covered, Freq, Instant, RegisterHost, Response, Size};
use sim_periph_generic::FixedClock;
use sim_profile::{AccessClass, Component, StackKey};
use sim_types::Ticks;

use crate::cache::Flips;
use crate::cells::MachineCell;
use crate::profiling::{CountingHooks, NoopHooks, ProfileHooks, RecordingHooks};
use crate::system::{Book, CpuAccess, Cx, System, whole_pages};
use crate::test_clocks::{driven, stopped};
use crate::{BusMatrix, Composite, Interest, Machine, Memory, MemoryBlock, Recorder, Tap};
use counter::Counter;
use writer::Writer;

/// The register list of a [`Counter`]: `DATA` storage behind a write method, `PRIV` for privileged accesses only,
/// `COUNT` a `&self` read method, `ALARM` a write method starting a timer.
macro_rules! test_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            DATA @ 0x0 reset 0x0 { V @ 0:32 rw; }
            PRIV @ 0x4 reset 0x0 { V @ 0:8 rw; }
            COUNT @ 0x8 reset 0x0 { V @ 0:32 ro; }
            ALARM @ 0xC reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// Counts the writes to `DATA` (read back through `COUNT`); `PRIV` refuses unprivileged accesses (an access rule);
/// `ALARM` starts a timer the written number of ps after the write.
#[sim_regs_macro::model(regs = test_regs)]
pub mod counter {
    use sim_periph::access::{NeutralAttrs, RegisterAccess};
    use sim_periph::time::{Stamp, Step};
    use sim_periph::{BusError, FieldWrite, SimDuration, State};

    /// The counter's description.
    pub struct Counter {}

    struct Model {
        writes: State<u32>,
        alarm: Stamp,
        alarms: State<u32>,
    }

    impl Model {
        /// `PRIV` only for privileged accesses.
        #[access(PRIV)]
        fn privileged_only(&self, attrs: &NeutralAttrs) -> RegisterAccess<BusError> {
            if attrs.is_privileged() {
                RegisterAccess::Allow
            } else {
                RegisterAccess::Refuse(BusError::Denied)
            }
        }

        #[read(COUNT.V)]
        fn count(&self) -> u32 {
            *self.writes
        }

        #[write(DATA.V)]
        fn data(&mut self, req: FieldWrite<CounterData, u32>) {
            *self.writes += 1;
            *self.data.v = req.written();
        }

        /// Starts the alarm the written number of ps after the write.
        #[write(ALARM.V)]
        fn alarm_written(&mut self, req: FieldWrite<CounterAlarm, u32>) {
            self.alarm
                .record_after(SimDuration::from_ps(u64::from(req.written())));
        }

        #[on(Step::events(&self.alarm))]
        fn alarm(&mut self) {
            *self.alarms += 1;
        }
    }
}

/// The register list of a [`Writer`]: one plain word.
macro_rules! writer_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            REG @ 0x0 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A deferred writer whose master port reaches [`RAM`]: the tests ask its register host for grants.
#[sim_regs_macro::model(regs = writer_regs)]
pub mod writer {
    use sim_periph::{Bus, CatchUpRequest, Deferral, State};

    /// The writer.
    pub struct Writer {}

    impl sim_periph::middleware::MasterPorts for Model {
        type Port = ();
    }

    struct Model {
        deferral: Deferral,
        ups: State<u32>,
    }

    impl Model {
        /// Counts its catch-ups; it moves no byte.
        #[catch_up]
        fn catch_up(&mut self, _: CatchUpRequest, _: &mut dyn Bus) {
            *self.ups += 1;
        }
    }
}

/// The flash the core boots from, on C-AHB.
const FLASH: u32 = 0x0800_0000;
/// Three JIT pages of RAM on S-AHB, which the writer's port reaches too.
const RAM: u32 = 0x2000_0000;
const RAM_SIZE: u32 = 3 << PAGE_BITS;
/// The counter's window and the writer's, on S-AHB.
const DIRECT: u32 = 0x4000_1000;
const WRITER: u32 = 0x4000_2000;
/// `VTOR` in the core's own window, a plain register [DDI0553 rB.z §D1.2.269].
const VTOR: u32 = 0xE000_ED08;
/// `SYST_CSR`, `SYST_RVR` and `SYST_CVR` of the core's `SysTick`, privileged-only [DDI0553 rB.z §B11.1 p.297].
const SYST_CSR: u32 = 0xE000_E010;
const SYST_RVR: u32 = 0xE000_E014;
const SYST_CVR: u32 = 0xE000_E018;

/// A Cortex-M33 at 1 MHz from 0 ps whose ports a matrix attaches: the flash on C-AHB, the RAM, the counter, and the
/// writer's window on S-AHB, the RAM also on the writer's port.
#[derive(Composite)]
struct Chip {
    hclk: FixedClock,
    cpu: CortexM,
    matrix: BusMatrix,
    flash: MemoryBlock,
    ram: MemoryBlock,
    counter: Counter,
    writer: Writer,
}

/// The [`Chip`], built with `recorder`.
fn chip_with(recorder: Recorder) -> Machine {
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).unwrap())
        .build();
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    hclk.clock().to(cpu.processor_clock());
    let (matrix, counter, writer) = (BusMatrix::new(), Counter::default(), Writer::default());
    let (flash, ram) = (
        MemoryBlock::new(Memory::flash(0x1000)),
        MemoryBlock::new(Memory::ram(RAM_SIZE)),
    );
    let c_ahb = matrix.input(cpu.port(CorePort::CAhb));
    let s_ahb = matrix.input(cpu.port(CorePort::SAhb));
    let written = matrix.input(writer.port(()));
    matrix
        .output(FLASH..FLASH + 0x1000)
        .to(&flash)
        .from([c_ahb]);
    (matrix.output(RAM..RAM + RAM_SIZE))
        .to(&ram)
        .from([s_ahb, written]);
    (matrix.output(DIRECT..DIRECT + 0x100))
        .to(&counter)
        .from([s_ahb]);
    (matrix.output(WRITER..WRITER + 0x100))
        .to(&writer)
        .from([s_ahb]);
    let chip = Chip {
        hclk,
        cpu,
        matrix,
        flash,
        ram,
        counter,
        writer,
    };
    let mut options = crate::BuildOptions::new();
    options.profiler(recorder);
    Machine::build_with(&chip, options).unwrap()
}

/// The [`Chip`], built without a recorder.
fn chip() -> Machine {
    chip_with(Recorder::off())
}

/// The CPU's access of a word at `addr` (a store of `data`, if any), privileged or not, 5 cycles into the run, as
/// the instantiation `P` makes it: the response and whether the block ends after it.
fn access<P: ProfileHooks>(
    m: &mut Machine,
    (addr, data): (u32, Option<u32>),
    privileged: bool,
) -> (Response, bool) {
    let access = CpuAccess {
        addr,
        size: Size::Word,
        data,
        privileged,
        kind: sim_types::AccessKind::Data,
        at: 5,
    };
    m.with_cx(|sys, cx| sys.cpu_access::<P>(cx, access))
}

/// The answer of `response`, without its timing.
fn answer(response: Response) -> Result<u32, BusError> {
    sim_periph::__private::completion(response).0
}

/// The CPU's accesses the place index served so far.
fn hits(m: &Machine) -> u64 {
    m.sys.chains().shortcut_hits
}

/// The deferred writer asks its register host to cover `ranges`.
fn defer(m: &mut Machine, ranges: &[Covered], granted: &mut [bool]) {
    let slot = m.find::<Writer>("writer").unwrap().slot().index() as usize;
    m.with_cx(|sys, cx| sys.host(cx).register(slot).defer(ranges, granted));
}

/// A store of `ALARM` that records the stamp of an `#[on(timeline)]` trigger: the trigger's memo is red after it, and
/// the commit of the instant schedules the trigger (timelines.md "Triggers on timelines"), so the write ends the block
/// wherever the trigger falls, before the deadline or at or after it. Each write is made twice, each in a run of its
/// own, so the full path and the place index both make one (a place's fourth access is its index's first hit,
/// `crate::path::learn_shortcut`): accesses 4 to 8 hit.
#[test]
fn a_write_that_turns_a_trigger_red_ends_the_block_wherever_it_falls() {
    let mut m = chip();
    m.sys.begin_run(Instant::MAX, 10);
    // The access is 5 cycles into the run at 1 MHz: at 5 us; the deadline 1 ns later.
    assert_eq!(m.sys.access_time(5), Instant::from_ps(5_000_000));
    let deadline = Instant::from_ps(5_000_000 + 1000);
    let mut ends = Vec::new();
    for after_ps in [500, 999, 1000, 2000] {
        for _ in 0..2 {
            m.sys.begin_run(deadline, 10);
            let (r, end) = access::<CountingHooks>(&mut m, (DIRECT + 0xC, Some(after_ps)), true);
            assert_eq!(answer(r), Ok(0));
            ends.push(end);
        }
    }
    assert_eq!((ends, hits(&m)), (vec![true; 8], 5));
}

/// The block-end rule on the core's own window (mmio.md "Block end", slot 0) against a run's finite deadline: every
/// non-pure access ends the block, whatever is due (a plain store, a timer due only after the deadline), and books
/// `Book::changed` for the core's `on_event`; a pure read does neither, nor does a store the core's access check
/// refuses (mmio.md "Details and edge cases": an access the layer answers runs no handler and ends no block). Each
/// access is made four times, each in a run of its own: the full path, and the place index's first hit at the fourth
/// (`crate::path::learn_shortcut`), but for the unprivileged one, whose key no place of the privileged rule serves.
#[test]
fn a_non_pure_access_to_the_cores_window_ends_the_block_and_a_pure_read_does_not() {
    let mut m = chip();
    let deadline = Instant::from_ps(5_000_000 + 1000);
    let accesses = [
        ((VTOR, Some(FLASH)), true, Ok(0), true, 1),
        ((SYST_RVR, Some(2000)), true, Ok(0), true, 1),
        ((SYST_CSR, Some(1)), true, Ok(0), true, 1),
        ((SYST_CVR, Some(1)), false, Err(BusError::Denied), false, 0),
        ((VTOR, None), true, Ok(FLASH), false, 1),
    ];
    let mut seen = Vec::new();
    let mut expected = Vec::new();
    for (go, privileged, answered, ends, hit) in accesses {
        let before = hits(&m);
        for _ in 0..4 {
            m.sys.begin_run(deadline, 10);
            m.sys.sh.state.book.changed = false;
            let (r, end) = access::<NoopHooks>(&mut m, go, privileged);
            seen.push((answer(r), end, m.sys.sh.state.book.changed));
            expected.push((answered, ends, ends));
        }
        assert_eq!(hits(&m) - before, hit, "{go:x?}");
    }
    assert_eq!(seen, expected);
}

/// A machine cell changes outside every model operation's row, whatever operation is open (seam: the list's length):
/// inside an open operation, after a handler of the counter wrote a cell (its take took its word), a change of the
/// Watch and a grant change list no word, and the open operation has nothing to take. The changes still flip the
/// cells' readers (seam: the readers of the machine cells): the walk of the counter's load read the Watch, and the
/// RAM's pages list the writer's grants ([`learn_place_page`](crate::system::learn_place_page)).
#[test]
fn a_machine_cell_write_enters_no_open_operations_row() {
    use sim_types::track;
    let mut m = chip();
    for go in [(DIRECT, None), (RAM, None)] {
        assert_eq!(answer(access::<NoopHooks>(&mut m, go, true).0), Ok(0));
    }
    let slot = m.find::<Writer>("writer").unwrap().slot().index() as usize;
    let read = |m: &Machine| {
        let cells = &m.sys.sh.state.book.cells;
        [MachineCell::Watch, MachineCell::Grant(slot)].map(|c| !cells.readers(c).is_empty())
    };
    let mark = track::enter();
    assert_eq!(
        answer(access::<CountingHooks>(&mut m, (DIRECT, Some(3)), true).0),
        Ok(0)
    );
    assert_eq!(track::listed(), 0, "its take took its word");
    assert_eq!(
        read(&m),
        [true, true],
        "the Watch and the grants have readers"
    );
    let (_, _, mem) = m.exec.parts();
    let Book { cache, cells, .. } = &mut m.sys.sh.state.book;
    cells.set(MachineCell::Watch, &mut Flips { cache, mem });
    defer(
        &mut m,
        &[Covered::source(RAM + 0x100..RAM + 0x110)],
        &mut [false],
    );
    assert!(m.sys.sh.state.grants.writing(), "a grant change");
    assert_eq!(track::listed(), 0, "no word of any row written");
    assert!(
        !track::listed_since(&mark),
        "the open operation has nothing to take"
    );
    track::leave(mark);
    assert_eq!(
        read(&m),
        [false, false],
        "but the Watch's and the grant's readers flipped"
    );
}

/// A step's read of a request's attributes or of a reply, or its mark of the access's instant, names a reserved cell
/// of the machine's table: registering a walk that read them lists the entry in no cell table, beside a real machine
/// cell it read.
#[test]
fn reserved_cells_reach_no_cell_table() {
    let mut m = chip();
    let reserved = [
        sim_types::track::MARK_CELL,
        sim_types::track::ATTRS_CELL,
        sim_types::track::REPLY_CELL,
    ]
    .map(CellRef::machine);
    let entry = sim_periph::EntryIndex::Mastered(sim_periph::MasteredIndex::of(9));
    m.with_cx(|sys, cx| crate::system::register_walk(&mut sys.sh, cx, &reserved, entry));
    let cells = &m.sys.sh.state.book.cells;
    assert_eq!(cells.mask_of(entry), [], "no reserved cell lists it");
    let watch = [MachineCell::Watch.cell_ref()];
    m.with_cx(|sys, cx| crate::system::register_walk(&mut sys.sh, cx, &watch, entry));
    assert_eq!(
        m.sys.sh.state.book.cells.mask_of(entry),
        [(0, 1)],
        "the Watch does"
    );
}

/// A walk's read of a cell of the core (slot 0: a step, a selector, or an access rule of the core's window reads
/// one as a model's reads its own) lists its entry in the core's table, so a write of the cell flips the entry. The
/// reads are every cell of the core's row, listed for the CPU's held listing ([`System::list`]); the listing is
/// awake only after a store of a new `VTOR` (the boot address in flash is its reset value).
#[test]
fn a_read_of_a_core_cell_lists_on_the_core_and_a_write_of_it_flips_the_entry() {
    use crate::held::Holder;
    use sim_periph::CellId;
    use sim_types::track::{Read, Row, Table};
    let mut m = chip();
    // Every cell bit of the dirty buffer as the core's: those outside its row name no cell and go.
    let walked: Vec<_> = (0..64 * 1024)
        .map(|cell| Read {
            table: Table::Slot(Row::FIRST),
            cell,
        })
        .collect();
    let mut reads = Vec::new();
    m.sys.sh.state.rows.close(&walked, &mut reads);
    reads.retain(|r| r.cell != CellId::NONE);
    assert!(!reads.is_empty(), "the core has cells");
    m.with_cx(|sys, cx| sys.list(Holder::Cpu, &reads, cx));
    assert_eq!(
        m.exec.core().listed_entries(),
        1,
        "the core's table lists the entry"
    );
    let id = m.sys.held.listing_id(Holder::Cpu).unwrap();
    assert!(
        !m.sys.sh.state.book.cache.take_woken(id),
        "no flip before the store"
    );
    let store = (VTOR, Some(FLASH + 0x200));
    assert_eq!(answer(access::<NoopHooks>(&mut m, store, true).0), Ok(0));
    assert!(
        m.sys.sh.state.book.cache.take_woken(id),
        "the store of VTOR wakes the listing"
    );
}

/// The end of a listing that read a cell of the core forgets its entry in the core's table too
/// ([`System::unlist`]), so no stale reader of an ended hold stays on the core.
#[test]
fn an_unlisting_forgets_the_entry_in_the_cores_table() {
    use crate::held::Holder;
    use sim_periph::CellId;
    use sim_types::track::{Read, Row, Table};
    let mut m = chip();
    let walked: Vec<_> = (0..64 * 1024)
        .map(|cell| Read {
            table: Table::Slot(Row::FIRST),
            cell,
        })
        .collect();
    let mut reads = Vec::new();
    m.sys.sh.state.rows.close(&walked, &mut reads);
    reads.retain(|r| r.cell != CellId::NONE);
    m.with_cx(|sys, cx| sys.list(Holder::Cpu, &reads, cx));
    assert_eq!(m.exec.core().listed_entries(), 1, "listed on the core");
    m.with_cx(|sys, cx| sys.unlist(Holder::Cpu, cx));
    assert_eq!(
        m.exec.core().listed_entries(),
        0,
        "the core's table forgets the ended listing"
    );
    assert_eq!(
        m.sys.held.listing_id(Holder::Cpu),
        None,
        "the listing ended"
    );
}

/// A debugger access where the owner lends no guest registers beside the core: the access alone, no register
/// transfer after it.
#[test]
fn a_debugger_access_without_lent_registers_is_the_access_alone() {
    let mut m = chip();
    let (core, _, mem) = m.exec.parts();
    let mut cx = Cx {
        core: Some(core),
        debug: None,
        mem,
    };
    m.sys.debug(&mut cx, (RAM, Size::Word), Some(5)).unwrap();
    assert_eq!(m.sys.debug(&mut cx, (RAM, Size::Word), None), Ok(5));
}

/// The JIT pages wholly inside a placement: none for a placement smaller than a page or inside one; up to the top
/// of the address space.
#[test]
fn whole_pages_are_the_pages_a_placement_covers_completely() {
    let (p, half) = (1_u32 << PAGE_BITS, 1_u32 << (PAGE_BITS - 1));
    let first = RAM >> PAGE_BITS;
    assert_eq!(whole_pages(RAM, 3 * p), Some(first..first + 3));
    assert_eq!(whole_pages(RAM + half, 2 * p), Some(first + 1..first + 2));
    assert_eq!(whole_pages(RAM + half, p), None);
    let last = u32::MAX >> PAGE_BITS;
    assert_eq!(whole_pages(0u32.wrapping_sub(p), p), Some(last..last + 1));
}

/// The slow accesses a recording machine has booked: the `extra` of their keys (kind and reason) with the count,
/// sorted.
fn booked(m: &Machine) -> Vec<(u16, u64)> {
    let frames = m.sys.frames.as_ref().unwrap();
    let mut booked: Vec<_> = frames
        .aggregate()
        .entries()
        .into_iter()
        .filter(|(k, _)| k.component == Component::Access)
        .map(|(k, v)| (k.extra, v.calls))
        .collect();
    booked.sort_unstable();
    booked
}

/// Asserts the slow accesses booked so far, as `(store, reason, count)`.
#[track_caller]
fn assert_booked(m: &Machine, expected: &[(bool, AccessClass, u64)]) {
    let mut expected: Vec<_> = expected
        .iter()
        .map(|&(s, c, n)| (StackKey::access_extra(s, c), n))
        .collect();
    expected.sort_unstable();
    assert_eq!(booked(m), expected);
}

/// The access as the recording instantiation makes it.
fn record(m: &mut Machine, go: (u32, Option<u32>)) {
    let _ = access::<RecordingHooks>(m, go, true);
}

/// Every slow access is booked once, with the reason its path gives (profiling.md "MMIO and slow-path reasons"),
/// whichever path serves it: a window `mmio`, a store to flash `readonly`, nothing placed `unmapped`, and plain memory
/// `stack`; each access made four times, so the window's fourth is its place index's first hit
/// (`crate::path::learn_shortcut`).
#[test]
fn a_slow_access_is_booked_once_with_its_reason_on_either_path() {
    let unmapped = 0x5000_0000;
    let mut m = chip_with(Recorder::full());
    for go in [
        (DIRECT + 8, None),
        (DIRECT, Some(1)),
        (unmapped, None),
        (FLASH, Some(1)),
        (RAM + 0x10, None),
    ] {
        for _ in 0..4 {
            record(&mut m, go);
        }
    }
    assert_eq!(hits(&m), 2, "the window's load and store");
    assert_booked(
        &m,
        &[
            (false, AccessClass::Mmio, 4),
            (false, AccessClass::Stack, 4),
            (false, AccessClass::Unmapped, 4),
            (true, AccessClass::Mmio, 4),
            (true, AccessClass::Readonly, 4),
        ],
    );
}

/// A tap that wants an access to memory makes it `tap`, another master's deferred writer's range `grant`; a deferred
/// writer's own window takes the full path while the writer covers bytes, and is booked there only, its fourth load
/// too, where another window's place index has its first hit (`crate::path::learn_shortcut`).
#[test]
fn taps_grants_and_a_writer_s_own_window_are_booked_once() {
    let mut m = chip_with(Recorder::full());
    let tap = m.add_tap(Tap {
        range: RAM..RAM + 0x100,
        interest: Interest::Accesses,
        master: None,
    });
    record(&mut m, (RAM + 0x10, None));
    record(&mut m, (RAM + 0x10, None));
    assert!(
        m.remove_tap(tap),
        "the index serves nothing while a tap is on"
    );
    let mut granted = [false];
    defer(
        &mut m,
        &[Covered::source(RAM + 0x800..RAM + 0x810)],
        &mut granted,
    );
    assert_eq!(granted, [true]);
    record(&mut m, (RAM + 0x800, None));
    for _ in 0..4 {
        record(&mut m, (WRITER, None));
    }
    assert_eq!(hits(&m), 0, "the writer's fourth load takes no place");
    assert_booked(
        &m,
        &[
            (false, AccessClass::Tap, 2),
            (false, AccessClass::Grant, 1),
            (false, AccessClass::Mmio, 4),
        ],
    );
}

/// An access hit by a tap and by another master's deferred writer is booked `tap`: the booking asks the tap first.
#[test]
fn an_access_hit_by_a_tap_and_a_grant_is_booked_tap() {
    let mut m = chip_with(Recorder::full());
    let mut granted = [false];
    defer(
        &mut m,
        &[Covered::source(RAM + 0x800..RAM + 0x810)],
        &mut granted,
    );
    assert_eq!(granted, [true]);
    record(&mut m, (RAM + 0x800, None));
    assert_booked(&m, &[(false, AccessClass::Grant, 1)]);
    m.add_tap(Tap {
        range: RAM + 0x800..RAM + 0x810,
        interest: Interest::Accesses,
        master: None,
    });
    record(&mut m, (RAM + 0x800, None));
    assert_booked(
        &m,
        &[(false, AccessClass::Grant, 1), (false, AccessClass::Tap, 1)],
    );
}

#[test]
fn access_times_are_the_cycle_starts_at_4_and_48_mhz_across_clock_changes() {
    let mut m = chip();
    let mhz = |n: u64| Freq::hz(n * 1_000_000).ok();
    let check = |sys: &mut System, at_ps: u64, clock: Option<Freq>| {
        set_cpu_clock(sys, at_ps, clock);
        for skip in [0, 1, 7] {
            sys.cpu = Ticks::new(sys.cpu_at_now().get() + skip);
            sys.begin_run(Instant::MAX, 1_000);
            for at in (0..200).chain([48_000, 1_000_003, u64::MAX - 1]) {
                let start = sys.cpu.get().saturating_add(at);
                let exact = sys.cpu_clock().and_then(|c| c.time_of(Ticks::new(start)));
                assert_eq!(
                    sys.access_time(at),
                    exact.unwrap_or(Instant::MAX),
                    "{clock:?} from {at_ps} ps, cycle {start}"
                );
            }
        }
    };
    check(&mut m.sys, 0, mhz(4));
    check(&mut m.sys, 300_000_123, mhz(48));
    check(&mut m.sys, 700_000_001, mhz(4));
    check(&mut m.sys, 900_000_007, mhz(48));
    set_cpu_clock(&mut m.sys, 950_000_000, None);
    m.sys.begin_run(Instant::MAX, 1_000);
    assert_eq!(m.sys.access_time(3), Instant::MAX, "the clock is off");
}

/// The processor clock changes to `clock` at `at_ps` (the machine is at that instant), as the commit of clocks
/// delivers it.
fn set_cpu_clock(sys: &mut System, at_ps: u64, clock: Option<Freq>) {
    let now = Instant::from_ps(at_ps);
    sys.sh.state.timing.now = now;
    let held = sys
        .sh
        .state
        .timing
        .cpu_clock()
        .copied()
        .unwrap_or_else(stopped);
    sys.sh.state.timing.cpu.deliver(driven(&held, clock, now));
}

/// The time of the CPU position from the processor clock alone, without any cached cycle times.
fn exact_cpu_time(sys: &System) -> Instant {
    sys.time_of(sys.cpu)
}

fn cpu_mhz(n: u64) -> Option<Freq> {
    Freq::hz(n * 1_000_000).ok()
}

#[test]
fn the_cpu_time_follows_every_change_of_the_processor_clock_without_a_new_run() {
    let mut m = chip();
    let sys = &mut m.sys;
    set_cpu_clock(sys, 0, cpu_mhz(4));
    sys.cpu = Ticks::new(10);
    sys.begin_run(Instant::MAX, 1_000); // the cycle times of the 4 MHz anchored clock are made
    assert_eq!(sys.cpu_time(), exact_cpu_time(sys), "4 MHz");
    // Each change below happens after the last `begin_run`, as in a commit phase between two runs.
    set_cpu_clock(sys, 300_000_123, cpu_mhz(48));
    assert_eq!(
        sys.cpu_time(),
        exact_cpu_time(sys),
        "frequency changed (cpu before the new anchor)"
    );
    sys.cpu = Ticks::new(sys.cpu_at_now().get() + 3);
    assert_eq!(
        sys.cpu_time(),
        exact_cpu_time(sys),
        "frequency changed, cpu after the new anchor"
    );
    set_cpu_clock(sys, 400_000_000, None);
    assert_eq!(sys.cpu_time(), Instant::MAX, "clock off");
    set_cpu_clock(sys, 500_000_000, cpu_mhz(48));
    assert_eq!(
        sys.cpu_time(),
        exact_cpu_time(sys),
        "switched on again, count kept: same frequency, new anchor"
    );
    set_cpu_clock(sys, 600_000_001, cpu_mhz(4));
    assert_eq!(
        sys.cpu_time(),
        exact_cpu_time(sys),
        "a frequency of an earlier anchor again"
    );
    // The anchor changes, the frequency does not (off and on again at 4 MHz): the cached times are stale.
    sys.begin_run(Instant::MAX, 1_000);
    set_cpu_clock(sys, 650_000_000, None);
    set_cpu_clock(sys, 790_000_003, cpu_mhz(4));
    assert_eq!(
        sys.cpu_time(),
        exact_cpu_time(sys),
        "same frequency, new anchor"
    );
}

/// The access times of a run of `budget` cycles from the CPU position are the processor clock's cycle starts.
#[track_caller]
fn assert_access_times(sys: &mut System, budget: u64, ats: &[u64]) {
    sys.begin_run(Instant::MAX, budget);
    for &at in ats {
        let cycle = Ticks::new(sys.cpu.get().saturating_add(at));
        assert_eq!(
            sys.access_time(at),
            sys.time_of(cycle),
            "budget {budget}, access {at}"
        );
    }
}

#[test]
fn a_run_without_a_run_clock_takes_its_access_times_from_the_processor_clock() {
    let mut m = chip();
    let sys = &mut m.sys;
    set_cpu_clock(sys, 1_000, cpu_mhz(48));
    sys.cpu = Ticks::new(sys.cpu_at_now().get() + 5);
    let ats = [0, 1, 17, 1_000, 1 << 32, u64::MAX - 1];
    assert_access_times(sys, u64::MAX, &ats); // the bound overflows: no run clock
    assert_eq!(sys.sh.state.timing.cpu.run_time_at(0), None, "no run clock");
    assert_access_times(sys, 1_000, &ats);
    assert!(
        sys.sh.state.timing.cpu.run_time_at(0).is_some(),
        "a run clock"
    );
}

#[test]
fn a_run_whose_bound_the_cached_cycle_times_do_not_reach_makes_them_anew() {
    let mut m = chip();
    let sys = &mut m.sys;
    set_cpu_clock(sys, 0, cpu_mhz(48));
    sys.cpu = Ticks::ZERO;
    sys.begin_run(Instant::MAX, 0); // cycle times from cycle 0
    // 48 MHz: the cycle times from cycle 0 reach cycle u64::MAX / 16 000 000 (the period's remainder is
    // 16 000 000 / 48 000 000 ps), so a run from one cycle short of its bound needs new ones.
    sys.cpu = Ticks::new(u64::MAX / 16_000_000 - (1 << 32) + 1);
    assert_access_times(sys, 0, &[0, 1, 1 << 32]);
    assert!(
        sys.sh.state.timing.cpu.run_time_at(0).is_some(),
        "a run clock"
    );
}

#[test]
fn a_run_after_a_clock_change_takes_its_access_times_from_the_new_anchor() {
    let mut m = chip();
    let sys = &mut m.sys;
    let steps = [
        (0, cpu_mhz(4)),
        (300_000_123, cpu_mhz(48)),
        (400_000_000, None),
        (500_000_000, cpu_mhz(48)),
        (600_000_007, cpu_mhz(3)),
    ];
    for (at_ps, clock) in steps {
        sys.sync_cpu(); // the cycle times of the anchored clock so far are cached
        set_cpu_clock(sys, at_ps, clock);
        sys.cpu = sys.cpu_at_now();
        sys.begin_run(Instant::MAX, 1_000);
        for at in [0, 1, 17, 1_000] {
            let cycle = Ticks::new(sys.cpu.get() + at);
            assert_eq!(
                sys.access_time(at),
                sys.time_of(cycle),
                "{clock:?} from {at_ps} ps, access {at}"
            );
        }
    }
}

#[test]
fn syncing_the_cpu_to_now_gives_the_first_cycle_at_or_after_it_at_every_position() {
    let mut m = chip();
    let sys = &mut m.sys;
    let fractional = Freq::new(1_310_719_999, 8_192).ok();
    let states = [
        (0, cpu_mhz(4)),
        (300_000_123, cpu_mhz(48)),
        (400_000_000, cpu_mhz(3)), // 333 333.33 ps cycles
        (500_000_007, fractional),
        (600_000_000, None),
        (700_000_000, cpu_mhz(3)),
    ];
    for (at_ps, clock) in states {
        set_cpu_clock(sys, at_ps, clock);
        // behind now, at it, ahead of it (a core that did not execute is behind; one that did is ahead)
        let caught = sys.cpu_at_now().get();
        let positions = [0, 1, 7, 2_000, 1_000_000, 70_000_000_000_000]
            .into_iter()
            .chain([caught.saturating_sub(1), caught, caught + 5]);
        for (cpu, warm) in positions.flat_map(|cpu| [(cpu, false), (cpu, true)]) {
            sys.cpu = Ticks::new(cpu);
            if warm {
                sys.begin_run(Instant::MAX, 1_000);
            }
            let expect_cpu = sys.cpu_at_now();
            let expect_time = sys.time_of(expect_cpu);
            let got = sys.sync_cpu();
            assert_eq!(
                (sys.cpu, got),
                (expect_cpu, expect_time),
                "{clock:?} at {at_ps} ps, cpu {cpu}, warm {warm}"
            );
        }
    }
}

#[test]
fn cycle_times_are_made_anew_where_the_cpu_leaves_their_reach() {
    let mut m = chip();
    let sys = &mut m.sys;
    // 1_310_719_999 / 8_192 Hz: the 64-bit arithmetic from the first cycle reaches only so far
    let clock = Freq::new(1_310_719_999, 8_192).ok();
    set_cpu_clock(sys, 1_000, clock);
    sys.cpu = Ticks::new(5);
    sys.begin_run(Instant::MAX, 1_000);
    sys.cpu = Ticks::new(1_000_000_000_000);
    assert_eq!(
        sys.cpu_time(),
        exact_cpu_time(sys),
        "beyond the reach, from the clock"
    );
    sys.begin_run(Instant::MAX, 1_000);
    assert_eq!(sys.cpu_time(), exact_cpu_time(sys));
    for at in [0, 1, 1_000, 1_000_000_000] {
        let cycle = Ticks::new(sys.cpu.get() + at);
        assert_eq!(sys.access_time(at), sys.time_of(cycle), "access at {at}");
    }
}
