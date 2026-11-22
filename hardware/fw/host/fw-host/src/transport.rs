//! The port between the bridge client and USB: `fw-host-cli` implements it over `nusb`, and the unit tests fake it.

/// The bulk transfers of a module's bridge interface, and its USB port.
///
/// Every call ends: an adapter gives each transfer a timeout and answers [`TransportError::Timeout`] past it, and
/// [`TransportError::Disconnected`] once the module has left the USB.
///
/// ```
/// use fw_host::{Transport, TransportError};
///
/// /// A module that never answers.
/// struct Silent;
///
/// impl Transport for Silent {
///     fn send(&mut self, _bytes: &[u8]) -> Result<(), TransportError> {
///         Ok(())
///     }
///     fn receive<'b>(&mut self, _buf: &'b mut [u8]) -> Result<&'b [u8], TransportError> {
///         Err(TransportError::Timeout)
///     }
///     fn reset(&mut self) -> Result<(), TransportError> {
///         Ok(())
///     }
/// }
///
/// assert_eq!(Silent.receive(&mut [0; 64]), Err(TransportError::Timeout));
/// ```
pub trait Transport {
    /// Sends `bytes` as one bulk OUT transfer; empty `bytes` send a zero-length packet.
    ///
    /// # Errors
    ///
    /// [`TransportError`] if the transfer fails or times out.
    fn send(&mut self, bytes: &[u8]) -> Result<(), TransportError>;

    /// Receives one bulk IN transfer into `buf`, whose length is a multiple of the packet size; the transfer ends
    /// at a packet shorter than 64 bytes or when `buf` is full. Returns the part of `buf` the transfer filled.
    ///
    /// # Errors
    ///
    /// [`TransportError`] if the transfer fails or times out.
    fn receive<'b>(&mut self, buf: &'b mut [u8]) -> Result<&'b [u8], TransportError>;

    /// Resets the module's USB port, which the firmware sees as a USB loss, and opens the bridge interface again.
    ///
    /// # Errors
    ///
    /// [`TransportError`] if the reset fails or the module doesn't come back in time.
    fn reset(&mut self) -> Result<(), TransportError>;
}

/// A transfer or a reset that failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TransportError {
    /// The module didn't complete the transfer within its timeout.
    #[error("the USB transfer timed out")]
    Timeout,
    /// The module left the USB.
    #[error("the module left the USB")]
    Disconnected,
    /// The transfer or the reset failed otherwise, for the reason given.
    #[error("the USB transfer failed: {0}")]
    Failed(String),
}
