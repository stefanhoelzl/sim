// A layout its state type does not hold (a slot past the end of `[u32; 1]`): the layout constant does not compile.
use sim_types::{LayoutOf, StateSlot};

static SLOTS: [StateSlot; 1] = [StateSlot { name: "a", offset: 4, width: 4 }];
static LAYOUT: &LayoutOf<[u32; 1]> = sim_types::state_layout!(&SLOTS, [u32; 1]);

fn main() {
    let _ = LAYOUT.size();
}
