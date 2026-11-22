//! The routed test memory: a [`Memory`](crate::Memory) a harness places, and the memory of a core bench
//! (`crate::core_bench`), is a routed part, not guest memory of the engine, so it has any size and records every
//! access it serves. Its window answers on the generic path, behind the Reconcile step of memory: a deferred writer
//! may cover its bytes (machine-description.md "Deferred writers": plain memory nobody else defers into), another
//! master's access to them makes the writer catch up first, and the writer's beats reach the memory one by one, each
//! at its own instant.
//!
//! ```text
//!  HarnessBuilder::at(addr, Memory::new(n)) ──► TestMemory<Bytes>: n bytes at addr, cells of the model
//!  CoreBench::new(desc) ──► TestMemory<Sparse> ×2: every address but the core's window, words of the test
//!  an access of any master ──► Reconcile (the covering writer catches up) ──► Words: one Served record in the
//!                              shared Log, then a bus error in a fault range, else the access on its store
//!  Harness::accesses(range) ──► the records of the Log in range, in the order the memories served them
//! ```
//! A gap between placements reaches no part: an access there is unmapped (a bus error). A harness's memory keeps
//! its bytes in a cell, so a snapshot holds them; a core bench's keeps its words in the shared log, the test's
//! state beside the machine, which the bench preloads and reads without an access and a restore keeps.

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use sim_periph::__private::MappedMemory;
use sim_periph::access::MasterPort;
use sim_periph::describe::PartState;
use sim_periph::model::{CellReader, Description, ModelCellVisitor, ModelDef};
use sim_periph::regs::{RegDesc, locate_word};
use sim_periph::{BusError, Instant, Mmio, Response, Size, State};
use sim_types::AccessKind;

/// One access a harness's memory served ([`Harness::accesses`](crate::Harness::accesses)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Accessed {
    /// The instant of the access: a deferred writer's beat at its own.
    pub at: Instant,
    /// The master port that made it (`acc.master == h.port(TestPort::P0)` for the harness's own).
    pub master: MasterPort,
    /// The address of its first byte.
    pub addr: u32,
    /// Its size.
    pub size: Size,
    /// The written value, its low `size` bytes; `None` for a read.
    pub value: Option<u32>,
}

/// One access a test memory served: its [`Accessed`] record, why it was made, and whether it was privileged (what a
/// core bench's log shows, `crate::BenchMemory::log`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Served {
    pub(crate) accessed: Accessed,
    pub(crate) kind: AccessKind,
    pub(crate) privileged: bool,
}

/// What the test memories share with their owner: the records of the accesses they served, in order, the ranges
/// that answer a bus error, and the words of the sparse memories by address (0 where none was written).
#[derive(Debug, Default)]
pub(crate) struct Shared {
    pub(crate) records: Vec<Served>,
    pub(crate) faults: Vec<Range<u32>>,
    pub(crate) words: BTreeMap<u32, u32>,
}

/// The shared state of a harness's or a core bench's test memories ([`Shared`]). Shared by its owners, the harness
/// or the bench (which reads it, and a bench writes it) and each of its memory models (which serve from it), whose
/// lifetimes no one structure bounds: a model lives in its machine slot.
#[derive(Debug, Default)]
pub struct Log(Arc<Mutex<Shared>>);

impl Log {
    /// Another owner of the same state.
    pub(crate) fn share(&self) -> Self {
        Self(Arc::clone(&self.0))
    }

    /// The shared state.
    pub(crate) fn lock(&self) -> MutexGuard<'_, Shared> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The records of accesses to `range`, in order.
    pub(super) fn within(&self, range: &Range<u32>) -> Vec<Accessed> {
        let shared = self.lock();
        let within = (shared.records.iter()).filter(|s| range.contains(&s.accessed.addr));
        within.map(|s| s.accessed).collect()
    }
}

/// Where an access of a test memory lands: its offset in the window and its address.
#[derive(Clone, Copy)]
pub(crate) struct At {
    offset: u32,
    addr: u32,
}

/// Where a test memory keeps what it holds ([`Words`]): in a cell of its model ([`Bytes`]) or in the state it
/// shares with its owner ([`Sparse`]).
pub(crate) trait Store: Send + Sized + 'static {
    /// The store of a memory of `size` bytes.
    fn new(size: u32) -> Self;
    /// The `size` bytes at `at` (inside one word), little endian.
    fn load(&self, shared: &Shared, at: At, size: Size) -> u32;
    /// Writes the low `size` bytes of `value` at `at` (inside one word).
    fn store(&mut self, shared: &mut Shared, at: At, size: Size, value: u32);
    /// Visits its cells.
    fn visit_cells<V: ModelCellVisitor>(&mut self, v: &mut V);
    /// Saves its cells.
    fn save_cells<V: CellReader>(&self, v: &mut V);
}

/// The bytes of a harness's memory, a cell of its model: in the snapshot.
pub(crate) struct Bytes(State<Vec<u8>>);

impl Store for Bytes {
    fn new(size: u32) -> Self {
        Self(State::new(vec![0; size as usize]))
    }

    fn load(&self, _: &Shared, at: At, size: Size) -> u32 {
        let at = at.offset as usize;
        let bytes = &self.0[at..at + size.bytes() as usize];
        bytes.iter().rev().fold(0, |v, &b| v << 8 | u32::from(b))
    }

    fn store(&mut self, _: &mut Shared, at: At, size: Size, value: u32) {
        let (at, n) = (at.offset as usize, size.bytes() as usize);
        self.0[at..at + n].copy_from_slice(&value.to_le_bytes()[..n]);
    }

    fn visit_cells<V: ModelCellVisitor>(&mut self, v: &mut V) {
        v.cell(&mut self.0);
    }

    fn save_cells<V: CellReader>(&self, v: &mut V) {
        v.cell(&self.0);
    }
}

/// The words of a core bench's memory, by address in the shared state: the test's, not the machine's, so a
/// snapshot leaves them out.
pub(crate) struct Sparse;

impl Sparse {
    /// The word that holds `at`, by its address, and the shift of `at`'s byte in it.
    const fn word(at: At) -> (u32, u32) {
        (at.addr & !3, 8 * (at.addr & 3))
    }
}

impl Store for Sparse {
    fn new(_: u32) -> Self {
        Self
    }

    fn load(&self, shared: &Shared, at: At, size: Size) -> u32 {
        let (word, shift) = Self::word(at);
        let word = shared.words.get(&word).copied().unwrap_or(0);
        word >> shift & size.mask()
    }

    fn store(&mut self, shared: &mut Shared, at: At, size: Size, value: u32) {
        let (word, shift) = Self::word(at);
        let lanes = size.lanes_at(at.addr);
        let old = shared.words.get(&word).copied().unwrap_or(0);
        shared
            .words
            .insert(word, old & !lanes | (value << shift) & lanes);
    }

    fn visit_cells<V: ModelCellVisitor>(&mut self, _: &mut V) {}

    fn save_cells<V: CellReader>(&self, _: &mut V) {}
}

/// The description of one test memory: `size` bytes at `base` in store `S`, sharing `log` with its owner.
pub(crate) struct TestMemory<S> {
    part: Rc<PartState>,
    params: Params,
    store: PhantomData<fn() -> S>,
}

/// What a test memory is made of ([`TestMemory`]).
pub(crate) struct Params {
    base: u32,
    size: u32,
    log: Log,
}

impl<S> TestMemory<S> {
    /// A memory of `size` bytes at `base` whose accesses go to `log`.
    pub(crate) fn new(base: u32, size: u32, log: &Log) -> Self {
        Self {
            part: PartState::new(),
            params: Params {
                base,
                size,
                log: log.share(),
            },
            store: PhantomData,
        }
    }

    /// Its size in bytes.
    pub(crate) const fn size(&self) -> u32 {
        self.params.size
    }
}

impl<S: Store> Description for TestMemory<S> {
    type Model = Words<S>;
    type Params = Params;
    type Drives = ();
    const NAME: &'static str = "Memory";
    // A routed test memory: a deferred writer may cover its bytes.
    const DEFERRED_WRITES: bool = true;

    fn part(&self) -> &Rc<PartState> {
        &self.part
    }

    fn params(&self) -> &Params {
        &self.params
    }

    fn create(&self) -> Words<S> {
        let Params { base, size, log } = self.params();
        Words {
            store: S::new(*size),
            base: *base,
            log: log.share(),
        }
    }
}

/// A test memory's model: its store, its base, and the state it shares with its owner (the records are not model
/// state: a restore keeps them, while it sets the harness's histories back to the snapshot's).
pub(crate) struct Words<S> {
    store: S,
    base: u32,
    log: Log,
}

impl<S: Store> Words<S> {
    /// The access `mmio` (a write of `value`): recorded, so never pure; then refused in a fault range, else served
    /// on its store.
    fn serve(&mut self, mmio: Mmio, value: Option<u32>) -> Response {
        let at = At {
            offset: mmio.offset,
            addr: self.base + mmio.offset,
        };
        let mut shared = self.log.lock();
        shared.records.push(Served {
            accessed: Accessed {
                at: mmio.now,
                master: mmio.attrs.master.into(),
                addr: at.addr,
                size: mmio.size,
                value: value.map(|v| v & mmio.size.mask()),
            },
            kind: mmio.attrs.kind,
            privileged: mmio.attrs.is_privileged(),
        });
        if shared.faults.iter().any(|r| r.contains(&at.addr)) {
            return Err(BusError::Unmapped);
        }
        let Some(value) = value else {
            return Ok(self.store.load(&shared, at, mmio.size));
        };
        self.store.store(&mut shared, at, mmio.size, value);
        Ok(0)
    }
}

impl<S: Store> ModelDef for Words<S> {
    type Description = TestMemory<S>;
    type Reset = ();
    type Reaction = ();
    type Output = ();
    type Inputs = ();
    type Outputs = ();
    // Every word of the window is a register: any access inside one word, of any size.
    const REGISTERS: Option<MappedMemory<Self>> = Some(MappedMemory::new(
        4,
        locate_word,
        None,
        (
            |m, _, mmio, _, _| m.serve(mmio, None),
            // Every read is recorded: none is pure.
            |_, _, _, _| None,
            |m, _, mmio, value, _| m.serve(mmio, Some(value)).map(|_| ()),
            // Memory has no register a debugger peeks.
            |_, _, _| None,
        ),
        |_| -> &'static [RegDesc] { &[] },
    ));

    fn visit_cells<V: ModelCellVisitor>(&mut self, v: &mut V) {
        self.store.visit_cells(v);
    }

    fn save_cells<V: CellReader>(&self, v: &mut V) {
        self.store.save_cells(v);
    }

    type Anchors = ();
}
