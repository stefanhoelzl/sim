// A description has at most 512 targets, empty windows included: 513 don't compile once a bus reads the chip
// (specs/planned/memory-access/route.md, Decision 4).
use sim::memory::{Bus, Chip, MemoryMapped, Target, Transfer, Width};
use sim_model_bench::memory::Ram;
use sim::time::Instant;

const EMPTY: Target<Ram> = Target { base: 0, size: 0, peek: None, read: Ram::read, write: Ram::write };

struct Crowded;
impl Chip for Crowded {
    type State = Ram;
    const TARGETS: &'static [Target<Ram>] = &[EMPTY; 513];
}

fn main() {
    let mut bus = Bus::<Crowded>::new(Ram::new(vec![0; 4]));
    let word = Transfer::new(0, Width::W32).unwrap();
    let _ = bus.read(word, || Instant::from_ps(0));
}
