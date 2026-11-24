// A unit names the state words of its own ISA: a slot of another ISA doesn't fit its builder.
use sim::Slot;
use sim::ir::{Header, Unit, UnitFull};
use sim::time::Cycles1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mine;

impl Slot for Mine {
    const COUNT: usize = 1;
    fn index(self) -> usize {
        0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Other;

impl Slot for Other {
    const COUNT: usize = 8;
    fn index(self) -> usize {
        7
    }
}

fn main() {
    let header = Header { addr: 0, len: 2, cost: Cycles1::ONE };
    let _ = Unit::<Mine>::build(header, |u, first| {
        u.define(first, |i| {
            let value = i.get(Other);
            i.set(Mine, value);
        });
        Ok::<(), UnitFull>(())
    });
}
