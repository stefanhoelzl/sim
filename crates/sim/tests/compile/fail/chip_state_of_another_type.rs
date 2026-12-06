// A chip's state is its type's: no other type is taken from it (specs/planned/memory-access/chip-type.md, Decision 7).
use sim::memory::{Chip, MemoryMapped, Bus, Target};
use sim_model_bench::memory::{Flash, Ram};

struct Rom;
impl Chip for Rom {
    type State = Flash;
    const TARGETS: &'static [Target<Flash>] =
        &[Target { base: 0, size: 4, peek: None, read: Flash::read, write: Flash::write }];
}

fn main() {
    let soc = Bus::<Rom>::new(Flash::new(vec![0; 4]));
    let _: &Ram = soc.state();
}
