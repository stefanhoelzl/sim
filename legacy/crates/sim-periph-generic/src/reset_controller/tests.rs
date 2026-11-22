//! The reset controller on a harness: a request holds the line for the hold time, from the request's sampling one
//! root edge later.
use super::ResetController;
use sim_machine::Harness;
use sim_periph::{Reset, SimDuration};

/// A harness of a controller with the hold `hold` (in ps), and its `request` and `sys_rst` handles.
macro_rules! harness {
    ($hold:expr) => {{
        let rc = ResetController::builder()
            .hold(SimDuration::from_ps($hold))
            .build();
        let (request, reset) = (rc.request(), rc.sys_rst());
        let h = Harness::default()
            .join(rc)
            .build()
            .expect("the harness builds");
        (h, request, reset)
    }};
}

#[test]
fn a_reset_request_holds_the_line_for_the_hold_time() {
    let (mut h, request, reset) = harness!(100);
    assert_eq!(h.output(&reset), Reset::Released);
    h.push(&request, ());
    assert_eq!(
        h.output(&reset),
        Reset::Released,
        "sampled one root edge later"
    );
    h.advance(SimDuration::from_ps(1));
    assert_eq!(h.output(&reset), Reset::Asserted);
    h.advance(SimDuration::from_ps(60));
    h.push(&request, ());
    h.advance(SimDuration::from_ps(100));
    assert_eq!(
        h.output(&reset),
        Reset::Asserted,
        "the second request restarted it"
    );
    h.advance(SimDuration::from_ps(1));
    assert_eq!(h.output(&reset), Reset::Released);
    let instants: Vec<_> = h
        .history(&reset)
        .into_iter()
        .map(|(t, _)| t.as_ps())
        .collect();
    assert_eq!(instants, [1, 162], "the changes after the build");
}

#[test]
fn a_hold_of_zero_leaves_the_line_released() {
    // The release falls on the request's own instant: no net change of the line (ports.md "Value outputs": only
    // the net change per instant).
    let (mut h, request, reset) = harness!(0);
    h.advance(SimDuration::from_ps(10));
    h.push(&request, ());
    h.advance(SimDuration::from_ps(10));
    assert_eq!(h.output(&reset), Reset::Released);
    assert_eq!(h.history(&reset), [], "no change");
}
