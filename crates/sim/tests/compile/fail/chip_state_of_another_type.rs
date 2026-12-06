// A chip's state is its type's: no other type is taken from it (specs/planned/memory-access/chip-type.md, Decision 7).
use sim::memory::{Bus, Chip, Shape, Target};
use sim_model_bench::memory::{Flash, Ram};

struct Rom;
impl Chip for Rom {
    type State = Flash<4>;
    const TARGETS: &'static [Target<Flash<4>>] = &[Target {
        base: 0,
        shape: Shape::of::<Flash<4>>(),
        read: |flash, view, access| sim::memory::read(flash, view, access),
        write: |flash, view, access, value| sim::memory::write(flash, view, access, value),
    }];
}

fn main() {
    let soc = Bus::<Rom>::new(Flash);
    let _: &Ram<4> = soc.state();
}
