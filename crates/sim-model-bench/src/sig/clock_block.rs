//! The clock block, `CLK` (specs/architecture/bench-board.md, "The clock block"; `sig_peripherals.c`'s `clk_*`).

use core::num::NonZeroU64;

use sim::memory::{Access, BusFault, CallbackRange, MemoryView, View};
use sim::signal::{Change, Input, Level, Output, Pulses};
use sim::time::{Clock, CycleAt};

use super::{BLOCK, BenchCycle, MHZ48, MHZ120, register};

const SRC: u32 = 0x00;
const DIV: u32 = 0x04;
const SR: u32 = 0x08;
const ENR: u32 = 0x0C;

/// `SR`'s flags: `SWF`, the source in use at bit 1, and `OVR`.
const SWF: u32 = 1;
const OVR: u32 = 1 << 8;
/// `ENR`'s bits, one per timer.
const ENR_BITS: u32 = 0xF;

/// The bus clock of the source `src` (0 48 MHz, 1 120 MHz) and the divider `div`: every (`div` + 1)-th tick of the
/// source, counted from reset.
fn bus_clock(src: u32, div: u32) -> Clock {
    let source = if src == 0 { MHZ48 } else { MHZ120 };
    source.divided(
        NonZeroU64::MIN.saturating_add(u64::from(div)),
        CycleAt::ZERO,
    )
}

/// The clock block's registers, its bus clock, and its signals. It has no slot: it acts in its callbacks and in its
/// reactions to the timers' updates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ClockBlock {
    /// `SRC` and `DIV` as written; a write of either is pending until `TIM3`'s next update.
    src: u32,
    div: u32,
    pending: bool,
    /// `SWF` and `OVR`.
    sr: u32,
    enr: u32,
    /// The source in use.
    bus_src: u32,
    /// The instant of the last switch: a bus timer's update at it doesn't see its `SWF`.
    switched: Option<BenchCycle>,
    /// The switches since reset.
    switches: u64,
    /// The bus clock: the timers' source with `CKSEL` 3.
    pub(crate) bus: Output<Clock>,
    /// `ENR`'s bit of each timer: its register interface on.
    pub(crate) enr_out: [Output<Level>; 4],
    /// Each timer's update while on the bus clock.
    pub(crate) bus_updates: [Input<Pulses>; 4],
    /// `TIM3`'s update: the switch.
    pub(crate) switch: Input<Pulses>,
}

impl Default for ClockBlock {
    fn default() -> Self {
        Self {
            src: 0,
            div: 0,
            pending: false,
            sr: 0,
            enr: ENR_BITS,
            bus_src: 0,
            // #[gamma::skip(option.none_to_some, reason = "a reset value that every start sets again before a read")]
            switched: None,
            switches: 0,
            bus: Output::new(bus_clock(0, 0)),
            enr_out: [Output::new(Level::High); 4],
            bus_updates: [Input::new(Pulses::ZERO); 4],
            switch: Input::new(Pulses::ZERO),
        }
    }
}

impl ClockBlock {
    /// Its switches since reset.
    pub(crate) const fn switches(&self) -> u64 {
        self.switches
    }

    /// The register `reg` (`clk_read`): `SR` returns `SWF`, the source in use, and `OVR`, and clears `SWF` and `OVR`.
    fn read(&mut self, reg: u32) -> u32 {
        match reg {
            SRC => self.src,
            DIV => self.div,
            SR => core::mem::take(&mut self.sr) | self.bus_src << 1,
            ENR => self.enr,
            _ => 0,
        }
    }

    /// `value` written to the register `reg` (`clk_write`): `SRC` and `DIV` take effect at `TIM3`'s next update.
    fn write(&mut self, reg: u32, value: u32) {
        match reg {
            SRC => {
                self.src = value;
                self.pending = true;
            }
            DIV => {
                self.div = value;
                self.pending = true;
            }
            ENR => {
                self.enr = value & ENR_BITS;
                for (n, out) in self.enr_out.iter_mut().enumerate() {
                    out.set(Level::from((self.enr >> n) & 1 != 0));
                }
            }
            _ => {}
        }
    }

    /// The reaction to `TIM3`'s update: a write pending, the switch, `SWF`, and `OVR` where `SWF` was still set
    /// (`clk_switch`). The bus clock counts the old source's ticks up to the switch and the new one's after it, which
    /// each timer on it takes as a change of its clock.
    pub(crate) fn on_switch(&mut self, change: Change<Pulses>) {
        if !self.pending {
            return;
        }
        self.bus_src = self.src & 1;
        self.bus.set(bus_clock(self.bus_src, self.div));
        self.pending = false;
        if self.sr & SWF != 0 {
            self.sr |= OVR;
        }
        self.sr |= SWF;
        self.switched = Some(BenchCycle::of(change.at));
        self.switches += 1;
    }

    /// The reaction to a bus timer's update at `t`: `OVR` where `SWF` was set before `t`. A switch at `t` doesn't count,
    /// so the result is the same in either order of the two changes of one wave (specs/architecture/bench-board.md,
    /// "Two changes in one wave").
    pub(crate) fn on_bus_update(&mut self, change: Change<Pulses>) {
        let t = BenchCycle::of(change.at);
        if self.sr & SWF != 0 && self.switched.is_some_and(|at| at < t) {
            self.sr |= OVR;
        }
    }
}

/// The clock block as the bus sees it: one callback range over its 4 KB, both ways, and no bytes.
impl MemoryView for ClockBlock {
    const SIZE: u32 = BLOCK;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: BLOCK,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        Ok(Self::read(self, register(&access)?))
    }

    fn write(
        &mut self,
        _: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        Self::write(self, register(&access)?, value);
        Ok(())
    }
}
