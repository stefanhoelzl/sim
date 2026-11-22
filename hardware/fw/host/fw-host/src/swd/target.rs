//! A test-only SWD target on the wire (Arm IHI 0031H §B4.2 and §B4.3.1): it samples SWDIO at every rising edge of
//! SWCLK and drives its own bits from just after a rising edge to just after the next, so the host samples each at
//! the rising edge that ends its bit.
//!
//! ```text
//!  edge   1 .. 8      9      10 11 12    13      14 .. 46
//!         request     turn   ack         turn    write data, parity
//!  read:  13 .. 45 data and parity, 46 turn
//! ```
//!
//! It answers each request with the next acknowledgment of its script, OK when the script is empty, reads from its
//! script of read values, and logs every transfer. It records a violation where the host breaks the protocol: SWDIO
//! released where the host drives a bit (also in an idle cycle), or driven in a turnaround.

use std::collections::VecDeque;

/// An acknowledgment of the script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ack {
    /// OK, wire order 1, 0, 0.
    Ok,
    /// WAIT, 0, 1, 0.
    Wait,
    /// FAULT, 0, 0, 1.
    Fault,
    /// No acknowledgment: the target doesn't drive, and the host reads the pull-up's 1, 1, 1.
    Silent,
}

impl Ack {
    /// Its bits in wire order from bit 0, or `None` when the target doesn't drive.
    const fn bits(self) -> Option<u8> {
        match self {
            Self::Ok => Some(0b001),
            Self::Wait => Some(0b010),
            Self::Fault => Some(0b100),
            Self::Silent => None,
        }
    }
}

/// A transfer the target saw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Transfer {
    /// The request byte, from its start bit in bit 0.
    pub(super) request: u8,
    /// The acknowledgment it answered.
    pub(super) ack: Ack,
    /// The data and parity of a write, or of a read it answered, from bit 0 on.
    pub(super) data: Option<u64>,
}

/// Where the target is in a transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Between transfers: each edge is an idle cycle or a start bit.
    Idle,
    /// `n` bits of a request.
    Request {
        /// The bits so far.
        bits: u8,
        /// Their number.
        n: u8,
    },
    /// The turnaround before the acknowledgment.
    Turn {
        /// The request.
        request: u8,
    },
    /// The acknowledgment, bit `i` on the wire.
    Ack {
        /// The request.
        request: u8,
        /// The acknowledgment.
        ack: Ack,
        /// The bit the target drives.
        i: u8,
    },
    /// Read data and parity, bit `i` on the wire.
    Read {
        /// The request.
        request: u8,
        /// The data and parity.
        bits: u64,
        /// The bit the target drives.
        i: u8,
    },
    /// The turnaround before a write's data.
    WriteTurn {
        /// The request.
        request: u8,
    },
    /// Write data and parity, `i` bits so far.
    Write {
        /// The request.
        request: u8,
        /// The bits so far.
        bits: u64,
        /// Their number.
        i: u8,
    },
    /// The turnaround after an acknowledgment other than OK or after read data.
    TurnBack,
}

/// The target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Target {
    /// Where it is.
    state: State,
    /// What it drives on SWDIO.
    pub(super) drive: Option<bool>,
    /// The acknowledgments it answers, in order; OK after them.
    pub(super) acks: VecDeque<Ack>,
    /// The values its reads answer, in order; 0 after them.
    pub(super) reads: VecDeque<u32>,
    /// Whether its reads answer a wrong parity.
    pub(super) bad_parity: bool,
    /// The transfers.
    pub(super) log: Vec<Transfer>,
    /// The host's SWDIO at every rising edge, `None` when it doesn't drive.
    pub(super) edges: Vec<Option<bool>>,
    /// The host's breaks of the protocol.
    pub(super) violations: Vec<String>,
}

/// `data` with its parity in bit 32.
pub(super) fn with_parity(data: u32) -> u64 {
    u64::from(data) | u64::from(data.count_ones() % 2) << 32
}

/// The two RX words of the SWD packet program for a transfer that ran with the acknowledgment OK and `data`: the
/// acknowledgment and data bits 0 to 28, then data bits 29 to 31 and the parity.
pub(super) fn ran(data: u32) -> [u32; 2] {
    [
        1 | data << 3,
        (data >> 29) << 28 | (data.count_ones() % 2) << 31,
    ]
}

impl Target {
    /// A target between transfers, with empty scripts.
    pub(super) fn new() -> Self {
        Self {
            state: State::Idle,
            drive: None,
            acks: VecDeque::new(),
            reads: VecDeque::new(),
            bad_parity: false,
            log: Vec::new(),
            edges: Vec::new(),
            violations: Vec::new(),
        }
    }

    /// A rising edge of SWCLK with `host` the host's SWDIO.
    pub(super) fn rising(&mut self, host: Option<bool>) {
        self.edges.push(host);
        self.state = match (self.state, host) {
            (State::Idle, Some(true)) => State::Request { bits: 1, n: 1 },
            (State::Idle, Some(false)) | (State::TurnBack, None) => State::Idle,
            (State::Request { bits, n }, Some(bit)) => request(bits | u8::from(bit) << n, n + 1),
            (State::Write { request, bits, i }, Some(bit)) => {
                self.write(request, bits | u64::from(bit) << i, i + 1)
            }
            (State::Idle | State::Request { .. } | State::Write { .. }, None) => {
                self.violation("SWDIO released in a bit the host drives")
            }
            (State::Turn { .. } | State::WriteTurn { .. } | State::TurnBack, Some(_)) => {
                self.violation("SWDIO driven in a turnaround")
            }
            (State::Turn { request }, None) => {
                let ack = self.acks.pop_front().unwrap_or(Ack::Ok);
                State::Ack { request, ack, i: 0 }
            }
            (State::WriteTurn { request }, None) => State::Write {
                request,
                bits: 0,
                i: 0,
            },
            (State::Ack { request, ack, i }, _) => self.ack(request, ack, i),
            (State::Read { request, bits, i }, _) => self.read(request, bits, i),
        };
        self.drive = self.output();
    }

    /// Records a violation at this edge; the target goes idle.
    fn violation(&mut self, what: &str) -> State {
        let edge = self.edges.len();
        self.violations.push(format!("edge {edge}: {what}"));
        State::Idle
    }

    /// The state after `i` bits of a write: at 33, the write is done.
    fn write(&mut self, request: u8, bits: u64, i: u8) -> State {
        if i < 33 {
            return State::Write { request, bits, i };
        }
        self.log.push(Transfer {
            request,
            ack: Ack::Ok,
            data: Some(bits),
        });
        State::Idle
    }

    /// The next state after the host sampled bit `i` of `ack`.
    fn ack(&mut self, request: u8, ack: Ack, i: u8) -> State {
        if i < 2 {
            return State::Ack {
                request,
                ack,
                i: i + 1,
            };
        }
        let read = request >> 2 & 1 == 1;
        match (ack, read) {
            (Ack::Ok, true) => {
                let data = self.reads.pop_front().unwrap_or(0);
                let bits = with_parity(data) ^ (u64::from(self.bad_parity) << 32);
                State::Read {
                    request,
                    bits,
                    i: 0,
                }
            }
            (Ack::Ok, false) => State::WriteTurn { request },
            (Ack::Wait | Ack::Fault | Ack::Silent, _) => {
                self.log.push(Transfer {
                    request,
                    ack,
                    data: None,
                });
                State::TurnBack
            }
        }
    }

    /// The next state after the host sampled bit `i` of a read.
    fn read(&mut self, request: u8, bits: u64, i: u8) -> State {
        if i < 32 {
            return State::Read {
                request,
                bits,
                i: i + 1,
            };
        }
        self.log.push(Transfer {
            request,
            ack: Ack::Ok,
            data: Some(bits),
        });
        State::TurnBack
    }

    /// What the target drives in its state.
    fn output(&self) -> Option<bool> {
        match self.state {
            State::Ack { ack, i, .. } => ack.bits().map(|bits| bits >> i & 1 == 1),
            State::Read { bits, i, .. } => Some(bits >> i & 1 == 1),
            State::Idle
            | State::Request { .. }
            | State::Turn { .. }
            | State::WriteTurn { .. }
            | State::Write { .. }
            | State::TurnBack => None,
        }
    }
}

/// The state after `n` bits of a request: at 8, the turnaround of a valid request, or idle after an invalid one.
fn request(bits: u8, n: u8) -> State {
    if n < 8 {
        return State::Request { bits, n };
    }
    let parity = (bits >> 1 & 0xF).count_ones() % 2 == u32::from(bits >> 5 & 1);
    if parity && bits >> 6 & 3 == 0b10 {
        State::Turn { request: bits }
    } else {
        State::Idle
    }
}
