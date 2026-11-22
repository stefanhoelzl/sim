//! The register rules: byte accesses of the PLL fractional registers act on their lanes without a warning
//! (RCC-005-access-widths), the range write gate of `CSR` (RCC-007-csr-range-write-gate), and `SECCFGR` without
//! `TrustZone` (RCC-008-seccfgr-tzen0).

use super::{CSR, ICSCR1, PLL1FRACR, PLL2FRACR, PLL3FRACR, SECCFGR, harness, icscr1, write};
use sim_machine::Harness;
use sim_periph::Size;
use sim_periph::access::Request;
use sim_periph::model::Reply;

/// A read of `size` at `addr`.
fn read(h: &mut Harness, addr: u32, size: Size) -> Reply<u32, sim_periph::BusError> {
    h.access(Request::read(addr).with_size(size, size.lanes_at(addr)))
}

/// A write of `size` of `value` at `addr`, which goes through.
fn write_as(h: &mut Harness, addr: u32, size: Size, value: u32) {
    let reply = h.access(Request::write(addr, value).with_size(size, size.lanes_at(addr)));
    assert_eq!(reply, Reply::ok(0), "write {addr:#x}");
}

#[test]
fn a_byte_read_of_a_fractional_register_returns_its_lane_without_a_warning() {
    for fracr in [PLL1FRACR, PLL2FRACR, PLL3FRACR] {
        let mut h = harness();
        write(&mut h, fracr, 0xFFF8);
        assert_eq!(read(&mut h, fracr, Size::Byte), Reply::ok(0xF8));
        assert_eq!(read(&mut h, fracr + 1, Size::Byte), Reply::ok(0xFF));
        assert_eq!(read(&mut h, fracr, Size::Half), Reply::ok(0xFFF8));
        assert_eq!(read(&mut h, fracr, Size::Word), Reply::ok(0xFFF8));
        assert_eq!(h.warnings(), [], "{fracr:#x}");
    }
}

#[test]
fn a_byte_write_of_a_fractional_register_acts_on_its_lane_only_without_a_warning() {
    for fracr in [PLL1FRACR, PLL2FRACR, PLL3FRACR] {
        let mut h = harness();
        write(&mut h, fracr, 0xFFF8);
        write_as(&mut h, fracr + 2, Size::Byte, 0);
        assert_eq!(
            h.access(Request::read(fracr)),
            Reply::ok(0xFFF8),
            "lanes 0, 1, and 3 kept"
        );
        write_as(&mut h, fracr, Size::Byte, 0);
        assert_eq!(
            h.access(Request::read(fracr)),
            Reply::ok(0xFF00),
            "lane 0 written"
        );
        write_as(&mut h, fracr + 1, Size::Byte, 0x12);
        assert_eq!(
            h.access(Request::read(fracr)),
            Reply::ok(0x1200),
            "lane 1 written"
        );
        write_as(&mut h, fracr, Size::Half, 0xABCD);
        assert_eq!(
            h.access(Request::read(fracr)),
            Reply::ok(0xABC8),
            "a half-word write"
        );
        assert_eq!(h.warnings(), [], "{fracr:#x}");
    }
}

#[test]
fn the_csr_ranges_change_only_while_msirgsel_is_set() {
    let mut h = harness();
    write(&mut h, CSR, 0x0C00_8800);
    assert_eq!(
        h.access(Request::read(CSR)),
        Reply::ok(0x0C00_4400),
        "MSIRGSEL = 0: kept"
    );
    write(&mut h, ICSCR1, icscr1(4));
    write(&mut h, CSR, 0x0C00_8800);
    assert_eq!(h.access(Request::read(CSR)), Reply::ok(0x0C00_8800));
}

#[test]
fn seccfgr_reads_0_and_ignores_writes() {
    let mut h = harness();
    write(&mut h, SECCFGR, 0xFFFF_FFFF);
    assert_eq!(h.access(Request::read(SECCFGR)), Reply::ok(0));
}
