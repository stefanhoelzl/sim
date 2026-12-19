//! The core's side of an access (specs/architecture/memory.md, "The core's side"): what an instruction asks of the
//! core's alignment, [`Align`]; its answer, [`Alignment`]; the transfers of an unaligned access, [`Transfers`], which
//! host code takes too; and the faults.

use crate::memory::{BusFault, Transfer, Width, mask};

/// Whether an access checks its alignment: what an instruction asks of the core's alignment
/// ([`Translate::align`](crate::Translate::align)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Align {
    /// Any address: an unaligned access is split into aligned transfers.
    Any,
    /// The address is a multiple of the width, else the access faults with [`FaultKind::Unaligned`].
    Natural,
}

/// Why an access failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FaultKind {
    /// A transfer of the access that no window holds, or that its target answered a [`BusFault`].
    Bus,
    /// The core's alignment refused the access, or stopped it at a transfer.
    Unaligned,
    /// A fetch from an address the core doesn't execute from, refused before the bus.
    ExecuteNever,
}

/// What an access does: an architecture tells an instruction fault from a data fault by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AccessKind {
    /// An instruction fetch, or a read of content.
    Fetch,
    /// A data read.
    Read,
    /// A data write.
    Write,
}

/// A failed access: its kind, its address, and what the access did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Fault {
    /// Why the access failed.
    pub kind: FaultKind,
    /// The address of the access.
    pub addr: u32,
    /// Whether the access was a fetch, a read, or a write.
    pub access: AccessKind,
}

/// The core's alignment of an access ([`Translate::align`](crate::Translate::align)): the architecture's verdict.
///
/// Its tag is a byte of its own, so that the engine's access branches on it once.
///
/// ```
/// use sim::memory::{BusFault, Transfer, Width};
/// use sim::{Alignment, FaultKind, Transfers};
///
/// let aligned = Transfer::new(0x1000, Width::W32).map(Alignment::Aligned);
/// assert!(matches!(aligned, Some(Alignment::Aligned(t)) if t.addr() == 0x1000));
/// // A word that stops as UNALIGNED at its first transfer at 0x1004 or above: a byte and a halfword, then the fault.
/// let word = Transfers::split(0x1001, Width::W32);
/// let Ok((transfers, then)) = word.until(FaultKind::Unaligned, |addr| addr >= 0x1004) else { panic!() };
/// let split = Alignment::Split { transfers, then };
/// let mut seen = Vec::new();
/// transfers.read(|t| {
///     seen.push(t.addr());
///     Ok::<_, BusFault>(0)
/// })?;
/// assert_eq!((seen, then), (vec![0x1001, 0x1002], Some(FaultKind::Unaligned)));
/// // Stopped at its first transfer, it is refused.
/// assert_eq!(word.until(FaultKind::Unaligned, |_| true), Err(FaultKind::Unaligned));
/// assert_ne!(split, Alignment::Refused(FaultKind::Unaligned));
/// # Ok::<(), sim::Fault>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Alignment {
    /// One bus transfer.
    Aligned(Transfer),
    /// An unaligned access the architecture allows: its aligned transfers, then the architecture's fault at which it
    /// stops, if any.
    Split {
        /// The transfers taken, in order.
        transfers: Transfers,
        /// The architecture's fault after them.
        then: Option<FaultKind>,
    },
    /// The architecture's fault before any transfer.
    Refused(FaultKind),
}

impl Alignment {
    /// The access as its transfers and the architecture's fault after them, or the architecture's fault before any
    /// transfer: an aligned access is one transfer and no fault.
    ///
    /// ```
    /// use sim::memory::{Transfer, Width};
    /// use sim::{Alignment, FaultKind, Transfers};
    ///
    /// let word = Transfer::new(0x1000, Width::W32).expect("an aligned word transfer at 0x1000");
    /// assert_eq!(Alignment::Aligned(word).transfers(), Ok((Transfers::split(0x1000, Width::W32), None)));
    /// assert_eq!(Alignment::Refused(FaultKind::Unaligned).transfers(), Err(FaultKind::Unaligned));
    /// ```
    ///
    /// # Errors
    /// The architecture's fault of a refused access.
    pub fn transfers(self) -> Result<(Transfers, Option<FaultKind>), FaultKind> {
        match self {
            Self::Aligned(transfer) => {
                Ok((Transfers::split(transfer.addr(), transfer.width()), None))
            }
            Self::Split { transfers, then } => Ok((transfers, then)),
            Self::Refused(kind) => Err(kind),
        }
    }
}

/// The transfers of one access in the order the bus takes them.
///
/// One to three naturally aligned transfers in ascending address order, and the access's address, their first's. Two
/// are equal when their address and transfers are.
///
/// ```
/// use sim::memory::{BusFault, Transfer, Width};
/// use sim::{AccessKind, Fault, FaultKind, Transfers};
///
/// let mut bytes = [0_u8; 8];
/// let mut write = |t: Transfer, value: u32| {
///     let at = t.addr() as usize;
///     let len = t.width().bytes() as usize;
///     bytes[at..at + len].copy_from_slice(&value.to_le_bytes()[..len]);
///     Ok(())
/// };
/// // A byte, a halfword, and a byte.
/// assert_eq!(Transfers::split(1, Width::W32).write(0x4433_2211, &mut write), Ok(()));
/// assert_eq!(bytes, [0, 0x11, 0x22, 0x33, 0x44, 0, 0, 0]);
/// let mut read = |t: Transfer| if t.addr() < 4 { Ok(t.addr()) } else { Err(BusFault::new()) };
/// let bus = Fault { kind: FaultKind::Bus, addr: 3, access: AccessKind::Read };
/// assert_eq!(Transfers::split(3, Width::W32).read(&mut read), Err(bus));
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Transfers {
    /// The address of the access, its first transfer's.
    addr: u32,
    /// The transfers, the first `len` of them.
    list: [Transfer; 3],
    len: usize,
}

impl Transfers {
    /// The largest naturally aligned transfers of the access of `width` at `addr`, in ascending address order: one
    /// for an aligned access; for an unaligned one, bytes and halfwords.
    ///
    /// A halfword transfer crosses no end of a window or of a callback range, since every one is a multiple of 4, which
    /// the chip's description checks at compile time ([`Chip`](crate::memory::Chip)). Were one odd, the target would
    /// fault the whole halfword where Armv8-M accesses its first byte.
    #[must_use]
    pub const fn split(addr: u32, width: Width) -> Self {
        // What each transfer leaves; a transfer made of none is past the first `len`.
        let first = Transfer::widest(addr, width.bytes());
        let left = width.bytes() - first.width().bytes();
        let second = first.next(left);
        let last = left.saturating_sub(second.width().bytes());
        Self {
            addr,
            list: [first, second, second.next(last)],
            len: 1 + (left > 0) as usize + (last > 0) as usize,
        }
    }

    /// These transfers stopped at the first whose address `stop` holds, with the fault `kind`: the transfers before it
    /// and the fault, an [`Alignment::Split`]'s fields; all of them and no fault if `stop` holds for none; the
    /// refusal `kind`, an [`Alignment::Refused`]'s, if it is the first.
    ///
    /// Not an [`Alignment`], so that a caller that makes one of it, out of its path of an aligned access, makes no
    /// [`Alignment::Aligned`]: the compiler then keeps that path's transfer a constant of the access.
    ///
    /// # Errors
    /// `kind` where `stop` holds for the first transfer.
    pub fn until(
        self,
        kind: FaultKind,
        stop: fn(u32) -> bool,
    ) -> Result<(Self, Option<FaultKind>), FaultKind> {
        // By count over the array's values, not by a pointer into it: in an engine's helper that drops this split as
        // dead code, a pointer to it would count as escaping and keep LLVM from making the tail call
        // (specs/architecture/route.md, "The frameless helper").
        for (len, transfer) in (0..self.len).zip(self.list) {
            if stop(transfer.addr()) {
                return self.stopped(len, kind);
            }
        }
        Ok((self, None))
    }

    /// The first `len` transfers and the fault `kind` after them; the refusal `kind` for none.
    #[inline]
    const fn stopped(
        self,
        len: usize,
        kind: FaultKind,
    ) -> Result<(Self, Option<FaultKind>), FaultKind> {
        if len == 0 {
            Err(kind)
        } else {
            Ok((Self { len, ..self }, Some(kind)))
        }
    }

    /// Each transfer, in order.
    fn transfers(&self) -> impl Iterator<Item = Transfer> {
        self.list.iter().take(self.len).copied()
    }

    /// The value of the access, zero-extended, in the bus's byte lanes (the byte at offset `k` of the access is the
    /// value's bits 8k to 8k + 7): each transfer read by `read`, in order, its value masked to its width, until a bus
    /// fault.
    ///
    /// Generic and inlined, so that the engine's split, hot where firmware reads unaligned data, makes no call per
    /// transfer. One instance, `transfers::taken`'s in sim's unit tests, runs every arm (`FAILED_APPROACHES.md`, "llvm-cov
    /// counts the best single instantiation").
    ///
    /// # Errors
    /// [`FaultKind::Bus`] of a [`AccessKind::Read`] at the access's address for the first transfer `read` answers a
    /// [`BusFault`].
    #[inline]
    pub fn read(
        self,
        mut read: impl FnMut(Transfer) -> Result<u32, BusFault>,
    ) -> Result<u32, Fault> {
        let mut value = 0;
        for transfer in self.transfers() {
            let bits = read(transfer).map_err(|BusFault { .. }| self.bus(AccessKind::Read))?;
            value |= (bits & mask(transfer.width())) << self.shift(transfer);
        }
        Ok(value)
    }

    /// Writes the low bytes of `value` of the access, in the bus's byte lanes: each transfer's bytes by `write`, in
    /// order, its value masked to its width, until a bus fault. The transfers written before a fault stay written.
    ///
    /// Generic and inlined, as [`Transfers::read`]; generic over the answer of `write` too, which it drops, so that
    /// host code passes `|t, v| bus.write(t, v, || at)` whatever the bus answers.
    ///
    /// # Errors
    /// [`FaultKind::Bus`] of a [`AccessKind::Write`] at the access's address for the first transfer `write` answers a
    /// [`BusFault`].
    #[inline]
    pub fn write<T>(
        self,
        value: u32,
        mut write: impl FnMut(Transfer, u32) -> Result<T, BusFault>,
    ) -> Result<(), Fault> {
        for transfer in self.transfers() {
            let bits = value >> self.shift(transfer) & mask(transfer.width());
            write(transfer, bits).map_err(|BusFault { .. }| self.bus(AccessKind::Write))?;
        }
        Ok(())
    }

    /// The bits below `transfer` in the access's value.
    const fn shift(&self, transfer: Transfer) -> u32 {
        8 * transfer.addr().wrapping_sub(self.addr)
    }

    /// The bus fault of the access, a `access`.
    const fn bus(&self, access: AccessKind) -> Fault {
        Fault {
            kind: FaultKind::Bus,
            addr: self.addr,
            access,
        }
    }
}

/// Equal transfers: the address and the transfers; what is past them isn't compared.
impl PartialEq for Transfers {
    fn eq(&self, other: &Self) -> bool {
        self.addr == other.addr && self.transfers().eq(other.transfers())
    }
}

impl Eq for Transfers {}
