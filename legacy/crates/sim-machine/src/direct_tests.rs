//! The master access entry (machine-description.md "Access path"): the core's own accesses take the
//! CPU page test, the other masters' the per-master view of the engine cache (memory-access.md "Three views of the one
//! cache"), on a memory double whose page test is a switch, behind the chains of a matrix.

use std::cell::Cell;

use sim_engine::RegionKind;

use super::tests::{RAM, TestMemory};
use super::*;
use crate::builder::Memory;
use crate::description::{Component, Flatten, MemoryBlock, Register, TestCorePart, TestPort};
use crate::grants::Grants;
use crate::harness::TestExecutor;
use crate::interconnect::{Bus as NestedBus, BusMatrix};
use crate::recorder::Counts;
use crate::system::{CPU, System};
use crate::watch::{Interest, Tap, TapId};
use crate::{BuildOptions, Machine};

/// One JIT page.
const PAGE: u32 = 1 << PAGE_BITS;

/// Where the other masters reach the page of guest memory the CPU has at [`RAM`]: the same address, as on the chains
/// every port reaches a memory at its guest address (`description::memory_base`: guest memory has no aliases).
const BUS: u32 = RAM;

/// Bus master 1 (slot 1).
const M1: MasterId = MasterId::new(1);

/// One page of guest memory at [`RAM`] behind a page test that lets every access through unless `slow` (as a page
/// bit would), counting the page test's hits (`fast`) and the reads and writes of host bytes (`host`); every read
/// of host bytes fails while `unreadable`.
struct Paged {
    mem: Vec<u8>,
    slow: bool,
    unreadable: bool,
    fast: Cell<u32>,
    host: Cell<u32>,
}

fn count(c: &Cell<u32>) {
    c.set(c.get() + 1);
}

impl Paged {
    /// The bytes at `addr`, if they are all in the page.
    fn at(&self, addr: u32, n: usize) -> Option<std::ops::Range<usize>> {
        let start = usize::try_from(addr.checked_sub(RAM)?).ok()?;
        (start + n <= self.mem.len()).then_some(start..start + n)
    }
}

impl GuestMem for Paged {
    fn read(&self, addr: u32, buf: &mut [u8]) -> bool {
        count(&self.host);
        let bytes = self.at(addr, buf.len()).filter(|_| !self.unreadable);
        bytes.map(|r| buf.copy_from_slice(&self.mem[r])).is_some()
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> bool {
        count(&self.host);
        let bytes = self.at(addr, data.len());
        bytes.map(|r| self.mem[r].copy_from_slice(data)).is_some()
    }

    fn fast_load(&self, addr: u32, size: Size) -> Option<u32> {
        let mut b = [0; 4];
        let hit = !self.slow && self.read(addr, &mut b[..size.bytes() as usize]);
        hit.then(|| {
            count(&self.fast);
            u32::from_le_bytes(b)
        })
    }

    fn fast_store(&mut self, addr: u32, size: Size, value: u32) -> bool {
        let n = size.bytes() as usize;
        let hit = !self.slow && self.write(addr, &value.to_le_bytes()[..n]);
        if hit {
            count(&self.fast);
        }
        hit
    }

    /// The page bits drive the switch: any slow bit makes the page test miss.
    fn set_page_bits(&mut self, page: u32, bits: PageBits) {
        assert_eq!(page, RAM, "the one page");
        self.slow = bits != PageBits::Fast;
    }
}

/// A bus master with two master ports and no registers.
#[sim_regs_macro::model]
pub mod master {
    use sim_regs_macro::PortIndex;

    /// The master's description.
    pub struct Master {}

    /// Its two master ports.
    #[derive(Hash, PortIndex)]
    #[expect(
        unreachable_pub,
        reason = "the port type of `MasterPorts`, a public trait, names it"
    )]
    pub enum Port {
        /// The first port.
        P0,
        /// The second port.
        P1,
    }

    impl sim_periph::middleware::MasterPorts for Model {
        type Port = Port;
    }

    struct Model {}
}

use master::{Master, Port};

/// The rig's parts: the test core (slot 0), masters 1 and 2 (slots 1 and 2), the memory, and the matrix that
/// attaches every master port and leads [`RAM`] to the memory.
struct Parts {
    core: TestCorePart,
    m1: Master,
    m2: Master,
    matrix: BusMatrix,
    bus: NestedBus,
    memory: MemoryBlock,
}

impl Component for Parts {}

impl Register for Parts {
    fn register(&self, at: &mut Flatten) {
        at.field("core", &self.core);
        at.field("m1", &self.m1);
        at.field("m2", &self.m2);
        at.field("matrix", &self.matrix);
        at.field("bus", &self.bus);
        at.field("memory", &self.memory);
    }
}

/// A machine with `memory` at [`RAM`] for the test core and masters 1 and 2 on one matrix, slots 0 and 1 deferred
/// writers, and [`Paged`] memory in place of the engine's.
struct Rig {
    m: Machine,
    mem: Paged,
}

impl Rig {
    fn new() -> Self {
        Self::of(RegionKind::Ram, PAGE)
    }

    /// The rig with `size` bytes of kind `kind`, at a matrix output of its size.
    fn of(kind: RegionKind, size: u32) -> Self {
        Self::wired(kind, size, |matrix, _, memory| {
            matrix.output(RAM..RAM + size).to(memory);
        })
    }

    /// The rig with a page of RAM behind a nested bus whose matrix output is only `window` bytes: the bus's output
    /// of the page is cut to the matrix's (memory-access.md "Interconnects", `interconnect::within`).
    fn nested(window: u32) -> Self {
        Self::wired(RegionKind::Ram, PAGE, |matrix, bus, memory| {
            matrix.output(RAM..RAM + window).to(bus);
            bus.input(matrix);
            bus.output(RAM..RAM + PAGE).to(memory);
        })
    }

    /// The rig with `size` bytes of kind `kind`, its outputs made by `wire`.
    fn wired(
        kind: RegionKind,
        size: u32,
        wire: impl FnOnce(&BusMatrix, &NestedBus, &MemoryBlock),
    ) -> Self {
        let core = TestCorePart::new(Vec::new());
        let (m1, m2) = (Master::default(), Master::default());
        let matrix = BusMatrix::new();
        matrix.input(core.port(TestPort::P0));
        for m in [&m1, &m2] {
            matrix.input(m.port(Port::P0));
            matrix.input(m.port(Port::P1));
        }
        let memory = MemoryBlock::new(match kind {
            RegionKind::Ram => Memory::ram(size),
            RegionKind::Rom => Memory::flash(size),
        });
        let bus = NestedBus::new();
        wire(&matrix, &bus, &memory);
        let parts = Parts {
            core,
            m1,
            m2,
            matrix,
            bus,
            memory,
        };
        let m = Machine::build_with(&parts, BuildOptions::new()).expect("the rig builds");
        let slots = ["m1", "m2"].map(|name| m.find::<Master>(name).map(|h| h.slot().index()));
        assert_eq!(slots, [Some(1), Some(2)], "the masters' slots");
        let mut r = Self {
            m,
            mem: Paged {
                mem: vec![0; size as usize],
                slow: false,
                unreadable: false,
                fast: Cell::new(0),
                host: Cell::new(0),
            },
        };
        let sh = &mut r.sys().sh;
        let grants = std::mem::take(&mut sh.state.grants);
        sh.state.grants = grants.with_writers(vec![SlotId::new(0), SlotId::new(1)]);
        sh.state.book.cache.counts = Counts::counting();
        r
    }

    /// The machine's system.
    fn sys(&mut self) -> &mut System {
        let (_, sys) = (self.m.executor_mut::<TestExecutor>()).expect("the test core's executor");
        sys
    }

    /// Slot `s`'s word access at `addr` (a write of `data`, if any) through its lent bus host, on its port 0.
    fn access(&mut self, s: usize, addr: u32, data: Option<u32>) -> Response {
        self.access_on(s, Port::P0, addr, data)
    }

    /// Slot `s`'s word access at `addr` (a write of `data`, if any) through its lent bus host, on its port `port`.
    fn access_on(&mut self, s: usize, port: Port, addr: u32, data: Option<u32>) -> Response {
        self.with_bus(s, |bus| {
            let access = MasterAccess {
                addr: Addr::new(addr),
                size: Size::Word,
                now: Instant::ZERO,
                attrs: NeutralAttrs::PRIVILEGED,
            };
            let mut on = bus.on(port);
            match data {
                None => on.read(access),
                Some(v) => on.write(access, v).map(|()| 0),
            }
        })
    }

    /// Slot `s`'s bulk copy of `len` bytes from `src` to `dst` through its lent bus host.
    fn copy(&mut self, s: usize, (src, dst): (u32, u32), len: u32) -> bool {
        self.with_bus(s, |bus| {
            bus.on(Port::P0)
                .copy(Addr::new(src), Addr::new(dst), len, Instant::ZERO)
        })
    }

    /// `f` on the bus of slot `s` as its handler gets it.
    fn with_bus<R>(&mut self, s: usize, f: impl FnOnce(&mut dyn Bus) -> R) -> R {
        let mut cx = Cx {
            core: None,
            debug: None,
            mem: &mut self.mem,
        };
        let (_, sys) = (self.m.executor_mut::<TestExecutor>()).expect("the test core's executor");
        let mut host = sys.host(&mut cx);
        host.with_env((s, Instant::ZERO), |env| f(env.host.bus()))
    }

    /// The page test's hits and the host reads and writes since the last call.
    fn paths(&mut self) -> (u32, u32) {
        (self.mem.fast.take(), self.mem.host.take())
    }

    /// What the per-master view knows about the page at [`BUS`] of master 1.
    fn entry(&mut self) -> MasterPage {
        self.sys()
            .sh
            .state
            .book
            .cache
            .mastered(M1, BUS >> PAGE_BITS)
    }

    /// What the per-master view knows about the page at [`BUS`] of `master`.
    fn mastered(&mut self, master: MasterId) -> MasterPage {
        self.sys()
            .sh
            .state
            .book
            .cache
            .mastered(master, BUS >> PAGE_BITS)
    }

    /// A tap on the memory of the accesses of every master, as `Machine::add_tap` adds it but for the page bits of
    /// its pages (the Watch's cell changes; the page test here is the rig's switch).
    fn tap(&mut self) -> TapId {
        let tap = Tap {
            range: RAM..RAM + 8,
            interest: Interest::Accesses,
            master: None,
        };
        let sys = self.sys();
        let spans = sys.spans(&tap.range);
        let id = sys.sh.state.watch.add(tap, spans.clone());
        sys.tap_attached(&spans);
        self.watched();
        id
    }

    /// Removes tap `id`, as `Machine::remove_tap` does.
    fn untap(&mut self, id: TapId) {
        assert!(self.sys().sh.state.watch.remove(id).is_some());
        self.watched();
    }

    /// The Watch changed: its cell's readers are flipped (`System::watch_changed`; the page test here is the rig's
    /// switch).
    fn watched(&mut self) {
        self.flip(MachineCell::Watch);
    }

    /// The machine's cell `cell` changes: its readers are flipped, as `MachineCells::set` does for its writers.
    fn flip(&mut self, cell: MachineCell) {
        let (_, sys) = (self.m.executor_mut::<TestExecutor>()).expect("the test core's executor");
        let Book { cache, cells, .. } = &mut sys.sh.state.book;
        cells.set(
            cell,
            &mut Flips {
                cache,
                mem: &mut self.mem,
            },
        );
    }

    /// Grants the deferred writer in slot `s` the first word of the memory (a grant change flips the readers of its
    /// grant cell).
    fn grant(&mut self, s: u32) {
        let first = Span {
            target: TargetId::Memory(RAM),
            offsets: 0..4,
        };
        self.sys()
            .sh
            .state
            .grants
            .cover(SlotId::new(s), [(first, true)]);
        self.flip(MachineCell::Grant(s as usize));
    }

    /// The writer in slot `s` covers nothing any more, and nothing is flipped: a walk would now answer guest memory,
    /// so an entry that stays as it was shows that no access learned it again.
    fn end_grant_unflipped(&mut self, s: u32) {
        (self.sys().sh.state.grants).cover(SlotId::new(s), std::iter::empty());
    }

    /// What the per-master view knows about the page at [`BUS`] of master 2, after its first access there while
    /// slot 1 covers the page's first word (the generic path), with slot 1's grant ended unflipped.
    fn generic_for_master_2(&mut self) -> MasterPage {
        self.grant(1);
        assert_eq!(self.access(2, BUS + 8, Some(5)), Ok(0));
        self.end_grant_unflipped(1);
        self.mastered(M2)
    }
}

/// Bus master 2 (slot 2).
const M2: MasterId = MasterId::new(2);

#[test]
fn the_cores_own_accesses_to_plain_memory_take_the_page_test_first() {
    let mut r = Rig::new();
    assert_eq!(r.access(0, RAM, Some(0x1122_3344)), Ok(0));
    assert_eq!(r.access(0, RAM, None), Ok(0x1122_3344));
    assert_eq!(r.paths(), (2, 2), "the page test hits");
    assert_eq!(
        r.sys().sh.state.book.cache.mastered(CPU, RAM >> PAGE_BITS),
        MasterPage::Nothing
    );
}

#[test]
fn a_miss_of_the_cores_page_test_takes_the_generic_path() {
    let mut r = Rig::new();
    r.mem.slow = true;
    assert_eq!(r.access(0, RAM + 4, Some(7)), Ok(0));
    assert_eq!(r.access(0, RAM + 4, None), Ok(7));
    assert_eq!(r.access(0, RAM + PAGE, None), Err(BusError::Unmapped));
    assert_eq!(r.paths(), (0, 2));
}

#[test]
fn a_tap_leaves_the_cores_accesses_to_the_page_bits() {
    let mut r = Rig::new();
    let id = r.tap();
    assert_eq!(r.access(0, RAM, None), Ok(0));
    assert_eq!(r.paths(), (1, 1));
    r.untap(id);
}

/// Another master's first access to a page takes the generic path and learns the page's entry; the next ones
/// answer through it from the host bytes, at the master's own addresses.
#[test]
fn another_masters_first_access_learns_its_page_and_the_next_ones_hit() {
    let mut r = Rig::new();
    assert_eq!(r.entry(), MasterPage::Nothing);
    assert_eq!(r.access(1, BUS + 8, Some(0x5566_7788)), Ok(0));
    let e = Mastered {
        delta: RAM.wrapping_sub(BUS),
        writable: true,
    };
    assert_eq!(r.entry(), MasterPage::Host(e), "learned");
    assert_eq!(r.access(1, BUS + 8, None), Ok(0x5566_7788));
    assert_eq!(r.access(1, BUS + PAGE - 4, Some(1)), Ok(0));
    assert_eq!(r.paths(), (0, 3), "never the CPU's page test");
    assert_eq!(r.mem.mem[8..12], [0x88, 0x77, 0x66, 0x55]);
    assert_eq!(r.mem.mem[PAGE as usize - 4], 1);
}

/// memory-access.md "The walk", "Three views of the one cache": a page that a deferred writer other than the master
/// covers takes the generic path (each access makes the writer catch up first); the writer's own page keeps its
/// guest memory (its grants are not pending for itself).
#[test]
fn a_page_another_writer_covers_takes_the_generic_path_the_writers_own_is_kept() {
    let mut r = Rig::new();
    r.grant(1);
    assert_eq!(r.access(2, BUS, None), Ok(0));
    let page = BUS >> PAGE_BITS;
    let other = r.sys().sh.state.book.cache.mastered(MasterId::new(2), page);
    assert_eq!(other, MasterPage::Generic, "slot 1 covers its first word");
    assert_eq!(r.access(1, BUS, Some(3)), Ok(0));
    assert!(matches!(r.entry(), MasterPage::Host(_)), "its own grant");
}

/// A grant change flips the readers of the writer's grant cell: every per-master entry that read it goes and is
/// learned again.
#[test]
fn a_grant_change_drops_the_entries_and_the_next_access_learns_again() {
    let mut r = Rig::new();
    assert_eq!(r.access(1, BUS, None), Ok(0));
    assert!(matches!(r.entry(), MasterPage::Host(_)));
    r.grant(1);
    assert_eq!(r.entry(), MasterPage::Nothing, "flipped");
    assert_eq!(r.access(1, BUS, None), Ok(0));
    assert!(matches!(r.entry(), MasterPage::Host(_)), "learned again");
}

/// A tap on a page sends the other masters' accesses there to the generic path, where the Watch sees them: adding
/// it drops the page's per-master entry (the Watch's cell changes), and while it is registered the page keeps a
/// generic-path entry (the Watch's answer reads its cell and refuses the guest memory).
#[test]
fn under_a_tap_the_other_masters_take_the_generic_path() {
    let mut r = Rig::new();
    assert_eq!(r.access(1, BUS, None), Ok(0));
    let id = r.tap();
    assert_eq!(r.access(1, BUS, None), Ok(0));
    assert_eq!(
        r.sys().sh.state.watch.take_hits().len(),
        1,
        "its tap sees it"
    );
    r.untap(id);
    r.grant(1);
    let id = r.tap();
    assert_eq!(r.access(1, BUS, None), Ok(0));
    assert_eq!(
        r.entry(),
        MasterPage::Generic,
        "the generic path under a tap"
    );
    r.untap(id);
}

/// An access running into the next page misses the entry and takes the generic path (here: no memory there).
#[test]
fn an_access_running_into_the_next_page_takes_the_generic_path() {
    let mut r = Rig::new();
    assert_eq!(r.access(1, BUS, None), Ok(0));
    assert!(matches!(r.entry(), MasterPage::Host(_)));
    assert_eq!(r.access(1, BUS + PAGE - 2, None), Err(BusError::Unmapped));
}

/// Flash: reads go through its entry, a write is refused as on the generic path, nothing written.
#[test]
fn flash_reads_through_its_entry_and_refuses_writes() {
    let mut r = Rig::of(RegionKind::Rom, PAGE);
    r.mem.mem[0] = 9;
    assert_eq!(r.access(1, BUS, None), Ok(9));
    assert!(matches!(r.entry(), MasterPage::Host(e) if !e.writable));
    assert_eq!(r.access(1, BUS, Some(1)), Err(BusError::Denied));
    assert_eq!(r.mem.mem[0], 9);
}

/// A page that is not wholly guest memory takes the generic path: a nested bus's output of a whole page of RAM is cut
/// to the 8 bytes of the matrix output above it (`interconnect::within`), so the master's lead holds 8 bytes, not
/// the page, and its per-master entry is the generic path's (`Leads::plain_of`, `chained_host`).
#[test]
fn memory_smaller_than_a_page_takes_the_generic_path() {
    let mut r = Rig::nested(8);
    assert_eq!(r.access(1, RAM, Some(2)), Ok(0));
    assert_eq!(r.access(1, RAM, None), Ok(2));
    assert_eq!(r.entry(), MasterPage::Generic);
}

/// memory-access.md "The walk": a writer's grants are pending for every master but itself; the build names the
/// writers, and every answer reads each one's grant cell and holds within the grant it meets or the gap around it.
#[test]
fn a_writers_grants_are_pending_for_every_master_but_itself() {
    let mut o = Grants::default().with_writers(vec![SlotId::new(1)]);
    let word = |at: u64| Span {
        target: TargetId::Memory(RAM),
        offsets: at..at + 4,
    };
    let ask = |o: &Grants, m: MasterId, at: u64| {
        let mut learn = Learn::new();
        let (mut walked, mut reads) = (Vec::new(), Vec::new());
        let hit = sim_periph::route_walk(&mut walked, || o.pending(m, &word(at), &mut learn));
        crate::cells::Rows::default().close(&walked, &mut reads);
        (hit, learn.passes(), learn.within(), reads)
    };
    let nothing = ask(&o, CPU, 0);
    let all = Some(0..u32::MAX);
    let grant_cell = vec![MachineCell::Grant(1).cell_ref()];
    assert_eq!(nothing, (false, true, all.clone(), grant_cell));
    assert!(!o.writing(), "nothing granted");
    o.cover(SlotId::new(1), [(word(4), false)]);
    assert!(o.writing());
    let pending = [
        (CPU, 4),
        (CPU, 0),
        (CPU, 8),
        (MasterId::new(1), 4),
        (MasterId::new(2), 6),
    ]
    .map(|(m, at)| {
        let (hit, passes, within, _) = ask(&o, m, at);
        (hit, passes, within)
    });
    let (grant, front, behind) = (Some(4..8), Some(0..4), Some(8..u32::MAX));
    assert_eq!(
        pending,
        [
            (true, false, grant.clone()),
            (false, true, front),
            (false, true, behind),
            (false, true, all),
            (true, false, grant),
        ]
    );
}

/// memory-access.md "Three views of the one cache": a master's access to a page with a generic-path entry walks
/// its chain and learns nothing; a change of a cell the entry read drops it, and the next access learns again.
#[test]
fn a_generic_path_entry_learns_nothing_until_a_flip_drops_it() {
    let mut r = Rig::new();
    assert_eq!(r.generic_for_master_2(), MasterPage::Generic);
    let page = BUS >> PAGE_BITS;
    r.paths();
    assert_eq!(r.access(2, BUS + 8, None), Ok(5), "the generic path");
    assert_eq!(r.paths(), (0, 1));
    let entry = r.sys().sh.state.book.cache.mastered(M2, page);
    assert_eq!(entry, MasterPage::Generic, "nothing learned");
    r.flip(MachineCell::Grant(1));
    assert_eq!(
        r.sys().sh.state.book.cache.mastered(M2, page),
        MasterPage::Nothing
    );
    assert_eq!(r.access(2, BUS + 8, None), Ok(5));
    let learned = r.sys().sh.state.book.cache.mastered(M2, page);
    assert!(matches!(learned, MasterPage::Host(_)), "learned again");
}

/// A beat that runs into the next page takes the generic path and learns the page of its address only where the
/// view knows nothing about it: after a generic-path entry, nothing.
#[test]
fn a_beat_into_the_next_page_after_a_generic_path_entry_learns_nothing() {
    let mut r = Rig::of(RegionKind::Ram, 2 * PAGE);
    assert_eq!(r.generic_for_master_2(), MasterPage::Generic);
    assert_eq!(r.access(2, BUS + PAGE - 2, None), Ok(0));
    let entry = r.sys().sh.state.book.cache.mastered(M2, BUS >> PAGE_BITS);
    assert_eq!(entry, MasterPage::Generic, "nothing learned");
}

/// `Bus::copy` over a page with a generic-path entry refuses without a walk: nothing learned, nothing written.
#[test]
fn a_bulk_copy_over_a_generic_path_page_is_refused_and_learns_nothing() {
    let mut r = Rig::new();
    assert_eq!(r.generic_for_master_2(), MasterPage::Generic);
    let before = r.mem.mem.clone();
    assert!(!r.copy(2, (BUS + 64, BUS + 512), 16));
    let entry = r.sys().sh.state.book.cache.mastered(M2, BUS >> PAGE_BITS);
    assert_eq!(entry, MasterPage::Generic, "nothing learned");
    assert_eq!(r.mem.mem, before, "nothing written");
}

/// A master's per-master entries are its slot's: each of its ports finds the entry another one learned.
#[test]
fn a_masters_ports_share_its_per_master_entries() {
    let mut r = Rig::new();
    assert_eq!(r.access(1, BUS, None), Ok(0));
    let page = BUS >> PAGE_BITS;
    let second = r
        .sys()
        .sh
        .state
        .book
        .cache
        .mastered(MasterId::with_port(1, 1), page);
    assert!(matches!(second, MasterPage::Host(_)), "port 1 of master 1");
    let other = r.sys().sh.state.book.cache.mastered(M2, page);
    assert_eq!(other, MasterPage::Nothing, "master 2");
}

/// A deferred writer's own access on another of its ports, made while its handler runs (its slot out), is its own:
/// it doesn't make the writer catch up (the catch-up would take the slot that is out).
#[test]
fn a_writers_access_on_another_port_is_its_own() {
    let mut r = Rig::new();
    r.grant(1);
    let out = take_slot(&mut r.sys().sh, 1);
    assert!(out.is_some(), "its handler runs");
    assert_eq!(r.access_on(1, Port::P1, BUS, None), Ok(0));
}

#[test]
fn memory_without_a_page_table_always_misses() {
    let mut mem = TestMemory([0; 8]);
    assert_eq!(mem.fast_load(RAM, Size::Word), None);
    assert!(!mem.fast_store(RAM, Size::Word, 1));
    assert_eq!(mem.0, [0; 8], "nothing written");
}

#[path = "copy_tests.rs"]
mod copy_tests;

#[path = "copy_prop_tests.rs"]
mod copy_prop_tests;
