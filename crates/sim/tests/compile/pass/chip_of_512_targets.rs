// A description of 512 targets, the most a chip has, builds, and its bus reads (specs/planned/memory-access/route.md,
// Decision 4). Its build makes trybuild build the compile-fail cases too, where the limit's and the order's errors come
// at monomorphization, which `cargo check` doesn't reach.
use sim::memory::{Bus, Chip, MemoryMapped, Target, Transfer, Width};
use sim_model_bench::memory::Ram;
use sim::time::Instant;

const EMPTY: Target<Ram> = Target { base: 0, size: 0, peek: None, read: Ram::read, write: Ram::write };

struct Most;
impl Chip for Most {
    type State = Ram;
    const TARGETS: &'static [Target<Ram>] = &{
        let mut targets = [EMPTY; 512];
        targets[511].size = 4;
        targets
    };
}

fn main() {
    let mut bus = Bus::<Most>::new(Ram::new(vec![0; 4]));
    let word = Transfer::new(0, Width::W32).unwrap();
    assert_eq!(bus.write(word, 7, || Instant::from_ps(0)), Ok(None));
    assert_eq!(bus.read(word, || Instant::from_ps(0)), Ok(7));
}
