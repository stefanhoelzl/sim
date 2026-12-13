//! The cost of a change per consumer, in host instructions under callgrind (signals-report.md): N writes to a
//! producer's register on toy chips, by scenario: `signal-costs SCENARIO N`. Built as the report says.
use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connect, Connection, MemoryView, Shape, Target, Transfer, View, Width,
};
use sim::signal::{Change, Input, Level, Output};
use sim::time::Instant;

#[derive(Clone, Debug, PartialEq)]
struct Source {
    line: Output<Level>,
}

impl MemoryView for Source {
    const SIZE: u32 = 4;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 4, read: false, write: true }];
    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }
    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, value: u32) -> Result<(), BusFault> {
        self.line.set(Level::from(value != 0));
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Sink {
    line: Input<Level>,
    out: Output<Level>,
    n: u32,
}

impl MemoryView for Sink {
    const SIZE: u32 = 4;
    const BACKED: u32 = 4;
    const RANGES: &'static [CallbackRange] = &[];
    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }
    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Toy {
    source: Source,
    sinks: [Sink; 4],
}

fn sink() -> Sink {
    Sink { line: Input::new(Level::Low), out: Output::new(Level::Low), n: 0 }
}

/// The reaction: a count and a store into the view, the relay's output set.
fn on(s: &mut Sink, view: &mut View<'_>, change: Change<Level>) {
    s.n += 1;
    s.out.set(change.after);
    let _ = view.store(0, Width::W32, s.n);
}

struct ToSink<const K: usize>;
impl<C: Chip<State = Toy>, const K: usize> Connect<C> for ToSink<K> {
    type Value = Level;
    const FROM: Option<u32> = Some(0x100);
    const TO: Option<u32> = Some(0x200 + 0x100 * K as u32);
    const OUTPUT: fn(&Toy) -> &Output<Level> = |t| &t.source.line;
    const INPUT: fn(&mut Toy) -> &mut Input<Level> = |t| &mut t.sinks[K].line;
    const REACTION: fn(&mut Toy, &mut View<'_>, Change<Level>) = |t, view, change| on(&mut t.sinks[K], view, change);
}

/// The second wave: sink 0's output into sink 3.
struct Relay;
impl<C: Chip<State = Toy>> Connect<C> for Relay {
    type Value = Level;
    const FROM: Option<u32> = Some(0x200);
    const TO: Option<u32> = Some(0x500);
    const OUTPUT: fn(&Toy) -> &Output<Level> = |t| &t.sinks[0].out;
    const INPUT: fn(&mut Toy) -> &mut Input<Level> = |t| &mut t.sinks[3].line;
    const REACTION: fn(&mut Toy, &mut View<'_>, Change<Level>) = |t, view, change| on(&mut t.sinks[3], view, change);
}

macro_rules! targets {
    () => {
        &[
            Target {
                base: 0x100,
                shape: Shape::of::<Source>(),
                read: |t: &mut Toy, v, a| sim::memory::read(&mut t.source, v, a),
                write: |t: &mut Toy, v, a, x| sim::memory::write(&mut t.source, v, a, x),
            },
            Target {
                base: 0x200,
                shape: Shape::of::<Sink>(),
                read: |t: &mut Toy, v, a| sim::memory::read(&mut t.sinks[0], v, a),
                write: |t: &mut Toy, v, a, x| sim::memory::write(&mut t.sinks[0], v, a, x),
            },
            Target {
                base: 0x300,
                shape: Shape::of::<Sink>(),
                read: |t: &mut Toy, v, a| sim::memory::read(&mut t.sinks[1], v, a),
                write: |t: &mut Toy, v, a, x| sim::memory::write(&mut t.sinks[1], v, a, x),
            },
            Target {
                base: 0x400,
                shape: Shape::of::<Sink>(),
                read: |t: &mut Toy, v, a| sim::memory::read(&mut t.sinks[2], v, a),
                write: |t: &mut Toy, v, a, x| sim::memory::write(&mut t.sinks[2], v, a, x),
            },
            Target {
                base: 0x500,
                shape: Shape::of::<Sink>(),
                read: |t: &mut Toy, v, a| sim::memory::read(&mut t.sinks[3], v, a),
                write: |t: &mut Toy, v, a, x| sim::memory::write(&mut t.sinks[3], v, a, x),
            },
        ]
    };
}

macro_rules! chip {
    ($name:ident, [$($c:ty),*]) => {
        struct $name;
        impl Chip for $name {
            type State = Toy;
            const TARGETS: &'static [Target<Toy>] = targets!();
            const CONNECTIONS: &'static [Connection<Self>] = &[$(Connection::of::<$c>()),*];
        }
    };
}

chip!(None0, []);
chip!(One, [ToSink<0>]);
chip!(Three, [ToSink<0>, ToSink<1>, ToSink<2>]);
chip!(Waves, [ToSink<0>, Relay]);

#[inline(never)]
fn run<C: Chip<State = Toy>>(n: u32, change: bool) -> u32 {
    let mut bus = Bus::<C>::new(Toy { source: Source { line: Output::new(Level::Low) }, sinks: [sink(), sink(), sink(), sink()] });
    let word = Transfer::new(0x100, Width::W32).unwrap();
    for k in 0..n {
        let value = if change { k % 2 } else { 1 };
        let _ = std::hint::black_box(bus.write(word, std::hint::black_box(value), || Instant::from_ps(u64::from(k))));
    }
    bus.state().sinks.iter().map(|s| s.n).sum()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let n: u32 = args[2].parse().unwrap();
    let total = match args[1].as_str() {
        "none" => run::<None0>(n, true),
        "one" => run::<One>(n, true),
        "three" => run::<Three>(n, true),
        "waves" => run::<Waves>(n, true),
        "one-same" => run::<One>(n, false),
        "three-same" => run::<Three>(n, false),
        _ => panic!("scenario"),
    };
    println!("{total}");
}
