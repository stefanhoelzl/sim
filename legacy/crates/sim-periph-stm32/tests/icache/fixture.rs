//! Fixture of the ICACHE L3 tests (crates/sim-periph-stm32/spec/icache/tests.md): a fresh model at t = 0 in a `Harness`, privileged
//! word accesses, time in `hc` (one cycle of `hclk` at reset, 250 ns), the `irq` output as (instant, level) changes.

use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::{InputHandle, Instant, Level, OutputHandle, Reset, SimDuration, Warning};
use sim_periph_stm32::icache::Icache;

/// `ICACHE_CR` [RM0456 r7 §8.7.8 Table 88 p.380].
pub(crate) const CR: u32 = 0x00;
/// `ICACHE_SR`.
pub(crate) const SR: u32 = 0x04;
/// `ICACHE_IER`.
pub(crate) const IER: u32 = 0x08;
/// `ICACHE_FCR`.
pub(crate) const FCR: u32 = 0x0C;
/// `ICACHE_HMONR`.
pub(crate) const HMONR: u32 = 0x10;
/// `ICACHE_MMONR`.
pub(crate) const MMONR: u32 = 0x14;
/// `ICACHE_CRRx`, x = 0..3.
pub(crate) const fn crr(x: u32) -> u32 {
    0x20 + 4 * x
}

/// CR bits [§8.7.1 pp.376-377].
pub(crate) const EN: u32 = 1 << 0;
pub(crate) const CACHEINV: u32 = 1 << 1;
pub(crate) const WAYSEL: u32 = 1 << 2;
pub(crate) const HITMEN: u32 = 1 << 16;
pub(crate) const MISSMEN: u32 = 1 << 17;
pub(crate) const HITMRST: u32 = 1 << 18;
pub(crate) const MISSMRST: u32 = 1 << 19;
/// CR reset value [§8.7.1 p.376].
pub(crate) const CR_RESET: u32 = WAYSEL;

/// SR bits [§8.7.2 p.377].
pub(crate) const BUSYF: u32 = 1 << 0;
pub(crate) const BSYENDF: u32 = 1 << 1;
pub(crate) const ERRF: u32 = 1 << 2;

/// IER bits [§8.7.3 p.378].
pub(crate) const BSYENDIE: u32 = 1 << 1;
pub(crate) const ERRIE: u32 = 1 << 2;

/// FCR bits [§8.7.4 p.378].
pub(crate) const CBSYENDF: u32 = 1 << 1;
pub(crate) const CERRF: u32 = 1 << 2;

/// `CRRx` reset value [§8.7.7 p.379].
pub(crate) const CRR_RESET: u32 = 0x200;

/// One cycle of `hclk` at reset (4 MHz), in picoseconds.
pub(crate) const HC_PS: u64 = 250_000;

/// The time `n` cycles of `hc` after zero.
#[must_use]
pub(crate) const fn hc(n: u64) -> Instant {
    Instant::from_ps(n * HC_PS)
}

/// The ICACHE under test and the requirement the test checks (named in every failure message).
pub(crate) struct Fx {
    pub(crate) h: Harness,
    reset: InputHandle<Icache, Reset>,
    irq: OutputHandle<Icache, Level>,
    id: &'static str,
}

impl Fx {
    /// A fresh model at t = 0; `id` names the requirement(s) of the test.
    #[must_use]
    pub(crate) fn new(id: &'static str) -> Self {
        let icache = Icache::default();
        let (reset, irq) = (icache.reset(), icache.irq());
        let Ok(h) = Harness::of(icache) else {
            panic!("{id}: the harness builds")
        };
        Self { h, reset, irq, id }
    }

    /// Word write by privileged software.
    #[track_caller]
    pub(crate) fn w(&mut self, offset: u32, value: u32) {
        self.h
            .access(Request::write(offset, value))
            .into_result()
            .unwrap_or_else(|e| panic!("{}: write {offset:#x} failed: {e:?}", self.id));
    }

    /// Word read by privileged software.
    #[track_caller]
    pub(crate) fn r(&mut self, offset: u32) -> u32 {
        self.h
            .access(Request::read(offset))
            .into_result()
            .unwrap_or_else(|e| panic!("{}: read {offset:#x} failed: {e:?}", self.id))
    }

    /// Asserts that the word at `offset` reads `want`; `what` says what is checked.
    #[track_caller]
    pub(crate) fn is(&mut self, offset: u32, what: &str, want: u32) {
        let got = self.r(offset);
        assert_eq!(
            got,
            want,
            "{}: {what}: read {offset:#x}: expected {want:#010x}, got {got:#010x} (t = {} ps)",
            self.id,
            self.h.now().as_ps()
        );
    }

    /// Advances time by `n` cycles of `hc`.
    pub(crate) fn adv(&mut self, n: u64) {
        self.h.advance(SimDuration::from_ps(n * HC_PS));
    }

    /// Asserts that no time has passed since power-on.
    #[track_caller]
    pub(crate) fn at_zero(&self, what: &str) {
        assert_eq!(
            self.h.now(),
            Instant::ZERO,
            "{}: {what}: the access must happen in the instant of the stimulus",
            self.id
        );
    }

    /// System reset: the `reset` input asserted for one `hc`, then released.
    pub(crate) fn sysreset(&mut self) {
        self.h.drive(&self.reset, Reset::Asserted);
        self.adv(1);
        self.h.drive(&self.reset, Reset::Released);
    }

    /// The changes of `irq` after power-on (the initial low evaluation at t = 0 is not a change).
    #[must_use]
    pub(crate) fn irq(&self) -> Vec<(Instant, bool)> {
        let history = self.h.history(&self.irq);
        let changes = history
            .into_iter()
            .filter(|&(time, level): &(Instant, Level)| time != Instant::ZERO || level.is_high());
        changes
            .map(|(time, level)| (time, level.is_high()))
            .collect()
    }

    /// Asserts the `irq` changes so far == `want`.
    #[track_caller]
    pub(crate) fn irq_is(&self, what: &str, want: &[(Instant, bool)]) {
        assert_eq!(
            self.irq(),
            want,
            "{}: {what}: irq changes (instant, level)",
            self.id
        );
    }

    /// The recorded trace warnings.
    #[must_use]
    pub(crate) fn warnings(&self) -> Vec<Warning> {
        self.h.warnings().to_vec()
    }
}
