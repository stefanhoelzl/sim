//! The transfers of an access as the core and host code take them (specs/planned/memory-access/bus.md, "Interfaces"):
//! `Transfers::read` and `::write` assemble the value, mask each transfer's bits, and stop at the first bus fault, at
//! the access's address; and `parts`, the cut of a window at each 16 MB line.

use sim::memory::{BusFault, Width, parts};
use sim::{AccessKind, Fault, FaultKind, Transfers};

/// What a read or a write saw: the transfer's address, width, and a write's bits.
type Seen = Vec<(u32, Width, Option<u32>)>;

/// Whether `until` stops at a transfer's address.
type Stop = fn(u32) -> bool;

/// The bus fault of the access at `addr`, a `access`.
const fn bus(addr: u32, access: AccessKind) -> Fault {
    Fault {
        kind: FaultKind::Bus,
        addr,
        access,
    }
}

/// The read of `transfers` by a reader that answers the low byte of a transfer's address with ones above it, and a bus
/// fault at `faults_at`; what it saw. The one instance of `Transfers::read` in these tests, which runs every arm.
fn taken(transfers: Transfers, faults_at: u32) -> (Result<u32, Fault>, Seen) {
    let mut seen = Seen::new();
    let read = transfers.read(|t| {
        seen.push((t.addr(), t.width(), None));
        if t.addr() == faults_at {
            Err(BusFault::new())
        } else {
            Ok(0xFFFF_FF00 | (t.addr() & 0xFF))
        }
    });
    (read, seen)
}

/// The write of `value` in `transfers` by a writer that answers a bus fault at `faults_at`; what it saw. The one
/// instance of `Transfers::write` in these tests, which runs every arm.
fn given(transfers: Transfers, value: u32, faults_at: u32) -> (Result<(), Fault>, Seen) {
    let mut seen = Seen::new();
    let written = transfers.write(value, |t, bits| {
        seen.push((t.addr(), t.width(), Some(bits)));
        if t.addr() == faults_at {
            Err(BusFault::new())
        } else {
            Ok(())
        }
    });
    (written, seen)
}

/// A read assembles the bytes of each transfer little-endian, each masked to its width: the reader answers ones above
/// it.
#[test]
fn a_read_assembles_each_transfer_s_bytes_masked_to_its_width() {
    let (value, seen) = taken(Transfers::split(0x101, Width::W32), 0);
    // The byte at 0x101, the halfword at 0x102, the byte at 0x104: 0x01, 0xFF02, 0x04.
    assert_eq!(value, Ok(0x04FF_0201));
    let expected = [
        (0x101, Width::W8, None),
        (0x102, Width::W16, None),
        (0x104, Width::W8, None),
    ];
    assert_eq!(seen, expected);
}

/// A write gives each transfer its bytes of the value, masked to its width.
#[test]
fn a_write_gives_each_transfer_its_bytes_masked_to_its_width() {
    let (written, seen) = given(Transfers::split(0x103, Width::W32), 0x4433_2211, 0);
    assert_eq!(written, Ok(()));
    let expected = [
        (0x103, Width::W8, Some(0x11)),
        (0x104, Width::W16, Some(0x3322)),
        (0x106, Width::W8, Some(0x44)),
    ];
    assert_eq!(seen, expected);
    // An aligned word: one transfer, all its bits.
    let (written, seen) = given(Transfers::split(0x104, Width::W32), 0x8877_6655, 0);
    assert_eq!(written, Ok(()));
    assert_eq!(seen, [(0x104, Width::W32, Some(0x8877_6655))]);
}

/// The first bus fault stops the access, at the access's address: the transfers before it taken, none after it.
#[test]
fn a_bus_fault_stops_the_access_at_its_address() {
    let (read, seen) = taken(Transfers::split(0x101, Width::W32), 0x102);
    assert_eq!(read, Err(bus(0x101, AccessKind::Read)));
    assert_eq!(seen, [(0x101, Width::W8, None), (0x102, Width::W16, None)]);
    let (written, seen) = given(Transfers::split(0x101, Width::W32), 0x4433_2211, 0x104);
    assert_eq!(written, Err(bus(0x101, AccessKind::Write)));
    let expected = [
        (0x101, Width::W8, Some(0x11)),
        (0x102, Width::W16, Some(0x3322)),
        (0x104, Width::W8, Some(0x44)),
    ];
    assert_eq!(seen, expected);
}

/// `until` stops after the transfers before the first whose address its stop holds, at each of the three, with its
/// fault; refuses at the first; keeps all of them without a fault if its stop holds for none. Read as above.
#[test]
fn until_stops_after_the_transfers_before_its_stop() {
    let word = Transfers::split(0x103, Width::W32);
    let kind = FaultKind::Unaligned;
    assert_eq!(word.until(kind, |addr| addr >= 0x103), Err(kind));
    let addrs = |transfers| {
        taken(transfers, 0)
            .1
            .iter()
            .map(|s| s.0)
            .collect::<Vec<_>>()
    };
    let stops: [(Stop, &[u32]); 2] = [
        (|addr| addr >= 0x104, &[0x103]),
        (|addr| addr >= 0x106, &[0x103, 0x104]),
    ];
    for (stop, expected) in stops {
        let (transfers, then) = word.until(kind, stop).unwrap();
        assert_eq!((addrs(transfers), then), (expected.to_vec(), Some(kind)));
    }
    let (all, then) = word.until(kind, |_| false).unwrap();
    assert_eq!((all, then), (word, None));
}

/// The parts of the window of `size` bytes at `base`, each its first and its last byte.
fn cut(base: u32, size: u32) -> Vec<(u32, u32)> {
    parts(base, size)
        .map(|part| (*part.start(), *part.end()))
        .collect()
}

/// A window inside one 16 MB is one part, from its first byte to its last.
#[test]
fn a_window_inside_one_16_mb_is_one_part() {
    assert_eq!(cut(0x2000_1000, 0x100), [(0x2000_1000, 0x2000_10FF)]);
    assert_eq!(cut(0x2000_0000, 0x100_0000), [(0x2000_0000, 0x20FF_FFFF)]);
}

/// A window across 16 MB lines is cut at each: its part below the first line, a whole 16 MB, and its part above the
/// last.
#[test]
fn a_window_across_16_mb_lines_is_cut_at_each() {
    assert_eq!(
        cut(0x30FF_FF80, 0x100),
        [(0x30FF_FF80, 0x30FF_FFFF), (0x3100_0000, 0x3100_007F)]
    );
    assert_eq!(
        cut(0x01FF_FFFE, 0x100_0004),
        [
            (0x01FF_FFFE, 0x01FF_FFFF),
            (0x0200_0000, 0x02FF_FFFF),
            (0x0300_0000, 0x0300_0001)
        ]
    );
}

/// A window up to 2^32 ends at the last address, and so does one whose size reaches past it.
#[test]
fn a_window_up_to_2_32_ends_at_the_last_address() {
    assert_eq!(cut(0xFFFF_FFFE, 2), [(0xFFFF_FFFE, 0xFFFF_FFFF)]);
    assert_eq!(
        cut(0xFEFF_FFFC, 0x200_0000),
        [(0xFEFF_FFFC, 0xFEFF_FFFF), (0xFF00_0000, 0xFFFF_FFFF)]
    );
    assert_eq!(cut(0, u32::MAX).last(), Some(&(0xFF00_0000, 0xFFFF_FFFE)));
    assert_eq!(parts(0, u32::MAX).count(), 256);
}

/// An empty window has no part.
#[test]
fn an_empty_window_has_no_part() {
    assert_eq!(parts(0x2000_0010, 0).count(), 0);
    assert_eq!(parts(0, 0).count(), 0);
}
