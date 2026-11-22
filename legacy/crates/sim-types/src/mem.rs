//! The unified memory access (memory-access.md "Concepts").
//!
//! The access [`Key`] with neutral [`Attrs`], the
//! [`Request`] of an access, the recording view [`Req`] that answering methods see, and the answers with how long
//! the engine may keep them ([`Cacheable`], [`Lease`], [`Until`], [`Lasting`], [`Delay`], [`HostSpan`]).
//!
//! The attributes [`Attrs`] are the bus attributes of every access path (the CPU, the core's stacking and vector
//! fetches, bus masters, the debugger); the core decides the privilege and kind of its own accesses, a bus master
//! the privilege of each access, the machine `master` and `debug`.

use crate::{AccessKind, Instant, MasterId, SimDuration, Size};
use std::cell::Cell;
use std::fmt;
use std::ops::Range;

/// The direction of an access; the reason (data, fetch, stacking, vector) is [`Attrs::kind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A read.
    Load,
    /// A write.
    Store,
    /// An instruction fetch.
    Fetch,
}

/// A security domain: neutral, no architecture names (memory-access.md "Decisions"). Cortex-M uses two (Secure,
/// Non-secure).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Domain(pub u8);

/// The neutral attributes of one access (memory-access.md "Decisions"): no field is specific to one architecture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attrs {
    /// The privilege level, 0 = most privileged (Cortex-M: privileged 0, unprivileged 1).
    pub privilege: u8,
    /// The security domain.
    pub security: Domain,
    /// An access of a debugger (the debug probe is a bus master with this attribute).
    pub debug: bool,
    /// The master making the access.
    pub master: MasterId,
    /// Why the access is made.
    pub kind: AccessKind,
}

impl Attrs {
    /// The privilege level of privileged software ([`NeutralAttrs::PRIVILEGE`]).
    pub const PRIVILEGE: u8 = NeutralAttrs::PRIVILEGE;

    /// Privileged software data access on master 0 in security domain 0: the default access of tests and the
    /// harness ([`NeutralAttrs::PRIVILEGED`] on master 0).
    pub const PRIVILEGED: Self = Self {
        privilege: NeutralAttrs::PRIVILEGED.privilege,
        security: NeutralAttrs::PRIVILEGED.security,
        debug: NeutralAttrs::PRIVILEGED.debug,
        master: MasterId::new(0),
        kind: NeutralAttrs::PRIVILEGED.kind,
    };

    /// Unprivileged software on master 0 ([`NeutralAttrs::UNPRIVILEGED`]).
    pub const UNPRIVILEGED: Self = Self {
        privilege: NeutralAttrs::UNPRIVILEGED.privilege,
        ..Self::PRIVILEGED
    };

    /// A debugger access (privileged) on master 0: what internal tools' `peek` is made as.
    pub const DEBUG: Self = Self {
        debug: true,
        ..Self::PRIVILEGED
    };

    /// Software with privilege `privileged` on master 0 (e.g. the core's own accesses, whose master the
    /// machine sets).
    #[must_use]
    pub const fn software(privileged: bool) -> Self {
        Self {
            privilege: if privileged {
                Self::PRIVILEGE
            } else {
                NeutralAttrs::UNPRIVILEGED.privilege
            },
            ..Self::PRIVILEGED
        }
    }

    /// Whether the access is made at the most privileged level.
    #[must_use]
    pub const fn is_privileged(&self) -> bool {
        self.privilege == Self::PRIVILEGE
    }

    /// The attributes without the master: what the access path carries, which names the master by the port that
    /// issued the access instead.
    #[must_use]
    pub const fn without_master(self) -> NeutralAttrs {
        let Self {
            privilege,
            security,
            debug,
            kind,
            ..
        } = self;
        NeutralAttrs {
            privilege,
            security,
            debug,
            kind,
        }
    }

    /// The access path's attributes `attrs` of an access that `master` issued: what the old access path carries.
    #[must_use]
    pub const fn from_neutral(attrs: NeutralAttrs, master: MasterId) -> Self {
        let NeutralAttrs {
            privilege,
            security,
            debug,
            kind,
        } = attrs;
        Self {
            privilege,
            security,
            debug,
            master,
            kind,
        }
    }
}

/// The attributes of one access on the access path: [`Attrs`] without the master, which the path names by the
/// port that issued the access instead.
///
/// The attribute set of every memory system: the privilege, the security domain, whether a debugger makes the
/// access, and why it's made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NeutralAttrs {
    /// The privilege level, 0 = most privileged (Cortex-M: privileged 0, unprivileged 1).
    pub privilege: u8,
    /// The security domain; domain 0 is the secure one.
    pub security: Domain,
    /// An access of a debugger.
    pub debug: bool,
    /// Why the access is made.
    pub kind: AccessKind,
}

impl NeutralAttrs {
    /// The privilege level of privileged software (Cortex-M: privileged 0, unprivileged 1).
    pub const PRIVILEGE: u8 = 0;
    /// The privilege level of unprivileged software.
    const UNPRIVILEGED_LEVEL: u8 = 1;

    /// Privileged software data access in the secure domain: the default access of tests and the harness.
    pub const PRIVILEGED: Self = Self {
        privilege: Self::PRIVILEGE,
        security: Domain(0),
        debug: false,
        kind: AccessKind::Data,
    };

    /// Unprivileged software.
    pub const UNPRIVILEGED: Self = Self {
        privilege: Self::UNPRIVILEGED_LEVEL,
        ..Self::PRIVILEGED
    };

    /// A debugger access (privileged).
    pub const DEBUG: Self = Self {
        debug: true,
        ..Self::PRIVILEGED
    };

    /// Whether the access is made at the most privileged level.
    #[must_use]
    pub const fn is_privileged(&self) -> bool {
        self.privilege == Self::PRIVILEGE
    }

    /// Whether the access is made in the secure domain, domain 0 (Cortex-M with the Security Extension: the
    /// Secure state).
    #[must_use]
    pub const fn secure(&self) -> bool {
        self.security.0 == 0
    }
}

/// What identifies an access to the engine cache, in the coordinates of the element that sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    /// The address of the first addressed byte; the bytes are [`Key::range`].
    pub addr: u32,
    /// The access width.
    pub width: Size,
    /// The direction.
    pub kind: Kind,
    /// The attributes.
    pub attrs: Attrs,
}

impl Key {
    /// The addressed bytes: `addr` and the `width` bytes from it (cut at the top of the 32-bit space).
    #[must_use]
    pub fn range(&self) -> Range<u32> {
        self.addr..self.addr.saturating_add(self.width.bytes())
    }
}

/// One access: its key, the data of a store and the time.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Request {
    /// The key.
    pub key: Key,
    /// The data of a store, in the access's own lanes; `None` for a load or fetch.
    pub data: Option<u32>,
    /// The time of the access.
    pub at: Instant,
}

impl fmt::Debug for Request {
    /// The access in the coordinates of the element that sees it (address, width, direction), not the key's range:
    /// the form traces and tap hits are compared in.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Request")
            .field("addr", &self.addr())
            .field("size", &self.key.width)
            .field("kind", &self.key.kind)
            .field("data", &self.data)
            .field("at", &self.at)
            .field("attrs", &self.key.attrs)
            .finish()
    }
}

impl Request {
    /// The access of `size` bytes at `addr` (in the coordinates of the answering element) at `at`: a store with
    /// `data`, a load or fetch (by `attrs.kind`) without.
    #[must_use]
    pub const fn new(addr: u32, size: Size, data: Option<u32>, at: Instant, attrs: Attrs) -> Self {
        let kind = match (data, attrs.kind) {
            (Some(_), _) => Kind::Store,
            (None, AccessKind::Fetch) => Kind::Fetch,
            (None, _) => Kind::Load,
        };
        Self {
            key: Key {
                addr,
                width: size,
                kind,
                attrs,
            },
            data,
            at,
        }
    }

    /// The address (`key.range.start`).
    #[must_use]
    pub const fn addr(&self) -> u32 {
        self.key.addr
    }

    /// The access size.
    #[must_use]
    pub const fn size(&self) -> Size {
        self.key.width
    }

    /// The bus attributes of the access.
    #[must_use]
    pub const fn attrs(&self) -> Attrs {
        self.key.attrs
    }

    /// The same access at `addr` (rebased into the coordinates of another element), with the same width, kind,
    /// attributes, data and time.
    #[must_use]
    pub fn rebased(&self, addr: u32) -> Self {
        let mut rebased = *self;
        rebased.key.addr = addr;
        rebased
    }

    /// The byte lanes the access addresses in its 32-bit word (`addr & 3` and the size), in word position.
    #[must_use]
    pub const fn lane_mask(&self) -> u32 {
        self.key.width.lanes_at(self.addr())
    }

    /// The data of a store moved to its byte lanes in the addressed word (0 outside them; 0 for a load).
    #[must_use]
    pub const fn data_word(&self) -> u32 {
        match self.data {
            Some(data) => (data & self.key.width.mask()) << ((self.addr() & 3) * 8),
            None => 0,
        }
    }
}

/// A set of attribute kinds (privilege, security, width, debug, master, kind): which of them an answer read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AttrSet(u8);

impl AttrSet {
    /// No attribute kind: the answer holds for every attribute value (a page-table entry).
    pub const EMPTY: Self = Self(0);
    /// The privilege level.
    pub const PRIVILEGE: Self = Self(1);
    /// The security domain.
    pub const SECURITY: Self = Self(1 << 1);
    /// The access width.
    pub const WIDTH: Self = Self(1 << 2);
    /// The debug attribute.
    pub const DEBUG: Self = Self(1 << 3);
    /// The master.
    pub const MASTER: Self = Self(1 << 4);
    /// The access kind (data, fetch, stacking, vector).
    pub const KIND: Self = Self(1 << 5);

    /// Both sets.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether the set holds no kind.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// What an answering capability method sees of a [`Request`] (memory-access.md "Decisions").
///
/// Every attribute accessor
/// records its kind, so the framework knows which attributes the answer depends on (authors declare nothing).
/// Address and direction are always part of the key and record nothing.
///
/// Rule for an answer that the engine may keep (`until` other than [`Until::Once`]): it depends only on the key
/// and the element's state, never on [`Req::data`] or [`Req::at`].
#[derive(Debug)]
pub struct Req<'a> {
    req: &'a Request,
    read: Cell<AttrSet>,
}

impl<'a> Req<'a> {
    /// The view of `req`, with nothing recorded yet.
    #[must_use]
    pub const fn new(req: &'a Request) -> Self {
        Self {
            req,
            read: Cell::new(AttrSet::EMPTY),
        }
    }

    /// The attribute kinds read through this view so far.
    #[must_use]
    pub fn recorded(&self) -> AttrSet {
        self.read.get()
    }

    fn mark(&self, kind: AttrSet) {
        self.read.set(self.read.get().union(kind));
    }

    /// The address (records nothing).
    #[must_use]
    pub const fn addr(&self) -> u32 {
        self.req.key.addr
    }

    /// The direction (records nothing).
    #[must_use]
    pub const fn dir(&self) -> Kind {
        self.req.key.kind
    }

    /// The privilege level (records [`AttrSet::PRIVILEGE`]).
    #[must_use]
    pub fn privilege(&self) -> u8 {
        self.mark(AttrSet::PRIVILEGE);
        self.req.key.attrs.privilege
    }

    /// The security domain (records [`AttrSet::SECURITY`]).
    #[must_use]
    pub fn security(&self) -> Domain {
        self.mark(AttrSet::SECURITY);
        self.req.key.attrs.security
    }

    /// The access width (records [`AttrSet::WIDTH`]).
    #[must_use]
    pub fn width(&self) -> Size {
        self.mark(AttrSet::WIDTH);
        self.req.key.width
    }

    /// The master (records [`AttrSet::MASTER`]).
    #[must_use]
    pub fn master(&self) -> MasterId {
        self.mark(AttrSet::MASTER);
        self.req.key.attrs.master
    }

    /// Whether a debugger makes the access (records [`AttrSet::DEBUG`]).
    #[must_use]
    pub fn debug(&self) -> bool {
        self.mark(AttrSet::DEBUG);
        self.req.key.attrs.debug
    }

    /// Why the access is made (records [`AttrSet::KIND`]).
    #[must_use]
    pub fn kind(&self) -> AccessKind {
        self.mark(AttrSet::KIND);
        self.req.key.attrs.kind
    }

    /// The data of a store; only an answer with [`Until::Once`] may depend on it.
    #[must_use]
    pub const fn data(&self) -> Option<u32> {
        self.req.data
    }

    /// The time of the access; only an answer with [`Until::Once`] may depend on it.
    #[must_use]
    pub const fn at(&self) -> Instant {
        self.req.at
    }
}

/// The delay an element adds to an access (memory-access.md "Decisions"): the access delay is the `Total` closest to
/// the master plus the `Add`s between it and the master; with no `Total`, the sum of all `Add`s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delay {
    /// Adds to the delays of the elements behind.
    Add(SimDuration),
    /// Replaces the delays of the elements behind (an ICACHE hit).
    Total(SimDuration),
}

/// How long the engine may keep an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Until {
    /// For this access only.
    Once,
    /// Until a cell the answer read changes (the engine keeps the cells a walk read as the entry's read set).
    Change,
    /// For the life of the build.
    Forever,
}

/// How long the engine may keep an answer with host storage: never [`Until::Once`] (storage used once is no
/// storage, so that combination cannot be built).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lasting {
    /// Until a cell the answer read changes.
    Change,
    /// For the life of the build.
    Forever,
}

impl From<Lasting> for Until {
    fn from(lasting: Lasting) -> Self {
        match lasting {
            Lasting::Change => Self::Change,
            Lasting::Forever => Self::Forever,
        }
    }
}

/// An answer of a capability method and how long the engine may keep it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cacheable<T> {
    /// The answer.
    pub value: T,
    /// How long it holds.
    pub until: Until,
    /// The addresses it holds for, in the element's own coordinates; `None` = the whole placement.
    pub within: Option<Range<u32>>,
}

impl<T> Cacheable<T> {
    /// `value`, holding `until`, for the whole placement.
    #[must_use]
    pub const fn new(value: T, until: Until) -> Self {
        Self {
            value,
            until,
            within: None,
        }
    }
}

/// A memory region the machine owns (RAM, a flash array, an external memory buffer), by index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegionId(u32);

impl RegionId {
    /// Region `index`.
    #[must_use]
    pub const fn new(index: u32) -> Self {
        Self(index)
    }

    /// The region index.
    #[must_use]
    pub const fn index(self) -> u32 {
        self.0
    }
}

/// Bytes of a machine-owned memory region, named by region and offset (no pointer: the engine resolves it in its
/// own runtime, memory-access.md "Decisions").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostSpan {
    region: RegionId,
    offset: u32,
    len: u32,
}

impl HostSpan {
    /// `len` bytes of `region` from `offset`.
    #[must_use]
    pub const fn new(region: RegionId, offset: u32, len: u32) -> Self {
        Self {
            region,
            offset,
            len,
        }
    }

    /// The region.
    #[must_use]
    pub const fn region(self) -> RegionId {
        self.region
    }

    /// The first byte, as an offset into the region.
    #[must_use]
    pub const fn offset(self) -> u32 {
        self.offset
    }

    /// The number of bytes.
    #[must_use]
    pub const fn len(self) -> u32 {
        self.len
    }

    /// Whether the span holds no byte.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.len == 0
    }
}

/// A target's answer: a [`Cacheable`] answer, and host bytes later accesses may use directly (composition, no
/// `Deref`). Storage needs a [`Lasting`] answer, so a once-only answer never carries storage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lease<T> {
    cacheable: Cacheable<T>,
    storage: Option<HostSpan>,
}

impl<T> From<Cacheable<T>> for Lease<T> {
    fn from(cacheable: Cacheable<T>) -> Self {
        Self {
            cacheable,
            storage: None,
        }
    }
}

impl<T> Lease<T> {
    /// The answer `value`, kept as `until` says for `within`, with the host bytes `span`.
    #[must_use]
    pub fn stored(value: T, until: Lasting, within: Option<Range<u32>>, span: HostSpan) -> Self {
        Self {
            cacheable: Cacheable {
                value,
                until: until.into(),
                within,
            },
            storage: Some(span),
        }
    }

    /// The answer and how long it holds.
    #[must_use]
    pub const fn cacheable(&self) -> &Cacheable<T> {
        &self.cacheable
    }

    /// The host bytes, if the target hands them out.
    #[must_use]
    pub const fn storage(&self) -> Option<&HostSpan> {
        self.storage.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_attributes_tell_privilege_security_and_debugger() {
        let tell = |a: NeutralAttrs| (a.is_privileged(), a.secure(), a.debug, a.kind);
        assert_eq!(
            tell(NeutralAttrs::PRIVILEGED),
            (true, true, false, AccessKind::Data)
        );
        assert_eq!(
            tell(NeutralAttrs::UNPRIVILEGED),
            (false, true, false, AccessKind::Data)
        );
        assert_eq!(
            tell(NeutralAttrs::DEBUG),
            (true, true, true, AccessKind::Data)
        );
        let non_secure = NeutralAttrs {
            security: Domain(1),
            kind: AccessKind::Stack,
            ..NeutralAttrs::UNPRIVILEGED
        };
        assert_eq!(tell(non_secure), (false, false, false, AccessKind::Stack));
    }

    #[test]
    fn the_attributes_without_the_master_keep_every_other_field() {
        let attrs = Attrs {
            privilege: 1,
            security: Domain(1),
            debug: true,
            master: MasterId::new(3),
            kind: AccessKind::Stack,
        };
        let neutral = NeutralAttrs {
            privilege: 1,
            security: Domain(1),
            debug: true,
            kind: AccessKind::Stack,
        };
        assert_eq!(attrs.without_master(), neutral);
        assert_eq!(Attrs::PRIVILEGED.without_master(), NeutralAttrs::PRIVILEGED);
    }

    #[test]
    fn the_attributes_with_a_master_keep_every_field_of_both() {
        let neutral = NeutralAttrs {
            privilege: 1,
            security: Domain(1),
            debug: true,
            kind: AccessKind::Stack,
        };
        let attrs = Attrs::from_neutral(neutral, MasterId::new(3));
        assert_eq!(attrs.master, MasterId::new(3));
        assert_eq!(attrs.without_master(), neutral);
    }

    fn load(addr: u32) -> Request {
        Request::new(
            addr,
            Size::Word,
            None,
            Instant::from_ps(5),
            Attrs::PRIVILEGED,
        )
    }

    #[test]
    fn a_request_is_built_from_its_register_coordinates() {
        let at = Instant::from_ps(5);
        let fetch = Attrs {
            kind: AccessKind::Fetch,
            ..Attrs::UNPRIVILEGED
        };
        let (store, fetched, loaded) = (
            Request::new(0x10, Size::Half, Some(7), at, fetch),
            Request::new(0x10, Size::Half, None, at, fetch),
            load(0x10),
        );
        assert_eq!(
            (store.key.kind, fetched.key.kind, loaded.key.kind),
            (Kind::Store, Kind::Fetch, Kind::Load)
        );
        assert_eq!(
            (
                store.addr(),
                store.size(),
                store.key.range().end,
                store.attrs()
            ),
            (0x10, Size::Half, 0x12, fetch)
        );
        assert_eq!(
            Request::new(u32::MAX, Size::Word, None, at, fetch)
                .key
                .range(),
            u32::MAX..u32::MAX,
            "saturates at the end of the space"
        );
    }

    #[test]
    fn a_request_prints_in_register_coordinates() {
        assert_eq!(
            format!("{:?}", load(0x10)),
            "Request { addr: 16, size: Word, kind: Load, data: None, at: Instant(5), attrs: Attrs { privilege: 0, \
             security: Domain(0), debug: false, master: MasterId { slot: 0, port: 0 }, kind: Data } }"
        );
    }

    #[test]
    fn read_lanes_are_in_register_position() {
        let at = |addr, size| Request {
            key: Key {
                width: size,
                ..load(addr).key
            },
            ..load(addr)
        };
        assert_eq!(at(0x39, Size::Byte).lane_mask(), 0x0000_FF00);
        assert_eq!(at(0x3A, Size::Half).lane_mask(), 0xFFFF_0000);
        assert_eq!(at(0x38, Size::Word).lane_mask(), 0xFFFF_FFFF);
    }

    #[test]
    fn store_data_moves_to_its_lanes() {
        let half = Request::new(
            0x2,
            Size::Half,
            Some(0x1_ABCD),
            Instant::ZERO,
            Attrs::PRIVILEGED,
        );
        assert_eq!(
            half.data_word(),
            0xABCD_0000,
            "masked to the size, moved up"
        );
        assert_eq!(load(0x2).data_word(), 0, "a load");
    }

    #[test]
    fn attributes_tell_privilege_debugger_master_and_kind() {
        let tell = |a: Attrs| (a.is_privileged(), a.debug, a.kind);
        assert_eq!(tell(Attrs::PRIVILEGED), (true, false, AccessKind::Data));
        assert_eq!(tell(Attrs::UNPRIVILEGED), (false, false, AccessKind::Data));
        assert_eq!(tell(Attrs::DEBUG), (true, true, AccessKind::Data));
        let stacking = Attrs {
            kind: AccessKind::Stack,
            ..Attrs::software(false)
        };
        assert_eq!(tell(stacking), (false, false, AccessKind::Stack));
        assert_eq!(
            [Attrs::software(true), Attrs::software(false)],
            [Attrs::PRIVILEGED, Attrs::UNPRIVILEGED]
        );
        let dma = Attrs {
            master: MasterId::new(4),
            ..Attrs::PRIVILEGED
        };
        assert_eq!(
            (dma.master.index(), MasterId::default()),
            (4, MasterId::new(0))
        );
    }

    fn request(kind: Kind, data: Option<u32>) -> Request {
        Request {
            key: Key {
                addr: 0x4001_3800,
                width: Size::Half,
                kind,
                attrs: Attrs {
                    privilege: 1,
                    security: Domain(1),
                    debug: true,
                    master: MasterId::new(3),
                    kind: AccessKind::Stack,
                },
            },
            data,
            at: Instant::from_ps(250),
        }
    }

    #[test]
    fn address_direction_data_and_time_record_nothing() {
        let store = request(Kind::Store, Some(0xBEEF));
        let req = Req::new(&store);
        assert_eq!(
            (req.addr(), req.dir(), req.data(), req.at()),
            (
                0x4001_3800,
                Kind::Store,
                Some(0xBEEF),
                Instant::from_ps(250)
            )
        );
        assert!(req.recorded().is_empty());
        assert_eq!(req.recorded(), AttrSet::default());
    }

    #[test]
    fn each_attribute_accessor_records_its_kind() {
        let load = request(Kind::Load, None);
        let read = |f: &dyn Fn(&Req)| {
            let req = Req::new(&load);
            f(&req);
            req.recorded()
        };
        assert_eq!(read(&|r| assert_eq!(r.privilege(), 1)), AttrSet::PRIVILEGE);
        assert_eq!(
            read(&|r| assert_eq!(r.security(), Domain(1))),
            AttrSet::SECURITY
        );
        assert_eq!(read(&|r| assert_eq!(r.width(), Size::Half)), AttrSet::WIDTH);
        assert_eq!(
            read(&|r| assert_eq!(r.master(), MasterId::new(3))),
            AttrSet::MASTER
        );
        assert_eq!(read(&|r| assert!(r.debug())), AttrSet::DEBUG);
        assert_eq!(
            read(&|r| assert_eq!(r.kind(), AccessKind::Stack)),
            AttrSet::KIND
        );
    }

    #[test]
    fn recorded_kinds_accumulate_and_repeat_reads_change_nothing() {
        let fetch = request(Kind::Fetch, None);
        let req = Req::new(&fetch);
        let _ = (req.privilege(), req.width(), req.privilege(), req.dir());
        assert_eq!(req.recorded(), AttrSet::PRIVILEGE.union(AttrSet::WIDTH));
        assert!(!req.recorded().is_empty());
        assert_eq!(AttrSet::EMPTY.union(AttrSet::EMPTY), AttrSet::EMPTY);
    }

    #[test]
    fn lasting_answers_turn_into_their_until() {
        assert_eq!(Until::from(Lasting::Change), Until::Change);
        assert_eq!(Until::from(Lasting::Forever), Until::Forever);
    }

    #[test]
    fn a_new_cacheable_holds_for_the_whole_placement() {
        let answer = Cacheable::new(3_u8, Until::Forever);
        assert_eq!(
            (answer.value, answer.until, answer.within),
            (3, Until::Forever, None)
        );
    }

    #[test]
    fn a_lease_from_a_cacheable_has_no_storage() {
        let answer = Cacheable {
            value: 7_u32,
            until: Until::Once,
            within: None,
        };
        let lease = Lease::from(answer.clone());
        assert_eq!((lease.cacheable(), lease.storage()), (&answer, None));
    }

    #[test]
    fn a_stored_lease_keeps_value_until_within_and_span() {
        let span = HostSpan::new(RegionId::new(2), 0x100, 0x800);
        let lease = Lease::stored(9_u32, Lasting::Forever, Some(0..0x800), span);
        assert_eq!(
            lease.cacheable(),
            &Cacheable {
                value: 9,
                until: Until::Forever,
                within: Some(0..0x800),
            }
        );
        let kept = lease.storage().copied();
        assert_eq!(kept, Some(span));
        assert_eq!(
            (
                span.region().index(),
                span.offset(),
                span.len(),
                span.is_empty()
            ),
            (2, 0x100, 0x800, false)
        );
        assert!(HostSpan::new(RegionId::new(0), 0, 0).is_empty());
    }

    #[test]
    fn delays_add_or_replace() {
        let d = SimDuration::from_ps(4_000);
        assert_ne!(Delay::Add(d), Delay::Total(d));
    }
}
