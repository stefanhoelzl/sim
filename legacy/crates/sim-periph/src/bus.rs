//! What a model sees of the bus: the accesses to its window ([`Mmio`], with their bus attributes [`Attrs`])
//! and, as a bus master, the [`Bus`] (its accesses with the attributes of the access path, [`NeutralAttrs`]).

use crate::model::PortIndex;
use crate::{BusError, Request, Size};
use sim_types::mem::NeutralAttrs;
use sim_types::{Addr, Attrs, Instant};

/// The bus as seen by a bus master (e.g. a DMA controller).
///
/// Timed reads and writes of guest memory and peripherals, each on one of the master's ports and with the master's
/// privilege for that access (e.g. per DMA channel). Writes into translated code are the machine's business (it
/// invalidates JIT blocks).
///
/// Timer handlers and input reactions that need it take `bus: &mut dyn Bus` as their second parameter; register
/// handlers have none (machine-description.md "Access path"): bus traffic a register access starts
/// runs in a later event, a timer it arms or the reaction of an input field it restored (deferred to an event at
/// the access time). A model issues each access on one of the master ports it declares (`MasterPorts`), through
/// `bus.on(port)` ([`OnPort`]). A bus gets the port as its index among the master's ports ([`PortIndex::index`]):
/// its methods are hidden, a bus's side only. `bus.on` takes any [`PortIndex`], not only the model's
/// `MasterPorts::Port` (`DV4-bus-port-untyped`), so a model can name an index it doesn't declare: the machine
/// answers such an access [`BusError::Unmapped`] where an interconnect attaches the master's ports.
pub trait Bus {
    /// Reads `access.size` bytes at `access.addr` on the master port with the index `port`.
    ///
    /// # Errors
    /// A [`BusError`] if nothing responds or the access is refused.
    #[doc(hidden)]
    fn read(&mut self, port: usize, access: MasterAccess) -> Result<u32, BusError>;

    /// Writes `access.size` bytes of `value` at `access.addr` on the master port with the index `port`.
    ///
    /// # Errors
    /// A [`BusError`] if nothing responds or the access is refused.
    #[doc(hidden)]
    fn write(&mut self, port: usize, access: MasterAccess, value: u32) -> Result<(), BusError>;

    /// Copies `len` bytes from `src` to `dst` on the master port with the index `port` in one step if the bus can
    /// do it as the same accesses made one by one would, at the instant `at`: a bus whose memory ignores time and
    /// that finds both spans plain memory the port reaches as a whole, not overlapping (dma-batch.md "Memory
    /// side"). `false` means nothing was done: the caller makes the accesses itself. The default is `false`.
    #[doc(hidden)]
    fn copy(&mut self, port: usize, (src, dst): (Addr, Addr), len: u32, at: Instant) -> bool {
        let _ = (port, src, dst, len, at);
        false
    }
}

impl<'b> dyn Bus + 'b {
    /// The bus on the master port `port` of the model: every access through it leaves on that port. Any
    /// [`PortIndex`] type names a port (`DV4-bus-port-untyped`).
    pub fn on<P: PortIndex>(&mut self, port: P) -> OnPort<'_, 'b> {
        OnPort {
            bus: self,
            port: port.index(),
        }
    }
}

/// The [`Bus`] on one master port of the model (`bus.on(port)`): its reads, writes, and bulk copies leave on that
/// port.
///
/// ```
/// use sim_periph::access::NeutralAttrs;
/// use sim_periph::model::PortNumber;
/// use sim_periph::{Bus, BusError, Instant, MasterAccess, Size};
/// use sim_types::Addr;
///
/// /// A bus that answers each read with the index of the port it came on.
/// struct Ports;
///
/// impl Bus for Ports {
///     fn read(&mut self, port: usize, _: MasterAccess) -> Result<u32, BusError> {
///         Ok(u32::try_from(port).unwrap())
///     }
///
///     fn write(&mut self, _: usize, _: MasterAccess, _: u32) -> Result<(), BusError> {
///         Ok(())
///     }
/// }
///
/// // A master with the ports 0 and 1.
/// type DmaPort = PortNumber<0, 1>;
///
/// let access = MasterAccess {
///     addr: Addr::new(0x2000_0000),
///     size: Size::Word,
///     now: Instant::ZERO,
///     attrs: NeutralAttrs::PRIVILEGED,
/// };
/// let bus: &mut dyn Bus = &mut Ports;
/// assert_eq!(bus.on(DmaPort::try_from(1).unwrap()).read(access), Ok(1));
/// ```
pub struct OnPort<'a, 'b> {
    bus: &'a mut (dyn Bus + 'b),
    port: usize,
}

impl std::fmt::Debug for OnPort<'_, '_> {
    /// The port; the bus is left out.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OnPort")
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

impl OnPort<'_, '_> {
    /// Reads `access.size` bytes at `access.addr` on the port ([`Bus::read`]).
    ///
    /// # Errors
    /// A [`BusError`] if nothing responds or the access is refused.
    #[inline]
    pub fn read(&mut self, access: MasterAccess) -> Result<u32, BusError> {
        self.bus.read(self.port, access)
    }

    /// Writes `access.size` bytes of `value` at `access.addr` on the port ([`Bus::write`]).
    ///
    /// # Errors
    /// A [`BusError`] if nothing responds or the access is refused.
    #[inline]
    pub fn write(&mut self, access: MasterAccess, value: u32) -> Result<(), BusError> {
        self.bus.write(self.port, access, value)
    }

    /// Copies `len` bytes from `src` to `dst` on the port in one step if the bus can ([`Bus::copy`]); `false`
    /// means nothing was done.
    #[inline]
    pub fn copy(&mut self, src: Addr, dst: Addr, len: u32, at: Instant) -> bool {
        self.bus.copy(self.port, (src, dst), len, at)
    }
}

/// One access of a bus master through the [`Bus`].
///
/// It says where, how wide, when and with which bus attributes (the
/// master decides `attrs.privilege` per access, e.g. per DMA channel, and `attrs.kind`, e.g. the core's
/// stacking; the machine sets `attrs.debug` to false and makes the access as the accessing model's master).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MasterAccess {
    /// The address.
    pub addr: Addr,
    /// The access size.
    pub size: Size,
    /// The instant of the access: the handler's time, or an earlier one for a beat a deferred writer makes in a
    /// catch-up (machine-description.md "Deferred writers"); the machine never makes it later than the handler's time.
    pub now: Instant,
    /// The bus attributes of the access.
    pub attrs: NeutralAttrs,
}

/// One bus access to a peripheral's window: where, how wide, when and with which attributes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mmio {
    /// Offset of the access within the peripheral's window.
    pub offset: u32,
    /// Access size.
    pub size: Size,
    /// The exact simulated time of the access.
    pub now: Instant,
    /// The bus attributes of the access.
    pub attrs: Attrs,
}

impl Mmio {
    /// A privileged software access of `size` at `offset` at `now` ([`Attrs::PRIVILEGED`]).
    #[must_use]
    pub const fn new(offset: u32, size: Size, now: Instant) -> Self {
        Self {
            offset,
            size,
            now,
            attrs: Attrs::PRIVILEGED,
        }
    }

    /// The same access with `attrs`.
    #[must_use]
    pub const fn with(self, attrs: Attrs) -> Self {
        Self { attrs, ..self }
    }

    /// The access as the bus request a register method is handed: a store of `data`, or a load (`None`).
    #[must_use]
    pub const fn request(self, data: Option<u32>) -> Request {
        Request::new(self.offset, self.size, data, self.now, self.attrs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_become_timed_accesses() {
        let at = Instant::from_ps(3);
        let access = Mmio::new(8, Size::Half, at).with(Attrs::DEBUG);
        assert_eq!(
            access,
            Mmio {
                offset: 8,
                size: Size::Half,
                now: at,
                attrs: Attrs::DEBUG
            }
        );
        assert_eq!(Mmio::new(0, Size::Word, at).attrs, Attrs::PRIVILEGED);
        let store = access.request(Some(7));
        assert_eq!(
            (store.addr(), store.size(), store.data, store.at),
            (8, Size::Half, Some(7), at)
        );
        assert_eq!(store.attrs(), Attrs::DEBUG);
    }

    /// A bus that only reads and writes, and keeps the port of each write; a read answers its port's index.
    #[derive(Default)]
    struct Plain(Vec<usize>);

    impl Bus for Plain {
        fn read(&mut self, port: usize, _: MasterAccess) -> Result<u32, BusError> {
            Ok(u32::try_from(port).unwrap())
        }

        fn write(&mut self, port: usize, _: MasterAccess, _: u32) -> Result<(), BusError> {
            self.0.push(port);
            Ok(())
        }
    }

    /// A word access at `addr` at `at`.
    const fn word(addr: Addr, at: Instant) -> MasterAccess {
        MasterAccess {
            addr,
            size: Size::Word,
            now: at,
            attrs: NeutralAttrs::PRIVILEGED,
        }
    }

    #[test]
    fn a_bus_without_a_bulk_copy_refuses_it() {
        let (a, b) = (Addr::new(0x2000_0000), Addr::new(0x2000_0100));
        let at = Instant::from_ps(1);
        let mut plain = Plain::default();
        let bus: &mut dyn Bus = &mut plain;
        assert!(!bus.on(()).copy(a, b, 16, at));
        let read = bus.on(()).read(word(a, at));
        assert_eq!(read, Ok(0), "it still reads and writes");
        assert_eq!(bus.on(()).write(word(a, at), 1), Ok(()));
    }

    #[test]
    fn an_access_leaves_on_the_port_it_names() {
        type Ports = crate::model::PortNumber<4, 6>;
        let port = |n| Ports::try_from(n).unwrap();
        let at = word(Addr::new(0x2000_0000), Instant::ZERO);
        let mut plain = Plain::default();
        let bus: &mut dyn Bus = &mut plain;
        let reads = [4, 5, 6].map(|n| bus.on(port(n)).read(at));
        assert_eq!(reads, [Ok(0), Ok(1), Ok(2)], "a read on each port's index");
        for n in [6, 4] {
            assert_eq!(bus.on(port(n)).write(at, 0), Ok(()));
        }
        assert!(format!("{:?}", bus.on(port(5))).contains("port: 1"));
        assert_eq!(plain.0, [2, 0], "a write on each port's index");
    }
}
