//! The transfers of an access as the core and host code take them (specs/planned/memory-access/bus.md, "Interfaces"):
//! `Transfers::read` and `::write` assemble the value, mask each transfer's bits, and stop at the first bus fault, at
//! the access's address.

use sim::memory::{BusFault, Width};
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
        let (transfers, then) = word
            .until(kind, stop)
            .expect("the first transfer passes the stop");
        assert_eq!((addrs(transfers), then), (expected.to_vec(), Some(kind)));
    }
    let (all, then) = word
        .until(kind, |_| false)
        .expect("a word with no stop splits");
    assert_eq!((all, then), (word, None));
}
