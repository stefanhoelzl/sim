//! The transfers of a master by their descriptions (specs/architecture/interceptors.md, "Lazy transfers"): which run
//! lazily, their ranges, and the units that a catch-up moves.

use core::ops::Range;

use super::{AddressRange, BusFault, Bytes, View};
use crate::time::{Clock, CycleAt, Instant};

/// The ranges of a transfer, at most.
const RANGES: usize = 4;

/// A transfer of one channel as its master describes it at its start.
///
/// ```
/// use core::num::NonZeroU64;
/// use sim::memory::TransferPlan;
/// use sim::time::{Clock, CycleAt, Freq, Instant};
///
/// // 64 words from 0x2000_0000 to 0x2000_1000, the first at cycle 104 of a clock of 160 MHz, one every 4 cycles.
/// let clock = Clock::new(Freq::from_hz(160_000_000)?, Instant::from_ps(0));
/// let plan = TransferPlan {
///     inputs: &[0x2000_0000..0x2000_0100],
///     outputs: &[0x2000_1000..0x2000_1100],
///     units: 64,
///     pace: NonZeroU64::new(4).map(|every| clock.divided(every, CycleAt::new(104))),
///     copies: true,
/// };
/// let last = plan.pace.and_then(|pace| pace.edge(CycleAt::new(63)));
/// assert_eq!(last, clock.edge(CycleAt::new(104 + 4 * 63)));
/// # Ok::<(), sim::time::FreqOutOfRange>(())
/// ```
#[derive(Clone, Copy, Debug)]
pub struct TransferPlan<'a> {
    /// The addresses that its units read, a range per input.
    pub inputs: &'a [Range<u64>],
    /// The addresses that its units write, a range per output; at most 4 ranges with the inputs.
    pub outputs: &'a [Range<u64>],
    /// Its units, numbered from 0.
    pub units: u32,
    /// The instants of its units: unit k is made at edge k ([`Clock::divided`] gives the clock of a start and a period).
    /// None where the master can't tell them; then the transfer is eager.
    pub pace: Option<Clock>,
    /// Whether it copies its one input to its one output, as many bytes a unit: the framework does it. Else the master's
    /// transform makes its units.
    pub copies: bool,
}

/// The transfers of a master, one place per channel, `N` channels, at most 64, in the master's state. The framework moves
/// the units of those that run lazily; the master makes each unit of the others at its instant.
///
/// What a master keeps to, by no type: it starts its eager transfers here too, each before the instant at which its first
/// unit acts, and ends them here when they are over; the ranges of a plan hold every byte that its units touch, and every
/// other that the master's wake-ups reach for it, such as a list's next descriptor; after each start it goes on eagerly
/// with a channel that the start made eager, from [`Transfers::end`]'s count; it plans a wake-up at each unit that sets a
/// flag and at the last one.
///
/// ```
/// use core::num::NonZeroU64;
/// use sim::memory::{
///     Access, Bus, BusFault, CallbackRange, Chip, Interceptor, Master, MemoryView, Shape, Target, Transfer,
///     TransferPlan, Transfers, View, Width,
/// };
/// use sim::time::{Clock, CycleAt, Freq, Instant};
///
/// /// A DMA of one channel, for a chip that lists its interceptor: a write of its register starts the copy of four words
/// /// from 0x200 to 0x300, one every 100 ps; a read gives the words left.
/// #[derive(Clone, Debug, Default, PartialEq)]
/// struct Copier {
///     transfers: Transfers<1>,
///     left: u32,
/// }
///
/// impl MemoryView for Copier {
///     const SIZE: u32 = 4;
///     const BACKED: u32 = 0;
///     const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 4, read: true, write: true }];
///
///     fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
///         Ok(self.left - self.transfers.moved(0))
///     }
///
///     fn write(&mut self, view: &mut View<'_>, _: usize, access: Access, _: u32) -> Result<(), BusFault> {
///         let now: Instant = access.instant().into();
///         let clock = Clock::new(Freq::from_hz(1_000_000_000_000).map_err(|_| BusFault::new())?, now);
///         let pace = clock.divided(NonZeroU64::new(100).ok_or(BusFault::new())?, CycleAt::new(100));
///         let plan = TransferPlan {
///             inputs: &[0x200..0x210],
///             outputs: &[0x300..0x310],
///             units: 4,
///             pace: Some(pace),
///             copies: true,
///         };
///         // This chip lists the interceptor, and nothing conflicts: a DMA whose transfer may be eager makes its units.
///         assert!(self.transfers.start(view, 0, &plan));
///         self.left = 4;
///         view.wake_at(pace.edge(CycleAt::new(3)));
///         Ok(())
///     }
/// }
///
/// /// A page of memory.
/// struct Memory;
///
/// impl MemoryView for Memory {
///     const SIZE: u32 = 0x400;
///     const BACKED: u32 = 0x400;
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
/// struct Board;
///
/// impl Chip for Board {
///     type State = Copier;
///     const TARGETS: &'static [Target<Copier>] = &[
///         Target {
///             base: 0,
///             shape: Shape::of::<Memory>(),
///             read: |_, view, access| sim::memory::read(&mut Memory, view, access),
///             write: |_, view, access, value| sim::memory::write(&mut Memory, view, access, value),
///         },
///         Target { base: 0x400, shape: Shape::of::<Copier>(), read: sim::memory::read, write: sim::memory::write },
///     ];
///     // The wake-up at the last word: the transfer is over.
///     const MASTERS: &'static [Master<Copier>] = &[Master {
///         target: 0x400,
///         wake: |copier, view, _| {
///             copier.left -= copier.transfers.end(view, 0);
///             None
///         },
///         answer: |_, _, _, _| None,
///     }];
///     const INTERCEPTORS: &'static [Interceptor<Copier>] = &[Interceptor {
///         target: 0x400,
///         catch_up: |copier, bytes, through| copier.transfers.catch_up(bytes, through, |_, _, _| Ok(())),
///     }];
/// }
///
/// let mut bus = Bus::<Board>::new(Copier::default());
/// let word = |addr| Transfer::new(addr, Width::W32).ok_or("aligned");
/// let ps = Instant::from_ps;
/// for k in 0..4 {
///     bus.write(word(0x200 + 4 * k)?, 7 + k, || ps(0))?;
/// }
/// bus.write(word(0x400)?, 1, || ps(1_000))?;
/// // At the second word's instant two are there, and two are left.
/// assert_eq!(bus.read(word(0x304)?, || ps(1_200))?.0, 8);
/// assert_eq!((bus.read(word(0x308)?, || ps(1_200))?.0, bus.read(word(0x400)?, || ps(1_200))?.0), (0, 2));
/// bus.wake(ps(1_400));
/// assert_eq!((bus.read(word(0x30C)?, || ps(1_400))?.0, bus.state().left, bus.head()), (10, 0, None));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[expect(
    clippy::too_long_first_doc_paragraph,
    reason = "the public text the human agreed word for word (specs/planned/dma/lazy-transfers.md at 70e57ea9b, \
              \"The public API\")"
)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transfers<const N: usize> {
    running: [Option<Running>; N],
    /// The units that the framework moved of each: 0 where none runs, and as it was where a conflict made one eager.
    moved: [u32; N],
    /// Those that run, a bit each, and those of them that run lazily.
    on: u64,
    lazy: u64,
}

/// A transfer that runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Running {
    /// Its ranges, the first `count`, each as it is configured where the transfer is lazy: an output's reads and writes,
    /// an input's writes.
    ranges: [AddressRange; RANGES],
    count: usize,
    units: u32,
    /// The instant of unit 0, and the clock of all.
    first: Instant,
    pace: Option<Clock>,
    copy: Option<Copy>,
}

/// A copy that the framework makes: its first addresses, and the bytes of a unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Copy {
    from: u32,
    to: u32,
    bytes: u32,
}

impl Copy {
    /// That of `plan`, where its ranges fit it: one input and one output of equal length, a multiple of the units, the
    /// output not above the input by less than a unit, since a unit then writes what it reads.
    fn of(plan: &TransferPlan<'_>) -> Option<Self> {
        let ([input], [output]) = (plan.inputs, plan.outputs) else {
            return None;
        };
        let (from, len) = part(input)?;
        let (to, out) = part(output)?;
        let bytes = len.checked_div(plan.units)?;
        let above = to.wrapping_sub(from);
        let fits = len == out
            // #[gamma::skip(relational.gt_to_ge, reason = "a unit of 0 bytes is left only to a copy of no byte, whose empty ranges make it eager")]
            && bytes > 0
            && len % plan.units == 0;
        (fits && !(1..bytes).contains(&above)).then_some(Self { from, to, bytes })
    }
}

/// The first address of `range` and its bytes, where 32 bits hold both.
fn part(range: &Range<u64>) -> Option<(u32, u32)> {
    let len = range.end.checked_sub(range.start)?;
    u32::try_from(range.start).ok().zip(u32::try_from(len).ok())
}

impl Running {
    /// The transfer of `plan`, its ranges as described.
    fn of(plan: &TransferPlan<'_>) -> Self {
        // invariant-not-enforced: plan-in-bounds (specs/architecture/interceptors.md): a plan has at most 4 ranges.
        assert!(
            plan.inputs.len() + plan.outputs.len() <= RANGES,
            "a transfer has at most 4 ranges"
        );
        let mut one = Self {
            ranges: [AddressRange::EMPTY; RANGES],
            count: plan.inputs.len() + plan.outputs.len(),
            units: plan.units,
            first: Instant::MAX,
            pace: None,
            copy: None,
        };
        let inputs = plan.inputs.iter().map(|range| (range, false));
        let outputs = plan.outputs.iter().map(|range| (range, true));
        for (to, (range, read)) in one.ranges.iter_mut().zip(inputs.chain(outputs)) {
            *to = AddressRange {
                start: range.start,
                end: range.end,
                read,
                write: true,
            };
        }
        one
    }

    fn ranges(&self) -> &[AddressRange] {
        &self.ranges[..self.count]
    }

    /// Whether the units of this and of `other`, two transfers of one master, can show their order: one of them writes a
    /// byte that the other reaches.
    fn conflicts(&self, other: &Self) -> bool {
        self.ranges().iter().any(|a| {
            other
                .ranges()
                .iter()
                .any(|b| (a.read || b.read) && a.start < b.end && b.start < a.end)
        })
    }

    /// Whether it can be lazy by itself, its pace and its copy then taken from `plan`, and each input in a target whose
    /// writes run a callback widened to all of the target: its instants are known, a copy's ranges fit it, and its bytes
    /// are plain.
    fn take_plain(&mut self, view: &View<'_>, plan: &TransferPlan<'_>) -> bool {
        let first = plan.pace.and_then(|pace| pace.edge(CycleAt::ZERO));
        self.copy = if plan.copies { Copy::of(plan) } else { None };
        let (Some(first), true) = (first, plan.units > 0 && plan.copies == self.copy.is_some())
        else {
            return false;
        };
        (self.first, self.pace) = (first, plan.pace);
        self.ranges[..self.count]
            .iter_mut()
            .all(|range| view.plain(*range).map(|whole| *range = whole).is_some())
    }

    /// The units due at or before `through`.
    fn due(&self, through: Instant) -> u32 {
        let pace = self.pace.filter(|_| self.first <= through);
        pace.map_or(0, |pace| {
            let after = pace.edges_through(through).get();
            u32::try_from(after).map_or(self.units, |after| self.units.min(after.saturating_add(1)))
        })
    }
}

/// No transfer runs.
impl<const N: usize> Default for Transfers<N> {
    fn default() -> Self {
        const {
            // compile-time: the channels are the bits of a word (specs/architecture/interceptors.md, "Lazy transfers").
            assert!(N <= 64, "a master describes at most 64 channels");
        }
        Self {
            running: [None; N],
            moved: [0; N],
            on: 0,
            lazy: 0,
        }
    }
}

/// The numbers of the bits of `set`, the lowest first.
fn bits(mut set: u64) -> impl Iterator<Item = usize> {
    core::iter::from_fn(move || {
        let n = set.trailing_zeros() as usize;
        set &= set.wrapping_sub(1);
        (n < 64).then_some(n)
    })
}

impl<const N: usize> Transfers<N> {
    /// Channel `n` starts the transfer `plan`, in place of its last: whether it runs lazily. It is eager:
    /// - without a unit or a pace, or where the pace's edge 0 has no instant;
    /// - where the chip lists no interceptor of the master, and through a view that a model's test makes;
    /// - where one of its ranges is empty or doesn't lie in the bytes of one target; where that target has a model, a
    ///   master, a connection, or a callback, but for an input's callbacks of writes; or where its accesses would call an
    ///   interceptor;
    /// - where its [`copies`](TransferPlan::copies) is set and its ranges don't fit a copy, which are one input and one
    ///   output of equal length, a multiple of its units, the output not above the input by less than a unit;
    /// - where it conflicts with another transfer of the master: one of the two writes a byte that the other reaches. A
    ///   transfer that could be lazy reaches all of a target with callbacks of writes that it reads, such as a flash, since
    ///   a write there may change any of its bytes.
    ///
    /// A lazy transfer that conflicts with it goes on eagerly from here. Eager transfers are started here too. The master
    /// calls it from a wake-up or a callback, with no unit due.
    ///
    /// # Panics
    /// Where `n` isn't below `N`, or `plan` has more than 4 ranges.
    #[must_use = "the master makes the units of an eager transfer itself"]
    pub fn start(&mut self, view: &mut View<'_>, n: usize, plan: &TransferPlan<'_>) -> bool {
        self.eager(view, n);
        self.moved[n] = 0;
        let mut one = Running::of(plan);
        let mut lazy = one.take_plain(view, plan);
        // Only a lazy one's order with another can show: the master keeps that of two eager ones.
        // #[gamma::skip(cond.always_true, reason = "an eager transfer stays eager at a conflict with another eager one, which stays eager too")]
        let others = if lazy { self.on } else { self.lazy } & !Self::bit(n);
        for k in bits(others) {
            if self.running[k].is_some_and(|other| one.conflicts(&other)) {
                // #[gamma::skip(assign_value.default, reason = "false is the default")]
                lazy = false;
                self.eager(view, k);
            }
        }
        lazy = lazy && !one.ranges().iter().any(|range| view.meets_own(*range));
        if lazy {
            one.ranges().iter().for_each(|range| view.intercept(*range));
            self.lazy |= Self::bit(n);
        }
        self.on |= Self::bit(n);
        self.running[n] = Some(one);
        lazy
    }

    /// The transfer of channel `n` is over: at its last unit, or where the master stops it, in the function that takes the
    /// stop. The units that the framework moved; 0 where none runs.
    ///
    /// # Panics
    /// Where `n` isn't below `N`.
    #[must_use = "the registers of the master stand at the transfer's start until it adds the units"]
    pub fn end(&mut self, view: &mut View<'_>, n: usize) -> u32 {
        self.eager(view, n);
        self.on &= !Self::bit(n);
        self.running[n] = None;
        core::mem::take(&mut self.moved[n])
    }

    /// The units of channel `n`'s transfer that the framework moved: what a register read adds to the registers of the
    /// start. It stays as it was where the transfer turned eager.
    ///
    /// # Panics
    /// Where `n` isn't below `N`.
    #[must_use]
    pub const fn moved(&self, n: usize) -> u32 {
        self.moved[n]
    }

    /// Whether the transfer of channel `n` runs lazily.
    ///
    /// # Panics
    /// Where `n` isn't below `N`.
    #[must_use]
    pub const fn is_lazy(&self, n: usize) -> bool {
        self.lazy & Self::bit(n) != 0
    }

    /// The catch-up of the master's [`Interceptor`](super::Interceptor): moves every unit of the lazy transfers due at or
    /// before `through`. `transform` makes the units of a channel that aren't a copy, each call the ones after the last
    /// call's; it finds the bytes as they are just before the first of them, and works in the units' order.
    ///
    /// # Panics
    /// Where `transform` answers a [`BusFault`]: the units of a lazy transfer lie in plain bytes, so it left the ranges of
    /// its plan.
    pub fn catch_up(
        &mut self,
        bytes: &mut Bytes<'_>,
        through: Instant,
        mut transform: impl FnMut(usize, Range<u32>, &mut Bytes<'_>) -> Result<(), BusFault>,
    ) {
        for n in bits(self.lazy) {
            // #[gamma::skip(literal.int_increment, reason = "a lazy channel has a transfer, so the number for none is never taken")]
            let due = self.running[n].map_or(0, |one| one.due(through));
            let units = self.moved[n]..due;
            if units.is_empty() {
                continue;
            }
            self.moved[n] = due;
            let done = if let Some(copy) = self.running[n].and_then(|one| one.copy) {
                let past = units.start * copy.bytes;
                let len = (due - units.start) * copy.bytes;
                bytes.copy(copy.from + past, copy.to + past, len)
            } else {
                transform(n, units, bytes)
            };
            #[expect(
                clippy::expect_used,
                reason = "invariant-not-enforced: transform-in-its-ranges (specs/architecture/interceptors.md): the \
                          ranges of a lazy transfer lie in plain bytes, and its units inside them"
            )]
            done.expect("the units of a lazy transfer lie in its ranges");
        }
    }

    /// The bit of channel `n`.
    const fn bit(n: usize) -> u64 {
        // invariant-not-enforced: plan-in-bounds (specs/architecture/interceptors.md): a master names its own channels.
        assert!(n < N, "a master names one of its channels");
        1 << n
    }

    /// The transfer of channel `n` goes on eagerly from here, its ranges released; nothing where it isn't lazy.
    fn eager(&mut self, view: &mut View<'_>, n: usize) {
        if self.is_lazy(n)
            && let Some(one) = &self.running[n]
        {
            one.ranges().iter().for_each(|range| view.release(*range));
        }
        self.lazy &= !Self::bit(n);
    }
}
