//! The register rules and the channel state changes software makes: `CxCR` (enable, user setting errors,
//! suspend, resume, reset), the fields read-only while `EN` = 1, the flags, the stubbed features.

use super::cfg::{CR_LOCKED, EN, IDLEF, RESET, SUSP, USEF};
use super::{Change, Channel, GpdmaWarning, Kind, Model};
use sim_periph::model::Effects;
use sim_periph::time::Timeline;
use sim_periph::{Instant, Ticks};

impl Model {
    /// The effects of a `CxCR` write to channel `x` that makes the word `new` (`old` before it): the locked fields
    /// (P1), `EN` = 0 ignored, then `RESET`, the enable or the suspension state (GPDMA-022-cr-locked-fields,
    /// GPDMA-024-interrupt-enable-writes, GPDMA-040-enable-start..GPDMA-043-invalid-config-usef,
    /// GPDMA-100-suspend-active..GPDMA-103-abort-active). The interrupt enables are stored before the enable is
    /// evaluated (GPDMA-024-interrupt-enable-writes).
    pub(super) fn control(&mut self, fx: &mut Effects, x: Channel, Change { old, new }: Change) {
        let was_enabled = old & EN != 0;
        let locked = if was_enabled { CR_LOCKED } else { 0 };
        let stored = Change {
            old,
            new: new & !RESET,
        };
        let mut cr = Self::lock(fx, locked, stored);
        if was_enabled {
            cr |= EN;
        }
        self.set_cr(x, cr);
        let reset = new & RESET != 0;
        if reset && (!was_enabled || self.channels[x].suspended) {
            self.reset_channel(x);
        } else {
            self.channels[x].reset_pending |= reset;
            if was_enabled {
                self.resume(x);
            } else if cr & EN != 0 {
                self.enable(fx, x);
            }
        }
        self.sync(x);
        self.plan(fx.instant());
    }

    /// `EN` written 1 to idle channel `x`: a valid configuration makes it active from the write instant (`IDLEF`
    /// = 0, GPDMA-040-enable-start), an invalid one sets USEF and leaves it idle (GPDMA-043-invalid-config-usef,
    /// GPDMA-044-invalid-config-rules).
    fn enable(&mut self, fx: &mut Effects, x: Channel) {
        let bndt = self.bndt(x);
        let valid = self.cfg(x).valid(bndt, self.sar(x), self.dar(x));
        if !valid {
            self.set_cr(x, self.cr(x) & !EN);
            self.set_flags(x, USEF);
            return;
        }
        if self.uses_stub(x) {
            fx.warn(GpdmaWarning::StubFeatureUsed);
        }
        let channel = &mut *self.channels[x];
        channel.fifo.clear();
        channel.bndt0 = bndt;
        channel.suspended = false;
        channel.reset_pending = false;
        self.clear_flags(x, IDLEF);
        self.cover_channels();
    }

    /// `SUSP` written 0 to suspended channel `x`: active again from the write instant (`IDLEF` = 0), offering its
    /// next access from the next slot (GPDMA-101-resume-suspended). A suspension still to take effect is simply
    /// not made.
    fn resume(&mut self, x: Channel) {
        if self.cr(x) & SUSP == 0 && self.channels[x].suspended {
            self.channels[x].suspended = false;
            self.clear_flags(x, IDLEF);
        }
    }

    /// The channel reset of an idle or suspended channel `x`: `EN` and `SUSP` cleared, FIFO and internal state
    /// dropped, `IDLEF` set; flags, enables and the other registers stay (GPDMA-102-abort-reset) [RM0456 r7
    /// §17.4.4 p.696].
    pub(super) fn reset_channel(&mut self, x: Channel) {
        self.set_cr(x, self.cr(x) & !(EN | SUSP));
        let channel = &mut *self.channels[x];
        channel.fifo.clear();
        channel.suspended = false;
        channel.reset_pending = false;
        self.set_flags(x, IDLEF);
        self.cover_channels();
    }

    /// Whether channel `x`'s enabled configuration uses a stubbed feature (GPDMA-117-stub-feature-use): besides
    /// those of `CxTR1`/`CxTR2` ([`super::cfg::Cfg::stubbed`]) a linked list (`CxLLR` ≠ 0,
    /// GPDMA-110-linked-list-mode), 2D addressing and repetitions on channels 12..15
    /// (GPDMA-111-channels-12-15-2d). `LAP` routes no access while no linked list is loaded
    /// (GPDMA-086-link-transfer-port).
    fn uses_stub(&self, x: Channel) -> bool {
        let two_d = matches!(Kind::of(x), Kind::TwoD(n) if self.two_d_set(n));
        self.cfg(x).stubbed() || self.llr(x) != 0 || two_d
    }

    /// The value a register with the fields `locked` read-only takes after a write that makes it `new` (`old`
    /// before): a write that would change a locked field keeps it and is reported (P1;
    /// GPDMA-014-privcfgr-storage, GPDMA-022-cr-locked-fields, GPDMA-023-config-locked-while-enabled).
    pub(super) fn lock(fx: &mut Effects, locked: u32, Change { old, new }: Change) -> u32 {
        if (old ^ new) & locked == 0 {
            return new;
        }
        fx.warn(GpdmaWarning::LockedFieldWrite);
        new & !locked | old & locked
    }

    /// After an action at `now`: asks for a slot at the next cycle of `clock` if none is due and some channel will
    /// need one (timing item 1b), and sets the slot action to the first due slot whose access may not be deferred
    /// ([`Model::horizon`]), unless it is set there already.
    pub(super) fn plan(&mut self, now: Instant) {
        if self.next.is_none() && self.needs_slots() {
            let next = self.clock.value_at(now).saturating_add(1);
            *self.next = Some(Ticks::new(next));
        }
        let at = self.next.and_then(|n| self.horizon(n, now));
        if at != *self.slot_at {
            *self.slot_at = at;
        }
    }

    /// Channel `x` is enabled (`EN` = 1; active or suspended).
    pub(super) fn enabled(&self, x: Channel) -> bool {
        self.cr(x) & EN != 0
    }
}
