//! The I2C bridge (README "The I2C bridge"): the speed check, the timeout of each op, and the result of each failure.
//!
//! Each op runs against its timeout: twice its bus time, 9 clocks per byte with each address byte, at the
//! configured speed, plus 10 ms. `select` polls the op first, so an op that finishes in the same poll as its timeout
//! wins (embassy-futures 0.1.2 `select.rs` lines 64 to 67). After `Timeout` and `Aborted`, the bridge resets I2C1 at
//! the configured speed.

use super::{Answer, Bridge, Hardware, I2cFailure, I2cSpeed, I2cTransfer, Ports, regs};
use embassy_futures::select::{Either, select};
use embedded_hal_async::delay::DelayNs;
use fw_protocol::{Bytes, Hz, I2cAddr, Len, Nack, OpResult, OutOfRange, ResponseWriter};

/// The clocks of one byte on the bus: 8 bits and the acknowledgment.
const CLOCKS_PER_BYTE: u64 = 9;
/// The part of every op's timeout that doesn't grow with its bytes, in microseconds.
const TIMEOUT_FLOOR_US: u64 = 10_000;
/// Microseconds per second.
const US_PER_S: u64 = 1_000_000;

/// The timeout of an op of `bytes` bytes on the bus at `speed`, in microseconds: twice its bus time, rounded up, plus
/// 10 ms.
pub(super) fn timeout_us(bytes: usize, speed: I2cSpeed) -> u32 {
    let hz = u64::from(speed.get().get());
    let bus = (bytes as u64 * CLOCKS_PER_BYTE * US_PER_S).div_ceil(hz);
    u32::try_from(2 * bus + TIMEOUT_FLOOR_US).unwrap_or(u32::MAX)
}

/// An I2C op that reads: its target, the bytes it writes first, if any, and the number of bytes it reads.
#[derive(Debug, Clone, Copy)]
pub(super) struct Read<'a> {
    /// The target.
    pub(super) addr: I2cAddr,
    /// The bytes it writes before a repeated start.
    pub(super) bytes: Option<Bytes<'a>>,
    /// The number of bytes it reads.
    pub(super) len: Len,
}

impl Bridge {
    /// `I2cConfig`: resets I2C1 at `speed`, if the driver accepts it.
    pub(super) fn i2c_config(&mut self, hw: &mut impl Hardware, speed: Hz) -> Answer {
        let speed = I2cSpeed::try_from(speed).map_err(|OutOfRange| OpResult::InvalidSpeed)?;
        self.i2c_speed = speed;
        hw.i2c_configure(speed);
        Ok(OpResult::Done)
    }

    /// `I2cWrite`.
    pub(super) async fn i2c_write<H: Hardware, D: DelayNs>(
        &mut self,
        ports: &mut Ports<'_, H, D>,
        addr: I2cAddr,
        bytes: Bytes<'_>,
    ) -> Answer {
        self.transfer(ports, I2cTransfer::Write { addr, bytes })
            .await?;
        Ok(OpResult::Done)
    }

    /// `I2cRead` and `I2cWriteRead`: the bytes read go straight into the response's `Data`.
    pub(super) async fn i2c_read<H: Hardware, D: DelayNs>(
        &mut self,
        ports: &mut Ports<'_, H, D>,
        read: Read<'_>,
        out: &mut ResponseWriter<'_>,
    ) -> Result<(), OpResult<'static>> {
        let mut slot = out.data(read.len);
        let (addr, buf) = (read.addr, slot.bytes());
        let transfer = match read.bytes {
            None => I2cTransfer::Read { addr, buf },
            Some(bytes) => I2cTransfer::WriteRead { addr, bytes, buf },
        };
        self.transfer(ports, transfer).await?;
        slot.commit();
        Ok(())
    }

    /// Runs `transfer` against its timeout.
    async fn transfer<H: Hardware, D: DelayNs>(
        &mut self,
        ports: &mut Ports<'_, H, D>,
        transfer: I2cTransfer<'_>,
    ) -> Result<(), OpResult<'static>> {
        let timeout = timeout_us(transfer.bus_bytes(), self.i2c_speed);
        let outcome = select(ports.hw.i2c(transfer), ports.delay.delay_us(timeout)).await;
        match outcome {
            Either::First(Ok(())) => Ok(()),
            Either::First(Err(failure)) => Err(self.failed(ports.hw, failure)),
            Either::Second(()) => {
                ports.hw.i2c_configure(self.i2c_speed);
                Err(OpResult::Timeout {
                    remaining: core::iter::empty().collect(),
                })
            }
        }
    }

    /// The result of `failure`; after an abort that isn't a data NACK, I2C1 is reset at the configured speed.
    fn failed(&self, hw: &mut impl Hardware, failure: I2cFailure) -> OpResult<'static> {
        match failure {
            I2cFailure::AddressNack => OpResult::Nack(Nack::Address),
            I2cFailure::ArbitrationLoss => OpResult::ArbitrationLost,
            I2cFailure::Abort { source } if source & regs::ABRT_TXDATA_NOACK != 0 => {
                OpResult::Nack(Nack::Data)
            }
            I2cFailure::Abort { source } => {
                hw.i2c_configure(self.i2c_speed);
                OpResult::Aborted { source }
            }
            I2cFailure::Refused => OpResult::Refused,
        }
    }
}
