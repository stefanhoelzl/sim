//! The front of a target (memory-access.md "The walk"): the path elements in front of a target, outermost first, as a
//! type-level list of element references ([`Front`]: [`Bare`] or [`With`]), and the framework's walk over them
//! ([`walk`]): Translate front to back, Guard (the first verdict other than `Pass` ends the walk), Timing (the
//! `Delay` rule), Reconcile, the target, Shape back to front, Observe. The elements' models are in slots
//! ([`FrontElement`]); a list only names their slots (elements do not own each other), so several fronts share an
//! element. The walk borrows each element from its owner's slots ([`Slots`]) and runs its handlers there, so the
//! cells they write are the element's own. Every element call is static. An owner takes the elements one at a time
//! into its slots ([`IntoElement`]); a window behind them is walked with register requests at both ends
//! ([`through`]).

use std::fmt;
use std::marker::PhantomData;
use std::ops::Range;

use sim_types::mem::{self, Delay, Key, Req, Until};
use sim_types::track::{self, Row};

use crate::__private::Element;
use crate::element::{DataOp, Record, Reshape, Rewrite, Seen, Verdict};
use crate::model::ModelDef;
use crate::{Bus, BusError, Instant, Request, Response, SimDuration, SlotId};

/// A path element in a [`Front`]: what an owner takes into its slots ([`IntoElement`]), and what its slot holds.
///
/// The description of a `#[model]` model whose `Model` derives `#[derive(Element)]`: a path element is a `#[model]`
/// part, so its model lives in a slot as every `#[model]` model's, and its handlers run as handlers of that slot.
///
/// Sealed: `#[derive(Element)]` implements it for a `#[model]`'s description, and nothing else can.
pub trait FrontElement: crate::__private::FrontElementSeal + Sized + 'static {
    /// The model in the element's slot, whose capabilities the walk asks.
    type Model: Element + ModelDef + Send + 'static;

    /// The model a slot of the element holds: the model the description creates.
    #[doc(hidden)]
    fn into_model(self) -> Self::Model;
}

/// A handler of the model `M` of a path element in its slot, with the bus the slots' owner lends (`None`: it lends
/// none): what [`SlotsMut::handle`] runs.
pub type ElementHandler<'h, M> = dyn FnMut(&mut M, Option<&mut dyn Bus>) + 'h;

/// The slot of a path element of type `E` (what a [`Front`] lists).
pub struct ElemRef<E>(SlotId, PhantomData<fn() -> E>);

impl<E> ElemRef<E> {
    /// The element in slot `slot`.
    #[must_use]
    pub const fn new(slot: SlotId) -> Self {
        Self(slot, PhantomData)
    }

    /// Its slot.
    #[must_use]
    pub const fn slot(self) -> SlotId {
        self.0
    }
}

impl<E> Clone for ElemRef<E> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<E> Copy for ElemRef<E> {}

impl<E> fmt::Debug for ElemRef<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ElemRef").field(&self.0.index()).finish()
    }
}

impl<E> PartialEq for ElemRef<E> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

/// Where the walk finds the elements a front names.
///
/// The slots of their owner (the machine, or a test's stand-in). An
/// element that is not in its slot (another model is there, or its own handler runs) refuses the access with
/// [`BusError::Denied`] (the slot rule) and is skipped by every other phase.
pub trait Slots {
    /// The element `at`, if it is in its slot (for its answers).
    fn element<E: FrontElement>(&self, at: ElemRef<E>) -> Option<&E::Model>;
}

/// The slots of the elements as a walk reaches them: their handlers run there.
pub trait SlotsMut: Slots {
    /// Runs `handler` on the element `at` as a handler of its slot at `now` (the bus, if the owner lends one,
    /// is for a Reconcile catch-up), with the after-handler work of a model on the cells it wrote; nothing if
    /// the element is not in its slot.
    fn handle<E: FrontElement>(
        &mut self,
        at: ElemRef<E>,
        now: Instant,
        handler: &mut ElementHandler<'_, E::Model>,
    );

    /// Runs the Observe handler `observer` on the element `at` at `now` with the owner's record of it (its
    /// warnings go to the owner's log at `now`); not a handler of its slot: the element stays as it was, so
    /// no cell is written and no after-handler work runs (memory-access.md "Invalidation",
    /// [`crate::element::Observe`]); nothing if the element is not in its slot.
    fn record<E: FrontElement>(
        &mut self,
        at: ElemRef<E>,
        now: Instant,
        observer: &mut dyn FnMut(&E::Model, &mut dyn Record),
    );
}

/// Where the elements of a front go ([`IntoElement`]): each gets a slot, the reference to it is what the front
/// lists.
pub trait Sink {
    /// Takes `element` into a slot; its reference.
    fn add<E: FrontElement>(&mut self, element: E) -> ElemRef<E>;
}

/// One path element as an owner takes it into the slots of a sink `S`.
///
/// An element (it gets
/// a slot of the sink) or, where the sink's owner has its own models (a machine description), a reference to one
/// of them.
pub trait IntoElement<S> {
    /// The element's type.
    type Element: FrontElement;

    /// Puts the element into `sink` (or names it there); its reference.
    fn into_ref(self, sink: &mut S) -> ElemRef<Self::Element>;
}

impl<S: Sink, E: FrontElement> IntoElement<S> for E {
    type Element = E;

    fn into_ref(self, sink: &mut S) -> ElemRef<E> {
        sink.add(self)
    }
}

mod sealed {
    /// Only the element lists are fronts.
    pub trait List {}
    impl List for super::Bare {}
    impl<E, R: List> List for super::With<E, R> {}
}

/// No path element: the empty [`Front`] (a direct path).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bare;

/// The path element `E`, outermost, in front of the elements `R`: a [`Front`] of at least one element, as each
/// `with` of a description makes it (`.with(a).with(b)`: `With<A, With<B>>`).
pub struct With<E, R = Bare>(ElemRef<E>, R);

impl<E, R: Copy> Clone for With<E, R> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<E, R: Copy> Copy for With<E, R> {}

impl<E, R: fmt::Debug> fmt::Debug for With<E, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("With").field(&self.0).field(&self.1).finish()
    }
}

impl<E, R: PartialEq> PartialEq for With<E, R> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0 && self.1 == other.1
    }
}

/// The list `F` with the element `E` behind it (what each `with` of a description makes of `F`).
pub type Appended<F, E> = <F as Front>::Then<With<E>>;

/// The elements in front of a target, outermost (closest to the master) first: [`Bare`] or [`With`].
///
/// Borrowed from their owner's slots ([`Slots`]) in each phase. The methods are the phases of `walk`; each takes
/// the requests the elements saw ([`Front::Views`], made by [`Front::translate`]).
pub trait Front: sealed::List + Copy + Send + Sync + 'static {
    /// The number of elements.
    const LEN: usize;
    /// Whether an element has the Timing capability.
    const TIMING: bool;
    /// Whether an element has the Reconcile capability.
    const RECONCILE: bool;
    /// The request each element sees, in its own coordinates, outermost first.
    type Views;
    /// This list followed by the list `B`.
    type Then<B: Front>: Front;

    /// This list followed by `behind`.
    fn then<B: Front>(self, behind: B) -> Self::Then<B>;

    /// The same list with the slot `s` of each element replaced by `slots(s)` (an owner that names its elements
    /// before they have slots, a machine description, resolves them when it builds the paths).
    #[must_use]
    fn resolve(self, slots: &impl Fn(SlotId) -> SlotId) -> Self;

    /// Translate phase: the requests the elements see and the one behind the last (the target's).
    fn translate<S: Slots>(&self, slots: &S, req: &mem::Request) -> (Self::Views, mem::Request);

    /// Guard phase: the depth and verdict of the first element whose verdict is not [`Verdict::Pass`], after its
    /// `refused` handler ran (an element not in its slot refuses with [`BusError::Denied`]); `None` if all pass.
    fn guard<S: SlotsMut>(&self, slots: &mut S, views: &Self::Views) -> Option<(usize, Verdict)>;

    /// Timing phase: the delay by the `Delay` rule (memory-access.md "The walk": the `Total` closest to the master plus
    /// the `Add`s in front of it; with no `Total`, the sum of all `Add`s).
    fn delay<S: Slots>(&self, slots: &S, views: &Self::Views) -> SimDuration;

    /// Reconcile phase: every element with `pending` reconciles (with the bus its slot's owner lends), outermost
    /// first.
    fn reconcile<S: SlotsMut>(&self, slots: &mut S, views: &Self::Views);

    /// Shape phase: the response `r` changed by the first `passed` elements, innermost first.
    ///
    /// # Errors
    /// The error of `r`, unchanged.
    fn shape<S: Slots>(
        &self,
        slots: &S,
        views: &Self::Views,
        passed: usize,
        r: Response,
    ) -> Response;

    /// Observe phase: the first `passed` elements that want to see the access see `seen`, outermost first.
    fn observe<S: SlotsMut>(&self, slots: &mut S, views: &Self::Views, passed: usize, seen: &Seen);

    /// Asks every element every cacheable question about `req` (the engine cache's learn step, memory-access.md
    /// "The walk") and notes in `learn` the attribute kinds the answers read, the addresses they hold for, and
    /// whether the front passes `req` as if it were not
    /// there: the request and the response unchanged, no verdict, delay, reconcile or observer (each answer
    /// `Same`/`Pass`/none; [`Learn::passes`]). The walk ends at the first element that does not pass.
    fn learn<S: Slots>(&self, slots: &S, req: &mem::Request, learn: &mut Learn);
}

impl Front for Bare {
    const LEN: usize = 0;
    const TIMING: bool = false;
    const RECONCILE: bool = false;
    type Views = ();
    type Then<B: Front> = B;

    fn then<B: Front>(self, behind: B) -> B {
        behind
    }

    fn resolve(self, _: &impl Fn(SlotId) -> SlotId) -> Self {
        self
    }

    fn translate<S: Slots>(&self, _: &S, req: &mem::Request) -> ((), mem::Request) {
        ((), *req)
    }

    fn guard<S: SlotsMut>(&self, _: &mut S, (): &()) -> Option<(usize, Verdict)> {
        None
    }

    fn delay<S: Slots>(&self, _: &S, (): &()) -> SimDuration {
        SimDuration::ZERO
    }

    fn reconcile<S: SlotsMut>(&self, _: &mut S, (): &()) {}

    fn shape<S: Slots>(&self, _: &S, (): &(), _: usize, r: Response) -> Response {
        r
    }

    fn observe<S: SlotsMut>(&self, _: &mut S, (): &(), _: usize, _: &Seen) {}

    fn learn<S: Slots>(&self, _: &S, _: &mem::Request, _: &mut Learn) {}
}

/// What walking a request through a front (and the owner's target) taught the engine cache (memory-access.md
/// "The walk").
///
/// The attribute kinds the answers read, whether the front passes the request untouched, and the addresses all
/// answers hold for (the intersection of their `within`, memory-access.md "Concepts"). An answer that holds for one
/// access only (`Until::Once`) means that nothing is kept. The cells the answers read are the walk's read set
/// ([`route_walk`]), not part of it.
#[derive(Debug)]
pub struct Learn {
    attrs: mem::AttrSet,
    once: bool,
    passes: bool,
    within: Option<Range<u32>>,
}

impl Learn {
    /// Nothing learned yet: nothing read, the front passes.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            attrs: mem::AttrSet::EMPTY,
            once: false,
            passes: true,
            within: None,
        }
    }

    /// The addresses every answer so far holds for, in the coordinates of the learned request (`None`: the whole
    /// placement).
    #[must_use]
    pub fn within(&self) -> Option<Range<u32>> {
        self.within.clone()
    }

    /// Notes that an answer holds for the addresses `within` only (in the coordinates of the learned request).
    pub fn hold(&mut self, within: Range<u32>) {
        self.within = Some(match self.within.take() {
            Some(w) => w.start.max(within.start)..w.end.min(within.end),
            None => within,
        });
    }

    /// The addresses the answers hold for, moved by `by` (wrapping): an owner that learned a request in other
    /// coordinates (a target's offsets) maps them into its own.
    pub fn shift(&mut self, by: u32) {
        if let Some(w) = &mut self.within {
            *w = w.start.wrapping_add(by)..w.end.wrapping_add(by);
        }
    }

    /// The attribute kinds the answers read.
    #[must_use]
    pub const fn attrs(&self) -> mem::AttrSet {
        self.attrs
    }

    /// Whether the front passes the request untouched.
    #[must_use]
    pub const fn passes(&self) -> bool {
        self.passes
    }

    /// Whether the engine may keep the answers: none holds for one access only.
    #[must_use]
    pub const fn kept(&self) -> bool {
        !self.once
    }

    /// Notes that the attribute kinds `attrs` were read.
    pub fn read(&mut self, attrs: mem::AttrSet) {
        self.attrs = self.attrs.union(attrs);
    }

    /// Notes that an answer holds for one access only: nothing is kept.
    pub fn once(&mut self) {
        self.once = true;
    }

    /// Notes that the front does not pass the request (an element out of its slot).
    pub fn refuse(&mut self) {
        self.passes = false;
    }

    /// Notes the answer `c` of an element (none: the element has no such capability): how long it holds and
    /// whether `neutral` says it leaves the request alone. An answer that holds until a change needs nothing
    /// more: the cells it read are in the walk's read set.
    fn answer<T>(&mut self, c: Option<mem::Cacheable<T>>, neutral: impl Fn(T) -> bool) {
        self.note(c.map(|c| (c.until, neutral(c.value), c.within)));
    }

    fn note(&mut self, answer: Option<(Until, bool, Option<Range<u32>>)>) {
        let Some((until, neutral, within)) = answer else {
            return;
        };
        if let Some(w) = within {
            self.hold(w);
        }
        if until == Until::Once {
            self.once = true;
        }
        self.passes &= neutral;
    }
}

impl Default for Learn {
    fn default() -> Self {
        Self::new()
    }
}

/// Runs `walk`, a route walk (memory-access.md "Learned answers"), recording the cells it reads: they go to
/// `reads`, in the order of the reads.
///
/// The walk runs in a frame of its own, so that its reads go to it and to no frame the walk runs in; the frame
/// closes when `walk` returns. Around each call into a path element ([`Front::learn`]) the frame records for the
/// element's slot, so each read names its slot's table (by the slot's row) and its place; a read of a cell of the
/// machine's own table is recorded as one of the machine's table. The machine maps each read to a [`CellRef`] by
/// the rows it laid out.
///
/// [`CellRef`]: crate::CellRef
pub fn route_walk<R>(reads: &mut Vec<track::Read>, walk: impl FnOnce() -> R) -> R {
    track::walk(track::Table::Machine, reads, walk)
}

/// Runs `f`, a call into the path element in the slot of row `slot`, with the reads of the walk's frame recorded
/// for the slot's table.
fn in_slot<R>(slot: Row, f: impl FnOnce() -> R) -> R {
    let outer = track::record_for(track::Table::Slot(slot));
    let r = f();
    let _ = track::record_for(outer);
    r
}

impl<E: FrontElement, R: Front> Front for With<E, R> {
    const LEN: usize = 1 + R::LEN;
    const TIMING: bool = E::Model::CAPS.timing || R::TIMING;
    const RECONCILE: bool = E::Model::CAPS.reconcile || R::RECONCILE;
    type Views = (mem::Request, R::Views);
    type Then<B: Front> = With<E, R::Then<B>>;

    fn then<B: Front>(self, behind: B) -> Self::Then<B> {
        With(self.0, self.1.then(behind))
    }

    fn resolve(self, slots: &impl Fn(SlotId) -> SlotId) -> Self {
        With(ElemRef::new(slots(self.0.0)), self.1.resolve(slots))
    }

    fn translate<S: Slots>(&self, slots: &S, req: &mem::Request) -> (Self::Views, mem::Request) {
        let rewrite = slots
            .element(self.0)
            .and_then(|e| e.__translate(&Req::new(req)));
        let behind = rewritten(req, rewrite.map(|c| c.value));
        let (views, last) = self.1.translate(slots, &behind);
        ((*req, views), last)
    }

    fn guard<S: SlotsMut>(&self, slots: &mut S, views: &Self::Views) -> Option<(usize, Verdict)> {
        let Some(e) = slots.element(self.0) else {
            return Some((0, Verdict::Fault(BusError::Denied)));
        };
        let verdict = e.__guard(&Req::new(&views.0)).map(|c| c.value);
        if let Some(v) = verdict.filter(|&v| v != Verdict::Pass) {
            slots.handle(self.0, views.0.at, &mut |e, _| {
                e.__guard_refused(&views.0, v);
            });
            return Some((0, v));
        }
        self.1
            .guard(slots, &views.1)
            .map(|(depth, v)| (depth + 1, v))
    }

    fn delay<S: Slots>(&self, slots: &S, views: &Self::Views) -> SimDuration {
        let own = slots
            .element(self.0)
            .and_then(|e| e.__timing(&Req::new(&views.0)));
        delayed(own.map(|c| c.value), &|| self.1.delay(slots, &views.1))
    }

    fn reconcile<S: SlotsMut>(&self, slots: &mut S, views: &Self::Views) {
        let pending = slots
            .element(self.0)
            .and_then(|e| e.__reconcile_pending(&Req::new(&views.0)));
        if pending.is_some_and(|c| c.value) {
            slots.handle(self.0, views.0.at, &mut |e, mut bus| {
                e.__reconcile(&views.0, lent(&mut bus));
            });
        }
        self.1.reconcile(slots, &views.1);
    }

    fn shape<S: Slots>(
        &self,
        slots: &S,
        views: &Self::Views,
        passed: usize,
        r: Response,
    ) -> Response {
        if passed == 0 {
            return r;
        }
        let r = self.1.shape(slots, &views.1, passed - 1, r);
        let shape = slots
            .element(self.0)
            .and_then(|e| e.__shape(&Req::new(&views.0)));
        reshaped(r, shape.map(|c| c.value))
    }

    fn observe<S: SlotsMut>(&self, slots: &mut S, views: &Self::Views, passed: usize, seen: &Seen) {
        if passed == 0 {
            return;
        }
        let interest = slots
            .element(self.0)
            .and_then(|e| e.__observe_interest(&Req::new(&views.0)));
        if interest.is_some_and(|c| c.value) {
            slots.record(self.0, views.0.at, &mut |e, rec| e.__observe(seen, rec));
        }
        self.1.observe(slots, &views.1, passed - 1, seen);
    }

    fn learn<S: Slots>(&self, slots: &S, req: &mem::Request, learn: &mut Learn) {
        // An element out of its slot, or in a slot whose cells have no ids (above `Row::LAST`), is refused.
        let (Some(e), Ok(row)) = (slots.element(self.0), Row::try_from(self.0.slot().index()))
        else {
            learn.refuse();
            return;
        };
        let r = &Req::new(req);
        in_slot(row, || {
            learn.answer(e.__translate(r), |v| v == Rewrite::Same);
            learn.answer(e.__guard(r), |v| v == Verdict::Pass);
            learn.answer(e.__timing(r), |v| v == Delay::Add(SimDuration::ZERO));
            learn.answer(e.__reconcile_pending(r), |v| !v);
            learn.answer(e.__shape(r), |v| v == Reshape::Same);
            learn.answer(e.__observe_interest(r), |v| !v);
        });
        learn.read(r.recorded());
        if learn.passes() {
            self.1.learn(slots, req, learn);
        }
    }
}

// The element answers are applied by the non-generic functions below, so every branch is one function's
// (region coverage counts the best instantiation of a generic function, and an element type has a capability
// or not).

/// The delay of an element answering `own` (`None`: no Timing capability) in front of the elements whose delay is
/// `behind` (asked only without a `Total`).
fn delayed(own: Option<Delay>, behind: &dyn Fn() -> SimDuration) -> SimDuration {
    match own {
        Some(Delay::Total(d)) => d,
        Some(Delay::Add(d)) => SimDuration::from_ps(d.as_ps().saturating_add(behind().as_ps())),
        None => behind(),
    }
}

/// The bus a pending element reconciles with.
///
/// # Panics
/// Without a bus (a build error where the front type is known: [`through`]).
fn lent<'a>(bus: &'a mut Option<&mut dyn Bus>) -> &'a mut dyn Bus {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: reconcile-has-bus a front with Reconcile elements is walked with a \
                  bus (`through` refuses one at build time)"
    )]
    bus.as_deref_mut().expect("a bus for the Reconcile phase")
}

/// The response `r` changed by `shape` (`None`: no Shape capability).
fn reshaped(r: Response, shape: Option<Reshape>) -> Response {
    match shape {
        Some(Reshape::Lanes { shift, mask }) => r.map(|v| (v >> shift) & mask),
        Some(Reshape::Same) | None => r,
    }
}

/// `req` as the elements behind an element answering `rewrite` see it (`None`: no Translate capability).
fn rewritten(req: &mem::Request, rewrite: Option<Rewrite>) -> mem::Request {
    match rewrite {
        None | Some(Rewrite::Same) => *req,
        Some(Rewrite::To { addr, width, data }) => {
            let mask = req.key.width.mask();
            let data = match data {
                DataOp::Same => req.data,
                DataOp::Replicate => req.data.map(|v| (v & mask) * (u32::MAX / mask)),
            };
            mem::Request {
                key: Key {
                    addr,
                    width,
                    kind: req.key.kind,
                    attrs: req.key.attrs,
                },
                data,
                at: req.at,
            }
        }
    }
}

/// What a walk gives: the response, and the delay of the access by the `Delay` rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Walked {
    /// The response, shaped.
    pub response: Response,
    /// The delay ([`Front::delay`]; zero for an access a guard refused, which never reached the Timing phase).
    pub delay: SimDuration,
}

/// The walk of `req` (as the master issued it) through `front` (its elements in `slots`) to the target `end`
/// (memory-access.md "The walk"): Translate, Guard (a verdict other than `Pass` ends the walk: the refusing element's
/// `refused` handler, then the Shape and Observe of the elements in front of it; `Silent` answers 0 and ignores a
/// store), Timing, Reconcile (with the bus the slots' owner lends), the target with the translated request (and
/// the slots, which it may reach as well), Shape innermost first, Observe with the issued request and the final
/// response.
///
/// # Panics
/// If `front` has a pending Reconcile element and the slots' owner lends no bus (a build error where the front
/// type is known: [`through`]).
pub(crate) fn walk<F: Front, S: SlotsMut>(
    front: &F,
    slots: &mut S,
    req: &mem::Request,
    end: &mut dyn FnMut(&mut S, &mem::Request) -> Response,
) -> Walked {
    let (views, inner) = front.translate(slots, req);
    if let Some((depth, verdict)) = front.guard(slots, &views) {
        let r = match verdict {
            Verdict::Fault(e) => Err(e),
            Verdict::Pass | Verdict::Silent => Ok(0),
        };
        let response = front.shape(slots, &views, depth, r);
        front.observe(
            slots,
            &views,
            depth,
            &Seen {
                request: req,
                response,
            },
        );
        return Walked {
            response,
            delay: SimDuration::ZERO,
        };
    }
    let delay = front.delay(slots, &views);
    front.reconcile(slots, &views);
    let r = end(slots, &inner);
    let response = front.shape(slots, &views, F::LEN, r);
    front.observe(
        slots,
        &views,
        F::LEN,
        &Seen {
            request: req,
            response,
        },
    );
    Walked { response, delay }
}

/// The access `req` (a register request, as the master issued it) through `front` (its elements in `slots`) to
/// the target `end`, which answers register requests in its own coordinates.
///
/// The walk (`walk`) without delay. A
/// front with a Timing or Reconcile element is a build error (memory-access.md "Limits").
///
/// # Errors
/// The verdict of a guard or the target's [`crate::BusError`].
pub fn through<F: Front, S: SlotsMut>(
    front: &F,
    slots: &mut S,
    req: &Request,
    end: &mut dyn FnMut(&mut S, &Request) -> Response,
) -> Response {
    const {
        // compile-time: the const capability probe (autoref) sets `TIMING` and `RECONCILE`; no trait bound names them
        assert!(
            !F::TIMING && !F::RECONCILE,
            "a segment front has no Timing or Reconcile element (memory-access.md \"Limits\")"
        );
    }
    walk(front, slots, req, end).response
}

#[cfg(test)]
#[path = "front_tests.rs"]
mod tests;
