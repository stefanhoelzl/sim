// A description is sorted by base, its windows apart: two windows out of order don't compile once a bus reads the chip
// (specs/planned/memory-access/route.md, Decision 7).
use sim::memory::{Bus, Chip, MemoryMapped, Target, Transfer, Width};
use sim_model_bench::memory::Ram;
use sim::time::Instant;

struct OutOfOrder;
impl Chip for OutOfOrder {
    type State = Ram;
    const TARGETS: &'static [Target<Ram>] = &[
        Target { base: 0x2000_0000, size: 4, peek: None, read: Ram::read, write: Ram::write },
        Target { base: 0x0800_0000, size: 4, peek: None, read: Ram::read, write: Ram::write },
    ];
}

fn main() {
    let mut bus = Bus::<OutOfOrder>::new(Ram::new(vec![0; 4]));
    let word = Transfer::new(0, Width::W32).unwrap();
    let _ = bus.read(word, || Instant::from_ps(0));
}
