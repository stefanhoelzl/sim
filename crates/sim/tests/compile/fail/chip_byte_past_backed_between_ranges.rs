// Every byte of a window past BACKED lies in a range: a gap between two ranges past the bytes doesn't compile once a
// bus reads the chip (specs/planned/memory-access/views.md, Decision 13).
use sim::memory::{Access, Bus, BusFault, CallbackRange, Chip, MemoryView, Shape, Target, Transfer, View, Width};
use sim::time::Instant;

struct Model;
impl MemoryView for Model {
    const SIZE: u32 = 16;
    const BACKED: u32 = 4;
    const RANGES: &'static [CallbackRange] = &[
        CallbackRange { start: 4, end: 8, read: true, write: true },
        CallbackRange { start: 12, end: 16, read: true, write: true },
    ];
    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Ok(0)
    }
    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Ok(())
    }
}

struct One;
impl Chip for One {
    type State = ();
    const TARGETS: &'static [Target<()>] = &[Target {
        base: 0,
        shape: Shape::of::<Model>(),
        read: |_, view, access| sim::memory::read(&mut Model, view, access),
        write: |_, view, access, value| sim::memory::write(&mut Model, view, access, value),
    }];
}

fn main() {
    let mut bus = Bus::<One>::new(());
    let word = Transfer::new(0, Width::W32).expect("an aligned word transfer at 0");
    let _ = bus.read(word, || Instant::from_ps(0));
}
