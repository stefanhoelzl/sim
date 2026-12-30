//! A master of two channels. The first copies from a flash into the RAM, lazily where nothing conflicts; the second
//! copies from the RAM into the flash or within the RAM, or stops the first through the master's own registers,
//! eagerly. The core and another master write into the flash and read what the first channel writes. The flash's write
//! callback refuses the write, ignores it, stores the word, or stores another one too.

use sim::memory::{
    AddressRange, Bus, BusFault, Bytes, Chip, Interceptor, Master, Shape, Step, Target, View,
};
use sim::time::{Instant, SimDuration};

use super::super::toy::{
    self, IGNORES, Numbers, REFUSES, Regs, STORES, STORES_TWO, access, at, flash, input, memory,
    output, plain, ps, word,
};
use super::{Time, first_difference};

const FLASH: u32 = 0x1000;
const RAM: u32 = 0x2000;
const CHANNELS: u32 = 0x3000;
const OTHER: u32 = 0x4000;

/// What a write of a channel's register, by its number in [`Toy::orders`], asks: number 0 is the stop.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Order {
    Stop,
    /// A copy, a unit every `every` picoseconds.
    Start {
        from: u32,
        to: u32,
        units: u32,
        every: u64,
    },
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "a test master's state, a flag for each thing asked of it"
)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Channel {
    on: bool,
    start: bool,
    stop: bool,
    started: u64,
    every: u64,
    units: u32,
    moved: u32,
    from: u32,
    to: u32,
    /// Whether its transfer is lazy, so that its ranges stand.
    lazy: bool,
}

impl Channel {
    /// Its transfer's ranges: its output, and the whole flash, whose write callback may change any of its bytes.
    fn ranges(&self) -> [AddressRange; 2] {
        [output(self.to, self.units), input(FLASH, 16)]
    }

    /// Its lazy transfer is over, or goes on eagerly.
    fn release(&mut self, view: &mut View<'_>) {
        if core::mem::take(&mut self.lazy) {
            self.ranges()
                .into_iter()
                .for_each(|range| view.release(range));
        }
    }

    /// The instant of its unit `unit`.
    const fn at(&self, unit: u32) -> u64 {
        self.started + self.every * unit as u64
    }

    /// The addresses of the word that moves next.
    const fn next(&self) -> (u32, u32) {
        (self.from + 4 * self.moved, self.to + 4 * self.moved)
    }

    /// Its next instant: its next unit's, or a lazy transfer's end.
    const fn due(&self) -> u64 {
        self.at(if self.lazy {
            self.units
        } else {
            self.moved + 1
        })
    }
}

/// Whether the words from `a` and from `b`, each with its number, share one.
const fn meet((a, a_units): (u32, u32), (b, b_units): (u32, u32)) -> bool {
    a < b + 4 * b_units && b < a + 4 * a_units
}

#[derive(Clone, Debug, PartialEq)]
struct Toy {
    lazy: bool,
    /// Which channel goes first at an instant.
    first: usize,
    channels: [Channel; 2],
    orders: Vec<Order>,
    /// The wake-up at hand: its instant, the channels done at it, and the channel whose unit's read, or write, it waits
    /// for.
    now: u64,
    done: usize,
    doing: (usize, bool),
    /// The other master's transfer.
    other: Step,
    log: Vec<(u64, What, u32)>,
    /// The transfers that began lazy, and those that a conflict made eager, in number.
    sets: u32,
    conflicts: u32,
}

/// What an entry of the log is: a read of the other master's, a look at every byte, a read of the core.
#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    Other,
    Look,
    Core,
}

impl Toy {
    /// Whether the second channel's transfer conflicts with the first's: it writes what the first reads or writes, reads
    /// what it writes, writes anywhere into the flash, or stops it.
    fn conflicts(&self) -> bool {
        let [first, second] = &self.channels;
        let written = (second.to, second.units);
        let ranges = meet(written, (first.from, first.units))
            || meet(written, (first.to, first.units))
            || meet((second.from, second.units), (first.to, first.units));
        first.on && second.on && (ranges || second.to < RAM || second.to == CHANNELS)
    }

    /// Takes the order of channel `k` at `now`: the state alone, and the slot.
    fn take(&mut self, k: usize, number: u32, (view, now): (&mut View<'_>, Instant)) {
        let order = self.orders[usize::try_from(number).expect("a short list")];
        let channel = &mut self.channels[k];
        match order {
            Order::Stop if channel.on => channel.stop = true,
            Order::Start {
                from,
                to,
                units,
                every,
            } if !channel.on => {
                *channel = Channel {
                    on: true,
                    start: true,
                    every,
                    units,
                    from,
                    to,
                    ..Channel::default()
                };
            }
            _ => return,
        }
        view.wake_at(Some(now));
    }

    fn wake(&mut self, view: &mut View<'_>, now: Instant) -> Option<Step> {
        (self.now, self.done) = (now.as_ps(), 0);
        for channel in &mut self.channels {
            if !core::mem::take(&mut channel.stop) {
                continue;
            }
            channel.on = false;
            channel.release(view);
        }
        let starts = self.channels[0].start;
        for channel in &mut self.channels {
            if core::mem::take(&mut channel.start) {
                channel.started = self.now;
            }
        }
        let conflicts = self.conflicts();
        let first = &mut self.channels[0];
        if conflicts && first.lazy {
            first.release(view);
            self.conflicts += 1;
        } else if starts && first.on && self.lazy && !conflicts {
            first.lazy = true;
            first
                .ranges()
                .into_iter()
                .for_each(|range| view.intercept(range));
            self.sets += 1;
        }
        self.next(view)
    }

    /// The next channel's part of this instant, in their order; where none is left, the slot.
    fn next(&mut self, view: &mut View<'_>) -> Option<Step> {
        while self.done < 2 {
            let k = self.done ^ self.first;
            self.done += 1;
            let channel = &mut self.channels[k];
            if !channel.on || channel.stop || channel.due() != self.now {
                continue;
            }
            if channel.lazy {
                assert_eq!(channel.moved, channel.units, "caught up before its end");
                channel.release(view);
                channel.on = false;
                continue;
            }
            self.doing = (k, true);
            return Some(Step::Read(word(channel.next().0)));
        }
        self.plan(view);
        None
    }

    /// The slot: the earliest instant of a channel; a stop that came at this instant keeps the slot that it set.
    fn plan(&self, view: &mut View<'_>) {
        if self.channels.iter().any(|channel| channel.stop) {
            return;
        }
        let running = self.channels.iter().filter(|channel| channel.on);
        view.wake_at(running.map(Channel::due).min().map(ps));
    }

    /// A refused write ends its channel.
    fn answer(&mut self, view: &mut View<'_>, got: Result<u32, BusFault>) -> Option<Step> {
        let (k, reading) = self.doing;
        let channel = &mut self.channels[k];
        match got {
            Ok(value) if reading => {
                self.doing = (k, false);
                // The stop's number, not the word, goes into the registers.
                let value = if channel.to == CHANNELS { 0 } else { value };
                return Some(Step::Write(word(channel.next().1), value));
            }
            Ok(_) => {
                channel.moved += 1;
                channel.on = channel.moved < channel.units;
            }
            Err(_) => channel.on = false,
        }
        self.next(view)
    }

    fn catch_up(&mut self, bytes: &mut Bytes<'_>, through: Instant) {
        let first = &mut self.channels[0];
        while first.on
            && !first.stop
            && first.moved < first.units
            && first.at(first.moved + 1) <= through.as_ps()
        {
            toy::copy(bytes, first.next());
            first.moved += 1;
        }
    }
}

/// The chip: the flash's kind, and whether the other master is listed before the channels' or after it.
struct Board<const KIND: u8, const FIRST: bool>;

const DMA: Master<Toy> = Master {
    target: CHANNELS,
    wake: Toy::wake,
    answer: |toy, view, _, got| toy.answer(view, got),
};

const ONE: Master<Toy> = Master {
    target: OTHER,
    wake: |toy, _, _| Some(toy.other),
    answer: |toy, _, now, got| {
        let value = got.unwrap_or(0xBAD);
        toy.log.push((now.as_ps(), What::Other, value));
        None
    },
};

impl<const KIND: u8, const FIRST: bool> Chip for Board<KIND, FIRST> {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = &[
        flash::<_, 64, KIND>(FLASH),
        plain::<_, 0x100>(RAM),
        Target {
            base: CHANNELS,
            shape: Shape::of::<Regs<8>>(),
            read: |_, _, _| Ok(0),
            write: |toy, view, access, number| {
                let k = usize::from(access.offset() != 0);
                toy.take(k, number, (view, at(&access)));
                Ok(())
            },
        },
        // A write wakes the other master after as many halves of a unit.
        Target {
            base: OTHER,
            shape: Shape::of::<Regs<4>>(),
            read: |_, _, _| Ok(0),
            write: |_, view, access, halves| {
                let delay = SimDuration::from_ps(50 * u64::from(halves));
                view.wake_at(Some(at(&access) + delay));
                Ok(())
            },
        },
    ];
    const MASTERS: &'static [Master<Toy>] = if FIRST { &[ONE, DMA] } else { &[DMA, ONE] };
    const INTERCEPTORS: &'static [Interceptor<Toy>] = &[Interceptor {
        target: CHANNELS,
        catch_up: Toy::catch_up,
    }];
}

/// The number of an order of channel `k`: a stop once in five, else a copy; where `own`, one of the second channel in
/// four stops the first at its one unit.
fn an_order(toy: &mut Toy, numbers: &mut Numbers, (k, own): (usize, bool)) -> u32 {
    if numbers.one_in(5) {
        return 0;
    }
    let flash = FLASH + 4 * numbers.below(8);
    let mut units = 1 + numbers.below(8);
    let (from, to) = match (k, numbers.below(4)) {
        (0, _) => (flash, RAM + 0x80 + 4 * numbers.below(16)),
        (_, 0) if own => {
            units = 1;
            (RAM, CHANNELS)
        }
        (_, 0 | 1) => (
            RAM + 4 * numbers.below(8),
            RAM + 0x40 + 4 * numbers.below(8),
        ),
        _ => (RAM + 4 * numbers.below(8), flash),
    };
    toy.orders.push(Order::Start {
        from,
        to,
        units,
        every: 100 + 50 * u64::from(numbers.below(2)),
    });
    u32::try_from(toy.orders.len() - 1).expect("a short list")
}

/// A read or a write of a word of the flash or the RAM.
fn a_transfer(numbers: &mut Numbers) -> Step {
    let to = if numbers.one_in(2) {
        FLASH + 4 * numbers.below(16)
    } else {
        RAM + 4 * numbers.below(64)
    };
    if numbers.one_in(2) {
        Step::Write(word(to), numbers.next())
    } else {
        Step::Read(word(to))
    }
}

/// The next access of the core.
fn an_access(toy: &mut Toy, numbers: &mut Numbers, own: bool) -> Step {
    let write = |addr: u32, value: u32| Step::Write(word(addr), value);
    match numbers.below(10) {
        0 | 1 => write(CHANNELS, an_order(toy, numbers, (0, own))),
        2 | 3 => write(CHANNELS + 4, an_order(toy, numbers, (1, own))),
        4 | 5 => {
            toy.other = a_transfer(numbers);
            write(OTHER, numbers.below(8) * numbers.below(2))
        }
        6 | 7 => write(FLASH + 4 * numbers.below(16), numbers.next()),
        8 => write(RAM + 4 * numbers.below(64), numbers.next()),
        _ => Step::Read(word(RAM + 4 * numbers.below(64))),
    }
}

/// Plays 150 steps of the chip of `seed`: its state at the end.
fn play<const KIND: u8, const FIRST: bool>(seed: u64, lazy: bool, own: bool) -> Toy {
    let mut numbers = Numbers::of(seed);
    let mut bus = Bus::<Board<KIND, FIRST>>::new(Toy {
        lazy,
        first: usize::from(numbers.one_in(2)),
        channels: [Channel::default(); 2],
        orders: vec![Order::Stop],
        now: 0,
        done: 0,
        doing: (0, true),
        other: Step::Read(word(RAM)),
        log: vec![],
        sets: 0,
        conflicts: 0,
    });
    for base in [FLASH, RAM] {
        toy::fill(&mut bus, base, |_| numbers.next());
    }
    let mut time = Time::START;
    for _ in 0..150 {
        let (now, looks) = time.advance(&mut bus, &mut numbers, 3);
        if looks {
            let words = [FLASH, RAM].map(|base| memory(&bus, base));
            let all = words.iter().flatten();
            let hash = all.fold(0, |hash: u32, word| hash.rotate_left(3) ^ word);
            bus.state_mut().log.push((now.as_ps(), What::Look, hash));
        }
        let step = an_access(bus.state_mut(), &mut numbers, own);
        let quick = numbers.one_in(2);
        let answer = access(&mut bus, step, now, quick);
        let programs = matches!(step, Step::Write(to, _) if to.addr() < RAM);
        assert_eq!(answer.is_err(), KIND == REFUSES && programs);
        if let (Step::Read(_), Ok(value)) = (step, answer) {
            bus.state_mut().log.push((now.as_ps(), What::Core, value));
        }
    }
    bus.state().clone()
}

/// How many seeds a test plays.
const SEEDS: u64 = 12;

/// The chips of block `block` of the seeds, the other master in either place: lazy, every one logs what it logs eager.
fn check<const KIND: u8>(block: u64, own: bool) {
    let (mut sets, mut conflicts) = (0, 0);
    for seed in block * SEEDS + 1..=(block + 1) * SEEDS {
        for play in [play::<KIND, false>, play::<KIND, true>] {
            let [eager, lazy] = [false, true].map(|lazy| play(seed, lazy, own));
            let differs = first_difference(&eager.log, &lazy.log);
            assert_eq!(differs, None, "seed {seed}: entry, eager, lazy");
            (sets, conflicts) = (sets + lazy.sets, conflicts + lazy.conflicts);
        }
    }
    let few = u32::try_from(SEEDS).expect("a few");
    assert!(
        sets > 10 * few && conflicts > few,
        "{sets} sets, {conflicts} conflicts"
    );
}

mod writes_into_the_flash {
    fn refused(block: u64) {
        super::check::<{ super::REFUSES }>(block, false);
    }
    fn ignored(block: u64) {
        super::check::<{ super::IGNORES }>(block, false);
    }
    fn stored(block: u64) {
        super::check::<{ super::STORES }>(block, false);
    }
    fn stored_twice(block: u64) {
        super::check::<{ super::STORES_TWO }>(block, false);
    }

    mod that_it_refuses {
        use super::refused;
        sim_test_support::test_each!(refused; [a = 0, b = 1, c = 2]);
    }
    mod that_it_ignores {
        use super::ignored;
        sim_test_support::test_each!(ignored; [a = 0, b = 1, c = 2]);
    }
    mod that_it_stores {
        use super::stored;
        sim_test_support::test_each!(stored; [a = 0, b = 1, c = 2]);
    }
    mod that_it_stores_twice {
        use super::stored_twice;
        sim_test_support::test_each!(stored_twice; [a = 0, b = 1, c = 2]);
    }
}

/// The second channel stops the first through their registers, beside a flash that stores another word too.
mod stops_by_its_own_channel {
    fn stops(block: u64) {
        super::check::<{ super::STORES_TWO }>(block, true);
    }

    sim_test_support::test_each!(stops; [a = 0, b = 1, c = 2, d = 3, e = 4, f = 5]);
}
