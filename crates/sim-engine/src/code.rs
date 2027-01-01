//! A bus's code tracking, which `TrackedBus` keeps beside the bus (specs/architecture/memory.md, "Code tracking"):
//! per target of the chip's description, the range of the bytes the translator read code from, and the key of the code;
//! a core's write of one transfer, which the bus answers with the [`Change`] of a target whose bytes it
//! changed, and the fetch the translator reads code through.
//!
//! ```text
//!  write ──► Bus::write(t) ──► Some(change)? ──► ranges[change's target] touched? ──yes──► wiped: fresh key,
//!                                                 the transfer's bytes, or the record           every range empty
//!  fetch ──► Bus::fetch_held ──► ranges[its target] widened
//!  after a translation ──► fold: hulls[id] widened over ranges[id], kept by a change ──► the write limits
//! ```
//!
//! Per target, the hull of every range translated since the tracking's creation is the source of the write limits
//! (specs/architecture/access-site.md, "The write limits and the lowering"): a change of code empties the ranges and
//! keeps the hulls, so a lowered limit stays.
//!
//! A write that changes no byte changes no code; one that stores into a range discards the code, whether or not the
//! bytes' values changed: the core needs no content before the write. A read callback that stores is answered the same
//! way.

use core::ops::Range as Addresses;
use core::sync::atomic::{AtomicU64, Ordering};

use sim::memory::{
    Bus, BusFault, Change, Chip, Code as BusCode, MAX_TARGETS, TargetId, Transfer, Width,
};
use sim::time::AccessInstant;
use sim::{AccessKind, Fault, FaultKind, Fetch};

/// The next number a [`CodeKey`] takes, one counter for the process.
static NEXT_KEY: AtomicU64 = AtomicU64::new(0);

/// The key of the code a bus holds, which its tracking keeps while that code stays.
///
/// A new tracked bus, a clone, `TrackedBus::bus_mut`, and an accepted write into translated code take a fresh one, so no
/// two buses hold one key; a translator keeps the key its blocks were translated for. Firmware never observes it, so the
/// counter's values don't break determinism.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct CodeKey(u64);

impl CodeKey {
    /// A key no bus held before.
    fn fresh() -> Self {
        Self(NEXT_KEY.fetch_add(1, Ordering::Relaxed))
    }
}

/// The bytes a target's code was translated from, `[lo, lo + len)`, `lo` rounded down to a word; none where `len` is 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Range {
    lo: u32,
    len: u32,
}

impl Range {
    /// Whether a naturally aligned transfer at `addr` touches the range: the range starts on a word, so a transfer of at
    /// most a word that starts below it ends at or below its start, and one touches it where its first byte lies in it.
    /// One subtraction and one compare.
    #[inline]
    pub(crate) const fn holds(self, addr: u32) -> bool {
        addr.wrapping_sub(self.lo) < self.len
    }

    /// Whether the range and the addresses `addresses` share a byte.
    pub(crate) fn overlaps(self, addresses: &Addresses<u64>) -> bool {
        let lo = u64::from(self.lo);
        let hi = lo + u64::from(self.len);
        lo < hi && addresses.start < hi && lo < addresses.end
    }

    /// The range widened over the `bytes` at `addr`, its start on a word: the hull of both, so that the bytes between
    /// two pieces of code lie in it too.
    pub(crate) fn widened(self, addr: u32, bytes: u32) -> Self {
        let lo = u64::from(addr & !3);
        let hi = u64::from(addr) + u64::from(bytes);
        let (lo, hi) = match self.len {
            0 => (lo, hi),
            len => {
                let (old_lo, old_hi) = (u64::from(self.lo), u64::from(self.lo) + u64::from(len));
                (lo.min(old_lo), hi.max(old_hi))
            }
        };
        #[expect(
            clippy::cast_possible_truncation,
            reason = "lo is an address; hi - lo is clamped to u32::MAX"
        )]
        Self {
            lo: lo as u32,
            len: (hi - lo).min(u64::from(u32::MAX)) as u32,
        }
    }
}

/// The code tracking of a bus: the translated range of each target, by its id, the hull of every range translated from
/// it since the tracking's creation, and the key of its code.
#[derive(Debug)]
pub(crate) struct Code {
    key: CodeKey,
    /// Per target of the description, by its id: its translated range. Inline, so that a constant id is a constant
    /// offset.
    ranges: [Range; MAX_TARGETS],
    /// Per target, by its id: the hull of every range translated from it since the tracking's creation, which a change
    /// of code keeps: the source of the write limits (specs/architecture/access-site.md, "Decisions"). Boxed, since only
    /// a translation reads it, so that a tracked bus stays small.
    hulls: Box<[Range; MAX_TARGETS]>,
    /// The ids of the targets whose range isn't empty, in the order of their first fetch, the first `count`: inline, so
    /// that a warm run allocates nothing, and each below [`MAX_TARGETS`], so a `u16`, so that a tracked bus stays small.
    translated: [u16; MAX_TARGETS],
    /// The targets in [`Code::translated`].
    count: usize,
    /// How the translated code stands to the interceptors' ranges whose reads call.
    outputs: Outputs,
}

/// How the code translated from a bus stands to the outputs of transfers that a master moves late: the ranges of its
/// interceptors whose reads call (specs/architecture/interceptors.md, "Code in an output").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outputs {
    /// The chip lists no interceptor: no fetch asks.
    None,
    /// None of it was fetched from one.
    Apart,
    /// The translation at hand met one: its bytes may be from before a unit that is due. The run ends before any more
    /// code runs, and the next wake-ups ([`TrackedBus::wake`](crate::TrackedBus::wake)) bring the bytes up to date.
    Met,
    /// Some was: the bytes are brought up to date before each run, which is one instruction long.
    Inside,
}

impl Code {
    /// [`Code::new`] of a bus whose chip lists an interceptor where `intercepts`.
    pub(crate) fn of(intercepts: bool) -> Self {
        // #[gamma::skip(cond.always_true, reason = "on a chip that lists no interceptor each fetch then asks for an output, and none stands: it only costs")]
        let outputs = if intercepts {
            Outputs::Apart
        } else {
            Outputs::None
        };
        Self {
            outputs,
            ..Self::new()
        }
    }

    /// No translated range, no hull, and a fresh key, of a bus whose chip lists no interceptor.
    pub(crate) fn new() -> Self {
        Self {
            key: CodeKey::fresh(),
            ranges: [Range::default(); MAX_TARGETS],
            hulls: Box::new([Range::default(); MAX_TARGETS]),
            translated: [0; MAX_TARGETS],
            count: 0,
            outputs: Outputs::None,
        }
    }

    /// Whether the translation at hand met an output, so that nothing runs before the next wake-ups.
    #[inline]
    pub(crate) fn met(&self) -> bool {
        self.outputs == Outputs::Met
    }

    /// Whether some of the code was fetched from an output.
    #[inline]
    pub(crate) fn in_output(&self) -> bool {
        matches!(self.outputs, Outputs::Met | Outputs::Inside)
    }

    /// The bytes that the code was fetched from are up to date: where it is of an output, it stays so while ranges stand,
    /// `stand`.
    pub(crate) fn settled(&mut self, stand: bool) {
        self.outputs = if self.in_output() && stand {
            Outputs::Inside
        } else {
            Outputs::Apart
        };
    }

    /// The key of the code.
    pub(crate) const fn key(&self) -> CodeKey {
        self.key
    }

    /// Whether `change` of an access, the naturally aligned transfer at `addr`, touches translated code: the transfer's
    /// bytes the translated range of its target, or the record `bus` holds, where the change is recorded, the range of
    /// any target translated from, since a reaction of the access may have stored into another target.
    #[inline]
    pub(crate) fn touched<C: Chip>(&self, change: Change, addr: u32, bus: &Bus<C>) -> bool {
        if change.recorded() {
            self.stored(bus.changed())
        } else {
            self.ranges[usize::from(change.target())].holds(addr)
        }
    }

    /// Whether `addresses` touch the translated range of any target translated from.
    pub(crate) fn stored(&self, addresses: &Addresses<u64>) -> bool {
        // #[gamma::skip(range.exclusive_to_inclusive, reason = "the id one past the count is 0, whose range is empty or already listed, and a count of MAX_TARGETS, 512 translated targets, is past every chip")]
        self.translated[..self.count]
            .iter()
            .any(|&id| self.ranges[usize::from(id)].overlaps(addresses))
    }

    /// Whether the reactions or the wake-ups of an access to `bus` that faulted stored into translated code, by the
    /// record `bus` holds. Only for a chip with connections, models, or masters; on every other, an access that faults
    /// stores nothing. On a chip with models or masters and no connections, whose accesses don't empty the record
    /// ([`Bus::changed`]), the record may be an earlier operation's: at worst a change of the code that wasn't needed, at
    /// a fault.
    pub(crate) fn faulted<C: Chip>(&self, bus: &Bus<C>) -> bool {
        // #[gamma::skip(logical.and_remove_left, reason = "a code change that wasn't needed, only the flush count differs, or none where the record is empty")]
        // #[gamma::skip(logical.and_remove_right, reason = "a code change that wasn't needed, only the flush count differs, or none where the record is empty")]
        // #[gamma::skip(logical.and_to_or, reason = "a code change that wasn't needed, only the flush count differs, or none where the record is empty")]
        (Bus::<C>::WAKES || !C::CONNECTIONS.is_empty()) && self.stored(bus.changed())
    }

    /// Widens the range of the target `id` over the fetch of `width` at `addr`.
    pub(crate) fn widen(&mut self, id: TargetId, addr: u32, width: Width) {
        let range = &mut self.ranges[usize::from(id)];
        if range.len == 0 {
            self.translated[self.count] = u16::from(id);
            self.count += 1;
        }
        *range = range.widened(addr, width.bytes());
    }

    /// Folds the translated ranges into the hulls, after a translation: only the targets with a translated range, in
    /// [`Code::translated`]; whether a hull grew.
    pub(crate) fn fold(&mut self) -> bool {
        let mut grew = false;
        for &id in &self.translated[..self.count] {
            let (range, hull) = (
                self.ranges[usize::from(id)],
                &mut self.hulls[usize::from(id)],
            );
            let folded = hull.widened(range.lo, range.len);
            grew |= folded != *hull;
            *hull = folded;
        }
        grew
    }

    /// A lowered write limit: a fresh key, so that every translator of the bus's code flushes once at its key check, the
    /// ranges and the hulls kept, as at a flush of a full arena (specs/architecture/access-site.md, "The write limits
    /// and the lowering").
    pub(crate) fn lowered(&mut self) {
        self.key = CodeKey::fresh();
    }

    /// The bytes from `base` on that lie below the hull of the target `id`: all where the hull is empty or ends at or
    /// below `base`, none where it holds `base` (`write-below-code`, specs/architecture/access-site.md).
    pub(crate) fn below(&self, id: TargetId, base: u32) -> u32 {
        let Range { lo, len } = self.hulls[usize::from(id)];
        if len == 0 || u64::from(lo) + u64::from(len) <= u64::from(base) {
            u32::MAX
        } else {
            lo.saturating_sub(base)
        }
    }

    /// Whether the byte at `addr` lies in a translated range: the read-only seam of the tests.
    pub(crate) fn marked(&self, addr: u32) -> bool {
        self.ranges.iter().any(|range| range.holds(addr))
    }

    /// A change of the code: a fresh key, and every range emptied, since no translation is kept; the hulls kept, so
    /// that a lowered write limit stays (specs/architecture/access-site.md, "Decisions").
    pub(crate) fn changed(&mut self) {
        self.key = CodeKey::fresh();
        self.ranges = [Range::default(); MAX_TARGETS];
        self.count = 0;
        // #[gamma::skip(cond.always_true, reason = "on a chip that lists no interceptor each fetch then asks for an output, and none stands: it only costs")]
        if self.outputs != Outputs::None {
            self.outputs = Outputs::Apart;
        }
    }
}

/// The flag of [`write()`] and [`read`] that says the access changed translated code.
pub(crate) const CHANGED: u8 = 1;

/// The flag of [`write()`] and [`read`] that says the access ended the core's run: by its answer's end
/// ([`Change::ends_run`](sim::memory::Change::ends_run)), or, where it faulted, by the bus's end flag
/// ([`Bus::take_end`]).
pub(crate) const ENDED: u8 = 2;

/// The flags of an access's `answer` to `bus` at `addr`: [`CHANGED`] where it touched translated code, [`ENDED`] where it
/// ended the core's run.
#[inline]
fn flags<C: Chip>(
    (code, bus): (&mut Code, &mut Bus<C>),
    answer: Result<Option<Change>, ()>,
    addr: u32,
) -> u8 {
    let (touched, ended) = match answer {
        Ok(Some(change)) => (
            code.touched(change, addr, bus),
            // #[gamma::skip(logical.and_remove_left, reason = "only a chip whose runs end sets an end bit or an end flag, so the other operand is false where ENDS_RUNS is")]
            // #[gamma::skip(logical.and_remove_right, reason = "only a chip whose runs end sets an end bit or an end flag, so the other operand is false where ENDS_RUNS is")]
            // #[gamma::skip(logical.and_to_or, reason = "only a chip whose runs end sets an end bit or an end flag, so the other operand is false where ENDS_RUNS is")]
            Bus::<C>::ENDS_RUNS && change.ends_run(),
        ),
        Ok(None) => (false, false),
        // #[gamma::skip(logical.and_remove_left, reason = "only a chip whose runs end sets an end bit or an end flag, so the other operand is false where ENDS_RUNS is")]
        // #[gamma::skip(logical.and_remove_right, reason = "only a chip whose runs end sets an end bit or an end flag, so the other operand is false where ENDS_RUNS is")]
        // #[gamma::skip(logical.and_to_or, reason = "only a chip whose runs end sets an end bit or an end flag, so the other operand is false where ENDS_RUNS is")]
        Err(()) => (code.faulted(bus), Bus::<C>::ENDS_RUNS && bus.take_end()),
    };
    if touched {
        code.changed();
    }
    // #[gamma::skip(arith.mul_to_div, reason = "CHANGED is 1: a flag times 1 is the flag divided by 1")]
    (u8::from(touched) * CHANGED) | (u8::from(ended) * ENDED)
}

/// The core's write of `value` in `transfer` at the instant `at`: the bus's write, then the test of the translated
/// ranges; where it changed translated bytes, a change of the code, which sets [`CHANGED`] in `changed`, from which the
/// access patches its instruction's exit where it completed. Where it faulted, the reactions' stores are tested
/// ([`Code::faulted`]). Where it ended the core's run, it sets [`ENDED`].
///
/// Generic over the chip alone, so that each branch is one chip's, whatever form of an access calls it
/// (`FAILED_APPROACHES.md`, "llvm-cov counts the best single instantiation").
///
/// # Errors
/// The [`BusFault`] of the bus's write.
#[inline]
pub(crate) fn write<'m, C: Chip>(
    (code, bus): (&mut Code, &mut Bus<C>),
    (transfer, value): (Transfer, u32),
    at: impl Fn() -> AccessInstant<'m>,
    changed: &mut u8,
) -> Result<(), BusFault> {
    let answer = bus.write(transfer, value, at);
    let of = answer.map_err(|BusFault { .. }| ());
    *changed |= flags((code, bus), of, transfer.addr());
    answer.map(|_| ())
}

/// The core's read of `transfer` at the instant `at`: the bus's read, then the test of the target's range, as
/// [`write()`]'s: the value read.
///
/// # Errors
/// The [`BusFault`] of the bus's read.
#[inline]
pub(crate) fn read<'m, C: Chip>(
    (code, bus): (&mut Code, &mut Bus<C>),
    transfer: Transfer,
    at: impl Fn() -> AccessInstant<'m>,
    changed: &mut u8,
) -> Result<u32, BusFault> {
    let answer = bus.read(transfer, at);
    let of = answer
        .map(|(_, change)| change)
        .map_err(|BusFault { .. }| ());
    *changed |= flags((code, bus), of, transfer.addr());
    answer.map(|(value, _)| value)
}

/// What the translator reads code through: the bus's content, each fetch widening its target's range in the bus's
/// tracking.
pub(crate) struct Fetching<'a> {
    pub(crate) code: &'a mut Code,
    pub(crate) bus: &'a dyn BusCode,
}

impl Fetch for Fetching<'_> {
    fn fetch(&mut self, addr: u32, width: Width) -> Result<u32, Fault> {
        let fault = Fault {
            kind: FaultKind::Bus,
            addr,
            access: AccessKind::Fetch,
        };
        let (word, id) = self
            .bus
            .fetch_held(addr, width)
            .map_err(|BusFault { .. }| fault)?;
        self.code.widen(id, addr, width);
        if self.code.outputs == Outputs::Apart && self.bus.meets_output(addr, width) {
            self.code.outputs = Outputs::Met;
        }
        Ok(word)
    }
}

#[cfg(test)]
mod tests {
    use sim::memory::{Chip, Shape, Target, TargetId, Width};
    use sim_model_bench::memory::Flash;

    use super::{Code, Range};

    /// The test chip: a flash of 4 KiB at 0x1000.
    struct FlashChip;

    impl Chip for FlashChip {
        type State = Flash<0x1000>;
        const TARGETS: &'static [Target<Flash<0x1000>>] = &[Target {
            base: 0x1000,
            shape: Shape::of::<Flash<0x1000>>(),
            read: sim::memory::read,
            write: sim::memory::write,
        }];
    }

    /// The range of `len` bytes from `lo`.
    const fn range(lo: u32, len: u32) -> Range {
        Range { lo, len }
    }

    /// A range holds its first byte and its last, not the bytes beside it; an empty range holds none.
    #[test]
    fn a_range_holds_its_bytes_and_no_other() {
        let r = range(0x100, 0x10);
        let held = [0xFF, 0x100, 0x10F, 0x110].map(|addr| r.holds(addr));
        assert_eq!(held, [false, true, true, false]);
        let empty = Range::default();
        assert!(![0, 0x100, u32::MAX].iter().any(|&addr| empty.holds(addr)));
    }

    /// An empty range widens to the fetch, its start on a word; a range widens below, above, and across a gap to the
    /// hull of both.
    #[test]
    fn a_range_widens_to_the_hull_its_start_on_a_word() {
        assert_eq!(Range::default().widened(0x102, 2), range(0x100, 4));
        let r = range(0x100, 0x10);
        assert_eq!(r.widened(0xF6, 2), range(0xF4, 0x1C));
        assert_eq!(r.widened(0x110, 4), range(0x100, 0x14));
        assert_eq!(r.widened(0x200, 2), range(0x100, 0x102));
        assert_eq!(r.widened(0x104, 2), r);
        assert_eq!(Range::default().widened(u32::MAX - 1, 2).len, 4);
    }

    /// The bytes below a hull from `base` on (`Code::below`): all from the hull's end on, since the hull ends at or
    /// below `base`; none from its last byte; the bytes up to its first byte from below it.
    #[test]
    fn the_bytes_below_a_hull_end_at_its_first_byte_and_none_lie_below_from_its_last() {
        let mut code = Code::new();
        let id =
            TargetId::holding::<FlashChip>(0x1100).expect("the flash's window holds the address");
        code.widen(id, 0x1100, Width::W32);
        code.fold();
        assert_eq!(code.below(id, 0x1104), u32::MAX, "the hull ends at base");
        assert_eq!(
            code.below(id, 0x1103),
            0,
            "the hull holds base, its last byte"
        );
        assert_eq!(
            code.below(id, 0x1000),
            0x100,
            "the hull starts 0x100 bytes above base"
        );
    }
}
