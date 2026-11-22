//! L3 requirement tests of the FLASH, option (a) (crates/sim-periph-stm32/spec/flash/spec.md, crates/sim-periph-stm32/spec/flash/tests.md): only `FLASH_ACR.LATENCY`
//! and `PRFTEN` are modeled, stored and read back. Register stimulus on a `Harness` (no firmware), a
//! fresh model at t = 0, accesses by privileged software. Expected values come from RM0456 r7 §7.9.1 and the SVD.

use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::{InputHandle, Instant, Reset, SimDuration, Size, Warning};
use sim_periph_stm32::flash::Flash;
use sim_periph_stm32::u585;

/// `FLASH_ACR` [RM0456 r7 §7.9.1 p.329].
const ACR: u32 = 0x00;
/// `FLASH_ACR.LATENCY`, bits 3:0 [§7.9.1 p.330].
const LATENCY: u32 = 0xF;
/// `FLASH_ACR.PRFTEN`, bit 8.
const PRFTEN: u32 = 1 << 8;
/// One cycle of `hclk` at reset (4 MHz), in picoseconds.
const HC_PS: u64 = 250_000;

fn fresh() -> Harness {
    fresh_with_reset().0
}

/// A fresh model, and the handle of its `reset` input.
fn fresh_with_reset() -> (Harness, InputHandle<Flash, Reset>) {
    let flash = Flash::default();
    let reset = flash.reset();
    let Ok(h) = Harness::of(flash) else {
        panic!("the harness builds")
    };
    (h, reset)
}

#[track_caller]
fn w(h: &mut Harness, id: &str, offset: u32, value: u32) {
    h.access(Request::write(offset, value))
        .into_result()
        .unwrap_or_else(|e| panic!("{id}: write {offset:#x} failed: {e:?}"));
}

#[track_caller]
fn r(h: &mut Harness, id: &str, offset: u32) -> u32 {
    h.access(Request::read(offset))
        .into_result()
        .unwrap_or_else(|e| panic!("{id}: read {offset:#x} failed: {e:?}"))
}

#[track_caller]
fn acr_is(h: &mut Harness, id: &str, what: &str, want: u32) {
    let got = r(h, id, ACR);
    assert_eq!(
        got,
        want,
        "{id}: ACR {what}: expected {want:#010x}, got {got:#010x} (t = {} ps)",
        h.now().as_ps()
    );
}

#[test]
fn flash_001_window() {
    let id = "FLASH-001-register-window";
    assert_eq!(u585::FLASH.base.get(), 0x4002_2000, "{id}: base");
    assert_eq!(u585::FLASH.size, 0x400, "{id}: size");
    assert_eq!(
        u585::SEC_FLASH.base.get(),
        0x5002_2000,
        "{id}: secure alias"
    );
    assert_eq!(u585::SEC_FLASH.size, 0x400, "{id}: alias size");
    // The harness has no bus: the model answers at the window's offset 0.
    let mut h = fresh();
    w(&mut h, id, ACR, 0x1);
    acr_is(&mut h, id, "after a write at the window base", 0x1);
}

#[test]
fn flash_002_acr_at_offset_0() {
    let id = "FLASH-002-acr-offset";
    let mut h = fresh();
    w(&mut h, id, 0x00, 0x103);
    assert_eq!(r(&mut h, id, 0x00), 0x103, "{id}: ACR at offset 0x00");
}

#[test]
fn flash_003_reset_value() {
    let id = "FLASH-003-acr-reset-value";
    let mut h = fresh();
    acr_is(&mut h, id, "at power-on", 0);
    w(&mut h, id, ACR, 0x10F);
    acr_is(&mut h, id, "anchor: the model stores", 0x10F);
}

#[test]
fn flash_004_latency_values() {
    let id = "FLASH-004-latency-readback";
    let mut h = fresh();
    for v in [0, 1, 2, 4, 5, 0xF] {
        w(&mut h, id, ACR, v);
        acr_is(&mut h, id, &format!("LATENCY {v}"), v);
    }
}

#[test]
fn flash_005_readback_same_instant() {
    let id = "FLASH-005-latency-same-instant";
    let mut h = fresh();
    // HAL_RCC_ClockConfig: MODIFY_REG(ACR, LATENCY, 4), then one read of ACR & LATENCY.
    let before = r(&mut h, id, ACR);
    w(&mut h, id, ACR, (before & !LATENCY) | 4);
    assert_eq!(
        h.now(),
        Instant::ZERO,
        "{id}: no time passed (precondition)"
    );
    assert_eq!(
        r(&mut h, id, ACR) & LATENCY,
        4,
        "{id}: the first read after the write returns the new LATENCY"
    );
    // Decrease: LATENCY back to 0 is visible at once, too.
    let cur = r(&mut h, id, ACR);
    w(&mut h, id, ACR, cur & !LATENCY);
    assert_eq!(
        r(&mut h, id, ACR) & LATENCY,
        0,
        "{id}: lowering LATENCY is visible at once"
    );
    assert_eq!(h.now(), Instant::ZERO, "{id}: still the same instant");
}

#[test]
fn flash_006_no_latency_check() {
    let id = "FLASH-006-no-latency-check";
    let mut h = fresh();
    for v in 0..=0xF_u32 {
        w(&mut h, id, ACR, v);
        acr_is(&mut h, id, &format!("LATENCY {v} accepted"), v);
    }
    assert_eq!(
        h.warnings(),
        [],
        "{id}: no trace warning for any LATENCY value"
    );
}

#[test]
fn flash_007_prften() {
    let id = "FLASH-007-prften-storage";
    let mut h = fresh();
    // HAL_Init: SET_BIT(ACR, PRFTEN).
    let cur = r(&mut h, id, ACR);
    w(&mut h, id, ACR, cur | PRFTEN);
    acr_is(&mut h, id, "PRFTEN set", PRFTEN);
    // LATENCY changes leave PRFTEN alone ...
    let cur = r(&mut h, id, ACR);
    w(&mut h, id, ACR, (cur & !LATENCY) | 5);
    acr_is(&mut h, id, "LATENCY 5 with PRFTEN", PRFTEN | 5);
    // ... and PRFTEN changes leave LATENCY alone.
    let cur = r(&mut h, id, ACR);
    w(&mut h, id, ACR, cur & !PRFTEN);
    acr_is(&mut h, id, "PRFTEN cleared, LATENCY 5", 5);
    let cur = r(&mut h, id, ACR);
    w(&mut h, id, ACR, ((cur | PRFTEN) & !LATENCY) | 3);
    acr_is(&mut h, id, "PRFTEN set, LATENCY 3", PRFTEN | 3);
}

#[test]
fn flash_008_lpm_sleep_pd_stored() {
    let id = "FLASH-008-lpm-sleeppd-storage";
    let mut h = fresh();
    // LPM bit 11, SLEEP_PD bit 14 [RM0456 r7 §7.9.1 p.330]: plain read-write.
    w(&mut h, id, ACR, 1 << 11);
    acr_is(&mut h, id, "LPM stored", 1 << 11);
    w(&mut h, id, ACR, 1 << 14);
    acr_is(&mut h, id, "SLEEP_PD stored", 1 << 14);
    w(&mut h, id, ACR, (1 << 11) | (1 << 14) | PRFTEN | 0x5);
    acr_is(&mut h, id, "LPM, SLEEP_PD, PRFTEN, LATENCY 5", 0x4905);
    w(&mut h, id, ACR, 0);
    acr_is(&mut h, id, "all cleared", 0);
}

#[test]
fn flash_012_pdreq_and_reserved_read_zero() {
    let id = "FLASH-012-pdreq-reserved-zero";
    let mut h = fresh();
    w(&mut h, id, ACR, 0xFFFF_FFFF);
    acr_is(
        &mut h,
        id,
        "all ones written: only LATENCY, PRFTEN, LPM, SLEEP_PD stick",
        0x0000_490F,
    );
    // PDREQ1/2 (bits 13:12) and every reserved bit written, the four stored fields clear: nothing sticks.
    w(&mut h, id, ACR, 0xFFFF_B6F0);
    acr_is(&mut h, id, "PDREQ1/2 and reserved bits written", 0);
}

#[test]
fn flash_009_reset() {
    let id = "FLASH-009-system-reset";
    let (mut h, reset) = fresh_with_reset();
    w(&mut h, id, ACR, 0x10F);
    acr_is(&mut h, id, "precondition: the dirty value is stored", 0x10F);
    h.drive(&reset, Reset::Asserted);
    h.advance(SimDuration::from_ps(HC_PS));
    h.drive(&reset, Reset::Released);
    acr_is(&mut h, id, "after a system reset", 0);
}

#[test]
fn flash_010_subword() {
    let id = "FLASH-010-access-widths";
    let mut h = fresh();
    let b = |h: &mut Harness, offset: u32, value: u32| {
        h.access(Request::write(offset, value).with_size(Size::Byte, Size::Byte.lanes_at(offset)))
            .into_result()
            .unwrap_or_else(|e| panic!("{id}: byte write {offset:#x} failed: {e:?}"));
    };
    // Byte lane 1 holds PRFTEN (bit 8).
    b(&mut h, ACR + 1, 0x01);
    acr_is(&mut h, id, "byte write to lane 1 sets PRFTEN only", PRFTEN);
    // Byte lane 0 holds LATENCY; the write does not touch lane 1.
    b(&mut h, ACR, 0x0F);
    acr_is(
        &mut h,
        id,
        "byte write to lane 0 sets LATENCY, keeps PRFTEN",
        0x10F,
    );
    b(&mut h, ACR, 0x02);
    acr_is(&mut h, id, "byte write 0x02 to lane 0", 0x102);
    let lane0 = h
        .access(Request::read(ACR).with_size(Size::Byte, Size::Byte.lanes_at(ACR)))
        .into_result()
        .unwrap_or_else(|e| panic!("{id}: byte read failed: {e:?}"));
    let lane1 = h
        .access(Request::read(ACR + 1).with_size(Size::Byte, Size::Byte.lanes_at(ACR + 1)))
        .into_result()
        .unwrap_or_else(|e| panic!("{id}: byte read failed: {e:?}"));
    let half = h
        .access(Request::read(ACR).with_size(Size::Half, Size::Half.lanes_at(ACR)))
        .into_result()
        .unwrap_or_else(|e| panic!("{id}: half-word read failed: {e:?}"));
    assert_eq!(lane0, 0x02, "{id}: byte read of lane 0");
    assert_eq!(lane1, 0x01, "{id}: byte read of lane 1");
    assert_eq!(half, 0x0102, "{id}: half-word read");
    h.access(Request::write(ACR, 0x0003).with_size(Size::Half, Size::Half.lanes_at(ACR)))
        .into_result()
        .unwrap_or_else(|e| panic!("{id}: half-word write failed: {e:?}"));
    acr_is(
        &mut h,
        id,
        "half-word write 0x0003 replaces lanes 0 and 1",
        0x003,
    );
    assert_eq!(h.warnings(), [], "{id}: ACR allows byte access, no warning");
}

#[test]
fn flash_011_unmapped_offsets() {
    let id = "FLASH-011-unmodeled-offsets";
    let mut h = fresh();
    w(&mut h, id, ACR, 0x105);
    let mut want = Vec::new();
    for offset in [0x04_u32, 0x20, 0x28, 0x3FC] {
        w(&mut h, id, offset, 0xFFFF_FFFF);
        want.push(Warning::Unmapped { offset });
        assert_eq!(
            h.warnings(),
            want,
            "{id}: one warning for the write to {offset:#x}"
        );
        assert_eq!(
            r(&mut h, id, offset),
            0,
            "{id}: {offset:#x} reads 0 after a write"
        );
        want.push(Warning::Unmapped { offset });
        assert_eq!(
            h.warnings(),
            want,
            "{id}: one warning for the read of {offset:#x}"
        );
    }
    acr_is(&mut h, id, "ACR untouched by the other writes", 0x105);
}
