// A valid layout over static slots is a constant.
use sim_types::{LayoutOf, StateSlot};

static SLOTS: [StateSlot; 2] = [
    StateSlot { name: "a", offset: 0, width: 4 },
    StateSlot { name: "b", offset: 8, width: 8 },
];
static LAYOUT: &LayoutOf<[u64; 2]> = sim_types::state_layout!(&SLOTS, [u64; 2]);

fn main() {
    assert_eq!(LAYOUT.size(), 16);
}
