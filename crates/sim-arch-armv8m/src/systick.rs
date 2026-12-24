//! `SysTick` without the Security Extension [DDI0553 rB.z §B11.1 p.290-291], a part of the core's state: a 24-bit count
//! of the processor clock, the core's cycles, that falls by one each cycle, reloads, and pends exception 15. Its
//! registers are the crate's `scs` module's, and the engine tells it the cycles of each run (`Translate::spent`).
//!
//! ```text
//!  the run's cycle   since                                       since + c: the wrap, Translate::event
//!  the count           c    c - 1   ...                      1   0   the reload   ...
//!                                                                │
//!                                                                ▼
//!                                       Translate::spent: COUNTFLAG, exception 15 pending with TICKINT
//! ```
//!
//! The state holds the count at one cycle of the run, `since`, and nothing is written per cycle or per instruction: a
//! read takes the cycles since then off the count. The wrap is the cycle that takes the count from 1 to 0. A count of 0
//! holds the reload from the next cycle on [§B11.1 p.290, IVHDT], so from a count of 0 the wrap is the reload plus one
//! cycles on: after a wrap, after a write of `SYST_CVR`, and at the first enable alike; with a reload of 0 there is
//! none [§B11.1 p.290, RTLGK].
//!
//! Only [`SysTick::spent`] wraps the count: the engine ends a run at the wrap (`wrap-bounds-runs`), so no instruction
//! of the run starts at or after it.

/// `SYST_CSR`'s bits [DDI0553 rB.z §D1.2.241 p.1855].
const ENABLE: u32 = 1;
const TICKINT: u32 = 1 << 1;
const CLKSOURCE: u32 = 1 << 2;
const COUNTFLAG: u32 = 1 << 16;

/// The bits of `SYST_RVR` and `SYST_CVR` [§D1.2.243 p.1859, §D1.2.242 p.1858].
const COUNT: u32 = 0x00FF_FFFF;

seam_or_crate! {
/// `SysTick`'s registers, its count relative to the run.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "testing", derive(Default))]
struct SysTick {
    /// The run's cycle at which the count was `count`: 0 at a run's start and while ENABLE is 0. 64 bits, since a store
    /// may start the count at any cycle of a run.
    since: u64,
    /// ENABLE, TICKINT, and COUNTFLAG, at their bits of `SYST_CSR`; no other.
    control: u32,
    /// `SYST_RVR`, 24 bits.
    reload: u32,
    /// The count at `since`.
    count: u32,
}
}

impl SysTick {
    /// Off, everything 0: the simulator's choice after a reset, where the reload and the count are UNKNOWN [DDI0553
    /// rB.z §D1.2.243 p.1859, §D1.2.242 p.1858].
    pub(crate) const OFF: Self = Self {
        since: 0,
        control: 0,
        reload: 0,
        count: 0,
    };

    /// The run's cycle of the next wrap; `None` where the count is off, or stands at 0 with a reload of 0.
    #[inline]
    pub(crate) fn event(&self) -> Option<u64> {
        if self.control & ENABLE == 0 {
            // #[gamma::skip(return_value.default, reason = "None is the default")]
            return None;
        }
        let from = match (self.count, self.reload) {
            // #[gamma::skip(return_value.default, reason = "None is the default")]
            (0, 0) => return None,
            (0, reload) => reload + 1,
            (count, _) => count,
        };
        Some(self.since + u64::from(from))
    }

    /// The count at the run's cycle `at`, not before `since` and before the wrap: `SYST_CVR` as a load that starts
    /// there reads it.
    pub(crate) fn count_at(&self, at: u64) -> u32 {
        match self.event() {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "the cycles to the wrap, at most the reload of 24 bits plus one"
            )]
            Some(wrap) if at != self.since => (wrap - at) as u32,
            _ => self.count,
        }
    }

    /// The run ended after `cycles`, and the next one counts from there; whether exception 15 pends. A count that is
    /// off writes nothing. Several wraps inside the run's last instruction are one.
    #[inline]
    pub(crate) fn spent(&mut self, cycles: u64) -> bool {
        // #[gamma::skip(bitwise.and_to_or, reason = "a shortcut: a count that is off has no wrap, and is written as it was")]
        // #[gamma::skip(logical.and_remove_left, reason = "a shortcut: a count that is off has no wrap, and is written as it was")]
        self.control & ENABLE != 0 && self.counted(cycles)
    }

    /// As [`Self::spent`], of a count that is on.
    fn counted(&mut self, cycles: u64) -> bool {
        let wrap = self.event().filter(|&wrap| wrap <= cycles);
        self.count = match wrap {
            None => self.count_at(cycles),
            Some(wrap) => {
                // The cycles after the last wrap, of a period of the reload plus one; a reload of 0 leaves a count of
                // 0.
                let period = u64::from(self.reload) + 1;
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "less than the period, at most 2^24"
                )]
                let past = ((cycles - wrap) % period) as u32;
                if past == 0 { 0 } else { self.reload + 1 - past }
            }
        };
        self.since = 0;
        if wrap.is_some() {
            self.control |= COUNTFLAG;
        }
        wrap.is_some() && self.control & TICKINT != 0
    }

    /// `SYST_CSR` as a load reads it, which clears COUNTFLAG [DDI0553 rB.z §D1.2.241 p.1855]. CLKSOURCE is 1, the
    /// processor clock, since the core has no reference clock.
    pub(crate) const fn read_control(&mut self) -> u32 {
        let read = self.control | CLKSOURCE;
        self.control &= !COUNTFLAG;
        read
    }

    /// `SYST_RVR`.
    pub(crate) const fn reload(&self) -> u32 {
        self.reload
    }

    /// The lanes `lanes` of `word` written to `SYST_CSR` at the run's cycle `at`: ENABLE and TICKINT. A count that
    /// stops keeps its value, and one that starts goes on from it [§B11.1 p.290, IVHDT]. Whether the wrap moved.
    pub(crate) fn write_control(&mut self, (word, lanes): (u32, u32), at: u64) -> bool {
        let written = lanes & (ENABLE | TICKINT);
        self.change(at, |s| {
            s.control = s.control & !written | word & written;
        })
    }

    /// The lanes `lanes` of `word` written to `SYST_RVR` at `at`: the reload from the next wrap on.
    /// Whether the wrap moved.
    pub(crate) fn write_reload(&mut self, (word, lanes): (u32, u32), at: u64) -> bool {
        let written = lanes & COUNT;
        self.change(at, |s| {
            s.reload = s.reload & !written | word & written;
        })
    }

    /// A write of `SYST_CVR` at `at`: the count and COUNTFLAG are 0, whatever the value [§B11.1 p.290, RTTFT], and
    /// whatever the width, as on the board. Whether the wrap moved.
    pub(crate) fn clear(&mut self, at: u64) -> bool {
        self.change(at, |s| {
            s.count = 0;
            s.control &= !COUNTFLAG;
        })
    }

    /// The change `change` at the run's cycle `at`, to which it first brings the count; whether it moved the wrap.
    fn change(&mut self, at: u64, change: impl FnOnce(&mut Self)) -> bool {
        let wrap = self.event();
        self.count = self.count_at(at);
        change(self);
        self.since = if self.control & ENABLE == 0 {
            // #[gamma::skip(literal.int_increment, reason = "no read takes `since` while ENABLE is 0, and the store that sets it writes it")]
            0
        } else {
            at
        };
        self.event() != wrap
    }
}
