//! The chains and their places (memory-access.md "Places and `within`"): the design's examples from SP4-PATH, the
//! range of a place, its read set, the run of a call place, and the access rules in front of a target.

use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use sim_engine::PageBits;
use sim_periph::__private::{Middleware, Place, Step, middleware};
use sim_periph::access::{Kind, NeutralAttrs, Route};
use sim_periph::describe::ResponseStep;
use sim_periph::middleware::{MemoryAccessMiddleware, MemoryAccessMiddlewareMut};
use sim_periph::model::{Effects, PortIndex, Reply};
use sim_periph::{EntryIndex, EntryMasks, EntryReaders, Size, Warning};
use sim_regs_macro::PortIndex;
use sim_types::mem::Domain;
use sim_types::track::{self, Read, Table as Cells};

use super::*;
use crate::cache::PlaceMarks;

/// The master port of the accesses the chains of a test get.
const PORT: MasterPort = MasterPort::from_parts(0, 0);

/// The RAM's window behind one output.
const RAM: Range<u32> = 0x100..0x200;

/// A test cell: a read records the machine's cell `id` in the innermost walk, a write marks a cell written.
struct Tracked {
    id: u32,
    v: u32,
}

impl Tracked {
    fn get(&self) -> u32 {
        track::read_in(Cells::Machine, self.id);
        self.v
    }

    fn set(&mut self, v: u32) {
        self.v = v;
        track::write(track::Place::NONE);
    }
}

/// The read of the test cell `id`.
const fn cell(id: u32) -> Read {
    Read {
        table: Cells::Machine,
        cell: id,
    }
}

/// What answers at the end of a test's chain: the RAM's window with or without rules, or a test target.
trait Target {
    /// The rules' verdict on `req` (rebased), `None` without rules.
    fn rules(&self, model: &dyn Any, req: &Request<Neutral>) -> Option<Result<u32, BusError>>;

    /// The answer of `model` to `req` (rebased) with the bits `hidden` hidden.
    fn access(
        &self,
        model: &mut dyn Any,
        fx: &mut Effects<'_>,
        req: &Request<Neutral>,
        hidden: u32,
    ) -> Reply<u32, BusError>;
}

/// The models of a test's parts, by index, the warnings their steps raised, and its targets, each on the part of its
/// model; and the machine's side of the places: the readers of the test cells and the marks of a change.
struct TestParts {
    models: Vec<Box<dyn Any>>,
    warnings: Vec<Warning>,
    targets: Vec<(usize, Rc<dyn Target>)>,
    /// A part whose model can't run now (its own handler runs): its steps answer [`BusError::Denied`].
    out: Option<usize>,
    /// The places listed as the readers of the test cells, in one table per cell, by the cell's id (the machine's
    /// cell tables, as if each cell were another model's).
    readers: Vec<EntryMasks>,
    /// The places a change of a test cell marked stale (the machine's cache).
    marks: PlaceMarks,
}

impl Parts<Neutral> for TestParts {
    fn run<R>(
        &mut self,
        part: usize,
        run: impl FnOnce(&mut dyn Any, &mut Effects<'_>) -> R,
    ) -> Result<R, BusError> {
        if self.out == Some(part) {
            return Err(BusError::Denied);
        }
        Ok(run(
            &mut *self.models[part],
            &mut Effects::new(&mut self.warnings),
        ))
    }

    fn rules(&mut self, target: usize, req: &Request<Neutral>) -> Option<Result<u32, BusError>> {
        let (part, target) = &self.targets[target];
        target.rules(&*self.models[*part], req)
    }

    fn answer(
        &mut self,
        target: usize,
        req: &Request<Neutral>,
        hidden: u32,
    ) -> Reply<u32, BusError> {
        let (part, target) = &self.targets[target];
        let fx = &mut Effects::new(&mut self.warnings);
        target.access(&mut *self.models[*part], fx, req, hidden)
    }
}

impl TestParts {
    /// The parts `models`, no warning yet, the RAM in part 0 its target 0.
    fn new(models: Vec<Box<dyn Any>>) -> Self {
        Self {
            models,
            warnings: Vec::new(),
            targets: vec![(0, Rc::new(Memory))],
            out: None,
            readers: vec![EntryMasks::default(); 16],
            marks: PlaceMarks::new(4 * usize::from(PLACES)),
        }
    }

    /// A change of the test cell `read` names: the flip marks the places listed as its readers, and the cell
    /// forgets them (the machine's `Cache::flip`).
    fn change(&mut self, read: Read) {
        let mut out = EntryReaders::default();
        let cell = [(read.cell / 64, 1 << (read.cell % 64))];
        self.readers[read.cell as usize].flip(&cell, &mut out);
        for entry in out.iter() {
            if let EntryIndex::Place(id) = entry {
                self.marks.mark(id);
            }
        }
    }

    /// The parts with `target` as target 0, on part 0.
    fn with_target(mut self, target: Rc<dyn Target>) -> Self {
        self.targets[0] = (0, target);
        self
    }

    /// The model of part `i`.
    fn model<T: 'static>(&mut self, i: usize) -> &mut T {
        self.models[i].downcast_mut().unwrap()
    }
}

/// A memory: the byte at offset `o` holds `o + 1`; its calls.
struct Ram {
    bytes: Vec<u8>,
    calls: u32,
}

/// A RAM, in part 0 of a test.
fn ram() -> Box<dyn Any> {
    Box::new(Ram {
        bytes: (1..=255).chain([0]).collect(),
        calls: 0,
    })
}

/// The word at offset `o` of a fresh [`ram`].
fn word(o: u32) -> u32 {
    let b = |i: u32| u8::try_from(o + i + 1).unwrap();
    u32::from_le_bytes([b(0), b(1), b(2), b(3)])
}

impl Ram {
    /// The answer to `req` (rebased), with the bits `hidden` read as 0 and left by a write.
    fn access(&mut self, req: &Request<Neutral>, hidden: u32) -> Reply<u32, BusError> {
        self.calls += 1;
        let at = (req.addr() & !3) as usize;
        let mut w = u32::from_le_bytes(self.bytes[at..at + 4].try_into().unwrap());
        let (lanes, shift) = (req.lanes() & !hidden, (req.addr() & 3) * 8);
        if req.kind() == Kind::Write {
            w = (w & !lanes) | ((req.data() << shift) & lanes);
            self.bytes[at..at + 4].copy_from_slice(&w.to_le_bytes());
            return Reply::ok(0);
        }
        Reply::ok((w & lanes) >> shift)
    }
}

/// The RAM's window without access rules.
struct Memory;

impl Target for Memory {
    fn rules(&self, _: &dyn Any, _: &Request<Neutral>) -> Option<Result<u32, BusError>> {
        None
    }

    fn access(
        &self,
        model: &mut dyn Any,
        _: &mut Effects<'_>,
        req: &Request<Neutral>,
        hidden: u32,
    ) -> Reply<u32, BusError> {
        model.downcast_mut::<Ram>().unwrap().access(req, hidden)
    }
}

/// The RAM as a register window under an access rule: a debugger's access is refused, an unprivileged one reads
/// the upper half as 0; the rule's calls.
#[derive(Default)]
struct Window {
    rules: Cell<u32>,
}

impl Target for Window {
    fn rules(&self, _: &dyn Any, req: &Request<Neutral>) -> Option<Result<u32, BusError>> {
        self.rules.set(self.rules.get() + 1);
        let attrs = req.attrs();
        Some(if attrs.debug {
            Err(BusError::Denied)
        } else if attrs.is_privileged() {
            Ok(0)
        } else {
            Ok(0xFFFF_0000)
        })
    }

    fn access(
        &self,
        model: &mut dyn Any,
        fx: &mut Effects<'_>,
        req: &Request<Neutral>,
        hidden: u32,
    ) -> Reply<u32, BusError> {
        Memory.access(model, fx, req, hidden)
    }
}

/// A word read at `addr` of the test's port, with the attributes `attrs`.
fn read_as(addr: u32, attrs: NeutralAttrs) -> Request<Neutral> {
    Request::read(addr).with_attrs(attrs).issued_by(PORT)
}

/// A word read at `addr` of the test's port.
fn read(addr: u32) -> Request<Neutral> {
    Request::read(addr).issued_by(PORT)
}

/// A byte read at `addr` of the test's port.
fn read_byte(addr: u32) -> Request<Neutral> {
    let lanes = Size::Byte.lanes_at(addr);
    Request::read(addr)
        .with_size(Size::Byte, lanes)
        .issued_by(PORT)
}

/// A word write of `data` at `addr` of the test's port.
fn write(addr: u32, data: u32) -> Request<Neutral> {
    Request::write(addr, data).issued_by(PORT)
}

/// The attributes of privileged software in the security domain `secure` names.
const fn attrs(secure: bool) -> NeutralAttrs {
    NeutralAttrs {
        security: Domain(if secure { 0 } else { 1 }),
        ..NeutralAttrs::PRIVILEGED
    }
}

/// The step of the middleware `T` at `pos` on part `part`.
fn step<T: MemoryAccessMiddlewareMut<Neutral> + 'static>(
    part: usize,
    pos: T::Position,
    response: ResponseStep,
) -> Step<Neutral> {
    let mw: Arc<dyn Middleware<Neutral>> = middleware::<T, Neutral, Neutral>(pos);
    Step::new(part, response, mw)
}

/// The step of the middleware `T` with one position on part `part`, which writes no response step.
fn request_step<T: MemoryAccessMiddlewareMut<Neutral, Position = ()> + 'static>(
    part: usize,
) -> Step<Neutral> {
    step::<T>(part, (), ResponseStep::Default)
}

/// The step of the middleware `T` with one position on part `part`, which writes its response step.
fn response_step<T: MemoryAccessMiddlewareMut<Neutral, Position = ()> + 'static>(
    part: usize,
) -> Step<Neutral> {
    step::<T>(part, (), ResponseStep::Written)
}

/// Chains of the test's port: one per output, each to target 0 with the output's start as its base.
fn chains_to(outputs: Vec<(Range<u32>, Vec<Step<Neutral>>)>) -> Chains {
    let decode = outputs.iter().enumerate().map(|(i, (r, _))| (r.clone(), i));
    let decode = decode.collect();
    let chain = |(r, steps): (Range<u32>, _)| Chain::new(steps, 0, r.start);
    Chains::of(
        outputs.into_iter().map(chain).collect(),
        vec![(PORT, decode)],
        TABLES,
    )
    .unwrap()
}

/// Chains of one output over [`RAM`] to target 0 (the RAM's window without rules), through `steps`.
fn one_output(steps: Vec<Step<Neutral>>) -> Chains {
    chains_to(vec![(RAM, steps)])
}

impl Chains {
    /// The reads of the places that hold `addr` in master port `port`'s table of no selector (the machine's tests
    /// too).
    pub(crate) fn reads(&self, port: MasterPort, addr: u32) -> Vec<Read> {
        let (_, ranges, tables) = self.ports.iter().find(|(p, ..)| *p == port).unwrap();
        let held = tables.held.iter().find(|h| h.key == TableKey::UNSELECTED);
        let table = held.unwrap().table;
        let (_, chain) = decode(ranges, addr).unwrap();
        let places = self.lists[chain].places(table);
        let at = places.filter(|p| p.range().contains(&u64::from(addr)));
        at.flat_map(|p| p.reads().iter().copied()).collect()
    }

    /// Whether a place of master port `port`'s table of no selector holds `req` (the machine's tests).
    pub(crate) fn holds(&self, port: MasterPort, req: &Request<Neutral>) -> bool {
        let (_, ranges, tables) = self.ports.iter().find(|(p, ..)| *p == port).unwrap();
        let held = tables.held.iter().find(|h| h.key == TableKey::UNSELECTED);
        let table = held.unwrap().table;
        let (_, chain) = decode(ranges, req.addr()).unwrap();
        self.lists[chain].places(table).any(|p| p.holds(req))
    }

    /// The answer to `req` from the test's parts `p`, as the machine gives it (`access_chains`): the places a change
    /// of a test cell marked go first, and a place the access keeps is listed as the reader of the test cells its
    /// walk read. The access is at the instant of the running entry (`track::at`).
    fn reply(&mut self, p: &mut TestParts, req: &Request<Neutral>) -> Reply<u32, BusError> {
        p.marks.take(|marked| self.drop_marked(marked));
        let (went, kept) = self.access(p, req.master(), (req, track::instant()));
        if let Some((id, reads)) = kept {
            for read in reads {
                p.readers[read.cell as usize].register(read.cell, EntryIndex::Place(id));
            }
        }
        went.into_reply().unwrap()
    }

    /// The place of the test's port that holds `req`.
    fn place(&self, req: &Request<Neutral>) -> Option<&Place<Neutral>> {
        let mut places = self.lists.iter().flat_map(|c| c.places(0));
        places.find(|p| p.holds(req))
    }

    /// The number of places of the test's port.
    fn place_count(&self) -> usize {
        self.lists.iter().map(|c| c.places(0).count()).sum()
    }

    /// Whether the place that holds `req` is a call.
    fn is_call(&self, req: &Request<Neutral>) -> Option<bool> {
        self.place(req).map(Place::is_call)
    }
}

/// The RAM's calls.
fn calls(p: &mut TestParts) -> u32 {
    p.model::<Ram>(0).calls
}

/// PKA: the RAM reads 0 while BUSY, one route over the RAM.
struct Pka {
    busy: Tracked,
}

impl MemoryAccessMiddleware<Neutral> for Pka {
    type Position = ();

    fn request(&self, (): (), _: &Request<Neutral>) -> Route<Neutral> {
        let route = if self.busy.get() != 0 {
            Route::answer(Reply::ok(0))
        } else {
            Route::pass()
        };
        route.within(RAM)
    }
}

/// GTZC's test buses.
#[derive(PortIndex)]
enum GtzcBus {
    Apb1,
    Apb2,
    Ahb1,
    Ahb2,
}

/// GTZC: allows every access at a position that isn't secure-only and a secure access anywhere; a refused access
/// reads 0 and sets the position's TZIC flag. Its calls per position.
struct Gtzc {
    secure_only: [bool; 4],
    tzic: Tracked,
    seen: [u32; 4],
}

impl MemoryAccessMiddlewareMut<Neutral> for Gtzc {
    type Position = GtzcBus;

    fn request(
        &mut self,
        _: &mut Effects<'_>,
        pos: GtzcBus,
        req: &Request<Neutral>,
    ) -> Route<Neutral> {
        let i = pos.index();
        self.seen[i] += 1;
        let window = window(req);
        if !self.secure_only[i] || req.attrs().secure() {
            return Route::pass().within(window);
        }
        self.tzic.set(self.tzic.v | 1 << i);
        Route::answer(Reply::ok(0)).within(window)
    }
}

/// The 256-byte window of GTZC's test buses around the accessed address.
fn window(req: &Request<Neutral>) -> Range<u32> {
    let base = req.addr() & !0xFF;
    base..base + 0x100
}

/// A middleware at GTZC's test buses that records the position of each request step it runs.
struct Positions {
    seen: Vec<GtzcBus>,
}

impl MemoryAccessMiddlewareMut<Neutral> for Positions {
    type Position = GtzcBus;

    fn request(
        &mut self,
        _: &mut Effects<'_>,
        pos: GtzcBus,
        _: &Request<Neutral>,
    ) -> Route<Neutral> {
        self.seen.push(pos);
        Route::pass()
    }
}

#[test]
fn each_position_reaches_its_own_step() {
    let mut p = TestParts::new(vec![ram(), Box::new(Positions { seen: Vec::new() })]);
    let buses = [GtzcBus::Apb1, GtzcBus::Apb2, GtzcBus::Ahb1, GtzcBus::Ahb2];
    let outputs = buses.into_iter().enumerate().map(|(k, pos)| {
        let base = 0x1000 * (u32::try_from(k).unwrap() + 1);
        (
            base..base + 0x100,
            vec![step::<Positions>(1, pos, ResponseStep::Default)],
        )
    });
    let mut ch = chains_to(outputs.collect());
    for base in [0x4000, 0x1000, 0x3000, 0x2000] {
        ch.reply(&mut p, &read(base + 4));
    }
    assert_eq!(
        p.model::<Positions>(1).seen,
        [GtzcBus::Ahb2, GtzcBus::Apb1, GtzcBus::Ahb1, GtzcBus::Apb2],
        "each output's step at its own position"
    );
}

/// SAU-like attribution: the low half of the RAM is secure, the high half not; an access of the other domain is
/// forwarded with the attribution.
struct Sau;

impl MemoryAccessMiddleware<Neutral> for Sau {
    type Position = ();

    fn request(&self, (): (), req: &Request<Neutral>) -> Route<Neutral> {
        let secure = req.addr() < 0x180;
        let range = if secure { 0x100..0x180 } else { 0x180..0x200 };
        if req.attrs().secure() == secure {
            return Route::pass().within(range);
        }
        Route::forward(req.with_attrs(attrs(secure))).within(range)
    }
}

/// Middleware that passes everything (the default steps).
struct Plain;

impl MemoryAccessMiddleware<Neutral> for Plain {
    type Position = ();
}

/// APB widening: an 8-bit or 16-bit access is forwarded as the 32-bit one of its word.
struct Widen;

impl MemoryAccessMiddleware<Neutral> for Widen {
    type Position = ();

    fn request(&self, (): (), req: &Request<Neutral>) -> Route<Neutral> {
        if req.size() == Size::Word {
            return Route::pass();
        }
        Route::forward(
            req.with_addr(req.addr() & !3)
                .with_size(Size::Word, u32::MAX),
        )
    }
}

/// A DWT-like observer: counts the accesses to its watched range in its response step.
struct Dwt {
    watch: Range<u32>,
    matched: Tracked,
}

impl MemoryAccessMiddlewareMut<Neutral> for Dwt {
    type Position = ();

    fn response(
        &mut self,
        _: &mut Effects<'_>,
        (): (),
        req: &Request<Neutral>,
        reply: Reply<u32, BusError>,
    ) -> Reply<u32, BusError> {
        if self.watch.contains(&req.addr()) {
            self.matched.set(self.matched.v + 1);
        }
        reply
    }
}

/// A [`Dwt`] that watches `watch`, its count in the test cell 3.
fn dwt(watch: Range<u32>) -> Box<dyn Any> {
    Box::new(Dwt {
        watch,
        matched: Tracked { id: 3, v: 0 },
    })
}

/// A transforming response step: inverts the upper half of the reply's value.
struct Xor;

impl MemoryAccessMiddleware<Neutral> for Xor {
    type Position = ();

    fn response(
        &self,
        (): (),
        _: &Request<Neutral>,
        reply: Reply<u32, BusError>,
    ) -> Reply<u32, BusError> {
        reply.into_result().map(|v| v ^ 0xFFFF_0000).into()
    }
}

/// A response step that answers a constant without reading the reply: the RAM's word at offset 4.
struct Constant;

impl MemoryAccessMiddleware<Neutral> for Constant {
    type Position = ();

    fn response(
        &self,
        (): (),
        _: &Request<Neutral>,
        _: Reply<u32, BusError>,
    ) -> Reply<u32, BusError> {
        Reply::ok(word(4))
    }
}

/// A remap: every access of the RAM's low half goes to the same offset in its high half.
struct Remap {
    calls: u32,
}

impl MemoryAccessMiddlewareMut<Neutral> for Remap {
    type Position = ();

    fn request(&mut self, _: &mut Effects<'_>, (): (), req: &Request<Neutral>) -> Route<Neutral> {
        self.calls += 1;
        Route::forward(req.with_addr(req.addr() + 0x80)).within(0x100..0x180)
    }
}

/// A step that writes the inverted data.
struct Invert;

impl MemoryAccessMiddleware<Neutral> for Invert {
    type Position = ();

    fn request(&self, (): (), req: &Request<Neutral>) -> Route<Neutral> {
        Route::forward(req.with_data(!req.data()))
    }
}

/// A step that passes, and counts its calls.
struct Counter {
    calls: u32,
}

impl MemoryAccessMiddlewareMut<Neutral> for Counter {
    type Position = ();

    fn request(&mut self, _: &mut Effects<'_>, (): (), _: &Request<Neutral>) -> Route<Neutral> {
        self.calls += 1;
        Route::pass()
    }
}

/// A step whose range doesn't hold the bytes it is asked for.
struct Elsewhere;

impl MemoryAccessMiddleware<Neutral> for Elsewhere {
    type Position = ();

    fn request(&self, (): (), _: &Request<Neutral>) -> Route<Neutral> {
        Route::pass().within(0x180..0x200)
    }
}

/// The design's examples on the chains (SP4-PATH), without the selector's (part 4.12).
mod spike_chain_cases {
    use super::*;

    #[test]
    fn pka_answers_zero_while_busy_with_one_place_over_the_ram() {
        let mut p = TestParts::new(vec![
            ram(),
            Box::new(Pka {
                busy: Tracked { id: 7, v: 1 },
            }),
        ]);
        let mut ch = one_output(vec![request_step::<Pka>(1)]);
        assert_eq!(ch.reply(&mut p, &read(0x104)), Reply::ok(0));
        assert_eq!(ch.reply(&mut p, &read(0x1F0)), Reply::ok(0));
        assert_eq!(ch.place(&read(0x104)).map(Place::range), Some(0x100..0x200));
        assert_eq!(
            (ch.place_count(), calls(&mut p)),
            (1, 0),
            "one place, no model call"
        );
        p.model::<Pka>(1).busy.v = 0;
        p.change(cell(7));
        assert_eq!(ch.reply(&mut p, &read(0x108)), Reply::ok(word(8)));
        assert_eq!(ch.reply(&mut p, &read(0x10C)), Reply::ok(word(0xC)));
        assert_eq!(
            (ch.place_count(), calls(&mut p)),
            (1, 2),
            "the RAM's place, the RAM called"
        );
    }

    #[test]
    fn gtzc_at_four_positions_memoizes_allowed_places_and_calls_refused_ones() {
        let gtzc = Gtzc {
            secure_only: [false, true, false, true],
            tzic: Tracked { id: 9, v: 0 },
            seen: [0; 4],
        };
        let mut p = TestParts::new(vec![ram(), Box::new(gtzc)]);
        let buses = [GtzcBus::Apb1, GtzcBus::Apb2, GtzcBus::Ahb1, GtzcBus::Ahb2];
        let outputs = buses.into_iter().enumerate().map(|(k, pos)| {
            let base = 0x1000 * (u32::try_from(k).unwrap() + 1);
            (
                base..base + 0x100,
                vec![step::<Gtzc>(1, pos, ResponseStep::Default)],
            )
        });
        let mut ch = chains_to(outputs.collect());
        for base in [0x1000, 0x2000, 0x3000, 0x4000] {
            for _ in 0..3 {
                ch.reply(&mut p, &read_as(base + 4, attrs(false)));
            }
        }
        let g = p.model::<Gtzc>(1);
        assert_eq!(
            g.seen,
            [1, 3, 1, 3],
            "allowed: one walk; refused: a call per access"
        );
        assert_eq!(g.tzic.v, 0b1010);
        assert_eq!(ch.is_call(&read_as(0x1004, attrs(false))), Some(false));
        assert_eq!(ch.is_call(&read_as(0x2004, attrs(false))), Some(true));
        assert_eq!(
            ch.is_call(&read_as(0x2004, attrs(true))),
            None,
            "keyed by the attributes"
        );
        assert_eq!(
            ch.reply(&mut p, &read_as(0x2004, attrs(true))),
            Reply::ok(word(4))
        );
        assert_eq!(
            ch.is_call(&read_as(0x2004, attrs(true))),
            Some(false),
            "its own place"
        );
    }

    #[test]
    fn a_step_reading_the_attributes_keeps_a_place_per_value_and_one_reading_none_shares() {
        let mut p = TestParts::new(vec![ram(), Box::new(Sau), Box::new(Plain)]);
        let mut ch = one_output(vec![request_step::<Sau>(1)]);
        ch.reply(&mut p, &read_as(0x104, attrs(false)));
        ch.reply(&mut p, &read_as(0x108, attrs(true)));
        assert_eq!(
            ch.reply(&mut p, &read_as(0x10C, attrs(true))),
            Reply::ok(word(0xC))
        );
        assert_eq!(ch.place_count(), 2, "one per attribute value");
        let mut plain = one_output(vec![request_step::<Plain>(2)]);
        plain.reply(&mut p, &read_as(0x104, attrs(false)));
        plain.reply(&mut p, &read_as(0x104, attrs(true)));
        assert_eq!(plain.place_count(), 1);
    }

    #[test]
    fn apb_widening_works_without_a_response_step() {
        let mut p = TestParts::new(vec![ram(), Box::new(Widen)]);
        let mut ch = one_output(vec![request_step::<Widen>(1)]);
        assert_eq!(ch.reply(&mut p, &read_byte(0x109)), Reply::ok(0x0A));
        assert_eq!(ch.is_call(&read_byte(0x109)), Some(false));
        let half = read(0x10A).with_size(Size::Half, Size::Half.lanes_at(0x10A));
        assert_eq!(ch.reply(&mut p, &half), Reply::ok(0x0C0B));
    }

    #[test]
    fn an_observer_is_a_call_only_on_its_watched_places() {
        let mut p = TestParts::new(vec![ram(), dwt(0x140..0x144)]);
        let mut ch = one_output(vec![response_step::<Dwt>(1)]);
        for _ in 0..3 {
            ch.reply(&mut p, &read(0x100));
            ch.reply(&mut p, &read(0x140));
        }
        assert_eq!(ch.is_call(&read(0x100)), Some(false));
        assert_eq!(ch.is_call(&read(0x140)), Some(true));
        assert_eq!(p.model::<Dwt>(1).matched.v, 3);
    }

    #[test]
    fn one_model_at_two_positions_has_one_memo_per_position() {
        let mut p = TestParts::new(vec![ram(), Box::new(Ramcfg { calls: 0 })]);
        let outputs = vec![
            (
                0x100..0x200,
                vec![step::<Ramcfg>(1, Two::S1, ResponseStep::Default)],
            ),
            (
                0x800..0x900,
                vec![step::<Ramcfg>(1, Two::S2, ResponseStep::Default)],
            ),
        ];
        let mut ch = chains_to(outputs);
        for _ in 0..3 {
            ch.reply(&mut p, &read(0x104));
            ch.reply(&mut p, &read(0x804));
        }
        assert_eq!(p.model::<Ramcfg>(1).calls, 2);
        assert_eq!(ch.place(&read(0x104)).map(Place::range), Some(0x100..0x200));
    }

    #[test]
    fn a_target_at_two_outputs_is_reached_at_both_addresses() {
        let mut p = TestParts::new(vec![ram()]);
        let outputs = vec![(0x100..0x200, Vec::new()), (0x800..0x900, Vec::new())];
        let mut ch = chains_to(outputs);
        assert_eq!(ch.reply(&mut p, &write(0x804, 0x5A5A_5A5A)), Reply::ok(0));
        assert_eq!(
            ch.reply(&mut p, &read(0x104)),
            Reply::ok(0x5A5A_5A5A),
            "the same word"
        );
    }

    #[test]
    fn a_transforming_response_step_on_memory_stays_a_call() {
        let mut p = TestParts::new(vec![ram(), Box::new(Xor)]);
        let mut ch = one_output(vec![response_step::<Xor>(1)]);
        assert_eq!(
            ch.reply(&mut p, &read(0x104)),
            Reply::ok(word(4) ^ 0xFFFF_0000)
        );
        assert_eq!(
            ch.reply(&mut p, &read(0x104)),
            Reply::ok(word(4) ^ 0xFFFF_0000)
        );
        assert_eq!(ch.is_call(&read(0x104)), Some(true));
    }

    #[test]
    fn a_nested_bus_runs_its_steps_in_path_order() {
        let (x, paths) = Described::build();
        let mut p = x.parts();
        let mut ch = Chains::new(&paths, &x).unwrap().0;
        let req = Request::read(APB.start + 4).issued_by(x.cpu_port());
        // +4 at the input makes offset 8, aligned to 8 in front of the memory: the word at 8 (aligned first, then +4,
        // would read the word at 4).
        assert_eq!(ch.reply(&mut p, &req), Reply::ok(word(8)));
        assert!(format!("{paths:?}").contains("position"), "{paths:?}");
        assert!(format!("{ch:?}").contains("Place"), "{ch:?}");
    }

    #[test]
    fn a_port_without_reach_gets_the_default_slave() {
        let (x, paths) = Described::build();
        let mut p = x.parts();
        let mut ch = Chains::new(&paths, &x).unwrap().0;
        let cpu = Request::read(SRAM.start).issued_by(x.cpu_port());
        assert_eq!(ch.reply(&mut p, &cpu), Reply::err(BusError::Unmapped));
        let dma = Request::read(SRAM.start).issued_by(x.dma_port());
        assert_eq!(ch.reply(&mut p, &dma), Reply::ok(word(0)));
        let unattached = Request::read(SRAM.start).issued_by(MasterPort::from_parts(9, 0));
        assert_eq!(
            ch.reply(&mut p, &unattached),
            Reply::err(BusError::Unmapped),
            "a port no input names"
        );
    }
}

/// RAMCFG's test positions.
#[derive(PortIndex)]
enum Two {
    S1,
    S2,
}

/// RAMCFG at two positions: passes, and counts its calls.
struct Ramcfg {
    calls: u32,
}

impl MemoryAccessMiddlewareMut<Neutral> for Ramcfg {
    type Position = Two;

    fn request(&mut self, _: &mut Effects<'_>, _: Two, _: &Request<Neutral>) -> Route<Neutral> {
        self.calls += 1;
        Route::pass().within(0..0x10000)
    }
}

#[test]
fn a_rule_is_memoized_per_attribute_value() {
    let window = Rc::new(Window::default());
    let p = TestParts::new(vec![ram()]);
    let mut p = p.with_target(Rc::clone(&window) as _);
    let mut ch = chains_to(vec![(RAM, Vec::new())]);
    let unprivileged = NeutralAttrs::UNPRIVILEGED;
    for _ in 0..2 {
        assert_eq!(ch.reply(&mut p, &read(0x104)), Reply::ok(word(4)));
        assert_eq!(
            ch.reply(&mut p, &read_as(0x104, unprivileged)),
            Reply::ok(word(4) & 0xFFFF)
        );
        let debug = read_as(0x104, NeutralAttrs::DEBUG);
        assert_eq!(ch.reply(&mut p, &debug), Reply::err(BusError::Denied));
    }
    assert_eq!(window.rules.get(), 3, "one rule call per attribute value");
    assert_eq!(
        (ch.place_count(), calls(&mut p)),
        (3, 4),
        "a refused access runs no target"
    );
    let ruled = ch.place(&read(0x104)).map(Place::range);
    assert_eq!(
        ruled,
        Some(0x104..0x108),
        "a rule's verdict holds for the bytes it decided"
    );
}

/// A step that holds every access until a timeline that never changes has its value.
struct Stall;

impl MemoryAccessMiddleware<Neutral> for Stall {
    type Position = ();

    fn request(&self, (): (), _: &Request<Neutral>) -> Route<Neutral> {
        Route::answer(Reply::stall_until(
            &sim_periph::time::Step::now(false),
            true,
        ))
    }
}

/// The RAM's window, whose every answer stalls until a timeline that never changes has its value.
struct Stalling;

impl Target for Stalling {
    fn rules(&self, _: &dyn Any, _: &Request<Neutral>) -> Option<Result<u32, BusError>> {
        None
    }

    fn access(
        &self,
        _: &mut dyn Any,
        _: &mut Effects<'_>,
        _: &Request<Neutral>,
        _: u32,
    ) -> Reply<u32, BusError> {
        Reply::stall_until(&sim_periph::time::Step::now(false), true)
    }
}

#[test]
fn a_stalled_answer_is_a_call() {
    let mut p = TestParts::new(vec![ram(), Box::new(Stall)]);
    let mut by_step = one_output(vec![request_step::<Stall>(1)]);
    by_step.reply(&mut p, &read(0x104));
    let mut p = TestParts::new(vec![ram(), Box::new(Stall)]).with_target(Rc::new(Stalling));
    let mut by_target = chains_to(vec![(RAM, Vec::new())]);
    by_target.reply(&mut p, &read(0x104));
    let calls = (
        by_step.is_call(&read(0x104)),
        by_target.is_call(&read(0x104)),
    );
    assert_eq!(calls, (Some(true), Some(true)));
}

#[test]
fn a_byte_access_through_a_widening_forward_keeps_its_lanes() {
    let mut p = TestParts::new(vec![ram(), Box::new(Widen)]);
    let mut ch = one_output(vec![request_step::<Widen>(1)]);
    for _ in 0..2 {
        for (addr, byte) in [(0x109, 0x0A), (0x10A, 0x0B), (0x10B, 0x0C)] {
            assert_eq!(
                ch.reply(&mut p, &read_byte(addr)),
                Reply::ok(byte),
                "{addr:#x}"
            );
        }
    }
    assert_eq!(
        ch.place(&read_byte(0x109)).map(Place::range),
        Some(0x109..0x10A),
        "the accessed bytes"
    );
    assert_eq!(ch.place_count(), 3);
}

#[test]
fn a_forward_place_serves_a_neighbor_address() {
    let mut p = TestParts::new(vec![ram(), Box::new(Remap { calls: 0 })]);
    let mut ch = one_output(vec![step::<Remap>(1, (), ResponseStep::Default)]);
    assert_eq!(ch.reply(&mut p, &read(0x104)), Reply::ok(word(0x84)));
    assert_eq!(
        ch.reply(&mut p, &read(0x108)),
        Reply::ok(word(0x88)),
        "moved as the address moves"
    );
    assert_eq!(ch.reply(&mut p, &write(0x10C, 0x1234_5678)), Reply::ok(0));
    assert_eq!(ch.reply(&mut p, &write(0x110, 0x0BAD_F00D)), Reply::ok(0));
    assert_eq!(ch.reply(&mut p, &read(0x10C)), Reply::ok(0x1234_5678));
    assert_eq!(
        ch.reply(&mut p, &read(0x110)),
        Reply::ok(0x0BAD_F00D),
        "the data of the access"
    );
    assert_eq!(p.model::<Remap>(1).calls, 2, "one walk per direction");
}

/// A target that answers 1 for a secure access and 0 for another.
struct Echo;

impl Target for Echo {
    fn rules(&self, _: &dyn Any, _: &Request<Neutral>) -> Option<Result<u32, BusError>> {
        None
    }

    fn access(
        &self,
        _: &mut dyn Any,
        _: &mut Effects<'_>,
        req: &Request<Neutral>,
        _: u32,
    ) -> Reply<u32, BusError> {
        Reply::ok(u32::from(req.attrs().secure()))
    }
}

#[test]
fn a_kept_forward_carries_the_accessed_attributes_unless_a_step_replaced_them() {
    let p = TestParts::new(vec![ram(), Box::new(Sau), Box::new(Plain)]);
    let mut p = p.with_target(Rc::new(Echo));
    let mut sau = chains_to(vec![(RAM, vec![request_step::<Sau>(1)])]);
    assert_eq!(
        sau.reply(&mut p, &read_as(0x104, attrs(false))),
        Reply::ok(1),
        "attributed"
    );
    assert_eq!(
        sau.reply(&mut p, &read_as(0x108, attrs(false))),
        Reply::ok(1),
        "the kept attribution"
    );
    let mut plain = chains_to(vec![(RAM, vec![request_step::<Plain>(2)])]);
    assert_eq!(
        plain.reply(&mut p, &read_as(0x104, attrs(true))),
        Reply::ok(1)
    );
    assert_eq!(
        plain.reply(&mut p, &read_as(0x104, attrs(false))),
        Reply::ok(0),
        "the access's own"
    );
    assert_eq!((sau.place_count(), plain.place_count()), (1, 1));
}

#[test]
fn the_read_set_of_a_place() {
    let mut p = TestParts::new(vec![
        ram(),
        Box::new(Pka {
            busy: Tracked { id: 7, v: 1 },
        }),
    ]);
    let mut ch = one_output(vec![request_step::<Pka>(1)]);
    ch.reply(&mut p, &read(0x104));
    assert_eq!(
        ch.place(&read(0x104)).map(|p| p.reads().to_vec()),
        Some(vec![cell(7)])
    );
    p.model::<Pka>(1).busy.v = 0;
    p.change(cell(8));
    assert_eq!(
        ch.reply(&mut p, &read(0x104)),
        Reply::ok(0),
        "a change outside the read set keeps it"
    );
    p.change(cell(7));
    assert_eq!(
        ch.place_count(),
        1,
        "a change of a cell it read marks it, and the next access drops it"
    );
    assert_eq!(ch.reply(&mut p, &read(0x104)), Reply::ok(word(4)));
}

/// A pure step that passes every access and counts the walks it runs in; an access below 0x180 reads the test cells
/// 7 and 9, one above it the cell 8.
#[derive(Default)]
struct Picks {
    walks: Cell<u32>,
}

impl MemoryAccessMiddleware<Neutral> for Picks {
    type Position = ();

    fn request(&self, (): (), req: &Request<Neutral>) -> Route<Neutral> {
        self.walks.set(self.walks.get() + 1);
        let cells: &[u32] = if req.addr() < 0x180 { &[7, 9] } else { &[8] };
        for &cell in cells {
            track::read_in(Cells::Machine, cell);
        }
        Route::pass()
    }
}

#[test]
fn a_stale_mark_drops_no_other_place() {
    let mut p = TestParts::new(vec![ram(), Box::new(Picks::default())]);
    let mut ch = one_output(vec![request_step::<Picks>(1)]);
    let walks = |p: &mut TestParts| p.model::<Picks>(1).walks.get();
    assert_eq!(ch.reply(&mut p, &read(0x104)), Reply::ok(word(4)));
    p.change(cell(9));
    assert_eq!(ch.reply(&mut p, &read(0x184)), Reply::ok(word(0x84)));
    assert_eq!(
        (
            ch.place_count(),
            ch.place(&read(0x104)).is_none(),
            walks(&mut p)
        ),
        (1, true, 2),
        "the mark dropped the place of 0x104; the place of 0x184 took its slot"
    );
    p.change(cell(7));
    assert_eq!(ch.reply(&mut p, &read(0x184)), Reply::ok(word(0x84)));
    assert_eq!(
        (ch.place_count(), walks(&mut p)),
        (1, 2),
        "cell 7 still listed the place of 0x104, whose mark drops nothing: the place of 0x184 serves"
    );
}

#[test]
fn marks_of_two_generations_of_a_slot_drop_its_place_whatever_its_generation() {
    let mut p = TestParts::new(vec![ram(), Box::new(Walks::default())]);
    let mut ch = one_output(vec![request_step::<Walks>(1)]);
    let place = |ch: &mut Chains, p: &mut TestParts| {
        ch.access(p, PORT, (&read(0x104), Instant::ZERO))
            .1
            .unwrap()
            .0
    };
    let earlier = place(&mut ch, &mut p);
    ch.drop_place(earlier);
    let later = place(&mut ch, &mut p);
    let take = |p: &mut TestParts, ch: &mut Chains, marks: &[PlaceId]| {
        for &id in marks {
            p.marks.mark(id);
        }
        let mut taken = Vec::new();
        p.marks.take(|marked| taken.push(marked));
        for &marked in &taken {
            ch.drop_marked(marked);
        }
        (taken, ch.place_count())
    };
    assert_eq!(
        take(&mut p, &mut ch, &[earlier]),
        (vec![Marked::Place(earlier)], 1),
        "an earlier generation alone drops nothing"
    );
    assert_eq!(
        take(&mut p, &mut ch, &[earlier, later, earlier]),
        (vec![Marked::Slot(later)], 0),
        "two generations: the slot's place goes"
    );
    let again = place(&mut ch, &mut p);
    assert_eq!(
        take(&mut p, &mut ch, &[again, again]),
        (vec![Marked::Place(again)], 0),
        "one generation twice: its place"
    );
}

#[test]
fn a_chain_keeps_its_bound_of_places_and_evicts_the_least_recently_used() {
    let mut p = TestParts::new(vec![ram(), Box::new(Walks::default())]);
    let mut ch = one_output(vec![request_step::<Walks>(1)]);
    for i in 0..PLACES {
        ch.reply(&mut p, &read(RAM.start + 4 * u32::from(i)));
    }
    ch.reply(&mut p, &read(RAM.start));
    let walks = p.model::<Walks>(1).walks.get();
    assert_eq!(
        (ch.place_count(), walks),
        (usize::from(PLACES), u32::from(PLACES)),
        "one walk per place; the first place served again"
    );
    let past = RAM.start + 4 * u32::from(PLACES);
    ch.reply(&mut p, &read(past));
    let held = [RAM.start, RAM.start + 4, past].map(|a| ch.place(&read(a)).is_some());
    assert_eq!(
        (ch.place_count(), held),
        (usize::from(PLACES), [true, false, true]),
        "the place past the bound evicted the least recently used one, the second"
    );
}

#[test]
fn a_call_place_runs_no_pass_step() {
    let gtzc = Gtzc {
        secure_only: [true; 4],
        tzic: Tracked { id: 9, v: 0 },
        seen: [0; 4],
    };
    let mut p = TestParts::new(vec![ram(), Box::new(Counter { calls: 0 }), Box::new(gtzc)]);
    let gate = step::<Gtzc>(2, GtzcBus::Apb1, ResponseStep::Default);
    let mut ch = one_output(vec![request_step::<Counter>(1), gate]);
    for _ in 0..3 {
        assert_eq!(
            ch.reply(&mut p, &read_as(0x104, attrs(false))),
            Reply::ok(0)
        );
    }
    assert_eq!(ch.is_call(&read_as(0x104, attrs(false))), Some(true));
    assert_eq!(
        p.model::<Counter>(1).calls,
        1,
        "the pass step ran in the walk only"
    );
    assert_eq!(p.model::<Gtzc>(2).seen[0], 3);
}

/// A step that passes and counts its calls in a test cell: it acts.
struct Tally {
    count: Tracked,
}

impl MemoryAccessMiddlewareMut<Neutral> for Tally {
    type Position = ();

    fn request(&mut self, _: &mut Effects<'_>, (): (), _: &Request<Neutral>) -> Route<Neutral> {
        self.count.set(self.count.v + 1);
        Route::pass()
    }
}

#[test]
fn a_call_place_reaches_the_target_where_its_acting_step_passes() {
    let tally = Tally {
        count: Tracked { id: 5, v: 0 },
    };
    let mut p = TestParts::new(vec![ram(), Box::new(tally)]);
    let mut ch = one_output(vec![request_step::<Tally>(1)]);
    for _ in 0..3 {
        assert_eq!(ch.reply(&mut p, &read(0x104)), Reply::ok(word(4)));
    }
    assert_eq!(ch.is_call(&read(0x104)), Some(true));
    assert_eq!((p.model::<Tally>(1).count.v, calls(&mut p)), (3, 3));
}

#[test]
fn a_call_place_keeps_the_answer_of_a_pure_step_behind_its_acting_step() {
    let tally = Tally {
        count: Tracked { id: 5, v: 0 },
    };
    let pka = Pka {
        busy: Tracked { id: 7, v: 1 },
    };
    let mut p = TestParts::new(vec![ram(), Box::new(tally), Box::new(pka)]);
    let mut ch = one_output(vec![request_step::<Tally>(1), request_step::<Pka>(2)]);
    assert_eq!(ch.reply(&mut p, &read(0x104)), Reply::ok(0), "PKA's answer");
    p.model::<Pka>(2).busy.v = 0;
    for _ in 0..2 {
        assert_eq!(
            ch.reply(&mut p, &read(0x104)),
            Reply::ok(0),
            "the kept answer: PKA runs no more"
        );
    }
    assert_eq!(ch.is_call(&read(0x104)), Some(true));
    assert_eq!(
        (p.model::<Tally>(1).count.v, calls(&mut p)),
        (3, 0),
        "the target never runs"
    );
}

#[test]
fn a_call_place_runs_its_forwarding_steps_and_the_rules_again() {
    let p = TestParts::new(vec![ram(), Box::new(Widen), dwt(0x108..0x10C)]);
    let window = Rc::new(Window::default());
    let mut p = p.with_target(Rc::clone(&window) as _);
    let steps = vec![request_step::<Widen>(1), response_step::<Dwt>(2)];
    let mut ch = chains_to(vec![(RAM, steps)]);
    let debug = read_byte(0x109).with_attrs(NeutralAttrs::DEBUG);
    for _ in 0..2 {
        assert_eq!(ch.reply(&mut p, &read_byte(0x109)), Reply::ok(0x0A));
        assert_eq!(ch.reply(&mut p, &debug), Reply::err(BusError::Denied));
    }
    assert_eq!(ch.is_call(&read_byte(0x109)), Some(true));
    assert_eq!((window.rules.get(), p.model::<Dwt>(2).matched.v), (4, 4));
}

#[test]
fn a_constant_response_step_is_a_call_where_it_answers_the_reply_it_got() {
    let mut p = TestParts::new(vec![ram(), Box::new(Constant)]);
    let mut ch = one_output(vec![response_step::<Constant>(1)]);
    assert_eq!(
        ch.reply(&mut p, &read(0x104)),
        Reply::ok(word(4)),
        "the RAM's word, and the constant"
    );
    assert_eq!(
        ch.is_call(&read(0x104)),
        Some(true),
        "the probe tells the constant from an identity"
    );
    assert_eq!(ch.reply(&mut p, &read(0x108)), Reply::ok(word(4)));
}

#[test]
fn a_write_whose_data_a_step_replaced_is_a_call() {
    let mut p = TestParts::new(vec![ram(), Box::new(Invert)]);
    let mut ch = one_output(vec![request_step::<Invert>(1)]);
    for data in [0x1234_5678, 0x0BAD_F00D] {
        assert_eq!(ch.reply(&mut p, &write(0x104, data)), Reply::ok(0));
        assert_eq!(ch.reply(&mut p, &read(0x104)), Reply::ok(!data));
    }
    assert_eq!(ch.is_call(&write(0x104, 0)), Some(true));
    assert_eq!(ch.is_call(&read(0x104)), Some(false));
}

#[test]
fn a_place_that_does_not_hold_its_first_access_is_not_kept() {
    let mut p = TestParts::new(vec![ram(), Box::new(Elsewhere)]);
    let mut ch = one_output(vec![request_step::<Elsewhere>(1)]);
    assert_eq!(ch.reply(&mut p, &read(0x104)), Reply::ok(word(4)));
    assert_eq!(ch.place_count(), 0);
}

/// A step that holds every access until 1000 ps.
struct ReadyAt;

impl MemoryAccessMiddleware<Neutral> for ReadyAt {
    type Position = ();

    fn request(&self, (): (), _: &Request<Neutral>) -> Route<Neutral> {
        let ready = sim_periph::time::Step::now(false).then_at(Instant::from_ps(1000), true);
        Route::answer(Reply::stall_until(&ready, true))
    }
}

#[test]
fn a_stalled_answer_served_later_equals_a_fresh_walk() {
    let mut p = TestParts::new(vec![ram(), Box::new(ReadyAt)]);
    let mut ch = one_output(vec![request_step::<ReadyAt>(1)]);
    track::at(Instant::from_ps(10), 0, || ch.reply(&mut p, &read(0x104)));
    let served = track::at(Instant::from_ps(2000), 0, || ch.reply(&mut p, &read(0x104)));
    let mut fresh = one_output(vec![request_step::<ReadyAt>(1)]);
    let walked = track::at(Instant::from_ps(2000), 0, || {
        fresh.reply(&mut p, &read(0x104))
    });
    assert_eq!(
        served, walked,
        "the repeat counts from the access's own instant"
    );
}

/// A pure step that reads a timeline whose next change is at `at` ps and passes; it counts its runs.
struct Until {
    at: u64,
    walks: Cell<u32>,
}

impl MemoryAccessMiddleware<Neutral> for Until {
    type Position = ();

    fn request(&self, (): (), _: &Request<Neutral>) -> Route<Neutral> {
        self.walks.set(self.walks.get() + 1);
        let until = sim_periph::time::Step::now(false).then_at(Instant::from_ps(self.at), true);
        let _ = sim_periph::time::Now::default().value(&until);
        Route::pass()
    }
}

/// A place goes at the earliest expiry of its steps: of a step whose timeline changes at 2000 ps and one whose
/// timeline changes at 1000 ps, the place serves until 1000 ps and walks again there.
#[test]
fn a_place_goes_at_the_earliest_expiry_of_its_steps() {
    let until = |at| {
        let walks = Cell::new(0);
        Box::new(Until { at, walks }) as Box<dyn Any>
    };
    let mut p = TestParts::new(vec![ram(), until(2000), until(1000)]);
    let mut ch = one_output(vec![request_step::<Until>(1), request_step::<Until>(2)]);
    let mut walks_at = |ps| {
        let reply = track::at(Instant::from_ps(ps), 0, || ch.reply(&mut p, &read(0x104)));
        assert_eq!(reply, Reply::ok(word(4)), "at {ps} ps");
        p.model::<Until>(2).walks.get()
    };
    assert_eq!([walks_at(0), walks_at(999), walks_at(1000)], [1, 1, 2]);
}

/// APB widening to halfwords: a byte access is forwarded as the halfword access of its halfword.
struct WidenHalf;

impl MemoryAccessMiddleware<Neutral> for WidenHalf {
    type Position = ();

    fn request(&self, (): (), req: &Request<Neutral>) -> Route<Neutral> {
        let at = req.addr() & !1;
        Route::forward(
            req.with_addr(at)
                .with_size(Size::Half, Size::Half.lanes_at(at)),
        )
    }
}

#[test]
fn a_byte_through_a_halfword_widening_keeps_its_lanes() {
    let mut p = TestParts::new(vec![ram(), Box::new(WidenHalf)]);
    let mut ch = one_output(vec![request_step::<WidenHalf>(1)]);
    for addr in 0x108..0x10C {
        let byte = addr - 0x100 + 1;
        assert_eq!(
            ch.reply(&mut p, &read_byte(addr)),
            Reply::ok(byte),
            "{addr:#x}"
        );
    }
}

/// A step that passes and warns in its request step.
struct WarnsAsked;

impl MemoryAccessMiddlewareMut<Neutral> for WarnsAsked {
    type Position = ();

    fn request(&mut self, fx: &mut Effects<'_>, (): (), _: &Request<Neutral>) -> Route<Neutral> {
        fx.warn(Warning::Unmapped { offset: 1 });
        Route::pass()
    }
}

/// A step that gives the reply back and warns in its response step.
struct WarnsAnswered;

impl MemoryAccessMiddlewareMut<Neutral> for WarnsAnswered {
    type Position = ();

    fn response(
        &mut self,
        fx: &mut Effects<'_>,
        (): (),
        _: &Request<Neutral>,
        reply: Reply<u32, BusError>,
    ) -> Reply<u32, BusError> {
        fx.warn(Warning::Unmapped { offset: 2 });
        reply
    }
}

#[test]
fn a_step_that_warns_warns_once_on_each_access() {
    let mut p = TestParts::new(vec![ram(), Box::new(WarnsAsked), Box::new(WarnsAnswered)]);
    let steps = vec![
        request_step::<WarnsAsked>(1),
        response_step::<WarnsAnswered>(2),
    ];
    let mut ch = one_output(steps);
    for _ in 0..3 {
        assert_eq!(ch.reply(&mut p, &read(0x104)), Reply::ok(word(4)));
    }
    let [asked, answered] = [1, 2].map(|offset| Warning::Unmapped { offset });
    assert_eq!(p.warnings, [asked, answered].repeat(3));
    assert_eq!(ch.is_call(&read(0x104)), Some(true));
}

/// A step that acts (it counts its calls in a test cell) and forwards its `n`-th access 0x40 bytes times `n` further.
struct Hop {
    count: Tracked,
}

impl MemoryAccessMiddlewareMut<Neutral> for Hop {
    type Position = ();

    fn request(&mut self, _: &mut Effects<'_>, (): (), req: &Request<Neutral>) -> Route<Neutral> {
        let n = self.count.v;
        self.count.set(n + 1);
        Route::forward(req.with_addr(req.addr() + 0x40 * n))
    }
}

/// A [`Hop`] that has hopped no access yet, its count in the test cell 6.
fn hop() -> Box<dyn Any> {
    Box::new(Hop {
        count: Tracked { id: 6, v: 0 },
    })
}

/// A step that answers 0 below 0x140 and passes the rest.
struct Low;

impl MemoryAccessMiddleware<Neutral> for Low {
    type Position = ();

    fn request(&self, (): (), req: &Request<Neutral>) -> Route<Neutral> {
        if req.addr() < 0x140 {
            return Route::answer(Reply::ok(0));
        }
        Route::pass()
    }
}

#[test]
fn an_acting_step_that_forwards_elsewhere_gets_the_new_target_s_answer() {
    let mut p = TestParts::new(vec![ram(), hop(), Box::new(Low)]);
    let mut ch = one_output(vec![request_step::<Hop>(1), request_step::<Low>(2)]);
    assert_eq!(
        ch.reply(&mut p, &read(0x104)),
        Reply::ok(0),
        "Low's answer at 0x104"
    );
    assert_eq!(
        ch.reply(&mut p, &read(0x104)),
        Reply::ok(word(0x44)),
        "the RAM at 0x144"
    );
}

/// What a [`Switch`] does with an access: pass it, or forward it 0x40 bytes further, unchanged, or in another shape.
#[derive(Clone, Copy)]
enum Go {
    Pass,
    Hop,
    /// Forward the request as it is.
    Same,
    /// Forward it as a halfword access in the same lanes.
    Half,
    /// Forward it in the low two lanes only.
    Lanes,
    /// Forward it as a non-secure access.
    Insecure,
}

/// A step that acts (it counts its calls in a test cell) and routes its first access as `goes[0]`, the later ones
/// as `goes[1]`.
struct Switch {
    count: Tracked,
    goes: [Go; 2],
}

impl MemoryAccessMiddlewareMut<Neutral> for Switch {
    type Position = ();

    fn request(&mut self, _: &mut Effects<'_>, (): (), req: &Request<Neutral>) -> Route<Neutral> {
        let n = self.count.v;
        self.count.set(n + 1);
        match self.goes[usize::from(n > 0)] {
            Go::Pass => Route::pass(),
            Go::Hop => Route::forward(req.with_addr(req.addr() + 0x40)),
            Go::Same => Route::forward(req.clone()),
            Go::Half => Route::forward(req.with_size(Size::Half, req.lanes())),
            Go::Lanes => Route::forward(req.with_size(Size::Word, 0xFFFF)),
            Go::Insecure => Route::forward(req.with_attrs(attrs(false))),
        }
    }
}

/// A step that answers by the shape of the access: 1 for a halfword, 2 for a word in fewer than four lanes, 3 for a
/// non-secure access; it passes the rest.
struct Shape;

impl MemoryAccessMiddleware<Neutral> for Shape {
    type Position = ();

    fn request(&self, (): (), req: &Request<Neutral>) -> Route<Neutral> {
        let answer = if req.size() == Size::Half {
            1
        } else if req.lanes() != u32::MAX {
            2
        } else if !req.attrs().secure() {
            3
        } else {
            return Route::pass();
        };
        Route::answer(Reply::ok(answer))
    }
}

#[test]
fn a_forward_of_another_size_lanes_or_attributes_walks_fresh_behind_it() {
    for (go, second) in [(Go::Half, 1), (Go::Lanes, 2), (Go::Insecure, 3)] {
        let switch = Switch {
            count: Tracked { id: 6, v: 0 },
            goes: [Go::Same, go],
        };
        let mut p = TestParts::new(vec![ram(), Box::new(switch), Box::new(Shape)]);
        let mut ch = one_output(vec![request_step::<Switch>(1), request_step::<Shape>(2)]);
        assert_eq!(
            ch.reply(&mut p, &read(0x104)),
            Reply::ok(word(4)),
            "Shape passes"
        );
        assert_eq!(
            ch.reply(&mut p, &read(0x104)),
            Reply::ok(second),
            "Shape runs again"
        );
    }
}

/// A pure step that passes every access and counts the walks it runs in (a kept place runs no pure step).
#[derive(Default)]
struct Walks {
    walks: Cell<u32>,
}

impl MemoryAccessMiddleware<Neutral> for Walks {
    type Position = ();

    fn request(&self, (): (), _: &Request<Neutral>) -> Route<Neutral> {
        self.walks.set(self.walks.get() + 1);
        Route::pass()
    }
}

/// An MPU-like selector (SP4-PATH): a pure step that passes every access and counts its walks, whose key is its
/// configuration `key`, which its step doesn't read.
#[derive(Default)]
struct Keyed {
    key: Cell<u32>,
    walks: Cell<u32>,
}

impl MemoryAccessMiddleware<Neutral> for Keyed {
    type Position = ();

    fn request(&self, (): (), _: &Request<Neutral>) -> Route<Neutral> {
        self.walks.set(self.walks.get() + 1);
        Route::pass()
    }
}

impl sim_periph::access::Selector for Keyed {
    type Key = u32;

    fn key(&self) -> u32 {
        self.key.get()
    }
}

impl Chains {
    /// Every selector of `p`'s [`Keyed`] models computed again, as the machine's reselect does after a change of its
    /// cells; a part of another model has no selector.
    fn select_by(&mut self, p: &TestParts) {
        for id in 0..self.owners() {
            self.stale(id);
        }
        self.reselect(|_, part, value, _| {
            let keyed = p.models[part].downcast_ref::<Keyed>();
            keyed.is_some_and(|m| sim_periph::__private::select(m, value))
        });
    }
}

/// The chain of one [`Keyed`] step on part 1, and its chains with `bound` tables on [`PORT`].
fn keyed(bound: usize) -> (TestParts, Chains) {
    let p = TestParts::new(vec![ram(), Box::new(Keyed::default())]);
    let chain = Chain::new(vec![request_step::<Keyed>(1)], 0, RAM.start);
    let ch = Chains::of(vec![chain], vec![(PORT, vec![(RAM, 0)])], bound).unwrap();
    (p, ch)
}

/// The walks of [`keyed`]'s selector after one read of the RAM under each of `keys` in turn.
fn walks_under(p: &mut TestParts, ch: &mut Chains, keys: &[u32]) -> Vec<u32> {
    let mut walks = Vec::new();
    for &key in keys {
        p.model::<Keyed>(1).key.set(key);
        ch.select_by(p);
        let (answer, _) = ch.access(p, PORT, (&read(0x104), Instant::ZERO));
        assert_eq!(
            answer.into_reply().unwrap(),
            Reply::ok(word(4)),
            "key {key}"
        );
        walks.push(p.model::<Keyed>(1).walks.get());
    }
    walks
}

/// SP4-PATH's MPU-like selector: a switch between two known keys and back invalidates nothing; each key's table
/// keeps its place, and an access under a known key is served from it.
#[test]
fn selector_switch_reuses_the_table() {
    let (mut p, mut ch) = keyed(TABLES);
    assert_eq!(
        walks_under(&mut p, &mut ch, &[0, 1, 0, 1, 0]),
        [1, 2, 2, 2, 2],
        "key 1 walks once in a table of its own; key 0's table and place are as they were"
    );
}

/// `W4-4`: past the bound of tables a real selector's least recently used key goes with its table.
#[test]
fn eviction_past_the_table_bound_with_a_real_selector() {
    let (mut p, mut ch) = keyed(2);
    assert_eq!(
        walks_under(&mut p, &mut ch, &[0, 1, 2, 0, 2, 0, 1]),
        [1, 2, 3, 4, 4, 4, 5],
        "bound 2: key 2 evicts key 0's table and the next key 0 key 1's; keys 2 and 0 are then held, key 1 walks again"
    );
    let (mut p, mut ch) = keyed(2);
    assert_eq!(
        walks_under(&mut p, &mut ch, &[0, 1, 0, 2, 0]),
        [1, 2, 2, 3, 3],
        "the least recently used goes: key 0, used after key 1, stays when key 2 comes"
    );
}

/// A selector computed again with its value unchanged changes no port's key, a part of a model without a selector
/// selects nothing.
#[test]
fn an_unchanged_selector_keeps_the_key() {
    let models: Vec<Box<dyn Any>> = vec![
        ram(),
        Box::new(Keyed::default()),
        Box::new(Walks::default()),
    ];
    let mut p = TestParts::new(models);
    let steps = vec![request_step::<Keyed>(1), request_step::<Walks>(2)];
    let chain = Chain::new(steps, 0, RAM.start);
    let mut ch = Chains::of(vec![chain], vec![(PORT, vec![(RAM, 0)])], 2).unwrap();
    assert_eq!(ch.owners(), 2, "both parts are owners");
    assert_eq!(walks_under(&mut p, &mut ch, &[3, 3]), [1, 1]);
    assert_eq!(
        ch.ports[0].2.key,
        TableKey::UNSELECTED,
        "the first key's name"
    );
}

/// An engine with a page of RAM at [`ENGINE_RAM`], its view of [`TableKey::UNSELECTED`] current.
fn engine() -> sim_engine::Engine<(), (), (), u32> {
    let slot = sim_types::StateSlot {
        name: "r0",
        offset: 0,
        width: 4,
    };
    let layout = sim_types::StateLayout::from_vec(vec![slot]).unwrap();
    let layout = sim_types::LayoutOf::fit(layout).unwrap();
    let (config, hooks) = (
        sim_engine::EngineConfig::default(),
        sim_engine::testing::no_hooks(),
    );
    let mut jit = sim_engine::Engine::new(layout, config, hooks);
    jit.add_region(ENGINE_RAM, 0x1000, sim_engine::RegionKind::Ram)
        .unwrap();
    jit
}

/// Where [`engine`] has its RAM.
const ENGINE_RAM: u32 = 0x2000_0000;

/// The CPU's two ports, C-AHB and S-AHB as the core's port rule names them, and a DMA's port, each decoding [`RAM`] to
/// a chain of its own through a [`Keyed`] selector (on parts 1, 2, and 3), with `bound` tables per port.
fn cpu_and_dma(bound: usize) -> (Chains, TestParts) {
    let selector = || -> Box<dyn Any> { Box::new(Keyed::default()) };
    let p = TestParts::new(vec![ram(), selector(), selector(), selector()]);
    let chain = |part| Chain::new(vec![request_step::<Keyed>(part)], 0, RAM.start);
    let ports = [C_AHB, S_AHB, DMA].into_iter().enumerate();
    let decodes = ports.map(|(i, port)| (port, vec![(RAM, i)])).collect();
    let chains = (1..=3).map(chain).collect();
    (Chains::of(chains, decodes, bound).unwrap(), p)
}

/// The CPU's ports and a DMA's ([`cpu_and_dma`]).
const C_AHB: MasterPort = MasterPort::from_parts(0, 0);
const S_AHB: MasterPort = MasterPort::from_parts(0, 1);
const DMA: MasterPort = MasterPort::from_parts(1, 0);

/// The selector of `on` takes `key`, then one read of `on`, which takes the port's table of the key, and the
/// hand-over to `jit`, as the machine's next access does: the engine key of the CPU's view, for a CPU port.
fn take(
    ch: &mut Chains,
    p: &mut TestParts,
    jit: &mut sim_engine::Engine<(), (), (), u32>,
    (on, key): (MasterPort, u32),
) -> Option<TableKey> {
    let part = [C_AHB, S_AHB, DMA]
        .iter()
        .position(|&port| port == on)
        .unwrap()
        + 1;
    p.model::<Keyed>(part).key.set(key);
    ch.select_by(p);
    let req = Request::read(0x104).issued_by(on);
    ch.access(p, on, (&req, Instant::ZERO));
    let mut cache = crate::cache::Cache::new();
    ch.hand_over(&mut cache, jit);
    is_cpu(MasterId::from(on)).then(|| ch.cpu_view())
}

/// The engine's view of the CPU's table key is the tuple of its ports' keys: a key S-AHB's tables lose evicts every view
/// whose tuple holds it at S-AHB and no other. C-AHB keeps its own key, and the views of the tuples that hold the lost
/// key only at C-AHB, or not at all, stay with their page bits; the evicted view starts over. A DMA's lost key evicts
/// no view: the engine holds views of the CPU's keys only.
#[test]
fn a_cpu_port_s_lost_key_evicts_the_views_whose_tuples_hold_it() {
    let (mut ch, mut p) = cpu_and_dma(2);
    let mut jit = engine();
    for key in [0, 1, 2] {
        assert_eq!(take(&mut ch, &mut p, &mut jit, (DMA, key)), None);
    }
    assert_eq!(
        jit.memory().page_bits(ENGINE_RAM),
        PageBits::Fast,
        "a DMA's lost key evicts no view"
    );
    assert_eq!(
        take(&mut ch, &mut p, &mut jit, (S_AHB, 0)),
        Some(TableKey::UNSELECTED)
    );
    let s1 = take(&mut ch, &mut p, &mut jit, (S_AHB, 1)).unwrap();
    jit.set_page_bits(ENGINE_RAM, PageBits::Fast);
    let c1 = take(&mut ch, &mut p, &mut jit, (C_AHB, 1)).unwrap();
    jit.set_page_bits(ENGINE_RAM, PageBits::Fast);
    let current = take(&mut ch, &mut p, &mut jit, (S_AHB, 2)).unwrap();
    assert_eq!(
        [s1, c1, current].map(|k| k == TableKey::UNSELECTED),
        [false; 3],
        "(0, 1), (1, 1) and (1, 2) are views of their own"
    );
    let bits = |jit: &mut sim_engine::Engine<(), (), (), u32>, view: TableKey| {
        jit.switch_table(view);
        jit.memory().page_bits(ENGINE_RAM)
    };
    assert_eq!(
        [s1, c1, TableKey::UNSELECTED].map(|view| bits(&mut jit, view)),
        [PageBits::Fast, PageBits::Fast, PageBits::SlowAccess],
        "S-AHB's lost key 0 evicted the view (0, 0) only: (0, 1) holds 0 at C-AHB, (1, 1) not at all"
    );
}

/// The place of the last access, found by its id, answers [`Chains::holding`] only where it holds the access asked
/// about, for the access's own port, and while it is in its slot: the place the access kept, then the place that
/// served the next one; none for a word it doesn't hold, another port, or after it went.
#[test]
fn holding_takes_the_last_access_s_place_only_where_it_holds_the_access() {
    let mut p = TestParts::new(vec![ram(), Box::new(Walks::default())]);
    let mut ch = one_output(vec![request_step::<Walks>(1)]);
    let req = read(RAM.start);
    let held = |ch: &Chains, req: &Request<Neutral>| ch.holding(PORT, req).map(Place::range);
    ch.reply(&mut p, &req);
    let kept = ch.last.map(|last| last.place).unwrap();
    let range = Some(u64::from(RAM.start)..u64::from(RAM.start) + 4);
    assert_eq!(held(&ch, &req), range, "the kept place");
    ch.reply(&mut p, &req);
    assert_eq!(ch.served(), Some(kept), "served by it");
    assert_eq!(held(&ch, &req), range, "the place that served");
    assert_eq!(
        held(&ch, &read(RAM.start + 4)),
        None,
        "a word it doesn't hold"
    );
    let other = req.clone().issued_by(MasterPort::from_parts(9, 0));
    assert!(ch.holding(other.master(), &other).is_none(), "another port");
    ch.drop_place(kept);
    assert_eq!(held(&ch, &req), None, "the place went");
}

/// The place that serves an access is looked up in the port's table of the port's key: a place an access kept under
/// key 0 holds nothing under key 1.
#[test]
fn holding_looks_in_the_table_of_the_port_s_key() {
    let (mut p, mut ch) = keyed(2);
    walks_under(&mut p, &mut ch, &[0]);
    assert!(ch.holding(PORT, &read(0x104)).is_some(), "key 0's place");
    p.model::<Keyed>(1).key.set(1);
    ch.select_by(&p);
    assert!(
        ch.holding(PORT, &read(0x104)).is_none(),
        "key 1's table holds none"
    );
    p.model::<Keyed>(1).key.set(0);
    ch.select_by(&p);
    assert!(ch.holding(PORT, &read(0x104)).is_some(), "key 0's again");
}

/// A step that answers by the master of the access: 10 plus the index of its port.
struct ByMaster;

impl MemoryAccessMiddleware<Neutral> for ByMaster {
    type Position = ();

    fn request(&self, (): (), req: &Request<Neutral>) -> Route<Neutral> {
        Route::answer(Reply::ok(10 + u32::try_from(req.master().index()).unwrap()))
    }
}

#[test]
fn each_master_port_keeps_its_own_places_on_a_shared_chain() {
    let second = MasterPort::from_parts(0, 1);
    for order in [[PORT, second], [second, PORT]] {
        let mut p = TestParts::new(vec![ram(), Box::new(ByMaster)]);
        let chain = Chain::new(vec![request_step::<ByMaster>(1)], 0, RAM.start);
        let decode = vec![(RAM, 0)];
        let ports = vec![(PORT, decode.clone()), (second, decode)];
        let mut ch = Chains::of(vec![chain], ports, TABLES).unwrap();
        for _ in 0..2 {
            for port in order {
                let answer = 10 + u32::try_from(port.index()).unwrap();
                let req = Request::read(0x104).issued_by(port);
                assert_eq!(ch.reply(&mut p, &req), Reply::ok(answer), "{port:?}");
            }
        }
        let tables = [0, TABLES].map(|t| ch.lists[0].places(t).count());
        assert_eq!(tables, [1, 1], "one place per port");
    }
}

/// An access on the list of another master port than the one that issued it (a debug access on the core's port)
/// decodes by that port and walks its chain every time: it keeps no place, and the port's own place doesn't serve
/// it. The port that issued it decodes nothing of its own.
#[test]
fn an_access_on_another_port_takes_its_list_and_keeps_no_place() {
    let (second, debugger) = (
        MasterPort::from_parts(0, 1),
        MasterPort::from_parts(u32::MAX, 0),
    );
    let mut p = TestParts::new(vec![ram(), Box::new(Walks::default())]);
    let chain = Chain::new(vec![request_step::<Walks>(1)], 0, RAM.start);
    let decode = vec![(RAM, 0)];
    let ports = vec![(PORT, decode.clone()), (second, decode)];
    let mut ch = Chains::of(vec![chain], ports, TABLES).unwrap();
    let mut on = |ch: &mut Chains, port, by| {
        let req = Request::read(0x104).issued_by(by);
        let (went, _) = ch.access(&mut p, port, (&req, Instant::ZERO));
        (went.into_reply().unwrap(), p.model::<Walks>(1).walks.get())
    };
    assert_eq!(
        on(&mut ch, PORT, debugger),
        (Reply::ok(word(4)), 1),
        "walks on PORT's list"
    );
    assert_eq!(ch.lists[0].places(0).count(), 0, "and keeps no place");
    assert_eq!(
        on(&mut ch, PORT, PORT),
        (Reply::ok(word(4)), 2),
        "PORT's own access walks and keeps its place"
    );
    assert_eq!(
        on(&mut ch, PORT, PORT),
        (Reply::ok(word(4)), 2),
        "PORT's place serves PORT"
    );
    assert_eq!(
        on(&mut ch, PORT, debugger),
        (Reply::ok(word(4)), 3),
        "and not the debugger"
    );
    assert_eq!(
        on(&mut ch, second, second),
        (Reply::ok(word(4)), 4),
        "another table walks"
    );
    let tables = [0, TABLES].map(|t| ch.lists[0].places(t).count());
    assert_eq!(tables, [1, 1], "one place each, both the ports' own");
    assert_eq!(
        on(&mut ch, debugger, debugger).0,
        Reply::err(BusError::Unmapped),
        "the issuing port decodes nothing"
    );
}

#[test]
fn an_acting_step_that_routes_another_way_walks_fresh_behind_it() {
    for (goes, first, second) in [
        ([Go::Pass, Go::Hop], 0, word(0x44)),
        ([Go::Hop, Go::Pass], word(0x44), 0),
    ] {
        let switch = Switch {
            count: Tracked { id: 6, v: 0 },
            goes,
        };
        let mut p = TestParts::new(vec![ram(), Box::new(switch), Box::new(Low)]);
        let mut ch = one_output(vec![request_step::<Switch>(1), request_step::<Low>(2)]);
        assert_eq!(ch.reply(&mut p, &read(0x104)), Reply::ok(first));
        assert_eq!(
            ch.reply(&mut p, &read(0x104)),
            Reply::ok(second),
            "Low runs again"
        );
    }
}

#[test]
fn a_response_step_behind_a_changed_forward_runs_again() {
    let mut p = TestParts::new(vec![ram(), hop(), dwt(0x140..0x148)]);
    let mut ch = one_output(vec![request_step::<Hop>(1), response_step::<Dwt>(2)]);
    ch.reply(&mut p, &read(0x104));
    assert_eq!(p.model::<Dwt>(2).matched.v, 0, "0x104 isn't watched");
    assert_eq!(ch.reply(&mut p, &read(0x104)), Reply::ok(word(0x44)));
    assert_eq!(p.model::<Dwt>(2).matched.v, 1, "0x144 is");
}

#[test]
fn a_call_place_runs_the_steps_behind_an_answer_it_no_longer_gives() {
    let gtzc = Gtzc {
        secure_only: [true; 4],
        tzic: Tracked { id: 9, v: 0 },
        seen: [0; 4],
    };
    let mut p = TestParts::new(vec![ram(), Box::new(gtzc), Box::new(Counter { calls: 0 })]);
    let gate = step::<Gtzc>(1, GtzcBus::Apb1, ResponseStep::Default);
    let mut ch = one_output(vec![gate, request_step::<Counter>(2)]);
    assert_eq!(
        ch.reply(&mut p, &read_as(0x104, attrs(false))),
        Reply::ok(0),
        "refused"
    );
    p.model::<Gtzc>(1).secure_only[0] = false;
    assert_eq!(
        ch.reply(&mut p, &read_as(0x104, attrs(false))),
        Reply::ok(word(4))
    );
    assert_eq!(
        p.model::<Counter>(2).calls,
        1,
        "the step behind the answer runs"
    );
}

/// A master with one port.
#[sim_regs_macro::model]
pub mod cpu {
    use sim_periph::middleware::MasterPorts;

    /// The master.
    pub struct Cpu {}

    struct Model {}

    impl MasterPorts for Model {
        type Port = ();
    }
}

/// A second master with one port.
#[sim_regs_macro::model]
pub mod dma {
    use sim_periph::middleware::MasterPorts;

    /// The master.
    pub struct Dma {}

    struct Model {}

    impl MasterPorts for Model {
        type Port = ();
    }
}

/// Middleware that forwards every access 4 bytes further.
#[sim_regs_macro::model]
pub mod offset {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;

    /// The middleware.
    pub struct Offset {}

    struct Model {}

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        fn request(&self, (): (), req: &Request<Neutral>) -> Route<Neutral> {
            Route::forward(req.with_addr(req.addr() + 4))
        }
    }
}

/// Middleware that forwards every access to the start of its 8-byte block.
#[sim_regs_macro::model]
pub mod align {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;

    /// The middleware.
    pub struct Align {}

    struct Model {}

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        fn request(&self, (): (), req: &Request<Neutral>) -> Route<Neutral> {
            Route::forward(req.with_addr(req.addr() & !7))
        }
    }
}

/// The APB's window.
const APB: Range<u32> = 0x4000_0000..0x4000_0100;

/// The SRAM's window, which only the DMA reaches.
const SRAM: Range<u32> = 0x2000_0000..0x2000_0100;

/// A description: the CPU and the DMA on a matrix, the CPU's input through an offset of 4, the APB behind the matrix
/// with an 8-byte alignment in front of its memory, and an SRAM only the DMA reaches. Parts 0 to 5: the CPU, the DMA,
/// the offset, the alignment, the APB's memory, and the SRAM.
struct Described {
    cpu: cpu::Cpu,
    dma: dma::Dma,
    input: offset::Offset,
    output: align::Align,
    apb_memory: MemoryBlock,
    sram: MemoryBlock,
}

use crate::description::MemoryBlock;
use crate::interconnect::{Graph, paths};
use crate::{Bus, BusMatrix, Memory as MachineMemory};
use sim_periph::describe::PartState;
use sim_periph::model::Description;

impl Described {
    fn build() -> (Self, Paths) {
        let x = Self {
            cpu: cpu::Cpu::default(),
            dma: dma::Dma::default(),
            input: offset::Offset::default(),
            output: align::Align::default(),
            apb_memory: MemoryBlock::new(MachineMemory::ram(0x100)),
            sram: MemoryBlock::new(MachineMemory::ram(0x100)),
        };
        let matrix = BusMatrix::new();
        matrix.input(x.cpu.port(())).with(x.input.middleware());
        let dma = matrix.input(x.dma.port(()));
        let apb = Bus::new();
        matrix.output(APB).to(&apb);
        matrix.output(SRAM).to(&x.sram).from([dma]);
        apb.output(APB)
            .with(x.output.middleware())
            .to(&x.apb_memory);
        let graph = Graph {
            interconnects: vec![("matrix", &**matrix.state()), ("apb", &**apb.state())],
            parts: x.ids(),
        };
        let paths = paths(&graph).unwrap();
        (x, paths)
    }

    /// The parts' ids, in part order, each named "part".
    fn ids(&self) -> Vec<(PartId, &'static str)> {
        let models = [
            self.cpu.part(),
            self.dma.part(),
            self.input.part(),
            self.output.part(),
        ];
        let mut parts: Vec<&PartState> = models.iter().map(|p| &***p).collect();
        parts.extend([self.apb_memory.part(), self.sram.part()]);
        parts.iter().map(|p| (p.id(), "part")).collect()
    }

    /// The parts' models.
    fn parts(&self) -> TestParts {
        let (cpu, dma): (Box<dyn Any>, Box<dyn Any>) = (Box::new(()), Box::new(()));
        let (input, output) = (
            Box::new(self.input.create()),
            Box::new(self.output.create()),
        );
        let mut parts = TestParts::new(vec![cpu, dma, input, output, ram(), ram()]);
        parts.targets = (0..6)
            .map(|i| (i, Rc::new(Memory) as Rc<dyn Target>))
            .collect();
        parts
    }

    fn cpu_port(&self) -> MasterPort {
        self.port(self.cpu.part().id(), 0)
    }

    fn dma_port(&self) -> MasterPort {
        self.port(self.dma.part().id(), 0)
    }

    /// The index of part `id`.
    fn index(&self, id: PartId) -> usize {
        self.ids().iter().position(|(p, _)| *p == id).unwrap()
    }
}

impl Resolve for Described {
    fn part(&self, part: PartId) -> usize {
        self.index(part)
    }

    fn port(&self, part: PartId, index: usize) -> MasterPort {
        MasterPort::from_parts(u32::try_from(self.index(part)).unwrap(), index)
    }

    fn target(&self, part: PartId) -> Option<usize> {
        Some(self.index(part))
    }

    /// No model of the description is a selector.
    fn selects(&self, _: PartId) -> bool {
        false
    }
}

/// `t`, whose type is `Send`: a compile-time check.
const fn send<T: Send>(t: T) -> T {
    t
}

#[test]
fn chains_are_send() {
    let chain = send(Chain::new(vec![request_step::<Walks>(1)], 0, RAM.start));
    let chains = send(Chains::of(vec![chain], vec![(PORT, vec![(RAM, 0)])], TABLES).unwrap());
    assert_eq!(
        chains.place_count(),
        0,
        "a chain with a middleware step and a target index"
    );
}

#[test]
fn a_step_whose_part_cant_run_answers_its_error_for_that_access_only() {
    // A pure request step and an identity response step: each place they leave alone is memoized.
    for out in [1, 2] {
        let mut p = TestParts::new(vec![ram(), Box::new(Walks::default()), dwt(0..4)]);
        let mut ch = one_output(vec![request_step::<Walks>(1), response_step::<Dwt>(2)]);
        p.out = Some(out);
        let req = read(0x104);
        assert_eq!(
            ch.reply(&mut p, &req),
            Reply::err(BusError::Denied),
            "part {out} out"
        );
        assert_eq!(
            ch.is_call(&req),
            Some(true),
            "part {out} out: the place is a call"
        );
        p.out = None;
        assert_eq!(
            ch.reply(&mut p, &req),
            Reply::ok(word(4)),
            "part {out} back: the steps run, the error was this access's only"
        );
    }
}

/// `chain-ids-fit`: a machine has at most 2^16 lists, and a place of the last one names its chain exactly: a mark of
/// it drops it there.
#[test]
fn the_last_of_the_chains_an_id_can_name_gets_its_place_dropped() {
    let mut p = TestParts::new(vec![ram()]);
    let last = usize::from(u16::MAX);
    let lists = (0..=last).map(|_| Chain::new(Vec::new(), 0, RAM.start));
    let mut ch = Chains::of(lists.collect(), vec![(PORT, vec![(RAM, last)])], TABLES).unwrap();
    assert_eq!(ch.slots(), (last + 1) * usize::from(PLACES));
    let id = ch
        .access(&mut p, PORT, (&read(0x104), Instant::ZERO))
        .1
        .unwrap()
        .0;
    assert_eq!(usize::from(id.chain()), last);
    ch.drop_place(id);
    assert_eq!(ch.lists[last].places(0).count(), 0);
}

#[test]
fn more_chains_than_an_id_can_name_is_a_build_error() {
    let count = CHAINS + 1;
    let lists = (0..count).map(|_| Chain::new(Vec::new(), 0, RAM.start));
    let built = Chains::of(lists.collect(), Vec::new(), TABLES);
    assert!(
        matches!(built, Err(BuildError::TooManyChains { count: c, max: CHAINS }) if c == count),
        "{:?}",
        built.err()
    );
}

/// A port's new key gets a name no key its tables hold: an access before its selector is computed holds the first
/// name, so the selector's first key takes the next.
#[test]
fn a_new_key_s_name_is_held_by_no_table() {
    let (mut p, mut ch) = keyed(2);
    ch.access(&mut p, PORT, (&read(0x104), Instant::ZERO));
    ch.select_by(&p);
    assert_eq!(ch.ports[0].2.key, TableKey::from(1));
}

/// A new name is the counter's next one that no key in use has, past `u32::MAX` from 0 on: the ports' keys and the
/// CPU's views are named alike.
#[test]
fn a_fresh_name_wraps_and_skips_the_names_in_use() {
    let mut named = u32::MAX;
    let used = |k: TableKey| k == TableKey::UNSELECTED;
    assert_eq!(fresh_name(&mut named, used), TableKey::from(u32::MAX));
    assert_eq!(
        fresh_name(&mut named, used),
        TableKey::from(1),
        "0 is in use"
    );
    assert_eq!(named, 2);
}

/// The lead of an address on a port of many outputs takes at most `ceil(log2 n) + 1` compares of an output's first
/// address, at each output's first and last byte and in each gap: a binary search of the port's sorted outputs, not a
/// scan.
#[test]
fn an_output_is_found_among_many_in_log_steps() {
    const N: u32 = 100;
    // Outputs of 0x100 bytes every 0x200 bytes from 0x1000: a gap after each.
    let lead = |i: u32| Lead {
        target: i as usize,
        base: 0x1000 + i * 0x200,
        output: (0x1000 + i * 0x200, 0x100),
        plain: true,
    };
    let leads = Leads {
        ports: vec![(PORT, (0..N).map(lead).collect())],
    };
    let bound = u64::from(N.next_power_of_two().ilog2()) + 1;
    let compares = |addr| {
        LEAD_COMPARES.with(|n| n.set(0));
        let found = leads.lead_of(PORT, addr).map(|l| l.target);
        (found, LEAD_COMPARES.with(Cell::get))
    };
    for i in 0..N {
        let start = 0x1000 + i * 0x200;
        for (addr, found) in [
            (start, Some(i as usize)),
            (start + 0xFF, Some(i as usize)),
            (start + 0x100, None),
        ] {
            let (answer, n) = compares(addr);
            assert_eq!(answer, found, "{addr:#x}");
            assert!(n <= bound, "{addr:#x}: {n} compares, at most {bound}");
        }
    }
    assert_eq!(compares(0xFFF).0, None, "below the first output");
}
