//! The receiver: one character at a time ([`Reception`]), its flags and queue, the idle line and the receiver
//! timeout.
//!
//! A character arrives as a uart.md `Symbol` at its start-bit middle, an item of the root-sampled `rx`, so its
//! reaction runs 1 ps after the emission (spec.md "Input sampling"). The receiver computes its own counts from the
//! start edge, the emission − ½ bit, and samples the symbol with `decode` (uart.md rule 3,
//! USART-124-line-start-receive).
//!
//! The kernel clock's stops, resumes, and changes are stamps its reaction records, which also runs 1 ps after the
//! change; so a stamp and a delivery compare as the change and the emission do. The kernel clock's own counts are
//! read as they stood at the emission ([`Behind`], 1 ps behind the reaction).

use super::cfg::Cfg;
use super::isr::{CMF, FE, ORE, PE};
use super::timed::Behind;
use super::tx::{bit_order, parity_bit};
use super::{Model, UsartWarning};
use serde::{Deserialize, Serialize};
use sim_iface::{BitTime, Format, Received, Symbol, Truncated, decode};
use sim_periph::model::Effects;
use sim_periph::time::{Anchored, Clock, Step, Timeline, TimelineExt};
use sim_periph::{Instant, SimDuration};

/// The character being received, with the kernel-clock counts of its events.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Reception {
    /// What the partner sent.
    symbol: Symbol,
    /// The receiver's format when the character started.
    format: Format,
    /// The start bit is validated: BUSY.
    busy: u64,
    /// RXNE.
    done: u64,
    /// The end of the last stop bit.
    end: u64,
    /// Where the receiver timeout count starts.
    timeout: u64,
}

/// A received character as the receive queue holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct RxChar {
    /// The `RDR` value: the data bits, the parity bit above them with `PCE`.
    data: u16,
    /// The parity check failed.
    pe: bool,
    /// The stop bit was sampled low, or the character was a break.
    fe: bool,
}

impl RxChar {
    /// The `ISR` error flags of the character.
    fn flags(self) -> u32 {
        (u32::from(self.pe) * PE) | (u32::from(self.fe) * FE)
    }
}

/// The delay of a root-sampled input with `k = 1`: an item's reaction runs this long after its emission.
const fn delivery() -> SimDuration {
    SimDuration::from_ps(1)
}

/// The bit time of a symbol.
const fn symbol_bit_time(symbol: &Symbol) -> BitTime {
    match symbol {
        Symbol::Char { format, .. } => format.bit_time,
        Symbol::Break { bit_time, .. } => *bit_time,
    }
}

/// Half the bit time of a symbol in picoseconds, from its start edge to its start-bit middle; a half bit past the
/// time range is `u64::MAX`, which puts the start edge at time zero.
fn half_bit_ps(symbol: &Symbol) -> u64 {
    let half = symbol_bit_time(symbol).at_fraction(Instant::ZERO, 0, 1, BitTime::HALVES);
    half.map_or(u64::MAX, Instant::as_ps)
}

/// The start edge of a symbol emitted at its start-bit middle, ½ of its bit time before the emission.
#[derive(Clone, Copy)]
struct StartEdge {
    half: SimDuration,
}

impl StartEdge {
    fn of(symbol: &Symbol) -> Self {
        Self {
            half: SimDuration::from_ps(half_bit_ps(symbol)),
        }
    }

    /// Whether the edge lies after `at`, an instant a kernel-clock stamp recorded: the delivery, the running
    /// reaction, lies more than ½ bit after `at`, so the timeline is `true` from ½ bit and 1 ps after `at` on.
    fn lies_after(self, fx: &mut Effects, at: Instant) -> bool {
        let from = at + self.half + SimDuration::from_ps(1);
        fx.value(&Step::now(false).then_at(from, true))
    }
}

impl Model {
    /// `UE` and `RE` with a baud rate: the receiver listens [RM0456 r7 §66.8.1 bit 2 p.2809, §66.5.8 p.2774].
    pub(super) fn rx_running(&self, cfg: Cfg) -> bool {
        self.ue() && self.re() && cfg.tbit > 0
    }

    /// A character of the partner reached its start-bit middle at its emission. Its start edge is ½ of the
    /// partner's bit time earlier. A receiver that is off, or has no baud rate, or whose kernel clock was off at the
    /// start edge, does not see it (USART-141-clock-off-rx). One that is still receiving a character would sample
    /// the new start edge as a data bit: the symbol is lost, with a warning (the line mismatches the receiver
    /// beyond the tolerance, uart.md rule 3; no RM0456 statement, HW-CHECK). A clock that stopped after the start
    /// edge leaves the character unfinished until it resumes ([`Self::rx_clock_changed`]).
    pub(super) fn rx_start(&mut self, fx: &mut Effects, symbol: &Symbol) {
        let cfg = self.cfg();
        let running = self.rx_running(cfg);
        if running && self.reception.is_some() {
            fx.warn(UsartWarning::StartWhileReceiving);
        }
        let listening = running && self.reception.is_none();
        let edge = StartEdge::of(symbol);
        // Without a reaction since its anchor, the clock runs as it ran at the start: an input joins without a
        // reaction.
        let last = (*self.kernel_freq_last).or_else(|| self.kernel_freq());
        // A symbol whose clock was off at its start edge is not received, so it reports no limit either.
        if let Some(clock) = last.filter(|_| listening)
            && self.kernel_ran_at_start_edge(fx, edge)
        {
            let Some(format) = cfg.format(clock) else {
                // A simulator limit, not RM0456 behavior: the symbol is lost.
                fx.warn(UsartWarning::BitTimeLimit);
                return;
            };
            let changed = self.kernel_changed_since_start_edge(fx, edge);
            let t_r = if changed {
                self.ticks_at_emission(fx)
            } else {
                fx.value(&self.before_start_edge(symbol)) + 1
            };
            self.rx_begin(cfg, *symbol, format, cfg.edge_at_or_after(t_r));
            // A start bit stops the idle and the timeout count; a flag set already stays.
            let ticks = self.ticks_at_emission(fx);
            self.idle.cancel_ahead(ticks);
            self.rtof.cancel_ahead(ticks);
            if changed {
                self.rx_clock_changed(fx);
            }
        }
    }

    /// The kernel-clock count at the emission of the item the running reaction takes, 1 ps before it.
    fn ticks_at_emission(&self, fx: &mut Effects) -> u64 {
        fx.value(&Behind {
            clock: *self.kernel_clock,
            by: delivery(),
        })
    }

    /// Whether the kernel clock ran at the start edge, judged from the last stop and the last resume only
    /// (USART-141-clock-off-rx). With one or both before the edge, the later of those before it decides. With
    /// none before it, the earlier of the two decides, taken as the first one after the edge: a stop means the
    /// clock ran at the edge, a resume or first start that it did not; with neither, the clock has not changed
    /// since its anchor and ran at the edge as it runs now. With both after the edge, more stops and
    /// resumes may lie between them, so the result is the stated limit, with a warning. A stop or resume at the
    /// edge's instant counts as after it. The receiver times the character with the frequency the clock ran at
    /// last, before a stop after the edge.
    fn kernel_ran_at_start_edge(&self, fx: &mut Effects, edge: StartEdge) -> bool {
        let (stopped, resumed) = (*self.kernel_stopped, *self.kernel_resumed);
        let mut before = |at: Option<Instant>| at.filter(|&at| edge.lies_after(fx, at));
        match (before(stopped), before(resumed)) {
            (Some(stopped), Some(resumed)) => resumed > stopped,
            (Some(_), None) => false,
            (None, Some(_)) => true,
            (None, None) => match (stopped, resumed) {
                (Some(stopped), Some(resumed)) => {
                    fx.warn(UsartWarning::ClockToggledInStartBit);
                    stopped < resumed
                }
                (stopped, resumed) => stopped.is_some() || resumed.is_none(),
            },
        }
    }

    /// Whether the kernel clock changed its frequency, stopped or resumed at or after the start edge, before or at
    /// the emission: the start edge came with the clock before, so the character is corrupted, and it ends in the
    /// delivery instant, or at the resume of a stopped clock (USART-138-clock-change-rx, USART-141-clock-off-rx).
    fn kernel_changed_since_start_edge(&self, fx: &mut Effects, edge: StartEdge) -> bool {
        [
            *self.kernel_changed,
            *self.kernel_stopped,
            *self.kernel_resumed,
        ]
        .into_iter()
        .flatten()
        .any(|at| !edge.lies_after(fx, at))
    }

    /// The kernel-clock count 1 ps before the start edge of `symbol`, read in its delivery: ½ of the partner's bit
    /// time and the delivery's 1 ps earlier. The first edge at or after the start edge is the next count. The
    /// count is the clock's own only while the clock ran unchanged since the start edge
    /// ([`Self::kernel_changed_since_start_edge`]).
    fn before_start_edge(&self, symbol: &Symbol) -> Behind {
        Behind {
            clock: *self.kernel_clock,
            by: SimDuration::from_ps(half_bit_ps(symbol).saturating_add(1 + delivery().as_ps())),
        }
    }

    /// A character starts at count `t_r`: the counts of its start-bit validation (BUSY), RXNE and the end of
    /// its stop bits follow from the receiver's own format [RM0456 r7 §66.5.7 pp.2768-2774].
    fn rx_begin(&mut self, cfg: Cfg, symbol: Symbol, format: Format, t_r: u64) {
        let marks = cfg.rx_marks();
        *self.reception = Some(Reception {
            symbol,
            format,
            busy: cfg.at(t_r, marks.busy),
            done: cfg.at(t_r, marks.done),
            end: cfg.at(t_r, marks.end),
            timeout: cfg.at(t_r, marks.timeout),
        });
        *self.trunc = None;
        *self.rto = None;
    }

    /// BUSY over time: from the count the start bit of the character being received is validated at; false
    /// without a reception (the reception ends at RXNE).
    pub(super) fn busy_timeline(&self, clock: Anchored<Clock>) -> impl Timeline<Value = bool> {
        match &*self.reception {
            Some(rx) => Step::now(false).then_at_count(clock, rx.busy, true).left(),
            None => Step::now(false).right(),
        }
    }

    /// RXNE of the character being received: true from the count it is complete at; false forever without a
    /// reception.
    pub(super) fn rx_done(&self) -> impl Timeline<Value = bool> {
        match &*self.reception {
            Some(rx) => Step::now(false)
                .then_at_count(*self.kernel_clock, rx.done, true)
                .left(),
            None => Step::now(false).right(),
        }
    }

    /// The partner aborted the character in flight; it is completed at the same instants with the bits sampled
    /// from the cut part as `truncated.line` (uart.md rule 6). The next start clears it.
    pub(super) fn rx_truncated(&mut self, truncated: Truncated) {
        *self.trunc = Some(truncated);
    }

    /// The character is complete at the running action's instant. The framework decides it on the state before
    /// the instant and runs the action after the register accesses of the instant: one of them may have dropped
    /// the reception, and then nothing completes.
    pub(super) fn rx_expired(&mut self, fx: &mut Effects) {
        if fx.value(&self.rx_done())
            && let Some(rx) = self.reception.take()
        {
            self.rx_complete(fx, &rx, false);
        }
    }

    /// The kernel clock changed, stopped or resumed; its reaction runs here, one sampling after the change (a
    /// reception that completed before has already been handled with the old clock,
    /// USART-139-clock-change-after-rxne). A reception in flight was timed with the old clock: while the clock runs
    /// it ends now as a corrupted character, stored like a framing-error character (FE always set; data and PE as
    /// sampled, unspecified by the spec), and the receiver is free; its idle and timeout counts start at the next
    /// prescaler cycle (USART-138-clock-change-rx, USART-140-receiver-free-after-cut). After a stop it stays
    /// unfinished and ends so when the clock resumes (USART-141-clock-off-rx).
    pub(super) fn rx_clock_changed(&mut self, fx: &mut Effects) {
        if self.kernel_freq().is_none() {
            return;
        }
        self.rx_cut(fx);
    }

    /// The reception in flight, if any, ends now as a corrupted character; its idle and timeout counts start at
    /// the next prescaler cycle (USART-138-clock-change-rx, USART-140-receiver-free-after-cut).
    fn rx_cut(&mut self, fx: &mut Effects) {
        if let Some(mut rx) = self.reception.take() {
            let tick = self.cfg().edge_at_or_after(self.ticks(fx));
            rx.done = tick;
            rx.end = tick;
            rx.timeout = tick;
            self.rx_complete(fx, &rx, true);
        }
    }

    /// The character is complete (RXNE instant): flags, queue, character match, then the idle and timeout
    /// counts from its end. The timeout count runs whatever `RTOEN`, which gates the flag only
    /// (USART-077-receiver-timeout). `corrupted`: a clock change cut the reception, the character has a framing
    /// error (USART-138-clock-change-rx).
    fn rx_complete(&mut self, fx: &mut Effects, rx: &Reception, corrupted: bool) {
        let cfg = self.cfg();
        let mut ch = self.rx_char(cfg, rx);
        ch.fe |= corrupted;
        if ch.data & 0xFF == u16::from(self.add()) {
            self.set_isr(CMF);
        }
        if self.dmar() && !self.ddre() && ch.flags() != 0 {
            self.set_isr(ch.flags());
        } else {
            self.rx_store(ch);
        }
        let tick = self.ticks(fx);
        self.idle.schedule(tick, cfg.at(rx.end, cfg.frame16()));
        *self.rto = Some(rx.timeout);
        self.rto_arm(fx, cfg, rx.done);
    }

    /// What the receiver samples of the symbol: `decode` with the receiver's format; a break is a framing error
    /// with data 0 [RM0456 r7 §66.5.7 p.2770].
    fn rx_char(&self, cfg: Cfg, rx: &Reception) -> RxChar {
        match decode(&rx.symbol, &rx.format, self.trunc.as_ref()) {
            Received::Break => RxChar {
                data: 0,
                pe: false,
                fe: true,
            },
            Received::Char {
                data,
                parity_error,
                framing_error,
            } => line_modifiers(cfg, (data, parity_error), framing_error),
        }
    }

    /// Puts a received character into the queue (RXNE / RXFNE), or loses it with ORE when `RDR` and the RXFIFO
    /// are full; with `OVRDIS` it replaces the held one [RM0456 r7 §66.5.7 "Overrun error" p.2770, §66.8.4
    /// bit 12 p.2819]. The error flags of a character apply when it becomes the head (T6).
    fn rx_store(&mut self, ch: RxChar) {
        if self.rxq.len() >= self.rx_capacity() {
            if !self.ovrdis() {
                self.set_isr(ORE);
                return;
            }
            self.rxq.pop_back();
        }
        self.rxq.push_back(ch);
        if self.rxq.len() == 1 {
            self.rx_load_head();
        }
    }

    /// The head of the queue is in `RDR`; its error flags are raised.
    pub(super) fn rx_load_head(&mut self) {
        if let Some(head) = self.rxq.front().copied() {
            *self.rdr_value = head.data;
            self.set_isr(head.flags());
        }
    }

    /// `RDR` was read: the head leaves the queue and the next character becomes the head.
    pub(super) fn rx_popped(&mut self) {
        self.rxq.pop_front();
        self.rx_load_head();
    }

    /// The kernel-clock count RTOF is due at for a timeout count that started at count `from`: RTO bit times and one kc
    /// later (crates/sim-periph-stm32/spec/usart/spec.md USART-077-receiver-timeout).
    fn rto_due(&self, cfg: Cfg, from: u64) -> u64 {
        cfg.after_kc(from, u64::from(self.rto_value()) * u64::from(cfg.tbit) + 1)
    }

    /// Places the RTOF rise for the running timeout count while RTOF can be set (`RTOEN` and the receiver
    /// enabled): it is set when the count reaches `RTOR`, but not before kernel-clock count `earliest`, so a timeout
    /// count that has already elapsed sets RTOF at `earliest`. Otherwise no rise is ahead; the timeout count goes
    /// on from its start (a flag set stays) [RM0456 r7 §66.8.8 p.2827; §66.8.10 bit 11 note p.2831;
    /// crates/sim-periph-stm32/spec/usart/spec.md USART-077-receiver-timeout..USART-079-timeout-re-off].
    fn rto_arm(&mut self, fx: &mut Effects, cfg: Cfg, earliest: u64) {
        let gated = self.rtoen() && self.rx_running(cfg);
        let now = self.ticks(fx);
        match self.rto.filter(|_| gated) {
            Some(from) => {
                let due = self.rto_due(cfg, from).max(earliest);
                self.rtof.schedule(now, due);
            }
            None => self.rtof.cancel_ahead(now),
        }
    }

    /// A write changed what the timeout count is compared with or whether RTOF can be set (`RTOR`, `RTOEN`,
    /// `RE`): a count that has already reached `RTOR` sets RTOF one kc later (timing convention item 1b), a
    /// running one expires at its new instant [RM0456 r7 §66.8.8 note p.2827; §66.8.10 bit 11 note p.2831;
    /// crates/sim-periph-stm32/spec/usart/spec.md USART-077-receiver-timeout (RTOEN by analogy with RE),
    /// USART-078-rtor-write-timeout, USART-079-timeout-re-off].
    pub(super) fn rto_rewritten(&mut self, fx: &mut Effects) {
        let cfg = self.cfg();
        let next_kc = cfg.edge_after(self.ticks(fx));
        self.rto_arm(fx, cfg, next_kc);
    }

    /// `RE` (with `UE`) changed to `enabled`. Enabling starts the idle-line count (C4: IDLE after one idle frame
    /// even without a character); disabling drops the character in progress and the idle count. The timeout
    /// keeps counting either way and RTOF follows `rto_rewritten` [RM0456 r7 §66.5.11 p.2780, §66.8.10 bit 11
    /// note p.2831].
    pub(super) fn rx_enable_changed(&mut self, fx: &mut Effects, enabled: bool) {
        let tick = self.ticks(fx);
        if enabled {
            let cfg = self.cfg();
            let start = cfg.edge_after(tick);
            self.idle.schedule(tick, cfg.at(start, cfg.frame16()));
        } else {
            *self.reception = None;
            self.idle.cancel_ahead(tick);
        }
        self.rto_rewritten(fx);
    }

    /// `UE` was cleared: reception, queue and counts are discarded.
    pub(super) fn rx_stop(&mut self) {
        *self.reception = None;
        self.idle.reset();
        self.rtof.reset();
        *self.rto = None;
        self.rxq.clear();
    }
}

/// The sampled bits through the receiver's line modifiers: `DATAINV` inverts data and parity bit, `MSBFIRST`
/// reads the bits in reverse, the parity bit goes above the data bits in `RDR` [RM0456 r7 §66.5.13 Table 681
/// p.2782, §66.8.3 bits 19:18 pp.2814-2815, §66.8.13 p.2840]. `sampled` is the data and whether its
/// parity check failed (the parity bit itself follows from that).
fn line_modifiers(cfg: Cfg, sampled: (u16, bool), framing_error: bool) -> RxChar {
    let (data, parity_error) = sampled;
    let bits = u32::from(cfg.data_bits());
    let mask = (1_u16 << bits) - 1;
    let line_parity = parity_bit(data, cfg.odd) != parity_error;
    let (data, parity) = if cfg.order.inverted {
        (!data & mask, !line_parity)
    } else {
        (data, line_parity)
    };
    let pe = cfg.pce && parity != parity_bit(data, cfg.odd);
    let data = bit_order(data, bits, cfg.order.msb_first);
    RxChar {
        data: data | u16::from(cfg.pce && parity) << bits,
        pe,
        fe: framing_error,
    }
}
