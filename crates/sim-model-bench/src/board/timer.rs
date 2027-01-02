//! A timer, `TIM0` to `TIM3` (specs/architecture/bench-peripherals.md, "The timers"; `timer.c`).

use sim::memory::{Access, BusFault, CallbackRange, MemoryView, View};
use sim::signal::{Change, Digital, Edges, Input, Level, Outputs, When};
use sim::time::{AccessInstant, Instant};

use super::{BENCH, BenchCycle, KHZ32, MHZ48, SLOT, WHOLE_SLOT, register};

const CTRL: u32 = 0x00;
const PSC: u32 = 0x04;
const ARR: u32 = 0x08;
const CNT: u32 = 0x0C;
const SR: u32 = 0x10;
const EGR: u32 = 0x14;
const CCR: u32 = 0x18;
const CAPT: u32 = 0x1C;
const CAPN: u32 = 0x20;
const BURST: u32 = 0x24;
/// `TABLE[0]` to `TABLE[15]`, from here to past [`TABLE_END`].
const TABLE: u32 = 0x40;
const TABLE_END: u32 = 0x80;

/// The outputs, by line: a pulse per update, `TIMn+1`'s trigger, the converter's for `TIM0`, and the clock block's switch
/// for `TIM3`.
pub(crate) const UPDATE: usize = 0;
/// A pulse per start: the converter's origin for `TIM0`.
pub(crate) const START: usize = 1;
/// High from each period's start to its match, low after and while stopped: `TIMn+1`'s edge.
pub(crate) const OUTPUT: usize = 2;
/// A pulse per update while on the bus clock: the clock block's overrun check.
pub(crate) const BUS_UPDATE: usize = 3;

/// `CTRL`'s bit 0, `EN`, and bit 3, `TRGEN`.
const EN: u32 = 1;
const TRGEN: u32 = 1 << 3;
/// `CTRL`'s bits a write keeps.
const CTRL_BITS: u32 = 0x3F;
/// `CTRL`'s bits whose change while `EN` is set restarts: `CKSEL` and `TRGEN`.
const RESTART_BITS: u32 = 0xE;

/// `SR`'s flags.
const UIF: u32 = 1;
const CCIF: u32 = 1 << 1;
const CMPOK: u32 = 1 << 2;
const OVR: u32 = 1 << 8;

/// The capture FIFO's entries, the table's, and the instants of `CMPOK` kept unfired.
const CAPTURES: usize = 32;
const TABLE_SIZE: usize = 16;
const CMPOKS: usize = 4;
/// The source ticks from a compare write to its `CMPOK`.
const CMPOK_TICKS: u64 = 3;

/// An instant past every edge: a `CMPOK` whose edge has no instant.
const NEVER: BenchCycle = BenchCycle(u64::MAX);

/// A timer's registers and counting, its events per kind, and its signals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Timer {
    ctrl: u32,
    psc: u32,
    arr: u32,
    ccr: u32,
    burst: u32,
    table: [u32; TABLE_SIZE],
    /// `PSC` and `ARR` written while `EN` is set: they act at the next update.
    psc_next: Option<u32>,
    arr_next: Option<u32>,
    /// Counting; `EN` with `TRGEN` waits for the trigger without counting.
    running: bool,
    /// `CNT` while not counting.
    held: u32,
    /// The source's edges since the start.
    edges: Edges,
    /// The edges counted at the period's start.
    base: u64,
    /// The count reached `CCR` in this period, or `CCR` was written at or below it.
    matched: bool,
    sr: u32,
    /// The instants `CMPOK` sets at, unfired: `SR`'s read settles them.
    cmpok: [BenchCycle; CMPOKS],
    cmpoks: usize,
    /// The capture FIFO: its entries, the oldest's index, and the count.
    fifo: [u32; CAPTURES],
    head: usize,
    caps: usize,
    /// The burst: the next `TABLE` index, and the updates since its start.
    step: u32,
    updates: u32,
    /// A start at a trigger with `CAPSEL` 2, made in the wake-up at its instant, after the wave's edges.
    start_at: Option<BenchCycle>,
    /// The events: updates (not forced), matches, captures.
    wraps: u64,
    matches: u64,
    captures: u64,
    /// Its outputs: [`UPDATE`], [`START`], [`OUTPUT`], and [`BUS_UPDATE`].
    pub(crate) outs: Outputs<Digital, 4>,
    /// `TIMn-1`'s update.
    pub(crate) trigger: Input<Digital>,
    /// `TIMn-1`'s output.
    pub(crate) edge: Input<Digital>,
    /// The clock block's bus clock.
    pub(crate) bus: Input<Digital>,
    /// The clock block's `ENR` bit: low, the registers read 0 and ignore writes.
    pub(crate) gate: Input<Digital>,
}

impl Default for Timer {
    fn default() -> Self {
        Self {
            ctrl: 0,
            psc: 0,
            arr: u32::MAX,
            ccr: 0,
            burst: 0,
            table: [0; TABLE_SIZE],
            // #[gamma::skip(option.none_to_some, reason = "a reset value that every start sets again before a read")]
            psc_next: None,
            arr_next: None,
            running: false,
            held: 0,
            // #[gamma::skip(literal.int_increment, reason = "a reset value that every start sets again before a read")]
            edges: Edges::new(Digital::clock(BENCH), Instant::from_ps(0)),
            // #[gamma::skip(literal.int_increment, reason = "a reset value that every start sets again before a read")]
            base: 0,
            // #[gamma::skip(literal.bool_flip, reason = "a reset value that every start sets again before a read")]
            matched: false,
            sr: 0,
            cmpok: [NEVER; CMPOKS],
            cmpoks: 0,
            // #[gamma::skip(literal.int_increment, reason = "a reset value that every start sets again before a read")]
            fifo: [0; CAPTURES],
            // #[gamma::skip(literal.int_increment, reason = "a reset value that every start sets again before a read")]
            head: 0,
            caps: 0,
            step: 0,
            // #[gamma::skip(literal.int_increment, reason = "a reset value that every start sets again before a read")]
            updates: 0,
            start_at: None,
            wraps: 0,
            matches: 0,
            captures: 0,
            outs: Outputs::new([Digital::LOW; 4]),
            trigger: Input::new(Digital::LOW),
            edge: Input::new(Digital::LOW),
            bus: Input::new(Digital::clock(MHZ48)),
            gate: Input::new(Digital::HIGH),
        }
    }
}

impl Timer {
    /// Its wraps, matches, and captures since reset.
    pub(crate) const fn events(&self) -> (u64, u64, u64) {
        (self.wraps, self.matches, self.captures)
    }

    /// `CKSEL`, `CTRL`'s bits 2:1.
    const fn cksel(&self) -> u32 {
        (self.ctrl >> 1) & 3
    }

    /// `CAPSEL`, `CTRL`'s bits 5:4.
    const fn capsel(&self) -> u32 {
        (self.ctrl >> 4) & 3
    }

    /// The source: the bench clock, 32.768 kHz, 48 MHz, or the clock block's bus clock.
    fn source(&self) -> Digital {
        Digital::clock(match self.cksel() {
            0 => BENCH,
            1 => KHZ32,
            2 => MHZ48,
            _ => return self.bus.value(),
        })
    }

    /// The source's edges since the start, which the chip lists.
    pub(crate) const fn edges(&mut self) -> &mut Edges {
        &mut self.edges
    }

    /// The source ticks per count, `PSC` + 1.
    fn divisor(&self) -> u64 {
        u64::from(self.psc) + 1
    }

    /// `CNT` at `t`: the count rises by one every `PSC` + 1 source ticks from the period's start (`timer_cnt`).
    #[expect(
        clippy::cast_possible_truncation,
        reason = "CNT is the count's low 32 bits, as the C model's"
    )]
    fn cnt(&self, t: impl When) -> u32 {
        if !self.running {
            return self.held;
        }
        (self.edges.count(t).saturating_sub(self.base) / self.divisor()) as u32
    }

    /// The bench edge of edge `n` of the count.
    fn edge_at(&self, n: u64) -> Option<BenchCycle> {
        self.edges.at(n).map(BenchCycle::of)
    }

    /// The next event of a counting timer: the bench edge of its match (`CCR` from 1 to `ARR`, once a period) or of
    /// its update (the count at `ARR` + 1), and whether it is the update (`timer_event`).
    fn next(&self) -> Option<(BenchCycle, bool)> {
        if !self.running {
            return None;
        }
        let d = self.divisor();
        let period = (u64::from(self.arr) + 1).saturating_mul(d);
        let update = self
            .edge_at(self.base.saturating_add(period))
            .map(|at| (at, true));
        if self.matched || self.ccr == 0 || self.ccr > self.arr {
            return update;
        }
        // A match at CCR, at most ARR, falls before the update at ARR + 1: a tick of a source slower than the bench
        // clock has a bench edge of its own.
        let tick = self
            .base
            .saturating_add(u64::from(self.ccr).saturating_mul(d));
        self.edge_at(tick).map(|at| (at, false)).or(update)
    }

    /// The model's slot: its next event, or a pending start where earlier.
    fn schedule(&self, view: &mut View<'_>) {
        let event = self.next().map(|(at, _)| at);
        let at = match (event, self.start_at) {
            (Some(event), Some(start)) => Some(event.min(start)),
            (event, start) => event.or(start),
        };
        view.wake_at(at.map(BenchCycle::instant));
    }

    /// The output: high from the period's start to its match, low after and while stopped (`timer_output`).
    fn set_output(&mut self) {
        let high = self.running && self.ccr != 0 && !self.matched;
        self.outs.set(OUTPUT, Level::from(high).into());
    }

    /// Sets `flag`; a set of `UIF` or `CCIF` while it is set is an overrun.
    const fn flag(&mut self, flag: u32) {
        if self.sr & flag != 0 {
            self.sr |= OVR;
        }
        self.sr |= flag;
    }

    /// A capture of `value` into the FIFO; into a full FIFO, an overrun.
    fn capture(&mut self, value: u32) {
        if self.caps == CAPTURES {
            self.sr |= OVR;
            return;
        }
        self.fifo[(self.head + self.caps) % CAPTURES] = value;
        self.caps += 1;
        self.captures += 1;
    }

    /// A start at `s`: the source's ticks after `s`, from 0; a burst loads `CCR` from `TABLE[0]` (`timer_start`).
    fn start(&mut self, s: BenchCycle) {
        self.running = true;
        self.edges = Edges::new(self.source(), s.instant());
        self.base = 0;
        self.matched = false;
        self.updates = 0;
        if self.burst != 0 {
            self.ccr = self.table[0];
            self.step = 1;
        }
        self.outs.set(START, s.trigger());
        self.set_output();
    }

    /// A stop, `CNT` held at `held`.
    fn stop(&mut self, held: u32) {
        self.held = held;
        self.running = false;
        self.set_output();
    }

    /// The pending `PSC` and `ARR` act.
    const fn reload(&mut self) {
        if let Some(arr) = self.arr_next.take() {
            self.arr = arr;
        }
        if let Some(psc) = self.psc_next.take() {
            self.psc = psc;
        }
    }

    /// The event at the head of [`Timer::next`], at `at`: a match, or an update (`timer_fire`).
    fn fire(&mut self, at: BenchCycle, update: bool) {
        if !update {
            self.matched = true;
            self.flag(CCIF);
            self.matches += 1;
            if self.capsel() == 1 {
                self.capture(self.ccr);
            }
            self.set_output();
            return;
        }
        let period = (u64::from(self.arr) + 1).saturating_mul(self.divisor());
        self.base = self.base.saturating_add(period);
        self.reload();
        self.matched = false;
        self.flag(UIF);
        self.wraps += 1;
        self.outs.set(UPDATE, at.trigger());
        if self.cksel() == 3 {
            self.outs.set(BUS_UPDATE, at.trigger());
        }
        if self.burst != 0 {
            self.updates = self.updates.wrapping_add(1);
            if self.updates >= self.burst {
                self.stop(0);
                return;
            }
            self.ccr = self.table[self.step as usize % TABLE_SIZE];
            self.step = self.step.wrapping_add(1);
        }
        self.set_output();
    }

    /// The wake-up at `at`: the events due fire in order, then a pending start; the slot set again.
    pub(crate) fn wake(&mut self, view: &mut View<'_>, at: Instant) {
        let t = BenchCycle::of(at);
        while let Some((event, update)) = self.next().filter(|&(event, _)| event <= t) {
            self.fire(event, update);
        }
        // A pending start is due at its own instant, which its trigger's reaction set with EN and TRGEN, and no access
        // comes between: the bus wakes the models due at an instant before it returns.
        // #[gamma::skip(relational.le_to_ge, reason = "a wake-up at its own slot: the pending start's instant is the slot")]
        if self.start_at.take_if(|start| *start <= t).is_some() {
            self.start(t);
        }
        self.schedule(view);
    }

    /// `CMPOK` set for each instant at or before `t` (`timer_cmpok`).
    fn settle(&mut self, t: BenchCycle) {
        let mut kept = 0;
        for k in 0..self.cmpoks {
            let at = self.cmpok[k];
            if at <= t {
                self.sr |= CMPOK;
            } else {
                self.cmpok[kept] = at;
                kept += 1;
            }
        }
        self.cmpoks = kept;
    }

    /// The register `reg` at the access's instant `t` (`timer_read`): `CNT` counts at it as it is, and `SR` computes
    /// the bench cycle only where a compare is pending.
    fn read(&mut self, reg: u32, t: AccessInstant<'_>) -> u32 {
        match reg {
            CTRL => self.ctrl,
            PSC => self.psc_next.unwrap_or(self.psc),
            ARR => self.arr_next.unwrap_or(self.arr),
            CNT => self.cnt(t),
            SR => {
                // #[gamma::skip(relational.gt_to_ge, cond.always_true, reason = "a shortcut: with no compare pending there is none to settle")]
                if self.cmpoks > 0 {
                    self.settle(BenchCycle::of(t.into()));
                }
                core::mem::take(&mut self.sr)
            }
            CCR => self.ccr,
            CAPT => {
                if self.caps == 0 {
                    return 0;
                }
                let value = self.fifo[self.head];
                self.head = (self.head + 1) % CAPTURES;
                self.caps -= 1;
                value
            }
            #[expect(clippy::cast_possible_truncation, reason = "at most CAPTURES, 32")]
            CAPN => self.caps as u32,
            BURST => self.burst,
            TABLE..TABLE_END => self.table[((reg - TABLE) / 4) as usize],
            _ => 0,
        }
    }

    /// `value` written to the register `reg` at `t` (`timer_write`); the slot set again where the next event may move.
    fn write(&mut self, view: &mut View<'_>, reg: u32, value: u32, t: BenchCycle) {
        let en = self.ctrl & EN != 0;
        match reg {
            CTRL => {
                self.control(value, t);
                self.schedule(view);
            }
            PSC if en => self.psc_next = Some(value),
            PSC => {
                self.psc = value;
                self.psc_next = None;
            }
            ARR if en => self.arr_next = Some(value),
            ARR => {
                self.arr = value;
                self.arr_next = None;
            }
            EGR => {
                // UG: an update now, without UIF and without a trigger: the count from 0, a pending ARR and PSC act.
                if value & 1 != 0 && self.running {
                    self.reload();
                    self.base = self.edges.count(t.instant());
                    self.matched = false;
                    self.set_output();
                    self.schedule(view);
                }
            }
            CCR => {
                self.ccr = value;
                // #[gamma::skip(logical.and_remove_left, reason = "matched of a stopped timer, which every start computes again")]
                self.matched = self.running && value <= self.cnt(t.instant());
                self.settle(t);
                self.compared(t);
                self.set_output();
                self.schedule(view);
            }
            BURST => self.burst = value,
            TABLE..TABLE_END => self.table[((reg - TABLE) / 4) as usize] = value,
            _ => {}
        }
    }

    /// `value` written to `CTRL` at `t`: `EN` rising starts, or arms with `TRGEN`; `EN` falling stops. Open: a change of
    /// `CKSEL` or `TRGEN` while `EN` is set restarts in one operation, which no kernel makes
    /// (specs/architecture/bench-board.md, "Limits").
    fn control(&mut self, value: u32, t: BenchCycle) {
        let old = self.ctrl;
        self.ctrl = value & CTRL_BITS;
        if value & EN == 0 {
            // #[gamma::skip(cond.always_true, reason = "the stop of a stopped timer holds the same count")]
            if self.running {
                self.stop(self.cnt(t.instant()));
            }
            return;
        }
        if old & EN != 0 && (old ^ value) & RESTART_BITS == 0 {
            return;
        }
        // #[gamma::skip(cond.always_false, reason = "the stop before a restart, which the start overwrites")]
        // #[gamma::skip(cond.always_true, reason = "the stop before a restart, which the start overwrites")]
        // #[gamma::skip(cond.negate, reason = "the stop before a restart, which the start overwrites")]
        if self.running {
            // #[gamma::skip(stmt.delete_call, reason = "the stop before a restart, which the start overwrites")]
            // #[gamma::skip(literal.int_increment, reason = "the stop before a restart, which the start overwrites")]
            self.stop(0);
        }
        if value & TRGEN == 0 {
            self.start(t);
        } else {
            self.held = 0;
        }
    }

    /// `CMPOK`'s instant of a compare written at `t`: the source's third tick after it, computed with the source then
    /// (`FAILED_APPROACHES.md`, "A lazy value converted at read time with the current clock"). Writes within one tick set
    /// it at one instant, kept once.
    fn compared(&mut self, t: BenchCycle) {
        // #[gamma::skip(fallback.map_or_to_default, reason = "the source always has a third tick after a write: the None instant is never taken")]
        let at = Edges::new(self.source(), t.instant())
            .at(CMPOK_TICKS)
            .map_or(NEVER, BenchCycle::of);
        if self.cmpoks > 0 && self.cmpok[self.cmpoks - 1] == at {
            return;
        }
        if self.cmpoks == CMPOKS {
            self.cmpoks -= 1;
        }
        self.cmpok[self.cmpoks] = at;
        self.cmpoks += 1;
    }

    /// The reaction to `TIMn-1`'s update: with `EN` and `TRGEN`, a start at its instant; with `CAPSEL` 2, in the
    /// wake-up at the instant, after the wave's edges, so that an edge of the same wave captures the run before it
    /// (specs/architecture/bench-board.md, "Two changes in one wave").
    pub(crate) fn on_trigger(&mut self, view: &mut View<'_>, change: Change<Digital>) {
        // #[gamma::skip(logical.or_remove_left, reason = "the update line carries pulses alone, each set at its rise, so each change of it is a rise")]
        if change.edge() != Some(Level::High) || self.ctrl & (EN | TRGEN) != EN | TRGEN {
            return;
        }
        let t = BenchCycle::of(change.at);
        // #[gamma::skip(cond.always_true, reason = "the deferred start for every CAPSEL: only CAPSEL 2 reaches it with an edge")]
        if self.capsel() == 2 {
            self.start_at = Some(t);
        } else {
            self.start(t);
        }
        self.schedule(view);
    }

    /// The reaction to an edge of `TIMn-1`'s output: counting with `CAPSEL` 2, a capture of `CNT` at its instant.
    pub(crate) fn on_edge(&mut self, change: Change<Digital>) {
        let captures = self.running && self.capsel() == 2;
        // #[gamma::skip(logical.and_remove_left, reason = "the output line carries levels alone, so each change of it is an edge")]
        if change.edge().is_some() && captures {
            self.capture(self.cnt(BenchCycle::of(change.at).instant()));
        }
    }

    /// The reaction to a switch of the bus clock: counting on it, the edges after the switch on the new clock.
    pub(crate) fn on_bus(&mut self, view: &mut View<'_>, change: Change<Digital>) {
        // #[gamma::skip(logical.and_remove_left, reason = "a stopped timer's clock change: every start takes the clock again")]
        if self.running && self.cksel() == 3 {
            self.edges.change(change);
            self.schedule(view);
        }
    }
}

/// The timer as the bus sees it: one callback range over its slot, both ways, and no bytes.
impl MemoryView for Timer {
    const SIZE: u32 = SLOT;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = WHOLE_SLOT;

    /// A word's read at its instant; 0 while the clock block's `ENR` bit is clear.
    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        let reg = register(&access)?;
        // The gate's line carries levels alone, so the test needs no instant, which costs a read 14 host instructions.
        if *self.gate.signal() == Digital::LOW {
            return Ok(0);
        }
        Ok(Self::read(self, reg, access.instant()))
    }

    /// A word's write at its instant; nothing while the clock block's `ENR` bit is clear.
    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        let reg = register(&access)?;
        if *self.gate.signal() != Digital::LOW {
            let t = BenchCycle::of(access.instant().into());
            Self::write(self, view, reg, value, t);
        }
        Ok(())
    }
}
