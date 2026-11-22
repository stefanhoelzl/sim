//! Unit tests of the FLASH beyond the L3 requirement tests (`tests/flash_acr.rs`): the power-on state and the
//! reset line's sampling.

use super::Flash;
use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::model::Reply;
use sim_periph::{Reset, SimDuration};

const ACR: u32 = 0x00;

#[test]
fn default_is_the_power_on_state() {
    // FLASH-003-acr-reset-value: ACR resets to 0; a stored value shows that the register is live.
    let mut h = Harness::of(Flash::default()).unwrap();
    assert_eq!(h.access(Request::read(ACR)), Reply::ok(0));
    h.access(Request::write(ACR, 0x4905));
    assert_eq!(h.access(Request::read(ACR)), Reply::ok(0x4905));
}

#[test]
fn a_reset_line_change_is_taken_1_ps_after_it_and_only_its_assertion_resets() {
    // spec.md "Input sampling": `reset` is framework-sampled on the root clock with k = 1.
    let flash = Flash::default();
    let reset = flash.reset();
    let mut h = Harness::of(flash).unwrap();
    h.access(Request::write(ACR, 0x10F));
    h.drive(&reset, Reset::Asserted);
    assert_eq!(
        h.access(Request::read(ACR)),
        Reply::ok(0x10F),
        "not in the line's own instant"
    );
    h.advance(SimDuration::from_ps(1));
    assert_eq!(
        h.access(Request::read(ACR)),
        Reply::ok(0),
        "the reset instant: 1 ps later"
    );
    h.access(Request::write(ACR, 0x3));
    h.advance(SimDuration::from_ps(10));
    h.drive(&reset, Reset::Released);
    h.advance(SimDuration::from_ps(10));
    assert_eq!(
        h.access(Request::read(ACR)),
        Reply::ok(0x3),
        "the release resets nothing"
    );
}
