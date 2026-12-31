//! The enumeration: everything that can act or look at a unit's own instant, on a toy chip with no core. A copier of
//! four units, lazy or eager by its state, with a second, eager channel; a second copier; a master of one transfer; a
//! model; and host code. A cell is one act at one instant beside one other transfer, by name. It runs with the copiers
//! lazy and eager, and the two must agree in every value read, every instant at which a function ran, the line, and
//! every byte: looked at once at the end, and once at each half unit after the act. Each cell runs twice so, the
//! copiers' last unit lazy too, and an eager transfer inside their own ranges.
//!
//! Three families lie beside the table: a line moved into the copier in the middle of its last unit; a transfer that a
//! line's reaction starts inside one long [`Bus::wake`]; and an access to a target with wake-ups due before it, in a
//! range.

use sim::memory::{
    Access, AddressRange, Bus, BusFault, Bytes, CallbackRange, Chip, Connection, Consumer,
    Interceptor, Master, MemoryView, Model, ModelId, Producer, Shape, Step, Target, TransferPlan,
    Transfers, View, WakeUntil,
};
use sim::signal::{Change, Digital, Input, Outputs};
use sim::time::{Instant, SimDuration};

use super::toy::{
    self, Regs, STORES_TWO, access, at, every, flash, flip, general, input, low, memory, output,
    parts, plain, ps, word,
};

/// The memories: the source and the sink, a flash whose write stores a second word too, and the model's bytes; then the
/// registers of the two copiers, of the other master, of a switch, whose write moves its line into the first copier, and
/// of a bell, whose line wakes the model.
const SOURCE: u32 = 0x1000;
const SINK: u32 = 0x2000;
const FLASH: u32 = 0x3000;
const MAIL: u32 = 0x4000;
const COPIER: u32 = 0x5000;
const SECOND: u32 = 0x5100;
const OTHER: u32 = 0x5200;
const SWITCH: u32 = 0x5300;
const BELL: u32 = 0x5400;

/// A copier's registers: a write of the first starts it, a read answers whether it runs; the units moved; the stop.
const STATUS: u32 = 0;
const COUNT: u32 = 4;
const STOP: u32 = 8;

/// The mail's register beside its plain bytes: the delay after which its model wakes.
const ARM: u32 = 0;

/// Four units, each a word, one every 100 ps after the start at 1 000 ps; and the instant of the last look.
const UNITS: u32 = 4;
const UNIT: u64 = 100;
const START: u64 = 1_000;
const END: u64 = START + 14 * UNIT;

/// The instant of `unit`, from 1 on: the start plus as many units.
const fn unit_at(unit: u32) -> u64 {
    START + UNIT * unit as u64
}

/// Whether `len` bytes from `base` hold `addr`.
const fn within(addr: u32, base: u32, len: u32) -> bool {
    base <= addr && addr < base + len
}

/// A channel that copies four words: whether it runs, what its registers ask, its start, the units moved, whether its
/// transfer is lazy, so that its ranges stand, and whether its last unit's eager transfers are under way.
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
    moved: u32,
    from: u32,
    to: u32,
    lazy: bool,
    finishing: bool,
}

impl Copier {
    /// Whether a register asks for a start or a stop that its wake-up hasn't done: then nothing more moves.
    const fn is_asked(&self) -> bool {
        self.start || self.stop
    }

    /// The instant of its unit `unit`.
    const fn at(&self, unit: u32) -> u64 {
        self.started + UNIT * unit as u64
    }

    /// The addresses of the word that moves next.
    const fn next(&self) -> (u32, u32) {
        (self.from + 4 * self.moved, self.to + 4 * self.moved)
    }

    /// A write of the register at `offset`: the state alone, and the slot at the write's instant.
    fn write(
        &mut self,
        offset: u32,
        view: &mut View<'_>,
        at: Instant,
        transfers: &mut Transfers<1>,
    ) {
        if offset == STATUS || offset == STOP && self.on {
            self.moved += transfers.end(view, 0);
        }
        match offset {
            STATUS => self.start = true,
            STOP if self.on => self.stop = true,
            _ => return,
        }
        view.wake_at(Some(at));
    }

    /// A read of the register at `offset`, from the state alone and the units that the framework moved.
    fn read(&self, offset: u32, moved: u32) -> u32 {
        if offset == COUNT {
            self.moved + moved
        } else {
            u32::from(self.on)
        }
    }
}

/// The transfer of the first copier's second channel, eager: before the first channel's unit of an instant or after it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Own {
    at: u64,
    step: Step,
    place: Place,
    done: bool,
}

/// What the reaction of the first copier to a line does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reaction {
    Stop,
    Restart,
    Count,
}

/// The line that the model moves as it wakes: the one whose reaction is the cell's, or the one that starts the first
/// copier.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Woken {
    Calls,
    Begins,
}

/// What the first copier does in the wake-up of its last unit, before the unit: it moves a line of its own into itself,
/// or one that wakes the model at that instant, which moves its line into the copier.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Signal {
    Line,
    Model,
}

/// The transfer whose answer a copier waits for: its unit's read, its unit's write, or its second channel's.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Doing {
    Read,
    Write,
    Own,
}

/// What ran or was read, for the log.
#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    /// A register of a copier read, by its offset, and written.
    Read(usize, u32),
    Written(usize, u32),
    /// A copier's end, with its units.
    Ended(usize),
    /// The answer to the second channel's transfer, to the other master's, and to the core's or host code's access.
    Own,
    Other,
    Access,
    /// The reaction, with the count that it reads, and the model's wake-up.
    Reacted,
    Woke,
}

/// An entry of the log: the instant, what, and the value.
type Entry = (u64, What, u32);

/// The state of the chip.
#[derive(Clone, Debug, PartialEq)]
struct Toy {
    /// Whether the copiers' transfers are lazy where they can be, and whether their last units then are.
    lazy: bool,
    lazy_last: bool,
    /// Whether the first copier's ranges hold the switch too, which it has no need of.
    guards: bool,
    copiers: [Copier; 2],
    /// The copiers' transfers as the framework has them, but for the first copier's that guards the switch: a register
    /// isn't plain, so that copier chooses, sets its ranges, and moves its units by itself.
    transfers: [Transfers<1>; 2],
    own: Option<Own>,
    signal: Option<Signal>,
    other: Step,
    reaction: Reaction,
    woken: Woken,
    /// The copier's wake-up at hand: its instant, how far its channels are, and the transfer it waits for.
    now: Instant,
    phase: u8,
    doing: Doing,
    switch: Outputs<Digital, 1>,
    bell: Outputs<Digital, 1>,
    mail: Outputs<Digital, 2>,
    copier: Outputs<Digital, 3>,
    inputs: [Input<Digital>; 6],
    core: Input<Digital>,
    log: Vec<Entry>,
    /// The lazy transfers so far, in number.
    lazies: u32,
}

impl Toy {
    /// The units that copier `c` moved, and the framework for it.
    fn moved(&self, c: usize) -> u32 {
        self.copiers[c].moved + self.transfers[c].moved(0)
    }

    /// Adds an entry at `at` to the log.
    fn note(&mut self, at: Instant, what: What, value: u32) {
        self.log.push((at.as_ps(), what, value));
    }

    /// Whether the first copier's second channel conflicts with its first, which then runs eagerly: the two meet in a
    /// range that either writes; the second writes into the flash that the first reads, anywhere in it; or it reaches
    /// the copier's own registers, or the switch, whose reaction reaches them.
    fn conflicts(&self) -> bool {
        let Some(own) = self.own else { return false };
        let Copier { from, to, .. } = self.copiers[0];
        let (addr, value) = parts(own.step);
        let writes = value.is_some();
        let ranges = within(addr, to, 4 * UNITS) || writes && within(addr, from, 4 * UNITS);
        let whole_flash = writes && within(addr, FLASH, 32) && within(from, FLASH, 32);
        let itself = within(addr, COPIER, 16) || writes && within(addr, SWITCH, 4);
        ranges || whole_flash || itself
    }

    /// The ranges of the transfer of copier `c`: its output, its input, of which a flash counts whole, since its write
    /// callback may change any of its bytes, and the switch where the first one guards it.
    fn ranges(&self, c: usize) -> impl Iterator<Item = AddressRange> + use<> {
        let Copier { from, to, .. } = self.copiers[c];
        let read = if within(from, FLASH, 32) {
            input(FLASH, 8)
        } else {
            input(from, UNITS)
        };
        let switch = (self.guards && c == 0).then(|| output(SWITCH, 1));
        [output(to, UNITS), read].into_iter().chain(switch)
    }

    /// Whether the second copier's transfer runs lazily and a range of it shares a byte with one of the first's, which
    /// either writes.
    fn is_met_by_the_second(&self) -> bool {
        let meet = |a: AddressRange| {
            self.ranges(1)
                .any(|b| (a.read || b.read) && a.start < b.end && b.start < a.end)
        };
        self.copiers[1].lazy && self.ranges(0).any(meet)
    }

    /// The start of copier `c` at `now`: lazy where the framework says so, but where its second channel conflicts.
    fn start(&mut self, c: usize, view: &mut View<'_>, now: Instant) {
        let copier = &mut self.copiers[c];
        (copier.on, copier.started, copier.moved) = (true, now.as_ps(), 0);
        let Copier { from, to, .. } = *copier;
        let pace = every(copier.at(1), UNIT);
        let timed = self.lazy && !(c == 0 && self.conflicts());
        let guards = self.guards && c == 0;
        let lazy = if guards {
            let lazy = timed && !within(to, MAIL, 64) && !self.is_met_by_the_second();
            if lazy {
                self.ranges(c).for_each(|range| view.intercept(range));
            }
            lazy
        } else {
            // Where the last unit is eager, inside the ranges, the framework moves the others, by the transform.
            let units = if self.lazy_last { UNITS } else { UNITS - 1 };
            let plan = TransferPlan {
                inputs: &[toy::words(from, UNITS)],
                outputs: &[toy::words(to, UNITS)],
                units,
                pace: timed.then_some(pace),
                copies: self.lazy_last,
            };
            self.transfers[c].start(view, 0, &plan)
        };
        self.copiers[c].lazy = lazy;
        self.lazies += u32::from(lazy);
    }

    /// The lazy transfer of copier `c` is over: its ranges go.
    fn release(&mut self, c: usize, view: &mut View<'_>) {
        if self.copiers[c].lazy {
            if self.guards && c == 0 {
                self.ranges(c).for_each(|range| view.release(range));
            }
            self.copiers[c].moved += self.transfers[c].end(view, 0);
            (self.copiers[c].lazy, self.copiers[c].finishing) = (false, false);
        }
    }

    /// The wake-up of copier `c`: its requests, then its channels in their order.
    fn wake(&mut self, c: usize, view: &mut View<'_>, now: Instant) -> Option<Step> {
        (self.now, self.phase) = (now, 0);
        if self.copiers[c].is_asked() {
            self.release(c, view);
        }
        if core::mem::take(&mut self.copiers[c].stop) {
            self.copiers[c].on = false;
        }
        if core::mem::take(&mut self.copiers[c].start) {
            self.start(c, view, now);
        }
        self.next(c, view)
    }

    /// The answer to the last transfer of copier `c`: the next one.
    fn answer(
        &mut self,
        c: usize,
        view: &mut View<'_>,
        got: Result<u32, BusFault>,
    ) -> Option<Step> {
        let value = got.expect("a transfer inside the memories and the registers");
        match self.doing {
            Doing::Read => {
                self.doing = Doing::Write;
                let copier = Copier {
                    moved: self.moved(c),
                    ..self.copiers[c]
                };
                return Some(Step::Write(word(copier.next().1), value));
            }
            Doing::Write => {
                self.copiers[c].moved += 1;
                if self.moved(c) == UNITS {
                    self.end(c, view);
                }
            }
            Doing::Own => self.note(self.now, What::Own, value),
        }
        self.next(c, view)
    }

    /// The next transfer of copier `c` at its instant, in its channels' order: the second channel's where it goes first,
    /// the first channel's unit or its end, the second channel's; where none is left, the slot.
    fn next(&mut self, c: usize, view: &mut View<'_>) -> Option<Step> {
        while self.phase < 3 {
            self.phase += 1;
            let step = match self.phase {
                1 if c == 0 => self.second_channel(Place::Before),
                2 => self.unit(c, view),
                3 if c == 0 => self.second_channel(Place::After),
                _ => None,
            };
            if step.is_some() {
                return step;
            }
        }
        self.plan(c, view);
        None
    }

    /// The transfer of the second channel at this instant, where it has the place `place`.
    fn second_channel(&mut self, place: Place) -> Option<Step> {
        let now = self.now.as_ps();
        let own = self.own.as_mut()?;
        if own.done || own.at != now || own.place != place {
            return None;
        }
        (own.done, self.doing) = (true, Doing::Own);
        Some(own.step)
    }

    /// The first channel's part of this instant: an eager unit's read, as that of the last unit may be, or the end of a
    /// lazy transfer, which has the place of its last unit.
    fn unit(&mut self, c: usize, view: &mut View<'_>) -> Option<Step> {
        let copier = self.copiers[c];
        let next = if copier.lazy { UNITS } else { copier.moved + 1 };
        if !copier.on || copier.is_asked() || copier.at(next) != self.now.as_ps() {
            return None;
        }
        if copier.lazy && self.lazy_last {
            self.end(c, view);
            return None;
        }
        self.copiers[c].finishing = copier.lazy;
        let copier = Copier {
            moved: self.moved(c),
            ..copier
        };
        match self.signal {
            Some(Signal::Line) if c == 0 && next == UNITS => flip(&mut self.copier, NUDGE),
            Some(Signal::Model) if c == 0 && next == UNITS => flip(&mut self.copier, RING),
            _ => {}
        }
        self.doing = Doing::Read;
        Some(Step::Read(word(copier.next().0)))
    }

    /// The end of copier `c`: the line of the first goes to the core.
    fn end(&mut self, c: usize, view: &mut View<'_>) {
        self.release(c, view);
        self.copiers[c].on = false;
        self.note(self.now, What::Ended(c), self.copiers[c].moved);
        if c == 0 {
            self.copier.set(DONE, Digital::HIGH);
        }
    }

    /// The slot of copier `c`: its next eager unit, a lazy transfer's end, or its second channel's transfer; a request
    /// that a callback made at this instant keeps the slot that it set.
    fn plan(&self, c: usize, view: &mut View<'_>) {
        let copier = self.copiers[c];
        if copier.is_asked() {
            return;
        }
        let next = if copier.lazy { UNITS } else { copier.moved + 1 };
        let unit = copier.on.then(|| copier.at(next));
        let own = self.own.filter(|own| c == 0 && !own.done);
        view.wake_at(unit.into_iter().chain(own.map(|own| own.at)).min().map(ps));
    }

    /// Moves the units of copier `c` due at or before `through`; none of a transfer that a register asked to stop or to
    /// start anew. A last unit that is eager is the wake-up's, where the copier counts it as under way: a catch-up in
    /// the middle of that wake-up would move it a second time.
    fn catch_up(&mut self, c: usize, bytes: &mut Bytes<'_>, through: Instant) {
        if !(self.guards && c == 0) {
            let Copier { from, to, .. } = self.copiers[c];
            let transform = |_, units: core::ops::Range<u32>, bytes: &mut Bytes<'_>| {
                units.for_each(|k| toy::copy(bytes, (from + 4 * k, to + 4 * k)));
                Ok(())
            };
            return self.transfers[c].catch_up(bytes, through, transform);
        }
        let copier = &mut self.copiers[c];
        let units = if self.lazy_last || copier.finishing {
            UNITS
        } else {
            UNITS - 1
        };
        while copier.on
            && !copier.is_asked()
            && copier.moved < units
            && copier.at(copier.moved + 1) <= through.as_ps()
        {
            toy::copy(bytes, copier.next());
            copier.moved += 1;
        }
    }
}

/// A target with a model: its first word arms the model, and the rest are plain bytes.
struct Mail;

impl MemoryView for Mail {
    const SIZE: u32 = 64;
    const BACKED: u32 = 64;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: ARM,
        end: 4,
        read: false,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        view.wake_at(Some(at(&access) + SimDuration::from_ps(value.into())));
        Ok(())
    }
}

/// The registers of copier `C` at `base`.
const fn copier<const C: usize>(base: u32) -> Target<Toy> {
    Target {
        base,
        shape: Shape::of::<Regs<16>>(),
        read: |toy, _, access| {
            let value = toy.copiers[C].read(access.offset(), toy.transfers[C].moved(0));
            toy.note(at(&access), What::Read(C, access.offset()), value);
            Ok(value)
        },
        write: |toy, view, access, _| {
            toy.note(at(&access), What::Written(C, access.offset()), 0);
            toy.copiers[C].write(access.offset(), view, at(&access), &mut toy.transfers[C]);
            Ok(())
        },
    }
}

const TARGETS: &[Target<Toy>] = &[
    plain::<_, 0x100>(SOURCE),
    plain::<_, 0x100>(SINK),
    flash::<_, 32, STORES_TWO>(FLASH),
    Target {
        base: MAIL,
        shape: Shape::of::<Mail>(),
        read: |_, view, access| sim::memory::read(&mut Mail, view, access),
        write: |_, view, access, value| sim::memory::write(&mut Mail, view, access, value),
    },
    copier::<0>(COPIER),
    copier::<1>(SECOND),
    // A write wakes the other master that many picoseconds later.
    Target {
        base: OTHER,
        shape: Shape::of::<Regs<4>>(),
        read: |_, _, _| Ok(0),
        write: |_, view, access, value| {
            view.wake_at(Some(at(&access) + SimDuration::from_ps(value.into())));
            Ok(())
        },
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
        base: BELL,
        shape: Shape::of::<Regs<4>>(),
        read: |_, _, _| Ok(0),
        write: |toy, _, _, _| {
            flip(&mut toy.bell, 0);
            Ok(())
        },
    },
];

/// The first copier's reaction to a line.
fn react(toy: &mut Toy, view: &mut View<'_>, change: Change<Digital>) {
    let moved = toy.moved(0);
    match toy.reaction {
        Reaction::Stop => toy.copiers[0].write(STOP, view, change.at, &mut toy.transfers[0]),
        Reaction::Restart => toy.copiers[0].write(STATUS, view, change.at, &mut toy.transfers[0]),
        Reaction::Count => {}
    }
    let read = if toy.reaction == Reaction::Count {
        moved
    } else {
        0
    };
    toy.note(change.at, What::Reacted, read);
}

/// The model's lines into the first copier, the second of which starts it; the switch's; the bell's into the model,
/// which wakes there; the first copier's own into itself and into the model; and its line into the core.
struct Called;
struct Begun;
struct Switched;
struct Rung;
struct Nudged;
struct Ringing;
struct Done;

/// A line from `$from` to `$to`, the chip's output `$output` and its input `$input`, with a reaction.
macro_rules! line {
    ($name:ident: $from:ident to $to:ident, $output:ident, $input:literal, $reaction:expr) => {
        impl<C: Chip<State = Toy>> Consumer<C> for $name {
            type Value = Digital;
            const MODEL: Option<ModelId> = Some(ModelId::Target($to));
            const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.inputs[$input];
            const REACTION: fn(&mut Toy, &mut View<'_>, Change<Digital>) = $reaction;
        }
    };
}

line!(Called: MAIL to COPIER, called, 0, react);
line!(Begun: MAIL to COPIER, begin, 1, |toy, view, change| {
    toy.start(0, view, change.at);
    toy.plan(0, view);
});
line!(Switched: SWITCH to COPIER, switch, 2, react);
line!(Rung: BELL to MAIL, bell, 3, |_, view, change| view.wake_at(Some(change.at)));
line!(Nudged: COPIER to COPIER, nudge, 4, react);
line!(Ringing: COPIER to MAIL, ring, 5, |_, view, change| view.wake_at(Some(change.at)));

/// The lines of the outputs.
const CALLED: usize = 0;
const BEGIN: usize = 1;
const NUDGE: usize = 0;
const RING: usize = 1;
const DONE: usize = 2;

/// The model's outputs: a call of the copier, and its start.
struct FromMail;

impl<C: Chip<State = Toy>> Producer<C> for FromMail {
    type Outputs = Outputs<Digital, 2>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(MAIL));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.mail;
}

/// The first copier's outputs: its nudge of itself, its ring of the model, and its end, to the core.
struct Copier0;

impl<C: Chip<State = Toy>> Producer<C> for Copier0 {
    type Outputs = Outputs<Digital, 3>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(COPIER));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.copier;
}

/// The switch's output, its line.
struct Switch;

impl<C: Chip<State = Toy>> Producer<C> for Switch {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(SWITCH));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.switch;
}

/// The bell's output, its line.
struct Bell;

impl<C: Chip<State = Toy>> Producer<C> for Bell {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(BELL));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.bell;
}

impl<C: Chip<State = Toy>> Consumer<C> for Done {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.core;
}

/// The model's wake-up.
fn woken(toy: &mut Toy, _: &mut View<'_>, now: Instant) {
    match toy.woken {
        Woken::Calls => flip(&mut toy.mail, CALLED),
        Woken::Begins => flip(&mut toy.mail, BEGIN),
    }
    toy.note(now, What::Woke, 0);
}

/// The master of copier `C`, whose registers lie at `target`, and its interceptor.
const fn master<const C: usize>(target: u32) -> Master<Toy> {
    Master {
        target,
        wake: |toy, view, now| toy.wake(C, view, now),
        answer: |toy, view, _, got| toy.answer(C, view, got),
    }
}

const fn interceptor<const C: usize>(target: u32) -> Interceptor<Toy> {
    Interceptor {
        target,
        catch_up: |toy, bytes, through| toy.catch_up(C, bytes, through),
    }
}

/// The master of one transfer.
const ONE: Master<Toy> = Master {
    target: OTHER,
    wake: |toy, _, _| Some(toy.other),
    answer: |toy, _, now, got| {
        let value = got.expect("a transfer inside the memories and the registers");
        toy.note(now, What::Other, value);
        None
    },
};

/// The chip: the masters in one of four orders, the other master before the first copier or after it, the second copier
/// before it or after it.
struct Board<const ORDER: u8>;

impl<const ORDER: u8> Chip for Board<ORDER> {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = TARGETS;
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<FromMail, CALLED, Called>(),
        Connection::of::<FromMail, BEGIN, Begun>(),
        Connection::of::<Copier0, NUDGE, Nudged>(),
        Connection::of::<Copier0, RING, Ringing>(),
        Connection::of::<Copier0, DONE, Done>(),
        Connection::of::<Switch, 0, Switched>(),
        Connection::of::<Bell, 0, Rung>(),
    ];
    const MODELS: &'static [Model<Toy>] = &[Model::at(&[MAIL], woken)];
    const MASTERS: &'static [Master<Toy>] = match ORDER {
        0 => &[ONE, master::<0>(COPIER), master::<1>(SECOND)],
        1 => &[master::<0>(COPIER), ONE, master::<1>(SECOND)],
        2 => &[ONE, master::<1>(SECOND), master::<0>(COPIER)],
        _ => &[master::<1>(SECOND), master::<0>(COPIER), ONE],
    };
    const INTERCEPTORS: &'static [Interceptor<Toy>] =
        &[interceptor::<1>(SECOND), interceptor::<0>(COPIER)];
}

/// A place in an order: of a master in the list, or of a channel in its master's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Place {
    Before,
    After,
}

/// Who acts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Actor {
    /// Another master, listed before the copier or after it; one that the core starts at the instant.
    Other(Place),
    Started(Place),
    /// The copier's own second channel, before the first or after it.
    Own(Place),
    /// A model's wake-up; that of a model that the core arms at the instant.
    Model,
    Armed,
    /// The core by the bus's calls, on the general path; on the quick path; its instruction's second access, after one
    /// that set a slot 10 ps later or at the instant; and in a run that goes on after an access moved a slot.
    Core,
    Quick,
    Second,
    SecondDue,
    Later,
    /// Host code by the bus, by a view or the state, and by [`Bus::drive`].
    Host,
    HostView,
    HostDrive,
    /// Another master, whose slot an access moved to an instant that a run went on past, up to an access of the switch.
    Overdue(Place),
    /// Nobody: the copier's own wake-up does the act.
    Idle,
}

/// What it does, to the running copy of the first copier.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Touch {
    /// Plain bytes: the input's word of the unit at hand, and the output's.
    InputRead,
    InputWrite,
    OutputRead,
    OutputWrite,
    /// The copier's registers.
    Count,
    Status,
    Stop,
    Restart,
    /// An input in the flash: the word read, programmed, and changed by a write of the word half the flash away.
    FlashRead,
    FlashWrite,
    FlashBeside,
    /// A line whose reaction stops the copier, starts it anew, or reads its count.
    LineStop,
    LineRestart,
    LineCount,
}

use Touch::{
    Count, FlashBeside, FlashRead, FlashWrite, InputRead, InputWrite, LineCount, LineRestart,
    LineStop, OutputRead, OutputWrite, Restart, Status, Stop,
};

/// Why `actor` can't do `touch`; none where it has cells.
const fn impossible(actor: Actor, touch: Touch) -> Option<&'static str> {
    match (actor, touch) {
        (Actor::Model | Actor::Armed | Actor::HostDrive, LineStop | LineRestart | LineCount) => {
            None
        }
        (Actor::Model | Actor::Armed, _) => Some("a model makes no transfer"),
        (Actor::Quick, InputRead | InputWrite | OutputRead | OutputWrite | FlashRead) => {
            Some("the quick path reads and writes plain bytes as the core's other way does")
        }
        (Actor::HostView, Stop | Restart | FlashBeside | LineStop | LineRestart | LineCount) => {
            Some("a view and the state run no callback and no reaction")
        }
        (Actor::HostDrive, _) => Some("a drive sets outputs alone"),
        _ => None,
    }
}

/// What stands beside the first copier's transfer: nothing, or the second copier's, which starts at the same instant,
/// listed before the first or after it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Beside {
    Nothing,
    /// A lazy transfer elsewhere.
    Lazy(Place),
    /// One whose output lies in the mail, so that it is eager.
    Eager(Place),
    /// One that reads the first one's output, so that the later start of the two is eager.
    Chained(Place),
}

impl Beside {
    /// Whether the second copier is listed before the first.
    const fn is_first(self) -> bool {
        matches!(
            self,
            Self::Lazy(Place::Before) | Self::Eager(Place::Before) | Self::Chained(Place::Before)
        )
    }
}

const BESIDE: [Beside; 7] = [
    Beside::Nothing,
    Beside::Lazy(Place::Before),
    Beside::Lazy(Place::After),
    Beside::Eager(Place::Before),
    Beside::Eager(Place::After),
    Beside::Chained(Place::Before),
    Beside::Chained(Place::After),
];

/// The instants of the acts: the unit, 0 the start, and the picoseconds from it.
const WHEN: [(u32, i64); 11] = [
    (0, 1),
    (1, -1),
    (1, 0),
    (1, 1),
    (2, -1),
    (2, 0),
    (2, 1),
    (4, -1),
    (4, 0),
    (4, 1),
    (5, 0),
];

/// One act at one instant beside one other transfer.
#[derive(Clone, Copy, Debug)]
struct Cell {
    actor: Actor,
    touch: Touch,
    when: (u32, i64),
    beside: Beside,
    form: Form,
}

/// The form of the first copier's transfer.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Form {
    /// Its last unit is eager, inside its own ranges, which stand to its end.
    last: bool,
    /// What it does in the wake-up of that unit.
    signal: Option<Signal>,
    /// A line's reaction starts it, inside one long [`Bus::wake`].
    begun: bool,
    /// Its ranges hold the switch too.
    guards: bool,
}

impl Cell {
    /// The act's instant.
    const fn at(&self) -> u64 {
        unit_at(self.when.0).wrapping_add_signed(self.when.1)
    }

    /// The first copier's transfer: from the flash where the act is about it.
    const fn transfer(&self) -> (u32, u32) {
        match self.touch {
            FlashRead | FlashWrite | FlashBeside => (FLASH, SINK),
            _ => (SOURCE, SINK),
        }
    }

    /// The second copier's transfer.
    const fn second(&self) -> (u32, u32) {
        match self.beside {
            Beside::Eager(_) => (SOURCE + 0x40, MAIL + 32),
            Beside::Chained(_) => (SINK, SINK + 0x40),
            _ => (SOURCE + 0x40, SINK + 0x40),
        }
    }

    /// The act's transfer, at the word of the unit at hand, whose number and the value written are `unit`'s.
    fn step(&self) -> Step {
        let unit = self.when.0.clamp(1, UNITS);
        let word_of = |base: u32| word(base + 4 * (unit - 1));
        let written = 0xAAAA_0000 + unit;
        match self.touch {
            InputRead => Step::Read(word_of(SOURCE)),
            InputWrite => Step::Write(word_of(SOURCE), written),
            OutputRead => Step::Read(word_of(SINK)),
            OutputWrite => Step::Write(word_of(SINK), written),
            Count => Step::Read(word(COPIER + COUNT)),
            Status => Step::Read(word(COPIER + STATUS)),
            Stop => Step::Write(word(COPIER + STOP), 1),
            Restart => Step::Write(word(COPIER + STATUS), 1),
            FlashRead => Step::Read(word_of(FLASH)),
            FlashWrite => Step::Write(word_of(FLASH), written),
            FlashBeside => Step::Write(word_of(FLASH + 16), written),
            LineStop | LineRestart | LineCount => Step::Write(word(SWITCH), 1),
        }
    }

    /// The state in which the chip starts, its copiers lazy or not.
    fn state(&self, lazy: bool) -> Toy {
        let copier = |(from, to)| Copier {
            from,
            to,
            ..Copier::default()
        };
        let own = match self.actor {
            Actor::Own(place) => Some(Own {
                at: self.at(),
                step: self.step(),
                place,
                done: false,
            }),
            _ => None,
        };
        Toy {
            lazy,
            lazy_last: !self.form.last,
            guards: self.form.guards,
            copiers: [copier(self.transfer()), copier(self.second())],
            transfers: core::array::from_fn(|_| Transfers::default()),
            own,
            signal: self.form.signal,
            other: self.step(),
            reaction: match self.touch {
                LineStop => Reaction::Stop,
                LineRestart => Reaction::Restart,
                _ => Reaction::Count,
            },
            woken: if self.form.begun {
                Woken::Begins
            } else {
                Woken::Calls
            },
            now: ps(0),
            phase: 0,
            doing: Doing::Read,
            switch: Outputs::new([Digital::LOW]),
            bell: Outputs::new([Digital::LOW]),
            mail: Outputs::new([Digital::LOW; 2]),
            copier: Outputs::new([Digital::LOW; 3]),
            inputs: [low(), low(), low(), low(), low(), low()],
            core: low(),
            log: vec![],
            lazies: 0,
        }
    }

    /// Which copiers' transfers are lazy after the start, where they ask to be: the first in conflict with its second
    /// channel, one with its output in the mail, and the later one of two chained are not.
    fn are_lazy(&self, first_conflicts: bool) -> [bool; 2] {
        let first = !first_conflicts && self.beside != Beside::Chained(Place::Before);
        let second = match self.beside {
            Beside::Lazy(_) => true,
            Beside::Chained(_) => !first,
            Beside::Nothing | Beside::Eager(_) => false,
        };
        [first, second]
    }
}

/// What a run of a cell showed: the log, the words of the four memories at each look, and at the end the core's line and
/// the units that each copier moved.
#[derive(Debug, PartialEq)]
struct Played {
    log: Vec<Entry>,
    looks: Vec<[Vec<u32>; 4]>,
    end: (Digital, [u32; 2]),
}

/// The words of the four memories.
fn look<C: Chip>(bus: &Bus<C>) -> [Vec<u32>; 4] {
    [SOURCE, SINK, FLASH, MAIL].map(|base| memory(bus, base))
}

/// Runs the bus to `t` as a core's loop does: it wakes where a run ends, at the head, and nowhere else.
fn run<C: Chip>(bus: &mut Bus<C>, t: u64) {
    while let Some(head) = bus.head().filter(|head| head.as_ps() <= t) {
        bus.wake_each(head, WakeUntil::Due, |_| ());
    }
    bus.end_run_at(bus.head().unwrap_or(ps(2 * END)));
}

/// The chip of `cell`, its memories filled.
fn filled<C: Chip<State = Toy>>(cell: &Cell, lazy: bool) -> Bus<C> {
    let mut bus = Bus::<C>::new(cell.state(lazy));
    for (base, first) in [
        (SOURCE, 0x5000_0000),
        (SINK, 0xD000_0000),
        (FLASH, 0xF000_0000),
        (MAIL, 0x4000_0000),
    ] {
        toy::fill(&mut bus, base, |k| first + k);
    }
    bus.end_run_at(ps(2 * END));
    bus
}

/// A write of a register at `now`.
fn register<C: Chip>(bus: &mut Bus<C>, addr: u32, value: u32, now: u64) {
    bus.write(word(addr), value, || ps(now))
        .expect("a register");
}

/// The chip of `cell` just after the start at [`START`], the other master and the model armed for the act where they
/// make it.
fn started<C: Chip<State = Toy>>(cell: &Cell, lazy: bool) -> Bus<C> {
    let mut bus = filled::<C>(cell, lazy);
    let delay = u32::try_from(cell.at() - START).expect("a few units");
    let mut write = |addr: u32, value: u32| register(&mut bus, addr, value, START);
    match cell.actor {
        Actor::Other(_) => write(OTHER, delay),
        Actor::Model => write(MAIL + ARM, delay),
        _ => {}
    }
    // The one listed first starts first: the second one's write finds it due, and wakes it.
    match cell.beside {
        Beside::Nothing => write(COPIER, 1),
        beside if beside.is_first() => [SECOND, COPIER].into_iter().for_each(|to| write(to, 1)),
        _ => [COPIER, SECOND].into_iter().for_each(|to| write(to, 1)),
    }
    run(&mut bus, START);
    let state = bus.state();
    let expected = cell.are_lazy(state.conflicts()).map(|is| is && lazy);
    let copiers = state.copiers.map(|copier| copier.lazy);
    assert_eq!(copiers, expected, "which transfers are lazy");
    bus
}

/// The bus of a cell whose copier a line's reaction starts: the model's wake-up at [`START`] moves the line, and one
/// [`Bus::wake`] runs from before it to the end, the other master armed for the act.
fn begun<C: Chip<State = Toy>>(cell: &Cell, lazy: bool) -> Bus<C> {
    let mut bus = filled::<C>(cell, lazy);
    let delay = u32::try_from(cell.at() - START).expect("a few units") + 10;
    register(&mut bus, MAIL + ARM, 10, START - 10);
    if matches!(cell.actor, Actor::Other(_)) {
        register(&mut bus, OTHER, delay, START - 10);
    }
    bus.wake(ps(END));
    let state = bus.state();
    assert_eq!(state.lazies > 0, lazy && !state.conflicts());
    bus
}

/// Host code's touch of a cell at the bus's instant by a view or the state: what it reads.
fn by_view<C: Chip<State = Toy>>(bus: &mut Bus<C>, cell: &Cell) -> u32 {
    match cell.touch {
        Count => return bus.state_mut().moved(0),
        Status => return u32::from(bus.state().copiers[0].on),
        _ => {}
    }
    let (addr, value) = parts(cell.step());
    let bytes = bus.view_mut(addr).expect("a memory");
    let at = usize::try_from(addr & 0xFF).expect("an offset");
    if let Some(value) = value {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        return 0;
    }
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"))
}

/// Runs the bus to the act's instant. For [`Actor::Later`] an access half a unit before it moves the other master's slot
/// and the run goes on, as after an exception's frame, to where it would have ended; for [`Actor::Overdue`] the slot
/// lies up to 30 ps before the act.
fn reach<C: Chip>(bus: &mut Bus<C>, cell: &Cell) {
    let (before, delay) = match cell.actor {
        Actor::Later => ((cell.at() - UNIT / 2).max(START + 1), 300),
        Actor::Overdue(_) => ((cell.at() - 70).max(START), 40),
        _ => return run(bus, cell.at()),
    };
    run(bus, before);
    let end = bus.head();
    let delay = if cell.actor == Actor::Later {
        delay
    } else {
        delay.min(u32::try_from(cell.at() - before).expect("a part of a unit"))
    };
    register(bus, OTHER, delay, before);
    if end.is_some_and(|end| end.as_ps() <= cell.at()) {
        run(bus, cell.at());
    }
}

/// The value of an access that no target refuses.
fn accessed(answer: Result<u32, BusFault>) -> u32 {
    answer.expect("an access inside the memories and the registers")
}

/// The act of a cell whose actor isn't woken by the agenda alone.
fn act<C: Chip<State = Toy>>(bus: &mut Bus<C>, cell: &Cell) {
    let (now, step) = (ps(cell.at()), cell.step());
    match cell.actor {
        Actor::Started(_) | Actor::SecondDue => register(bus, OTHER, 0, cell.at()),
        Actor::Second => register(bus, OTHER, 10, cell.at()),
        Actor::Armed => register(bus, BELL, 1, cell.at()),
        _ => {}
    }
    let read = match cell.actor {
        Actor::Core | Actor::Second | Actor::SecondDue | Actor::Later => {
            accessed(access(bus, step, now, false))
        }
        Actor::Quick => accessed(access(bus, step, now, true)),
        Actor::Overdue(_) => accessed(access(bus, Step::Write(word(SWITCH), 1), now, true)),
        Actor::Host => {
            bus.wake(now);
            accessed(general(bus, step, now))
        }
        Actor::HostView => {
            bus.wake(now);
            by_view(bus, cell)
        }
        Actor::HostDrive => {
            bus.advance(now);
            bus.wake(now);
            bus.drive(|toy| flip(&mut toy.switch, 0));
            return;
        }
        _ => return,
    };
    bus.state_mut().note(now, What::Access, read);
}

/// Plays `cell` with the copiers lazy or eager, and looks at the memories at the end, or `often`: at each half unit
/// after the act too.
fn play<C: Chip<State = Toy>>(cell: &Cell, lazy: bool, often: bool) -> Played {
    let mut bus = if cell.form.begun {
        begun::<C>(cell, lazy)
    } else {
        let mut bus = started::<C>(cell, lazy);
        reach(&mut bus, cell);
        act(&mut bus, cell);
        bus
    };
    let mut looks = vec![];
    let mut t = if often && !cell.form.begun {
        cell.at()
    } else {
        END
    };
    while t < END {
        run(&mut bus, t);
        bus.wake(ps(t));
        looks.push(look(&bus));
        t += UNIT / 2;
    }
    run(&mut bus, END);
    bus.wake(ps(END));
    looks.push(look(&bus));
    let state = bus.state();
    Played {
        log: state.log.clone(),
        looks,
        end: (state.core.value(), [state.moved(0), state.moved(1)]),
    }
}

/// [`play`] on the chip whose masters have the order of `cell`.
fn play_cell(cell: &Cell, lazy: bool, often: bool) -> Played {
    let last = matches!(
        cell.actor,
        Actor::Other(Place::After) | Actor::Started(Place::After) | Actor::Overdue(Place::After)
    );
    let play = match (last, cell.beside.is_first()) {
        (false, false) => play::<Board<0>>,
        (true, false) => play::<Board<1>>,
        (false, true) => play::<Board<2>>,
        (true, true) => play::<Board<3>>,
    };
    play(cell, lazy, often)
}

/// The cells of `actor` and `touch` of the form `form`: each instant, beside each other transfer.
fn cells(actor: Actor, touch: Touch, form: Form) -> impl Iterator<Item = Cell> {
    let beside = move |when| {
        BESIDE.into_iter().map(move |beside| Cell {
            actor,
            touch,
            when,
            beside,
            form,
        })
    };
    WHEN.into_iter().flat_map(beside)
}

/// Every one of `cells` equals its eager run.
fn check_cells(cells: impl Iterator<Item = Cell>) {
    let differ: Vec<Cell> = cells
        .filter(|cell| {
            [false, true]
                .into_iter()
                .any(|often| play_cell(cell, true, often) != play_cell(cell, false, often))
        })
        .collect();
    let first = differ.first().map(|cell| {
        let [lazy, eager] = [true, false].map(|lazy| play_cell(cell, lazy, true));
        (cell, lazy, eager)
    });
    assert!(
        first.is_none(),
        "{} cells differ from the eager run, the first, lazy and eager: {first:#x?}",
        differ.len()
    );
}

/// The cells of `actor` and `touch`, whose last unit is lazy, and eager; or none, for a reason.
fn check(actor: Actor, touch: Touch) {
    if impossible(actor, touch).is_none() {
        for last in [false, true] {
            let form = Form {
                last,
                ..Form::default()
            };
            check_cells(cells(actor, touch, form));
        }
    }
}

sim_test_support::test_each!(check; const ACTORS: &[Actor] = [
    another_master_listed_before = crate::interceptors::cells::Actor::Other(crate::interceptors::cells::Place::Before),
    another_master_listed_after = crate::interceptors::cells::Actor::Other(crate::interceptors::cells::Place::After),
    a_master_the_core_starts_listed_before = crate::interceptors::cells::Actor::Started(crate::interceptors::cells::Place::Before),
    a_master_the_core_starts_listed_after = crate::interceptors::cells::Actor::Started(crate::interceptors::cells::Place::After),
    its_own_channel_first = crate::interceptors::cells::Actor::Own(crate::interceptors::cells::Place::Before),
    its_own_channel_last = crate::interceptors::cells::Actor::Own(crate::interceptors::cells::Place::After),
    a_model = crate::interceptors::cells::Actor::Model,
    a_model_the_core_arms = crate::interceptors::cells::Actor::Armed,
    the_core = crate::interceptors::cells::Actor::Core,
    the_core_on_the_quick_path = crate::interceptors::cells::Actor::Quick,
    a_second_access_after_a_later_slot = crate::interceptors::cells::Actor::Second,
    a_second_access_after_a_slot_there = crate::interceptors::cells::Actor::SecondDue,
    the_core_after_a_slot_moved = crate::interceptors::cells::Actor::Later,
    host_code_by_the_bus = crate::interceptors::cells::Actor::Host,
    host_code_by_a_view_or_the_state = crate::interceptors::cells::Actor::HostView,
    host_code_by_a_drive = crate::interceptors::cells::Actor::HostDrive,
]; [
    reads_the_input = crate::interceptors::cells::Touch::InputRead,
    writes_the_input = crate::interceptors::cells::Touch::InputWrite,
    reads_the_output = crate::interceptors::cells::Touch::OutputRead,
    writes_the_output = crate::interceptors::cells::Touch::OutputWrite,
    reads_the_count = crate::interceptors::cells::Touch::Count,
    reads_the_status = crate::interceptors::cells::Touch::Status,
    writes_the_stop = crate::interceptors::cells::Touch::Stop,
    writes_the_start = crate::interceptors::cells::Touch::Restart,
    reads_the_flash_input = crate::interceptors::cells::Touch::FlashRead,
    programs_the_flash_input = crate::interceptors::cells::Touch::FlashWrite,
    programs_a_word_beside_which_changes_it = crate::interceptors::cells::Touch::FlashBeside,
    moves_a_line_that_stops_it = crate::interceptors::cells::Touch::LineStop,
    moves_a_line_that_starts_it = crate::interceptors::cells::Touch::LineRestart,
    moves_a_line_that_reads_the_count = crate::interceptors::cells::Touch::LineCount,
]);

const TOUCHES: [Touch; 14] = [
    InputRead,
    InputWrite,
    OutputRead,
    OutputWrite,
    Count,
    Status,
    Stop,
    Restart,
    FlashRead,
    FlashWrite,
    FlashBeside,
    LineStop,
    LineRestart,
    LineCount,
];

/// The table is whole: 13 860 cells in each of the two forms, and 44 pairs of an actor and a touch that can't exist, for
/// four reasons.
#[test]
fn every_actor_and_touch_has_cells_or_a_reason() {
    let mut here = 0;
    let mut reasons = std::collections::BTreeMap::new();
    for &actor in ACTORS {
        for touch in TOUCHES {
            match impossible(actor, touch) {
                None => here += cells(actor, touch, Form::default()).count(),
                Some(reason) => *reasons.entry(reason).or_insert(0) += 1,
            }
        }
    }
    let reasons: Vec<i32> = reasons.into_values().collect();
    assert_eq!(here, 13_860);
    assert_eq!(reasons.iter().sum::<i32>(), 44);
    assert_eq!(reasons.len(), 4);
}

/// A line moved into the copier in the wake-up of its last unit, an eager transfer inside its own ranges: by the copier
/// itself, or by a model that it wakes there. The reaction, which stops the copier, starts it anew, or reads its count,
/// runs between the wake-up and the unit's read: nothing moves the unit there.
#[test]
fn a_line_into_the_copier_in_the_middle_of_its_last_unit() {
    for signal in [Signal::Line, Signal::Model] {
        for touch in [LineStop, LineRestart, LineCount] {
            // The core looks at the end alone, a unit after the last.
            let lines = BESIDE.into_iter().map(|beside| Cell {
                actor: Actor::Idle,
                touch,
                when: (4, 0),
                beside,
                form: Form {
                    last: true,
                    signal: Some(signal),
                    ..Form::default()
                },
            });
            check_cells(lines);
        }
    }
}

/// A transfer that a line's reaction starts in the model's wake-up, inside one long [`Bus::wake`]: each act of `actor`
/// after it, in the same wake-ups.
fn check_begun(actor: Actor) {
    let form = Form {
        begun: true,
        ..Form::default()
    };
    let alone = |cell: &Cell| cell.beside == Beside::Nothing;
    check_cells(
        TOUCHES
            .into_iter()
            .flat_map(|touch| cells(actor, touch, form))
            .filter(alone),
    );
}

mod a_transfer_that_a_reaction_starts {
    use super::{Actor, Place, check_begun};
    sim_test_support::test_each!(check_begun; [
        beside_a_master_listed_before = Actor::Other(Place::Before),
        beside_a_master_listed_after = Actor::Other(Place::After),
        beside_its_own_channel_first = Actor::Own(Place::Before),
        beside_its_own_channel_last = Actor::Own(Place::After),
    ]);
}

/// The tests of each place in [`check_overdue`].
const OVERDUE_PARTS: usize = 4;

/// A run that goes on after an access moved the other master's slot, to an access of the core, up to 30 ps after the
/// slot's instant, of a target with a connection, which lies in a range: the other master wakes first, at its instant,
/// and finds no unit moved after it.
///
/// The touches go in four parts, a test each, so that none comes near the watchdog's limit under coverage.
fn check_overdue(place: Place, part: usize) {
    let form = Form {
        guards: true,
        ..Form::default()
    };
    let lines = [LineStop, LineRestart, LineCount];
    let touches = TOUCHES.into_iter().filter(|touch| !lines.contains(touch));
    let touches = touches.skip(part).step_by(OVERDUE_PARTS);
    check_cells(touches.flat_map(|touch| cells(Actor::Overdue(place), touch, form)));
}

mod a_master_due_before_an_access_in_a_range {
    use super::{Place, check_overdue};
    fn listed_before(part: usize) {
        check_overdue(Place::Before, part);
    }
    fn listed_after(part: usize) {
        check_overdue(Place::After, part);
    }

    mod before {
        use super::listed_before;
        sim_test_support::test_each!(listed_before; [touches_1 = 0, touches_2 = 1, touches_3 = 2, touches_4 = 3]);
    }
    mod after {
        use super::listed_after;
        sim_test_support::test_each!(listed_after; [touches_1 = 0, touches_2 = 1, touches_3 = 2, touches_4 = 3]);
    }
}

/// The act of `actor` at `unit`, `off` picoseconds from its instant, with nothing beside it, lazily: the value that the
/// actor read, or that the reaction did, and the words where the first copier's output lies.
fn alone(actor: Actor, touch: Touch, when: (u32, i64)) -> (u32, [u32; 4]) {
    let cell = Cell {
        actor,
        touch,
        when,
        beside: Beside::Nothing,
        form: Form::default(),
    };
    let played = play_cell(&cell, true, false);
    // The last of them: a model's wake-up comes before the reaction to its line.
    let read = played
        .log
        .iter()
        .rev()
        .find_map(|&(_, what, value)| match what {
            What::Own | What::Other | What::Access | What::Reacted | What::Woke => Some(value),
            What::Read(..) | What::Written(..) | What::Ended(_) => None,
        });
    let output = &played.looks[0][1][..4];
    (
        read.expect("the act"),
        output.try_into().expect("four units"),
    )
}

/// The first words of the source, the sink, and the flash.
const S: u32 = 0x5000_0000;
const D: u32 = 0xD000_0000;
const F: u32 = 0xF000_0000;
/// What a write at unit 2 stores, and what the flash makes of it half its size away: rotated left by 9.
const W: u32 = 0xAAAA_0002;
const TURNED: u32 = 0x5400_0555;
/// The output of a copy that nothing touched, and of one stopped after its first unit and after its second.
const WHOLE: [u32; 4] = [S, S + 1, S + 2, S + 3];
const ONE_UNIT: [u32; 4] = [S, D + 1, D + 2, D + 3];
const TWO_UNITS: [u32; 4] = [S, S + 1, D + 2, D + 3];

/// Another master writes the input's second word at unit 2: listed before the copier, its write comes first and the unit
/// copies it; listed after, the unit has copied the old word; so has it 1 ps later, whatever the order.
#[test]
fn a_catch_up_goes_as_far_as_the_turn() {
    use Place::{After, Before};
    let new = [S, W, S + 2, S + 3];
    assert_eq!(alone(Actor::Other(Before), InputWrite, (2, 0)), (0, new));
    assert_eq!(alone(Actor::Other(After), InputWrite, (2, 0)), (0, WHOLE));
    assert_eq!(alone(Actor::Other(Before), InputWrite, (2, 1)), (0, WHOLE));
    assert_eq!(alone(Actor::Other(After), InputWrite, (2, -1)), (0, new));
}

/// An access comes after every wake-up of its instant, so a master that it starts there, though listed before the
/// copier, finds unit 2 moved: its write of the input comes too late, and its read of the count gives 2.
#[test]
fn an_access_marks_its_instant_complete() {
    let started = Actor::Started(Place::Before);
    assert_eq!(alone(started, InputWrite, (2, 0)), (0, WHOLE));
    assert_eq!(alone(started, Count, (2, 0)), (2, WHOLE));
}

/// The core programs the flash's sixth word, which changes the second one, the input of unit 2: at the unit's instant it
/// has moved, 1 ps before it hasn't.
#[test]
fn a_flash_s_write_callback_finds_the_units_moved() {
    let flash = [F, F + 1, F + 2, F + 3];
    assert_eq!(alone(Actor::Core, FlashBeside, (2, 0)), (0, flash));
    let turned = [F, TURNED, F + 2, F + 3];
    assert_eq!(alone(Actor::Core, FlashBeside, (2, -1)), (0, turned));
}

/// A line that stops the copier at unit 2: by the core's write, after the unit, on each path; by a model's wake-up,
/// before it, and 1 ps later after it.
#[test]
fn a_reaction_finds_the_units_moved() {
    for core in [Actor::Core, Actor::Quick, Actor::Later] {
        assert_eq!(alone(core, LineStop, (2, 0)), (0, TWO_UNITS), "{core:?}");
    }
    assert_eq!(alone(Actor::Model, LineStop, (2, 0)), (0, ONE_UNIT));
    assert_eq!(alone(Actor::Model, LineStop, (2, 1)), (0, TWO_UNITS));
    assert_eq!(alone(Actor::Model, LineCount, (2, 0)), (1, WHOLE));
}

/// The count at unit 2: 1 for a master listed before the copier, 2 for one listed after and for the core.
#[test]
fn a_register_answers_the_units_moved_by_the_turn() {
    let other = Actor::Other;
    assert_eq!(alone(other(Place::Before), Count, (2, 0)), (1, WHOLE));
    assert_eq!(alone(other(Place::After), Count, (2, 0)), (2, WHOLE));
    assert_eq!(alone(Actor::Core, Count, (2, 0)), (2, WHOLE));
    assert_eq!(alone(Actor::Core, Count, (2, -1)), (1, WHOLE));
    assert_eq!(alone(Actor::Core, Status, (4, -1)), (1, WHOLE));
    assert_eq!(alone(Actor::Core, Status, (4, 0)), (0, WHOLE));
}

/// A master that writes the stop at unit 2: listed before the copier, one unit has moved; listed after, two.
#[test]
fn a_stopped_transfer_moves_nothing_more() {
    let other = Actor::Other;
    assert_eq!(alone(other(Place::Before), Stop, (2, 0)), (0, ONE_UNIT));
    assert_eq!(alone(other(Place::After), Stop, (2, 0)), (0, TWO_UNITS));
}

/// Host code at unit 2: it reads the unit's word, 1 ps before the old one; and it changes the next unit's input by a
/// view.
#[test]
fn host_code_sees_every_unit_due() {
    for host in [Actor::Host, Actor::HostView] {
        assert_eq!(alone(host, OutputRead, (2, 0)), (S + 1, WHOLE), "{host:?}");
        assert_eq!(alone(host, OutputRead, (2, -1)), (D + 1, WHOLE), "{host:?}");
        assert_eq!(alone(host, InputWrite, (2, 0)), (0, WHOLE), "{host:?}");
    }
    assert_eq!(alone(Actor::HostDrive, LineStop, (2, 0)), (0, TWO_UNITS));
}

/// The copier's second channel at unit 2, before the first channel's unit and after it: a write of the input, one into
/// the flash input's target, and a read of the count. Each conflicts, so the first channel is eager and keeps the order.
#[test]
fn a_master_s_own_transfer_in_conflict_keeps_its_order() {
    let [first, last] = [Place::Before, Place::After].map(Actor::Own);
    assert_eq!(alone(first, InputWrite, (2, 0)), (0, [S, W, S + 2, S + 3]));
    assert_eq!(alone(last, InputWrite, (2, 0)), (0, WHOLE));
    let turned = [F, TURNED, F + 2, F + 3];
    assert_eq!(alone(first, FlashBeside, (2, 0)), (0, turned));
    assert_eq!(alone(first, Count, (2, 0)), (1, WHOLE));
    assert_eq!(alone(last, Count, (2, 0)), (2, WHOLE));
}

/// The words that the second copier wrote, beside the first copier's transfer.
fn second_s_output(beside: Beside) -> Vec<u32> {
    let cell = Cell {
        actor: Actor::Core,
        touch: InputRead,
        when: (5, 0),
        beside,
        form: Form::default(),
    };
    play_cell(&cell, true, false).looks[0][1][16..20].to_vec()
}

/// Two copiers at the same instants. The second reads the first one's output: listed after the first it copies the words
/// that just arrived, listed before it the old ones. One elsewhere copies its own.
#[test]
fn a_second_copier_keeps_its_place() {
    use Beside::{Chained, Lazy};
    assert_eq!(second_s_output(Chained(Place::After)), WHOLE);
    let old = [D, D + 1, D + 2, D + 3];
    assert_eq!(second_s_output(Chained(Place::Before)), old);
    let own = [S + 16, S + 17, S + 18, S + 19];
    assert_eq!(second_s_output(Lazy(Place::After)), own);
    assert_eq!(second_s_output(Lazy(Place::Before)), own);
}
