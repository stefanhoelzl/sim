//! The SWD driver for probe-rs over the PIO bridge, as the driver-module firmware's README states it under "SWD on
//! the host".
//!
//! [`SwdProbe`] implements probe-rs's `DebugProbe` and `RawDapAccess` directly, as probe-rs's own `linuxspidevswd`
//! driver does. [`SwdProbe::open`] opens a bridge session, loads the SWD packet program, configures its state
//! machine, and assigns it the SWD pins; probe-rs then drives it through `Probe::from_specific_probe`. The driver
//! queues writes until a read or a flush, and sends the queued packets in batches: one request each, whose two
//! streams feed the program's TX FIFO and drain its RX FIFO. A batch holds the packets that fit one request, its
//! response, and 250 ms of PIO cycles at the SWD clock.
//!
//! ```text
//!  probe-rs ──► SwdProbe ──► batch: BufWrite, Stream TX, Stream RX, Start, Wait, BufRead ──► Client
//!                  │         resubmission: BufWrite, the resume's steps, then the batch's ───┤
//!                  └──► frames: setup, sequence, resume, recovery, restart, clock, close ────┘
//! ```
//!
//! After an acknowledgment other than OK, the program drains the rest of the batch, and the driver resumes it with
//! one SWCLK cycle with SWDIO released. It resubmits a batch that met a WAIT from the failed packet, in the same
//! request as the resume, up to [`SwdSettings::wait_retries`] WAITs in a row for the same packet. Every other drained
//! batch gets its resume alone, before the error goes back to probe-rs.
//!
//! Before the resubmitted packet the driver clocks an idle packet, idle cycles with SWDIO driven low. Their count
//! carries over from batch to batch and doubles with each WAIT up to [`SwdSettings::max_wait_idle`], and while it is
//! above 0, an idle packet also goes before each AP access that follows another AP access, reads and writes alike,
//! and before each DP write or read of `RDBUFF` that follows an AP access. After 64 transfer packets without a WAIT
//! it halves, but after the first WAIT of the session it stays at least 32.
//!
//! A batch whose last packet is an AP access ends with a short idle packet, so that the target finishes the access
//! before SWCLK stops until the next batch.
//!
//! A batch whose `Wait` times out takes the recovery path: `Abort`, the state machine disabled, the FIFOs flushed,
//! `SM_RESTART`, and the jump to the program's entry.

mod backoff;
mod driver;
mod frame;
mod packet;
mod program;
mod traits;

#[cfg(test)]
mod pio;
#[cfg(test)]
mod target;
#[cfg(test)]
mod wire;

pub use driver::SwdProbe;
use fw_protocol::{Block, GpioBase, Sm};
use probe_rs::probe::ProbeError;

/// How [`SwdProbe::open`] sets up the driver.
///
/// ```
/// use fw_host::swd::SwdSettings;
/// use fw_protocol::{Block, Sm};
///
/// let settings = SwdSettings::default();
/// assert_eq!((settings.khz, settings.wait_retries), (1000, 100));
/// assert_eq!(settings.max_wait_idle, 2048);
/// assert_eq!((settings.block, settings.sm), (Block::Pio0, Sm::MIN));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwdSettings {
    /// The initial SWD clock in kHz, at least 2; the driver rounds it down to the next clock an integer divider gives.
    pub khz: u32,
    /// How many times in a row the driver resubmits a batch whose same packet met a WAIT, as CMSIS-DAP 2.1.2 `DAP.c`,
    /// `DAP_Setup`.
    pub wait_retries: u32,
    /// The most idle cycles the driver clocks before a packet after WAITs: 0 for none, or 1 to 2^27 (134,217,728).
    /// The driver clocks fewer where a batch's time at the SWD clock needs it.
    pub max_wait_idle: u32,
    /// The PIO block of the program.
    pub block: Block,
    /// Its state machine.
    pub sm: Sm,
}

impl Default for SwdSettings {
    fn default() -> Self {
        Self {
            khz: 1000,
            wait_retries: 100,
            max_wait_idle: 2048,
            block: Block::Pio0,
            sm: Sm::MIN,
        }
    }
}

/// Why the driver failed; probe-rs gets it as a `ProbeSpecific` error.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SwdError {
    /// A transfer with the module failed, or the module's answer didn't decode.
    #[error("the bridge failed: {0}")]
    Transport(String),
    /// An op got another result than the driver needs, for example `PinTaken` for the SWD pins.
    #[error("the module answered {op} with {result}")]
    Refused {
        /// The op.
        op: String,
        /// Its result.
        result: String,
    },
    /// `PinAssign` gave the SWD pins a window of GPIOs that starts at another GPIO than 0.
    #[error("the module put the SWD pins in the window from {0:?}")]
    WrongBase(GpioBase),
    /// The bridge session offers fewer bridge channels, pacing timers, or arena bytes than the driver uses, or its
    /// request carries no resubmission of one SWD transfer with its idle packets.
    #[error("the bridge session is too small for the SWD driver: {0}")]
    Limits(String),
    /// The initial SWD clock is below 2 kHz.
    #[error("an SWD clock of {0} kHz is below the 2 kHz the driver supports")]
    Speed(u32),
    /// [`SwdSettings::max_wait_idle`] is above 2^27, the longest idle packet.
    #[error("a max_wait_idle of {0} cycles is above the 134217728 of the longest idle packet")]
    WaitIdle(u32),
}

impl ProbeError for SwdError {}
