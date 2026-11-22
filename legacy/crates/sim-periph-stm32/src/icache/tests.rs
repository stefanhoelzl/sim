//! Unit tests of the ICACHE decisions that the L3 requirement tests (`tests/icache/`) do not pin
//! (crates/sim-periph-stm32/spec/icache/decisions.md D-ICACHE-8, D-ICACHE-9), the power-on state, and the reset
//! line's sampling.

use super::{Icache, IcacheWarning};
use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::model::Reply;
use sim_periph::{Instant, Level, Reset, SimDuration, Warning};

const CR: u32 = 0x00;
const SR: u32 = 0x04;
const IER: u32 = 0x08;
const FCR: u32 = 0x0C;
const CRR0: u32 = 0x20;
const EN: u32 = 1;
const CACHEINV: u32 = 1 << 1;
const WAYSEL: u32 = 1 << 2;
const BSYENDF: u32 = 1 << 1;

fn harness() -> Harness {
    Harness::of(Icache::default()).unwrap()
}

fn w(h: &mut Harness, offset: u32, value: u32) {
    assert_eq!(
        h.access(Request::write(offset, value)),
        Reply::ok(0),
        "write {offset:#x}"
    );
}

fn r(h: &mut Harness, offset: u32) -> u32 {
    h.access(Request::read(offset)).into_result().unwrap()
}

/// A model with the post-reset flag cleared, as HAL and Zephyr do before they enable.
fn cleared() -> Harness {
    let mut h = harness();
    w(&mut h, FCR, BSYENDF);
    assert_eq!(r(&mut h, SR), 0, "precondition: BSYENDF cleared");
    h
}

#[test]
fn en_written_0_while_0_starts_no_invalidate() {
    // D-ICACHE-8: only the 1 -> 0 transition invalidates.
    let mut h = cleared();
    w(&mut h, CR, WAYSEL);
    assert_eq!(r(&mut h, SR), 0);
    w(&mut h, CR, WAYSEL | EN);
    w(&mut h, CR, WAYSEL);
    assert_eq!(r(&mut h, SR), BSYENDF, "1 -> 0 invalidates");
    w(&mut h, FCR, BSYENDF);
    w(&mut h, CR, WAYSEL);
    assert_eq!(r(&mut h, SR), 0, "0 -> 0 does not");
}

#[test]
fn waysel_write_while_enabled_warns_only_when_it_changes_the_bit() {
    // D-ICACHE-9: the ignored write records a warning; a rewrite of the same value (read-modify-write of EN)
    // changes nothing and is silent.
    let mut h = cleared();
    w(&mut h, CR, WAYSEL | EN);
    w(&mut h, CR, WAYSEL | EN);
    assert_eq!(h.warnings(), []);
    w(&mut h, CR, EN);
    assert_eq!(r(&mut h, CR), WAYSEL | EN, "WAYSEL kept");
    assert_eq!(
        h.warnings(),
        [Warning::from(IcacheWarning::WayselWhileEnabled)]
    );
}

#[test]
fn waysel_cleared_in_the_write_that_enables_takes_effect() {
    // The lock applies from EN = 1 on: the write that sets EN still writes WAYSEL (EN was 0 before it).
    let mut h = cleared();
    w(&mut h, CR, EN);
    assert_eq!(r(&mut h, CR), EN);
    assert_eq!(h.warnings(), []);
}

#[test]
fn cacheinv_written_0_starts_no_invalidate() {
    // ICACHE-012-cacheinv-instant: only CACHEINV = 1 starts one; a write of 0 changes nothing.
    let mut h = cleared();
    w(&mut h, CR, WAYSEL);
    assert_eq!(r(&mut h, SR), 0);
    w(&mut h, CR, WAYSEL | CACHEINV);
    assert_eq!(r(&mut h, SR), BSYENDF);
}

#[test]
fn fcr_written_0_keeps_the_flag() {
    // ICACHE-015-fcr-clears-bsyendf: CBSYENDF = 0 has no effect.
    let mut h = harness();
    w(&mut h, FCR, 0);
    assert_eq!(r(&mut h, SR), BSYENDF);
}

#[test]
fn only_baseaddr_and_remapaddr_are_locked_while_enabled() {
    // D-ICACHE-9: REN, RSIZE, MSTSEL and HBURST stay writable at EN = 1.
    let mut h = cleared();
    w(&mut h, CRR0, 0x0155_00A5);
    assert_eq!(r(&mut h, CRR0), 0x0155_00A5, "EN = 0: every field written");
    w(&mut h, CR, WAYSEL | EN);
    w(&mut h, CRR0, 0x9000_8E5A);
    // HBURST, MSTSEL, REN and RSIZE = 7 taken; BASEADDR = 0xA5 and REMAPADDR = 0x155 kept.
    assert_eq!(r(&mut h, CRR0), 0x9155_8EA5);
    assert_eq!(h.warnings(), []);
}

#[test]
fn default_is_the_power_on_state() {
    // ICACHE-003-cr-reset-value, ICACHE-011-reset-invalidate-done: CR 0x4, SR 0x2 (the post-reset invalidate is
    // complete, BUSYF reads 0 though the SVD resets it to 1).
    let mut h = harness();
    assert_eq!(r(&mut h, CR), WAYSEL);
    assert_eq!(r(&mut h, SR), BSYENDF);
}

#[test]
fn bsyendf_reads_one_after_reset() {
    // ICACHE-011-reset-invalidate-done, ICACHE-023-system-reset: the post-reset invalidate is complete at power-on
    // and after every system reset (the model's `self.reset()`), so `SR` reads BSYENDF.
    let icache = Icache::default();
    let reset = icache.reset();
    let mut h = Harness::of(icache).unwrap();
    assert_eq!(r(&mut h, SR), BSYENDF, "power-on");
    w(&mut h, FCR, BSYENDF);
    assert_eq!(r(&mut h, SR), 0, "cleared");
    h.drive(&reset, Reset::Asserted);
    h.advance(SimDuration::from_ps(1));
    assert_eq!(r(&mut h, SR), BSYENDF, "after the system reset");
}

#[test]
fn bsyendf_follows_invalidate_and_cbsyendf() {
    // ICACHE-012-cacheinv-instant, ICACHE-015-fcr-clears-bsyendf: an invalidate sets the read-only flag, FCR's
    // CBSYENDF = 1 clears it, and a bus write to SR changes it neither way.
    let mut h = cleared();
    w(&mut h, SR, BSYENDF);
    assert_eq!(r(&mut h, SR), 0, "a bus write to SR sets nothing");
    w(&mut h, CR, WAYSEL | CACHEINV);
    assert_eq!(r(&mut h, SR), BSYENDF, "set by the invalidate");
    w(&mut h, SR, 0);
    assert_eq!(r(&mut h, SR), BSYENDF, "a bus write to SR clears nothing");
    w(&mut h, FCR, BSYENDF);
    assert_eq!(r(&mut h, SR), 0, "cleared by CBSYENDF = 1");
}

#[test]
fn busyf_reads_zero() {
    // D-ICACHE-2, ICACHE-011-reset-invalidate-done: every invalidate completes in its instant, so BUSYF (bit 0)
    // reads 0: at power-on (the overridden reset of the never-written read-only bit), after an invalidate, and after
    // a bus write of 1.
    const BUSYF: u32 = 1;
    let mut h = harness();
    assert_eq!(r(&mut h, SR) & BUSYF, 0, "power-on");
    w(&mut h, CR, WAYSEL | CACHEINV);
    assert_eq!(r(&mut h, SR) & BUSYF, 0, "after an invalidate");
    w(&mut h, SR, BUSYF);
    assert_eq!(r(&mut h, SR) & BUSYF, 0, "after a bus write of 1");
}

#[test]
fn icache_snapshot_round_trip() {
    // The snapshot carries BSYENDF in SR's word: a machine restored from one with the flag set has it set, one
    // restored from one with it cleared has it cleared, whatever the machine held before.
    let set = harness();
    let mut restored = cleared();
    restored.restore(&set.snapshot().unwrap()).unwrap();
    assert_eq!(r(&mut restored, SR), BSYENDF, "the flag set");
    let mut restored = harness();
    restored.restore(&cleared().snapshot().unwrap()).unwrap();
    assert_eq!(r(&mut restored, SR), 0, "the flag cleared");
}

#[test]
fn a_reset_line_change_is_taken_1_ps_after_it_and_only_its_assertion_resets() {
    // spec.md "Input sampling": `reset` is framework-sampled on the root clock with k = 1.
    let icache = Icache::default();
    let (reset, irq) = (icache.reset(), icache.irq());
    let mut h = Harness::of(icache).unwrap();
    w(&mut h, IER, 1 << 1);
    assert_eq!(h.history(&irq), [(Instant::ZERO, Level::High)]);
    h.advance(SimDuration::from_ps(10));
    h.drive(&reset, Reset::Asserted);
    assert_eq!(
        r(&mut h, IER),
        1 << 1,
        "the reset is not taken in its own instant"
    );
    h.advance(SimDuration::from_ps(1));
    assert_eq!(
        r(&mut h, IER),
        0,
        "the reset instant: 1 ps after the line asserts"
    );
    assert_eq!(
        h.history(&irq),
        [
            (Instant::ZERO, Level::High),
            (Instant::from_ps(11), Level::Low)
        ]
    );
    w(&mut h, IER, 1 << 1);
    h.advance(SimDuration::from_ps(10));
    h.drive(&reset, Reset::Released);
    h.advance(SimDuration::from_ps(10));
    assert_eq!(r(&mut h, IER), 1 << 1, "the release resets nothing");
}
