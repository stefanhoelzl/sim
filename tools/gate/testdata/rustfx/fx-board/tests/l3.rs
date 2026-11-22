//! L3-style test of the board crate: the only test of `fx_periph::clamp` (rule G119).

#[test]
fn clamp_caps_at_100() {
    assert_eq!(fx_periph::clamp(150), 100);
    assert_eq!(fx_periph::clamp(7), 7);
}
