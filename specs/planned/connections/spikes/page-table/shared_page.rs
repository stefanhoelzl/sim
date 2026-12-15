//! Spike scratch: host instructions of one quick read at a plain page and at a page two windows share, on a chip of
//! 64 windows: `shared_page plain|shared N`.

use sim::memory::{Bus, BusFault, CallbackRange, Chip, MemoryView, Shape, Target, Transfer, View, Access, Width};
use sim::time::Instant;

struct Word;

impl MemoryView for Word {
    const SIZE: u32 = 0x200;
    const BACKED: u32 = 0x200;
    const RANGES: &'static [CallbackRange] = &[];
    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }
    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

const fn target(base: u32) -> Target<()> {
    Target {
        base,
        shape: Shape::of::<Word>(),
        read: |_, view, access| sim::memory::read(&mut Word, view, access),
        write: |_, view, access, value| sim::memory::write(&mut Word, view, access, value),
    }
}

/// 64 windows of 0x200 bytes: the first 62 a page apart (one window per page), the last two sharing one page.
const TARGETS: [Target<()>; 64] = {
    let mut t = [target(0); 64];
    let mut k = 0;
    while k < 62 {
        t[k] = target(0x4000_0000 + (k as u32) * 0x400);
        k += 1;
    }
    t[62] = target(0x4010_0000);
    t[63] = target(0x4010_0200);
    t
};

struct Many;

impl Chip for Many {
    type State = ();
    const TARGETS: &'static [Target<()>] = &TARGETS;
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let addr = if args[1] == "plain" { 0x4000_8004 } else { 0x4010_0204 };
    let n: u32 = args[2].parse().expect("a count");
    let mut bus = Bus::<Many>::new(());
    let transfer = Transfer::new(addr, Width::W32).expect("aligned");
    let at = Instant::from_ps(0);
    let mut sum = 0u32;
    for _ in 0..n {
        if let Ok(Ok((v, _))) = bus.read_quick(core::hint::black_box(transfer), || at) {
            sum = sum.wrapping_add(v);
        }
    }
    println!("{sum}");
}
