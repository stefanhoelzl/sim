//! The masters of a chip beside its cores (specs/architecture/masters.md, "A master's wake-up"): what a chip lists, and
//! a master's wake-up, which makes its transfers on the bus one at a time and hands each answer back.

use core::fmt::Debug;
use core::marker::PhantomData;

use super::table;
use super::{
    Access, AddressRange, All, BusFault, Chip, Delivered, Hull, Leaf, MAX_TARGETS, ROUTES, Reach,
    Slot, Transfer, View, Width, Wired, Woke, access_at, delivered, due, intercepting, mask,
    model_at, set_of, walk, watched_general,
};
use crate::time::Instant;

/// A master of a chip beside its cores, such as a DMA: a model whose wake-up issues transfers on the chip's bus.
///
/// It returns one transfer at a time and never makes one itself. The bus makes it at the wake-up's instant, with every
/// effect that a core's access has there, but that the core's own registers answer a bus fault, and hands its answer to
/// `answer`, which returns the next, until `wake` or `answer` returns `None`. Each transfer stands alone: where a write
/// is refused, the read before it has had its effect. Transfers over time are wake-ups over time: either function sets
/// the slot of the next one, after its own instant.
///
/// A master wakes after every model due at its instant, so its transfers see their changes, and before the core's next
/// instruction. After each call of `wake` and `answer`, before the transfer it returned, the bus delivers the outputs
/// it set and wakes the models due at the instant; what it stored through its view counts as written, as its transfers
/// do. It changes no other model but through a transfer or an output.
///
/// The callbacks of its target may set its slot at their own instant: the write that starts a DMA then runs it at that
/// instant, once the instruction ended. A plain access that the same instruction makes after that write sees the bytes
/// from before the master ran. A slot that a callback or a reaction set at the instant while the master ran wakes it
/// again after its `None`, unless a later call sets the slot, which replaces it: [`View::wake`] shows what it holds.
/// The model bounds what firmware can chain at one instant, such as a list of descriptors that loops: the bus doesn't.
///
/// A target sees a master's access at its instant, with no core's cycle: a count there answers by the instant.
///
/// ```
/// use sim::memory::{Access, Bus, BusFault, CallbackRange, Chip, Master, MemoryView, Shape, Step, Target, Transfer, View, Width};
/// use sim::time::Instant;
///
/// /// A DMA of one word: a write of its register starts the copy of the word at 0x200 to 0x204.
/// #[derive(Clone, Debug, PartialEq)]
/// struct Copier {
///     /// Whether the transfer being made is the read.
///     reading: bool,
///     faults: u32,
/// }
///
/// impl MemoryView for Copier {
///     const SIZE: u32 = 4;
///     const BACKED: u32 = 0;
///     const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 4, read: true, write: true }];
///
///     fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
///         Ok(self.faults)
///     }
///
///     fn write(&mut self, view: &mut View<'_>, _: usize, access: Access, _: u32) -> Result<(), BusFault> {
///         view.wake_at(Some(access.instant().into()));
///         Ok(())
///     }
/// }
///
/// /// Two words of memory.
/// struct Words;
///
/// impl MemoryView for Words {
///     const SIZE: u32 = 8;
///     const BACKED: u32 = 8;
///     const RANGES: &'static [CallbackRange] = &[];
///
///     fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
///         Err(BusFault::new())
///     }
///
///     fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
///         Err(BusFault::new())
///     }
/// }
///
/// /// The copy's transfer at `addr`.
/// fn word(addr: u32) -> Option<Transfer> {
///     Transfer::new(addr, Width::W32)
/// }
///
/// struct Board;
///
/// impl Chip for Board {
///     type State = Copier;
///     const TARGETS: &'static [Target<Copier>] = &[
///         Target { base: 0x100, shape: Shape::of::<Copier>(), read: sim::memory::read, write: sim::memory::write },
///         Target {
///             base: 0x200,
///             shape: Shape::of::<Words>(),
///             read: |_, view, access| sim::memory::read(&mut Words, view, access),
///             write: |_, view, access, value| sim::memory::write(&mut Words, view, access, value),
///         },
///     ];
///     const MASTERS: &'static [Master<Copier>] = &[Master {
///         target: 0x100,
///         wake: |copier, _, _| {
///             copier.reading = true;
///             word(0x200).map(Step::Read)
///         },
///         answer: |copier, _, _, answer| match answer {
///             Ok(value) if copier.reading => {
///                 copier.reading = false;
///                 word(0x204).map(|to| Step::Write(to, value))
///             }
///             Ok(_) => None,
///             Err(BusFault { .. }) => {
///                 copier.faults += 1;
///                 None
///             }
///         },
///     }];
/// }
///
/// let mut bus = Bus::<Board>::new(Copier { reading: false, faults: 0 });
/// let at = Instant::from_ps(1_000);
/// bus.write(word(0x200).ok_or("aligned")?, 7, || at)?;
/// bus.write(word(0x100).ok_or("aligned")?, 1, || at)?;
/// // Started at the write's instant: it runs there, before the next instruction.
/// assert_eq!((bus.head(), bus.fetch(0x204, Width::W32)), (Some(at), Ok(0)));
/// bus.wake(at);
/// assert_eq!((bus.head(), bus.fetch(0x204, Width::W32)), (None, Ok(7)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct Master<S> {
    /// The base of the master's target in [`Chip::TARGETS`], whose views hold its slot.
    pub target: u32,
    /// The wake-up at the slot's instant, with the view of the target's bytes: the first transfer.
    pub wake: fn(&mut S, &mut View<'_>, Instant) -> Option<Step>,
    /// The answer of the last transfer, at the same instant: the value read, 0 for a write, or the bus fault. The next
    /// transfer.
    pub answer: fn(&mut S, &mut View<'_>, Instant, Result<u32, BusFault>) -> Option<Step>,
}

// Clone, Copy, and Debug by hand, with no bound on `S`, as `Model`'s: the debug output names the target.
impl<S> Clone for Master<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S> Copy for Master<S> {}

impl<S> Debug for Master<S> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Master")
            .field("target", &self.target)
            .finish_non_exhaustive()
    }
}

/// One transfer that a [`Master`] issues.
///
/// Each is a transfer of its own, as on hardware, where a read and a write take two slots: a refused write leaves what
/// the read before it did, such as an item taken from a FIFO. A master can't ask beforehand whether an address is
/// routed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// A read.
    Read(Transfer),
    /// A write of the low bytes of the value.
    Write(Transfer, u32),
}

impl Step {
    /// Whether it is a write.
    const fn is_write(self) -> bool {
        matches!(self, Self::Write(..))
    }

    /// The transfer.
    const fn transfer(self) -> Transfer {
        match self {
            Self::Read(transfer) | Self::Write(transfer, _) => transfer,
        }
    }
}

/// The wake-up of a master at an instant ([`wake_master`]), whose stores go to an `F`.
type WakeMaster<C, F> = for<'a> fn(Reached<'a, <C as Chip>::State>, Instant, &'a mut F) -> bool;

/// What a master's wake-up reaches of the bus: as a delivery, and the bus's now.
type Reached<'a, S> = (Reach<'a, S>, &'a mut Instant);

/// The wake-up of each master of `C` by its slot: a table that the compiler builds, so that each has its functions and
/// its target as constants.
struct WakeMasters<C, F>(PhantomData<(C, F)>);

/// The row of the slot `S`: none for a model's, and past the masters.
struct WakeMasterOf<C, F, const S: usize>(PhantomData<(C, F)>);

impl<C: Chip, F: FnMut(Hull), const S: usize> WakeMasterOf<C, F, S> {
    const WAKE: Option<WakeMaster<C, F>> =
        if C::MODELS.len() <= S && S < C::MODELS.len() + C::MASTERS.len() {
            Some(wake_master::<C, F, S>)
        } else {
            None
        };
}

/// The rows of [`WakeMasters`].
macro_rules! wake_masters {
    ($chip:ty, $stored:ty; $($slot:literal)*) => { [$(WakeMasterOf::<$chip, $stored, $slot>::WAKE),*] };
}

impl<C: Chip, F: FnMut(Hull)> WakeMasters<C, F> {
    const ALL: [Option<WakeMaster<C, F>>; MAX_TARGETS] = crate::targets!(wake_masters!(C, F));
}

/// The wake-up of the master whose slot is `slot` ([`wake_master`]); nothing for a slot of no master.
#[inline]
pub(super) fn wake<C: Chip, F: FnMut(Hull)>(
    slot: usize,
    reached: Reached<'_, C::State>,
    at: Instant,
    stored: &mut F,
) -> bool {
    WakeMasters::<C, F>::ALL[slot].is_some_and(|wake| wake(reached, at, stored))
}

/// The wake-up at `at` of the master whose slot is `S`, emptied first: its transfers one after the other, each made at
/// `at`, until a call returns none; before each, the delivery of what the call set and the wake-ups of the models due at
/// `at`. The stores of each of these go to `stored`; whether an input of the core changed. Before all of it, where the
/// master has a range, its catch-up through `at`; none of it calls that again.
fn wake_master<C: Chip, F: FnMut(Hull), const S: usize>(
    ((state, region, agenda), now): Reached<'_, C::State>,
    at: Instant,
    stored: &mut F,
) -> bool {
    let master = &C::MASTERS[S - C::MODELS.len()];
    agenda.slots().set(S, None);
    if let Some(on) = intercepting::<C>(agenda) {
        (on.own)((&mut *state, &mut *region, &mut *agenda), S, at);
    }
    agenda.wake_of(All::<C>::INTERCEPTS, Some(S));
    let (mut core, mut last) = (false, None);
    // invariant-not-enforced: steps-end (specs/architecture/masters.md): the master returns `None` after finitely many
    // transfers; otherwise a hang at `at`.
    loop {
        let reach = (&mut *state, &mut *region, &mut *agenda);
        let (step, called) = called::<C, S>(reach, now, at, |state, view| match last {
            None => (master.wake)(state, view, at),
            Some(answer) => (master.answer)(state, view, at, answer),
        });
        core |= called.noted(stored);
        let Some(step) = step else {
            agenda.wake_of(All::<C>::INTERCEPTS, None);
            return core;
        };
        while let Some(model) = model_at::<C>(agenda, at) {
            let reach = (&mut *state, &mut *region, &mut *agenda);
            core |= (All::<C>::WAKE_INSTANT)(reach, (model, at)).noted(stored);
        }
        let reach = (&mut *state, &mut *region, &mut *agenda);
        let (answer, made) = made::<C>(reach, now, (step, at));
        core |= made.noted(stored);
        last = Some(answer);
    }
}

/// One call of a function of the master whose slot is `S`, at `at`, with the view of its target's bytes, and the
/// delivery of the outputs it set: what it returned, and what both did.
#[inline]
fn called<C: Chip, const S: usize>(
    (state, region, agenda): Reach<'_, C::State>,
    now: &mut Instant,
    at: Instant,
    call: impl FnOnce(&mut C::State, &mut View<'_>) -> Option<Step>,
) -> (Option<Step>, Woke) {
    let before = agenda.slots().get(S);
    let mut view = Slot::<C, S>::view(region, agenda);
    let step = call(state, &mut view);
    let own = Hull::of(Slot::<C, S>::BASE, view.changed());
    // invariant-not-enforced: wake-moves-on (specs/architecture/agenda.md): a call that changes its master's slot sets
    // it after `at`, or empties it; one that a callback or a reaction set at `at` before the call stays.
    debug_assert!(
        agenda.slots().get(S) == before || !due(agenda.slots().get(S), at),
        "a master sets its own slot after its instant, or empties it"
    );
    let from = Slot::<C, S>::FROM;
    let set = set_of::<C>(state, from);
    // What the delivery reaches is put together only where there is one, before the same test in `delivered`: without
    // this one, the compiler stores the three references at each call (measured: 2.7 % of `dmabench-copy`).
    // #[gamma::skip(cond.always_false, reason = "`delivered` makes the same test again: it only costs")]
    let delivered = if set == 0 {
        Delivered::NONE
    } else {
        delivered::<C>((state, region, agenda), (from, set), at, now)
    };
    let woke = Woke {
        stored: own.join(delivered.stored),
        core: delivered.core,
    };
    (step, woke)
}

/// The transfer of `step`, made at `at`: its answer, and what it, its callback, and the reactions to it did. The route
/// is read here, at each transfer, so that a range that the call before it set counts; on a marked page the walk comes
/// first.
#[expect(
    clippy::inline_always,
    reason = "measured: called, each transfer of a chip that lists an interceptor costs 51 host instructions more"
)]
#[inline(always)]
fn made<C: Chip>(
    (state, region, agenda): Reach<'_, C::State>,
    now: &mut Instant,
    (step, at): (Step, Instant),
) -> (Result<u32, BusFault>, Woke) {
    let route = All::<C>::route(&agenda.table, step.transfer().addr);
    // #[gamma::skip(logical.and_to_or, reason = "the walk of an access on a page with no mark meets no range and marks no turn, and a chip that lists no interceptor has neither a mark nor a walk")]
    // #[gamma::skip(logical.and_remove_right, reason = "the walk of an access on a page with no mark meets no range and marks no turn, and a chip that lists no interceptor has neither a mark nor a walk")]
    // #[gamma::skip(logical.and_remove_left, reason = "the walk of an access on a page with no mark meets no range and marks no turn, and a chip that lists no interceptor has neither a mark nor a walk")]
    if All::<C>::INTERCEPTS
        && route >= ROUTES
        && let Some(on) = All::<C>::INTERCEPTING
    {
        let access = AddressRange::of(step.transfer(), step.is_write());
        (on.walk)((&mut *state, &mut *region, &mut *agenda), access, at);
    }
    let mut changed = 0..0;
    let parts = Wired {
        state,
        region,
        changed: &mut changed,
        now,
        agenda,
    };
    let leaf = StepLeaf::<C> { parts, step, at };
    let answered = table::find::<C, _>(route, leaf);
    let woke = Woke {
        stored: Hull::over(&changed),
        core: answered.core,
    };
    let answer = if answered.refused {
        Err(BusFault(()))
    } else {
        Ok(answered.value)
    };
    (answer, woke)
}

/// The walk before a transfer of a master at `at`, whose bytes and direction are `access` ([`walk`]): out of the line of
/// the wake-up, since few transfers meet a range.
// Measured on eager kernels of `dmabench` with an interceptor listed: built into the wake-up it costs up to 0.6 % more, in
// the module of `walk`, not in this one, up to 1.5 %.
#[cold]
#[inline(never)]
pub(super) fn walk_step<C: Chip>(reach: Reach<'_, C::State>, access: AddressRange, at: Instant) {
    walk::<C>(reach, access, at);
}

/// What a transfer of a master answered: the value read, 0 for a write, or that it was refused; and whether it changed
/// an input of the core, also where it was refused. One register of a leaf's answer: a pair of a `Result` and a flag is
/// two, which a leaf returns through memory (measured: about 7 host instructions a transfer).
struct Answered {
    value: u32,
    refused: bool,
    core: bool,
}

impl Answered {
    /// The answer `done`, of a transfer that changed an input of the core where `core`.
    #[inline]
    fn of(done: Result<u32, BusFault>, core: bool) -> Self {
        Self {
            // #[gamma::skip(literal.int_increment, reason = "the value of a refused transfer, which `made` doesn't read")]
            value: done.unwrap_or(0),
            refused: done.is_err(),
            core,
        }
    }
}

/// A transfer of a master at `at`, at its target's leaf: the general one ([`step_watched`]), so that a core's leaves keep
/// their code, or, where nothing watches the target, one with the target's function alone ([`step_plain`]). It makes no
/// constants of a listed count, which an access at an [`Instant`] never has.
struct StepLeaf<'a, C: Chip> {
    parts: Wired<'a, C::State>,
    step: Step,
    at: Instant,
}

impl<C: Chip> table::Visit<C> for StepLeaf<'_, C> {
    type Out = Answered;

    fn access(&self) -> (u32, Width) {
        let transfer = self.step.transfer();
        (transfer.addr, transfer.width)
    }

    fn leaf<const I: usize>(self) -> Self::Out {
        let Self { parts, step, at } = self;
        let target = &Leaf::<C, I>::TARGET;
        let transfer = step.transfer();
        let mask = mask(transfer.width);
        let access = access_at(target, transfer, &|| at.into());
        step_at::<C, _, I>(parts, (access, step.is_write()), |state, view| match step {
            Step::Read(_) => (target.read)(state, view, access).map(|value| value & mask),
            Step::Write(_, value) => (target.write)(state, view, access, value & mask).map(|()| 0),
        })
    }

    fn none(self) -> Self::Out {
        Answered::of(Err(BusFault(())), false)
    }
}

/// A master's transfer at the leaf of a target, from its access, whether it is a write, and what runs the target's
/// function.
type StepAt<C, F> =
    for<'a, 'm> fn(Wired<'a, <C as Chip>::State>, (Access<'m>, bool), F) -> Answered;

/// The leaf `I` of a master's transfer whose target's function an `F` runs, picked by the compiler.
struct StepOf<C, F, const I: usize>(PhantomData<(C, F)>);

impl<C, F, const I: usize> StepOf<C, F, I>
where
    C: Chip,
    F: FnOnce(&mut C::State, &mut View<'_>) -> Result<u32, BusFault>,
{
    /// The general leaf where a model, a master, or a connection has the target ([`Leaf::WATCHED`], since a chip with a
    /// master ends runs), else the plain one.
    const LEAF: StepAt<C, F> = if Leaf::<C, I>::WATCHED {
        step_watched::<C, F, I>
    } else {
        step_plain::<C, F, I>
    };
}

/// The leaf [`StepOf::LEAF`], for a `call` whose type only the compiler names.
#[inline]
fn step_at<C, F, const I: usize>(
    parts: Wired<'_, C::State>,
    access: (Access<'_>, bool),
    call: F,
) -> Answered
where
    C: Chip,
    F: FnOnce(&mut C::State, &mut View<'_>) -> Result<u32, BusFault>,
{
    (StepOf::<C, F, I>::LEAF)(parts, access, call)
}

/// A master's transfer to a target that a model, a master, or a connection has: [`watched_general`]'s.
#[inline]
fn step_watched<C, F, const I: usize>(
    parts: Wired<'_, C::State>,
    access: (Access<'_>, bool),
    call: F,
) -> Answered
where
    C: Chip,
    F: FnOnce(&mut C::State, &mut View<'_>) -> Result<u32, BusFault>,
{
    let (answer, core) = watched_general::<C, I, _, false>(parts, access, call);
    Answered::of(answer.map(|(value, _)| value), core)
}

/// A master's transfer to a target that no model, no master, and no connection has, such as a memory: the target's
/// function and the record of what it stored, also where it refused. Nothing there wakes, delivers, or ends a run.
#[inline]
fn step_plain<C, F, const I: usize>(
    parts: Wired<'_, C::State>,
    _: (Access<'_>, bool),
    call: F,
) -> Answered
where
    C: Chip,
    F: FnOnce(&mut C::State, &mut View<'_>) -> Result<u32, BusFault>,
{
    let Wired {
        state,
        region,
        changed,
        ..
    } = parts;
    let mut view = View::in_region(region, Leaf::<C, I>::AT, Leaf::<C, I>::LEN);
    let done = call(state, &mut view);
    // The record is empty before a step's transfer, and stays so where it stored nothing.
    if let Some(own) = view.changed() {
        *changed = Hull::of(Leaf::<C, I>::TARGET.base, Some(own)).range();
    }
    Answered::of(done, false)
}
