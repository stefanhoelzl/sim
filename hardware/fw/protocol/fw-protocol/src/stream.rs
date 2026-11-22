//! The parts of a `Stream`: its endpoints, transfer size, and pace (README "Endpoints").

use crate::{Slot, Sm, Timer};
use serde::{Deserialize, Serialize};

/// A PIO block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Block {
    /// PIO0.
    Pio0,
    /// PIO1.
    Pio1,
    /// PIO2.
    Pio2,
}

/// How an endpoint's address moves after each transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Step {
    /// It stays.
    Fixed,
    /// It moves on by the transfer size.
    Increment,
}

/// A register of a PIO block that a stream may write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PioReg {
    /// `CTRL`.
    Ctrl,
    /// `FDEBUG`, whose bits clear on a write of 1.
    Fdebug,
    /// `IRQ_FORCE`.
    IrqForce,
    /// `IRQ`.
    Irq,
    /// `INPUT_SYNC_BYPASS`.
    InputSyncBypass,
    /// The state machine's `SMx_CLKDIV`.
    ClkDiv(Sm),
    /// The state machine's `SMx_EXECCTRL`.
    ExecCtrl(Sm),
    /// The state machine's `SMx_SHIFTCTRL`.
    ShiftCtrl(Sm),
    /// The state machine's `SMx_PINCTRL`.
    PinCtrl(Sm),
}

/// One end of a stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Endpoint {
    /// The arena at `offset` bytes, a multiple of the transfer size.
    Arena {
        /// The byte offset into the arena.
        offset: u32,
        /// How the address moves.
        step: Step,
    },
    /// A state machine's TX FIFO.
    TxFifo {
        /// The block.
        block: Block,
        /// The state machine.
        sm: Sm,
    },
    /// A state machine's RX FIFO.
    RxFifo {
        /// The block.
        block: Block,
        /// The state machine.
        sm: Sm,
    },
    /// A block's instruction memory from `slot` on.
    InstrMem {
        /// The block.
        block: Block,
        /// The first slot.
        slot: Slot,
    },
    /// A state machine's `SMx_INSTR`, which runs each instruction written to it.
    SmInstr {
        /// The block.
        block: Block,
        /// The state machine.
        sm: Sm,
    },
    /// A register of a block.
    PioReg {
        /// The block.
        block: Block,
        /// The register.
        reg: PioReg,
    },
}

/// The size of one transfer of a stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Size {
    /// 8 bits.
    Byte,
    /// 16 bits.
    Halfword,
    /// 32 bits.
    Word,
}

/// The direction of a state machine's FIFO.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Fifo {
    /// The TX FIFO, from the system to the state machine.
    Tx,
    /// The RX FIFO, from the state machine to the system.
    Rx,
}

/// What paces a stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Pace {
    /// The DREQ of a state machine's FIFO.
    Dreq(Block, Sm, Fifo),
    /// A DMA pacing timer.
    Timer(Timer),
    /// Nothing: the stream runs at full speed.
    None,
}
