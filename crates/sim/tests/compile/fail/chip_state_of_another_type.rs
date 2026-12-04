// A chip's state is its type's: no other type is taken from it (specs/planned/memory-access/chip-type.md, Decision 7).
use sim::memory::{Chip, Flash, MemoryMapped, Ram, Soc, Target};

struct Rom;
impl Chip for Rom {
    type State = Flash;
    const TARGETS: &'static [Target<Flash>] =
        &[Target { base: 0, size: 4, peek: None, read: Flash::read, write: Flash::write }];
}

fn main() {
    let soc = Soc::<Rom>::new(Flash::new(vec![0; 4]));
    let _: &Ram = soc.state();
}
