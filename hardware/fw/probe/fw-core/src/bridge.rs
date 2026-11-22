//! The bridge's decisions (README "Requests and sessions"): [`Bridge`] runs each request through two ports, the
//! [`Hardware`] of the module and the time port `DelayNs`, which `fw` implements and the unit tests fake.
//!
//! ```text
//!  bulk OUT packets ──► Assembler ──► Bridge::serve ──► ResponseWriter ──► packets ──► bulk IN
//!                                        │      │
//!                                Hardware ◄─┘      └─► DelayNs: I2C op timeout, Wait's polling
//! ```
//!
//! `fw` moves packets: it feeds bulk OUT packets to the [`Assembler`], hands each request it completes to
//! [`Bridge::serve`], and sends the response in [`packets`]. It cancels `serve` on a USB loss and then calls
//! [`Bridge::usb_loss`]. Everything `serve` leaves half done when it's dropped, `StopAll` undoes: it aborts every
//! bridge channel, disables every state machine, returns every pin but the fixed pins to the boot pad state, and
//! resets I2C1 at 100 kHz.
#![expect(
    clippy::result_large_err,
    reason = "an op's answer is an `OpResult` on both sides, so the `Result` is no larger than the success it carries; \
              the request writes it straight into the response"
)]

mod dma;
mod framing;
mod hardware;
mod i2c;
mod pins;
mod regs;

pub use framing::{Assembler, packets};
pub use hardware::{
    Address, BridgeChannel, ChannelConfig, Function, Hardware, I2cFailure, I2cSpeed, I2cTransfer,
    Isolation, PadControl, ReadReg, WriteReg,
};

use crate::usb_identity::BUILD_ID;
use dma::{Configured, StreamSpec};
use embedded_hal_async::delay::DelayNs;
use fw_protocol::{
    Block, Channels, Len, MAX_REQUEST, MAX_RESPONSE, Op, OpResult, PROTOCOL, ResponseWriter,
    SessionInfo, Timer, Timers, decode_request, write_malformed,
};
use hardware::BRIDGE_MASK;
use pins::PinOwners;

/// The transmit buffer of a response: [`MAX_RESPONSE`] bytes, which decoding bounds every response by.
pub type Transmit = [u8; MAX_RESPONSE as usize];

/// The PIO blocks.
const BLOCKS: [Block; 3] = [Block::Pio0, Block::Pio1, Block::Pio2];

/// Whether any state machine runs, which the LED shows.
///
/// ```
/// use fw_core::bridge::Machines;
///
/// assert_eq!(Machines::from_ctrl([0, 0x0000_0F00, 0]), Machines::Stopped, "CLKDIV_RESTART only");
/// assert_eq!(Machines::from_ctrl([0, 0, 0b1000]), Machines::Running);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Machines {
    /// No state machine is enabled.
    Stopped,
    /// A state machine is enabled.
    Running,
}

impl Machines {
    /// Whether any state machine runs, from the `CTRL` register of each block, which `fw`'s LED task reads: any
    /// `SM_ENABLE` bit set.
    #[must_use]
    pub fn from_ctrl(ctrl: [u32; BLOCKS.len()]) -> Self {
        if ctrl.iter().any(|c| c & regs::SM_ENABLE != 0) {
            Self::Running
        } else {
            Self::Stopped
        }
    }
}

/// Whether a bridge session is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Session {
    /// No session: every op but `SessionStart` answers `NoSession`.
    Closed,
    /// A `SessionStart` opened it, and no `SessionStop` or USB loss closed it since.
    Open,
}

/// The ports one request runs on.
struct Ports<'p, H, D> {
    /// The module's hardware.
    hw: &'p mut H,
    /// The time port.
    delay: &'p mut D,
}

/// The answer of an op: its result, or the result that stops the request.
type Answer = Result<OpResult<'static>, OpResult<'static>>;

/// The answer of an op that may write its data in place: its result, `None` for data written in place, or the result
/// that stops the request.
type Outcome = Result<Option<OpResult<'static>>, OpResult<'static>>;

/// The state of the bridge, owned by `fw`'s bridge task: the session, the I2C speed, the pins each block holds, and
/// the channels a `Stream` configured.
///
/// ```
/// # use fw_core::bridge::{Bridge, Session};
/// # fn boot(hw: &mut impl fw_core::bridge::Hardware) {
/// let bridge = Bridge::boot(64 * 1024, hw);
/// assert_eq!(bridge.session(), Session::Closed);
/// # }
/// ```
#[derive(Debug)]
pub struct Bridge {
    /// The bridge session.
    session: Session,
    /// The size of the arena in bytes.
    arena_bytes: u32,
    /// The configured I2C speed.
    i2c_speed: I2cSpeed,
    /// The pins each block holds.
    pins: PinOwners,
    /// The channels a `Stream` configured, with their chain targets.
    channels: Configured,
}

impl Bridge {
    /// The bridge at boot, with an arena of `arena_bytes` bytes, after `StopAll` on `hw`: no session, every pin but
    /// the fixed pins in the boot pad state, and I2C1 at 100 kHz.
    pub fn boot(arena_bytes: u32, hw: &mut impl Hardware) -> Self {
        let mut bridge = Self {
            session: Session::Closed,
            arena_bytes,
            i2c_speed: I2cSpeed::DEFAULT,
            pins: PinOwners::default(),
            channels: Configured::default(),
        };
        bridge.stop_all(hw);
        bridge
    }

    /// Whether a bridge session is open, which the LED shows.
    #[must_use]
    pub const fn session(&self) -> Session {
        self.session
    }

    /// Runs `StopAll` and closes the session, after a USB reset, a suspend, or the host's deconfiguration, and after
    /// `fw` cancels a request for one of them.
    pub fn usb_loss(&mut self, hw: &mut impl Hardware) {
        self.close(hw);
    }

    /// Runs `StopAll` and closes the session: a USB loss and `SessionStop`.
    fn close(&mut self, hw: &mut impl Hardware) {
        self.stop_all(hw);
        self.session = Session::Closed;
    }

    /// Runs the request `request`, one bulk transfer, and writes its response into `tx`; returns the response's
    /// length.
    ///
    /// A request that doesn't decode runs nothing and answers `Malformed`. Outside a session every op but
    /// `SessionStart` answers `NoSession`. The ops run in order, and the first that fails stops the request: the ops
    /// after it answer `Skipped`.
    pub async fn serve<H: Hardware, D: DelayNs>(
        &mut self,
        hw: &mut H,
        delay: &mut D,
        request: &[u8],
        tx: &mut Transmit,
    ) -> usize {
        let request = match decode_request(request) {
            Ok(request) => request,
            Err(malformed) => return write_malformed(tx, &malformed),
        };
        let mut ports = Ports { hw, delay };
        let mut out = ResponseWriter::new(tx, &request);
        for op in &request.ops {
            if !self.run(&mut ports, op, &mut out).await {
                break;
            }
        }
        out.finish()
    }

    /// Runs `op` and writes its result; returns whether the request goes on, which
    /// [`OpResult::stops_request`] decides.
    async fn run<H: Hardware, D: DelayNs>(
        &mut self,
        ports: &mut Ports<'_, H, D>,
        op: &Op<'_>,
        out: &mut ResponseWriter<'_>,
    ) -> bool {
        let result = match self.outcome(ports, op, out).await {
            Ok(None) => return true,
            Ok(Some(result)) | Err(result) => result,
        };
        out.answer(&result);
        !result.stops_request()
    }

    /// Runs `op`: its result, `None` for data it wrote in place, or the result that stops the request.
    #[expect(
        clippy::too_many_lines,
        reason = "table-shaped: one arm per op of the protocol, each a call of its handler"
    )]
    async fn outcome<H: Hardware, D: DelayNs>(
        &mut self,
        ports: &mut Ports<'_, H, D>,
        op: &Op<'_>,
        out: &mut ResponseWriter<'_>,
    ) -> Outcome {
        let arena = self.arena_bytes;
        match *op {
            _ if self.session == Session::Closed && !matches!(op, Op::SessionStart { .. }) => {
                Err(OpResult::NoSession)
            }
            Op::SessionStart { protocol } => self.session_start(ports.hw, protocol).map(Some),
            Op::SessionStop => {
                self.close(ports.hw);
                Ok(Some(OpResult::Done))
            }
            Op::StopAll => {
                self.stop_all(ports.hw);
                Ok(Some(OpResult::Done))
            }
            Op::I2cConfig { speed } => self.i2c_config(ports.hw, speed).map(Some),
            Op::I2cWrite { addr, bytes } => self.i2c_write(ports, addr, bytes).await.map(Some),
            Op::I2cRead { addr, len } => {
                let read = i2c::Read {
                    addr,
                    bytes: None,
                    len,
                };
                self.i2c_read(ports, read, out).await.map(|()| None)
            }
            Op::I2cWriteRead { addr, bytes, len } => {
                let read = i2c::Read {
                    addr,
                    bytes: Some(bytes),
                    len,
                };
                self.i2c_read(ports, read, out).await.map(|()| None)
            }
            Op::BufWrite { offset, bytes } => {
                self.buf_write(ports.hw, offset, bytes.get()).map(Some)
            }
            Op::BufRead { offset, len } => self.buf_read(ports.hw, offset, len, out).map(|()| None),
            Op::PinAssign { pins, block } => self.pins.assign(ports.hw, pins, block).map(Some),
            Op::PinRelease { pins } => self.pins.release(ports.hw, pins).map(Some),
            Op::PadConfig {
                pins,
                pull,
                drive,
                slew,
                schmitt,
                input,
            } => {
                let fields = pins::Fields {
                    pull,
                    drive,
                    slew,
                    schmitt,
                    input,
                };
                self.pins.configure(ports.hw, pins, fields).map(Some)
            }
            Op::PaceTimer { timer, x, y } => dma::pace_timer(ports.hw, timer, x, y).map(Some),
            Op::Stream {
                ch,
                from,
                to,
                count,
                size,
                pace,
                chain_to,
            } => {
                let spec = StreamSpec {
                    from,
                    to,
                    count,
                    size,
                    pace,
                    chain_to,
                };
                self.channels.stream(ports.hw, arena, ch, spec).map(Some)
            }
            Op::Start { channels } => self.channels.start(ports.hw, channels).map(Some),
            Op::Wait { channels, timeout } => dma::wait(ports, channels, timeout).await.map(Some),
            Op::Abort { channels } => self.channels.abort_op(ports.hw, channels).map(Some),
            Op::PioStatus { block } => Ok(Some(dma::pio_status(ports.hw, block))),
            Op::DmaStatus { channels } => dma::dma_status(ports.hw, channels).map(Some),
        }
    }

    /// `SessionStart` with the host's protocol version `protocol`.
    fn session_start(&mut self, hw: &mut impl Hardware, protocol: u16) -> Answer {
        if protocol != PROTOCOL {
            return Err(OpResult::ProtocolMismatch { firmware: PROTOCOL });
        }
        self.stop_all(hw);
        self.session = Session::Open;
        Ok(OpResult::Session(self.info()))
    }

    /// What `SessionStart` reports.
    fn info(&self) -> SessionInfo<'static> {
        SessionInfo {
            protocol: PROTOCOL,
            build_id: BUILD_ID,
            arena_bytes: self.arena_bytes,
            max_request: MAX_REQUEST,
            max_response: MAX_RESPONSE,
            channels: Channels::from(BRIDGE_MASK),
            timers: Timer::all().collect::<Timers>(),
        }
    }

    /// `StopAll`: aborts every bridge channel, disables every state machine, returns every pin but the fixed pins to
    /// the boot pad state, and resets I2C1 at 100 kHz.
    fn stop_all(&mut self, hw: &mut impl Hardware) {
        self.channels.abort_all(hw);
        for block in BLOCKS {
            hw.write(WriteReg::PioCtrl(block), 0);
        }
        self.pins.release_all(hw);
        self.i2c_speed = I2cSpeed::DEFAULT;
        hw.i2c_configure(I2cSpeed::DEFAULT);
    }

    /// `BufWrite`: copies `bytes` into the arena at `offset`.
    fn buf_write(&self, hw: &mut impl Hardware, offset: u32, bytes: &[u8]) -> Answer {
        self.check_arena(hw, offset, bytes.len())?;
        hw.copy_in(offset, bytes);
        Ok(OpResult::Done)
    }

    /// `BufRead`: answers `len` bytes of the arena at `offset`, read in place into the response.
    fn buf_read(
        &self,
        hw: &mut impl Hardware,
        offset: u32,
        len: Len,
        out: &mut ResponseWriter<'_>,
    ) -> Result<(), OpResult<'static>> {
        self.check_arena(hw, offset, usize::from(len.get()))?;
        let mut slot = out.data(len);
        hw.copy_out(offset, slot.bytes());
        slot.commit();
        Ok(())
    }

    /// `OutOfArena` if `len` bytes at `offset` reach past the arena's end, else `Busy` while any bridge channel runs.
    fn check_arena(
        &self,
        hw: &mut impl Hardware,
        offset: u32,
        len: usize,
    ) -> Result<(), OpResult<'static>> {
        if u64::from(offset) + len as u64 > u64::from(self.arena_bytes) {
            return Err(OpResult::OutOfArena);
        }
        if dma::any_busy(hw) {
            return Err(OpResult::Busy);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
