//! The walk over a front (memory-access.md "The walk"): phase order, the `Delay` rule, `Silent` and `Fault` verdicts,
//! transparency for the place index, and [`Middleware`] with register requests at both ends.
#![expect(
    clippy::disallowed_types,
    reason = "test probe: the recording elements and the test's target share one log (a test double, no model)"
)]

use std::any::Any;
use std::sync::{Arc, Mutex};

use super::*;
use crate::model::Description;
use crate::{Attrs, MemBus, Size, Warning};
use sim_regs_macro::ModelWarning;

/// The slots of the path elements of a test front: each element's model in a slot of its own (slot `i + 1` is
/// `models[i]`; slot 0 would be the window's), with the trace warnings their observers recorded. The models are
/// plain values here, outside any slot's tracking; the slots lend no bus.
#[derive(Default)]
struct ElementSlots {
    models: Vec<Box<dyn Any + Send>>,
    warnings: Vec<Warning>,
}

impl Sink for ElementSlots {
    fn add<E: FrontElement>(&mut self, element: E) -> ElemRef<E> {
        self.models.push(Box::new(element.into_model()));
        ElemRef::new(SlotId::new(
            u32::try_from(self.models.len()).unwrap_or(u32::MAX),
        ))
    }
}

impl Slots for ElementSlots {
    fn element<E: FrontElement>(&self, at: ElemRef<E>) -> Option<&E::Model> {
        let i = (at.0.index() as usize).checked_sub(1)?;
        self.models.get(i)?.downcast_ref()
    }
}

impl SlotsMut for ElementSlots {
    fn handle<E: FrontElement>(
        &mut self,
        at: ElemRef<E>,
        _: Instant,
        handler: &mut ElementHandler<'_, E::Model>,
    ) {
        let i = (at.0.index() as usize).checked_sub(1);
        if let Some(e) = i.and_then(|i| self.models.get_mut(i)?.downcast_mut::<E::Model>()) {
            handler(e, None);
        }
    }

    fn record<E: FrontElement>(
        &mut self,
        at: ElemRef<E>,
        _: Instant,
        observer: &mut dyn FnMut(&E::Model, &mut dyn Record),
    ) {
        let i = (at.0.index() as usize).checked_sub(1);
        if let Some(e) = i.and_then(|i| self.models.get(i)?.downcast_ref::<E::Model>()) {
            observer(e, &mut self.warnings);
        }
    }
}

/// The elements of a test front with their slots and their list `F`, walked once per access ([`through`]).
struct Middleware<F> {
    elements: ElementSlots,
    front: F,
}

impl Middleware<Bare> {
    /// No element.
    fn new() -> Self {
        Self {
            elements: ElementSlots::default(),
            front: Bare,
        }
    }
}

impl<F: Front> Middleware<F> {
    /// The same elements with `element` behind them (on the target's side).
    fn with<E: IntoElement<ElementSlots>>(
        mut self,
        element: E,
    ) -> Middleware<Appended<F, E::Element>> {
        let behind = With(element.into_ref(&mut self.elements), Bare);
        Middleware {
            elements: self.elements,
            front: self.front.then(behind),
        }
    }

    /// Makes `req` through the elements to the target `end` (in the target's coordinates).
    fn access(&mut self, req: &Request, end: &mut dyn FnMut(&Request) -> Response) -> Response {
        through(&self.front, &mut self.elements, req, &mut |_, req| end(req))
    }

    /// Moves the trace warnings the elements raised to `out`, in order.
    fn take_warnings(&mut self, out: &mut Vec<Warning>) {
        out.append(&mut self.elements.warnings);
    }
}

impl<F: Front> fmt::Debug for Middleware<F> {
    /// The elements are behind their type; only their number shows.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Middleware")
            .field("elements", &F::LEN)
            .finish()
    }
}

/// The name of a `Rec` in the log, which is also the warning it raises when it observes an access.
#[derive(Clone, Copy, Debug, Default, ModelWarning)]
enum RecName {
    #[default]
    A,
    B,
    C,
    D,
    K,
    P,
    R,
    T,
    U,
}

/// The warning of the `Offset` element when it observes an access.
#[derive(ModelWarning)]
enum OffsetWarning {
    Observed,
}

type Log = Arc<Mutex<Vec<String>>>;

/// What a [`Rec`] answers.
#[derive(Clone, Copy, Debug)]
struct Answers {
    /// `Rewrite::To` at the address plus this offset, with this width and data operation (`None`: `Same`).
    rewrite: Option<(u32, Size, DataOp)>,
    verdict: Verdict,
    delay: Delay,
    pending: bool,
    shape: Reshape,
    interest: bool,
    until: Until,
}

/// Answers that change nothing, for the life of the build.
impl Default for Answers {
    fn default() -> Self {
        Self {
            rewrite: None,
            verdict: Verdict::Pass,
            delay: Delay::Add(SimDuration::ZERO),
            pending: false,
            shape: Reshape::Same,
            interest: false,
            until: Until::Forever,
        }
    }
}

/// An element with every capability but Target: answers as told and logs every question and handler with the
/// address it saw.
#[sim_regs_macro::model]
mod rec {
    use super::{Answers, Log, RecName};
    use crate::Bus;
    use crate::element::{
        Cacheable, Delay, Guard, Observe, Reconcile, Record, Req, Request, Reshape, Rewrite, Seen,
        Shape, Timing, Translate, Verdict,
    };
    use sim_regs_macro::Element;

    /// A recorder: its name in the log, its answers, and the log.
    pub struct Rec {
        name: RecName,
        a: Answers,
        log: Log,
    }

    #[derive(Element)]
    struct Model {}

    impl Model {
        fn note(&self, what: &str, addr: u32) {
            let mut log = self.log.lock().unwrap();
            log.push(format!("{:?} {what} {addr:#x}", *self.name));
        }

        fn kept<T>(&self, value: T) -> Cacheable<T> {
            Cacheable::new(value, self.a.until)
        }
    }

    impl Translate for Model {
        fn translate(&self, req: &Req) -> Cacheable<Rewrite> {
            self.note("translate", req.addr());
            let _ = req.width();
            let rewrite = self
                .a
                .rewrite
                .map_or(Rewrite::Same, |(by, width, data)| Rewrite::To {
                    addr: req.addr() + by,
                    width,
                    data,
                });
            self.kept(rewrite)
        }
    }

    impl Guard for Model {
        fn check(&self, req: &Req) -> Cacheable<Verdict> {
            self.note("check", req.addr());
            let _ = req.privilege();
            self.kept(self.a.verdict)
        }

        fn refused(&mut self, req: &Request, _: Verdict) {
            self.note("refused", req.key.addr);
        }
    }

    impl Timing for Model {
        fn delay(&self, req: &Req) -> Cacheable<Delay> {
            self.note("delay", req.addr());
            self.kept(self.a.delay)
        }
    }

    impl Reconcile for Model {
        fn pending(&self, req: &Req) -> Cacheable<bool> {
            self.note("pending", req.addr());
            self.kept(self.a.pending)
        }

        fn reconcile(&mut self, req: &Request, _: &mut dyn Bus) {
            self.note("reconcile", req.key.addr);
        }
    }

    impl Shape for Model {
        fn shape(&self, req: &Req) -> Cacheable<Reshape> {
            self.note("shape", req.addr());
            self.kept(self.a.shape)
        }
    }

    impl Observe for Model {
        fn interest(&self, req: &Req) -> Cacheable<bool> {
            self.note("interest", req.addr());
            self.kept(self.a.interest)
        }

        fn observe(&self, seen: &Seen, rec: &mut dyn Record) {
            let what = format!("observe {:?}", seen.response);
            self.note(&what, seen.request.key.addr);
            rec.warn((*self.name).into());
        }
    }
}

use rec::Rec;

/// The recorder `name`, answering `a` and logging into `log`.
fn rec(name: RecName, a: Answers, log: &Log) -> Rec {
    Rec::builder().name(name).a(a).log(Arc::clone(log)).build()
}

/// A register request of `size` at `addr` (a store of `data`), privileged, at 5 ps.
fn register_req(addr: u32, size: Size, data: Option<u32>) -> Request {
    Request::new(addr, size, data, Instant::from_ps(5), Attrs::PRIVILEGED)
}

/// The issued request of a word load at `addr`.
fn load(addr: u32) -> mem::Request {
    register_req(addr, Size::Word, None)
}

/// Elements whose owner lends a bus to their handlers, as the machine does ([`ElementSlots`] lend none).
struct Lent<'b>(ElementSlots, &'b mut MemBus);

impl Slots for Lent<'_> {
    fn element<E: FrontElement>(&self, at: ElemRef<E>) -> Option<&E::Model> {
        self.0.element(at)
    }
}

impl SlotsMut for Lent<'_> {
    fn handle<E: FrontElement>(
        &mut self,
        at: ElemRef<E>,
        _: Instant,
        handler: &mut ElementHandler<'_, E::Model>,
    ) {
        let i = at.slot().index() as usize - 1;
        let e = self.0.models[i].downcast_mut::<E::Model>().unwrap();
        handler(e, Some(&mut *self.1));
    }

    fn record<E: FrontElement>(
        &mut self,
        at: ElemRef<E>,
        now: Instant,
        observer: &mut dyn FnMut(&E::Model, &mut dyn Record),
    ) {
        self.0.record(at, now, observer);
    }
}

fn taken(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.lock().unwrap())
}

#[test]
fn the_walk_runs_translate_guard_timing_reconcile_target_shape_and_observe_in_order() {
    let log = Log::default();
    let outer = Answers {
        rewrite: Some((0x100, Size::Word, DataOp::Same)),
        pending: true,
        interest: true,
        ..Answers::default()
    };
    let inner = Answers {
        interest: true,
        ..Answers::default()
    };
    let mut el = ElementSlots::default();
    let front = With(
        el.add(rec(RecName::A, outer, &log)),
        With(el.add(rec(RecName::B, inner, &log)), Bare),
    );
    let mut bus = MemBus::default();
    let mut lent = Lent(el, &mut bus);
    let target_log = Arc::clone(&log);
    let walked = walk(&front, &mut lent, &load(4), &mut |_, r| {
        target_log
            .lock()
            .unwrap()
            .push(format!("target {:#x}", r.key.addr));
        Ok(0x55)
    });
    assert_eq!(
        walked,
        Walked {
            response: Ok(0x55),
            delay: SimDuration::ZERO
        }
    );
    let expected = [
        "A translate 0x4",
        "B translate 0x104",
        "A check 0x4",
        "B check 0x104",
        "A delay 0x4",
        "B delay 0x104",
        "A pending 0x4",
        "A reconcile 0x4",
        "B pending 0x104",
        "target 0x104",
        "B shape 0x104",
        "A shape 0x4",
        "A interest 0x4",
        "A observe Ok(85) 0x4",
        "B interest 0x104",
        "B observe Ok(85) 0x4",
    ];
    assert_eq!(
        taken(&log),
        expected,
        "the issued request is what observers see"
    );
    let warnings = std::mem::take(&mut lent.0.warnings);
    assert_eq!(warnings, [RecName::A, RecName::B].map(Warning::from));
}

/// The delay of a walk through elements answering `delays`, outermost first.
fn delay_of(delays: &[Delay]) -> SimDuration {
    let log = Log::default();
    let nth = |i: usize| {
        let a = Answers {
            delay: delays[i],
            ..Answers::default()
        };
        rec(RecName::D, a, &log)
    };
    let mut el = ElementSlots::default();
    let front = With(
        el.add(nth(0)),
        With(el.add(nth(1)), With(el.add(nth(2)), Bare)),
    );
    walk(&front, &mut el, &load(0), &mut |_, _| Ok(0)).delay
}

#[test]
fn the_delay_is_the_total_closest_to_the_master_plus_the_adds_in_front_of_it() {
    let ps = SimDuration::from_ps;
    let (add, total) = (|n| Delay::Add(ps(n)), |n| Delay::Total(ps(n)));
    assert_eq!(
        delay_of(&[add(1), add(2), add(4)]),
        ps(7),
        "no total: every add"
    );
    assert_eq!(
        delay_of(&[add(1), total(10), add(4)]),
        ps(11),
        "behind the total: nothing"
    );
    assert_eq!(
        delay_of(&[total(10), total(20), add(4)]),
        ps(10),
        "the closest total"
    );
    assert_eq!(delay_of(&[add(1), add(2), total(30)]), ps(33));
    assert_eq!(
        walk(
            &Bare,
            &mut ElementSlots::default(),
            &load(0),
            &mut |_, _| Ok(1)
        )
        .delay,
        SimDuration::ZERO
    );
}

/// A walk of `req` through an outer element and an inner one that refuses with `verdict`: the walk, its log.
fn refused(verdict: Verdict, req: &mem::Request) -> (Walked, Vec<String>) {
    let log = Log::default();
    let outer = Answers {
        shape: Reshape::Lanes {
            shift: 8,
            mask: 0xFF,
        },
        interest: true,
        delay: Delay::Add(SimDuration::from_ps(3)),
        ..Answers::default()
    };
    let inner = Answers {
        verdict,
        interest: true,
        ..Answers::default()
    };
    let mut el = ElementSlots::default();
    let front = With(
        el.add(rec(RecName::A, outer, &log)),
        With(el.add(rec(RecName::B, inner, &log)), Bare),
    );
    let walked = walk(&front, &mut el, req, &mut |_, _| {
        panic!("the target is not reached")
    });
    (walked, taken(&log))
}

#[test]
fn a_silent_or_faulting_guard_ends_the_walk_before_the_target() {
    let expected = |response: &str| {
        let observed = format!("A observe {response} 0x4");
        let log = [
            "A translate 0x4",
            "B translate 0x4",
            "A check 0x4",
            "B check 0x4",
        ];
        let unwound = [
            "B refused 0x4",
            "A shape 0x4",
            "A interest 0x4",
            observed.as_str(),
        ];
        log.iter()
            .chain(&unwound)
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    };
    let (walked, log) = refused(Verdict::Silent, &load(4));
    assert_eq!(
        walked,
        Walked {
            response: Ok(0),
            delay: SimDuration::ZERO
        }
    );
    assert_eq!(
        log,
        expected("Ok(0)"),
        "only the elements in front of the guard unwind"
    );
    let store = register_req(4, Size::Word, Some(9));
    assert_eq!(
        refused(Verdict::Silent, &store).0.response,
        Ok(0),
        "a store is ignored"
    );
    let (walked, log) = refused(Verdict::Fault(BusError::Denied), &load(4));
    assert_eq!(walked.response, Err(BusError::Denied));
    assert_eq!(log, expected("Err(Denied)"));
}

#[test]
fn a_rewrite_moves_the_request_and_may_replicate_the_data() {
    let log = Log::default();
    let replicate = Answers {
        rewrite: Some((0, Size::Word, DataOp::Replicate)),
        ..Answers::default()
    };
    let keep = Answers {
        rewrite: Some((0x10, Size::Half, DataOp::Same)),
        ..Answers::default()
    };
    let mut el = ElementSlots::default();
    let front = With(
        el.add(rec(RecName::R, replicate, &log)),
        With(el.add(rec(RecName::K, keep, &log)), Bare),
    );
    let store = register_req(1, Size::Byte, Some(0x1AB));
    let mut seen = None;
    walk(&front, &mut el, &store, &mut |_, r| {
        seen = Some(*r);
        Ok(0)
    });
    let seen = seen.unwrap();
    assert_eq!((seen.key.range(), seen.key.width), (0x11..0x13, Size::Half));
    assert_eq!(
        seen.data,
        Some(0xABAB_ABAB),
        "the byte in every lane, then kept"
    );
    assert_eq!(
        (seen.key.kind, seen.key.attrs, seen.at),
        (store.key.kind, store.key.attrs, store.at)
    );
}

/// What walking the elements of `m`, alone in their table, for a load taught.
fn walked<F: Front>(m: &Middleware<F>) -> Learn {
    let mut learn = Learn::new();
    m.front.learn(&m.elements, &load(0), &mut learn);
    learn
}

/// Whether the elements of `m`, alone in their table, pass a load.
fn alone<F: Front>(m: &Middleware<F>) -> bool {
    walked(m).passes()
}

#[test]
fn a_front_passes_where_every_answer_is_neutral() {
    let log = Log::default();
    let transparent = |a: Answers| alone(&Middleware::new().with(rec(RecName::T, a, &log)));
    assert!(transparent(Answers::default()));
    let mut learn = Learn::new();
    Bare.learn(&ElementSlots::default(), &load(0), &mut learn);
    assert!(learn.passes() && learn.kept(), "no element");
    let changed = [
        Answers {
            rewrite: Some((0, Size::Word, DataOp::Same)),
            ..Answers::default()
        },
        Answers {
            verdict: Verdict::Silent,
            ..Answers::default()
        },
        Answers {
            delay: Delay::Add(SimDuration::from_ps(1)),
            ..Answers::default()
        },
        Answers {
            delay: Delay::Total(SimDuration::ZERO),
            ..Answers::default()
        },
        Answers {
            pending: true,
            ..Answers::default()
        },
        Answers {
            shape: Reshape::Lanes {
                shift: 0,
                mask: 0xFF,
            },
            ..Answers::default()
        },
        Answers {
            interest: true,
            ..Answers::default()
        },
    ];
    for a in changed {
        assert!(!transparent(a), "{a:?}");
    }
    let interested = Answers {
        interest: true,
        ..Answers::default()
    };
    let two = Middleware::new()
        .with(rec(RecName::T, Answers::default(), &log))
        .with(rec(RecName::U, interested, &log));
    assert!(!alone(&two), "every element counts");
}

#[test]
fn the_walk_learns_what_the_answers_read_and_how_long_they_hold() {
    use crate::element::AttrSet;
    let log = Log::default();
    let learned = |until| {
        let a = Answers {
            until,
            ..Answers::default()
        };
        walked(&Middleware::new().with(rec(RecName::T, a, &log)))
    };
    let forever = learned(Until::Forever);
    assert!(forever.passes() && forever.kept());
    assert_eq!(forever.attrs(), AttrSet::WIDTH.union(AttrSet::PRIVILEGE));
    let change = learned(Until::Change);
    assert!(change.passes() && change.kept(), "neutral answers pass");
    let once = learned(Until::Once);
    assert!(once.passes() && !once.kept());
}

/// A walk's recording takes the reads of the elements under their own slots, and none of them reaches a frame of
/// the section the walk runs in.
#[test]
fn a_walk_records_each_element_s_reads_under_its_slot_and_apart_from_its_section() {
    use sim_types::track::{self, Read, Row, RowPlace, Table};
    // A row from word 1: cell `i` is bit `64 + i` of the buffer, as a walk records it.
    let row = RowPlace::new(std::num::NonZeroU32::MIN, 64);
    let slot = |i: u32| Row::try_from(i).unwrap();
    let (mut reads, mut outside) = (Vec::new(), Vec::new());
    let _ = track::frame(row, &mut outside, || {
        route_walk(&mut reads, || {
            track::read(row.place(1));
            super::in_slot(slot(4), || track::read(row.place(2)));
            super::in_slot(slot(5), || {
                track::read(row.place(3));
                super::in_slot(slot(6), || track::read(row.place(4)));
                track::read(row.place(5));
            });
        });
    });
    let at = |table, cell| Read { table, cell };
    let of = |i| Table::Slot(slot(i));
    assert_eq!(
        reads,
        [
            at(Table::Machine, 65),
            at(of(4), 66),
            at(of(5), 67),
            at(of(6), 68),
            at(of(5), 69)
        ]
    );
    assert!(
        outside.is_empty(),
        "the section's frame saw none of the walk's reads"
    );
}

#[test]
fn a_learn_notes_the_attributes_read_and_a_refusal() {
    use crate::element::AttrSet;
    let learn = Learn::default();
    assert_eq!(learn.attrs(), AttrSet::EMPTY);
    assert!(learn.kept());
    let mut read = Learn::new();
    read.read(AttrSet::DEBUG);
    read.read(AttrSet::MASTER);
    assert_eq!(read.attrs(), AttrSet::DEBUG.union(AttrSet::MASTER));
    read.refuse();
    assert!(!read.passes());
    assert!(format!("{read:?}").starts_with("Learn {"));
}

/// Not interested in the 16 bytes from 0x10 (and in nothing else, said with the whole placement).
#[sim_regs_macro::model]
mod ranged {
    use crate::element::{Cacheable, Observe, Record, Req, Seen, Until};
    use sim_regs_macro::Element;

    /// A ranged observer.
    pub struct Ranged {}

    #[derive(Element)]
    struct Model {}

    impl Observe for Model {
        fn interest(&self, req: &Req) -> Cacheable<bool> {
            let mut c = Cacheable::new(false, Until::Forever);
            c.within = (0x10..0x20).contains(&req.addr()).then_some(0x10..0x20);
            c
        }

        fn observe(&self, _: &Seen, _: &mut dyn Record) {}
    }
}

#[test]
fn the_answers_hold_where_all_their_ranges_meet() {
    let mut learn = Learn::new();
    learn.shift(4);
    assert_eq!(learn.within(), None, "the whole placement, wherever it is");
    learn.hold(0x100..0x400);
    learn.hold(0x200..0x800);
    assert_eq!(learn.within(), Some(0x200..0x400));
    learn.shift(0x1000);
    assert_eq!(learn.within(), Some(0x1200..0x1400), "moved");
    let mut el = ElementSlots::default();
    let front = With(el.add(ranged::Ranged::default()), Bare);
    let learned = |addr| {
        let mut learn = Learn::new();
        front.learn(&el, &load(addr), &mut learn);
        (learn.passes(), learn.within())
    };
    assert_eq!(
        learned(0x14),
        (true, Some(0x10..0x20)),
        "the element's range"
    );
    assert_eq!(learned(0x40), (true, None));
}

#[sim_regs_macro::model]
mod offset {
    use super::OffsetWarning;
    use crate::Size;
    use crate::element::{
        Cacheable, DataOp, Observe, Record, Req, Rewrite, Seen, Translate, Until,
    };
    use sim_regs_macro::Element;

    /// Adds `by` to every address, warning once per access.
    pub struct Offset {
        by: u32,
    }

    #[derive(Element)]
    struct Model {}

    impl Translate for Model {
        fn translate(&self, req: &Req) -> Cacheable<Rewrite> {
            let to = Rewrite::To {
                addr: req.addr() + *self.by,
                width: Size::Word,
                data: DataOp::Same,
            };
            Cacheable::new(to, Until::Forever)
        }
    }

    impl Observe for Model {
        fn interest(&self, _: &Req) -> Cacheable<bool> {
            Cacheable::new(true, Until::Forever)
        }

        fn observe(&self, _: &Seen, rec: &mut dyn Record) {
            rec.warn(OffsetWarning::Observed.into());
        }
    }

    /// The offset `model` adds.
    pub(super) fn by(model: &Model) -> u32 {
        *model.by
    }
}

use offset::Offset;

/// The model of an [`Offset`] in its slot.
type OffsetModel = <Offset as Description>::Model;

/// The element that adds `by`.
fn offset(by: u32) -> Offset {
    Offset::builder().by(by).build()
}

#[sim_regs_macro::model]
mod refuse {
    use crate::BusError;
    use crate::element::{Cacheable, Guard, Req, Until, Verdict};
    use sim_regs_macro::Element;

    /// Refuses every access; never warns.
    pub struct Refuse {}

    #[derive(Element)]
    struct Model {}

    impl Guard for Model {
        fn check(&self, _: &Req) -> Cacheable<Verdict> {
            Cacheable::new(Verdict::Fault(BusError::Denied), Until::Forever)
        }
    }
}

use refuse::Refuse;

#[test]
fn middleware_hands_register_requests_through_its_elements_to_the_target() {
    let mut front = Middleware::new().with(offset(0x10)).with(offset(0x100));
    assert_eq!(format!("{front:?}"), "Middleware { elements: 2 }");
    let mut seen = Vec::new();
    let req = register_req(4, Size::Word, None);
    assert_eq!(
        front.access(&req, &mut |r| {
            seen.push(*r);
            Ok(7)
        }),
        Ok(7)
    );
    assert_eq!(
        seen,
        [register_req(0x114, Size::Word, None)],
        "rebased by each element in order"
    );
    let mut warnings = Vec::new();
    front.take_warnings(&mut warnings);
    assert_eq!(warnings, [Warning::from(OffsetWarning::Observed); 2]);
    front.take_warnings(&mut warnings);
    assert_eq!(warnings.len(), 2, "taken");
    let mut el = ElementSlots::default();
    let one = With(el.add(offset(0x10)), Bare);
    let mut learn = Learn::new();
    Front::learn(&one, &el, &req, &mut learn);
    assert!(!learn.passes());
}

#[test]
fn empty_middleware_goes_straight_to_the_target() {
    let mut front = Middleware::new();
    assert_eq!(format!("{front:?}"), "Middleware { elements: 0 }");
    let store = register_req(8, Size::Half, Some(7));
    let mut seen = Vec::new();
    assert_eq!(
        front.access(&store, &mut |r| {
            seen.push(*r);
            Ok(0)
        }),
        Ok(0)
    );
    assert_eq!(seen, std::slice::from_ref(&store));
    let mut refuse = Middleware::new().with(Refuse::default());
    let mut warnings = Vec::new();
    refuse.take_warnings(&mut warnings);
    assert_eq!(warnings, [], "an element that never warns");
    let r = refuse.access(&store, &mut |_| panic!("the target sees nothing"));
    assert_eq!(r, Err(BusError::Denied));
}

#[test]
fn elements_are_taken_one_at_a_time_outermost_first() {
    let mut el = ElementSlots::default();
    let one = With(el.add(offset(0x10)), Bare);
    let (first, second) = (el.add(offset(0x10)), el.add(offset(0x100)));
    let three = With(
        el.add(offset(1)),
        With(el.add(offset(2)), With(el.add(Refuse::default()), Bare)),
    );
    let With(outer, With(middle, With(inner, Bare))) = three;
    let by = |e: ElemRef<Offset>| offset::by(el.element(e).unwrap());
    assert_eq!(
        (by(one.0), by(first), by(second), by(outer), by(middle)),
        (0x10, 0x10, 0x100, 1, 2)
    );
    assert!(el.element(inner).is_some());
    assert!(
        el.element(ElemRef::<Refuse>::new(SlotId::new(1))).is_none(),
        "another model is there"
    );
    assert_eq!(
        format!("{one:?}"),
        "With(ElemRef(1), Bare)",
        "slot 1: the first"
    );
    let req = register_req(4, Size::Word, None);
    let refused = through(&three, &mut el, &req, &mut |_, _| {
        panic!("the guard refuses")
    });
    assert_eq!(
        refused,
        Err(BusError::Denied),
        "the innermost element is walked too"
    );
    let mut seen = Vec::new();
    let r = through(
        &With(first, With(second, Bare)),
        &mut el,
        &req,
        &mut |_, r| {
            seen.push(r.addr());
            Ok(1)
        },
    );
    assert_eq!((r, seen), (Ok(1), vec![0x114]));
}

/// A clone of `t` through its `Clone` impl.
fn cloned<T: Clone>(t: &T) -> T {
    t.clone()
}

#[test]
fn lists_append_and_name_their_elements_without_owning_them() {
    let mut el = ElementSlots::default();
    let space = With(el.add(offset(0x10)), Bare);
    let segment = With(el.add(offset(0x100)), With(el.add(offset(0x1000)), Bare));
    let both = space.then(segment);
    assert_eq!(both, With(space.0, segment), "space elements first");
    assert_eq!(Bare.then(space), space);
    assert_eq!(cloned(&space.0), space.0, "a reference is a plain index");
    assert_eq!(cloned(&segment), segment, "a list is plain references");
    let req = register_req(4, Size::Word, None);
    let mut seen = Vec::new();
    let r = through(&both, &mut el, &req, &mut |_, r| {
        seen.push(r.addr());
        Ok(1)
    });
    assert_eq!((r, seen), (Ok(1), vec![0x1114]));
    let r = through(&space, &mut el, &req, &mut |_, _| Ok(2));
    assert_eq!(r, Ok(2), "the shared element serves a second list");
    let warnings = std::mem::take(&mut el.warnings);
    assert_eq!(warnings.len(), 4, "the first element warned for both walks");
}

#[test]
fn the_test_slots_hold_an_element_only_in_its_own_slot_and_run_its_handlers_there() {
    let mut el = ElementSlots::default();
    let one = el.add(offset(1));
    let mut by = 0;
    let mut add = |e: &mut OffsetModel, _: Option<&mut dyn Bus>| by += offset::by(e);
    for slot in [0, 2] {
        let out = ElemRef::<Offset>::new(SlotId::new(slot));
        assert!(el.element(out).is_none(), "slot {slot}");
        el.handle(out, Instant::ZERO, &mut add);
    }
    el.handle(one, Instant::ZERO, &mut add);
    assert_eq!(by, 1, "only the element in its slot");
    let mut seen = 0;
    let mut see = |e: &OffsetModel, _: &mut dyn Record| seen += offset::by(e);
    for slot in [0, 2] {
        el.record(
            ElemRef::<Offset>::new(SlotId::new(slot)),
            Instant::ZERO,
            &mut see,
        );
    }
    el.record(one, Instant::ZERO, &mut see);
    assert_eq!(seen, 1, "an Observe handler, too, only in its slot");
}

/// Holds the model of one element for every slot, whatever its index.
struct Everywhere(<Rec as Description>::Model);

impl Slots for Everywhere {
    fn element<E: FrontElement>(&self, _: ElemRef<E>) -> Option<&E::Model> {
        (&self.0 as &dyn Any).downcast_ref()
    }
}

/// An element in a slot whose cells have no ids (above `Row::LAST`) can't name the cells its answers read, so the
/// walk refuses it, as an element out of its slot.
#[test]
fn a_walk_refuses_an_element_in_a_slot_without_a_row() {
    let log = Log::default();
    let el = Everywhere(rec(RecName::A, Answers::default(), &log).create());
    let mut learn = Learn::new();
    let beyond = ElemRef::<Rec>::new(SlotId::new(sim_types::track::Row::LAST + 1));
    With(beyond, Bare).learn(&el, &load(0), &mut learn);
    assert!(!learn.passes(), "refused");
    let mut learn = Learn::new();
    let last = ElemRef::<Rec>::new(SlotId::new(sim_types::track::Row::LAST));
    With(last, Bare).learn(&el, &load(0), &mut learn);
    assert!(learn.passes(), "the last slot with a row");
}

#[test]
fn an_element_not_in_its_table_refuses_the_access() {
    let log = Log::default();
    let watch = Answers {
        interest: true,
        pending: true,
        delay: Delay::Add(SimDuration::from_ps(5)),
        ..Answers::default()
    };
    let mut el = ElementSlots::default();
    let front = With(
        el.add(rec(RecName::A, watch, &log)),
        With(el.add(rec(RecName::B, Answers::default(), &log)), Bare),
    );
    let mut other = ElementSlots::default();
    let walked = walk(&front, &mut other, &load(4), &mut |_, _| {
        panic!("the target is not reached")
    });
    assert_eq!(
        walked,
        Walked {
            response: Err(BusError::Denied),
            delay: SimDuration::ZERO
        }
    );
    let warnings = std::mem::take(&mut other.warnings);
    assert_eq!((taken(&log), warnings), (vec![], vec![]), "no element ran");
    let With(_, With(b, Bare)) = front;
    let mut half = ElementSlots::default();
    let c = half.add(rec(RecName::C, Answers::default(), &log));
    let walked = walk(&With(c, With(b, Bare)), &mut half, &load(4), &mut |_, _| {
        Ok(1)
    });
    assert_eq!(walked.response, Err(BusError::Denied), "the inner one");
    assert_eq!(
        taken(&log),
        [
            "C translate 0x4",
            "C check 0x4",
            "C shape 0x4",
            "C interest 0x4"
        ]
        .map(String::from)
    );
}

#[test]
fn an_element_not_in_its_table_adds_nothing_to_the_other_phases() {
    let log = Log::default();
    let watch = Answers {
        interest: true,
        pending: true,
        delay: Delay::Add(SimDuration::from_ps(5)),
        ..Answers::default()
    };
    let a = ElementSlots::default().add(rec(RecName::A, watch, &log));
    let mut other = ElementSlots::default();
    let mut learn = Learn::new();
    Front::learn(&With(a, Bare), &other, &load(0), &mut learn);
    assert!(!learn.passes(), "it does not pass");
    let views = (load(0), ());
    assert_eq!(
        Front::delay(&With(a, Bare), &other, &views),
        SimDuration::ZERO,
        "a missing element adds nothing"
    );
    Front::reconcile(&With(a, Bare), &mut other, &views);
    Front::observe(
        &With(a, Bare),
        &mut other,
        &views,
        1,
        &Seen {
            request: &load(0),
            response: Ok(0),
        },
    );
    assert_eq!(
        Front::shape(&With(a, Bare), &other, &views, 1, Ok(3)),
        Ok(3),
        "and shapes nothing"
    );
    assert_eq!(
        taken(&log),
        Vec::<String>::new(),
        "nor reconciles or observes"
    );
    let mut el = ElementSlots::default();
    let present = With(el.add(rec(RecName::P, watch, &log)), Bare);
    Front::reconcile(&present, &mut Lent(el, &mut MemBus::default()), &views);
    assert_eq!(
        taken(&log),
        ["P pending 0x0", "P reconcile 0x0"].map(String::from),
        "the same list with its element in the table"
    );
}

#[test]
fn a_front_resolves_its_references_to_the_slots_of_its_owner() {
    let mut el = ElementSlots::default();
    let front = With(el.add(offset(1)), With(el.add(offset(2)), Bare));
    let With(a, With(b, Bare)) = front.resolve(&|s| SlotId::new(s.index() + 10));
    assert_eq!((a.slot().index(), b.slot().index()), (11, 12));
    assert_eq!(Bare.resolve(&|s| s), Bare, "nothing to resolve");
}

/// A `#[model]` path element: it faults every access at 0x100 and above, and counts its refusals.
#[sim_regs_macro::model]
mod fence {
    use crate::element::{Cacheable, Guard, Req, Request, Until, Verdict};
    use crate::{BusError, State};
    use sim_regs_macro::Element;

    /// A fence.
    pub struct Fence {}

    #[derive(Element)]
    struct Model {
        refusals: State<u32>,
    }

    impl Guard for Model {
        fn check(&self, req: &Req) -> Cacheable<Verdict> {
            let verdict = if req.addr() < 0x100 {
                Verdict::Pass
            } else {
                Verdict::Fault(BusError::Denied)
            };
            Cacheable::new(verdict, Until::Forever)
        }

        fn refused(&mut self, _: &Request, _: Verdict) {
            *self.refusals += 1;
        }
    }

    /// The refusals so far.
    pub(super) fn refusals(model: &Model) -> u32 {
        *model.refusals
    }
}

#[test]
fn a_model_element_in_its_slot_runs_its_handlers_on_its_model() {
    let mut el = ElementSlots::default();
    let front = With(el.add(fence::Fence::default()), Bare);
    let passed = walk(&front, &mut el, &load(0x4), &mut |_, _| Ok(7));
    assert_eq!(passed.response, Ok(7));
    let refused = walk(&front, &mut el, &load(0x100), &mut |_, _| Ok(7));
    assert_eq!(refused.response, Err(BusError::Denied));
    assert_eq!(el.element(front.0).map(fence::refusals), Some(1));
}
