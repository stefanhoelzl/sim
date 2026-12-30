//! The interrupts, the exception numbers from 16 on, in the core's state (specs/architecture/interrupts.md, "The
//! interrupts and their counts"): a bit per interrupt for pending, enable, active, and its line's level, their
//! priorities, and the core's count of them; and the rule by which a line pends its interrupt [DDI0553 rB.z §B12.2
//! p.294, RGYCN]. The NVIC's registers (the crate's `scs` module) and the exception model (`exceptions`) are views of
//! them.
//!
//! ```text
//!  Translate::input ──► the line's level ──► pend rule ──┐
//!                                                        ▼
//!  a register's write ──────────────────► pending, enable, active per interrupt
//!                                                        │
//!                                                        ▼
//!                            their counts, in the state's words `pending` and `active`
//! ```
//!
//! The high half of the state's word `pending` is the count of the interrupts that are pending and enabled, and the
//! high half of `active` the count of the active ones, so that one test of each word says that nothing can be due, and
//! that nothing is active. In Rust only [`Armv8mState::change`] writes a bit, with its counts; in the generated code
//! only the entry and the return of an interrupt (`translate::interrupt`), which `field!` leaves the only ones that
//! name the bits (the invariant `interrupt-counts`).

use sim::Moved;

use crate::state::Armv8mState;

/// The words of a bit per interrupt, for the architecture's most, 496 [DDI0553 rB.z §B12.1 p.293].
const WORDS: usize = 16;

/// The exception number of interrupt 0 [DDI0553 rB.z §B3.9 p.80].
pub(crate) const FIRST: u32 = 16;

/// One interrupt in a count, the high half of the state's `pending` or `active`.
pub(crate) const ONE: u32 = 1 << 16;

seam_or_crate! {
/// The interrupts of the core, each by its number, 0 for exception 16: in word `n` of the words of a bit, bit `m` is
/// interrupt 32n + m's, as in the NVIC's registers [DDI0553 rB.z §D1.2.186 p.1770]. The bits and the priorities past
/// the core's count are 0 [§B12.2 p.294, RSGCR].
///
/// Its fields are private: see the module's text (the invariant `interrupt-counts`).
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Interrupts {
    pending: [u32; WORDS],
    enabled: [u32; WORDS],
    active: [u32; WORDS],
    /// The level of each line as the core last took it, 1 for high.
    high: [u32; WORDS],
    /// `NVIC_IPR0` to `NVIC_IPR123`: interrupt `n`'s priority in byte `n` [DDI0553 rB.z §D1.2.185 p.1769].
    priorities: [u32; 124],
    /// How many the core has: its configuration, which `Armv8m::reset` writes; 0 before it.
    count: u32,
}
}

/// The count, the numbers of the interrupts whose bit is set, and the words of the priorities, each where one isn't 0:
/// not every word, since a test formats the state for each run that it compares.
#[cfg(feature = "testing")]
impl core::fmt::Debug for Interrupts {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut shown = f.debug_struct("Interrupts");
        shown.field("count", &self.count);
        let bits = [
            ("pending", self.pending),
            ("enabled", self.enabled),
            ("active", self.active),
            ("high", self.high),
        ];
        for (name, words) in bits.iter().filter(|(_, words)| *words != [0; WORDS]) {
            let numbers = (0..32 * WORDS).filter(|n| words[n / 32] & 1 << (n % 32) != 0);
            shown.field(name, &numbers.collect::<Vec<_>>());
        }
        if self.priorities != [0; 124] {
            let words = self.priorities.iter().enumerate();
            let set = words.filter(|&(_, &word)| word != 0);
            shown.field("priorities", &set.collect::<Vec<_>>());
        }
        shown.finish()
    }
}

/// None: no core's interrupts before a reset.
#[cfg(feature = "testing")]
impl Default for Interrupts {
    fn default() -> Self {
        Self::new(0)
    }
}

impl Interrupts {
    /// The `count` interrupts of a core after a reset: none pending, enabled, or active, every line low, and every
    /// priority 0.
    pub(crate) const fn new(count: u16) -> Self {
        Self {
            pending: [0; WORDS],
            enabled: [0; WORDS],
            active: [0; WORDS],
            high: [0; WORDS],
            priorities: [0; 124],
            count: count as u32,
        }
    }

    /// The offsets in [`Armv8mState`] of the pending, the active, and the lines' bits: the generated code's, which only
    /// `translate::interrupt` reads (the invariant `interrupt-counts`).
    pub(crate) const PENDING_AT: usize = core::mem::offset_of!(Armv8mState, interrupts.pending);
    pub(crate) const ACTIVE_AT: usize = core::mem::offset_of!(Armv8mState, interrupts.active);
    pub(crate) const HIGH_AT: usize = core::mem::offset_of!(Armv8mState, interrupts.high);

    seam_or_crate! {
    /// How many interrupts the core has.
    #[must_use]
    const fn count(&self) -> u32 {
        self.count
    }
    }

    seam_or_crate! {
    /// Word `n` of the pending bits.
    #[must_use]
    const fn pending(&self, n: u32) -> u32 {
        self.pending[n as usize]
    }
    }

    seam_or_crate! {
    /// Word `n` of the enable bits.
    #[must_use]
    const fn enabled(&self, n: u32) -> u32 {
        self.enabled[n as usize]
    }
    }

    #[cfg(feature = "testing")]
    /// Word `n` of the active bits.
    #[must_use]
    pub const fn active(&self, n: u32) -> u32 {
        self.active[n as usize]
    }

    #[cfg(feature = "testing")]
    /// Word `n` of the lines' levels, 1 for high.
    #[must_use]
    pub const fn high(&self, n: u32) -> u32 {
        self.high[n as usize]
    }

    seam_or_crate! {
    /// Word `n` of the priorities, `NVIC_IPRn`'s.
    #[must_use]
    const fn priorities(&self, n: u32) -> u32 {
        self.priorities[n as usize]
    }
    }

    /// Names to `each` the exception numbers of the interrupts whose bits are set in the words that `word` gives, of
    /// those that hold an interrupt of the core.
    #[inline(never)]
    fn each(&self, word: impl Fn(&Self, u32) -> u32, each: &mut impl FnMut(u32)) {
        for n in 0..self.count.div_ceil(32) {
            // #[gamma::skip(call_result.default, reason = "it returns nothing")]
            each_bit(word(self, n), |bit| each(FIRST + 32 * n + bit));
        }
    }

    /// Whether an interrupt pends, enabled or not.
    pub(crate) fn any_pending(&self) -> bool {
        self.pending.iter().any(|&word| word != 0)
    }

    /// The bits of word `n` that are interrupts of the core.
    const fn implemented(&self, n: u32) -> u32 {
        low_bits(self.count.saturating_sub(32 * n))
    }

    /// The interrupts of word `n` that their lines pend whatever else happens: high while not active [DDI0553 rB.z
    /// §B12.2 p.294, RGYCN].
    const fn held(&self, n: u32) -> u32 {
        self.high[n as usize] & !self.active[n as usize]
    }

    /// The interrupts of word `n` that are pending and enabled, which the state's word `pending` counts.
    const fn counted_pending(&self, n: u32) -> u32 {
        self.pending[n as usize] & self.enabled[n as usize]
    }

    /// Word `n`'s part of the counts: the interrupts that are pending and enabled, and the active ones.
    const fn counts(&self, n: u32) -> (u32, u32) {
        let due = self.counted_pending(n);
        (
            due.count_ones() * ONE,
            self.active[n as usize].count_ones() * ONE,
        )
    }
}

/// The word and the bit of interrupt `n`.
const fn place(n: u32) -> (u32, u32) {
    (n / 32, 1 << (n % 32))
}

/// The `count` lowest bits of a word, all of them from 32 on.
const fn low_bits(count: u32) -> u32 {
    if count < 32 {
        (1 << count) - 1
    } else {
        u32::MAX
    }
}

impl Armv8mState {
    /// Changes the bits of word `n` of the interrupts by `change`, and the counts with them: Rust's one writer of the
    /// bits (the invariant `interrupt-counts`).
    fn change(&mut self, n: u32, change: impl FnOnce(&mut Interrupts)) {
        let (due, active) = self.interrupts.counts(n);
        change(&mut self.interrupts);
        let after = self.interrupts.counts(n);
        self.pending = self.pending - due + after.0;
        self.active = self.active - active + after.1;
    }

    seam_or_crate! {
    /// Enables the core's interrupts of word `n` that `ones` names.
    fn enable_interrupts(&mut self, n: u32, ones: u32) {
        let ones = ones & self.interrupts.implemented(n);
        self.change(n, |i| i.enabled[n as usize] |= ones);
    }
    }

    seam_or_crate! {
    /// Disables the interrupts of word `n` that `ones` names.
    fn disable_interrupts(&mut self, n: u32, ones: u32) {
        self.change(n, |i| i.enabled[n as usize] &= !ones);
    }
    }

    seam_or_crate! {
    /// Pends the core's interrupts of word `n` that `ones` names.
    fn pend_interrupts(&mut self, n: u32, ones: u32) {
        let ones = ones & self.interrupts.implemented(n);
        self.change(n, |i| i.pending[n as usize] |= ones);
    }
    }

    seam_or_crate! {
    /// Clears the pending bits of word `n` that `ones` names, but of an interrupt whose line is high and that isn't
    /// active [PM0264 r8 §4.2.10.1 p.182].
    fn clear_pending_interrupts(&mut self, n: u32, ones: u32) {
        let ones = ones & !self.interrupts.held(n);
        self.change(n, |i| i.pending[n as usize] &= !ones);
    }
    }

    seam_or_crate! {
    /// Makes the interrupts of word `n` that `ones` names active and no longer pending, as an entry does
    /// (`ActivateException` [DDI0553 rB.z §E2.1.16 p.1932-1933]).
    fn activate_interrupts(&mut self, n: u32, ones: u32) {
        self.change(n, |i| {
            i.pending[n as usize] &= !ones;
            i.active[n as usize] |= ones;
        });
    }
    }

    seam_or_crate! {
    /// Writes the bits `lanes` of `value` into word `n` of the priorities: the implemented bits of the core's
    /// interrupts [DDI0553 rB.z §D1.2.185 p.1769].
    fn set_priorities(&mut self, n: u32, value: u32, lanes: u32) {
        let kept = low_bits(8 * self.interrupts.count.saturating_sub(4 * n)) & self.priority_mask;
        let word = &mut self.interrupts.priorities[n as usize];
        *word = (*word & !lanes | value & lanes) & kept;
    }
    }

    /// The line of interrupt `n` moved [DDI0553 rB.z §B12.2 p.294, RGYCN]: its level goes into the state, and a rise
    /// pends the interrupt, active or not, enabled or not (IBLWR), also where the line fell again since; a fall alone
    /// pends nothing. The rule's other places are the return ([`Self::sample_line`]) and a write of `NVIC_ICPRn`
    /// ([`Self::clear_pending_interrupts`]): after each an interrupt whose line is high and that isn't active is
    /// pending. A line of an interrupt that the core doesn't have reaches nothing.
    pub(crate) fn line_moved(&mut self, n: u32, moved: Moved) {
        if n >= self.interrupts.count {
            return;
        }
        let (word, bit) = place(n);
        self.interrupts.high[word as usize] &= !bit;
        if moved == Moved::Rose {
            self.interrupts.high[word as usize] |= bit;
        }
        if moved != Moved::Fell {
            self.pend_interrupts(word, bit);
        }
    }

    /// The return's sample of the line of the interrupt with the exception number `exception`, which it leaves [PM0264
    /// r8 §4.2.10.1 p.182]: high, it pends the interrupt again, where that isn't active any more [DDI0553 rB.z §B12.2
    /// p.294, RGYCN]. A second sample gives the same. A system exception has no line.
    pub(crate) fn sample_line(&mut self, exception: u32) {
        if let Some(n) = exception.checked_sub(FIRST) {
            let (word, bit) = place(n);
            let high = self.interrupts.held(word) & bit;
            self.pend_interrupts(word, high);
        }
    }

    /// Makes the exception with number `n` active and no longer pending (`ActivateException` [DDI0553 rB.z §E2.1.16
    /// p.1932-1933]).
    pub(crate) fn activate(&mut self, n: u32) {
        if let Some(interrupt) = n.checked_sub(FIRST) {
            let (word, bit) = place(interrupt);
            self.activate_interrupts(word, bit);
        } else {
            self.pending &= !(1 << n);
            self.active |= 1 << n;
        }
    }

    /// Names to `each` the exceptions that pend and are enabled [DDI0553 rB.z §E2.1.118 p.1970], by their numbers: the
    /// system exceptions' bits, and the interrupts' where their count isn't 0. A disabled fault pends where a fault of
    /// the lazy save left it so (`TakePreserveFPException` [§E2.1.401 p.2080 line 67]).
    #[inline]
    pub(crate) fn each_takeable(&self, mut each: impl FnMut(u32)) {
        // #[gamma::skip(call_result.default, reason = "it returns nothing; and bit 0 of the word is no exception's")]
        // #[gamma::skip(literal.int_increment, reason = "it returns nothing; and bit 0 of the word is no exception's")]
        each_bit(self.enabled_pending(), &mut each);
        // #[gamma::skip(cond.always_true, reason = "a shortcut: with a count of 0 the words hold no bit")]
        if self.pending >= ONE {
            self.interrupts.each(Interrupts::counted_pending, &mut each);
        }
    }

    /// The system exceptions of the state's word `pending` but `MemManage`, `BusFault`, and `UsageFault`, 4 to 6, whose
    /// enable, bit 16 to 18 of SHCSR, is 0.
    #[inline]
    const fn enabled_pending(&self) -> u32 {
        const FAULTS: u32 = 0b111_0000;
        self.pending & (ONE - 1) & (self.shcsr >> 12 | !FAULTS)
    }

    /// Names to `each` the active exceptions, as [`Self::each_takeable`].
    #[inline]
    pub(crate) fn each_active(&self, mut each: impl FnMut(u32)) {
        // #[gamma::skip(call_result.default, reason = "it returns nothing; and bit 0 of the word is no exception's")]
        // #[gamma::skip(literal.int_increment, reason = "it returns nothing; and bit 0 of the word is no exception's")]
        each_bit(self.active & (ONE - 1), &mut each);
        // #[gamma::skip(cond.always_true, reason = "a shortcut: with a count of 0 the words hold no bit")]
        if self.active >= ONE {
            self.interrupts.each(|i, n| i.active[n as usize], &mut each);
        }
    }
}

/// Names to `each` the places of the bits set in `word`, the lowest first.
#[inline]
fn each_bit(mut word: u32, mut each: impl FnMut(u32)) {
    while word != 0 {
        each(word.trailing_zeros());
        word &= word - 1;
    }
}

#[cfg(test)]
mod tests {
    use super::{Interrupts, ONE};
    use crate::Armv8mState;

    /// `ActivateException` makes an exception active and no longer pending [DDI0553 rB.z §E2.1.16 p.1932-1933], a
    /// system exception by its bit, an interrupt by its bits and both counts. The model calls it in a lockup alone,
    /// whose original exception is `HardFault`: no derived fault locks up in the entry of an interrupt, whose priority
    /// `HardFault`'s beats.
    #[test]
    fn an_exception_becomes_active_and_no_longer_pending() {
        let mut state = Armv8mState {
            interrupts: Interrupts::new(126),
            pending: 1 << 3,
            ..Armv8mState::ZERO
        };
        state.enable_interrupts(1, 1 << 2);
        state.pend_interrupts(1, 1 << 2);
        assert_eq!((state.pending, state.active), (ONE | 1 << 3, 0));
        state.activate(16 + 34);
        assert_eq!((state.pending, state.active), (1 << 3, ONE));
        let i = &state.interrupts;
        assert_eq!((i.pending(1), i.active[1]), (0, 1 << 2));
        state.activate(3);
        assert_eq!((state.pending, state.active), (0, ONE | 1 << 3));
    }
}
