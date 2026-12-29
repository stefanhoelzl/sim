//! Prototype of feature 6a's note: everything that can act or look at a unit's own instant, by enumeration. A toy chip with
//! no core: a copier L of four units; another one, K; a master M of one transfer; a model X. Each cell is one act at one
//! instant, by name; it runs with L lazy and with L eager, and the two must agree in every value read, every instant at which
//! a function ran, every line, and every byte. `cells` runs all, `cells off` once without each fix, `cells list` names them.
use sim::memory::watch::{Lazy, OFF, Watch, fix};
use sim::memory::{Access, Bus, BusFault, CallbackRange, Chip, Connect, Connection, General, Master, MemoryView, Model, Shape, Step, Target, Transfer, View, WakeUntil, Width};
use sim::signal::{Change, Input, Level, Output};
use sim::time::{Instant, SimDuration};
use std::sync::atomic::Ordering::Relaxed;

const S: u32 = 0x1000;
const D: u32 = 0x2000;
const F: u32 = 0x3000;
const X: u32 = 0x4000;
const L: u32 = 0x5000;
const K: u32 = 0x5100;
const M: u32 = 0x5200;
const SW: u32 = 0x5300;
const UNIT: u64 = 100;
const N: u32 = 4;
const T0: u64 = 1_000;
const END: u64 = T0 + 14 * UNIT;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
struct Copier { on: bool, start: bool, stop: bool, t0: u64, moved: u32, src: u32, dst: u32, id: Option<u8> }
/// What an actor does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Op { Read(u32), Write(u32, u32) }
/// What a reaction on L does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum React { Stop, Restart, Count }
/// What the model does as it wakes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Woken { Drive, Read, Write }
/// The transfer of L's second channel, eager: `first` where it goes before channel 0 at an instant.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Own { at: u64, op: Op, first: bool, done: bool }
#[derive(Clone, Debug, PartialEq)]
struct T { lazy: bool, c: [Copier; 2], own: Option<Own>, m: Option<Op>, react: React, woken: Woken, at: u64, phase: u8, unit: Option<bool>, sw: Output<Level>, xo: Output<Level>, line: Output<Level>, i: [Input<Level>; 2], core: Input<Level>, log: Vec<(u64, u32, u32)> }

struct Ram;
impl MemoryView for Ram {
    const SIZE: u32 = 0x100;
    const BACKED: u32 = 0x100;
    const RANGES: &'static [CallbackRange] = &[];
    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> { Err(BusFault::new()) }
    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> { Err(BusFault::new()) }
}
/// A flash whose write stores the word and another one beside it.
struct Flash;
impl MemoryView for Flash {
    const SIZE: u32 = 32;
    const BACKED: u32 = 32;
    const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 32, read: false, write: true }];
    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> { Err(BusFault::new()) }
    fn write(&mut self, view: &mut View<'_>, _: usize, access: Access, value: u32) -> Result<(), BusFault> {
        view.store(access.offset(), Width::W32, value)?;
        view.store(access.offset() ^ 16, Width::W32, value.rotate_left(9))
    }
}
/// A target with a model: its first word arms it, its last one's callbacks sum its bytes and store one of them.
struct Mail;
impl MemoryView for Mail {
    const SIZE: u32 = 64;
    const BACKED: u32 = 64;
    const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 4, read: true, write: true }, CallbackRange { start: 60, end: 64, read: true, write: true }];
    fn read(&mut self, view: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> { Ok(sum(view)) }
    fn write(&mut self, view: &mut View<'_>, range: usize, access: Access, value: u32) -> Result<(), BusFault> {
        let at: Instant = access.instant().into();
        if range == 0 { view.wake_at(Some(at + SimDuration::from_ps(value.into()))); return Ok(()); }
        view.store(4 * (value & 7), Width::W32, value)
    }
}
struct Regs;
impl MemoryView for Regs {
    const SIZE: u32 = 16;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 16, read: true, write: true }];
    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> { Ok(0) }
    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> { Ok(()) }
}
fn sum(view: &View<'_>) -> u32 { (1..15).fold(0, |h: u32, k| h.rotate_left(5) ^ view.load(4 * k, Width::W32).expect("in")) }
fn word(addr: u32) -> Transfer { Transfer::new(addr, Width::W32).expect("aligned") }
fn step(op: Op) -> Step { match op { Op::Read(a) => Step::Read(word(a)), Op::Write(a, v) => Step::Write(word(a), v) } }
const fn within(a: u32, base: u32, len: u32) -> bool { a >= base && a < base + len }

impl Copier {
    const fn due(&self) -> u64 { self.t0 + UNIT * (self.moved as u64 + 1) }
    fn write(&mut self, offset: u32, view: &mut View<'_>, at: Instant) {
        match offset { 0 => self.start = true, 8 if self.on => self.stop = true, _ => return }
        view.wake_at(Some(at));
    }
    /// The count comes from the state alone: the units moved.
    const fn read(&self, offset: u32) -> u32 { if offset == 4 { self.moved } else { self.on as u32 } }
}
impl T {
    /// Whether channel 1 conflicts with channel 0, by the three rules.
    fn conflict(&self) -> bool {
        let (Some(own), c) = (self.own, &self.c[0]) else { return false };
        let (addr, writes) = match own.op { Op::Read(a) => (a, false), Op::Write(a, _) => (a, true) };
        let ranges = within(addr, c.dst, 4 * N) || writes && within(addr, c.src, 4 * N);
        let flash = writes && within(addr, F, 32) && within(c.src, F, 32);
        let itself = within(addr, L, 16) || writes && within(addr, SW, 16);
        fix(12) && ranges || fix(13) && flash || fix(14) && itself
    }
    fn next<const C: usize>(&mut self, view: &mut View<'_>) -> Option<Step> {
        while self.phase < 3 {
            self.phase += 1;
            let c = &self.c[C];
            if self.phase == 2 {
                // The end of a lazy transfer has its last unit's place in the channels' order.
                if !c.stop && !c.start && let Some(id) = c.id && c.t0 + UNIT * u64::from(N) == self.at { view.release(id); self.c[C].id = None; self.finish::<C>(); continue; }
                if c.on && !c.stop && !c.start && c.id.is_none() && c.due() == self.at { self.unit = Some(true); return Some(Step::Read(word(c.src + 4 * c.moved))); }
            } else if C == 0 && let Some(own) = &mut self.own && !own.done && own.at == self.at && own.first == (self.phase == 1) {
                (own.done, self.unit) = (true, None);
                return Some(step(own.op));
            }
        }
        None
    }
    fn plan<const C: usize>(&self, view: &mut View<'_>) {
        let c = &self.c[C];
        if c.stop || c.start { return; }
        let unit = c.on.then(|| if c.id.is_some() { c.t0 + UNIT * u64::from(N) } else { c.due() });
        let own = self.own.filter(|own| C == 0 && !own.done).map(|own| own.at);
        view.wake_at(unit.into_iter().chain(own).min().map(Instant::from_ps));
    }
    fn finish<const C: usize>(&mut self) {
        self.c[C].on = false;
        self.log.push((self.at, 0xE0 + C as u32, self.c[C].moved));
        if C == 0 { self.line.set(Level::High); }
    }
    fn wake<const C: usize>(&mut self, view: &mut View<'_>, at: Instant) -> Option<Step> {
        (self.at, self.phase, self.unit) = (at.as_ps(), 0, None);
        let conflict = C == 0 && self.conflict();
        let c = &mut self.c[C];
        if (c.stop || c.start) && let Some(id) = c.id.take() { view.release(id); }
        if c.stop { (c.stop, c.on) = (false, false); }
        if c.start {
            (c.start, c.on, c.t0, c.moved) = (false, true, self.at, 0);
            let range = |a: u32| u64::from(a)..u64::from(a + 4 * N);
            if self.lazy && !conflict { c.id = view.watch(range(c.dst), &[range(c.src)]); }
        }
        let step = self.next::<C>(view);
        if step.is_none() { self.plan::<C>(view); }
        step
    }
    fn answer<const C: usize>(&mut self, view: &mut View<'_>, got: Result<u32, BusFault>) -> Option<Step> {
        let value = got.expect("in memory");
        let step = match self.unit {
            Some(true) => { self.unit = Some(false); let c = &self.c[C]; return Some(Step::Write(word(c.dst + 4 * c.moved), value)); }
            Some(false) => { self.c[C].moved += 1; if self.c[C].moved == N { self.finish::<C>(); } self.next::<C>(view) }
            None => { self.log.push((self.at, 0xB0, value)); self.next::<C>(view) }
        };
        if step.is_none() { self.plan::<C>(view); }
        step
    }
}
fn mover<const C: usize>(t: &mut T, region: &mut [u8], watches: &[Watch], at: Instant) {
    let c = &mut t.c[C];
    if !c.on || fix(15) && (c.stop || c.start) { return; }
    let done = u32::try_from((at.as_ps().saturating_sub(c.t0) / UNIT).min(u64::from(N))).expect("few");
    let place = |a: u32| watches.iter().find(|w| a.wrapping_sub(w.base) < w.len).map(|w| (w.at + a - w.base) as usize);
    while c.moved < done {
        if let (Some(from), Some(to)) = (place(c.src + 4 * c.moved), place(c.dst + 4 * c.moved)) { region.copy_within(from..from + 4, to); }
        c.moved += 1;
    }
}
const fn bytes<V: MemoryView>(base: u32, new: fn() -> V) -> Target<T> {
    let _ = new;
    Target { base, shape: Shape::of::<V>(), read: |_, _, _| Err(BusFault::new()), write: |_, _, _, _| Err(BusFault::new()) }
}
const fn copier<const C: usize>(base: u32) -> Target<T> {
    Target { base, shape: Shape::of::<Regs>(), read: |t, _, access| { let v = t.c[C].read(access.offset()); t.log.push((at(&access), 0xA0 + access.offset(), v)); Ok(v) }, write: |t, view, access, _| {
        t.log.push((at(&access), 0xA1 + access.offset(), 0));
        t.c[C].write(access.offset(), view, access.instant().into());
        Ok(())
    } }
}
fn at(access: &Access) -> u64 { let at: Instant = access.instant().into(); at.as_ps() }
fn flip(o: &mut Output<Level>) { let next = if o.value() == Level::High { Level::Low } else { Level::High }; o.set(next); }
const TARGETS: &[Target<T>] = &[
    Target { read: |_, v, a| sim::memory::read(&mut Ram, v, a), write: |_, v, a, x| sim::memory::write(&mut Ram, v, a, x), ..bytes(S, || Ram) },
    Target { read: |_, v, a| sim::memory::read(&mut Ram, v, a), write: |_, v, a, x| sim::memory::write(&mut Ram, v, a, x), ..bytes(D, || Ram) },
    Target { read: |_, v, a| sim::memory::read(&mut Flash, v, a), write: |_, v, a, x| sim::memory::write(&mut Flash, v, a, x), ..bytes(F, || Flash) },
    Target { read: |_, v, a| sim::memory::read(&mut Mail, v, a), write: |_, v, a, x| sim::memory::write(&mut Mail, v, a, x), ..bytes(X, || Mail) },
    copier::<0>(L),
    copier::<1>(K),
    Target { base: M, shape: Shape::of::<Regs>(), read: |_, _, _| Ok(0), write: |_, view, access, v| { let at: Instant = access.instant().into(); view.wake_at(Some(at + SimDuration::from_ps(v.into()))); Ok(()) } },
    Target { base: SW, shape: Shape::of::<Regs>(), read: |_, _, _| Ok(0), write: |t, _, _, _| { flip(&mut t.sw); Ok(()) } },
];
fn react(t: &mut T, view: &mut View<'_>, change: Change<Level>) {
    t.log.push((change.at.as_ps(), 0xC0, if t.react == React::Count { t.c[0].moved } else { 0 }));
    match t.react { React::Stop => t.c[0].write(8, view, change.at), React::Restart => t.c[0].write(0, view, change.at), React::Count => {} }
}
struct FromModel;
struct FromSwitch;
struct Line;
impl<C: Chip<State = T>> Connect<C> for FromModel {
    type Value = Level;
    const FROM: Option<u32> = Some(X);
    const TO: Option<u32> = Some(L);
    const OUTPUT: fn(&T) -> &Output<Level> = |t| &t.xo;
    const INPUT: fn(&mut T) -> &mut Input<Level> = |t| &mut t.i[0];
    const REACTION: fn(&mut T, &mut View<'_>, Change<Level>) = react;
}
impl<C: Chip<State = T>> Connect<C> for FromSwitch {
    type Value = Level;
    const FROM: Option<u32> = Some(SW);
    const TO: Option<u32> = Some(L);
    const OUTPUT: fn(&T) -> &Output<Level> = |t| &t.sw;
    const INPUT: fn(&mut T) -> &mut Input<Level> = |t| &mut t.i[1];
    const REACTION: fn(&mut T, &mut View<'_>, Change<Level>) = react;
}
impl<C: Chip<State = T>> Connect<C> for Line {
    type Value = Level;
    const FROM: Option<u32> = Some(L);
    const TO: Option<u32> = None;
    const OUTPUT: fn(&T) -> &Output<Level> = |t| &t.line;
    const INPUT: fn(&mut T) -> &mut Input<Level> = |t| &mut t.core;
}
const ML: Master<T> = Master { target: L, wake: |t, v, at| t.wake::<0>(v, at), answer: |t, v, _, got| t.answer::<0>(v, got) };
const MK: Master<T> = Master { target: K, wake: |t, v, at| t.wake::<1>(v, at), answer: |t, v, _, got| t.answer::<1>(v, got) };
const MM: Master<T> = Master { target: M, wake: |t, _, _| t.m.map(step), answer: |t, _, at, got| { t.log.push((at.as_ps(), 0xD0, got.expect("in memory"))); None } };
const LL: Lazy<T> = Lazy { master: L, mover: mover::<0>, eager: |_, _, _| () };
const LK: Lazy<T> = Lazy { master: K, mover: mover::<1>, eager: |_, _, _| () };
/// M before L or after, K before L or after, and K listed as lazy or not.
struct Board<const O: u8, const BOTH: bool>;
impl<const O: u8, const BOTH: bool> Chip for Board<O, BOTH> {
    type State = T;
    const TARGETS: &'static [Target<T>] = TARGETS;
    const MODELS: &'static [Model<T>] = &[Model { target: X, wake: |t, view, at| match t.woken {
        Woken::Drive => { t.log.push((at.as_ps(), 0xF0, 0)); flip(&mut t.xo); }
        Woken::Read => { let v = sum(view); t.log.push((at.as_ps(), 0xF1, v)); }
        Woken::Write => { t.log.push((at.as_ps(), 0xF2, 0)); for k in 1..=N { view.store(4 * k, Width::W32, 0x0F0F_0000 + k).expect("in"); } }
    } }];
    const MASTERS: &'static [Master<T>] = match O { 0 => &[MM, ML, MK], 1 => &[ML, MM, MK], 2 => &[MM, MK, ML], _ => &[MK, ML, MM] };
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<FromModel>(), Connection::of::<Line>(), Connection::of::<FromSwitch>()];
    const LAZY: &'static [Lazy<T>] = if BOTH { &[LK, LL] } else { &[LL] };
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Actor { Other, Started, Own, Model, ModelStarted, Core, CoreQuick, Second, SecondDue, Later, Host, HostView, HostDrive }
/// What stands beside L's transfer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Beside { Nothing, Lazy, Refused, Chained, Unlisted }
#[derive(Clone, Copy, Debug, PartialEq)]
enum Touch { InputRead, InputWrite, OutputRead, OutputWrite, Count, Status, Stop, Restart, FlashRead, FlashWrite, FlashBeside, LineStop, LineRestart, LineCount, MailBytesRead, MailBytesWrite, MailRead, MailWrite }
use Touch::*;
const TOUCHES: [Touch; 18] = [InputRead, InputWrite, OutputRead, OutputWrite, Count, Status, Stop, Restart, FlashRead, FlashWrite, FlashBeside, LineStop, LineRestart, LineCount, MailBytesRead, MailBytesWrite, MailRead, MailWrite];
impl Touch {
    const fn name(self) -> &'static str {
        match self {
            InputRead => "reads the input", InputWrite => "writes the input", OutputRead => "reads the output", OutputWrite => "writes the output",
            Count => "reads the count", Status => "reads the status", Stop => "writes the stop", Restart => "writes the start",
            FlashRead => "reads the flash input", FlashWrite => "programs the flash input's word", FlashBeside => "programs a word beside, which changes the flash input",
            LineStop => "moves a line whose reaction stops it", LineRestart => "moves a line whose reaction starts it", LineCount => "moves a line whose reaction reads the count",
            MailBytesRead => "reads the output in the model's target", MailBytesWrite => "writes the output in the model's target",
            MailRead => "runs a read callback that sums the output", MailWrite => "runs a write callback that changes the output",
        }
    }
    /// Why the actor can't do it; `None` where the cell exists.
    const fn impossible(self, actor: Actor) -> Option<&'static str> {
        match (actor, self) {
            (Actor::Model | Actor::ModelStarted, LineStop | LineRestart | LineCount | MailBytesRead | MailBytesWrite) => None,
            (Actor::Model | Actor::ModelStarted, _) => Some("a model makes no transfer, and its view holds its own target's bytes alone"),
            (Actor::CoreQuick, InputRead | InputWrite | OutputRead | OutputWrite | FlashRead | MailBytesRead | MailBytesWrite) => Some("on the quick path plain bytes are the plain read's and write's, as the core's other cell"),
            (Actor::HostView, InputRead | InputWrite | OutputRead | OutputWrite | FlashRead | FlashWrite | MailBytesRead | MailBytesWrite | Count | Status) => None,
            (Actor::HostView, _) => Some("host code runs no callback and no reaction by a view or the state"),
            (Actor::HostDrive, LineStop | LineRestart | LineCount) => None,
            (Actor::HostDrive, _) => Some("`Bus::drive` sets outputs alone"),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug)]
struct Cell { actor: Actor, before: bool, touch: Touch, unit: u32, off: i64, beside: Beside, k_first: bool }
impl Cell {
    fn at(&self) -> u64 { (T0 + UNIT * u64::from(self.unit)).wrapping_add_signed(self.off) }
    fn name(&self) -> String {
        let actor = match (self.actor, self.before) {
            (Actor::Other, true) => "another master listed before", (Actor::Other, false) => "another master listed after",
            (Actor::Started, true) => "a master that the core starts there, listed before,", (Actor::Started, false) => "a master that the core starts there, listed after,",
            (Actor::Own, true) => "its own channel, first", (Actor::Own, false) => "its own channel, last",
            (Actor::Model, _) => "a model's wake-up", (Actor::ModelStarted, _) => "a model that the core arms there",
            (Actor::Second, _) => "the core's second access, after one that sets a slot later,", (Actor::SecondDue, _) => "the core's second access, after one that sets a slot there,", (Actor::Later, _) => "the core, in a run that goes on after a slot moved,", (Actor::Core, _) => "the core", (Actor::CoreQuick, _) => "the core on the quick path",
            (Actor::Host, _) => "host code by the bus", (Actor::HostView, _) => "host code by a view or the state", (Actor::HostDrive, _) => "host code by drive",
        };
        let when = match (self.unit, self.off) { (0, _) => "just after the start".into(), (5, _) => "a unit after the last".into(), (u, 0) => format!("at unit {u}"), (u, o) => format!("{o:+} ps of unit {u}") };
        let beside = match self.beside { Beside::Nothing => "alone", Beside::Lazy => "beside another lazy master's", Beside::Refused => "beside a refused one", Beside::Chained => "beside one that reads its output", Beside::Unlisted => "beside an unlisted master's" };
        let k = match (self.beside, self.k_first) { (Beside::Nothing, _) => "", (_, true) => ", listed before", (_, false) => ", listed after" };
        format!("{actor} {}, {when}, {beside}{k}", self.touch.name())
    }
    fn op(&self) -> Op {
        let k = 4 * (self.unit.clamp(1, N) - 1);
        match self.touch {
            InputRead => Op::Read(S + k), InputWrite => Op::Write(S + k, 0xAAAA_0001), OutputRead => Op::Read(D + k), OutputWrite => Op::Write(D + k, 0xAAAA_0002),
            Count => Op::Read(L + 4), Status => Op::Read(L), Stop => Op::Write(L + 8, 1), Restart => Op::Write(L, 1),
            FlashRead => Op::Read(F + k), FlashWrite => Op::Write(F + k, 0xAAAA_0003), FlashBeside => Op::Write(F + (k ^ 16), 0xAAAA_0004),
            LineStop | LineRestart | LineCount => Op::Write(SW, 1),
            MailBytesRead => Op::Read(X + 4 + k), MailBytesWrite => Op::Write(X + 4 + k, 0xAAAA_0005), MailRead => Op::Read(X + 60), MailWrite => Op::Write(X + 60, self.unit.clamp(1, N)),
        }
    }
}
fn all() -> (Vec<Cell>, Vec<(Actor, Touch, &'static str)>) {
    let (mut cells, mut none) = (vec![], vec![]);
    for actor in [Actor::Other, Actor::Started, Actor::Own, Actor::Model, Actor::ModelStarted, Actor::Core, Actor::CoreQuick, Actor::Second, Actor::SecondDue, Actor::Later, Actor::Host, Actor::HostView, Actor::HostDrive] { for touch in TOUCHES {
        if let Some(why) = touch.impossible(actor) { none.push((actor, touch, why)); continue; }
        for &before in if matches!(actor, Actor::Other | Actor::Started | Actor::Own) { &[true, false][..] } else { &[false] } {
            for (unit, off) in [(0, 1), (1, -1), (1, 0), (1, 1), (2, -1), (2, 0), (2, 1), (4, -1), (4, 0), (4, 1), (5, 0)] {
                for beside in [Beside::Nothing, Beside::Lazy, Beside::Refused, Beside::Chained, Beside::Unlisted] {
                    for &k_first in if beside == Beside::Nothing { &[false][..] } else { &[true, false] } { cells.push(Cell { actor, before, touch, unit, off, beside, k_first }); }
                }
            }
        }
    } }
    (cells, none)
}
type Seen = (Vec<(u64, u32, u32)>, Vec<Vec<u8>>);
fn memory<C: Chip<State = T>>(bus: &Bus<C>) -> Vec<Vec<u8>> { [S, D, F, X].iter().map(|&a| bus.view(a).expect("a memory").to_vec()).collect() }
/// The bus runs to `t` as a core's loop does: it wakes where a run ends, at the head, and nowhere else.
fn run<C: Chip<State = T>>(bus: &mut Bus<C>, t: u64) {
    while let Some(head) = bus.head().filter(|head| head.as_ps() <= t) { bus.wake_each(head, WakeUntil::Due, |_| ()); }
    bus.end_run_at(bus.head().unwrap_or(Instant::from_ps(END * 2)));
}
fn play<const O: u8, const BOTH: bool>(cell: &Cell, lazy: bool, looked: bool) -> Seen {
    let low = || Input::new(Level::Low);
    let (t, op) = (cell.at(), cell.op());
    let src = if matches!(cell.touch, FlashRead | FlashWrite | FlashBeside) { F } else { S };
    let dst = if matches!(cell.touch, MailBytesRead | MailBytesWrite | MailRead | MailWrite) { X + 4 } else { D };
    let (ksrc, kdst) = match cell.beside { Beside::Refused => (S + 0x40, X + 32), Beside::Chained => (dst, D + 0x40), _ => (S + 0x40, D + 0x40) };
    let react = match cell.touch { LineStop => React::Stop, LineRestart => React::Restart, _ => React::Count };
    let woken = match cell.touch { MailBytesRead => Woken::Read, MailBytesWrite => Woken::Write, _ => Woken::Drive };
    let state = T {
        lazy, c: [Copier { src, dst, ..Copier::default() }, Copier { src: ksrc, dst: kdst, ..Copier::default() }],
        own: (cell.actor == Actor::Own).then_some(Own { at: t, op, first: cell.before, done: false }), m: matches!(cell.actor, Actor::Other | Actor::Started).then_some(op), react, woken, at: 0, phase: 0, unit: None,
        sw: Output::new(Level::Low), xo: Output::new(Level::Low), line: Output::new(Level::Low), i: [low(), low()], core: low(), log: vec![],
    };
    let mut bus = Bus::<Board<O, BOTH>>::new(state);
    for (i, base) in [S, D, F, X].into_iter().enumerate() { for (k, b) in bus.view_mut(base).expect("a memory").iter_mut().enumerate() { *b = (k * 7 + i * 31 + 1) as u8; } }
    let at0 = Instant::from_ps(T0);
    bus.end_run_at(Instant::from_ps(END * 2));
    let mut arm = |addr: u32, v: u32| { bus.write(word(addr), v, || at0).expect("in"); };
    let delay = u32::try_from(t - T0).expect("few");
    match cell.actor { Actor::Other => arm(M, delay), Actor::Model => arm(X, delay), _ => {} }
    if cell.beside != Beside::Nothing { arm(K, 1); }
    arm(L, 1);
    run(&mut bus, T0);
    if cell.actor == Actor::Later {
        // An access half a unit before moves M's slot, and the run goes on, as after an exception's frame.
        let before = t.saturating_sub(UNIT / 2).max(T0 + 1);
        run(&mut bus, before);
        // Its old end stands: where that comes first, the run has ended.
        let end = bus.head();
        bus.write(word(M), 3 * UNIT as u32, || Instant::from_ps(before)).expect("in");
        if end.is_some_and(|end| end.as_ps() <= t) { run(&mut bus, t); }
    } else {
        run(&mut bus, t);
    }
    let now = Instant::from_ps(t);
    let (addr, value) = match op { Op::Read(a) => (a, None), Op::Write(a, v) => (a, Some(v)) };
    let mut saw = None;
    match cell.actor {
        Actor::Other | Actor::Own | Actor::Model => {}
        Actor::Started => { bus.write(word(M), 0, || now).expect("in"); }
        Actor::ModelStarted => { bus.write(word(X), 0, || now).expect("in"); }
        Actor::Core | Actor::CoreQuick | Actor::Second | Actor::SecondDue | Actor::Later => {
            if cell.actor == Actor::Second { bus.write(word(M), 10, || now).expect("in"); }
            if cell.actor == Actor::SecondDue { bus.write(word(M), 0, || now).expect("in"); }
            bus.meet(addr, Width::W32, value.is_some(), now);
            let quick = cell.actor == Actor::CoreQuick;
            saw = Some(match value {
                Some(v) => match if quick { bus.write_quick(word(addr), v, || now) } else { Err(General::Whole) } {
                    Ok(done) => done.map(|_| 0),
                    Err(General::Whole) => bus.write(word(addr), v, || now).map(|_| 0),
                    Err(General::Delivery(left)) => bus.deliver_quick((addr, Width::W32, left), || now).map(|_| 0),
                },
                None => match if quick { bus.read_quick(word(addr), || now) } else { Err(General::Whole) } {
                    Ok(done) => done.map(|(v, _)| v),
                    Err(General::Whole) => bus.read(word(addr), || now).map(|(v, _)| v),
                    Err(General::Delivery(left)) => bus.deliver_quick((addr, Width::W32, left), || now).map(|(v, _)| v),
                },
            }.expect("in"));
        }
        Actor::Host => {
            bus.wake(now);
            saw = Some(match value { Some(v) => bus.write(word(addr), v, || now).map(|_| 0), None => bus.read(word(addr), || now).map(|(v, _)| v) }.expect("in"));
        }
        Actor::HostView => {
            bus.wake(now);
            let k = (addr & 0xFF) as usize;
            saw = Some(match (cell.touch, value) {
                (Count, _) => bus.state_mut().c[0].moved,
                (Status, _) => u32::from(bus.state().c[0].on),
                (_, Some(v)) => { bus.view_mut(addr).expect("a memory")[k..k + 4].copy_from_slice(&v.to_le_bytes()); 0 }
                (_, None) => bus.view(addr).expect("a memory")[k..k + 4].iter().fold(0, |h, &b| h << 8 | u32::from(b)),
            });
        }
        Actor::HostDrive => { bus.advance(now); bus.wake(now); bus.drive(|t| flip(&mut t.sw)); }
    }
    if let Some(saw) = saw { bus.state_mut().log.push((t, 1, saw)); }
    let mut seen = vec![];
    if looked {
        let mut p = t;
        while p < END { run(&mut bus, p); bus.wake(Instant::from_ps(p)); seen.extend(memory(&bus)); p += UNIT / 2; }
    }
    run(&mut bus, END);
    bus.wake(Instant::from_ps(END));
    seen.extend(memory(&bus));
    seen.push(vec![u8::from(bus.state().core.value() == Level::High), bus.state().c[0].moved as u8, bus.state().c[1].moved as u8]);
    (bus.state().log.clone(), seen)
}
/// Whether the lazy run differs from the eager one, looked at after the act at each half unit, or at the end alone.
fn differs(cell: &Cell) -> bool {
    let both = cell.beside != Beside::Unlisted;
    let play = |lazy, looked| match (cell.before || !matches!(cell.actor, Actor::Other | Actor::Started), cell.k_first, both) {
        (true, false, true) => play::<0, true>(cell, lazy, looked), (false, false, true) => play::<1, true>(cell, lazy, looked), (true, true, true) => play::<2, true>(cell, lazy, looked), (false, true, true) => play::<3, true>(cell, lazy, looked),
        (true, false, false) => play::<0, false>(cell, lazy, looked), (false, false, false) => play::<1, false>(cell, lazy, looked), (true, true, false) => play::<2, false>(cell, lazy, looked), (false, true, false) => play::<3, false>(cell, lazy, looked),
    };
    [false, true].into_iter().any(|looked| play(false, looked) != play(true, looked))
}
const FIXES: [(u32, &str); 21] = [
    (0, "an access marks its instant complete"), (20, "  before a flash's write callback"), (23, "  before a delivery"), (24, "  where it ends the run"), (25, "  on the general path"),
    (27, "each wake-up marks its slot"), (1, "a catch-up goes by the turn, not always through the instant"),
    (2, "the catch-up before the master's own wake-up"), (7, "the catch-up before a master's transfer"),
    (3, "the watch over the master's own registers"), 
    (6, "the catch-up before a delivery's reactions"), (8, "the catch-up before a flash's write callback, run by the core or host code"), (10, "`Bus::wake` catches up"),
    (9, "a target with functions is refused"), (17, "an overlap with a watch is refused"), (18, "a set of a master that isn't listed is refused"),
    (12, "conflicts by the ranges"), (13, "a conflict by the whole flash"), (14, "a conflict by the master's own target"), (15, "a stopped transfer moves nothing more"),
    (31, "none left out"),
];
fn main() {
    let (cells, none) = all();
    let mode = std::env::args().nth(1).unwrap_or_default();
    std::panic::set_hook(Box::new(|_| ()));
    let bad = |cell: &Cell| std::panic::catch_unwind(|| differs(cell)).unwrap_or(true);
    if mode == "list" {
        for cell in &cells { println!("{}", cell.name()); }
        for (actor, touch, why) in none { println!("none: {actor:?} {}: {why}", touch.name()); }
        return;
    }
    if mode == "off" {
        for (k, name) in FIXES {
            OFF.store(1 << k, Relaxed);
            let failing: Vec<_> = cells.iter().filter(|c| bad(c)).collect();
            println!("{:5} {name}", failing.len());
            if std::env::var("LIST").ok().and_then(|v| v.parse::<u32>().ok()) == Some(k) { for c in &failing { println!("        {}", c.name()); } }
            // The simplest one: with nothing beside it, where there is one.
            if let Some(first) = failing.iter().find(|c| c.beside == Beside::Nothing).or(failing.first()) { println!("      {}", first.name()); }
        }
        return;
    }
    let failing: Vec<_> = cells.iter().filter(|c| bad(c)).collect();
    println!("{} cells, {} actors with a touch that can't exist, {} differ", cells.len(), none.len(), failing.len());
    for cell in failing.iter().take(12) { println!("  {}", cell.name()); }
}
