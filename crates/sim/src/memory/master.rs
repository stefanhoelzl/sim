//! The masters of a chip beside its cores (specs/architecture/agenda.md, "Masters"): what a chip lists, and a master's
//! wake-up, which makes its transfers on the bus one at a time and hands each answer back.

use core::fmt::Debug;

use super::agenda::Agenda;
use super::table::{self, Table};
use super::{
    All, BusFault, Change, Chip, Hull, Leaf, Reach, Read, Transfer, View, Width, Wired, Woke,
    access_at, delivered, due, held, mask, model_at, wake_instant, watched_general,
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
    /// The transfer.
    const fn transfer(self) -> Transfer {
        match self {
            Self::Read(transfer) | Self::Write(transfer, _) => transfer,
        }
    }
}

/// The slot of the first master in the list due at `at`, the agenda's head, where no model is due there; a constant
/// `None` on a chip with no master.
#[inline]
pub(super) fn due_at<C: Chip>(agenda: &Agenda, at: Instant) -> Option<usize> {
    (!C::MASTERS.is_empty())
        .then(|| agenda.first_at(at))
        .flatten()
        .filter(|&slot| slot >= C::MODELS.len())
}

/// The wake-up at `at` of the master whose slot is `slot`, emptied first: its transfers one after the other, each made at
/// `at`, until a call returns none; before each, the delivery of what the call set and the wake-ups of the models due at
/// `at`. What it did, the stores of all of them.
pub(super) fn wake<C: Chip>(
    (state, region, agenda): Reach<'_, C::State>,
    now: &mut Instant,
    (slot, at): (usize, Instant),
) -> Woke {
    let master = C::MASTERS[slot - C::MODELS.len()];
    agenda.slots().set(slot, None);
    let mut woke = Woke::NONE;
    let mut last = None;
    // invariant-not-enforced: steps-end (specs/architecture/agenda.md): the master returns `None` after finitely many
    // transfers; otherwise a hang at `at`.
    loop {
        let reach = (&mut *state, &mut *region, &mut *agenda);
        let (step, called) = called::<C>(reach, now, (slot, at), |state, view| match last {
            None => (master.wake)(state, view, at),
            Some(answer) => (master.answer)(state, view, at, answer),
        });
        woke = woke.join(called);
        let Some(step) = step else {
            return woke;
        };
        while model_at::<C>(agenda, at).is_some() {
            let reach = (&mut *state, &mut *region, &mut *agenda);
            woke = woke.join(wake_instant::<C>(reach, at));
        }
        let reach = (&mut *state, &mut *region, &mut *agenda);
        let (answer, made) = made::<C>(reach, now, (step, at));
        woke = woke.join(made);
        last = Some(answer);
    }
}

/// One call of a function of the master whose slot is `slot`, at `at`, with the view of its target's bytes, and the
/// delivery of the outputs it set: what it returned, and what both did.
fn called<C: Chip>(
    (state, region, agenda): Reach<'_, C::State>,
    now: &mut Instant,
    (slot, at): (usize, Instant),
    call: impl FnOnce(&mut C::State, &mut View<'_>) -> Option<Step>,
) -> (Option<Step>, Woke) {
    let before = agenda.slots().get(slot);
    let (target, base, mut view) = held::<C>(region, agenda, slot);
    let step = call(state, &mut view);
    let own = Hull::of(base, view.changed());
    // invariant-not-enforced: wake-moves-on (specs/architecture/agenda.md): a call that changes its master's slot sets
    // it after `at`, or empties it; one that a callback or a reaction set at `at` before the call stays.
    debug_assert!(
        agenda.slots().get(slot) == before || !due(agenda.slots().get(slot), at),
        "a master sets its own slot after its instant, or empties it"
    );
    let from = All::<C>::WIRING.from[target];
    let delivered = delivered::<C>((state, region, agenda), from, at, now);
    let woke = Woke {
        stored: own.join(delivered.stored),
        core: delivered.core,
    };
    (step, woke)
}

/// The transfer of `step`, made at `at`: its answer, and what it, its callback, and the reactions to it did.
fn made<C: Chip>(
    (state, region, agenda): Reach<'_, C::State>,
    now: &mut Instant,
    (step, at): (Step, Instant),
) -> (Result<u32, BusFault>, Woke) {
    let mut changed = 0..0;
    let parts = Wired {
        state,
        region,
        changed: &mut changed,
        now,
        agenda,
    };
    let leaf = StepLeaf::<C> { parts, step, at };
    let read = table::find::<C, _>(Table::of::<C>(), step.transfer().addr, leaf);
    let woke = Woke {
        stored: Hull::over(&changed),
        // One that was refused ended the run by the bus's end flag alone, which the access around the wake-up keeps.
        core: read.is_ok_and(|(_, change)| change.is_some_and(Change::ends_run)),
    };
    (read.map(|(value, _)| value), woke)
}

/// A transfer of a master at `at`, at its target's leaf: always the general one ([`watched_general`]), so that a core's
/// leaves keep their code. It makes no constants of a listed count, which an access at an [`Instant`] never has.
struct StepLeaf<'a, C: Chip> {
    parts: Wired<'a, C::State>,
    step: Step,
    at: Instant,
}

impl<C: Chip> table::Visit<C> for StepLeaf<'_, C> {
    type Out = Read;

    fn access(&self) -> (u32, Width) {
        let transfer = self.step.transfer();
        (transfer.addr, transfer.width)
    }

    fn leaf<const I: usize>(self) -> Read {
        let Self { parts, step, at } = self;
        let target = &Leaf::<C, I>::TARGET;
        let transfer = step.transfer();
        let mask = mask(transfer.width);
        let access = access_at(target, transfer, &|| at.into());
        watched_general::<C, I, _, false>(parts, access, |state, view| match step {
            Step::Read(_) => (target.read)(state, view, access).map(|value| value & mask),
            Step::Write(_, value) => (target.write)(state, view, access, value & mask).map(|()| 0),
        })
    }

    fn none(self) -> Read {
        Err(BusFault(()))
    }
}
