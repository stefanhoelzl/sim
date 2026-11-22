//! Fixture of the PWR L3 tests (crates/sim-periph-stm32/spec/pwr/spec.md, crates/sim-periph-stm32/spec/pwr/tests.md):
//! a fresh model at t = 0 in a `Harness`, its bus clock at 4 MHz (`hc` = 250 ns), privileged word accesses unless
//! stated, the `dbp` output read as (instant, level) changes after power-on.

use sim_machine::Harness;
use sim_periph::access::{NeutralAttrs, Request};
use sim_periph::{
    Clock, Freq, InputHandle, Instant, Level, OutputHandle, Reset, SimDuration, Warning,
};
use sim_periph_stm32::pwr::Pwr;

/// `PWR_CR1` [RM0456 r7 Table 111 p.479] (outside the boot scope: Default-Stub storage, PWR-031-other-svd-registers).
pub(crate) const CR1: u32 = 0x00;
/// `PWR_CR3` [§10.10.3 p.449].
pub(crate) const CR3: u32 = 0x08;
/// `PWR_VOSR` [§10.10.4 p.449].
pub(crate) const VOSR: u32 = 0x0C;
/// `PWR_SVMCR` [§10.10.5 p.451].
pub(crate) const SVMCR: u32 = 0x10;
/// `PWR_BDCR1` (Default-Stub storage, PWR-031-other-svd-registers).
pub(crate) const BDCR1: u32 = 0x20;
/// `PWR_DBPR` [§10.10.11 p.458].
pub(crate) const DBPR: u32 = 0x28;
/// `PWR_UCPDR` [§10.10.12 p.458].
pub(crate) const UCPDR: u32 = 0x2C;
/// `PWR_SR` (Default-Stub storage, PWR-031-other-svd-registers).
pub(crate) const SR: u32 = 0x38;
/// `PWR_SVMSR` [§10.10.16 p.462].
pub(crate) const SVMSR: u32 = 0x3C;
/// `PWR_PUCRA` (Default-Stub storage, PWR-031-other-svd-registers).
pub(crate) const PUCRA: u32 = 0x50;
/// `PWR_PDCRI`, the last register of the SVD list (Default-Stub storage, PWR-031-other-svd-registers).
pub(crate) const PDCRI: u32 = 0x94;

/// `CR3` bits [§10.10.3 p.449].
pub(crate) const REGSEL: u32 = 1 << 1;
pub(crate) const FSTEN: u32 = 1 << 2;

/// `VOSR` bits [§10.10.4 pp.449-451].
pub(crate) const BOOSTRDY: u32 = 1 << 14;
pub(crate) const VOSRDY: u32 = 1 << 15;
pub(crate) const VOS: u32 = 0b11 << 16;
pub(crate) const BOOSTEN: u32 = 1 << 18;
/// `VOS` codes: range 4 = 00 .. range 1 = 11.
pub(crate) const fn vos(code: u32) -> u32 {
    code << 16
}

/// `SVMSR` bits [§10.10.16 pp.462-463].
pub(crate) const REGS: u32 = 1 << 1;
pub(crate) const ACTVOSRDY: u32 = 1 << 15;
pub(crate) const ACTVOS: u32 = 0b11 << 16;

/// `DBPR.DBP` [§10.10.11 p.458].
pub(crate) const DBP: u32 = 1;

/// One cycle of the PWR bus clock (4 MHz) in picoseconds.
pub(crate) const HC_PS: u64 = 250_000;
/// One microsecond in picoseconds.
pub(crate) const US_PS: u64 = 1_000_000;

/// The PWR under test and the requirement the test checks (named in every failure message).
pub(crate) struct Fx {
    pub(crate) h: Harness,
    bus_clock: InputHandle<Pwr, Clock>,
    reset: InputHandle<Pwr, Reset>,
    dbp: OutputHandle<Pwr, Level>,
    id: &'static str,
}

impl Fx {
    /// A fresh model at t = 0 with its bus clock at 4 MHz; `id` names the requirement(s) of the test.
    #[must_use]
    pub(crate) fn new(id: &'static str) -> Self {
        let pwr = Pwr::default();
        let (bus_clock, reset, dbp) = (pwr.bus_clock(), pwr.reset(), pwr.dbp());
        let Ok(mut h) = Harness::of(pwr) else {
            panic!("{id}: the harness builds")
        };
        let Ok(mhz4) = Freq::hz(4_000_000) else {
            panic!("4 MHz is a valid frequency")
        };
        h.clock(&bus_clock, mhz4);
        Self {
            h,
            bus_clock,
            reset,
            dbp,
            id,
        }
    }

    /// Word write by privileged software.
    #[track_caller]
    pub(crate) fn w(&mut self, offset: u32, value: u32) {
        self.w_as(offset, value, NeutralAttrs::PRIVILEGED);
    }

    /// Word write with `attrs`.
    #[track_caller]
    pub(crate) fn w_as(&mut self, offset: u32, value: u32, attrs: NeutralAttrs) {
        self.h
            .access(Request::write(offset, value).with_attrs(attrs))
            .into_result()
            .unwrap_or_else(|e| panic!("{}: write {offset:#x} failed: {e:?}", self.id));
    }

    /// Word read by privileged software.
    #[track_caller]
    pub(crate) fn r(&mut self, offset: u32) -> u32 {
        self.r_as(offset, NeutralAttrs::PRIVILEGED)
    }

    /// Word read with `attrs`.
    #[track_caller]
    pub(crate) fn r_as(&mut self, offset: u32, attrs: NeutralAttrs) -> u32 {
        self.h
            .access(Request::read(offset).with_attrs(attrs))
            .into_result()
            .unwrap_or_else(|e| panic!("{}: read {offset:#x} failed: {e:?}", self.id))
    }

    /// Read-modify-write as `MODIFY_REG(reg, clear, set)`.
    #[track_caller]
    pub(crate) fn modify(&mut self, offset: u32, clear: u32, set: u32) {
        let v = self.r(offset);
        self.w(offset, (v & !clear) | set);
    }

    /// Asserts that `reg & mask` reads `want`; `what` says what is checked.
    #[track_caller]
    pub(crate) fn is_m(&mut self, offset: u32, mask: u32, what: &str, want: u32) {
        let got = self.r(offset) & mask;
        assert_eq!(
            got,
            want,
            "{}: {what}: read {offset:#x} & {mask:#010x}: expected {want:#010x}, got {got:#010x} (t = {} ps)",
            self.id,
            self.h.now().as_ps()
        );
    }

    /// Asserts that the whole word at `offset` reads `want`.
    #[track_caller]
    pub(crate) fn is(&mut self, offset: u32, what: &str, want: u32) {
        self.is_m(offset, u32::MAX, what, want);
    }

    /// The current time in picoseconds.
    #[must_use]
    pub(crate) fn now_ps(&self) -> u64 {
        self.h.now().as_ps()
    }

    /// Advances time by `n` cycles of `hc`.
    pub(crate) fn adv(&mut self, n: u64) {
        self.h.advance(SimDuration::from_ps(n * HC_PS));
    }

    /// Advances time to `ps` picoseconds after power-on.
    pub(crate) fn at_ps(&mut self, ps: u64) {
        self.h.advance_to(Instant::from_ps(ps));
    }

    /// Switches the bus clock line on (4 MHz) or off, as the RCC does for `AHB3ENR.PWREN`.
    pub(crate) fn bus_clock(&mut self, on: bool) {
        let freq = on.then(|| {
            let Ok(mhz4) = Freq::hz(4_000_000) else {
                panic!("4 MHz is a valid frequency")
            };
            mhz4
        });
        self.h.clock(&self.bus_clock, freq);
    }

    /// System reset: the `reset` input asserted for one `hc`, then released.
    pub(crate) fn sysreset(&mut self) {
        self.h.drive(&self.reset, Reset::Asserted);
        self.adv(1);
        self.h.drive(&self.reset, Reset::Released);
    }

    /// Polls `reg & mask == want` once per `hc` (the fastest a firmware loop can poll), at most `polls` reads;
    /// returns the number of reads that saw the old value, or `None` if the loop would time out.
    pub(crate) fn poll(&mut self, offset: u32, mask: u32, want: u32, polls: u32) -> Option<u32> {
        for i in 0..polls {
            if self.r(offset) & mask == want {
                return Some(i);
            }
            self.adv(1);
        }
        None
    }

    /// The changes of `dbp` after power-on, as [`dbp_changes`] reads them.
    #[must_use]
    pub(crate) fn dbp(&self) -> Vec<(u64, bool)> {
        dbp_changes(&self.h, &self.dbp)
    }

    /// Asserts the `dbp` changes so far == `want` ((instant in ps, level)).
    #[track_caller]
    pub(crate) fn dbp_is(&self, what: &str, want: &[(u64, bool)]) {
        assert_eq!(
            self.dbp(),
            want,
            "{}: {what}: dbp changes (ps, level)",
            self.id
        );
    }

    /// The current level of `dbp`.
    #[must_use]
    pub(crate) fn dbp_high(&self) -> bool {
        self.h.output(&self.dbp).is_high()
    }

    /// The recorded trace warnings.
    #[must_use]
    pub(crate) fn warnings(&self) -> Vec<Warning> {
        self.h.warnings().to_vec()
    }

    /// Asserts the recorded trace warnings == `want`.
    #[track_caller]
    pub(crate) fn warnings_are(&self, what: &str, want: &[Warning]) {
        assert_eq!(self.warnings(), want, "{}: {what}: trace warnings", self.id);
    }
}

/// The changes of the PWR's output `dbp` in `h` after power-on (the initial low evaluation at t = 0 is not a
/// change), as (instant in ps, level).
#[must_use]
pub(crate) fn dbp_changes(h: &Harness, dbp: &OutputHandle<Pwr, Level>) -> Vec<(u64, bool)> {
    let changes = (h.history(dbp).into_iter())
        .filter(|&(time, level): &(Instant, Level)| time != Instant::ZERO || level.is_high());
    changes
        .map(|(time, level)| (time.as_ps(), level.is_high()))
        .collect()
}
