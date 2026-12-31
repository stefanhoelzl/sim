//! Two lazy copiers, another master listed before, between, or after them, which reads, writes, starts, and stops, a
//! model whose bytes a copier may read or write, woken by its slot and by a line, a line whose reaction starts or stops
//! the first copier, and a flash whose write stores a second word too.

use sim::memory::{
    Access, AddressRange, Bus, BusFault, Bytes, CallbackRange, Chip, Connection, Consumer,
    Interceptor, Master, MemoryView, Model, ModelId, Producer, Shape, Step, Target, View, Width,
};
use sim::signal::{Change, Digital, Input, Outputs};
use sim::time::{Instant, SimDuration};

use super::super::toy::{
    self, Numbers, Regs, STORES_TWO, access, at, flash, flip, input, low, memory, output, plain,
    ps, word,
};
use super::{Time, first_difference};

const RAM: u32 = 0x1000;
const COPIERS: [u32; 2] = [0x2000, 0x2100];
const OTHER: u32 = 0x3000;
const MAIL: u32 = 0x4000;
const SWITCH: u32 = 0x5000;
const HALT: u32 = 0x5100;
const FLASH: u32 = 0x8000;
const UNIT: u64 = 100;

/// What a write of a copier's register, by its number in [`Toy::orders`], or a reaction asks of it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Order {
    Stop,
    /// A copy of up to 8 words, at whose end the copier may give the other master a task.
    Start {
        from: u32,
        to: u32,
        units: u32,
        then: Option<u32>,
    },
}

/// A task of the other master, by its number in [`Toy::tasks`]: after some halves of a unit, a read, a write, or a read
/// and a write of what it makes of it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Task {
    halves: u32,
    addr: u32,
    kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Read,
    Write(u32),
    Change,
}

/// The transfer whose answer a copier waits for: its unit's read, its unit's write, or the task that it gave.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Doing {
    #[default]
    Read,
    Write,
    Tell,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "a test master's state, a flag for each thing asked of it"
)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Copier {
    on: bool,
    start: bool,
    stop: bool,
    started: u64,
    units: u32,
    moved: u32,
    from: u32,
    to: u32,
    then: Option<u32>,
    /// Whether its transfer is lazy, so that its ranges stand.
    lazy: bool,
    doing: Doing,
}

impl Copier {
    /// The instant of its unit `unit`.
    const fn at(&self, unit: u32) -> u64 {
        self.started + UNIT * unit as u64
    }

    /// The addresses of the word that moves next.
    const fn next(&self) -> (u32, u32) {
        (self.from + 4 * self.moved, self.to + 4 * self.moved)
    }

    /// Takes `order` at `now`: a stop where it runs, a start where it doesn't; the state alone, and the slot.
    fn take(&mut self, order: Order, view: &mut View<'_>, now: Instant) {
        match order {
            Order::Stop if self.on => self.stop = true,
            Order::Start {
                from,
                to,
                units,
                then,
            } if !self.on => {
                *self = Self {
                    on: true,
                    start: true,
                    units,
                    from,
                    to,
                    then,
                    ..Self::default()
                };
            }
            _ => return,
        }
        view.wake_at(Some(now));
    }

    /// Its transfer's ranges: its output, and its input, of which the flash counts whole, since its write callback may
    /// change any of its bytes.
    fn ranges(&self) -> [AddressRange; 2] {
        let read = if self.from >= FLASH {
            input(FLASH, 16)
        } else {
            input(self.from, self.units)
        };
        [output(self.to, self.units), read]
    }

    /// Whether its transfer can be lazy: neither end lies in the mail, whose model sees the bytes, and no range of the
    /// other copier's, `other`, stands in its own.
    fn can_be_lazy(&self, other: &Self) -> bool {
        let sees = |addr: u32| (MAIL..MAIL + 16).contains(&addr);
        let meets = |a: AddressRange, b: AddressRange| a.start < b.end && b.start < a.end;
        let free = |range| !(other.lazy && other.ranges().into_iter().any(|b| meets(range, b)));
        !sees(self.from) && !sees(self.to) && self.ranges().into_iter().all(free)
    }

    /// Its lazy transfer is over; whether it was lazy.
    fn release(&mut self, view: &mut View<'_>) -> bool {
        if self.lazy {
            self.ranges()
                .into_iter()
                .for_each(|range| view.release(range));
        }
        core::mem::take(&mut self.lazy)
    }

    /// Its count: the units moved, from its state; one that no copy reaches where it doesn't run.
    const fn count(&self) -> u32 {
        if self.on { self.moved } else { 0xFFFF }
    }

    /// Its end, and the task that it gives there.
    fn end(&mut self) -> Option<Step> {
        self.on = false;
        self.doing = Doing::Tell;
        self.then.map(|task| Step::Write(word(OTHER), task))
    }

    /// Its wake-up beside the copier `other`.
    fn wake(
        &mut self,
        (lazy, other): (bool, &Self),
        view: &mut View<'_>,
        now: Instant,
    ) -> Option<Step> {
        if core::mem::take(&mut self.stop) {
            self.on = false;
            view.wake_at(None);
            self.release(view);
            return None;
        }
        if core::mem::take(&mut self.start) {
            self.started = now.as_ps();
            self.lazy = lazy && self.can_be_lazy(other);
            if self.lazy {
                self.ranges()
                    .into_iter()
                    .for_each(|range| view.intercept(range));
            }
            let first = if self.lazy { self.units } else { 1 };
            view.wake_at(Some(ps(self.at(first))));
            return None;
        }
        if self.release(view) {
            assert_eq!(self.moved, self.units, "caught up before its end");
            return self.end();
        }
        self.doing = Doing::Read;
        Some(Step::Read(word(self.next().0)))
    }

    fn answer(&mut self, view: &mut View<'_>, value: u32) -> Option<Step> {
        match self.doing {
            Doing::Read => {
                self.doing = Doing::Write;
                return Some(Step::Write(word(self.next().1), value));
            }
            Doing::Write => {}
            Doing::Tell => return None,
        }
        self.moved += 1;
        if self.moved == self.units {
            return self.end();
        }
        view.wake_at(Some(ps(self.at(self.moved + 1))));
        None
    }

    fn catch_up(&mut self, bytes: &mut Bytes<'_>, through: Instant) {
        let runs = self.on && !self.stop && !self.start;
        while runs && self.moved < self.units && self.at(self.moved + 1) <= through.as_ps() {
            toy::copy(bytes, self.next());
            self.moved += 1;
        }
    }
}

/// What an entry of the log is: a read of the other master's, the model's wake-up, its reaction, a look at every byte, a
/// read of the core.
#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    Other,
    Woke,
    Reacted,
    Look,
    Core,
}

#[derive(Clone, Debug, PartialEq)]
struct Toy {
    lazy: bool,
    copiers: [Copier; 2],
    orders: Vec<Order>,
    tasks: Vec<Task>,
    task: Task,
    reading: bool,
    halted: Order,
    halt: Outputs<Digital, 1>,
    halt_in: Input<Digital>,
    switch: Outputs<Digital, 1>,
    switch_in: Input<Digital>,
    log: Vec<(u64, What, u32)>,
    /// The lazy transfers, in number.
    sets: u32,
}

/// The entry `number` of a list of orders or tasks.
fn listed<T: Copy>(list: &[T], number: u32) -> T {
    list[usize::try_from(number).expect("a short list")]
}

/// The model's bytes: a word whose read sums the others and whose write arms the model and stores, then three plain
/// ones.
struct Mail;

fn sum(view: &View<'_>) -> u32 {
    (1..4).fold(0, |sum: u32, k| {
        sum.rotate_left(5) ^ view.load(4 * k, Width::W32).expect("a word of the mail")
    })
}

impl MemoryView for Mail {
    const SIZE: u32 = 16;
    const BACKED: u32 = 16;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 4,
        read: true,
        write: true,
    }];

    fn read(&mut self, view: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Ok(sum(view))
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        let halves = SimDuration::from_ps(50 * u64::from(1 + value % 4));
        view.wake_at(Some(at(&access) + halves));
        view.store(8, Width::W32, value)
    }
}

const fn copier<const C: usize>() -> Target<Toy> {
    Target {
        base: COPIERS[C],
        shape: Shape::of::<Regs<4>>(),
        read: |toy, _, _| Ok(toy.copiers[C].count()),
        write: |toy, view, access, number| {
            let order = listed(&toy.orders, number);
            toy.copiers[C].take(order, view, at(&access));
            Ok(())
        },
    }
}

const TARGETS: &[Target<Toy>] = &[
    plain::<_, 0x100>(RAM),
    copier::<0>(),
    copier::<1>(),
    Target {
        base: OTHER,
        shape: Shape::of::<Regs<4>>(),
        read: |_, _, _| Ok(0),
        write: |toy, view, access, number| {
            toy.task = listed(&toy.tasks, number);
            let halves = SimDuration::from_ps(50 * u64::from(toy.task.halves));
            view.wake_at(Some(at(&access) + halves));
            Ok(())
        },
    },
    Target {
        base: MAIL,
        shape: Shape::of::<Mail>(),
        read: |_, view, access| sim::memory::read(&mut Mail, view, access),
        write: |_, view, access, value| sim::memory::write(&mut Mail, view, access, value),
    },
    Target {
        base: SWITCH,
        shape: Shape::of::<Regs<4>>(),
        read: |_, _, _| Ok(0),
        write: |toy, _, _, _| {
            flip(&mut toy.switch, 0);
            Ok(())
        },
    },
    Target {
        base: HALT,
        shape: Shape::of::<Regs<4>>(),
        read: |_, _, _| Ok(0),
        write: |toy, _, _, number| {
            toy.halted = listed(&toy.orders, number);
            flip(&mut toy.halt, 0);
            Ok(())
        },
    },
    flash::<_, 64, STORES_TWO>(FLASH),
];

/// The switch's line into the model, whose reaction sums its bytes and wakes it there; the halt's into the first copier,
/// whose reaction gives it an order.
struct Switched;
/// The switch's output, its line.
struct Switch;

impl<C: Chip<State = Toy>> Producer<C> for Switch {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(SWITCH));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.switch;
}

/// The halt's output, its line.
struct Halt;

impl<C: Chip<State = Toy>> Producer<C> for Halt {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(HALT));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.halt;
}

struct Halted;

impl<C: Chip<State = Toy>> Consumer<C> for Switched {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(MAIL));
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.switch_in;
    const REACTION: fn(&mut Toy, &mut View<'_>, Change<Digital>) = |toy, view, change| {
        toy.log.push((change.at.as_ps(), What::Reacted, sum(view)));
        view.wake_at(Some(change.at));
    };
}

impl<C: Chip<State = Toy>> Consumer<C> for Halted {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(COPIERS[0]));
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.halt_in;
    const REACTION: fn(&mut Toy, &mut View<'_>, Change<Digital>) =
        |toy, view, change| toy.copiers[0].take(toy.halted, view, change.at);
}

const fn master<const C: usize>() -> Master<Toy> {
    Master {
        target: COPIERS[C],
        wake: |toy, view, now| {
            let stood = toy.copiers[C].lazy;
            let other = toy.copiers[1 - C];
            let step = toy.copiers[C].wake((toy.lazy, &other), view, now);
            toy.sets += u32::from(!stood && toy.copiers[C].lazy);
            step
        },
        answer: |toy, view, _, got| toy.copiers[C].answer(view, got.expect("a transfer in memory")),
    }
}

const fn interceptor<const C: usize>() -> Interceptor<Toy> {
    Interceptor {
        target: COPIERS[C],
        catch_up: |toy, bytes, through| toy.copiers[C].catch_up(bytes, through),
    }
}

/// The other master.
const ONE: Master<Toy> = Master {
    target: OTHER,
    wake: |toy, _, _| {
        let to = word(toy.task.addr);
        toy.reading = !matches!(toy.task.kind, Kind::Write(_));
        Some(match toy.task.kind {
            Kind::Write(value) => Step::Write(to, value),
            Kind::Read | Kind::Change => Step::Read(to),
        })
    },
    answer: |toy, _, now, got| {
        let value = got.expect("a transfer in memory");
        if !core::mem::take(&mut toy.reading) {
            return None;
        }
        toy.log.push((now.as_ps(), What::Other, value));
        let changed = value.wrapping_mul(5).wrapping_add(1);
        (toy.task.kind == Kind::Change).then(|| Step::Write(word(toy.task.addr), changed))
    },
};

/// The chip, the other master listed before the copiers, between them, or after them.
struct Board<const PLACE: u8>;

impl<const PLACE: u8> Chip for Board<PLACE> {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = TARGETS;
    const MODELS: &'static [Model<Toy>] = &[Model::at(&[MAIL], |toy, view, now| {
        toy.log.push((now.as_ps(), What::Woke, sum(view)));
        let stored = u32::try_from(now.as_ps()).expect("a short run");
        view.store(12, Width::W32, stored)
            .expect("a word of the mail");
    })];
    const MASTERS: &'static [Master<Toy>] = match PLACE {
        0 => &[ONE, master::<0>(), master::<1>()],
        1 => &[master::<0>(), ONE, master::<1>()],
        _ => &[master::<1>(), master::<0>(), ONE],
    };
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<Switch, 0, Switched>(),
        Connection::of::<Halt, 0, Halted>(),
    ];
    const INTERCEPTORS: &'static [Interceptor<Toy>] = &[interceptor::<1>(), interceptor::<0>()];
}

/// A word of the RAM, of the mail, or of the flash.
fn any_word(numbers: &mut Numbers) -> u32 {
    match numbers.below(8) {
        0 | 1 => MAIL + 4 * numbers.below(4),
        2 => FLASH + 4 * numbers.below(16),
        _ => RAM + 4 * numbers.below(64),
    }
}

/// A copy from the RAM's lower half, the mail, or the flash into the RAM's upper half or the mail.
fn a_start(numbers: &mut Numbers, tasks: &mut Vec<Task>) -> Order {
    let (from, most) = match numbers.below(4) {
        0 => (MAIL + 4, 3),
        1 => (FLASH + 4 * numbers.below(8), 8),
        _ => (RAM + 4 * numbers.below(16), 8),
    };
    let (to, most) = if numbers.one_in(4) {
        (MAIL + 4, 3)
    } else {
        (RAM + 0x80 + 4 * numbers.below(16), most)
    };
    let units = 1 + numbers.below(most);
    let then = numbers.one_in(2).then(|| {
        // The word that just arrived, at the end's instant.
        let task = Task {
            halves: 0,
            addr: to + 4 * (units - 1),
            kind: Kind::Read,
        };
        list(tasks, task)
    });
    Order::Start {
        from,
        to,
        units,
        then,
    }
}

/// Lists `item` and answers its number.
fn list<T>(list: &mut Vec<T>, item: T) -> u32 {
    list.push(item);
    u32::try_from(list.len() - 1).expect("a short list")
}

/// The number of an order, a stop once in `stops`.
fn an_order(toy: &mut Toy, numbers: &mut Numbers, stops: u32) -> u32 {
    let order = if numbers.one_in(stops) {
        Order::Stop
    } else {
        a_start(numbers, &mut toy.tasks)
    };
    list(&mut toy.orders, order)
}

/// The number of a task of the other master; where `counts`, some read a copier's count.
fn a_task(toy: &mut Toy, numbers: &mut Numbers, counts: bool) -> u32 {
    let copier = listed(&COPIERS, numbers.below(2));
    let (addr, kind) = match numbers.below(5) {
        0 | 1 => (copier, Kind::Write(an_order(toy, numbers, 2))),
        2 if counts => (copier, Kind::Read),
        2 | 3 => (any_word(numbers), Kind::Read),
        _ => (any_word(numbers), Kind::Change),
    };
    let halves = numbers.below(8) * numbers.below(2);
    list(&mut toy.tasks, Task { halves, addr, kind })
}

/// The next access of the core.
fn an_access(toy: &mut Toy, numbers: &mut Numbers, counts: bool) -> Step {
    let write = |addr: u32, value: u32| Step::Write(word(addr), value);
    match numbers.below(15) {
        0..=2 => write(COPIERS[0], an_order(toy, numbers, 6)),
        3 | 4 => write(COPIERS[1], an_order(toy, numbers, 6)),
        5 => write(HALT, an_order(toy, numbers, 2)),
        6..=8 => write(OTHER, a_task(toy, numbers, counts)),
        9 => write(SWITCH, 1),
        10 => write(any_word(numbers), numbers.next()),
        11 if counts => Step::Read(word(listed(&COPIERS, numbers.below(2)))),
        _ => Step::Read(word(any_word(numbers))),
    }
}

/// The chip of `seed` before its first access.
fn chip<const PLACE: u8>(numbers: &mut Numbers, lazy: bool) -> Bus<Board<PLACE>> {
    let mut bus = Bus::<Board<PLACE>>::new(Toy {
        lazy,
        copiers: [Copier::default(); 2],
        orders: vec![],
        tasks: vec![],
        task: Task {
            halves: 0,
            addr: RAM,
            kind: Kind::Read,
        },
        reading: false,
        halted: Order::Stop,
        halt: Outputs::new([Digital::LOW]),
        halt_in: low(),
        switch: Outputs::new([Digital::LOW]),
        switch_in: low(),
        log: vec![],
        sets: 0,
    });
    for base in [RAM, FLASH] {
        toy::fill(&mut bus, base, |_| numbers.next());
    }
    bus
}

/// Plays 120 steps of the chip of `seed`: its state at the end.
fn play<const PLACE: u8>(seed: u64, lazy: bool, counts: bool) -> Toy {
    let mut numbers = Numbers::of(seed);
    let mut bus = chip::<PLACE>(&mut numbers, lazy);
    let mut time = Time::START;
    for _ in 0..120 {
        let (now, looks) = time.advance(&mut bus, &mut numbers, 4);
        if looks {
            let words = [RAM, MAIL, FLASH].map(|base| memory(&bus, base));
            let all = words.iter().flatten();
            let hash = all.fold(0, |hash: u32, word| hash.rotate_left(3) ^ word);
            bus.state_mut().log.push((now.as_ps(), What::Look, hash));
        }
        // One instruction: one or two accesses at one instant.
        for _ in 0..=numbers.below(2) {
            let step = an_access(bus.state_mut(), &mut numbers, counts);
            let quick = numbers.one_in(2);
            let value = access(&mut bus, step, now, quick).expect("an access in memory");
            if matches!(step, Step::Read(_)) {
                bus.state_mut().log.push((now.as_ps(), What::Core, value));
            }
        }
    }
    bus.state().clone()
}

/// How many seeds a test plays.
const SEEDS: u64 = 12;

/// The chips of block `block` of the seeds, the other master at `PLACE`: lazy, every one logs what it logs eager.
fn check<const PLACE: u8>(block: u64, counts: bool) {
    let mut sets = 0;
    for seed in block * SEEDS + 1..=(block + 1) * SEEDS {
        let [eager, lazy] = [false, true].map(|lazy| play::<PLACE>(seed, lazy, counts));
        let differs = first_difference(&eager.log, &lazy.log);
        assert_eq!(differs, None, "seed {seed}: entry, eager, lazy");
        sets += lazy.sets;
    }
    assert!(
        sets > 5 * u32::try_from(SEEDS).expect("a few"),
        "{sets} sets"
    );
}

mod plain_accesses {
    fn before(block: u64) {
        super::check::<0>(block, false);
    }
    fn between(block: u64) {
        super::check::<1>(block, false);
    }
    fn after(block: u64) {
        super::check::<2>(block, false);
    }

    mod listed_before {
        use super::before;
        sim_test_support::test_each!(before; [a = 0, b = 1, c = 2, d = 3, e = 4, f = 5]);
    }
    mod listed_between {
        use super::between;
        sim_test_support::test_each!(between; [a = 0, b = 1, c = 2, d = 3, e = 4, f = 5]);
    }
    mod listed_after {
        use super::after;
        sim_test_support::test_each!(after; [a = 0, b = 1, c = 2, d = 3, e = 4, f = 5]);
    }
}

mod counts_read {
    fn before(block: u64) {
        super::check::<0>(block, true);
    }
    fn between(block: u64) {
        super::check::<1>(block, true);
    }
    fn after(block: u64) {
        super::check::<2>(block, true);
    }

    mod listed_before {
        use super::before;
        sim_test_support::test_each!(before; [a = 0, b = 1, c = 2, d = 3, e = 4, f = 5]);
    }
    mod listed_between {
        use super::between;
        sim_test_support::test_each!(between; [a = 0, b = 1, c = 2, d = 3, e = 4, f = 5]);
    }
    mod listed_after {
        use super::after;
        sim_test_support::test_each!(after; [a = 0, b = 1, c = 2, d = 3, e = 4, f = 5]);
    }
}
