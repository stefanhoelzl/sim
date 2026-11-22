//! L3 requirement test of the RCC, read side of RCC-005-access-widths (crates/sim-periph-stm32/spec/rcc/tests.md
//! `rcc_005_byte_read_lanes`): a byte read of PLL1FRACR, for which the RM lists only word and half-word access,
//! returns its lane without a bus error and without a trace warning, as half-word and word reads do. Register
//! stimulus on a `Harness` (no firmware), a fresh model at t = 0, accesses by privileged software. A test binary of
//! its own: the files of `tests/rcc/` are add-only and its `main.rs` lists their modules.

use sim_machine::Harness;
use sim_periph::Size;
use sim_periph::access::Request;
use sim_periph_stm32::rcc::Rcc;

/// `RCC_PLL1FRACR` [RM0456 r7 §11.8.13 p.531].
const PLL1FRACR: u32 = 0x038;

/// A read of `size` at `offset`; a bus error fails the test.
fn read(h: &mut Harness, offset: u32, size: Size) -> u32 {
    h.access(Request::read(offset).with_size(size, size.lanes_at(offset)))
        .into_result()
        .unwrap_or_else(|e| {
            panic!("RCC-005-access-widths: read {offset:#x} ({size:?}) failed: {e:?}")
        })
}

#[test]
fn rcc_005_byte_read_lanes() {
    let Ok(mut h) = Harness::of(Rcc::default()) else {
        panic!("RCC-005-access-widths: the harness builds")
    };
    h.access(Request::write(PLL1FRACR, 0x0000_FFF8))
        .into_result()
        .unwrap_or_else(|e| panic!("RCC-005-access-widths: write PLL1FRACR failed: {e:?}"));
    for (offset, size, want, what) in [
        (PLL1FRACR, Size::Byte, 0xF8, "byte read of lane 0"),
        (PLL1FRACR + 1, Size::Byte, 0xFF, "byte read of lane 1"),
        (PLL1FRACR, Size::Half, 0xFFF8, "half-word read"),
        (PLL1FRACR, Size::Word, 0x0000_FFF8, "word read"),
    ] {
        let got = read(&mut h, offset, size);
        assert_eq!(
            got, want,
            "RCC-005-access-widths: {what}: expected {want:#x}, got {got:#x}"
        );
    }
    assert_eq!(
        h.warnings(),
        [],
        "RCC-005-access-widths: reads of PLL1FRACR: expected no warning"
    );
}
