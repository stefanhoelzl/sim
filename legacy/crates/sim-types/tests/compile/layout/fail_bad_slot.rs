// A slot whose offset is not a multiple of its width: the layout constant does not compile.
use sim_types::{LayoutOf, StateSlot};

static SLOTS: [StateSlot; 1] = [StateSlot { name: "a", offset: 1, width: 2 }];
static LAYOUT: &LayoutOf<[u64; 2]> = sim_types::state_layout!(&SLOTS, [u64; 2]);

fn main() {
    let _ = LAYOUT.size();
}
