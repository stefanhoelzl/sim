//! Exception state and priorities (system exceptions and external interrupts), owned by the core
//! (specs/architecture/core-machine.md "Interrupts and faults"), transcribed from the Armv8-M pseudocode
//! (crates/sim-cortex-m/spec/ref/exception-model.md §1-2).
//!
//! The state is plain values the core holds in its cells: the register-visible [`ExceptionState`], the open rises
//! of the interrupt lines ([`Rises`]), a copy of the priority-boosting registers (`MasksCopy`, which only the
//! writer of the guest's mask registers writes) and the SEVONPEND record; the line levels are the noted store's
//! (`irq`).
//! Nothing else derived is stored: the highest-priority pending enabled exception, the execution priority and the
//! `ICSR` fields are functions computed at each call from that state,
//! with the core's configuration (`irqs`, `pri_mask`) and `DebugCanMaskInts()` as arguments, and what a read sees
//! before the core's next step (ISPR, ICSR) adds the interrupts that step pends ([`Model::exc_view`]).

use std::borrow::Cow;

use serde::{Deserialize, Serialize};
use sim_periph::model::noted::{Note, NoteChange, NotedLines};
use sim_periph::time::Timeline;
use sim_periph::{Instant, Level};
use sim_types::{ActiveSet, IrqNum};

use super::Model;
use crate::registers::Masks;

/// Number of exception numbers the state covers: 16 system exceptions plus the architectural maximum of 496
/// interrupts [DDI0553 rB.z §B3.9 p.81], rounded up to whole words.
const EXCEPTIONS: usize = 512;

/// One bit per exception number (`IPSR` value): exception `n` is bit `n % 32` of word `n / 32`. The number of
/// set bits is kept alongside (every change goes through [`ExceptionBits::set`]), so counting is free; it is not
/// serialized, decoding recomputes it from the words (`ExceptionWords`), so a restored set is consistent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "ExceptionWords")]
pub(crate) struct ExceptionBits {
    words: [u32; EXCEPTIONS / 32],
    #[serde(skip)]
    count: u16,
}

/// The serialized form of [`ExceptionBits`]: the words.
#[derive(Deserialize)]
struct ExceptionWords {
    words: [u32; EXCEPTIONS / 32],
}

impl From<ExceptionWords> for ExceptionBits {
    fn from(w: ExceptionWords) -> Self {
        Self::default().with_words(&w.words)
    }
}

impl ExceptionBits {
    /// Whether exception `n` has its bit set (`false` beyond the covered numbers).
    pub(crate) fn get(&self, n: usize) -> bool {
        self.words
            .get(n / 32)
            .is_some_and(|w| w >> (n % 32) & 1 == 1)
    }

    /// Sets the bit of exception `n` to `on` (ignored beyond the covered numbers).
    pub(crate) fn set(&mut self, n: usize, on: bool) {
        if let Some(w) = self.words.get_mut(n / 32) {
            let bit = 1 << (n % 32);
            let was = *w & bit != 0;
            *w = if on { *w | bit } else { *w & !bit };
            self.count = self.count + u16::from(on && !was) - u16::from(was && !on);
        }
    }

    /// The 32 bits of exceptions `first..first + 32` (bit `i` = exception `first + i`).
    pub(crate) fn word(&self, first: usize) -> u32 {
        (0..32).fold(0, |acc, i| acc | u32::from(self.get(first + i)) << i)
    }

    /// The numbers of the exceptions of a core with `irqs` interrupt lines with their bit set, ascending (word by
    /// word, only the words that hold the core's exception numbers: a few set bits cost a few steps, not one per
    /// exception number; an empty set costs none). No bit beyond the core's exceptions is ever set.
    pub(crate) fn ones(&self, irqs: u16) -> Ones<'_> {
        let words = if self.count == 0 {
            &[]
        } else {
            self.used(irqs).as_slice()
        };
        Ones {
            words,
            index: 0,
            rest: words.first().copied().unwrap_or(0),
        }
    }

    /// The words that hold the exception numbers of a core with `irqs` interrupt lines.
    fn used(&self, irqs: u16) -> std::slice::Iter<'_, u32> {
        let used = (16 + usize::from(irqs)).div_ceil(32).min(self.words.len());
        self.words[..used].iter()
    }

    /// The number of set bits.
    pub(crate) fn count(&self) -> usize {
        usize::from(self.count)
    }

    /// The number of set bits among the system exceptions (numbers below 16).
    pub(crate) fn system_count(&self) -> usize {
        (self.words[0] & 0xFFFF).count_ones() as usize
    }

    /// The set with the bits of `other` added.
    pub(crate) fn with(self, other: &Self) -> Self {
        self.with_words(&other.words)
    }

    /// The set with the bits of `words` added, each through [`ExceptionBits::set`], which counts it.
    fn with_words(mut self, words: &[u32; EXCEPTIONS / 32]) -> Self {
        for (i, &word) in (0..).zip(words) {
            for n in Ones::of_word(i, word) {
                self.set(n.index(), true);
            }
        }
        self
    }
}

/// The iterator of [`ExceptionBits::ones`]: a plain word walk (a `flat_map` of closures cost several times
/// more per interrupt). It counts its words in `u16`, the type of an exception number: a set has 16 words.
pub(crate) struct Ones<'a> {
    words: &'a [u32],
    index: u16,
    /// The bits of `words[index]` not yet returned.
    rest: u32,
}

impl Ones<'static> {
    /// The numbers of the set bits of `word`, word `index` of a set.
    const fn of_word(index: u16, word: u32) -> Self {
        Self {
            words: &[],
            index,
            rest: word,
        }
    }
}

impl Iterator for Ones<'_> {
    type Item = ExcNum;

    fn next(&mut self) -> Option<ExcNum> {
        while self.rest == 0 {
            self.index += 1;
            self.rest = *self.words.get(usize::from(self.index))?;
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a bit index of a word that isn't 0, below 32"
        )]
        let bit = self.rest.trailing_zeros() as u16;
        self.rest &= self.rest - 1;
        Some(ExcNum(32 * self.index + bit))
    }
}

/// The 8-bit priority field per exception number (SHPR `PRI_n`, `NVIC_IPRn`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Priorities(#[serde(with = "sim_periph::serde_array")] [u8; EXCEPTIONS]);

impl Default for Priorities {
    fn default() -> Self {
        Self([0; EXCEPTIONS])
    }
}

impl Priorities {
    /// The priority field of exception `n` (0 beyond the covered numbers).
    pub(crate) fn get(&self, n: usize) -> u8 {
        self.0.get(n).copied().unwrap_or(0)
    }

    /// Four priority fields from exception `first` as one register word (byte `k` = exception `first + k`).
    pub(crate) fn word(&self, first: usize) -> u32 {
        (0..4).fold(0, |acc, k| acc | u32::from(self.get(first + k)) << (8 * k))
    }

    pub(crate) fn set(&mut self, n: usize, value: u8) {
        if let Some(p) = self.0.get_mut(n) {
            *p = value;
        }
    }
}

/// The exception state the NVIC and SCB registers show: pending, active and enable bits, priorities, PRIGROUP and
/// `IPSR`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ExceptionState {
    /// Pending bits.
    pub(crate) pending: ExceptionBits,
    /// Active bits.
    pub(crate) active: ExceptionBits,
    /// Enable bits of the configurable faults (SHCSR) and of the interrupts (`NVIC_ISERn`).
    pub(crate) enabled: ExceptionBits,
    /// Priority fields as written (unimplemented low bits read 0).
    pub(crate) priority: Priorities,
    /// `AIRCR.PRIGROUP`.
    pub(crate) prigroup: u8,
    /// `IPSR`: 0 in Thread mode, else the exception number of the handler.
    pub(crate) ipsr: u16,
}

/// An exception number (the `IPSR` value): 1-15 system exceptions, 16 + n external interrupt n
/// [DDI0553 rB.z §B3.9 p.80].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct ExcNum(pub(crate) u16);

impl ExcNum {
    pub(crate) const RESET: Self = Self(1);
    pub(crate) const NMI: Self = Self(2);
    pub(crate) const HARD_FAULT: Self = Self(3);
    pub(crate) const MEM_MANAGE: Self = Self(4);
    pub(crate) const BUS_FAULT: Self = Self(5);
    pub(crate) const USAGE_FAULT: Self = Self(6);
    pub(crate) const SVCALL: Self = Self(11);
    pub(crate) const DEBUG_MONITOR: Self = Self(12);
    pub(crate) const PENDSV: Self = Self(14);
    pub(crate) const SYSTICK: Self = Self(15);

    /// The exception number of external interrupt `irq`.
    pub(crate) const fn irq(irq: IrqNum) -> Self {
        Self(16 + irq.get())
    }

    pub(crate) fn index(self) -> usize {
        usize::from(self.0)
    }

    /// Whether this is an exception number of a core with `irqs` interrupt lines.
    pub(crate) const fn exists(self, irqs: u16) -> bool {
        self.0 >= 1 && self.0 < 16 + irqs
    }
}

/// `HighestPri()`: the priority value of "no exception" (lower values are higher priorities)
/// [DDI0553 rB.z §E2.1.215 p.2016].
pub(crate) const HIGHEST_PRI: i16 = 256;

/// The mode of the PE: Thread, or Handler with the `IPSR` exception number [DDI0553 rB.z §E2.1.81 p.1950].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Thread mode (`IPSR` = 0).
    #[default]
    Thread,
    /// Handler mode for the exception in `IPSR`.
    Handler(ExcNum),
}

impl Mode {
    /// The `IPSR` value.
    pub(crate) const fn ipsr(self) -> u16 {
        match self {
            Self::Thread => 0,
            Self::Handler(n) => n.0,
        }
    }

    /// The mode for an `IPSR` value.
    pub(crate) const fn from_ipsr(ipsr: u16) -> Self {
        match ipsr {
            0 => Self::Thread,
            n => Self::Handler(ExcNum(n)),
        }
    }
}

/// A change of an interrupt line as the pulse rule takes it: the interrupt, the instant, and whether the line rose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LineChange {
    pub(crate) n: ExcNum,
    pub(crate) at: Instant,
    pub(crate) high: bool,
}

impl LineChange {
    /// The change a note of the core's interrupt lines carries (an occurrence, which a level store never holds,
    /// reads as no rise).
    pub(crate) fn of(note: &Note<Level>) -> Self {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: irq-line-number the noted store has one line per index of `Irq`, so \
                      a note's line is below 480"
        )]
        let line = u16::try_from(note.line).expect("an interrupt line below 480");
        Self {
            n: ExcNum::irq(IrqNum::new(line)),
            at: note.at,
            high: note.change == NoteChange::Level(Level::High),
        }
    }
}

/// The open rises of the interrupt lines, the pulse rule's state ("the peripheral must assert the interrupt signal
/// for at least one clock cycle, during which the NVIC detects the pulse and latches the interrupt", PM0264 r8
/// §4.2.10 p.182; crates/sim-cortex-m/spec/ref/exception-model.md): per interrupt the instant of a rise that no step
/// of the core took and whose fall has not come, and the set of those interrupts. A rise only records; a fall closes
/// its rise and pends if the pulse covers an edge of the processor clock; the core's step pends every interrupt still
/// open ([`Rises::take_open`]), since its line is high at the step, and closes its rise, so the fall after it pends
/// nothing (the step took that rise). One fixed table, so a change allocates nothing; snapshot state, so a restore
/// between a rise and its fall pends the same.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Rises {
    /// The open rise's instant, by exception number.
    #[serde(with = "sim_periph::serde_array")]
    at: [Option<Instant>; EXCEPTIONS],
    /// The exceptions with an open rise.
    open: ExceptionBits,
}

impl Default for Rises {
    fn default() -> Self {
        Self {
            at: [None; EXCEPTIONS],
            open: ExceptionBits::default(),
        }
    }
}

impl Rises {
    /// `change` of an existing interrupt's line: a rise opens; a fall closes the open rise and returns whether its
    /// pulse `(rise, fall]` covers an edge of the processor clock, whose edge count at an instant is `edges` (the
    /// count at the fall above the one at the rise). A fall with no open rise pends nothing.
    pub(crate) fn change(&mut self, change: LineChange, edges: impl Fn(Instant) -> u64) -> bool {
        let i = change.n.index();
        let rise = self.at[i];
        self.at[i] = change.high.then_some(change.at);
        self.open.set(i, change.high);
        !change.high && rise.is_some_and(|r| edges(change.at) > edges(r))
    }

    /// Whether no rise is open.
    pub(crate) fn is_empty(&self) -> bool {
        self.open.count() == 0
    }

    /// The exceptions with an open rise.
    pub(crate) const fn open(&self) -> &ExceptionBits {
        &self.open
    }

    /// The step of a core with `irqs` lines takes the open rises: their exceptions, each rise closed.
    pub(crate) fn take_open(&mut self, irqs: u16) -> ExceptionBits {
        let open = self.open;
        for n in open.ones(irqs) {
            self.at[n.index()] = None;
        }
        self.open = ExceptionBits::default();
        open
    }
}

/// Whether the line of the exception with index `n` is high in the noted store `irq` (`false` for a system
/// exception).
fn line_high(irq: &NotedLines<Level>, n: usize) -> bool {
    n.checked_sub(16).and_then(|line| irq.value(line)) == Some(&Level::High)
}

/// One NVIC bit register word: the interrupts `first + i` for every 1 in `ones` (`ISER`, `ICER`, `ISPR`, `ICPR`,
/// `STIR`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct IrqWord {
    /// The interrupt of bit 0.
    pub(crate) first: usize,
    /// The written ones.
    pub(crate) ones: u32,
}

impl IrqWord {
    /// The exception numbers of the interrupts of a core with `irqs` lines that the word selects.
    fn lines(self, irqs: u16) -> impl Iterator<Item = usize> {
        let end = 16 + usize::from(irqs);
        let base = 16 + self.first;
        (0..32)
            .filter(move |i| self.ones >> i & 1 == 1)
            .map(move |i| base + i)
            .filter(move |&n| n < end)
    }
}

impl ExceptionState {
    // ---------------------------------------------------------------- state

    #[inline]
    pub(crate) const fn mode(&self) -> Mode {
        Mode::from_ipsr(self.ipsr)
    }

    pub(crate) const fn set_mode(&mut self, mode: Mode) {
        self.ipsr = mode.ipsr();
    }

    pub(crate) fn is_active(&self, n: ExcNum) -> bool {
        self.active.get(n.index())
    }

    /// The active exceptions as the profiler reads them.
    pub(crate) fn active_set(&self) -> ActiveSet {
        ActiveSet::from_words(self.active.words)
    }

    pub(crate) fn is_pending(&self, n: ExcNum) -> bool {
        self.pending.get(n.index())
    }

    /// `SetPending(n, -, set)` [DDI0553 rB.z §E2.1.375 p.2072] on a core with `irqs` lines; numbers the core does
    /// not have are ignored. Returns whether `n` went from inactive to pending (the SEVONPEND event).
    pub(crate) fn set_pending(&mut self, n: ExcNum, set: bool, irqs: u16) -> bool {
        n.exists(irqs) && self.pend(n.index(), set)
    }

    /// Sets or clears the pending bit of existing exception `n`; returns whether it went from inactive to pending.
    fn pend(&mut self, n: usize, set: bool) -> bool {
        let inactive = !self.pending.get(n) && !self.active.get(n);
        self.pending.set(n, set);
        set && inactive
    }

    /// `SetActive(n, -, set)` [DDI0553 rB.z §E2.1.370 p.2071] on a core with `irqs` lines; numbers the core does not
    /// have are ignored, so no active bit lies beyond the words [`ExceptionBits::ones`] walks.
    pub(crate) fn set_active(&mut self, n: ExcNum, set: bool, irqs: u16) {
        if n.exists(irqs) {
            self.active.set(n.index(), set);
        }
    }

    /// An interrupt (index `n`) whose line is high (`high`) and that is inactive is pending [DDI0553 rB.z §B12.2
    /// p.294]: after a deactivation or a clear of its pending bit. Returns whether this set the bit (it went from
    /// inactive to pending).
    pub(crate) fn repend_level(&mut self, n: usize, high: bool) -> bool {
        let repend = high && !self.pending.get(n) && !self.active.get(n);
        if repend {
            self.pending.set(n, true);
        }
        repend
    }

    /// `ExceptionActiveBitCount()` [DDI0553 rB.z §E2.1.116 p.1969].
    pub(crate) fn active_count(&self) -> usize {
        self.active.count()
    }

    // ---------------------------------------------------------------- interrupt lines and NVIC bits

    /// Sets (or clears) the enable bits of the interrupts of `word` (ISER/ICER) [DDI0553 rB.z §D1.2.186 p.1770]
    /// [DDI0553 rB.z §D1.2.183 p.1767].
    pub(crate) fn write_enables(&mut self, word: IrqWord, set: bool, irqs: u16) {
        for n in word.lines(irqs) {
            self.enabled.set(n, set);
        }
    }

    /// Sets (or clears) the pending bits of the interrupts of `word` (ISPR/ICPR) [DDI0553 rB.z §D1.2.187 p.1771]
    /// [DDI0553 rB.z §D1.2.184 p.1768]. Clearing the pending state of an inactive interrupt whose line is high
    /// (`high`, by exception index) pends it again (level-sensitive, [DDI0553 rB.z §B12.2 p.294]). Returns whether
    /// one went from inactive to pending.
    pub(crate) fn write_pending(
        &mut self,
        word: IrqWord,
        set: bool,
        irqs: u16,
        high: impl Fn(usize) -> bool,
    ) -> bool {
        let mut pended = false;
        for n in word.lines(irqs) {
            pended |= self.pend(n, set);
            pended |= self.repend_level(n, high(n));
        }
        pended
    }

    /// Sets the SHCSR enable of the configurable fault `n` (MEMFAULTENA, BUSFAULTENA, USGFAULTENA)
    /// [DDI0553 rB.z §D1.2.233 p.1837-1838].
    pub(crate) fn set_fault_enable(&mut self, n: ExcNum, enabled: bool) {
        self.enabled.set(n.index(), enabled);
    }

    /// The SHCSR enable of a configurable fault.
    pub(crate) fn fault_enabled(&self, n: ExcNum) -> bool {
        self.enabled.get(n.index())
    }

    // ---------------------------------------------------------------- priorities

    /// Writes the priority field of exception `n` of a core with `irqs` lines and the implemented priority bits
    /// `pri_mask`; reserved fields (`PRI_1`-`PRI_3`, `PRI_7`-`PRI_10`, `PRI_13` without the Security Extension),
    /// absent interrupts and unimplemented low bits ignore writes [DDI0553 rB.z §D1.2.234 p.1844]
    /// [DDI0553 rB.z §D1.2.185 p.1769].
    pub(crate) fn set_priority_field(&mut self, n: usize, value: u8, irqs: u16, pri_mask: u8) {
        let configurable = matches!(n, 4..=6 | 11 | 12 | 14 | 15) || n >= 16;
        if configurable && n < 16 + usize::from(irqs) {
            self.priority.set(n, value & pri_mask);
        }
    }

    pub(crate) const fn set_prigroup(&mut self, prigroup: u8) {
        self.prigroup = prigroup & 7;
    }

    /// `value` with the subpriority bits removed per PRIGROUP [DDI0553 rB.z §E2.1.120 p.1971-1972].
    const fn group(&self, value: i16) -> i16 {
        value - value % (2 << self.prigroup)
    }

    /// `ExceptionPriority(n, FALSE, groupPri)` of a core with `irqs` lines [DDI0553 rB.z §E2.1.120 p.1971-1972].
    pub(crate) fn priority(&self, n: ExcNum, group: bool, irqs: u16) -> i16 {
        let raw = match n.0 {
            1 => return -4,
            2 => return -2,
            3 => return -1,
            4..=6 | 11 | 12 | 14 | 15 => i16::from(self.priority.get(n.index())),
            _ if n.0 >= 16 && n.exists(irqs) => i16::from(self.priority.get(n.index())),
            _ => HIGHEST_PRI,
        };
        if group { self.group(raw) } else { raw }
    }

    /// `ExceptionEnabled(n, FALSE)` without the Security Extension [DDI0553 rB.z §E2.1.118 p.1970]: with
    /// `DebugCanMaskInts()` (`maskints`) `PendSV`, `SysTick` and interrupts are disabled
    /// [DDI0553 rB.z §E2.1.93 p.1954].
    pub(crate) fn enabled(&self, n: ExcNum, maskints: bool) -> bool {
        let maskable = n == ExcNum::PENDSV || n == ExcNum::SYSTICK || n.0 >= 16;
        if maskints && maskable {
            return false;
        }
        match n.0 {
            1..=3 | 11 | 12 | 14 | 15 => true,
            _ => self.enabled.get(n.index()),
        }
    }

    /// `RawExecutionPriority()` [DDI0553 rB.z §E2.1.340 p.2063-2064]: the lowest group priority among the active
    /// exceptions from number 2 on, [`HIGHEST_PRI`] if none.
    pub(crate) fn raw_execution_priority(&self, irqs: u16) -> i16 {
        self.active
            .ones(irqs)
            .fold(HIGHEST_PRI, |raw, n| self.raw_step(raw, n, irqs))
    }

    /// One active exception `n` in the pass of [`ExceptionState::raw_execution_priority`]: the lower of `raw` and
    /// its group priority (from number 2 on).
    fn raw_step(&self, raw: i16, n: ExcNum, irqs: u16) -> i16 {
        if n.0 < 2 {
            raw
        } else {
            raw.min(self.priority(n, true, irqs))
        }
    }

    /// The priority boost of PRIMASK, FAULTMASK and BASEPRI [DDI0553 rB.z §E2.1.128 p.1978-1979].
    fn boost(&self, masks: Masks) -> i16 {
        if masks.faultmask {
            -1
        } else if masks.primask {
            0
        } else if masks.basepri != 0 {
            self.group(i16::from(masks.basepri))
        } else {
            HIGHEST_PRI
        }
    }

    /// `ExecutionPriority()` with the mask registers `masks` [DDI0553 rB.z §E2.1.128 p.1978-1979].
    pub(crate) fn execution_priority(&self, masks: Masks, irqs: u16) -> i16 {
        self.boost(masks).min(self.raw_execution_priority(irqs))
    }

    /// The execution priority with PRIMASK treated as 0 (WFI wakeup, [DDI0553 rB.z §B2.1.2 p.64]).
    pub(crate) fn execution_priority_without_primask(&self, masks: Masks, irqs: u16) -> i16 {
        let masks = Masks {
            primask: false,
            ..masks
        };
        self.execution_priority(masks, irqs)
    }

    /// The highest-priority pending and enabled exception (lowest priority value, then lowest number
    /// [DDI0553 rB.z §B3.13 p.95]), by a pass over the pending bits.
    pub(crate) fn highest_pending(&self, irqs: u16, maskints: bool) -> Option<ExcNum> {
        let top = self
            .pending
            .ones(irqs)
            .fold(None, |top, n| self.pending_step(top, n, irqs, maskints));
        top.map(|(_, n)| n)
    }

    /// One pending exception `n` in the pass of [`ExceptionState::highest_pending`]: `n` with its priority value if
    /// it is enabled and comes before `top` (lower priority value, then lower number).
    fn pending_step(
        &self,
        top: Option<(i16, ExcNum)>,
        n: ExcNum,
        irqs: u16,
        maskints: bool,
    ) -> Option<(i16, ExcNum)> {
        if !self.enabled(n, maskints) {
            return top;
        }
        let key = (self.priority(n, false, irqs), n);
        Some(top.map_or(key, |top| top.min(key)))
    }

    /// The group priority of [`ExceptionState::highest_pending`], [`HIGHEST_PRI`] if none.
    pub(crate) fn pending_priority(&self, irqs: u16, maskints: bool) -> i16 {
        self.highest_pending(irqs, maskints)
            .map_or(HIGHEST_PRI, |n| self.priority(n, true, irqs))
    }

    /// `PendingExceptionDetails()` (declared only, [DDI0553 rB.z §E2.1.324 p.2053-2054]): the pending exception to
    /// take, if its group priority is higher than the execution priority [DDI0553 rB.z §B3.13 p.93]. One pass over
    /// the words of the core's exceptions finds both the highest pending exception and the raw execution priority;
    /// with nothing pending there is no pass.
    pub(crate) fn pending_exception(
        &self,
        masks: Masks,
        irqs: u16,
        maskints: bool,
    ) -> Option<ExcNum> {
        if self.pending.count() == 0 {
            return None;
        }
        let (mut top, mut raw) = (None, HIGHEST_PRI);
        let words = self.pending.used(irqs).zip(self.active.used(irqs));
        for (i, (&pending, &active)) in (0..).zip(words) {
            top = Ones::of_word(i, pending)
                .fold(top, |top, n| self.pending_step(top, n, irqs, maskints));
            raw = Ones::of_word(i, active).fold(raw, |raw, n| self.raw_step(raw, n, irqs));
        }
        let (_, n) = top?;
        let exec = self.boost(masks).min(raw);
        (self.priority(n, true, irqs) < exec).then_some(n)
    }

    // ---------------------------------------------------------------- the ICSR summary

    /// `ICSR.VECTPENDING`: the number of [`ExceptionState::highest_pending`], 0 for none
    /// [DDI0553 rB.z §D1.2.126 p.1677].
    pub(crate) fn vectpending(&self, irqs: u16, maskints: bool) -> u16 {
        self.highest_pending(irqs, maskints).map_or(0, |n| n.0)
    }

    /// `ICSR.ISRPENDING`: an external interrupt is pending [DDI0553 rB.z §D1.2.126 p.1677].
    pub(crate) fn isr_pending(&self) -> bool {
        self.pending.count() > self.pending.system_count()
    }

    /// `ICSR.RETTOBASE`: exactly one exception is active [DDI0553 rB.z §D1.2.126 p.1678].
    pub(crate) fn ret_to_base(&self) -> bool {
        self.active.count() == 1
    }
}

/// The core's exception state with its configuration: each function hands the plain values of the core's cells
/// (`exc`, `irq_rise`, `masks`, `pended`) and the line levels of its noted store (`irq`) the configured `irqs` and
/// `pri_mask` of `spec` and `DebugCanMaskInts()` of the debug state.
impl Model {
    /// The configured number of interrupt lines.
    fn irqs(&self) -> u16 {
        self.spec.irqs()
    }

    /// Records an inactive → pending change for SEVONPEND.
    fn record_pended(&mut self, pended: bool) {
        if pended {
            *self.pended = true;
        }
    }

    /// `SetPending(n, -, set)` ([`ExceptionState::set_pending`]).
    pub(crate) fn set_pending(&mut self, n: ExcNum, set: bool) {
        let pended = self.exc.set_pending(n, set, self.spec.irqs());
        self.record_pended(pended);
    }

    /// `SetActive(n, -, set)`; deactivating an interrupt whose line is still high pends it again
    /// [DDI0553 rB.z §B12.2 p.294].
    pub(crate) fn set_active(&mut self, n: ExcNum, set: bool) {
        let irqs = self.irqs();
        self.exc.set_active(n, set, irqs);
        let high = line_high(&self.irq, n.index());
        let pended = self.exc.repend_level(n.index(), high);
        self.record_pended(pended);
    }

    /// A change of an interrupt line, one note of the store (the pulse rule, [`Rises::change`]): a fall whose pulse
    /// covers an edge of the processor clock pends the interrupt; a rise pends at the core's step
    /// ([`Model::pend_open_lines`]). `false` for a line the core does not have.
    pub(crate) fn line_changed(&mut self, change: LineChange) -> bool {
        if !change.n.exists(self.irqs()) {
            return false;
        }
        let clock = &*self.processor_clock;
        if self.irq_rise.change(change, |t| clock.value_at(t)) {
            self.set_pending(change.n, true);
        }
        true
    }

    /// The core's step pends every interrupt whose line rose and is still high: the open rises
    /// ([`Rises::take_open`]). With none open, one read.
    pub(crate) fn pend_open_lines(&mut self) {
        if self.irq_rise.is_empty() {
            return;
        }
        let irqs = self.irqs();
        let open = self.irq_rise.take_open(irqs);
        for n in open.ones(irqs) {
            self.set_pending(n, true);
        }
    }

    /// The interrupts the core's next step pends from its lines: the open rises, and the store's buffered changes
    /// taken by the same rule ([`Rises::change`]) on a copy of the rises. A read view: it reads the store's
    /// changes, so it goes red at a note and at a drain.
    fn line_pends(&self) -> ExceptionBits {
        let mut notes = self.irq.pending().peekable();
        if notes.peek().is_none() {
            return *self.irq_rise.open();
        }
        let (irqs, clock) = (self.irqs(), &*self.processor_clock);
        let edges = |t| clock.value_at(t);
        let mut rises = (*self.irq_rise).clone();
        let mut fell = ExceptionBits::default();
        for change in notes.map(|note| LineChange::of(&note)) {
            if change.n.exists(irqs) && rises.change(change, edges) {
                fell.set(change.n.index(), true);
            }
        }
        fell.with(rises.open())
    }

    /// The pending bits as a read sees them (ISPR, ICPR): with the interrupts the core's next step pends from its
    /// lines, whether or not they are active (a rise while active pends, PM0264 r8 §4.2.10 p.182). A debugger read
    /// between a line's change and the core's step sees the new state; the guest reads only after the step.
    pub(crate) fn pending_view(&self) -> ExceptionBits {
        self.exc.pending.with(&self.line_pends())
    }

    /// The exception state as a read sees it (ICSR): the pending bits of [`Model::pending_view`]; borrowed while no
    /// line adds one.
    pub(crate) fn exc_view(&self) -> Cow<'_, ExceptionState> {
        let lines = self.line_pends();
        if lines.count() == 0 {
            return Cow::Borrowed(&*self.exc);
        }
        let mut s = *self.exc;
        s.pending = s.pending.with(&lines);
        Cow::Owned(s)
    }

    /// `ISER` or `ICER` written.
    pub(crate) fn write_enables(&mut self, word: IrqWord, set: bool) {
        self.exc.write_enables(word, set, self.spec.irqs());
    }

    /// `ISPR`, `ICPR` or `STIR` written.
    pub(crate) fn write_pending(&mut self, word: IrqWord, set: bool) {
        let (irqs, irq) = (self.spec.irqs(), &self.irq);
        let pended = self
            .exc
            .write_pending(word, set, irqs, |n| line_high(irq, n));
        self.record_pended(pended);
    }

    /// A priority field written.
    pub(crate) fn set_priority_field(&mut self, n: usize, value: u8) {
        let (irqs, pri_mask) = (self.spec.irqs(), self.spec.priority_mask());
        self.exc.set_priority_field(n, value, irqs, pri_mask);
    }

    /// Whether an exception went from inactive to pending since the last call (and clears the record).
    pub(crate) fn take_pended(&mut self) -> bool {
        let pended = *self.pended;
        if pended {
            *self.pended = false;
        }
        pended
    }

    /// `DebugCanMaskInts()`: `C_DEBUGEN` and `C_MASKINTS` [DDI0553 rB.z §E2.1.93 p.1954].
    pub(crate) fn debug_can_mask_ints(&self) -> bool {
        self.debug_config.can_mask_ints()
    }

    /// `ExceptionPriority(n, FALSE, group)`.
    pub(crate) fn priority(&self, n: ExcNum, group: bool) -> i16 {
        self.exc.priority(n, group, self.irqs())
    }

    /// `ExceptionEnabled(n, FALSE)`.
    pub(crate) fn exception_enabled(&self, n: ExcNum) -> bool {
        self.exc.enabled(n, self.debug_can_mask_ints())
    }

    /// `RawExecutionPriority()`.
    pub(crate) fn raw_execution_priority(&self) -> i16 {
        self.exc.raw_execution_priority(self.irqs())
    }

    /// `ExecutionPriority()`.
    pub(crate) fn execution_priority(&self) -> i16 {
        self.exc.execution_priority(self.masks.get(), self.irqs())
    }

    /// The execution priority with PRIMASK treated as 0.
    pub(crate) fn execution_priority_without_primask(&self) -> i16 {
        self.exc
            .execution_priority_without_primask(self.masks.get(), self.irqs())
    }

    /// The group priority of the highest-priority pending enabled exception.
    pub(crate) fn pending_priority(&self) -> i16 {
        self.exc
            .pending_priority(self.irqs(), self.debug_can_mask_ints())
    }

    /// `PendingExceptionDetails()`: the pending exception to take.
    pub(crate) fn pending_exception(&self) -> Option<ExcNum> {
        self.exc
            .pending_exception(self.masks.get(), self.irqs(), self.debug_can_mask_ints())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The configuration of the tests: 40 interrupt lines, 4 implemented priority bits.
    const IRQS: u16 = 40;
    const PRI_MASK: u8 = 0xF0;

    /// The edge count at `t` of a processor clock with an edge every 1000 ps.
    fn edges(t: Instant) -> u64 {
        t.as_ps() / 1_000
    }

    /// The plain values the core holds in its cells (`exc`, `rises`, `masks`, `pended`), the line levels of its
    /// noted store (`level`, by exception number) and `DebugCanMaskInts()`, with the functions the core calls on
    /// them (`impl Model` above) for the test configuration: the exception logic without a machine.
    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
    struct Exceptions {
        exc: ExceptionState,
        level: ExceptionBits,
        rises: Rises,
        masks: Masks,
        pended: bool,
        maskints: bool,
    }

    impl Exceptions {
        fn view(&self) -> &ExceptionState {
            &self.exc
        }

        fn set_pending(&mut self, n: ExcNum, set: bool) {
            self.pended |= self.exc.set_pending(n, set, IRQS);
        }

        fn set_active(&mut self, n: ExcNum, set: bool) {
            self.exc.set_active(n, set, IRQS);
            self.pended |= self.exc.repend_level(n.index(), self.level.get(n.index()));
        }

        /// Line `irq` takes `high`, then the core steps: the store's level, one note through the pulse rule
        /// (`Model::line_changed`), and the step's pend (`Model::pend_open_lines`); `false` for a line the core does
        /// not have. Each call steps, so a fall finds its rise taken and pends nothing.
        fn set_level(&mut self, irq: IrqNum, high: bool) -> bool {
            let change = LineChange {
                n: ExcNum::irq(irq),
                at: Instant::from_ps(0),
                high,
            };
            if !change.n.exists(IRQS) {
                return false;
            }
            self.level.set(change.n.index(), high);
            assert!(!self.rises.change(change, edges), "the step took the rise");
            for n in self.rises.take_open(IRQS).ones(IRQS) {
                self.set_pending(n, true);
            }
            true
        }

        fn write_enables(&mut self, first: usize, ones: u32, set: bool) {
            self.exc.write_enables(IrqWord { first, ones }, set, IRQS);
        }

        fn write_pending(&mut self, first: usize, ones: u32, set: bool) {
            let (word, level) = (IrqWord { first, ones }, self.level);
            self.pended |= self.exc.write_pending(word, set, IRQS, |n| level.get(n));
        }

        fn set_priority_field(&mut self, n: usize, value: u8) {
            self.exc.set_priority_field(n, value, IRQS, PRI_MASK);
        }

        fn take_pended(&mut self) -> bool {
            let pended = self.pended;
            self.pended = false;
            pended
        }

        fn priority(&self, n: ExcNum, group: bool) -> i16 {
            self.exc.priority(n, group, IRQS)
        }

        fn enabled(&self, n: ExcNum) -> bool {
            self.exc.enabled(n, self.maskints)
        }

        fn raw_execution_priority(&self) -> i16 {
            self.exc.raw_execution_priority(IRQS)
        }

        fn execution_priority(&self) -> i16 {
            self.exc.execution_priority(self.masks, IRQS)
        }

        fn execution_priority_without_primask(&self) -> i16 {
            self.exc
                .execution_priority_without_primask(self.masks, IRQS)
        }

        fn pending_priority(&self) -> i16 {
            self.exc.pending_priority(IRQS, self.maskints)
        }

        fn pending_exception(&self) -> Option<ExcNum> {
            self.exc.pending_exception(self.masks, IRQS, self.maskints)
        }

        fn vectpending(&self) -> u16 {
            self.exc.vectpending(IRQS, self.maskints)
        }

        /// `ICSR.ISRPREEMPT`: the pending exception would be taken.
        fn isr_preempt(&self) -> bool {
            self.pending_exception().is_some()
        }
    }

    fn exceptions() -> Exceptions {
        Exceptions::default()
    }

    #[test]
    fn fixed_and_reserved_priorities() {
        let n = exceptions();
        let p = |x| n.priority(ExcNum(x), true);
        assert_eq!((p(1), p(2), p(3)), (-4, -2, -1));
        assert_eq!(
            (p(7), p(13), p(16 + 40)),
            (HIGHEST_PRI, HIGHEST_PRI, HIGHEST_PRI)
        );
        assert_eq!(p(4), 0);
    }

    #[test]
    fn priority_fields_keep_only_implemented_bits() {
        let mut n = exceptions();
        n.set_priority_field(16 + 3, 0xAB);
        n.set_priority_field(7, 0xFF);
        n.set_priority_field(16 + 40, 0xFF);
        n.set_priority_field(15, 0x30);
        let p = &n.view().priority;
        assert_eq!((p.get(16 + 3), p.get(7), p.get(16 + 40)), (0xA0, 0, 0));
        assert_eq!(n.priority(ExcNum::SYSTICK, false), 0x30);
    }

    #[test]
    fn prigroup_splits_group_and_subpriority() {
        let mut n = exceptions();
        n.set_priority_field(16, 0xB0);
        n.exc.set_prigroup(4);
        assert_eq!(n.priority(ExcNum(16), true), 0xA0);
        assert_eq!(n.priority(ExcNum(16), false), 0xB0);
        n.exc.set_prigroup(15);
        assert_eq!((n.view().prigroup, n.priority(ExcNum(16), true)), (7, 0));
    }

    #[test]
    fn the_highest_pending_enabled_exception_wins_by_priority_then_number() {
        let mut n = exceptions();
        n.write_enables(0, 0b111, true);
        n.set_priority_field(16, 0x40);
        n.set_priority_field(17, 0x20);
        n.set_priority_field(18, 0x20);
        n.write_pending(0, 0b111, true);
        assert_eq!(n.vectpending(), 17);
        assert_eq!((n.pending_priority(), n.vectpending()), (0x20, 17));
        n.set_pending(ExcNum::PENDSV, true);
        assert_eq!(n.vectpending(), 14, "0 beats 0x20");
        n.set_pending(ExcNum::USAGE_FAULT, true);
        assert_eq!(n.vectpending(), 14, "disabled faults are not taken");
        n.exc.set_fault_enable(ExcNum::USAGE_FAULT, true);
        assert!(n.view().fault_enabled(ExcNum::USAGE_FAULT));
        assert_eq!(n.vectpending(), 6, "same priority, lower number");
        assert!(n.view().isr_pending() && n.isr_preempt());
    }

    #[test]
    fn debug_masking_holds_off_pendsv_systick_and_interrupts() {
        let mut n = exceptions();
        n.write_enables(0, 1, true);
        n.write_pending(0, 1, true);
        n.set_pending(ExcNum::SYSTICK, true);
        n.maskints = true;
        assert_eq!(n.vectpending(), 0);
        n.set_pending(ExcNum::NMI, true);
        assert_eq!(n.vectpending(), 2, "NMI is never masked");
        assert!(!n.enabled(ExcNum::PENDSV));
    }

    #[test]
    fn masks_boost_the_execution_priority() {
        let mut n = exceptions();
        n.set_priority_field(16, 0x80);
        n.write_enables(0, 1, true);
        n.set_level(IrqNum::new(0), true);
        assert_eq!(n.pending_exception(), Some(ExcNum(16)));
        let cases = [
            (0x80, false, false, 0x80),
            (0x90, false, false, 0x90),
            (0, true, false, 0),
            (0x10, true, true, -1),
        ];
        for (basepri, primask, faultmask, pri) in cases {
            n.masks = Masks {
                primask,
                faultmask,
                basepri,
            };
            assert_eq!(n.execution_priority(), pri);
            assert_eq!(n.pending_exception().is_some(), 0x80 < pri);
        }
        assert_eq!(n.execution_priority_without_primask(), -1);
        n.masks = Masks {
            primask: true,
            ..Masks::default()
        };
        assert_eq!(n.execution_priority_without_primask(), HIGHEST_PRI);
        n.exc.set_prigroup(7);
        n.masks = Masks {
            basepri: 0x90,
            ..Masks::default()
        };
        assert_eq!(
            n.execution_priority(),
            0,
            "PRIGROUP 7: BASEPRI has no group bits"
        );
    }

    #[test]
    fn active_exceptions_set_the_raw_priority() {
        let mut n = exceptions();
        n.set_priority_field(14, 0x60);
        n.set_active(ExcNum::PENDSV, true);
        assert_eq!(n.raw_execution_priority(), 0x60);
        assert!(n.view().ret_to_base());
        n.set_active(ExcNum::NMI, true);
        assert_eq!(n.execution_priority(), -2);
        assert_eq!(n.view().active_count(), 2);
        assert!(n.view().is_active(ExcNum::NMI) && !n.view().is_pending(ExcNum::NMI));
        n.set_pending(ExcNum(999), true);
        n.set_active(ExcNum(999), true);
        n.set_pending(ExcNum(0), true);
        assert!(!n.view().is_active(ExcNum(999)) && !n.view().is_pending(ExcNum(999)));
        assert!(!n.view().is_pending(ExcNum(0)));
    }

    /// `SetActive` of a number the core doesn't have, within the covered numbers, sets no active bit: neither one
    /// in a word the walk of the core's exceptions reads nor one past them, which only the count would see.
    #[test]
    fn an_exception_the_core_does_not_have_never_becomes_active() {
        let mut n = exceptions();
        for missing in [ExcNum(16 + IRQS), ExcNum(100)] {
            n.set_active(missing, true);
            assert!(!n.view().is_active(missing));
        }
        assert_eq!(
            n.view().active_count(),
            0,
            "no active bit beyond the core's lines"
        );
        assert!(!n.view().ret_to_base());
    }

    #[test]
    fn the_active_set_is_the_active_exception_numbers() {
        let mut n = configured();
        assert_eq!(n.view().active_set().iter().count(), 0);
        n.set_active(ExcNum::PENDSV, true);
        n.set_active(ExcNum(17), true);
        n.set_active(ExcNum::NMI, true);
        assert_eq!(
            n.view().active_set().iter().collect::<Vec<_>>(),
            [2, 14, 17]
        );
        n.set_active(ExcNum::PENDSV, false);
        assert_eq!(n.view().active_set().iter().collect::<Vec<_>>(), [2, 17]);
    }

    #[test]
    fn nested_exceptions_keep_the_raw_priority_of_the_highest_active() {
        let mut n = configured(); // IRQ 0-2 at 0x40, 0x20, 0x60
        let raw = |n: &Exceptions| (n.raw_execution_priority(), n.view().active_count());
        n.set_active(ExcNum(16), true);
        assert_eq!(raw(&n), (0x40, 1));
        n.set_active(ExcNum(18), true);
        assert_eq!(
            raw(&n),
            (0x40, 2),
            "a lower priority does not raise the raw priority"
        );
        n.set_active(ExcNum(17), true);
        assert_eq!(raw(&n), (0x20, 3));
        n.set_active(ExcNum(18), false);
        assert_eq!(raw(&n), (0x20, 2), "leaving a lower priority keeps it");
        n.masks = Masks {
            primask: true,
            ..Masks::default()
        };
        assert_eq!(n.execution_priority(), 0);
        assert_eq!(n.execution_priority_without_primask(), 0x20);
        n.set_active(ExcNum(17), false);
        assert_eq!(raw(&n), (0x40, 1), "leaving the highest priority");
        n.set_active(ExcNum(16), false);
        assert_eq!(raw(&n), (HIGHEST_PRI, 0));
    }

    #[test]
    fn a_priority_change_moves_the_raw_priority_without_reset() {
        let mut n = configured();
        n.set_active(ExcNum::RESET, true);
        n.set_active(ExcNum(16), true);
        assert_eq!(n.raw_execution_priority(), 0x40);
        n.set_priority_field(16, 0x50);
        assert_eq!(n.raw_execution_priority(), 0x50);
    }

    #[test]
    fn the_leaving_top_hands_over_to_the_next_pending_exception() {
        let mut n = configured(); // IRQ 0-2 at 0x40, 0x20, 0x60
        n.set_pending(ExcNum(16), true);
        n.set_pending(ExcNum(18), true);
        assert_eq!(vect(&n), 16);
        n.set_pending(ExcNum(17), true);
        assert_eq!(vect(&n), 17, "a higher priority takes over");
        n.set_pending(ExcNum(16), false);
        assert_eq!(vect(&n), 17, "leaving a lower priority keeps the top");
        n.set_pending(ExcNum(17), false);
        assert_eq!((vect(&n), n.pending_priority()), (18, 0x60));
        assert!(n.view().isr_pending());
        n.set_pending(ExcNum(18), false);
        assert_eq!((vect(&n), n.pending_priority()), (0, HIGHEST_PRI));
        assert!(!n.view().isr_pending());
    }

    #[test]
    fn level_interrupts_pend_while_high_and_inactive() {
        let mut n = exceptions();
        let irq = ExcNum(16 + 5);
        assert!(n.set_level(IrqNum::new(5), true));
        assert!(n.view().is_pending(irq));
        n.set_pending(irq, false);
        n.set_active(irq, true);
        n.write_pending(0, 1 << 5, false);
        assert!(!n.view().is_pending(irq), "active: clearing sticks");
        n.set_active(irq, false);
        assert!(
            n.view().is_pending(irq),
            "inactive again with the line high"
        );
    }

    #[test]
    fn a_low_line_lets_icpr_clear_pending() {
        let mut n = exceptions();
        let irq = ExcNum(16 + 5);
        n.set_level(IrqNum::new(5), true);
        n.write_pending(0, 1 << 5, false);
        assert!(n.view().is_pending(irq), "ICPR cannot clear a high level");
        assert!(n.set_level(IrqNum::new(5), false));
        n.write_pending(0, 1 << 5, false);
        assert!(!n.view().is_pending(irq));
        assert!(!n.set_level(IrqNum::new(40), true));
        assert!(n.take_pended() && !n.take_pended());
        assert_eq!(n.view().pending.word(16), 0);
    }

    #[test]
    fn interrupt_bit_words_cover_only_existing_lines() {
        let mut n = exceptions();
        n.write_enables(32, 0xFFFF_FFFF, true);
        assert_eq!(n.view().enabled.word(16 + 32), 0xFF, "only 40 lines exist");
        n.write_enables(32, 0x1, false);
        assert_eq!(n.view().enabled.word(16 + 32), 0xFE);
        n.set_active(ExcNum(16 + 33), true);
        assert_eq!(n.view().active.word(16 + 32), 0b10);
    }

    #[test]
    fn exception_bits_read_words_across_word_boundaries() {
        let mut b = ExceptionBits::default();
        b.set(16, true);
        b.set(47, true);
        b.set(48, true);
        b.set(600, true);
        assert!(b.get(16) && !b.get(17) && !b.get(600));
        assert_eq!(b.word(16), 1 | 1 << 31);
        assert_eq!(b.word(48), 1);
        assert_eq!(
            b.ones(496).map(ExcNum::index).collect::<Vec<_>>(),
            [16, 47, 48]
        );
        b.set(47, false);
        assert_eq!(b.word(16), 1);
    }

    #[test]
    fn exception_bits_walk_only_the_words_of_the_configured_lines() {
        let mut b = ExceptionBits::default();
        for n in [3, 63, 64, 511] {
            b.set(n, true);
        }
        assert_eq!(
            b.ones(40).map(ExcNum::index).collect::<Vec<_>>(),
            [3, 63],
            "56 exceptions: 2 words"
        );
        assert_eq!(
            b.ones(48).map(ExcNum::index).collect::<Vec<_>>(),
            [3, 63],
            "64 exceptions: 2 words"
        );
        assert_eq!(
            b.ones(49).map(ExcNum::index).collect::<Vec<_>>(),
            [3, 63, 64],
            "65 exceptions: 3 words"
        );
        assert_eq!(
            b.ones(496).map(ExcNum::index).collect::<Vec<_>>(),
            [3, 63, 64, 511]
        );
    }

    /// The one pass of `PendingExceptionDetails()` gives what the two passes give (the highest pending exception,
    /// then the execution priority), with the pending and the active exceptions in different words.
    #[test]
    fn the_one_pass_finds_the_pending_exception_of_the_two_passes() {
        let mut n = configured(); // IRQ 0-2 at 0x40, 0x20, 0x60
        n.write_enables(32, 1 << 1, true);
        n.set_priority_field(16 + 33, 0x30);
        let two_passes = |n: &Exceptions| {
            n.exc
                .highest_pending(IRQS, n.maskints)
                .filter(|&top| n.priority(top, true) < n.execution_priority())
        };
        let steps: [fn(&mut Exceptions); 6] = [
            |n| n.set_pending(ExcNum(16), true),
            |n| n.set_active(ExcNum(16 + 33), true),
            |n| n.set_pending(ExcNum(17), true),
            |n| n.set_active(ExcNum::RESET, true),
            |n| n.set_pending(ExcNum(16 + 33), true),
            |n| n.set_active(ExcNum(16 + 33), false),
        ];
        let mut taken = Vec::new();
        for step in steps {
            step(&mut n);
            assert_eq!(n.pending_exception(), two_passes(&n));
            taken.push(n.pending_exception().map(|e| e.0));
        }
        assert_eq!(
            taken,
            [Some(16), None, Some(17), Some(17), Some(17), Some(17)]
        );
    }

    #[test]
    fn priorities_read_as_register_words() {
        let mut p = Priorities::default();
        p.set(17, 0xA0);
        p.set(600, 1);
        assert_eq!((p.word(16), p.get(600)), (0xA000, 0));
    }

    #[test]
    fn exception_bits_count_and_iterate_across_all_words() {
        let mut b = ExceptionBits::default();
        assert_eq!((b.count(), b.ones(496).next()), (0, None));
        for n in [0, 31, 32, 255, 480, 511] {
            b.set(n, true);
        }
        assert_eq!(b.count(), 6);
        assert_eq!(
            b.ones(496).map(ExcNum::index).collect::<Vec<_>>(),
            [0, 31, 32, 255, 480, 511]
        );
        let mut ones = b.ones(496);
        assert_eq!(ones.by_ref().count(), 6);
        assert_eq!(ones.next(), None, "stays exhausted");
        let text = serde_json::to_string(&b).unwrap();
        assert!(!text.contains("count"), "the count is derived: {text}");
        let back: ExceptionBits = serde_json::from_str(&text).unwrap();
        assert_eq!(
            (back, back.count()),
            (b, 6),
            "decoding recomputes the count"
        );
    }

    // ------------------------------------------- the computed values follow every input

    /// A configured model: interrupts 0-2 enabled at priorities 0x40, 0x20, 0x60, `SysTick` at 0x80.
    fn configured() -> Exceptions {
        let mut n = exceptions();
        n.write_enables(0, 0b111, true);
        for (irq, pri) in [(16, 0x40), (17, 0x20), (18, 0x60), (15, 0x80)] {
            n.set_priority_field(irq, pri);
        }
        n
    }

    /// Applies `change` to a configured model that already went through `setup`, and checks that `observed` differs
    /// between the two: each input the change names moves the value computed from it.
    #[track_caller]
    fn tracked<T: PartialEq + std::fmt::Debug>(
        setup: impl FnOnce(&mut Exceptions),
        change: impl FnOnce(&mut Exceptions),
        observed: impl Fn(&Exceptions) -> T,
    ) {
        let mut n = configured();
        setup(&mut n);
        let before = observed(&n);
        change(&mut n);
        assert_ne!(observed(&n), before, "the scenario must change the value");
    }

    fn vect(n: &Exceptions) -> u16 {
        n.vectpending()
    }

    #[test]
    fn pending_changes_move_the_computed_values() {
        tracked(|_| {}, |n| n.set_pending(ExcNum(16), true), vect);
        tracked(
            |n| n.set_pending(ExcNum(16), true),
            |n| n.set_pending(ExcNum(16), false),
            vect,
        );
        tracked(|_| {}, |n| n.write_pending(0, 0b10, true), vect);
        tracked(
            |n| n.write_pending(0, 0b10, true),
            |n| n.write_pending(0, 0b10, false),
            vect,
        );
        tracked(
            |_| {},
            |n| {
                n.set_level(IrqNum::new(2), true);
            },
            vect,
        );
        let isr = |n: &Exceptions| n.view().isr_pending();
        tracked(|_| {}, |n| n.set_pending(ExcNum(16), true), isr);
        tracked(|_| {}, |n| n.set_pending(ExcNum::PENDSV, true), vect);
    }

    #[test]
    fn a_level_that_re_pends_on_deactivation_moves_the_computed_values() {
        tracked(
            |n| {
                n.set_level(IrqNum::new(0), true);
                n.set_pending(ExcNum(16), false);
                n.set_active(ExcNum(16), true);
            },
            |n| n.set_active(ExcNum(16), false),
            vect,
        );
        tracked(
            |n| {
                n.set_level(IrqNum::new(0), true);
                n.set_active(ExcNum(16), true);
                n.write_pending(0, 1, false);
            },
            |n| n.set_active(ExcNum(16), false),
            vect,
        );
        // ICPR on an inactive high level pends it again: the bit does not change.
        let mut n = configured();
        n.set_level(IrqNum::new(0), true);
        n.write_pending(0, 1, false);
        assert_eq!(vect(&n), 16);
    }

    #[test]
    fn active_changes_move_the_computed_values() {
        let exec = |n: &Exceptions| n.execution_priority();
        tracked(|_| {}, |n| n.set_active(ExcNum(17), true), exec);
        tracked(
            |n| n.set_active(ExcNum(17), true),
            |n| n.set_active(ExcNum(17), false),
            exec,
        );
        let base = |n: &Exceptions| n.view().ret_to_base();
        tracked(|_| {}, |n| n.set_active(ExcNum(17), true), base);
        // Reset counts as an active exception but has no raw priority
        tracked(|_| {}, |n| n.set_active(ExcNum::RESET, true), base);
        let mut reset = configured();
        reset.set_active(ExcNum::RESET, true);
        assert_eq!(reset.execution_priority(), HIGHEST_PRI);
        tracked(
            |n| {
                n.set_active(ExcNum(17), true);
                n.set_active(ExcNum(18), true);
            },
            |n| n.set_active(ExcNum(18), false),
            base,
        );
        // an active exception raises the execution priority and so stops a pending one from preempting
        tracked(
            |n| n.set_pending(ExcNum(18), true),
            |n| n.set_active(ExcNum(17), true),
            Exceptions::isr_preempt,
        );
    }

    #[test]
    fn priority_changes_move_the_computed_values() {
        // of a pending exception: the winner changes
        tracked(
            |n| n.write_pending(0, 0b11, true),
            |n| n.set_priority_field(17, 0xF0),
            vect,
        );
        // of an active exception: the execution priority changes
        let exec = |n: &Exceptions| n.execution_priority();
        tracked(
            |n| n.set_active(ExcNum(18), true),
            |n| n.set_priority_field(18, 0x10),
            exec,
        );
        // writes that change nothing, are reserved or are out of range change nothing
        let mut n = configured();
        n.write_pending(0, 0b11, true);
        let before = n.clone();
        n.set_priority_field(17, 0x2F);
        n.set_priority_field(7, 0x10);
        n.set_priority_field(16 + 40, 0x10);
        assert_eq!(n, before);
        assert_eq!(vect(&n), 17);
    }

    #[test]
    fn priority_grouping_changes_move_the_computed_values() {
        // priority 0x50 is in group 0x40 once the subpriority takes the low 5 bits
        let pending_pri = |n: &Exceptions| n.pending_priority();
        tracked(
            |n| {
                n.set_priority_field(16, 0x50);
                n.write_pending(0, 1, true);
            },
            |n| n.exc.set_prigroup(4),
            pending_pri,
        );
        tracked(
            |n| {
                n.exc.set_prigroup(1);
                n.set_active(ExcNum(17), true);
            },
            |n| n.exc.set_prigroup(7),
            Exceptions::execution_priority,
        );
        tracked(
            |n| {
                n.exc.set_prigroup(0);
                n.masks = Masks {
                    basepri: 0x31,
                    ..Masks::default()
                };
            },
            |n| n.exc.set_prigroup(4),
            Exceptions::execution_priority,
        );
    }

    #[test]
    fn mask_changes_move_the_computed_values() {
        let exec = |n: &Exceptions| n.execution_priority();
        let pending = |n: &mut Exceptions| n.write_pending(0, 0b100, true);
        let masks = |primask, faultmask, basepri| Masks {
            primask,
            faultmask,
            basepri,
        };
        tracked(pending, |n| n.masks = masks(true, false, 0), exec);
        tracked(pending, |n| n.masks = masks(false, true, 0), exec);
        tracked(pending, |n| n.masks = masks(false, false, 0x50), exec);
        tracked(
            |n| {
                pending(n);
                n.masks = masks(true, true, 0x50);
            },
            |n| n.masks = masks(true, false, 0x50),
            exec,
        );
        tracked(
            |n| {
                pending(n);
                n.masks = masks(true, false, 0x50);
            },
            |n| n.masks = masks(false, false, 0x50),
            exec,
        );
        tracked(
            |n| {
                pending(n);
                n.masks = masks(false, false, 0x50);
            },
            |n| n.masks = masks(false, false, 0),
            Exceptions::isr_preempt,
        );
    }

    #[test]
    fn enable_changes_move_the_computed_values() {
        let pending = |n: &mut Exceptions| n.write_pending(0, 0b1000, true);
        tracked(pending, |n| n.write_enables(0, 0b1000, true), vect);
        tracked(
            |n| {
                pending(n);
                n.write_enables(0, 0b1000, true);
            },
            |n| n.write_enables(0, 0b1000, false),
            vect,
        );
        tracked(
            |n| n.set_pending(ExcNum::USAGE_FAULT, true),
            |n| n.exc.set_fault_enable(ExcNum::USAGE_FAULT, true),
            vect,
        );
        tracked(
            |n| {
                n.set_pending(ExcNum::BUS_FAULT, true);
                n.exc.set_fault_enable(ExcNum::BUS_FAULT, true);
            },
            |n| n.exc.set_fault_enable(ExcNum::BUS_FAULT, false),
            vect,
        );
    }

    #[test]
    fn debug_mask_changes_move_the_computed_values() {
        let pending = |n: &mut Exceptions| n.write_pending(0, 1, true);
        tracked(pending, |n| n.maskints = true, vect);
        tracked(
            |n| {
                pending(n);
                n.maskints = true;
            },
            |n| n.maskints = false,
            vect,
        );
    }

    /// The plain values read back from their serialized form equal the originals, and so does every value computed
    /// from them, also after a change applied to both.
    #[test]
    fn a_round_trip_keeps_the_values_and_their_computed_priorities() {
        assert_eq!(round_trip(&exceptions()), exceptions());
        let mut n = configured();
        n.write_pending(0, 0b101, true);
        n.set_pending(ExcNum(17), true);
        n.set_active(ExcNum(18), true);
        n.masks = Masks {
            basepri: 0x50,
            ..Masks::default()
        };
        let r = round_trip(&n);
        assert_eq!(r, n);
        let computed = |e: &Exceptions| {
            (
                e.pending_exception(),
                e.execution_priority(),
                e.pending_priority(),
                e.vectpending(),
                e.isr_preempt(),
            )
        };
        assert_eq!(computed(&r), computed(&n));
        let changes: [fn(&mut Exceptions); 4] = [
            |e| e.set_pending(ExcNum(16), false),
            |e| e.set_pending(ExcNum(15), true),
            |e| e.set_active(ExcNum(17), true),
            |e| e.set_active(ExcNum(18), false),
        ];
        for change in changes {
            let (mut c, mut reference) = (round_trip(&n), n.clone());
            change(&mut c);
            change(&mut reference);
            assert_eq!(c, reference);
            assert_eq!(computed(&c), computed(&reference));
        }
    }

    fn round_trip(n: &Exceptions) -> Exceptions {
        serde_json::from_str(&serde_json::to_string(n).unwrap()).unwrap()
    }

    /// One step of every kind, in order: the bit counts equal a scan of their sets after each, and the activation
    /// counter follows the active set (one exception becomes active, then inactive again).
    #[test]
    fn every_kind_of_step_keeps_the_bit_counts() {
        let mut n = exceptions();
        let steps: [fn(&mut Exceptions); 11] = [
            |n| n.set_pending(ExcNum(3), true),
            |n| n.set_active(ExcNum(17), true),
            |n| {
                n.set_level(IrqNum::new(2), true);
            },
            |n| n.write_pending(0, 0b11, true),
            |n| n.write_enables(0, 0b11, true),
            |n| n.exc.set_fault_enable(ExcNum::MEM_MANAGE, true),
            |n| n.set_priority_field(17, 0x40),
            |n| n.exc.set_prigroup(2),
            |n| {
                n.masks = Masks {
                    primask: true,
                    faultmask: false,
                    basepri: 0x40,
                }
            },
            |n| n.maskints = true,
            |n| n.set_active(ExcNum(17), false),
        ];
        let mut active = Vec::new();
        for step in steps {
            step(&mut n);
            for b in [n.exc.pending, n.exc.active, n.exc.enabled, n.level] {
                let scanned = (0..EXCEPTIONS).filter(|&i| b.get(i)).count();
                assert_eq!(b.count(), scanned, "the counter follows its set");
            }
            active.push(n.view().active_count());
        }
        assert_eq!(active, [0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0]);
    }

    #[test]
    fn modes_map_to_ipsr() {
        assert_eq!(Mode::from_ipsr(0), Mode::Thread);
        assert_eq!(Mode::from_ipsr(11).ipsr(), 11);
        assert_eq!(ExcNum::irq(IrqNum::new(3)), ExcNum(19));
        assert!(ExcNum::RESET < ExcNum::DEBUG_MONITOR);
    }

    fn change(line: u16, ps: u64, high: bool) -> LineChange {
        LineChange {
            n: ExcNum::irq(IrqNum::new(line)),
            at: Instant::from_ps(ps),
            high,
        }
    }

    /// PM0264 r8 §4.2.10 p.182: a pulse pends if it covers an edge of the processor clock, `(rise, fall]`.
    #[test]
    fn a_pulse_pends_at_its_fall_only_if_it_covers_a_clock_edge() {
        let mut r = Rises::default();
        assert!(
            !r.change(change(3, 100, true), edges),
            "a rise only records"
        );
        assert!(
            !r.change(change(3, 900, false), edges),
            "no edge in (100, 900]"
        );
        assert!(r.is_empty());
        r.change(change(3, 1_100, true), edges);
        assert!(
            r.change(change(3, 2_000, false), edges),
            "the edge at the fall"
        );
        r.change(change(3, 3_000, true), edges);
        assert!(
            !r.change(change(3, 3_500, false), edges),
            "the edge at the rise"
        );
        assert!(
            !r.change(change(3, 9_000, false), edges),
            "a fall with no open rise"
        );
    }

    #[test]
    fn the_step_takes_the_open_rises_and_their_falls_pend_nothing() {
        let mut r = Rises::default();
        r.change(change(1, 100, true), edges);
        r.change(change(39, 100, true), edges);
        r.change(change(5, 100, true), edges);
        r.change(change(5, 200, false), edges);
        assert_eq!(r.open().count(), 2);
        let open = r.take_open(IRQS);
        assert_eq!(
            open.ones(IRQS).map(ExcNum::index).collect::<Vec<_>>(),
            [17, 16 + 39]
        );
        assert!(r.is_empty() && r == Rises::default(), "every rise closed");
        assert!(
            !r.change(change(1, 5_000, false), edges),
            "the step took the rise"
        );
    }

    #[test]
    fn a_note_reads_as_a_line_change() {
        let at = Instant::from_ps(7);
        let note = |change| Note {
            line: 2,
            at,
            change,
        };
        let high = LineChange {
            n: ExcNum(18),
            at,
            high: true,
        };
        assert_eq!(LineChange::of(&note(NoteChange::Level(Level::High))), high);
        let low = LineChange {
            high: false,
            ..high
        };
        assert_eq!(LineChange::of(&note(NoteChange::Level(Level::Low))), low);
        assert_eq!(LineChange::of(&note(NoteChange::Occurrence)), low);
    }

    #[test]
    fn a_set_with_another_holds_both_and_counts_them() {
        let (mut a, mut b) = (ExceptionBits::default(), ExceptionBits::default());
        a.set(3, true);
        b.set(3, true);
        b.set(300, true);
        let both = a.with(&b);
        assert_eq!(
            both.ones(480).map(ExcNum::index).collect::<Vec<_>>(),
            [3, 300]
        );
        assert_eq!(both.count(), 2);
        let words: ExceptionBits =
            serde_json::from_str(&serde_json::to_string(&both).unwrap()).unwrap();
        assert_eq!(
            (words, words.count()),
            (both, 2),
            "a decoded set counts its bits"
        );
    }
}
