// A master has one interceptor: two of one target don't compile once a bus reads the chip
// (specs/architecture/interceptors.md, "Decisions").
use sim::memory::{Bus, Chip, Interceptor, Master, Model, Shape, Target};
use sim_model_bench::memory::Ram;

struct Lone;
impl Chip for Lone {
    type State = Ram<4>;
    const TARGETS: &'static [Target<Ram<4>>] = &[target(0x100), target(0x200)];
    const MODELS: &'static [Model<Ram<4>>] = &[Model { target: 0x100, wake: |_, _, _| {} }];
    const MASTERS: &'static [Master<Ram<4>>] =
        &[Master { target: 0x200, wake: |_, _, _| None, answer: |_, _, _, _| None }];
    const INTERCEPTORS: &'static [Interceptor<Ram<4>>] = &[interceptor(0x200), interceptor(0x200)];
}

const fn target(base: u32) -> Target<Ram<4>> {
    Target {
        base,
        shape: Shape::of::<Ram<4>>(),
        read: sim::memory::read,
        write: sim::memory::write,
    }
}

const fn interceptor(target: u32) -> Interceptor<Ram<4>> {
    Interceptor { target, catch_up: |_, _, _| {} }
}

fn main() {
    let _ = Bus::<Lone>::new(Ram);
}
