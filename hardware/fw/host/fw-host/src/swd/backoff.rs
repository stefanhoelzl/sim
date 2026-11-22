//! The idle cycles of the WAIT handling: d, a count of idle cycles that carries over from batch to batch.
//!
//! Each WAIT doubles d, from 0 to 32, up to its limit; after 64 transfer packets without a WAIT, d halves, down to
//! its floor: 0 until the first WAIT of the session, 32 from then on. Its limit is the smaller of two: the setting
//! `max_wait_idle`, and the clock limit, the longest idle packet whose PIO cycles fit a batch's time with one write
//! packet and its trailing idle packet; a limit below 32 also caps the floor. While d is above 0, the driver clocks an
//! idle packet of d cycles before each resubmitted packet, before each AP access that follows another AP access, and
//! before each DP write or read of `RDBUFF` that follows an AP access.
//!
//! ```text
//!  WAIT:            d = min(max(2d, 32), limit), floor = 32
//!  64 clean:        d = min(max(d / 2, floor), limit)
//!  set_clock:       d = min(max(d, floor), limit)
//! ```

use super::SwdError;
use super::packet::{Idle, LONGEST_IDLE};

/// d after the first WAIT, and its floor from then on.
const FIRST: u32 = 32;
/// The transfer packets without a WAIT after which d halves.
const CLEAN: usize = 64;

/// The idle packet of the setting `max_wait_idle`: none for 0, else one of that many cycles, 1 to 2^27.
///
/// # Errors
///
/// [`SwdError::WaitIdle`] above 2^27.
pub(super) fn setting(max_wait_idle: u32) -> Result<Option<Idle>, SwdError> {
    match max_wait_idle {
        0..=LONGEST_IDLE => Ok(Idle::within(max_wait_idle)),
        _ => Err(SwdError::WaitIdle(max_wait_idle)),
    }
}

/// d and its limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Backoff {
    /// d, in idle cycles: 0, or at most the limit.
    d: u32,
    /// The transfer packets without a WAIT since d last halved or doubled.
    clean: usize,
    /// The least d before the limit: 0 until the first WAIT of the session, 32 from then on.
    floor: u32,
    /// The limit of the setting, `None` for no idle cycles.
    setting: Option<Idle>,
    /// The clock limit.
    clock: Idle,
}

impl Backoff {
    /// d at 0 with its limits.
    pub(super) const fn new(setting: Option<Idle>, clock: Idle) -> Self {
        Self {
            d: 0,
            clean: 0,
            floor: 0,
            setting,
            clock,
        }
    }

    /// The smaller of the two limits; `None` where the setting allows no idle packet.
    fn limit(self) -> Option<Idle> {
        self.setting.map(|setting| setting.min(self.clock))
    }

    /// d, raised to the floor and capped at the limit.
    fn capped(self, d: u32) -> u32 {
        self.limit()
            .map_or(0, |limit| d.max(self.floor).min(limit.cycles()))
    }

    /// The idle packet for d, `None` while d is 0.
    pub(super) fn idle(self) -> Option<Idle> {
        Idle::within(self.d)
    }

    /// After a WAIT: d doubles, and the floor becomes 32.
    pub(super) fn waited(&mut self) {
        self.clean = 0;
        self.floor = FIRST;
        self.d = self.capped(2 * self.d);
    }

    /// After `transfers` transfer packets ran without a WAIT: d halves for every 64 in a row.
    pub(super) fn ran(&mut self, transfers: usize) {
        self.clean = self.clean.saturating_add(transfers);
        let halvings = self.clean / CLEAN;
        self.clean %= CLEAN;
        if halvings > 0 {
            let d = self
                .d
                .checked_shr(u32::try_from(halvings).unwrap_or(u32::MAX))
                .unwrap_or(0);
            self.d = self.capped(d);
        }
    }

    /// At a new clock with the clock limit `clock`: d within the floor and the new limit.
    pub(super) fn set_clock(&mut self, clock: Idle) {
        self.clock = clock;
        self.d = self.capped(self.d);
    }
}

#[cfg(test)]
mod tests;
