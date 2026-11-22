//! The batch format of the SWD packet program: the TX words of each packet and the RX words it answers.
//!
//! A transfer packet is two TX words, read by the program as one bit stream from bit 0 of the first word on: the
//! slot of `transfer` (5 bits), the request byte (8), the slot of `data` for a read or of `write_turn` for a write
//! (5), the count 32 (13 bits, so the packet ends at a word boundary), the 32 bits of write data, and their parity
//! (zeros for a read). It answers two RX words, the 36 bits it sampled from bit 0 of A on: A, the acknowledgment in
//! bits 0 to 2 (in wire order from bit 0) and data bits 0 to 28 in bits 3 to 31; and B, data bits 29 to 31 in bits 28
//! to 30, the parity in bit 31, and bits 0 to 27 zero. The data is the read data or a write's echo.
//!
//! A pins packet is one TX word: the slot of `levels` and, from bit 5 on, the directions of GPIO 17 to 22. It answers
//! one RX word: the levels of the 32 GPIOs from GPIO 17 in bit 0, wrapping round to GPIO 16 in bit 31, those of GPIO
//! 17 to 22 in bits 0 to 5.
//!
//! An idle packet of n idle cycles, 1 to 2^27, is one TX word: the slot of `idle` (5 bits) and the count n - 1 (27).
//! The program drives SWDIO and clocks n cycles with SWDIO low; it answers one RX word that the driver doesn't use.
//!
//! After an acknowledgment other than OK, the failed packet answers A, the acknowledgment in bits 29 to 31 (in wire
//! order from bit 29), and B, "not run": every TX word after it answers `0xFFFF_FFFF`. Bit 0 marks "not run", which
//! no B of a packet that ran sets. Every packet answers as many RX words as it has TX words.
//!
//! ```text
//!  TX   bit 0      5           13      18             31               63
//!           │pc 5  │request 8  │pc 5   │count 13 = 32 │data 32         │parity
//!
//!  RX   bit 0      3                            32             60    63
//!           │ack 3 │data 0 to 28                │0             │data │parity
//!
//!  TX   bit 0      5                            31
//!           │pc 5  │count 27 = n-1              │
//! ```

use super::program::{
    DATA, Divider, IDLE, LEVELS, PINS_CYCLES, READ_CYCLES, REFILL_CYCLES, TRANSFER, WRITE_CYCLES,
    WRITE_TURN,
};
use probe_rs::architecture::arm::dp::{DpRegister, RdBuff};
use probe_rs::architecture::arm::{DapError, RegisterAddress};
use probe_rs::probe::WireProtocol;

/// The count of the data loop: 33 bits, data and parity.
const DATA_COUNT: u32 = 32;
/// Bit 0 of B: "not run".
const NOT_RUN: u32 = 1;
/// The first bit of the acknowledgment in a failed packet's A.
const ACK_SHIFT: u32 = 29;
/// The bit of NRST among the `out` pins.
const NRST_BIT: u32 = 5;
/// The `APnDP` bit of a request byte.
const AP: u8 = 1 << 1;
/// The idle cycles of the longest idle packet, whose count n - 1 fills its 27 bits.
pub(crate) const LONGEST_IDLE: u32 = 1 << 27;
/// The idle cycles of the trailing idle packet.
const TRAILING_IDLE: u32 = 44;
/// The PIO cycles of an idle packet besides its 4 per idle cycle: the entry, the direction, the count, and the
/// answer.
const IDLE_OVERHEAD: u32 = 4;
/// The PIO cycles of an SWD bit.
const CYCLES_PER_BIT: u32 = 4;

/// NRST's state in a pins packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Nrst {
    /// Pulled low.
    Asserted,
    /// Released, so the target's pull-up raises it.
    Released,
}

/// The length of an idle packet in idle cycles, n: 1 to 2^27.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Idle(u32);

impl Idle {
    /// The idle packet after an AP access that ends a batch.
    pub(crate) const TRAILING: Self = Self(TRAILING_IDLE);
    /// The shortest idle packet, one cycle.
    pub(crate) const SHORTEST: Self = Self(1);

    /// The longest idle packet of at most `cycles` idle cycles; `None` for 0.
    pub(crate) fn within(cycles: u32) -> Option<Self> {
        (cycles > 0).then(|| Self(cycles.min(LONGEST_IDLE)))
    }

    /// The clock limit at `divider`: the longest idle packet that runs with one write packet and its trailing idle
    /// packet within a batch's time, the first packet's refill included. Every divider fits at least the shortest:
    /// the slowest clock, 2 kHz, fits 404 idle cycles.
    pub(crate) fn clock_limit(divider: Divider) -> Self {
        Self(
            ((divider.batch_cycles() - BESIDE_CLOCK_LIMIT - IDLE_OVERHEAD) / CYCLES_PER_BIT)
                .min(LONGEST_IDLE),
        )
    }

    /// Its idle cycles, n.
    pub(crate) const fn cycles(self) -> u32 {
        self.0
    }
}

/// The PIO cycles of a batch at the clock limit besides its idle packet: the first packet's refill, one write packet,
/// and its trailing idle packet.
const BESIDE_CLOCK_LIMIT: u32 =
    REFILL_CYCLES + WRITE_CYCLES + Packet::Idle(Idle::TRAILING).cycles();

const _: () = {
    // compile-time: a divider is at most the slowest's, so its batch cycles are at least the slowest's; that these
    // fit the shortest idle packet beside the refill, a write, and the trailing idle packet makes `Idle::clock_limit`
    // total, at least one idle cycle and with no subtraction below 0
    assert!(
        Packet::Idle(Idle::SHORTEST).cycles() + BESIDE_CLOCK_LIMIT
            <= Divider::SLOWEST.batch_cycles()
    );
};

/// One packet of a batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Packet {
    /// An SWD read of a DP or AP register.
    Read {
        /// The request byte.
        request: u8,
    },
    /// An SWD write of a DP or AP register.
    Write {
        /// The request byte.
        request: u8,
        /// The data.
        data: u32,
    },
    /// The pins packet: SWDIO driven, NRST as given.
    Pins(Nrst),
    /// Idle cycles with SWDIO driven low.
    Idle(Idle),
}

/// What a packet answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Answer {
    /// It ran: the read data, a write's echo, or the levels.
    Done(u32),
    /// A read whose parity doesn't match its data.
    Parity,
    /// The acknowledgment wasn't OK, so the packets after it didn't run.
    Failed(DapError),
}

/// The request byte (Arm IHI 0031H §B4.2, p. B4-107): start, `APnDP`, `RnW`, `A2`, `A3`, parity, stop 0, park 1.
fn request(address: RegisterAddress, read: bool) -> u8 {
    let fields = u8::from(address.is_ap()) | u8::from(read) << 1 | address.a2_and_3();
    let parity = u8::from(fields.count_ones() % 2 == 1);
    1 | fields << 1 | parity << 5 | 1 << 7
}

impl Packet {
    /// A read of `address`.
    pub(crate) fn read(address: RegisterAddress) -> Self {
        Self::Read {
            request: request(address, true),
        }
    }

    /// A write of `data` to `address`.
    pub(crate) fn write(address: RegisterAddress, data: u32) -> Self {
        Self::Write {
            request: request(address, false),
            data,
        }
    }

    /// The TX words: two for a transfer, one for the pins packet and for an idle packet.
    pub(crate) fn words(self) -> Vec<u32> {
        match self {
            Self::Read { request } => transfer(request, DATA, 0).to_vec(),
            Self::Write { request, data } => transfer(request, WRITE_TURN, data).to_vec(),
            Self::Pins(nrst) => vec![u32::from(LEVELS) | u32::from(directions(nrst)) << 5],
            Self::Idle(idle) => vec![u32::from(IDLE) | (idle.cycles() - 1) << 5],
        }
    }

    /// The number of TX words, which is also the number of RX words it answers.
    pub(crate) fn len(self) -> usize {
        match self {
            Self::Read { .. } | Self::Write { .. } => 2,
            Self::Pins(_) | Self::Idle(_) => 1,
        }
    }

    /// The PIO cycles it takes, from its `out pc` at the entry to the next, with the TX FIFO never empty.
    pub(crate) const fn cycles(self) -> u32 {
        match self {
            Self::Read { .. } => READ_CYCLES,
            Self::Write { .. } => WRITE_CYCLES,
            Self::Pins(_) => PINS_CYCLES,
            Self::Idle(idle) => CYCLES_PER_BIT * idle.cycles() + IDLE_OVERHEAD,
        }
    }

    /// Whether it's an SWD transfer, a read or a write.
    pub(crate) const fn is_transfer(self) -> bool {
        match self {
            Self::Read { .. } | Self::Write { .. } => true,
            Self::Pins(_) | Self::Idle(_) => false,
        }
    }

    /// Whether it can find the AP still busy with `before`, the packet before it: an AP access, a read or a write, a
    /// DP write, or the read of `RDBUFF`, after an AP access.
    pub(crate) fn follows_ap_access(self, before: Self) -> bool {
        before.is_ap_access()
            && (self.is_ap_access()
                || matches!(self, Self::Write { .. })
                || self == Self::read(RdBuff::ADDRESS.into()))
    }

    /// The idle packet that goes after it when it ends a batch: one after an AP access, so the SW-DP gets SWCLK cycles
    /// to finish the AP transaction before the clock stops until the next batch; none after any other packet.
    pub(crate) fn trailing_idle(self) -> Option<Self> {
        self.is_ap_access().then_some(Self::Idle(Idle::TRAILING))
    }

    /// Whether it's a read or a write of an AP register.
    const fn is_ap_access(self) -> bool {
        match self {
            Self::Read { request } | Self::Write { request, .. } => request & AP != 0,
            Self::Pins(_) | Self::Idle(_) => false,
        }
    }

    /// What it answered with its RX words `a` and `b`; the pins packet answers only `a`, and an idle packet nothing.
    pub(crate) fn answer(self, a: u32, b: u32) -> Option<Answer> {
        match self {
            Self::Read { .. } | Self::Write { .. } if b & NOT_RUN != 0 => {
                Some(Answer::Failed(acknowledgment(a >> ACK_SHIFT)))
            }
            Self::Read { .. } if (data(a, b).count_ones() % 2 == 1) != (b >> 31 == 1) => {
                Some(Answer::Parity)
            }
            Self::Read { .. } | Self::Write { .. } => Some(Answer::Done(data(a, b))),
            Self::Pins(_) => Some(Answer::Done(a)),
            Self::Idle(_) => None,
        }
    }
}

/// The data of a transfer that ran: A holds the acknowledgment in bits 0 to 2 and data bits 0 to 28, B data bits 29
/// to 31 in bits 28 to 30 and the parity in bit 31.
fn data(a: u32, b: u32) -> u32 {
    a >> 3 | (b >> 28 & 7) << 29
}

/// The two TX words of a transfer packet.
fn transfer(request: u8, next: u8, data: u32) -> [u32; 2] {
    let parity = data.count_ones() % 2;
    [
        u32::from(TRANSFER)
            | u32::from(request) << 5
            | u32::from(next) << 13
            | DATA_COUNT << 18
            | data << 31,
        data >> 1 | parity << 31,
    ]
}

/// The directions of GPIO 17 to 22 in a pins packet: SWDIO driven, NRST driven low when asserted.
fn directions(nrst: Nrst) -> u8 {
    let nrst = match nrst {
        Nrst::Asserted => 1,
        Nrst::Released => 0,
    };
    1 | nrst << NRST_BIT
}

/// The error of the acknowledgment `ack`, in wire order from bit 0 (Arm IHI 0031H §B4.2, Table B4-1).
fn acknowledgment(ack: u32) -> DapError {
    match ack {
        0b010 => DapError::WaitResponse,
        0b100 => DapError::FaultResponse,
        0b111 => DapError::NoAcknowledge,
        _ => DapError::Protocol(WireProtocol::Swd),
    }
}

/// The levels of SWDIO and NRST in a pins packet's answer, `(swdio, nrst)`, high as `true`.
pub(crate) fn levels(answer: u32) -> (bool, bool) {
    (answer & 1 == 1, answer >> NRST_BIT & 1 == 1)
}

#[cfg(test)]
mod tests;
