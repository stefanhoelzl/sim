// A description is sorted by base, its windows apart: two windows that overlap don't compile once a bus reads the chip
// (specs/planned/memory-access/route.md, Decision 7).
use sim::memory::{Bus, Chip, MemoryMapped, Target, Transfer, Width};
use sim_model_bench::memory::Ram;
use sim::time::Instant;

struct Overlapping;
impl Chip for Overlapping {
    type State = Ram;
    const TARGETS: &'static [Target<Ram>] = &[
        Target { base: 0x2000_0000, size: 8, peek: None, read: Ram::read, write: Ram::write },
        Target { base: 0x2000_0004, size: 4, peek: None, read: Ram::read, write: Ram::write },
    ];
}

fn main() {
    let mut bus = Bus::<Overlapping>::new(Ram::new(vec![0; 8]));
    let word = Transfer::new(0, Width::W32).unwrap();
    let _ = bus.read(word, || Instant::from_ps(0));
}
