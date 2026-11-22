//! One access as the path sees it, and the master port that issued it.

use std::fmt;

use serde::{Deserialize, Serialize};
use sim_types::track::{self, Table};
use sim_types::{AccessKind, MasterId, Size};

use super::{MemorySystem, Neutral, NeutralAttrs};

/// The direction of an access: `Read`, `Write`, or `Fetch`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// A data read.
    Read,
    /// A data write.
    Write,
    /// An instruction fetch.
    Fetch,
}

impl Kind {
    /// The kind of an access made for `why`: a store (one with data) writes, a load for a fetch fetches, and any
    /// other load reads.
    const fn of(why: AccessKind, data: Option<u32>) -> Self {
        match (data, why) {
            (Some(_), _) => Self::Write,
            (None, AccessKind::Fetch) => Self::Fetch,
            (None, AccessKind::Data | AccessKind::Stack | AccessKind::VectorFetch) => Self::Read,
        }
    }
}

/// A port of a master: the master's slot and the port's index in its group of ports. The master isn't an attribute
/// of an access; this value names it.
///
/// `Debug` prints the slot and the index; the machine names the master's part (`part_of`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MasterPort {
    slot: u32,
    index: usize,
}

impl MasterPort {
    /// The port of a request no master issued yet: no slot has it, and the debugger's port is another.
    const UNISSUED: Self = Self {
        slot: u32::MAX,
        index: usize::MAX,
    };

    /// Port `index` of the master in slot `slot` (the framework's).
    #[doc(hidden)]
    #[must_use]
    pub const fn from_parts(slot: u32, index: usize) -> Self {
        Self { slot, index }
    }

    /// The port's index in its group of ports.
    #[must_use]
    pub const fn index(self) -> usize {
        self.index
    }
}

/// The port the old access path's master names: the same slot and index (the debugger's `MasterId::new(u32::MAX)`
/// is the debugger's port).
impl From<MasterId> for MasterPort {
    fn from(master: MasterId) -> Self {
        Self::from_parts(master.index(), master.port())
    }
}

/// The old access path's master of the port: the same slot and index.
impl From<MasterPort> for MasterId {
    fn from(port: MasterPort) -> Self {
        Self::with_port(port.slot, port.index)
    }
}

/// One access as the path sees it: its kind, address, size, byte lanes, written data, the memory system's
/// attributes, and the master port that issued it.
///
/// ```
/// use sim_periph::Size;
/// use sim_periph::access::{Kind, Request};
///
/// let read = Request::read(0x4001_3804);
/// assert_eq!((read.kind(), read.size(), read.lanes()), (Kind::Read, Size::Word, 0xFFFF_FFFF));
/// let byte = Request::write(0x4001_3805, 0x5A).with_size(Size::Byte, 0x0000_FF00);
/// assert_eq!((byte.kind(), byte.data(), byte.lanes()), (Kind::Write, 0x5A, 0x0000_FF00));
/// ```
pub struct Request<M: MemorySystem> {
    kind: Kind,
    addr: u32,
    size: Size,
    lanes: u32,
    data: u32,
    attrs: M::Attrs,
    master: MasterPort,
    replaced: Replaced,
}

/// Which values of a request a copy replaced (`with_attrs`, `with_data`): the walk replays a kept forward with the
/// accessed values where no step replaced them (`walk.rs`).
#[derive(Clone, Copy, Default)]
struct Replaced {
    attrs: bool,
    data: bool,
}

impl Request<Neutral> {
    /// A word read at `addr`; `with_size` makes it narrow.
    #[must_use]
    pub fn read(addr: u32) -> Self {
        Self::new(
            AccessKind::Data,
            addr,
            Size::Word,
            None,
            NeutralAttrs::PRIVILEGED,
        )
    }

    /// A word write of `data` at `addr`; `with_size` makes it narrow. A narrow write's data is in its low bytes, and
    /// its lanes are in register position: a byte write at offset 1 has the data `0x5A` in the lanes `0x0000_FF00`.
    #[must_use]
    pub fn write(addr: u32, data: u32) -> Self {
        Self::new(
            AccessKind::Data,
            addr,
            Size::Word,
            Some(data),
            NeutralAttrs::PRIVILEGED,
        )
    }
}

impl<M: MemorySystem> Request<M> {
    /// An access made for `why` at `addr` of `size`, in the lanes of its size at `addr`: a write of `data`, or a
    /// read or fetch without (the framework's). No master issued it yet ([`Request::issued_by`]).
    #[doc(hidden)]
    #[must_use]
    pub fn new(why: AccessKind, addr: u32, size: Size, data: Option<u32>, attrs: M::Attrs) -> Self {
        Self {
            kind: Kind::of(why, data),
            addr,
            size,
            lanes: size.lanes_at(addr),
            data: data.unwrap_or(0),
            attrs,
            master: MasterPort::UNISSUED,
            replaced: Replaced::default(),
        }
    }

    /// The access as `master` issues it (the framework's: each entry that takes a request stamps it before a
    /// step sees it).
    #[doc(hidden)]
    #[must_use]
    pub fn issued_by(self, master: MasterPort) -> Self {
        Self { master, ..self }
    }

    /// `Read`, `Write`, or `Fetch`.
    #[must_use]
    pub const fn kind(&self) -> Kind {
        self.kind
    }

    /// The address.
    #[must_use]
    pub const fn addr(&self) -> u32 {
        self.addr
    }

    /// The size.
    #[must_use]
    pub const fn size(&self) -> Size {
        self.size
    }

    /// The byte lanes in the addressed word, as a bit mask in register position: a byte at lane 1 is
    /// `0x0000_FF00`.
    #[must_use]
    pub const fn lanes(&self) -> u32 {
        self.lanes
    }

    /// The written data (0 for a read or a fetch): a narrow write's in its low bytes, whatever its lanes.
    #[must_use]
    pub const fn data(&self) -> u32 {
        self.data
    }

    /// The memory system's attributes; the read is recorded, so the framework keeps a separate answer for each
    /// attribute value a step decided on.
    #[must_use]
    pub fn attrs(&self) -> &M::Attrs {
        track::read_in(Table::Machine, track::ATTRS_CELL);
        &self.attrs
    }

    /// The master port that issued the access.
    #[must_use]
    pub const fn master(&self) -> MasterPort {
        self.master
    }

    /// A copy at address `a`; its lanes move with the offset of the address in its word, so a byte at offset 1
    /// moved to offset 2 is in lane 2.
    #[must_use]
    pub fn with_addr(&self, a: u32) -> Self {
        let (from, to) = ((self.addr & 3) * 8, (a & 3) * 8);
        let lanes = if to >= from {
            self.lanes << (to - from)
        } else {
            self.lanes >> (from - to)
        };
        Self {
            addr: a,
            lanes,
            ..self.clone()
        }
    }

    /// A copy with the attributes `x`.
    #[must_use]
    pub fn with_attrs(&self, x: M::Attrs) -> Self {
        let replaced = Replaced {
            attrs: true,
            ..self.replaced
        };
        Self {
            replaced,
            ..self.carrying(x)
        }
    }

    /// A copy of size `s` in the byte lanes `lanes` (a bit mask in register position, as [`Request::lanes`]).
    #[must_use]
    pub fn with_size(&self, s: Size, lanes: u32) -> Self {
        Self {
            size: s,
            lanes,
            ..self.clone()
        }
    }

    /// A copy with the data `d`.
    #[must_use]
    pub fn with_data(&self, d: u32) -> Self {
        let replaced = Replaced {
            data: true,
            ..self.replaced
        };
        Self {
            data: d,
            replaced,
            ..self.clone()
        }
    }

    /// A copy with the attributes `attrs` that replaces nothing.
    fn carrying(&self, attrs: M::Attrs) -> Self {
        Self {
            kind: self.kind,
            addr: self.addr,
            size: self.size,
            lanes: self.lanes,
            data: self.data,
            attrs,
            master: self.master,
            replaced: self.replaced,
        }
    }

    /// The attributes, a read the walk doesn't record: the framework's own, to key a place by them.
    pub(crate) const fn attrs_unrecorded(&self) -> &M::Attrs {
        &self.attrs
    }

    /// The same access in the memory system `N`, whose attributes are this one's.
    pub(crate) fn into_system<N: MemorySystem<Attrs = M::Attrs>>(self) -> Request<N> {
        Request {
            kind: self.kind,
            addr: self.addr,
            size: self.size,
            lanes: self.lanes,
            data: self.data,
            attrs: self.attrs,
            master: self.master,
            replaced: self.replaced,
        }
    }

    /// A copy that replaced nothing so far: the request at the start of a walk.
    pub(crate) fn unreplaced(&self) -> Self {
        Self {
            replaced: Replaced::default(),
            ..self.clone()
        }
    }

    /// Whether a step replaced the data on the way since the walk started ([`Request::unreplaced`]).
    pub(crate) const fn data_replaced(&self) -> bool {
        self.replaced.data
    }

    /// Whether a step forwarded this request where it forwarded `other`, the walked forward replayed for the same
    /// access: the same address, size, lanes, and attributes, a comparison the walk doesn't record. No copy
    /// changes the kind, the replay takes the master from the access, and the data travels and decides no route.
    pub(crate) fn routes_as(&self, other: &Self) -> bool {
        (self.addr, self.size, self.lanes) == (other.addr, other.size, other.lanes)
            && self.attrs == other.attrs
    }

    /// This forwarded request again, for the access `now`: at `addr`, and with the master and the written data of
    /// `now`, and its attributes where no step replaced them.
    pub(crate) fn replayed(&self, now: &Self, addr: u32) -> Self {
        let attrs = if self.replaced.attrs {
            self.attrs.clone()
        } else {
            now.attrs.clone()
        };
        Self {
            data: now.data,
            master: now.master,
            ..self.with_addr(addr).carrying(attrs)
        }
    }
}

/// A request of the neutral memory system as plain data, the framework's form of it in a machine's snapshot.
///
/// It holds every value, the direction and the reason as codes (the paused walk of a held access, `walk.rs`). Only
/// the framework makes a request of it again ([`request_of_form`]); none of the three is reached past `__private`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestForm {
    kind: u8,
    addr: u32,
    size: Size,
    lanes: u32,
    data: u32,
    privilege: u8,
    security: u8,
    debug: bool,
    why: u8,
    master: MasterPort,
    replaced: (bool, bool),
}

/// The form of `req` ([`RequestForm`]).
#[must_use]
pub const fn request_form(req: &Request<Neutral>) -> RequestForm {
    let NeutralAttrs {
        privilege,
        security,
        debug,
        kind: why,
    } = req.attrs;
    RequestForm {
        kind: kind_code(req.kind),
        addr: req.addr,
        size: req.size,
        lanes: req.lanes,
        data: req.data,
        privilege,
        security: security.0,
        debug,
        why: why_code(why),
        master: req.master,
        replaced: (req.replaced.attrs, req.replaced.data),
    }
}

/// The request of `form`; `None` where its direction or its reason is no code of one.
#[must_use]
pub const fn request_of_form(form: RequestForm) -> Option<Request<Neutral>> {
    let (Some(kind), Some(why)) = (kind_of(form.kind), why_of(form.why)) else {
        return None;
    };
    let attrs = NeutralAttrs {
        privilege: form.privilege,
        security: sim_types::mem::Domain(form.security),
        debug: form.debug,
        kind: why,
    };
    Some(Request {
        kind,
        addr: form.addr,
        size: form.size,
        lanes: form.lanes,
        data: form.data,
        attrs,
        master: form.master,
        replaced: Replaced {
            attrs: form.replaced.0,
            data: form.replaced.1,
        },
    })
}

/// The code of the direction `kind` in a [`RequestForm`].
const fn kind_code(kind: Kind) -> u8 {
    match kind {
        Kind::Read => 0,
        Kind::Write => 1,
        Kind::Fetch => 2,
    }
}

/// The direction of the code `code`, if it is one ([`kind_code`]).
const fn kind_of(code: u8) -> Option<Kind> {
    match code {
        0 => Some(Kind::Read),
        1 => Some(Kind::Write),
        2 => Some(Kind::Fetch),
        _ => None,
    }
}

/// The code of the reason `why` in a [`RequestForm`] and in the snapshot of a machine.
#[must_use]
pub const fn why_code(why: AccessKind) -> u8 {
    match why {
        AccessKind::Data => 0,
        AccessKind::Fetch => 1,
        AccessKind::Stack => 2,
        AccessKind::VectorFetch => 3,
    }
}

/// The reason of the code `code`, if it is one ([`why_code`]).
#[must_use]
pub const fn why_of(code: u8) -> Option<AccessKind> {
    match code {
        0 => Some(AccessKind::Data),
        1 => Some(AccessKind::Fetch),
        2 => Some(AccessKind::Stack),
        3 => Some(AccessKind::VectorFetch),
        _ => None,
    }
}

impl<M: MemorySystem> Clone for Request<M> {
    fn clone(&self) -> Self {
        self.carrying(self.attrs.clone())
    }
}

#[expect(
    clippy::missing_fields_in_debug,
    reason = "which values a step replaced is the walk's bookkeeping, not a value of the access"
)]
impl<M: MemorySystem> fmt::Debug for Request<M>
where
    M::Attrs: fmt::Debug,
{
    /// Every field of the access; printing the attributes is a read of them, recorded as [`Request::attrs`] is.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        track::read_in(Table::Machine, track::ATTRS_CELL);
        f.debug_struct("Request")
            .field("kind", &self.kind)
            .field("addr", &self.addr)
            .field("size", &self.size)
            .field("lanes", &self.lanes)
            .field("data", &self.data)
            .field("attrs", &self.attrs)
            .field("master", &self.master)
            .finish()
    }
}

#[cfg(test)]
#[path = "request_tests.rs"]
mod tests;
