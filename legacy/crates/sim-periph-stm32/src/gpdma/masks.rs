//! The channel sets a slot works from: which channels are enabled, offer an access or wait for a suspension to
//! take effect, and the arbiter's priority classes, as bit sets (bit x = channel x).
//!
//! The sets are a cache of what [`Model::offer`], [`Model::suspension_pending`] and `PRIO` say per channel, so
//! that a slot looks at the channels that matter instead of asking all 16 ([`Model::offering`] and
//! [`Model::needs_slots`] are mask tests, the arbiter works on the sets). Every channel's bits are brought up to
//! date by [`Model::sync`] after anything that changes what its three answers derive from: a `CxCR` write
//! (enable, suspend, resume, reset, `PRIO`; `control`), the channel's own slot (its access moves the FIFO, `BNDT`
//! and the state; a suspension takes effect) and a change of a request line the model takes (for the enabled
//! channels). The other registers a channel's offer depends on (`CxTR1`, `CxTR2`, `CxBR1`) are read-only while
//! `EN` = 1 and a disabled channel offers nothing, so only their value at the enable matters (`control`). The sets
//! are a cell of the kept engine (snapshot state, until phase 5), so a restored model has them as saved.

use super::arbiter::Priorities;
use super::cfg::prio;
use super::{Channel, Model, port};
use serde::{Deserialize, Serialize};
use sim_periph::Instant;

/// The channel sets (a cache, see the module).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Masks {
    /// `EN` = 1: active or suspended.
    pub(super) enabled: u16,
    /// The channels that offer an access at the next slot ([`Model::offer`] without a slot instant).
    pub(super) offering: u16,
    /// The channels whose suspension has not taken effect ([`Model::suspension_pending`]).
    pub(super) suspending: u16,
    /// The channels' `PRIO`.
    pub(super) priorities: Priorities,
}

/// The sets of GPDMA1 after power-on and after a reset: no channel enabled, every `PRIO` = 00.
impl Default for Masks {
    fn default() -> Self {
        Self {
            enabled: 0,
            offering: 0,
            suspending: 0,
            priorities: Priorities::new(),
        }
    }
}

/// The bit of channel `x` in a channel set.
pub(super) const fn bit(x: Channel) -> u16 {
    1 << x.number()
}

/// The channels in `mask`, lowest first.
pub(super) fn members(mut mask: u16) -> impl Iterator<Item = Channel> {
    std::iter::from_fn(move || {
        (mask != 0).then(|| {
            let x = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            port(x)
        })
    })
}

impl Model {
    /// Brings channel `x`'s bits in [`Masks`] up to date with its registers and state.
    pub(super) fn sync(&mut self, x: Channel) {
        let enabled = self.enabled(x);
        let offering = self.offer(x, None).is_some();
        let suspending = self.suspension_pending(x);
        let prio = prio(self.cr(x));
        let masks = &mut *self.masks;
        let set = |mask: &mut u16, on: bool| *mask = *mask & !bit(x) | u16::from(on) << x.number();
        set(&mut masks.enabled, enabled);
        set(&mut masks.offering, offering);
        set(&mut masks.suspending, suspending);
        masks.priorities.set(x, prio);
    }

    /// The channels that offer an access at the slot `now` (GPDMA-072-request-presence): the cached set, unless a
    /// request line changed at `now` or later, taken or still noted (the slot sees the value before the change,
    /// [`Model::present`]), or a change is still noted (a catch-up before the model takes it: the set holds the
    /// offers before it), when the enabled channels are asked.
    pub(super) fn offering(&self, now: Instant) -> u16 {
        if now > self.latest_change() && !self.req.is_noted() {
            return self.masks.offering;
        }
        members(self.masks.enabled)
            .filter(|&x| self.offer(x, Some(now)).is_some())
            .fold(0, |m, x| m | bit(x))
    }

    /// Some channel will need a slot (an access to offer or a suspension to complete).
    pub(super) fn needs_slots(&self) -> bool {
        self.masks.offering | self.masks.suspending != 0
    }
}
