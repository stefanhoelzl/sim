//! The transmitter: what is sent when, as the explicit FSM [`Tx`] driven by the end of each stage (`tx_end`).
//!
//! Every start is counted from the kernel-clock count of the trigger plus one kc (timing convention item 1b), a
//! character that follows another starts at the count the previous frame ends at (no gap, RM0456 r7 Fig.812
//! p.2767).

use super::cfg::Cfg;
use super::isr::{TC, TCBGT};
use super::{Model, UsartWarning};
use serde::{Deserialize, Serialize};
use sim_iface::{BusDrive, Format, Symbol};
use sim_periph::Freq;
use sim_periph::model::Effects;
use sim_periph::time::{Step, Timeline, TimelineExt};

/// What the transmitter is doing; a stage other than `Free` and `Cut` ends when the kernel clock reaches
/// `Model::tx_due`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Tx {
    /// Nothing sent, nothing scheduled.
    Free,
    /// A start is due (one kc after its trigger).
    Starting,
    /// An idle frame, a data frame, or the 2 stop bits of a break are on the line. `data`: the frame contains
    /// data (a character: `TC` is set at its end, an `Abort` cuts it short).
    Frame { data: bool },
    /// The low part of a break is on the line; its 2 stop bits last until kernel-clock count `end`.
    BreakLow { end: u64 },
    /// The kernel clock stopped while a character or break was on the line: the line was cut (`Abort`), the
    /// frame ends when the clock resumes (USART-134-clock-stop-tx, USART-135-cut-frame-incomplete). Nothing is
    /// scheduled. `data`: the cut frame was a character (TC at its end), not a break.
    Cut { data: bool },
}

impl Tx {
    /// The stage ends at `Model::tx_due`: every stage but `Free` and `Cut`.
    const fn is_timed(self) -> bool {
        !matches!(self, Self::Free | Self::Cut { .. })
    }
}

/// What the transmitter sends next.
#[derive(Clone, Copy, Debug)]
enum Job {
    /// An idle frame (after `TE` was set).
    Idle,
    /// A break (`RQR.SBKRQ`).
    Break,
    /// A character with this `TDR` value.
    Char(u16),
}

impl Tx {
    /// The low part of a break is on the line.
    pub(super) const fn is_break_low(self) -> bool {
        matches!(self, Self::BreakLow { .. })
    }
}

/// The parity bit that makes the number of ones in `data` and itself even (`odd` = false) or odd.
pub(super) const fn parity_bit(data: u16, odd: bool) -> bool {
    (data.count_ones() % 2 == 1) != odd
}

/// The `bits` data bits of `data` in line order: least significant first, or reversed with `MSBFIRST`
/// [RM0456 r7 §66.8.3 bit 19 p.2814].
pub(super) fn bit_order(data: u16, bits: u32, msb_first: bool) -> u16 {
    if msb_first {
        data.reverse_bits() >> (16 - bits)
    } else {
        data
    }
}

impl Model {
    /// The kernel-clock count at the running action's instant: the edges counted up to it.
    pub(super) fn ticks(&self, fx: &mut Effects) -> u64 {
        fx.value(&*self.kernel_clock)
    }

    /// The frequency of the kernel clock while it runs, `None` while it is stopped.
    pub(super) fn kernel_freq(&self) -> Option<Freq> {
        self.kernel_clock.freq()
    }

    /// The end of the current transmitter stage: true from the instant the kernel clock reaches `tx_due`, false
    /// forever while no stage is timed.
    pub(super) fn tx_end(&self) -> impl Timeline<Value = bool> {
        if self.transmitter.is_timed() {
            Step::now(false)
                .then_at_count(*self.kernel_clock, *self.tx_due, true)
                .left()
        } else {
            Step::now(false).right()
        }
    }

    /// `UE` and `TE` with a baud rate: the transmitter works [RM0456 r7 §66.5.2 p.2759, §66.5.8 p.2774].
    pub(super) fn tx_running(&self, cfg: Cfg) -> bool {
        self.ue() && self.te() && cfg.tbit > 0
    }

    /// Whether a character, a break or an idle frame waits to be sent.
    fn tx_work(&self) -> bool {
        *self.idle_pending || *self.break_req || !self.txq.is_empty()
    }

    /// Something to send arrived or the transmitter got enabled: if it is free, its start is due one kc later
    /// (T1).
    pub(super) fn tx_kick(&mut self, fx: &mut Effects) {
        let cfg = self.cfg();
        if *self.transmitter == Tx::Free && self.tx_running(cfg) && self.tx_work() {
            let at = cfg.edge_after(self.ticks(fx));
            self.tx_stage(Tx::Starting, at);
        }
    }

    /// Enters stage `tx`, which lasts until count `until`.
    fn tx_stage(&mut self, tx: Tx, until: u64) {
        *self.transmitter = tx;
        *self.tx_due = until;
    }

    /// `TE` (with `UE`) changed to `enabled`. Enabling sends an idle frame first unless `IDLEDIS`; an idle frame
    /// that waited for a current frame is dropped when the transmitter is disabled [RM0456 r7 §66.5.6 p.2765,
    /// §66.8.1 bit 3 p.2809, §66.8.16 bit 18 p.2842].
    pub(super) fn tx_enable_changed(&mut self, fx: &mut Effects, enabled: bool) {
        *self.idle_pending = enabled && !self.idledis();
        self.tx_kick(fx);
    }

    /// A frame containing data ended and no data waits: TC is set, and in smartcard mode TCBGT, "just after the end
    /// of frame transmission" (no NACK source exists in v1) [RM0456 r7 §66.5.18 p.2791, §66.8.10 bit 25 p.2829].
    /// The guard time before TC is not modeled (USART-104-smartcard-mode, stub).
    fn tx_complete(&mut self) {
        let smartcard = self.scen();
        self.set_isr(TC | if smartcard { TCBGT } else { 0 });
    }

    /// The stage ended at the running action's instant. The framework decides the end on the state before the
    /// instant and runs the action at its place in the order of the instant (specs/architecture/timelines.md
    /// "Triggers on timelines"): a register access before it at the instant may have ended or replaced the stage,
    /// and then nothing ends now.
    pub(super) fn tx_expired(&mut self, fx: &mut Effects) {
        if !fx.value(&self.tx_end()) {
            return;
        }
        match *self.transmitter {
            // `tx_end` is false in `Free` and `Cut`, so they never end here; they are listed for the exhaustive
            // match only.
            Tx::Free | Tx::Starting | Tx::Cut { .. } => self.tx_next(fx, *self.tx_due),
            Tx::Frame { data } => {
                if data && self.txq.is_empty() {
                    self.tx_complete();
                }
                self.tx_next(fx, *self.tx_due);
            }
            Tx::BreakLow { end } => self.tx_stage(Tx::Frame { data: false }, end),
        }
    }

    /// What follows at count `at`: the next job, if the transmitter runs and has one. A transmitter disabled
    /// during the stage holds its work (USART-041-te-toggle-idle-frame, USART-119-tdr-write-te-off); the kernel
    /// clock runs at every stage end (a stopped clock reaches no count).
    fn tx_next(&mut self, fx: &mut Effects, at: u64) {
        *self.transmitter = Tx::Free;
        let cfg = self.cfg();
        let running = self.tx_running(cfg);
        let Some(clock) = self.kernel_freq().filter(|_| running) else {
            return;
        };
        let Some(format) = cfg.format(clock) else {
            // A simulator limit, not RM0456 behavior: the work stays queued.
            fx.warn(UsartWarning::BitTimeLimit);
            return;
        };
        match self.tx_take_job() {
            Some(Job::Idle) => self.start_idle(cfg, at),
            Some(Job::Break) => self.start_break(cfg, format, at),
            Some(Job::Char(tdr)) => self.start_char(cfg, format, at, tdr),
            None => {}
        }
    }

    /// Takes the next job: the idle frame, a requested break, or the oldest queued character (a break goes
    /// before queued data, RM0456 r7 §66.5.6 p.2767).
    fn tx_take_job(&mut self) -> Option<Job> {
        if *self.idle_pending {
            *self.idle_pending = false;
            Some(Job::Idle)
        } else if *self.break_req {
            *self.break_req = false;
            Some(Job::Break)
        } else {
            self.txq.pop_front().map(Job::Char)
        }
    }

    /// The idle frame: `F` bit times of high line, nothing on `tx` [RM0456 r7 §66.5.6 p.2767].
    fn start_idle(&mut self, cfg: Cfg, at: u64) {
        let end = cfg.at(at, cfg.frame16());
        self.tx_stage(Tx::Frame { data: false }, end);
    }

    /// A break: 10, 11 or 9 bit times low (13 with `LINEN`), then 2 stop bits high [RM0456 r7 §66.5.6 p.2765,
    /// §66.5.14 p.2783]. `SBKF` clears when the low part ends (T3).
    fn start_break(&mut self, cfg: Cfg, format: Format, at: u64) {
        let bits = if self.linen() {
            13
        } else {
            u32::from(cfg.n) + 2
        };
        let bit_time = format.bit_time;
        self.tx
            .push(BusDrive::Start(Symbol::Break { bits, bit_time }));
        let (low_end, end) = (
            cfg.at(at, u64::from(bits) * 16),
            cfg.at(at, u64::from(bits + 2) * 16),
        );
        self.tx_stage(Tx::BreakLow { end }, low_end);
    }

    /// The character `tdr`, taken from the queue by the shift register; TXE is set again by the emptied queue
    /// [RM0456 r7 §66.5.6 p.2766].
    fn start_char(&mut self, cfg: Cfg, format: Format, at: u64, tdr: u16) {
        let symbol = char_symbol(cfg, format, tdr);
        self.tx.push(BusDrive::Start(symbol));
        *self.txfe |= self.txq.is_empty();
        let end = cfg.at(at, cfg.frame16());
        self.tx_stage(Tx::Frame { data: true }, end);
    }

    /// A character or a break is on `tx`: stopping the USART cuts it short (an idle frame and the stop bits of a
    /// break are not on the line).
    pub(super) fn tx_in_flight(&self) -> bool {
        matches!(
            *self.transmitter,
            Tx::Frame { data: true } | Tx::BreakLow { .. }
        )
    }

    /// `UE` was cleared: the transmission is discarded, `Abort` cuts the character or break in flight
    /// [RM0456 r7 §66.8.1 bit 0 p.2809; uart.md rule 6].
    pub(super) fn tx_stop(&mut self) {
        if self.tx_in_flight() {
            self.tx.push(BusDrive::Abort);
        }
        *self.transmitter = Tx::Free;
        self.txq.clear();
        *self.txfe = true;
        *self.break_req = false;
        *self.idle_pending = false;
    }

    /// The kernel clock changed, stopped or resumed; its reaction runs here, one sampling after the change (a stage
    /// that ended before has already been handled with the old clock). A character or break on the line was sent
    /// with the old bit time: `Abort` cuts it (USART-127-clock-change-tx-char, USART-128-clock-change-tx-break,
    /// USART-130-back-to-back-clock, USART-134-clock-stop-tx). While the clock runs the cut frame ends now, and so
    /// does one cut by an earlier stop when the clock resumes (USART-131-cut-frame-no-data..
    /// USART-133-transmitter-free-after-cut, USART-135-cut-frame-incomplete, USART-136-clock-resume-tx); after a
    /// stop it stays unfinished (USART-135-cut-frame-incomplete). Nothing else on the transmitter is affected: an
    /// idle frame, the stop bits of a break or a pending start continue in cycles of the new clock (decisions.md
    /// O4).
    pub(super) fn tx_clock_changed(&mut self, fx: &mut Effects) {
        if self.tx_in_flight() {
            self.tx.push(BusDrive::Abort);
            *self.transmitter = Tx::Cut {
                data: *self.transmitter == Tx::Frame { data: true },
            };
        }
        if let Tx::Cut { data } = *self.transmitter
            && self.kernel_freq().is_some()
        {
            self.tx_cut_end(fx, data);
        }
    }

    /// A frame cut by a clock change ends now: a data frame (`data`) sets TC when no data waits, as at the normal
    /// end of a frame; a cut break leaves TC unchanged (TC is for a frame containing data). The next job starts
    /// one kc of the running clock later (USART-131-cut-frame-no-data, USART-132-cut-frame-data-waits,
    /// USART-135-cut-frame-incomplete, USART-136-clock-resume-tx; USART-047-tc-set, USART-048-tc-held-back; timing
    /// convention item 1b).
    fn tx_cut_end(&mut self, fx: &mut Effects, data: bool) {
        *self.transmitter = Tx::Free;
        if data && self.txq.is_empty() {
            // A cut frame was not "transmitted correctly": TC only, not TCBGT [RM0456 r7 §66.8.10 bit 25 p.2829].
            self.set_isr(TC);
        }
        self.tx_kick(fx);
    }

    /// `TDR` was written: the queue takes the value; a value written while the queue is full replaces the one
    /// in `TDR` without the FIFO and is dropped with it, with a warning (P12) [RM0456 r7 §66.8.14 p.2841].
    /// Written while the transmitter is off, it waits (P11, USART-119-tdr-write-te-off).
    pub(super) fn tx_push(&mut self, fx: &mut Effects, tdr: u16) {
        if self.txq.len() < self.tx_capacity() {
            self.txq.push_back(tdr);
        } else {
            fx.warn(UsartWarning::TdrWhileFull);
            if !self.fifoen() {
                self.txq.clear();
                self.txq.push_back(tdr);
            }
        }
        *self.txfe = false;
        self.tx_kick(fx);
    }

    /// `RQR.SBKRQ`: SBKF is set and the break follows the current character [RM0456 r7 §66.8.9 p.2828]. A
    /// request while `UE` = 0 or while a break is on the line is not taken.
    pub(super) fn tx_break_requested(&mut self, fx: &mut Effects) {
        *self.break_req |= self.ue() && !self.transmitter.is_break_low();
        self.tx_kick(fx);
    }

    /// `UE` went 0 → 1 with a value in the queue, written while the flags were held at their reset values: the
    /// write takes effect now, so TC and TCBGT clear (USART-018-ue-clear-isr-reset, `tdr_written`).
    pub(super) fn tx_held_at_enable(&mut self) {
        if !self.txq.is_empty() {
            self.clear_isr(TC | TCBGT);
        }
    }

    /// `RQR.TXFRQ`: the queue is flushed, TXE or TXFE set [RM0456 r7 §66.8.9 bit 4 p.2828].
    pub(super) fn tx_flush(&mut self) {
        self.txq.clear();
        *self.txfe = true;
    }
}

/// The symbol of `tdr`: the low data bits, the parity bit, bit order and inversion of the line
/// [RM0456 r7 §66.5.4 p.2762, §66.5.13 p.2782, §66.8.3 bits 19:18 p.2814-2815]. With `MSBFIRST` and parity
/// the parity bit follows the data bits (`Symbol` has no parity-first order, see `apply_config`).
fn char_symbol(cfg: Cfg, format: Format, tdr: u16) -> Symbol {
    let bits = u32::from(cfg.data_bits());
    let mask = (1_u16 << bits) - 1;
    let data = tdr & mask;
    let parity = cfg.pce.then(|| parity_bit(data, cfg.odd));
    let data = bit_order(data, bits, cfg.order.msb_first);
    let (data, parity) = if cfg.order.inverted {
        (!data & mask, parity.map(|bit| !bit))
    } else {
        (data, parity)
    };
    Symbol::Char {
        data,
        parity_bit: parity,
        stop_ok: true,
        format,
    }
}
