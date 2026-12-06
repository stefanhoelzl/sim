// A description of 512 targets, the most a chip has, builds, and its bus reads (specs/planned/memory-access/route.md,
// Decision 4). Its build makes trybuild build the compile-fail cases too, where the limit's and the order's errors come
// at monomorphization, which `cargo check` doesn't reach.
use sim::memory::{Bus, Change, Chip, Shape, Target, Transfer, Width};
use sim_model_bench::memory::Ram;
use sim::time::Instant;

const EMPTY: Target<()> = Target {
    base: 0,
    shape: Shape::of::<Ram<0>>(),
    read: |_, view, access| sim::memory::read(&mut Ram::<0>, view, access),
    write: |_, view, access, value| sim::memory::write(&mut Ram::<0>, view, access, value),
};

struct Most;
impl Chip for Most {
    type State = ();
    const TARGETS: &'static [Target<()>] = &{
        let mut targets = [EMPTY; 512];
        targets[511] = Target {
            base: 0,
            shape: Shape::of::<Ram<4>>(),
            read: |_, view, access| sim::memory::read(&mut Ram::<4>, view, access),
            write: |_, view, access, value| sim::memory::write(&mut Ram::<4>, view, access, value),
        };
        targets
    };
}

fn main() {
    let mut bus = Bus::<Most>::new(());
    let word = Transfer::new(0, Width::W32).expect("an aligned word transfer at 0");
    let change = bus.write(word, 7, || Instant::from_ps(0));
    assert_eq!(change.map(|change| change.map(Change::target).map(usize::from)), Ok(Some(511)));
    assert_eq!(bus.read(word, || Instant::from_ps(0)).map(|(value, _)| value), Ok(7));
}
