//! A test-only wire: the interpreted state machine and the fake target on SWCLK, SWDIO, and NRST, with DMA that
//! keeps the TX FIFO full from the TX words and drains the RX FIFO.
//!
//! Every cycle it checks the host's side of the protocol: SWDIO's level and direction change only while SWCLK is
//! low, the host never drives SWDIO while the target does, and NRST is never driven high. Released, SWDIO and NRST
//! are high (the target's pull-ups) and SWCLK low.

use super::packet::Packet;
use super::pio::Pio;
use super::program::{NRST, Pacing, SWCLK, SWDIO, Write};
use super::target::Target;
use fw_protocol::Pin;
use std::collections::VecDeque;

/// One sample of the pins after a cycle or a forced instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Sample {
    /// SWCLK.
    pub(super) swclk: bool,
    /// The host's SWDIO, `None` while it doesn't drive it.
    pub(super) swdio: Option<bool>,
}

/// The wire.
#[derive(Debug)]
pub(super) struct Wire {
    /// The state machine.
    pub(super) pio: Pio,
    /// The target.
    pub(super) target: Target,
    /// The TX words DMA hasn't written yet.
    pending: VecDeque<u32>,
    /// The RX words DMA read.
    pub(super) rx: Vec<u32>,
    /// The pins after each cycle and forced instruction.
    pub(super) samples: Vec<Sample>,
    /// The host's breaks of the protocol.
    pub(super) violations: Vec<String>,
    /// The GPIO inputs after the last cycle.
    inputs: u32,
}

/// Whether GPIO `pin` is set in `bits`.
const fn bit(bits: u32, pin: Pin) -> bool {
    bits >> pin.get() & 1 == 1
}

impl Wire {
    /// A wire with `pio` and an idle target.
    pub(super) fn new(pio: Pio) -> Self {
        Self {
            pio,
            target: Target::new(),
            pending: VecDeque::new(),
            rx: Vec::new(),
            samples: Vec::new(),
            violations: Vec::new(),
            inputs: 0,
        }
    }

    /// SWCLK's level.
    pub(super) fn swclk(&self) -> bool {
        bit(self.pio.dirs & self.pio.levels, SWCLK)
    }

    /// The host's SWDIO, `None` while it doesn't drive it.
    pub(super) fn swdio(&self) -> Option<bool> {
        bit(self.pio.dirs, SWDIO).then_some(bit(self.pio.levels, SWDIO))
    }

    /// Observes the pins after a cycle or a forced instruction, from `before`, the host's SWDIO before it.
    fn observe(&mut self, before: Option<bool>) {
        let rose = self.swclk() && !bit(self.inputs, SWCLK);
        let swdio = self.swdio();
        let at = self.samples.len();
        if swdio != before && self.swclk() {
            self.violations
                .push(format!("sample {at}: SWDIO changed while SWCLK is high"));
        }
        if bit(self.pio.dirs & self.pio.levels, NRST) {
            self.violations
                .push(format!("sample {at}: NRST driven high"));
        }
        if rose {
            self.target.rising(swdio);
        }
        if swdio.is_some() && self.target.drive.is_some() {
            self.violations.push(format!(
                "sample {at}: the host drives SWDIO while the target does"
            ));
        }
        self.samples.push(Sample {
            swclk: self.swclk(),
            swdio,
        });
        let nrst = !bit(self.pio.dirs, NRST) || bit(self.pio.levels, NRST);
        let line = swdio.or(self.target.drive).unwrap_or(true);
        self.inputs = u32::from(self.swclk()) << SWCLK.get()
            | u32::from(line) << SWDIO.get()
            | u32::from(nrst) << NRST.get();
    }

    /// Runs one cycle: DMA first.
    pub(super) fn cycle(&mut self) {
        while self.pio.tx.len() < 4
            && let Some(word) = self.pending.pop_front()
        {
            self.pio.tx.push_back(word);
        }
        let before = self.swdio();
        self.pio.cycle(self.inputs);
        self.rx.extend(self.pio.rx.drain(..));
        self.observe(before);
    }

    /// Runs `cycles` cycles.
    pub(super) fn run(&mut self, cycles: usize) {
        for _ in 0..cycles {
            self.cycle();
        }
    }

    /// Sends the TX words of `packets` and runs until the state machine stalls with every word taken; answers the
    /// cycles it ran.
    pub(super) fn send(&mut self, packets: &[Packet]) -> usize {
        self.pending
            .extend(packets.iter().flat_map(|packet| packet.words()));
        let mut cycles = 0;
        loop {
            self.cycle();
            cycles += 1;
            if self.pending.is_empty()
                && self.pio.tx.is_empty()
                && self.pio.stalled
                && self.pio.osr_count >= 32
            {
                return cycles;
            }
            assert!(cycles < 10_000_000, "the program runs on");
        }
    }

    /// Forces `instructions` at `pacing`: two cycles after each at half-bit pace.
    pub(super) fn force(&mut self, instructions: &[u16], pacing: Pacing) {
        let cycles = match pacing {
            Pacing::Now => 0,
            Pacing::HalfBit => 2,
        };
        for &word in instructions {
            let before = self.swdio();
            self.pio.force(word, self.inputs);
            self.observe(before);
            self.run(cycles);
        }
    }

    /// Runs the driver's `write`.
    pub(super) fn apply(&mut self, write: &Write) {
        match write {
            Write::Reg(reg, values) => {
                for &value in values {
                    self.pio.write(*reg, value);
                }
            }
            Write::Forced(instructions, pacing) => self.force(instructions, *pacing),
        }
    }
}

mod tests;
