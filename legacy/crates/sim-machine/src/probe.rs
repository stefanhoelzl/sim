//! The debugger, the master of every debug access ([`Debugger`]), and the debug access port a probe sees during one
//! call ([`DebugPort`], `sim_types::DebugAccess`): bus accesses at the current time with debugger attributes, split
//! into naturally aligned pieces of up to a word, and wakeup requests.

use sim_periph::access::MasterPort;
use sim_periph::middleware::MasterPorts;
use sim_periph::{Instant, Size};
use sim_types::{Addr, DebugAccess, MemFault};

use crate::system::{Cx, System};

/// The debugger: the master of every debug access of a machine, a probe's and a host's without one
/// ([`System::debug`]). It is no part, so its master port has a slot past every part's, and the debug accesses take
/// the core's path by the core's port rule (`sim_periph::Cpu::port_of`), marked by the debug attribute. A type
/// only: the machine holds no value of it.
#[derive(Debug)]
pub(crate) enum Debugger {}

/// The debugger issues on one master port.
impl MasterPorts for Debugger {
    type Port = ();
}

impl Debugger {
    /// The slot of the debugger's master port: past every part's, so no part is the debugger's.
    pub(crate) const SLOT: u32 = u32::MAX;

    /// The debugger's master port: its one port (`()`, index 0) in [`Debugger::SLOT`].
    pub(crate) const PORT: MasterPort = MasterPort::from_parts(Self::SLOT, 0);
}

/// One probe's access to the machine.
pub(crate) struct DebugPort<'s, 'c, 'm> {
    sys: &'s mut System,
    cx: &'c mut Cx<'m>,
    probe: usize,
}

impl<'s, 'c, 'm> DebugPort<'s, 'c, 'm> {
    pub(crate) fn new(sys: &'s mut System, cx: &'c mut Cx<'m>, probe: usize) -> Self {
        Self { sys, cx, probe }
    }
}

/// The naturally aligned pieces of `len` bytes from `addr`: `(address, offset, size)`.
fn pieces(addr: u32, len: usize) -> impl Iterator<Item = (u32, usize, Size)> {
    let (mut a, mut offset) = (addr, 0);
    std::iter::from_fn(move || {
        let rest = len - offset;
        let size = [Size::Word, Size::Half, Size::Byte]
            .into_iter()
            .find(|s| a % s.bytes() == 0 && rest >= s.bytes() as usize)?;
        let piece = (a, offset, size);
        a = a.wrapping_add(size.bytes());
        offset += size.bytes() as usize;
        Some(piece)
    })
}

impl DebugAccess for DebugPort<'_, '_, '_> {
    fn read(&mut self, a: Addr, buf: &mut [u8]) -> Result<(), MemFault> {
        for (addr, offset, size) in pieces(a.get(), buf.len()) {
            let n = size.bytes() as usize;
            let v = self.sys.debug(self.cx, (addr, size), None)?;
            buf[offset..offset + n].copy_from_slice(&v.to_le_bytes()[..n]);
        }
        Ok(())
    }

    fn write(&mut self, a: Addr, data: &[u8]) -> Result<(), MemFault> {
        for (addr, offset, size) in pieces(a.get(), data.len()) {
            let mut b = [0; 4];
            let n = size.bytes() as usize;
            b[..n].copy_from_slice(&data[offset..offset + n]);
            self.sys
                .debug(self.cx, (addr, size), Some(u32::from_le_bytes(b)))?;
        }
        Ok(())
    }

    fn now(&self) -> Instant {
        self.sys.now()
    }

    fn wake_at(&mut self, t: Instant) {
        self.sys.wake_at(self.probe, t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accesses_split_into_naturally_aligned_pieces() {
        let sizes: Vec<_> = pieces(0x1001, 8).collect();
        assert_eq!(
            sizes,
            [
                (0x1001, 0, Size::Byte),
                (0x1002, 1, Size::Half),
                (0x1004, 3, Size::Word),
                (0x1008, 7, Size::Byte)
            ]
        );
        assert_eq!(pieces(0, 0).count(), 0);
    }
}
