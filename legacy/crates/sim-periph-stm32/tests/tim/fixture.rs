//! Fixture of the TIM L3 tests (crates/sim-periph-stm32/spec/tim/tests.md "Fixture"): a fresh model in a `Harness` with its bus
//! clock running, `kernel_clock` driven at 4 MHz from t = 0 (k = 250 ns, "@n" = instant n·k), 32-bit
//! accesses on k edges, the `run` bench sequence, the interrupt and DMA request histories as (instant, level)
//! lists, the interrupt acknowledge (`SR = ~1u`) and the GPDMA acknowledge.

use crate::regs::{CR1, DIER, EGR, SR, UIF};
use sim_iface::DmaRequest;
use sim_machine::{Harness, Partner};
use sim_periph::access::Request;
use sim_periph::model::Requester;
use sim_periph::{Ack, Clock, Freq, InputHandle, Instant, Level, OutputHandle, Reset};
use sim_periph_stm32::tim::{Event, Tim};

/// One k at 4 MHz, in picoseconds.
pub(crate) const K_PS: u64 = 250_000;

/// The time `k` kernel cycles after zero.
#[must_use]
pub(crate) const fn t(k: u64) -> Instant {
    Instant::from_ps(k * K_PS)
}

/// The clock of `hz` hertz.
#[must_use]
pub(crate) fn clock(hz: u64) -> Option<Freq> {
    let freq = Freq::hz(hz).ok();
    assert!(freq.is_some(), "{hz} Hz is not a valid frequency");
    freq
}

/// The fixture's kernel clock, 4 MHz.
#[must_use]
pub(crate) fn mhz4() -> Option<Freq> {
    clock(4_000_000)
}

/// `t` in k when it is on a k boundary, else in picoseconds (for messages).
fn show(t: Instant) -> String {
    let ps = t.as_ps();
    if ps.is_multiple_of(K_PS) {
        format!("@{}", ps / K_PS)
    } else {
        format!("{ps} ps")
    }
}

/// An expected history in k: (instant, level) pairs.
#[must_use]
pub(crate) fn in_k(list: &[(u64, bool)]) -> Vec<(Instant, bool)> {
    list.iter().map(|&(k, level)| (t(k), level)).collect()
}

/// The `irq` changes of `n` update events `period` k apart from `first` on, each acknowledged `delay` k after its
/// rise (`Fx::serve`): rise, fall, rise, fall, ...
#[must_use]
pub(crate) fn rise_fall(first: u64, period: u64, n: u64, delay: u64) -> Vec<(u64, bool)> {
    let rise = |m: u64| first + period * m;
    (0..n)
        .flat_map(|m| [(rise(m), true), (rise(m) + delay, false)])
        .collect()
}

/// `us` microseconds after zero.
#[must_use]
pub(crate) const fn us(us: u64) -> Instant {
    Instant::from_ps(us * 1_000_000)
}

/// The TIM under test and the requirement the test checks (named in every failure message).
pub(crate) struct Fx {
    /// The harness around the model.
    pub(crate) h: Harness,
    kernel_clock: InputHandle<Tim, Clock>,
    reset_line: InputHandle<Tim, Reset>,
    irq: OutputHandle<Tim, Level>,
    /// The GPDMA1 end of the update DMA request: the request it takes, the acknowledges it gives.
    dma: Partner<Tim, Requester<DmaRequest>>,
    id: &'static str,
}

impl Fx {
    /// A fresh TIM, `kernel_clock` at 4 MHz from t = 0; `id` names the requirement(s) of the test. TIM2, TIM3, and
    /// TIM4 are this one model without parameters (TIM-006-counter-width), so a test of an instance runs on it.
    #[must_use]
    pub(crate) fn new(id: &'static str) -> Self {
        Self::with_clock(id, mhz4())
    }

    /// A fresh TIM with `kernel_clock` driven to `clock` at t = 0.
    #[must_use]
    pub(crate) fn with_clock(id: &'static str, clock: Option<Freq>) -> Self {
        let tim = Tim::default();
        let (kernel_clock, reset_line) = (tim.kernel_clock(), tim.reset());
        let (irq, upd_dma) = (tim.event(Event::Update), tim.upd_dma());
        let Ok(h) = Harness::of(tim) else {
            panic!("{id}: the harness builds")
        };
        let dma = h.partner(&upd_dma);
        let mut fx = Self {
            h,
            kernel_clock,
            reset_line,
            irq,
            dma,
            id,
        };
        fx.kernel_clock(clock);
        fx
    }

    // ---- time ------------------------------------------------------------------------------------------------

    /// Advances to `k` (events due up to then run first).
    #[track_caller]
    pub(crate) fn at(&mut self, k: u64) {
        self.at_time(t(k));
    }

    /// Advances to `time` (a test never goes back: that would observe the wrong instant).
    #[track_caller]
    pub(crate) fn at_time(&mut self, time: Instant) {
        assert!(
            time >= self.h.now(),
            "{}: test bug: advance to {} from {}",
            self.id,
            show(time),
            show(self.h.now())
        );
        self.h.advance_to(time);
    }

    // ---- bus -------------------------------------------------------------------------------------------------

    /// Word write by privileged software now.
    #[track_caller]
    pub(crate) fn w(&mut self, offset: u32, value: u32) {
        let id = self.id;
        self.h
            .access(Request::write(offset, value))
            .into_result()
            .unwrap_or_else(|e| panic!("{id}: write {offset:#x} failed: {e:?}"));
    }

    /// Word read by privileged software now.
    #[track_caller]
    pub(crate) fn r(&mut self, offset: u32) -> u32 {
        let id = self.id;
        self.h
            .access(Request::read(offset))
            .into_result()
            .unwrap_or_else(|e| panic!("{id}: read {offset:#x} failed: {e:?}"))
    }

    /// `w(offset, value)@k`.
    #[track_caller]
    pub(crate) fn w_at(&mut self, k: u64, offset: u32, value: u32) {
        self.at(k);
        self.w(offset, value);
    }

    /// Writes `value` to `offset` and reads `then` in the same instant ("in the write instant").
    #[track_caller]
    pub(crate) fn w_then(&mut self, offset: u32, value: u32, then: u32) -> u32 {
        let id = self.id;
        let replies = self.h.same_instant(|s| {
            s.access(Request::write(offset, value));
            s.access(Request::read(then));
        });
        replies[0]
            .into_result()
            .unwrap_or_else(|e| panic!("{id}: write {offset:#x} failed: {e:?}"));
        replies[1]
            .into_result()
            .unwrap_or_else(|e| panic!("{id}: read {then:#x} failed: {e:?}"))
    }

    /// Asserts the word at `offset` reads `want` now.
    #[track_caller]
    pub(crate) fn is(&mut self, offset: u32, want: u32) {
        let got = self.r(offset);
        self.value_is(&format!("read {offset:#05x}"), got, want);
    }

    /// Asserts `got` == `want` for a value read at the current time.
    #[track_caller]
    pub(crate) fn value_is(&self, what: &str, got: u32, want: u32) {
        assert_eq!(
            got,
            want,
            "{}: {what} at {}: expected {want:#010x}, got {got:#010x}{}",
            self.id,
            show(self.h.now()),
            self.ctx()
        );
    }

    /// `r(offset)@k` == `want`.
    #[track_caller]
    pub(crate) fn is_at(&mut self, k: u64, offset: u32, want: u32) {
        self.at(k);
        self.is(offset, want);
    }

    /// Asserts that a write of `value` to `offset` now makes it read `want` (the same instant).
    #[track_caller]
    pub(crate) fn stores(&mut self, offset: u32, value: u32, want: u32) {
        let got = self.w_then(offset, value, offset);
        self.value_is(
            &format!("write {value:#010x} to {offset:#05x}, read back"),
            got,
            want,
        );
    }

    // ---- bench sequences ---------------------------------------------------------------------------------------

    /// First half of `run` (crates/sim-periph-stm32/spec/tim/tests.md "Fixture"): `w(CR1, c)@0; w(PSC, psc)@0; w(ARR, arr)@0; w(EGR, 1)@1`.
    #[track_caller]
    pub(crate) fn prep(&mut self, arr: u32, psc: u32, c: u32) {
        self.at(0);
        self.w(CR1, c);
        self.w(crate::regs::PSC, psc);
        self.w(crate::regs::ARR, arr);
        self.w_at(1, EGR, 1);
    }

    /// Second half of `run`: `w(SR, 0)@2; w(DIER, dier)@3; w(CR1, c | 1)@10` (E0 = @11).
    #[track_caller]
    pub(crate) fn go(&mut self, dier: u32, c: u32) {
        self.w_at(2, SR, 0);
        self.w_at(3, DIER, dier);
        self.w_at(10, CR1, c | 1);
    }

    /// `run(arr, psc, c, dier)`: the bench order with the HAL's CR1 pre-load; the counter is enabled at E0 = @11,
    /// CNT = j at `@11 + j·P`, UEV m at `@11 + m·(arr + 1)·P`.
    #[track_caller]
    pub(crate) fn run(&mut self, arr: u32, psc: u32, c: u32, dier: u32) {
        self.prep(arr, psc, c);
        self.go(dier, c);
    }

    /// `ack@k`: the bench ISR acknowledge `SR = ~1u`.
    #[track_caller]
    pub(crate) fn ack(&mut self, k: u64) {
        self.at(k);
        self.w(SR, !UIF);
    }

    /// `dack@k`: the GPDMA1 acknowledge of the request line of `upd_dma`.
    pub(crate) fn dack(&mut self, k: u64) {
        self.at(k);
        self.h.push(self.dma.output(), Ack::default());
    }

    /// `w(EGR, 1)` and `dack` in one instant, now (`Harness::same_instant`: the write first, then the acknowledge's
    /// delivery, and one commit after both).
    #[track_caller]
    pub(crate) fn ug_and_dack_in_one_instant(&mut self) {
        let (id, ack) = (self.id, self.dma.output());
        let replies = self.h.same_instant(|s| {
            s.access(Request::write(EGR, 1));
            s.push(ack, Ack::default());
        });
        replies[0]
            .into_result()
            .unwrap_or_else(|e| panic!("{id}: write {EGR:#x} failed: {e:?}"));
    }

    /// Serves `n` update events whose `irq` rises are `period` k apart from `first` on: each is acknowledged by
    /// `SR = ~1u` `delay` k after its rise.
    #[track_caller]
    pub(crate) fn serve(&mut self, first: u64, period: u64, n: u64, delay: u64) {
        for m in 0..n {
            self.ack(first + period * m + delay);
        }
    }

    // ---- observation -------------------------------------------------------------------------------------------

    /// The changes of a state output after power-on (the initial low evaluation at t = 0 is not a change).
    fn edges(history: impl IntoIterator<Item = (Instant, Level)>) -> Vec<(Instant, bool)> {
        let changes = history
            .into_iter()
            .filter(|&(time, level)| time != Instant::ZERO || level.is_high());
        changes
            .map(|(time, level)| (time, level.is_high()))
            .collect()
    }

    /// `irq` as (instant, level) changes.
    #[must_use]
    pub(crate) fn irq(&self) -> Vec<(Instant, bool)> {
        Self::edges(self.h.history(&self.irq))
    }

    /// `upd_dma` as (instant, level) changes.
    #[must_use]
    pub(crate) fn dma(&self) -> Vec<(Instant, bool)> {
        let history = self.h.history(self.dma.input());
        Self::edges(
            history
                .into_iter()
                .map(|(time, req)| (time, Level::from(req))),
        )
    }

    /// Asserts the `irq` changes so far == `want` (in k).
    #[track_caller]
    pub(crate) fn irq_is(&self, want: &[(u64, bool)]) {
        self.irq_times_is(&in_k(want));
    }

    /// Asserts the `irq` changes so far == `want`.
    #[track_caller]
    pub(crate) fn irq_times_is(&self, want: &[(Instant, bool)]) {
        self.changes_are("irq", &self.irq(), want);
    }

    /// Asserts the `upd_dma` changes so far == `want` (in k).
    #[track_caller]
    pub(crate) fn dma_is(&self, want: &[(u64, bool)]) {
        self.changes_are("upd_dma", &self.dma(), &in_k(want));
    }

    /// Asserts the `upd_dma` changes so far == `want`.
    #[track_caller]
    pub(crate) fn dma_times_is(&self, want: &[(Instant, bool)]) {
        self.changes_are("upd_dma", &self.dma(), want);
    }

    #[track_caller]
    fn changes_are(&self, name: &str, got: &[(Instant, bool)], want: &[(Instant, bool)]) {
        let shown = |list: &[(Instant, bool)]| -> Vec<String> {
            list.iter()
                .map(|&(time, level)| format!("{}:{}", show(time), u8::from(level)))
                .collect()
        };
        assert_eq!(
            shown(got),
            shown(want),
            "{}: {name} changes at {}",
            self.id,
            show(self.h.now())
        );
    }

    /// The current level of `upd_dma`.
    #[must_use]
    pub(crate) fn dma_level(&self) -> bool {
        self.h.output(self.dma.input()).is_requested()
    }

    /// Asserts the level of `upd_dma` now.
    #[track_caller]
    pub(crate) fn dma_level_is(&self, want: bool) {
        assert_eq!(
            self.dma_level(),
            want,
            "{}: upd_dma level at {}{}",
            self.id,
            show(self.h.now()),
            self.ctx()
        );
    }

    /// The number of trace warnings raised so far.
    #[must_use]
    pub(crate) fn nwarn(&self) -> usize {
        self.h.warnings().len()
    }

    /// Asserts that exactly `n` warnings were raised so far.
    #[track_caller]
    pub(crate) fn warnings_are(&self, n: usize, what: &str) {
        assert_eq!(
            self.nwarn(),
            n,
            "{}: number of warnings after {what}{}",
            self.id,
            self.ctx()
        );
    }

    /// The edges and the last warnings, for failure messages.
    fn ctx(&self) -> String {
        let irq: Vec<String> = self
            .irq()
            .iter()
            .map(|&(time, l)| format!("{}:{}", show(time), u8::from(l)))
            .collect();
        let dma: Vec<String> = self
            .dma()
            .iter()
            .map(|&(time, l)| format!("{}:{}", show(time), u8::from(l)))
            .collect();
        let warnings = self.h.warnings();
        let last = &warnings[warnings.len().saturating_sub(3)..];
        format!("\n  irq = {irq:?}\n  upd_dma = {dma:?}\n  last warnings = {last:?}")
    }

    // ---- inputs ----------------------------------------------------------------------------------------------

    /// Drives the `reset` input to `value` now.
    pub(crate) fn reset(&mut self, value: Reset) {
        self.h.drive(&self.reset_line, value);
    }

    /// Drives `kernel_clock` to `clock` now.
    pub(crate) fn kernel_clock(&mut self, clock: Option<Freq>) {
        self.h.clock(&self.kernel_clock, clock);
    }
}
