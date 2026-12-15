//! sigbench's bench blocks (specs/planned/connections/bench-models.md): four timers, a converter, and a clock block,
//! each a model with a 4 KB target at its offset from [`SIG_PERIPHERALS`], tied by the chip's connections. Their rules
//! are sigbench-competitors.md's "Behavior the models share", the C model's (`tools/bench/peripherals/
//! sig_peripherals.c`); each lives at the function that keeps it.
//!
//! Every instant a model keeps is a [`BenchCycle`], a cycle of the 160 MHz bench clock: an access of the 160 MHz core
//! is one, and a model event at a source's edge takes effect at the bench clock's first edge at or after it, so every
//! slot a model sets is a bench edge (`on-the-bench-grid`). Each block is a view of no bytes with one callback range
//! over its 4 KB, both ways: the model's fields are the one source of truth, and a read computes its value at its
//! instant.

mod clock_block;
mod converter;
#[cfg(test)]
mod tests;
mod timer;

use sim::memory::{Access, BusFault, Width};
use sim::time::{Clock, CycleAt, Freq, Instant};

pub(crate) use clock_block::ClockBlock;
pub(crate) use converter::Converter;
pub(crate) use timer::Timer;

/// The window's base, feature 2's fixed base, which `bench/firmware/sigbench/sig_regs.h` names too.
pub(crate) const SIG_PERIPHERALS: u32 = 0x4041_0000;
/// The timers' offsets from the base, `TIM0` to `TIM3`.
pub(crate) const TIM: [u32; 4] = [0x0000, 0x1000, 0x2000, 0x3000];
/// The converter's offset.
pub(crate) const ADC: u32 = 0x6000;
/// The clock block's offset.
pub(crate) const CLK: u32 = 0x8000;
/// The bytes of a block.
const BLOCK: u32 = 0x1000;

/// The bench clock, the test machines' core clock of 160 MHz ([`crate::cpu_only`]), anchored at reset: an edge every
/// 6 250 ps.
const BENCH: Clock = Clock::new(crate::cpu_only::CLOCK, Instant::from_ps(0));
/// The slow clock, 32.768 kHz, anchored at reset.
// compile-time: 32.768 kHz is in 1 Hz to 10^12 Hz.
const KHZ32: Clock = match Freq::from_hz(32_768) {
    Ok(freq) => Clock::new(freq, Instant::from_ps(0)),
    Err(_) => panic!("32.768 kHz is a frequency"),
};
/// The 48 MHz clock, anchored at reset: the bus clock's source at reset.
// compile-time: 48 MHz is in 1 Hz to 10^12 Hz.
const MHZ48: Clock = match Freq::from_hz(48_000_000) {
    Ok(freq) => Clock::new(freq, Instant::from_ps(0)),
    Err(_) => panic!("48 MHz is a frequency"),
};
/// The 120 MHz clock, anchored at reset.
// compile-time: 120 MHz is in 1 Hz to 10^12 Hz.
const MHZ120: Clock = match Freq::from_hz(120_000_000) {
    Ok(freq) => Clock::new(freq, Instant::from_ps(0)),
    Err(_) => panic!("120 MHz is a frequency"),
};

/// A cycle of the bench clock, counted from reset: the instant of every event and access of the sig models.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct BenchCycle(u64);

impl BenchCycle {
    /// The bench clock's first edge at or after `t`: an access of the 160 MHz core, which falls on one, exactly; a
    /// source's edge, the edge its event takes effect at.
    pub(crate) fn of(t: Instant) -> Self {
        Self(BENCH.first_at_or_after(t).get())
    }

    /// The instant of the edge; the last instant past the range.
    pub(crate) fn instant(self) -> Instant {
        BENCH.edge(CycleAt::new(self.0)).unwrap_or(Instant::MAX)
    }

    /// The cycles since reset.
    pub(crate) const fn get(self) -> u64 {
        self.0
    }

    /// The cycle `n` cycles later.
    const fn after(self, n: u64) -> Self {
        Self(self.0.saturating_add(n))
    }
}

/// The register of a word access in its block, its offset; a byte or a halfword is a bus fault.
fn register(access: &Access) -> Result<u32, BusFault> {
    if access.width() == Width::W32 {
        Ok(access.offset())
    } else {
        Err(BusFault::new())
    }
}

/// The six blocks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SigPeripherals {
    /// `TIM0` to `TIM3`.
    pub(crate) tim: [Timer; 4],
    /// The converter.
    pub(crate) adc: Converter,
    /// The clock block.
    pub(crate) clk: ClockBlock,
}

/// The events sigbench's bench models counted since reset (sigbench-competitors.md, "Events").
///
/// Each kind as the C model's `sp_events` counts it: each timer's updates (not a forced one), its matches, and its
/// captures, the converter's codes into its ring, and the clock block's switches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SigEvents {
    /// The updates of `TIM0` to `TIM3`.
    pub wraps: [u64; 4],
    /// Their matches.
    pub matches: [u64; 4],
    /// Their captures into their FIFOs.
    pub captures: [u64; 4],
    /// The converter's codes into its ring.
    pub codes: u64,
    /// The clock block's switches.
    pub switches: u64,
}

impl SigEvents {
    /// The counts in the C model's order of `sp_events`' kinds: the wraps, the matches, the captures, the codes, the
    /// switches.
    #[must_use]
    pub fn kinds(&self) -> [u64; 14] {
        // #[gamma::skip(literal.int_increment, reason = "every entry is written after")]
        let mut kinds = [0; 14];
        kinds[..4].copy_from_slice(&self.wraps);
        kinds[4..8].copy_from_slice(&self.matches);
        kinds[8..12].copy_from_slice(&self.captures);
        kinds[12] = self.codes;
        kinds[13] = self.switches;
        kinds
    }
}

impl SigPeripherals {
    /// The events since reset.
    pub(crate) fn events(&self) -> SigEvents {
        let mut events = SigEvents {
            codes: self.adc.codes(),
            switches: self.clk.switches(),
            ..SigEvents::default()
        };
        for (n, timer) in self.tim.iter().enumerate() {
            (events.wraps[n], events.matches[n], events.captures[n]) = timer.events();
        }
        events
    }
}
