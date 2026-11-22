//! The walk of an access along its chain (memory-access.md "Places and `within`", "Pure middleware", "Acting
//! middleware", "Observers"): the request steps of the middleware in path order, the target with its access rules in
//! front of its fields, and the response steps back; and the place the first access leaves, which serves the later
//! accesses of its range.
//!
//! ```text
//!  request ─► step 0 ─► .. ─► step n-1 ─► rules ─► target
//!                                                    │
//!  reply   ◄─ step 0 ◄─ .. ◄─ step n-1 ◄─────────────┘
//!
//!  first access of a place: each step in a walk frame of its own (its reads, writes, expiry, range)
//!  later accesses:          a kept reply | the target with the kept forward | a call of the acting steps
//!
//!  a pass or a forward after a latency at step k: the access pauses (Paused); at the latency's end the owner
//!  resumes it (Chain::resume): every step from k+1, the target, and the response steps back to step 0
//! ```
//!
//! A step whose pass or forward has a latency ([`Route::after`]) pauses the access: the steps behind it and the
//! target run when the access reaches them, at the latency's end, so the target's method samples the state then. The
//! owner of the parts holds the [`Paused`] access ([`Went::Paused`]) and resumes it at that instant
//! ([`Chain::resume`]): every step from the next one runs, as in a call where a step routed other than in the walk,
//! then the response steps of the steps it passed, each with the request its request step saw. A resumed access
//! pauses again at the next such step. A walk that pauses keeps its place, a call: the step with the latency runs in
//! each call again, so its latency counts from each access's own instant, and a later access of the place pauses
//! there as the walk did.
//!
//! A [`Chain`] holds one middleware list's steps ([`Step`]: a part and its middleware at one position), its target
//! (an index the owner of the parts answers, [`Parts::answer`]), the address of the target's offset 0, and its
//! places, each in a table its owner names ([`Chain::access`]), in a store of [`PLACES`] slots, the least recently
//! used place evicted for a new one; a place that served an access its owner answered by the place's id counts as
//! used at the eviction ([`Chain::reference`]). A place's id ([`PlaceId`]) names its slot and the slot's
//! generation, which the store bumps when the place goes: the owner drops a place by its id ([`Chain::drop_place`]),
//! and the id of a place that went drops nothing; it evicts a table whole ([`Chain::drop_table`]), and a restore every
//! place ([`Chain::clear`]). A place also goes at its expiry, the next change of a timeline value a step or a rule
//! read: an access at or past it walks again. A place that goes leaves its buffers to the next walk, so a walk in
//! steady state allocates nothing. The first access of a place runs under the walk recorder (`track::walk_wrote`) and
//! leaves its [`Place`]:
//! - the range starts at the output's and intersects each step's `.within`, or without it the bytes the step saw,
//!   moved back into the accessed address's coordinates; the rules intersect it with the bytes the target sees;
//! - a step that read the attributes (`req.attrs()`, an access rule) keys the place by the attribute value;
//! - the answer is kept where no step acted: the reply of a step or a rule that answered, or the forwarded request
//!   to the target, whose address moves as far as the accessed address moves, with the rules' verdict; it carries
//!   the master and the data of each access, and its attributes unless a step replaced them;
//! - a request step that wrote a cell or raised a warning acts; a response step acts unless it's an identity: it
//!   wrote nothing, warned of nothing, read no reply value, and gave back the reply it got and a probe reply it gets
//!   once more; a timed or stalled answer acts and runs again on each access, and so does a write whose data a step
//!   replaced, since the kept forward carries the accessed data.
//!
//! A place where a step acted is a call: it runs the request steps that acted or forwarded and those behind an
//! answer the walk didn't pass, the target with its rules, and the response steps that acted; a memoized pass runs
//! nowhere, and a memoized answer is the kept reply. Where a step that runs routes the access other than in the
//! walk (another way, or a forward of another request), what the walk kept behind it doesn't hold, and every step
//! behind it runs. Serving a place allocates nothing: the call recurses along the chain, so each response step gets
//! the request its request step saw.
//!
//! The parts are reached through [`Parts`]: the owner of the models (the machine's slots and guest memory, a test's
//! list) runs each step on its part's model and answers the targets itself, with its host and memory; the reads a
//! step records go to the walk frame the walk opened, under the table the owner records for. Middleware of any
//! memory system whose attributes and errors are the chain's runs in it ([`middleware`]).

use std::any::Any;
use std::fmt;
use std::marker::PhantomData;
use std::ops::Range;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use sim_types::Instant;
use sim_types::track::{self, Expiry, Read, Table, Wrote};

use crate::access::request::{RequestForm, request_form, request_of_form};
use crate::access::{Delay, Kind, MemorySystem, Neutral, Request, Route, Way};
use crate::describe::ResponseStep;
use crate::middleware::MemoryAccessMiddlewareMut;
use crate::model::{Effects, Reply};

/// The owner of the parts of a chain: the machine's slots and guest memory, or a test's list.
///
/// It runs each step on its part's model, and it answers the chain's targets itself, with whatever it needs beside a
/// model (the machine's host, the guest memory).
pub trait Parts<M: MemorySystem> {
    /// Runs `run` on the model of part `part`, with the effects of a step of that part.
    ///
    /// # Errors
    /// The part's answer where its model can't run now (its own handler runs).
    fn run<R>(
        &mut self,
        part: usize,
        run: impl FnOnce(&mut dyn Any, &mut Effects<'_>) -> R,
    ) -> Result<R, M::Error>;

    /// What the access rules in front of the fields of target `target` decide for `req` (rebased to the target):
    /// the bits they hide, or their refusal; `None` where no rule covers the access.
    fn rules(&mut self, target: usize, req: &Request<M>) -> Option<Result<u32, M::Error>>;

    /// The answer of target `target` to `req` (rebased to the target) with the bits `hidden` hidden.
    fn answer(&mut self, target: usize, req: &Request<M>, hidden: u32) -> Reply<u32, M::Error>;

    /// The reads of a step whose answer made the access timed (a latency or a stall): they replace the reads of the
    /// last timed answer, as a target's attempt hands its own ([`crate::RegisterHost::attempt_reads`]), and the master
    /// that holds the access lists them. An owner without held accesses drops them.
    fn attempt_reads(&mut self, reads: &[Read]) {
        let _ = reads;
    }
}

/// The middleware of one model at one position, its model type erased: what a [`Step`] calls.
///
/// It is `Send` and `Sync`, so a chain that holds it behind an [`Arc`] leaves a machine `Send`.
pub trait Middleware<M: MemorySystem>: Send + Sync {
    /// The request step on `model` (the middleware's model).
    fn request(&self, model: &mut dyn Any, fx: &mut Effects<'_>, req: &Request<M>) -> Route<M>;

    /// The response step on `model` with the reply `reply` from behind it.
    fn response(
        &self,
        model: &mut dyn Any,
        fx: &mut Effects<'_>,
        req: &Request<M>,
        reply: Reply<u32, M::Error>,
    ) -> Reply<u32, M::Error>;
}

/// The middleware model `T` of the memory system `N` at the position `pos`, its steps in the chain's memory system
/// `M`.
struct At<T: MemoryAccessMiddlewareMut<N>, N: MemorySystem, M> {
    pos: T::Position,
    _systems: PhantomData<fn() -> (N, M)>,
}

/// The middleware of the model `T` of the memory system `N` at `pos`, in a chain of the memory system `M` with the
/// same attributes and errors.
///
/// It is shared by every list the step is on, of every master port, and by the description's input or output that
/// put it there: those lists own it together, and a machine moves to another thread, so it's an [`Arc`], cloned
/// only while the machine builds.
#[must_use]
pub fn middleware<T, N, M>(pos: T::Position) -> Arc<dyn Middleware<M>>
where
    T: MemoryAccessMiddlewareMut<N> + 'static,
    N: MemorySystem<Attrs = M::Attrs, Error = M::Error> + 'static,
    M: MemorySystem + 'static,
{
    Arc::new(At::<T, N, M> {
        pos,
        _systems: PhantomData,
    })
}

/// The request step of `T` as a middleware of `N`, for a request of `M`.
fn request_of<T, N, M>(
    model: &mut T,
    fx: &mut Effects<'_>,
    pos: T::Position,
    req: &Request<M>,
) -> Route<M>
where
    T: MemoryAccessMiddlewareMut<N>,
    N: MemorySystem<Attrs = M::Attrs, Error = M::Error>,
    M: MemorySystem,
{
    let req = req.clone().into_system::<N>();
    model.request(fx, pos, &req).into_system()
}

/// The response step of `T` as a middleware of `N`, for a request of `M`.
fn response_of<T, N, M>(
    model: &mut T,
    fx: &mut Effects<'_>,
    pos: T::Position,
    req: &Request<M>,
    reply: Reply<u32, M::Error>,
) -> Reply<u32, M::Error>
where
    T: MemoryAccessMiddlewareMut<N>,
    N: MemorySystem<Attrs = M::Attrs, Error = M::Error>,
    M: MemorySystem,
{
    let req = req.clone().into_system::<N>();
    model.response(fx, pos, &req, reply)
}

/// The model `T` of a step's part.
fn model_of<T: 'static>(model: &mut dyn Any) -> &mut T {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: slot-handle-model the build resolves each step's part to the slot of \
                  its part's model"
    )]
    model.downcast_mut().expect("a step of another model")
}

impl<T, N, M> Middleware<M> for At<T, N, M>
where
    T: MemoryAccessMiddlewareMut<N> + 'static,
    N: MemorySystem<Attrs = M::Attrs, Error = M::Error>,
    M: MemorySystem,
{
    fn request(&self, model: &mut dyn Any, fx: &mut Effects<'_>, req: &Request<M>) -> Route<M> {
        request_of::<T, N, M>(model_of(model), fx, self.pos, req)
    }

    fn response(
        &self,
        model: &mut dyn Any,
        fx: &mut Effects<'_>,
        req: &Request<M>,
        reply: Reply<u32, M::Error>,
    ) -> Reply<u32, M::Error> {
        response_of::<T, N, M>(model_of(model), fx, self.pos, req, reply)
    }
}

/// One step of a chain: the part whose model it runs on, whether its middleware writes a response step, and the
/// middleware at its position.
pub struct Step<M: MemorySystem> {
    part: usize,
    response: ResponseStep,
    middleware: Arc<dyn Middleware<M>>,
}

impl<M: MemorySystem> Step<M> {
    /// The step of `middleware` on the model of part `part`, whose response step is `response`.
    #[must_use]
    pub fn new(part: usize, response: ResponseStep, middleware: Arc<dyn Middleware<M>>) -> Self {
        Self {
            part,
            response,
            middleware,
        }
    }

    /// Its request step's route, and whether the step acts beside its writes: it raised a warning, or its part
    /// couldn't run it and answered for this access only.
    fn request<P: Parts<M>>(&self, parts: &mut P, req: &Request<M>) -> (Route<M>, bool) {
        let ran = parts.run(self.part, |model, fx| {
            let mark = fx.mark();
            let route = self.middleware.request(model, fx, req);
            (route, fx.mark() != mark)
        });
        ran.unwrap_or_else(|e| (Route::answer(Reply::err(e)), true))
    }

    /// Its response step's reply, and whether the step acts beside its writes ([`Step::request`]).
    fn response<P: Parts<M>>(
        &self,
        parts: &mut P,
        req: &Request<M>,
        reply: Reply<u32, M::Error>,
    ) -> (Reply<u32, M::Error>, bool) {
        let ran = parts.run(self.part, |model, fx| {
            let mark = fx.mark();
            let reply = self.middleware.response(model, fx, req, reply);
            (reply, fx.mark() != mark)
        });
        ran.unwrap_or_else(|e| (Reply::err(e), true))
    }

    const fn responds(&self) -> bool {
        matches!(self.response, ResponseStep::Written)
    }
}

/// A set of a chain's slots, one bit per slot (bit `k` for slot `k`): its width is the bound of the slots
/// ([`PLACES`]).
type Slots = u32;

/// The bound of a chain's places: the slots of its place store, one per bit of a set of slots. A `u8`, so a slot's
/// index fits an id's.
pub const PLACES: u8 = Slots::BITS.to_le_bytes()[0];

/// The id of a place: its chain, its slot in the chain's place store, and the slot's generation.
///
/// The chain is the index its owner numbers it with: an owner has at most 2^16 chains (the machine's named exception
/// `chain-ids-fit`), so the id names it exactly. The id takes 7 bytes without padding, so an
/// [`EntryIndex`](crate::EntryIndex) that names a place takes no more room than one of a page.
///
/// The store moves a slot's generation on when its place goes (dropped or evicted), so an id names one place, and
/// the id of a place that went names none: dropping by it drops nothing ([`Chain::drop_place`]). One case names a
/// live place by an id it never had: a generation wrapped past `u32::MAX` back to an old id's. Like a drop of a whole
/// slot ([`Chain::drop_slot`]), it can only drop a live place, which then walks again on its next access: it costs a
/// walk and changes no result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(C, packed)]
pub struct PlaceId {
    chain: u16,
    slot: u8,
    generation: u32,
}

impl PlaceId {
    /// The id of the place of the chain `chain` in the slot `slot` of the generation `generation`, for the tests.
    #[cfg(test)]
    pub(crate) const fn of(chain: u16, slot: u8, generation: u32) -> Self {
        Self {
            chain,
            slot,
            generation,
        }
    }

    /// The chain: the index its owner numbers it with ([`Chain::access`]).
    #[must_use]
    pub const fn chain(self) -> u16 {
        self.chain
    }

    /// The index of its slot among the slots of the chains' stores, chain by chain: `chain * PLACES + slot`, below
    /// `2^16 * PLACES`. Each slot has one, whatever the place's generation.
    #[must_use]
    pub const fn slot_index(self) -> u32 {
        self.chain as u32 * PLACES as u32 + self.slot as u32
    }

    /// The generation of its slot.
    #[must_use]
    pub const fn generation(self) -> u32 {
        self.generation
    }

    /// The id as one number, its slot's index ([`PlaceId::slot_index`]) above its generation: the ids of one slot
    /// sort side by side. [`PlaceId::from_bits`] gives the id back.
    pub(crate) const fn to_bits(self) -> u64 {
        (self.slot_index() as u64) << 32 | self.generation as u64
    }

    /// The id whose number is `bits` ([`PlaceId::to_bits`]).
    pub(crate) fn from_bits(bits: u64) -> Self {
        let [g0, g1, g2, g3, s0, s1, s2, s3] = bits.to_le_bytes();
        let index = u32::from_le_bytes([s0, s1, s2, s3]);
        let places = u32::from(PLACES);
        let [c0, c1, ..] = (index / places).to_le_bytes();
        let [slot, ..] = (index % places).to_le_bytes();
        Self {
            chain: u16::from_le_bytes([c0, c1]),
            slot,
            generation: u32::from_le_bytes([g0, g1, g2, g3]),
        }
    }
}

/// The low 16 bits of `n`: all of a chain's index, which an owner keeps below 2^16 (`chain-ids-fit`).
fn low16(n: usize) -> u16 {
    // invariant-not-enforced: chain-ids-fit the machine's build refuses more than 2^16 chains, so a chain's index
    // is its low 16 bits
    let [a, b, ..] = n.to_le_bytes();
    u16::from_le_bytes([a, b])
}

/// A place an access kept ([`Chain::access`]): its id and the cells its walk read.
pub type Kept<'a> = (PlaceId, &'a [Read]);

/// What an access did with the places of its table ([`Chain::access`]): a place served it, its walk kept one, or
/// its walk kept none (the place it left doesn't hold it).
#[derive(Clone, Copy, Debug)]
pub enum Visit<'a> {
    /// The id of the place that served the access ([`Chain::place`]).
    Served(PlaceId),
    /// The place the access's walk kept ([`Kept`]).
    Kept(PlaceId, &'a [Read]),
    /// The access walked and kept no place.
    Walked,
}

impl<'a> Visit<'a> {
    /// The place the access's walk kept, if it kept one.
    #[must_use]
    pub const fn kept(self) -> Option<Kept<'a>> {
        match self {
            Self::Kept(id, reads) => Some((id, reads)),
            Self::Served(..) | Self::Walked => None,
        }
    }

    /// The id of the place that served the access, if one did.
    #[must_use]
    pub const fn served(self) -> Option<PlaceId> {
        match self {
            Self::Served(id) => Some(id),
            Self::Kept(..) | Self::Walked => None,
        }
    }
}

/// Where an access on a chain went: it answered, or a step's latency paused it ([`Chain::resume`]).
pub enum Went<M: MemorySystem> {
    /// The access answered.
    Answered(Reply<u32, M::Error>),
    /// A step's pass or forward has a latency: the rest of the access runs at its end.
    Paused(Paused<M>),
}

impl<M: MemorySystem> Went<M> {
    /// The reply of an answered access.
    ///
    /// # Errors
    /// The paused access, for one a step's latency paused.
    pub fn into_reply(self) -> Result<Reply<u32, M::Error>, Paused<M>> {
        match self {
            Self::Answered(reply) => Ok(reply),
            Self::Paused(paused) => Err(paused),
        }
    }
}

/// An access a step's latency paused: its chain, and when and where it goes on ([`Chain::resume`]).
///
/// A master held by the latency keeps it in a machine's snapshot as its form ([`PausedForm`]); a restored one resumes
/// only on a chain it fits ([`Chain::fits`]).
pub struct Paused<M: MemorySystem> {
    chain: usize,
    pause: Box<Pause<M>>,
}

impl<M: MemorySystem> Paused<M> {
    /// When the access reaches the step behind the latency; `None`: never (a clock that stops before its edge).
    #[must_use]
    pub fn at(&self) -> Option<Instant> {
        self.pause.at
    }

    /// The chain, the index its owner numbers it with ([`Chain::access`]).
    #[must_use]
    pub const fn chain(&self) -> usize {
        self.chain
    }
}

/// The rest of a paused access: when it goes on, the step it goes on at with the request that step sees, and the
/// steps it passed, the innermost first, whose response steps run on its way back.
struct Pause<M: MemorySystem> {
    at: Option<Instant>,
    next: usize,
    req: Request<M>,
    back: Vec<Back<M>>,
}

/// A step a paused access passed: the step, the request its request step saw, the request it forwarded (whose reply
/// is narrowed to the step's request), and whether its response step runs.
struct Back<M: MemorySystem> {
    k: usize,
    req: Request<M>,
    forwarded: Option<Request<M>>,
    respond: bool,
}

/// A paused access of the neutral memory system as plain data, the framework's form of it in a machine's snapshot.
///
/// It holds its chain, when and where it goes on, and the steps it passed, each request as its form ([`RequestForm`]).
/// Only the framework makes a paused access of it again ([`Paused::from_form`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PausedForm {
    chain: usize,
    at: Option<Instant>,
    next: usize,
    req: RequestForm,
    back: Vec<BackForm>,
}

/// A step a paused access passed, as plain data ([`Back`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct BackForm {
    k: usize,
    req: RequestForm,
    forwarded: Option<RequestForm>,
    respond: bool,
}

impl Paused<Neutral> {
    /// Its form ([`PausedForm`]).
    #[must_use]
    pub fn form(&self) -> PausedForm {
        let back = self.pause.back.iter().map(|b| BackForm {
            k: b.k,
            req: request_form(&b.req),
            forwarded: b.forwarded.as_ref().map(request_form),
            respond: b.respond,
        });
        PausedForm {
            chain: self.chain,
            at: self.pause.at,
            next: self.pause.next,
            req: request_form(&self.pause.req),
            back: back.collect(),
        }
    }

    /// The paused access of `form`; `None` where one of its requests has no direction or reason
    /// ([`request_of_form`]).
    #[must_use]
    pub fn from_form(form: &PausedForm) -> Option<Self> {
        let back = form.back.iter().map(|b| {
            let forwarded = match b.forwarded {
                Some(f) => Some(request_of_form(f)?),
                None => None,
            };
            Some(Back {
                k: b.k,
                req: request_of_form(b.req)?,
                forwarded,
                respond: b.respond,
            })
        });
        let pause = Pause {
            at: form.at,
            next: form.next,
            req: request_of_form(form.req)?,
            back: back.collect::<Option<_>>()?,
        };
        Some(Self {
            chain: form.chain,
            pause: Box::new(pause),
        })
    }
}

/// Where an access went from a step on: a reply, or a pause at a step's latency behind it.
enum Onward<M: MemorySystem> {
    Reply(Reply<u32, M::Error>),
    Pause(Box<Pause<M>>),
}

impl<M: MemorySystem> Onward<M> {
    /// The access goes on at step `next` with `req`, the request that step sees, after the latency of `delay` (a
    /// pause in the buffers of `scratch`), or now through `now` without one.
    fn after(
        delay: Option<Delay>,
        (next, req): (usize, &Request<M>),
        scratch: &mut Scratch<M>,
        now: impl FnOnce(&mut Scratch<M>) -> Self,
    ) -> Self {
        match delay {
            None => now(scratch),
            Some(Delay(at)) => Self::Pause(scratch.pause(at, (next, req))),
        }
    }

    /// Back through step `k`, whose request step saw `req` and forwarded `forwarded`: a reply, narrowed to `req`,
    /// through `then` (the step's response, if it runs); a pause records the step, whose response step runs if
    /// `respond`.
    fn back(
        self,
        (k, req, forwarded): (usize, &Request<M>, Option<Request<M>>),
        respond: bool,
        then: impl FnOnce(Reply<u32, M::Error>) -> Reply<u32, M::Error>,
    ) -> Self {
        match self {
            Self::Reply(reply) => {
                let reply = match &forwarded {
                    Some(forwarded) => narrowed(req, forwarded, reply),
                    None => reply,
                };
                Self::Reply(then(reply))
            }
            Self::Pause(mut pause) => {
                pause.back.push(Back {
                    k,
                    req: req.clone(),
                    forwarded,
                    respond,
                });
                Self::Pause(pause)
            }
        }
    }

    /// Where the access went on the chain `chain`.
    fn on(self, chain: usize) -> Went<M> {
        match self {
            Self::Reply(reply) => Went::Answered(reply),
            Self::Pause(pause) => Went::Paused(Paused { chain, pause }),
        }
    }
}

/// One middleware list as an access runs it.
///
/// It holds its steps in path order, its target (an index whose answers the owner of the parts gives,
/// [`Parts::answer`]), the address of the target's offset 0, and the places its accesses left, each in its table.
pub struct Chain<M: MemorySystem> {
    course: Course<M>,
    store: Store<M>,
}

/// What an access runs along a chain: its steps in path order, its target, and the address of the target's offset 0.
struct Course<M: MemorySystem> {
    steps: Vec<Step<M>>,
    target: usize,
    base: u32,
}

/// A chain's places, each in a slot of its own ([`PLACES`] slots at most), the buffers the places that went left for
/// the next walks, the buffers of its accesses ([`Scratch`]), and the clock of the places' uses.
struct Store<M: MemorySystem> {
    slots: Vec<Slot<M>>,
    spare: Vec<Buffers<M>>,
    scratch: Scratch<M>,
    clock: u64,
    /// The slots whose places served an access the owner answered by the place's id since the last eviction
    /// ([`Chain::reference`]): they count as used at the next one.
    referenced: Slots,
    /// The slots whose places went since the owner's last take ([`Chain::take_went`]).
    went: Slots,
}

/// The buffers a chain's accesses reuse, so an access in steady state allocates nothing, a paused one included: the
/// list of a step's reads, and the pauses the resumes gave back, each box and each list of the steps a pause passed
/// apart, emptied.
struct Scratch<M: MemorySystem> {
    reads: Vec<Read>,
    pauses: Vec<Box<Pause<M>>>,
    backs: Vec<Vec<Back<M>>>,
}

impl<M: MemorySystem> Scratch<M> {
    /// Empty buffers.
    const fn new() -> Self {
        Self {
            reads: Vec::new(),
            pauses: Vec::new(),
            backs: Vec::new(),
        }
    }

    /// A pause that goes on at `at`, at step `next` with `req`, the request that step sees, in buffers a resume gave
    /// back where there are.
    fn pause(&mut self, at: Option<Instant>, (next, req): (usize, &Request<M>)) -> Box<Pause<M>> {
        let pause = Pause {
            at,
            next,
            req: req.clone(),
            back: self.backs.pop().unwrap_or_default(),
        };
        match self.pauses.pop() {
            Some(mut boxed) => {
                *boxed = pause;
                boxed
            }
            None => Box::new(pause),
        }
    }
}

/// The place of a store that holds an access ([`Store::holding`]): its slot and the slot's generation, the place, and
/// the buffers for its call's steps.
type Holding<'a, M> = ((u8, u32), &'a Place<M>, &'a mut Scratch<M>);

/// A slot of a place store: its generation, when its place last served (the store's clock), and its place.
struct Slot<M: MemorySystem> {
    generation: u32,
    used: u64,
    place: Option<Place<M>>,
}

/// The buffers of a place: the cells its walk read and what a call of it runs.
struct Buffers<M: MemorySystem> {
    reads: Vec<Read>,
    calls: Calls<M>,
}

impl<M: MemorySystem> Buffers<M> {
    /// Empty buffers.
    const fn new() -> Self {
        Self {
            reads: Vec::new(),
            calls: Calls {
                runs: Vec::new(),
                walked: Vec::new(),
            },
        }
    }
}

impl<M: MemorySystem> Store<M> {
    /// The place of the table `table` that holds `req`, an access at `at`, now the most recently used, with the
    /// buffers for its call's steps; a place whose expiry `at` reached goes instead, as a dropped place does.
    fn holding(&mut self, table: usize, req: &Request<M>, at: Instant) -> Option<Holding<'_, M>> {
        let clock = self.clock;
        let holding = |(k, s): (usize, &Slot<M>)| {
            let place = s.place.as_ref()?;
            (place.table == table && place.holds(req)).then_some((k, place.expiry))
        };
        let (k, expiry) = self.slots.iter().enumerate().find_map(holding)?;
        if expiry.reached(at) {
            self.empty(k);
            return None;
        }
        let slot = &mut self.slots[k];
        slot.used = clock;
        // `k` is below `PLACES`, a `u8`: its low byte is all of it.
        let [index, ..] = k.to_le_bytes();
        let generation = slot.generation;
        (slot.place.as_ref()).map(|place| ((index, generation), place, &mut self.scratch))
    }

    /// Keeps `place` in a free slot, now the most recently used: its slot and the slot's generation, as
    /// [`Store::holding`] gives them, and the place.
    fn keep(&mut self, place: Place<M>) -> ((u8, u32), &Place<M>) {
        let k = self.free();
        let clock = self.clock;
        let slot = &mut self.slots[k];
        slot.used = clock;
        // `k` is below `PLACES`, a `u8`: its low byte is all of it.
        let [index, ..] = k.to_le_bytes();
        ((index, slot.generation), slot.place.insert(place))
    }

    /// A slot for a new place: an empty one, a new one below the bound, or else the least recently used one, whose
    /// place goes; a place its owner referenced since the last eviction counts as used now ([`Chain::reference`]).
    fn free(&mut self) -> usize {
        if let Some(k) = self.slots.iter().position(|s| s.place.is_none()) {
            return k;
        }
        if self.slots.len() < usize::from(PLACES) {
            self.slots.push(Slot {
                generation: 0,
                used: 0,
                place: None,
            });
            return self.slots.len() - 1;
        }
        let mut referenced = std::mem::take(&mut self.referenced);
        while referenced != 0 {
            let k = referenced.trailing_zeros() as usize;
            referenced &= referenced - 1;
            self.slots[k].used = self.clock;
        }
        let mut lru = 0;
        for (k, slot) in self.slots.iter().enumerate() {
            if slot.used < self.slots[lru].used {
                lru = k;
            }
        }
        self.empty(lru);
        lru
    }

    /// The place of slot `k` goes: the slot's generation moves on (wrapping, [`PlaceId`]), so the place's id names
    /// nothing, its buffers wait for the next walk, and the slot is reported ([`Chain::take_went`]) if it had one.
    fn empty(&mut self, k: usize) {
        let slot = &mut self.slots[k];
        slot.generation = slot.generation.wrapping_add(1);
        self.referenced &= !(1 << k);
        if let Some(place) = slot.place.take() {
            self.went |= 1 << k;
            self.spare.push(place.into_buffers());
        }
    }
}

impl<M: MemorySystem> Chain<M> {
    /// The chain of `steps` to the target `target`, whose offset 0 is at `base`, with no place yet.
    ///
    /// The target is shared by every chain that reaches it: of each master port, and of each output it's at.
    #[must_use]
    pub const fn new(steps: Vec<Step<M>>, target: usize, base: u32) -> Self {
        Self {
            course: Course {
                steps,
                target,
                base,
            },
            store: Store {
                slots: Vec::new(),
                spare: Vec::new(),
                scratch: Scratch::new(),
                clock: 0,
                referenced: 0,
                went: 0,
            },
        }
    }

    /// The answer to `req`, an access at `at` of the table `table` through an output over `output`, on the chain its
    /// owner numbers `chain`: the place of the table that holds it serves it, else the chain walks it and keeps the
    /// place it leaves if that holds it. With the answer, what it did with the places ([`Visit`]): the place that
    /// served it, with its id, or the place it kept, with its id and the cells its walk read, which the owner lists,
    /// so that a change of one drops the place ([`Chain::drop_place`]). A place goes at its expiry,
    /// the next change of a timeline value a step or a rule read: an access at or past it walks again. The owner
    /// resumes an access a step's latency paused ([`Went::Paused`], [`Chain::resume`]); the place its walk left
    /// pauses the accesses it serves at the same step.
    pub fn access<P: Parts<M>>(
        &mut self,
        parts: &mut P,
        (chain, table): (usize, usize),
        (req, at): (&Request<M>, Instant),
        output: Range<u32>,
    ) -> (Went<M>, Visit<'_>) {
        let Self { course, store } = self;
        store.clock += 1;
        if let Some(((slot, generation), place, scratch)) = store.holding(table, req, at) {
            let went = course.serve(place, parts, (req, scratch)).on(chain);
            let id = PlaceId {
                chain: low16(chain),
                slot,
                generation,
            };
            return (went, Visit::Served(id));
        }
        let buffers = store.spare.pop().unwrap_or_else(Buffers::new);
        let walked = walk(
            course,
            parts,
            (table, req, output),
            (buffers, &mut store.scratch),
        );
        let (went, place) = walked;
        if !place.holds(req) {
            store.spare.push(place.into_buffers());
            return (went.on(chain), Visit::Walked);
        }
        let ((slot, generation), place) = store.keep(place);
        let id = PlaceId {
            chain: low16(chain),
            slot,
            generation,
        };
        (went.on(chain), Visit::Kept(id, place.reads()))
    }

    /// The answer to `req` on the chain its owner numbers `chain` by a call of every step, the target, and every
    /// response step, neither served by a place nor keeping one: an access whose master isn't the one the places of
    /// its table are for (a debug access on the core's port), since a place isn't keyed by the master. A step's
    /// latency pauses it as in [`Chain::access`].
    pub fn call_unkept<P: Parts<M>>(
        &mut self,
        parts: &mut P,
        chain: usize,
        req: &Request<M>,
    ) -> Went<M> {
        let Self { course, store } = self;
        (course.call(parts, &Calls::NONE, (0, req, true), &mut store.scratch)).on(chain)
    }

    /// The rest of `paused`, an access this chain paused at a step's latency, at the latency's end: every step from
    /// the next one, the target, and the response steps back, each with the request its request step saw. It pauses
    /// again at the next step whose pass or forward has a latency. Its buffers stay with the chain for the next pause.
    pub fn resume<P: Parts<M>>(&mut self, parts: &mut P, paused: Paused<M>) -> Went<M> {
        let Paused {
            chain,
            pause: mut boxed,
        } = paused;
        let (next, req) = (boxed.next, boxed.req.clone());
        let mut back = std::mem::take(&mut boxed.back);
        let Self { course, store } = self;
        let scratch = &mut store.scratch;
        scratch.pauses.push(boxed);
        let rest = course.call(parts, &Calls::NONE, (next, &req, true), scratch);
        let went = match rest {
            Onward::Reply(reply) => Onward::Reply(course.back(parts, &mut back, reply, scratch)),
            Onward::Pause(mut pause) => {
                pause.back.append(&mut back);
                Onward::Pause(pause)
            }
        };
        scratch.backs.push(back);
        went.on(chain)
    }

    /// The parts of the chain's steps, in path order: the machine finds the selectors on a master port's paths by
    /// them.
    pub fn parts(&self) -> impl Iterator<Item = usize> + '_ {
        self.course.steps.iter().map(|s| s.part)
    }

    /// The place `id`, an id of this chain's places that its owner names a live place by, served an access the owner
    /// answered by the id without this chain (the machine's place index): the place counts as used at the store's
    /// next eviction, as a place that serves an access of the chain does. One bit, no clock: the store's choice orders
    /// such places as one, after every other. An owner hands these over before an access of a full store
    /// ([`Chain::is_full`]), the only one that evicts, or earlier, where it drops its own record of them while the
    /// place stays live.
    pub const fn reference(&mut self, id: PlaceId) {
        self.store.referenced |= 1 << id.slot;
    }

    /// Whether every slot of the store holds a place, so the next place an access keeps evicts one.
    #[must_use]
    pub fn is_full(&self) -> bool {
        let slots = &self.store.slots;
        slots.len() == usize::from(PLACES) && slots.iter().all(|s| s.place.is_some())
    }

    /// The slots whose places went since the last take, one bit per slot (bit `k` for slot `k`, [`PLACES`] at most):
    /// every way a place goes reports here (a drop, an eviction, an expiry, a table's eviction, a clear), so an owner
    /// that keeps something per place clears it from these alone.
    pub const fn take_went(&mut self) -> u32 {
        std::mem::replace(&mut self.store.went, 0)
    }

    /// The place `id`, if it's still in its slot.
    ///
    /// # Panics
    /// For an id of another chain's places: a slot this chain's store never had.
    #[must_use]
    pub fn place(&self, id: PlaceId) -> Option<&Place<M>> {
        let slot = &self.store.slots[usize::from(id.slot)];
        let generation = id.generation;
        (slot.generation == generation)
            .then_some(slot.place.as_ref())
            .flatten()
    }

    /// The places of table `table`.
    pub fn places(&self, table: usize) -> impl Iterator<Item = &Place<M>> {
        let places = self.store.slots.iter().filter_map(|s| s.place.as_ref());
        places.filter(move |p| p.table == table)
    }

    /// The place `id`, an id of this chain's places, goes if it's still in its slot: the slot's generation is still
    /// the id's (it moves on when the place goes), so the id of a place that went drops nothing, unless the
    /// generation wrapped back to it ([`PlaceId`]).
    pub fn drop_place(&mut self, id: PlaceId) {
        let k = usize::from(id.slot);
        let generation = id.generation;
        if (self.store.slots.get(k)).is_some_and(|s| s.generation == generation) {
            self.store.empty(k);
        }
    }

    /// The place in the slot of `id`, an id of this chain's places, goes, whatever its generation: the owner can't
    /// tell which of two marked generations is the slot's ([`PlaceId`]).
    pub fn drop_slot(&mut self, id: PlaceId) {
        let k = usize::from(id.slot);
        if (self.store.slots.get(k)).is_some_and(|s| s.place.is_some()) {
            self.store.empty(k);
        }
    }

    /// Every place goes (a restore: places aren't snapshot state, and a place whose walk read no cell has no change
    /// that drops it); the ids of the places that went name nothing.
    pub fn clear(&mut self) {
        for k in 0..self.store.slots.len() {
            self.store.empty(k);
        }
    }

    /// The eviction of the table `table` (its owner's bound of tables): every place of it goes.
    pub fn drop_table(&mut self, table: usize) {
        for k in 0..self.store.slots.len() {
            let of_table = (self.store.slots[k].place.as_ref()).is_some_and(|p| p.table == table);
            if of_table {
                self.store.empty(k);
            }
        }
    }

    /// Whether `paused`, an access read back from a snapshot, can resume on this chain: it goes on at a step of the
    /// chain or at its target, and the steps it passed are the chain's.
    #[must_use]
    pub fn fits(&self, paused: &Paused<M>) -> bool {
        let steps = self.course.steps.len();
        let pause = &paused.pause;
        pause.next <= steps && pause.back.iter().all(|b| b.k < steps)
    }
}

impl<M: MemorySystem> Course<M> {
    /// Where `req`, an access `place`, one of this chain's places, holds, went, with `scratch` the buffers of its call.
    fn serve<P: Parts<M>>(
        &self,
        place: &Place<M>,
        parts: &mut P,
        (req, scratch): (&Request<M>, &mut Scratch<M>),
    ) -> Onward<M> {
        Onward::Reply(match &place.answer {
            Answer::Reply(reply) => reply.clone(),
            Answer::Target {
                forwarded,
                from,
                hidden,
            } => {
                let addr = forwarded
                    .addr()
                    .wrapping_add(req.addr().wrapping_sub(*from));
                let forwarded = forwarded.replayed(req, addr);
                let reply = self.access_target(parts, &self.rebased(&forwarded), *hidden);
                narrowed(req, &forwarded, reply)
            }
            Answer::Call => return self.call(parts, &place.calls, (0, req, false), scratch),
        })
    }

    /// `req` rebased to the target.
    fn rebased(&self, req: &Request<M>) -> Request<M> {
        req.with_addr(req.addr().wrapping_sub(self.base))
    }

    /// The rules' verdict on `req` (rebased).
    fn rules<P: Parts<M>>(&self, parts: &mut P, req: &Request<M>) -> Option<Result<u32, M::Error>> {
        parts.rules(self.target, req)
    }

    /// The target's answer to `req` (rebased) with the bits `hidden` hidden.
    fn access_target<P: Parts<M>>(
        &self,
        parts: &mut P,
        req: &Request<M>,
        hidden: u32,
    ) -> Reply<u32, M::Error> {
        parts.answer(self.target, req, hidden)
    }

    /// The target's answer to `req` after its rules, run again for every access (a call place's).
    fn ruled<P: Parts<M>>(&self, parts: &mut P, req: &Request<M>) -> Reply<u32, M::Error> {
        let rebased = self.rebased(req);
        match self.rules(parts, &rebased) {
            Some(Err(e)) => Reply::err(e),
            Some(Ok(hidden)) => self.access_target(parts, &rebased, hidden),
            None => self.access_target(parts, &rebased, 0),
        }
    }

    /// A call of the chain from step `k` for `req`, the request step `k` sees: the steps `calls` marks, the target,
    /// and the response steps back. Once a step that runs routes other than in the walk (`fresh`), what the walk
    /// kept behind it doesn't hold, and every step behind it runs; a resumed access runs every step behind its
    /// pause ([`Calls::NONE`]). Every step a call runs records its reads in a walk frame of its own (`scratch`), and
    /// one whose answer makes the access timed hands them to the owner's hold ([`Parts::attempt_reads`]). A step
    /// that runs and passes or forwards after a latency pauses the access there, in the buffers of `scratch`.
    fn call<P: Parts<M>>(
        &self,
        parts: &mut P,
        calls: &Calls<M>,
        (k, req, fresh): (usize, &Request<M>, bool),
        scratch: &mut Scratch<M>,
    ) -> Onward<M> {
        let Some(step) = self.steps.get(k) else {
            return Onward::Reply(self.ruled(parts, req));
        };
        let run = calls.runs.get(k).copied().unwrap_or(Run::UNMARKED);
        let (onward, forwarded) = match calls.walked.get(k).and_then(Option::as_ref) {
            _ if fresh || run.request => self.run_step(parts, calls, (k, req, fresh), scratch),
            Some(Walked::Answer(reply)) => (Onward::Reply(reply.clone()), None),
            Some(Walked::Pass | Walked::Forward { .. }) | None => {
                (self.call(parts, calls, (k + 1, req, false), scratch), None)
            }
        };
        let respond = run.response || (fresh && step.responds());
        onward.back((k, req, forwarded), respond, |reply| {
            if respond {
                return response_in_call(step, parts, (req, reply), &mut scratch.reads);
            }
            reply
        })
    }

    /// The request step `k` of a call for `req` (`fresh` as [`Course::call`] says), and the call behind it: where
    /// the access went, and the request the step forwarded.
    fn run_step<P: Parts<M>>(
        &self,
        parts: &mut P,
        calls: &Calls<M>,
        (k, req, fresh): (usize, &Request<M>, bool),
        scratch: &mut Scratch<M>,
    ) -> (Onward<M>, Option<Request<M>>) {
        let walked = calls.walked.get(k).and_then(Option::as_ref);
        let behind = |on: Option<&Request<M>>| fresh || !walked.is_none_or(|w| w.routes(on, req));
        let (way, delay) = request_in_call(&self.steps[k], parts, req, &mut scratch.reads);
        match way {
            Way::Pass => {
                let fresh = behind(None);
                let onward = Onward::after(delay, (k + 1, req), scratch, |scratch| {
                    self.call(parts, calls, (k + 1, req, fresh), scratch)
                });
                (onward, None)
            }
            Way::Forward(forwarded) => {
                let fresh = behind(Some(&forwarded));
                let onward = Onward::after(delay, (k + 1, &forwarded), scratch, |scratch| {
                    self.call(parts, calls, (k + 1, &forwarded, fresh), scratch)
                });
                (onward, Some(forwarded))
            }
            Way::Answer(reply) => (Onward::Reply(reply), None),
        }
    }

    /// `reply`, the answer of a resumed access, back through the steps `back` its pauses passed, the innermost
    /// first, taken from the list: narrowed to each step's request, and through each response step that runs.
    fn back<P: Parts<M>>(
        &self,
        parts: &mut P,
        back: &mut Vec<Back<M>>,
        mut reply: Reply<u32, M::Error>,
        scratch: &mut Scratch<M>,
    ) -> Reply<u32, M::Error> {
        for Back {
            k,
            req,
            forwarded,
            respond,
        } in back.drain(..)
        {
            if let Some(forwarded) = &forwarded {
                reply = narrowed(&req, forwarded, reply);
            }
            if respond {
                let step = &self.steps[k];
                reply = response_in_call(step, parts, (&req, reply), &mut scratch.reads);
            }
        }
        reply
    }
}

/// The request step `step` for `req` in a call: its way, and its latency, if a pass or a forward has one. It runs in
/// a walk frame whose reads go to the owner's hold if it answers timed ([`track::call_step`]): what a step that runs
/// in a call answers can differ from its walk's answer (its own writes, a request that changed since the walk), so
/// any of them can stall where the walk didn't.
fn request_in_call<M: MemorySystem, P: Parts<M>>(
    step: &Step<M>,
    parts: &mut P,
    req: &Request<M>,
    scratch: &mut Vec<Read>,
) -> (Way<M>, Option<Delay>) {
    let ((way, delay), kept) = track::call_step(
        Table::Machine,
        scratch,
        || {
            let route = step.request(parts, req).0;
            let delay = route.delay();
            (route.into_parts().0, delay)
        },
        |(way, _)| answers_timed(way),
    );
    let Some(expiry) = kept else {
        return (way, delay);
    };
    let way = hand_if_timed(parts, way, expiry, scratch);
    scratch.clear();
    (way, delay)
}

/// The response step `step` for `req` with `reply` in a call: its answer. It runs in a walk frame whose reads go to
/// the owner's hold if it makes the access timed, as [`request_in_call`] says; its reply comes from the target, which
/// a call runs again, so its answer can differ from the walk's too.
fn response_in_call<M: MemorySystem, P: Parts<M>>(
    step: &Step<M>,
    parts: &mut P,
    (req, reply): (&Request<M>, Reply<u32, M::Error>),
    scratch: &mut Vec<Read>,
) -> Reply<u32, M::Error> {
    let (out, kept) = track::call_step(
        Table::Machine,
        scratch,
        || step.response(parts, req, reply.clone()).0,
        |out| made_timed(&reply, out),
    );
    let Some(expiry) = kept else {
        return out;
    };
    let out = hand_if_made_timed(parts, &reply, out, expiry, scratch);
    scratch.clear();
    out
}

/// Whether a request step's route `way` answers the access timed: its reads go to the owner's hold.
fn answers_timed<M: MemorySystem>(way: &Way<M>) -> bool {
    matches!(way, Way::Answer(reply) if reply.timed())
}

/// Whether a response step that answered `out` for the reply `got` made the access timed: its answer is timed and
/// not the one it got (a timed reply it passes on keeps the reads of the party that made it).
fn made_timed<E: PartialEq>(got: &Reply<u32, E>, out: &Reply<u32, E>) -> bool {
    out.timed() && !out.same(got)
}

/// The route `way` of a request step whose reads are `reads` and whose expiry is `expiry`: where it answers the
/// access timed, its reads go to the owner's hold ([`Parts::attempt_reads`]), and a stall it answers repeats at the
/// expiry at the latest ([`Reply::repeat_by`]), where a timeline value the step read may change; any other route as
/// it is.
fn hand_if_timed<M: MemorySystem, P: Parts<M>>(
    parts: &mut P,
    way: Way<M>,
    expiry: Expiry,
    reads: &[Read],
) -> Way<M> {
    match way {
        Way::Answer(reply) if reply.timed() => {
            parts.attempt_reads(reads);
            Way::Answer(reply.repeat_by(expiry))
        }
        way => way,
    }
}

/// The answer `out` of a response step for the reply `got`, whose reads are `reads` and whose expiry is `expiry`:
/// where it made the access timed ([`made_timed`]), its reads go to the owner's hold and a stall it answers repeats
/// at the expiry at the latest, as [`hand_if_timed`] says.
fn hand_if_made_timed<M: MemorySystem, P: Parts<M>>(
    parts: &mut P,
    got: &Reply<u32, M::Error>,
    out: Reply<u32, M::Error>,
    expiry: Expiry,
    reads: &[Read],
) -> Reply<u32, M::Error> {
    if made_timed(got, &out) {
        parts.attempt_reads(reads);
        return out.repeat_by(expiry);
    }
    out
}

/// What a call place runs of one step: its request step, its response step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Run {
    request: bool,
    response: bool,
}

impl Run {
    /// A step no walk marked (a resumed access's, [`Calls::NONE`]): whether it runs is the call's `fresh`.
    const UNMARKED: Self = Self {
        request: false,
        response: false,
    };
}

/// How a step routed the access in the walk (`None` in [`Calls`]: the walk never reached it): a pass, a forward of
/// `to` from the request at `from`, or an answer.
enum Walked<M: MemorySystem> {
    Pass,
    Forward { to: Request<M>, from: u32 },
    Answer(Reply<u32, M::Error>),
}

impl<M: MemorySystem> Walked<M> {
    /// Whether the step's route of `req` in a call, which sends on `on` (`None`: the request it got), is the one it
    /// took in the walk: a pass, or a forward of the same request, its address moved as far as the request's moved.
    /// An answer ends the call where it is, so no route behind it is asked.
    fn routes(&self, on: Option<&Request<M>>, req: &Request<M>) -> bool {
        match (self, on) {
            (Self::Pass, None) => true,
            (Self::Forward { to, from }, Some(now)) => {
                let addr = to.addr().wrapping_add(req.addr().wrapping_sub(*from));
                now.routes_as(&to.replayed(req, addr))
            }
            (Self::Pass, Some(_)) | (Self::Forward { .. }, None) | (Self::Answer(_), _) => false,
        }
    }
}

/// What a call place runs: per step, its request and response steps, and how the step routed in the walk: a call
/// keeps the answer of a step that answered there without acting instead of running it.
struct Calls<M: MemorySystem> {
    runs: Vec<Run>,
    walked: Vec<Option<Walked<M>>>,
}

impl<M: MemorySystem> Calls<M> {
    /// No step marked and none walked: a call with it from a step on runs every step there (a resumed access's).
    const NONE: Self = Self {
        runs: Vec::new(),
        walked: Vec::new(),
    };
}

/// What a place keeps of the walk of its first access.
enum Answer<M: MemorySystem> {
    /// A step or a rule answered: no model runs.
    Reply(Reply<u32, M::Error>),
    /// The target runs with the forwarded request, whose address moves as far as the accessed address moves from
    /// `from`, and with the rules' verdict, the bits `hidden` hidden.
    Target {
        forwarded: Request<M>,
        from: u32,
        hidden: u32,
    },
    /// A step acted: the chain runs the steps the place's calls mark.
    Call,
}

/// The place an access walked.
///
/// It holds its table, its address range, its direction and size, the attribute value it's kept for if a step read
/// the attributes, its answer, what a call of it runs (which only a call's answer reads), the cells the walk read,
/// and its expiry: the next change of a timeline value a step or a rule read, at which it goes
/// ([`Expiry::NONE`]: none).
pub struct Place<M: MemorySystem> {
    table: usize,
    range: Range<u64>,
    kind: Kind,
    size: sim_types::Size,
    attrs: Option<M::Attrs>,
    answer: Answer<M>,
    calls: Calls<M>,
    reads: Vec<Read>,
    expiry: Expiry,
}

impl<M: MemorySystem> Place<M> {
    /// Whether the place serves `req`: the same direction and size, its bytes inside the range, and the same
    /// attributes if the place is kept for an attribute value.
    #[must_use]
    pub fn holds(&self, req: &Request<M>) -> bool {
        let start = u64::from(req.addr());
        let end = start + u64::from(req.size().bytes());
        self.kind == req.kind()
            && self.size == req.size()
            && self.range.start <= start
            && end <= self.range.end
            && (self.attrs.as_ref()).is_none_or(|a| a == req.attrs_unrecorded())
    }

    /// The address range.
    #[must_use]
    pub fn range(&self) -> Range<u64> {
        self.range.clone()
    }

    /// The cells the walk read: a change of one of them ends the place.
    #[must_use]
    pub fn reads(&self) -> &[Read] {
        &self.reads
    }

    /// Whether the place is a call: a step acted.
    #[must_use]
    pub const fn is_call(&self) -> bool {
        matches!(self.answer, Answer::Call)
    }

    /// Where the place serves every access of its range alike, whatever its attributes and its instant: the shift
    /// from the accessed address to the address its target sees (in the chain's coordinates, before the target's
    /// offset 0). It does so where [`Place::keyed_shift`] gives a shift and the place is kept for no attribute value.
    /// `None` for every other place.
    #[must_use]
    pub fn forward_shift(&self) -> Option<u32> {
        match self.keyed_shift()? {
            (shift, None) => Some(shift),
            (_, Some(_)) => None,
        }
    }

    /// Where the place serves every access of its range with its attribute value alike, whatever its instant: the
    /// shift from the accessed address to the address its target sees, and the attribute value the place is kept for
    /// if a step or a rule read the attributes (an access with another value is another place's). It does so where it
    /// keeps the forward to the target with nothing hidden and no change of size, and has no expiry. `None` for every
    /// other place: one that answers itself, a call, or one whose answer depends on what a step read of time or on
    /// bits a rule hides.
    #[must_use]
    pub fn keyed_shift(&self) -> Option<(u32, Option<&M::Attrs>)> {
        let Answer::Target {
            forwarded,
            from,
            hidden: 0,
        } = &self.answer
        else {
            return None;
        };
        let plain = self.expiry.instant().is_none() && forwarded.size() == self.size;
        plain.then(|| (forwarded.addr().wrapping_sub(*from), self.attrs.as_ref()))
    }

    /// Its buffers, for the next walk.
    fn into_buffers(self) -> Buffers<M> {
        Buffers {
            reads: self.reads,
            calls: self.calls,
        }
    }
}

/// The record of a walk so far: the place's range (in the accessed address's coordinates, as `u64` ends), the
/// cells read, the reads of the step or rule that ran last (the walk recorder's), the earliest expiry of the steps
/// and rules, whether the attributes were read, what a call runs, whether a step acted, and the forward the target
/// got with the rules' verdict.
struct Walking<'s, M: MemorySystem> {
    accessed: u32,
    range: Range<u64>,
    reads: Vec<Read>,
    scratch: &'s mut Scratch<M>,
    expiry: Expiry,
    attrs: bool,
    calls: Calls<M>,
    acted: bool,
    target: Option<(Request<M>, u32)>,
}

impl<M: MemorySystem> Walking<'_, M> {
    /// Takes the reads of a step or a rule, which the walk recorder handed to the scratch list.
    fn read(&mut self) {
        self.attrs |= self.scratch.reads.contains(&Read {
            table: Table::Machine,
            cell: track::ATTRS_CELL,
        });
        self.reads.append(&mut self.scratch.reads);
    }

    /// Takes the expiry of a step or a rule: the place goes at the earliest.
    fn expires(&mut self, at: Expiry) {
        self.expiry = self.expiry.min(at);
    }

    /// Narrows the range to `within`, a range around the address of `seen`, the request a step saw, or without it
    /// to the bytes `seen` accesses.
    fn within(&mut self, seen: &Request<M>, within: Option<Range<u32>>) {
        let at = i64::from(seen.addr());
        let (start, end) = within.map_or((at, at + i64::from(seen.size().bytes())), |w| {
            (i64::from(w.start), i64::from(w.end))
        });
        let by = i64::from(self.accessed) - at;
        let moved = |end: i64| (end + by).max(0).unsigned_abs();
        self.range = self.range.start.max(moved(start))..self.range.end.min(moved(end));
    }

    /// The walk from step `k` of `course` for `req`, the request step `k` sees: its reply, narrowed to `req`, or its
    /// pause at a step's latency.
    fn walk<P: Parts<M>>(
        &mut self,
        course: &Course<M>,
        parts: &mut P,
        (k, req): (usize, &Request<M>),
    ) -> Onward<M> {
        let Some(step) = course.steps.get(k) else {
            return Onward::Reply(self.target(course, parts, req));
        };
        let ((route, warned), wrote, expiry) =
            track::walk_wrote(Table::Machine, &mut self.scratch.reads, || {
                step.request(parts, req)
            });
        let delay = route.delay();
        let (way, within) = route.into_parts();
        let way = hand_if_timed(parts, way, expiry, &self.scratch.reads);
        self.read();
        self.expires(expiry);
        self.within(req, within);
        // A step acts where it wrote, warned, or answered for its instant only; it runs again in a call where it
        // acts or forwards (the forward carries the changed request), or where its route has a latency, which counts
        // from each access's own instant.
        let acts = wrote == Wrote::Cells || warned;
        let (onward, forwarded, timed) = match way {
            Way::Pass => {
                self.calls.walked[k] = Some(Walked::Pass);
                let onward = self.onward(course, parts, delay, (k + 1, req));
                (onward, None, false)
            }
            Way::Forward(forwarded) => {
                self.calls.walked[k] = Some(Walked::Forward {
                    to: forwarded.clone(),
                    from: req.addr(),
                });
                let onward = self.onward(course, parts, delay, (k + 1, &forwarded));
                (onward, Some(forwarded), false)
            }
            Way::Answer(reply) => {
                self.calls.walked[k] = Some(Walked::Answer(reply.clone()));
                let timed = reply.timed();
                (Onward::Reply(reply), None, timed)
            }
        };
        self.calls.runs[k].request = acts || forwarded.is_some() || timed || delay.is_some();
        self.acted |= acts || timed;
        onward.back((k, req, forwarded), step.responds(), |reply| {
            self.respond(step, parts, (k, req), reply)
        })
    }

    /// The walk from step `next` of `course` for `req`, the request that step sees, after the latency of `delay`: a
    /// pause in the chain's buffers, or the walk on now without one.
    fn onward<P: Parts<M>>(
        &mut self,
        course: &Course<M>,
        parts: &mut P,
        delay: Option<Delay>,
        (next, req): (usize, &Request<M>),
    ) -> Onward<M> {
        match delay {
            Some(Delay(at)) => Onward::Pause(self.scratch.pause(at, (next, req))),
            None => self.walk(course, parts, (next, req)),
        }
    }

    /// The target of `course` for `req`, the request the last step forwarded: its rules in a walk frame, then its
    /// answer (whose reads are the target's own: the place runs the target again).
    fn target<P: Parts<M>>(
        &mut self,
        course: &Course<M>,
        parts: &mut P,
        req: &Request<M>,
    ) -> Reply<u32, M::Error> {
        let rebased = course.rebased(req);
        let (rules, _, expiry) = track::walk_wrote(Table::Machine, &mut self.scratch.reads, || {
            course.rules(parts, &rebased)
        });
        self.read();
        self.expires(expiry);
        let hidden = match rules {
            None => 0,
            Some(verdict) => {
                self.within(req, None);
                match verdict {
                    Ok(hidden) => hidden,
                    Err(e) => return Reply::err(e),
                }
            }
        };
        self.acted |= req.kind() == Kind::Write && req.data_replaced();
        self.target = Some((req.clone(), hidden));
        let reply = course.access_target(parts, &rebased, hidden);
        self.acted |= reply.timed();
        reply
    }

    /// The response step `k` of `step` for `req`, the request its request step saw, with `reply`: recorded, and an
    /// identity unless it wrote, warned, read the reply's value, or answered other than the reply it got or a probe
    /// reply (which a step that wrote or warned doesn't get).
    fn respond<P: Parts<M>>(
        &mut self,
        step: &Step<M>,
        parts: &mut P,
        (k, req): (usize, &Request<M>),
        reply: Reply<u32, M::Error>,
    ) -> Reply<u32, M::Error> {
        if !step.responds() {
            return reply;
        }
        let ((out, warned), wrote, expiry) =
            track::walk_wrote(Table::Machine, &mut self.scratch.reads, || {
                step.response(parts, req, reply.clone())
            });
        let valued = self.scratch.reads.contains(&Read {
            table: Table::Machine,
            cell: track::REPLY_CELL,
        });
        let out = hand_if_made_timed(parts, &reply, out, expiry, &self.scratch.reads);
        self.read();
        self.expires(expiry);
        let quiet = wrote == Wrote::Nothing && !warned;
        let identity = quiet && !valued && out.same(&reply) && {
            let probe = reply.probe();
            let reads = &mut self.scratch.reads;
            let ((again, _), wrote, _) = track::walk_wrote(Table::Machine, reads, || {
                step.response(parts, req, probe.clone())
            });
            // The probe answers no access: its reads and its expiry go.
            reads.clear();
            wrote == Wrote::Nothing && again.same(&probe)
        };
        self.calls.runs[k].response = !identity;
        self.acted |= !identity;
        out
    }

    /// The place of the table `table` the walk leaves for `req`, its first access, which went `onward`. A walk that
    /// paused leaves a call: no target answered it, and the step with the latency runs again in each call.
    fn place(self, (table, req): (usize, &Request<M>), onward: &Onward<M>) -> Place<M> {
        let answer = match (self.acted, self.target, onward) {
            (true, _, _) | (false, None, Onward::Pause(_)) => Answer::Call,
            (false, Some((forwarded, hidden)), _) => Answer::Target {
                forwarded,
                from: req.addr(),
                hidden,
            },
            (false, None, Onward::Reply(reply)) => Answer::Reply(reply.clone()),
        };
        let mut reads = self.reads;
        reads.retain(|r| !(r.table == Table::Machine && track::reserved(r.cell)));
        reads.sort_unstable();
        reads.dedup();
        Place {
            table,
            range: self.range,
            kind: req.kind(),
            size: req.size(),
            attrs: self.attrs.then(|| req.attrs_unrecorded().clone()),
            answer,
            calls: self.calls,
            reads,
            expiry: self.expiry,
        }
    }
}

/// The first access `req` of a place of the table `table` on `course`, reached through an output over `output`, in
/// the buffers `buffers` (emptied first), with `scratch` the chain's buffers of its accesses: where it went and the
/// place it leaves.
fn walk<M: MemorySystem, P: Parts<M>>(
    course: &Course<M>,
    parts: &mut P,
    (table, req, output): (usize, &Request<M>, Range<u32>),
    (buffers, scratch): (Buffers<M>, &mut Scratch<M>),
) -> (Onward<M>, Place<M>) {
    let Buffers {
        mut reads,
        mut calls,
    } = buffers;
    reads.clear();
    calls.runs.clear();
    calls.walked.clear();
    calls.runs.extend(course.steps.iter().map(|s| Run {
        request: true,
        response: s.responds(),
    }));
    calls.walked.extend(course.steps.iter().map(|_| None));
    let mut walking = Walking {
        accessed: req.addr(),
        range: u64::from(output.start)..u64::from(output.end),
        reads,
        scratch,
        expiry: Expiry::NONE,
        attrs: false,
        calls,
        acted: false,
        target: None,
    };
    let req = req.unreplaced();
    let onward = walking.walk(course, parts, (0, &req));
    let place = walking.place((table, &req), &onward);
    (onward, place)
}

impl<M: MemorySystem> fmt::Debug for Went<M>
where
    M::Error: fmt::Debug,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Answered(reply) => f.debug_tuple("Answered").field(reply).finish(),
            Self::Paused(paused) => f.debug_tuple("Paused").field(paused).finish(),
        }
    }
}

impl<M: MemorySystem> fmt::Debug for Paused<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Paused")
            .field("chain", &self.chain)
            .field("at", &self.pause.at)
            .field("next", &self.pause.next)
            .finish_non_exhaustive()
    }
}

impl<M: MemorySystem> fmt::Debug for Step<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Step")
            .field("part", &self.part)
            .field("response", &self.response)
            .finish_non_exhaustive()
    }
}

impl<M: MemorySystem> fmt::Debug for Chain<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let places: Vec<_> = (self.store.slots.iter())
            .filter_map(|s| s.place.as_ref())
            .collect();
        f.debug_struct("Chain")
            .field("steps", &self.course.steps)
            .field("target", &self.course.target)
            .field("base", &self.course.base)
            .field("places", &places)
            .finish_non_exhaustive()
    }
}

impl<M: MemorySystem> fmt::Debug for Place<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Place")
            .field("table", &self.table)
            .field("range", &self.range)
            .field("kind", &self.kind)
            .field("size", &self.size)
            .field("keyed", &self.attrs.is_some())
            .field("call", &self.is_call())
            .field("reads", &self.reads)
            .finish_non_exhaustive()
    }
}

/// `reply`, the answer to `forwarded`, as the answer to `req`, the request a step forwarded: an access that a step
/// widened gets the bytes of its own lanes, in its low bytes (the framework reads size and lanes itself, so a
/// widening forward needs no response step).
fn narrowed<M: MemorySystem>(
    req: &Request<M>,
    forwarded: &Request<M>,
    reply: Reply<u32, M::Error>,
) -> Reply<u32, M::Error> {
    if req.size() == forwarded.size() {
        return reply;
    }
    // The reply is in the low bytes of the forwarded access: it moves to that access's lanes, and the lanes of `req`
    // come down into the low bytes.
    let (from, to) = (forwarded.lanes(), req.lanes());
    reply.map_value(|v| ((v << (from.trailing_zeros() & 31)) & to) >> (to.trailing_zeros() & 31))
}

#[cfg(test)]
#[path = "walk_tests.rs"]
mod tests;
