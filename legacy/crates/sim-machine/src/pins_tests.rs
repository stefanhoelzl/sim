use sim_iface::{DigitalLevel, Drive, Level};

use super::*;

// Net state is snapshot state (serde), like model state.
#[test]
fn the_state_of_a_pin_net_round_trips_through_serde() {
    let state = NetState::<Drive> {
        drives: vec![Drive::Weak(Level::High), Drive::Strong(Level::Low)],
        level: Resolved::new(DigitalLevel::Clean(Level::Low)),
        pending: vec![HostSet {
            at: Instant::from_ps(5),
            seq: 0,
            party: 0,
            drive: Drive::from(true),
        }],
    };
    let json = serde_json::to_string(&state).unwrap();
    assert_eq!(
        serde_json::from_str::<NetState<Drive>>(&json).unwrap(),
        state
    );
    assert!(format!("{state:?}").starts_with("NetState { drives: [Weak(High), Strong(Low)]"));
}
