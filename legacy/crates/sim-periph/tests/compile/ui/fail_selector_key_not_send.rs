//! A selector's key is `Send` (memory-access.md "Selectors"): a key that isn't fails at the `impl`.

use std::rc::Rc;

use sim_periph::access::Selector;

struct Mpu {
    regions: Rc<u8>,
}

impl Selector for Mpu {
    type Key = Rc<u8>;

    fn key(&self) -> Rc<u8> {
        Rc::clone(&self.regions)
    }
}

fn main() {}
