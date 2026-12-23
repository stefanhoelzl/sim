//! The default memory map, which holds without an MPU: the addresses the core doesn't execute from, the Device memory,
//! and the core's alignment of a data access, which follows from it.

use sim::memory::{Transfer, Width};
use sim::{Align, Alignment, FaultKind, Transfers};

/// Whether `addr` is execute-never in the default memory map: `DefaultPermissions` sets XN for address bits 31:29
/// 0b010 (Peripheral), 0b101 and 0b110 (Device), and 0b111 (System) [DDI0553 rB.z §E2.1.102 p.1961 lines 13-29]
/// [§B8.1 p.265 RFQSD]. Without an MPU, the default map is the only one.
pub(crate) const fn execute_never(addr: u32) -> bool {
    matches!(addr >> 29, 0b010 | 0b101 | 0b110 | 0b111)
}

/// Whether `addr` is Device memory in the default memory map: `DefaultMemoryAttributes` makes address bits 31:29
/// 0b010 (Peripheral), 0b101 and 0b110 (Device), and 0b111 (System) Device memory [DDI0553 rB.z §E2.1.101
/// p.1960-1961], the ranges [`execute_never`] names.
const fn device(addr: u32) -> bool {
    matches!(addr >> 29, 0b010 | 0b101 | 0b110 | 0b111)
}

/// Whether every byte of the `len` bytes from `base`, at least one, is Normal memory in the default memory map: an
/// unaligned access inside them is its transfers in order with no fault, as one host access gives it.
pub(crate) const fn normal(base: u32, len: u32) -> bool {
    let last = base as u64 + len as u64 - 1;
    let mut segment = base as u64 >> 29;
    while segment <= last >> 29 {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a segment of the 32-bit space, below 8, shifted back into it"
        )]
        let start = (segment << 29) as u32;
        if device(start) {
            return false;
        }
        segment += 1;
    }
    true
}

/// The core's alignment of a data access of `width` at `addr`: an aligned access is one transfer; an unaligned one under
/// [`Align::Natural`] is refused as UNALIGNED before any transfer; one under [`Align::Any`] is split, its transfers kept
/// up to the first in Device memory, where it stops as UNALIGNED, refused if that is the first. `ValidateAddress` raises
/// UNALIGNED for an unaligned access to Device memory [DDI0553 rB.z §E2.1.419 p.2088 lines 40-47], and an unaligned
/// access is made byte by byte in ascending address order, the bytes before a fault done [§E2.1.302 p.2046 lines 20-24,
/// 39-43] [§B7.6 p.228 RWCVX]. `CCR.UNALIGN_TRP` isn't modeled.
#[inline]
pub(crate) fn align(addr: u32, width: Width, align: Align) -> Alignment {
    match Transfer::new(addr, width) {
        Some(transfer) => Alignment::Aligned(transfer),
        None => match unaligned(addr, width, align) {
            Ok((transfers, then)) => Alignment::Split { transfers, then },
            Err(kind) => Alignment::Refused(kind),
        },
    }
}

/// The transfers and the fault after them of [`align`] of an unaligned access, or its refusal: no [`Alignment`], so that
/// the compiler keeps the aligned path's transfer a constant. Inlined, so that an engine's path that answers only the
/// aligned case drops it as dead code; out of line, its call stays there, since its loop may not return, and keeps a
/// frame (specs/planned/memory-access/route.md, "How it works").
#[inline]
fn unaligned(
    addr: u32,
    width: Width,
    align: Align,
) -> Result<(Transfers, Option<FaultKind>), FaultKind> {
    match align {
        Align::Natural => Err(FaultKind::Unaligned),
        Align::Any => Transfers::split(addr, width).until(FaultKind::Unaligned, device),
    }
}

#[cfg(test)]
mod tests {
    use super::normal;

    /// Bytes are Normal memory where each 512 MB segment they touch is: the SRAM's, the last byte of Normal memory
    /// alone; not where they reach Peripheral memory, nor bytes of Device or System memory.
    #[test]
    fn bytes_are_normal_where_every_segment_they_touch_is() {
        let cases = [
            (0x2000_0000, 0x1_0000),
            (0x3FFF_FFFF, 1),
            (0x3FFF_FFFC, 8),
            (0x8000_0000, 0x4000_0000),
            (0xFFFF_FFF0, 0x10),
        ];
        let normal = cases.map(|(base, len)| normal(base, len));
        assert_eq!(normal, [true, true, false, false, false]);
    }
}
