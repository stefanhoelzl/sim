//! Prototype of feature 6's note: who sees a lazy unit that is due at the very instant at which it looks. A toy chip with no
//! core, driven through the bus at instants: a copier L, lazy or eager, another master M, listed before or after it, and a
//! model X whose bytes L writes too, woken by its slot, by a reaction, and run by callbacks. Random operations on a grid of
//! half a unit; the lazy chip's log, and its memory after each wake-up, must equal the eager one's. Two lazy masters, L and
//! K; M also starts and stops L at an instant of its choice; a level's reaction stops or starts L. `order FIRST LAST`
use sim::memory::watch::{Lazy, Watch};
use sim::memory::{Access, Bus, BusFault, CallbackRange, Chip, Connect, Connection, Master, MemoryView, Model, Shape, Step, Target, Transfer, View, WakeUntil, Width};
use sim::signal::{Change, Input, Level, Output};
use sim::time::{Instant, SimDuration};

const RAM: u32 = 0x1000;
const L: u32 = 0x2000;
const M: u32 = 0x3000;
const X: u32 = 0x4000;
const SW: u32 = 0x5000;
const K: u32 = 0x6000;
const HALT: u32 = 0x7000;
const F: u32 = 0x8000;
const D: u64 = 100;

#[derive(Clone, Debug, PartialEq, Default)]
struct Copier { on: bool, start: bool, stop: bool, t0: u64, n: u32, moved: u32, src: u32, dst: u32, id: Option<u8>, fin: bool, value: Option<u32>, told: bool }
#[derive(Clone, Debug, PartialEq)]
struct T { lazy: bool, c: [Copier; 2], halt: Output<Level>, h: Input<Level>, value: u32, addr: u32, stores: bool, reading: bool, peek: bool, sw: Output<Level>, x: Input<Level>, log: Vec<(u64, u32)> }

struct Plain<const N: u32>;
impl<const N: u32> MemoryView for Plain<N> {
    const SIZE: u32 = N;
    const BACKED: u32 = N;
    const RANGES: &'static [CallbackRange] = &[];
    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> { Err(BusFault::new()) }
    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> { Err(BusFault::new()) }
}
struct Regs;
impl MemoryView for Regs {
    const SIZE: u32 = 4;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 4, read: true, write: true }];
    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> { Ok(0) }
    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> { Ok(()) }
}
/// A callback word, then three plain ones.
struct Mail;
impl MemoryView for Mail {
    const SIZE: u32 = 16;
    const BACKED: u32 = 16;
    const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 4, read: true, write: true }];
    fn read(&mut self, view: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> { Ok(sum(view)) }
    fn write(&mut self, view: &mut View<'_>, _: usize, access: Access, value: u32) -> Result<(), BusFault> {
        let at: Instant = access.instant().into();
        view.wake_at(Some(at + SimDuration::from_ps(50 * u64::from(1 + value % 4))));
        view.store(8, Width::W32, value)
    }
}
/// A flash that a write programs: a write callback over all of it, which stores the word and another one beside it.
struct Flash;
impl MemoryView for Flash {
    const SIZE: u32 = 64;
    const BACKED: u32 = 64;
    const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 64, read: false, write: true }];
    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> { Err(BusFault::new()) }
    fn write(&mut self, view: &mut View<'_>, _: usize, access: Access, value: u32) -> Result<(), BusFault> {
        view.store(access.offset(), Width::W32, value)?;
        view.store(access.offset() ^ 8, Width::W32, value.rotate_left(9))
    }
}
fn sum(view: &View<'_>) -> u32 { (1..4).fold(0, |h: u32, k| h.rotate_left(5) ^ view.load(4 * k, Width::W32).expect("in")) }
fn word(addr: u32) -> Transfer { Transfer::new(addr, Width::W32).expect("aligned") }

const fn plain<const N: u32>(base: u32) -> Target<T> {
    Target { base, shape: Shape::of::<Plain<N>>(), read: |_, v, a| sim::memory::read(&mut Plain::<N>, v, a), write: |_, v, a, x| sim::memory::write(&mut Plain::<N>, v, a, x) }
}
const fn copier<const N: usize>(base: u32) -> Target<T> {
    Target { base, shape: Shape::of::<Regs>(), read: |t, _, access| Ok(t.c[N].count(access.instant().into())), write: |t, view, access, v| { t.c[N].order(view, access.instant().into(), v); Ok(()) } }
}
impl Copier {
    /// A stop, `u32::MAX`, or a start, at `at`: the state alone, and the slot at `at`.
    fn order(&mut self, view: &mut View<'_>, at: Instant, v: u32) {
        if v == u32::MAX { if self.on { self.stop = true; view.wake_at(Some(at)); } return; }
        if self.on { return; }
        let to_x = v >> 4 & 1 != 0;
        // The source: in the RAM, in the mail, whose watch is refused, or in the flash.
        let (src, most) = match v >> 13 & 3 { 0 | 1 => (RAM + (v & 15) * 4, 8), 2 => (X + 4, 3), _ => (F + (v & 7) * 4, 8) };
        *self = Copier { on: true, start: true, src, n: 1 + (v >> 9 & 7) % if to_x { 3 } else { most }, fin: v >> 12 & 1 != 0, dst: if to_x { X + 4 } else { RAM + 0x80 + (v >> 5 & 15) * 4 }, ..Copier::default() };
        view.wake_at(Some(at));
    }
}
const TARGETS: &[Target<T>] = &[
    plain::<0x100>(RAM),
    copier::<0>(L),
    Target { base: M, shape: Shape::of::<Regs>(), read: |_, _, _| Ok(0), write: |t, view, access, v| {
        t.addr = if v & 2048 != 0 { t.value = if v & 1024 != 0 { u32::MAX } else { v.wrapping_mul(0x9E37_79B9) >> 17 }; if v & 1 != 0 { K } else { L } } else if v & 4096 != 0 { F + 4 * (v % 16) } else if v & 64 != 0 { X + 4 * (1 + v % 3) } else { RAM + 4 * (v % 48) };
        t.stores = v & 128 != 0; t.peek = v & 2048 == 0 && v % 5 == 0;
        if t.peek { t.addr = if v & 256 != 0 { K } else { L }; t.stores = false; }
        let at: Instant = access.instant().into();
        view.wake_at(Some(at + SimDuration::from_ps(50 * u64::from(v >> 8 & 7))));
        Ok(())
    } },
    Target { base: X, shape: Shape::of::<Mail>(), read: |_, v, a| sim::memory::read(&mut Mail, v, a), write: |_, v, a, x| sim::memory::write(&mut Mail, v, a, x) },
    Target { base: SW, shape: Shape::of::<Regs>(), read: |_, _, _| Ok(0), write: |t, _, _, _| { let next = if t.sw.value() == Level::High { Level::Low } else { Level::High }; t.sw.set(next); Ok(()) } },
    copier::<1>(K),
    Target { base: HALT, shape: Shape::of::<Regs>(), read: |_, _, _| Ok(0), write: |t, _, _, v| { t.value = v; let next = if t.halt.value() == Level::High { Level::Low } else { Level::High }; t.halt.set(next); Ok(()) } },
    Target { base: F, shape: Shape::of::<Flash>(), read: |_, v, a| sim::memory::read(&mut Flash, v, a), write: |_, v, a, x| sim::memory::write(&mut Flash, v, a, x) },
];
impl Copier {
    /// The units moved, as the register shows them.
    fn count(&self, at: Instant) -> u32 {
        if !self.on { return 0xFFFF; }
        if self.id.is_none() || self.stop || self.start || std::env::var_os("STATE").is_some() { return self.moved; }
        u32::try_from((at.as_ps().saturating_sub(self.t0) / D).min(u64::from(self.n))).expect("few").max(self.moved)
    }
    fn step(&mut self) -> Step { Step::Read(word(self.src + 4 * self.moved)) }
    /// The transfer's end: it may start M at this instant.
    fn end(&mut self) -> Option<Step> {
        self.on = false;
        self.told = self.fin;
        self.fin.then(|| Step::Write(word(M), if self.dst > X { 64 | (self.n - 1) % 3 } else { (self.dst - RAM) / 4 + self.n - 1 }))
    }
}
fn after(t0: u64, units: u32) -> Option<Instant> { Some(Instant::from_ps(t0 + D * u64::from(units))) }
fn wake_l<const N: usize>(t: &mut T, view: &mut View<'_>, at: Instant) -> Option<Step> {
    let lazy = t.lazy;
    let l = &mut t.c[N];
    (l.value, l.told) = (None, false);
    if l.stop { l.stop = false; l.on = false; view.wake_at(None); if let Some(id) = l.id.take() { view.release(id); } return None; }
    if l.start {
        (l.start, l.t0) = (false, at.as_ps());
        let range = |a: u32| u64::from(a)..u64::from(a + 4 * l.n);
        if lazy { l.id = view.watch(range(l.dst), &[range(l.src)]); }
        view.wake_at(after(l.t0, if l.id.is_some() { l.n } else { 1 }));
        return None;
    }
    if let Some(id) = l.id.take() { assert_eq!(l.moved, l.n); view.release(id); return l.end(); }
    Some(l.step())
}
fn answer_l<const N: usize>(t: &mut T, view: &mut View<'_>, got: Result<u32, BusFault>) -> Option<Step> {
    let l = &mut t.c[N];
    let got = got.expect("in memory");
    if l.told { return None; }
    if l.value.is_none() { l.value = Some(got); return Some(Step::Write(word(l.dst + 4 * l.moved), got)); }
    l.moved += 1;
    if l.moved == l.n { return l.end(); }
    view.wake_at(after(l.t0, l.moved + 1));
    None
}
fn move_l<const N: usize>(t: &mut T, region: &mut [u8], watches: &[Watch], at: Instant) {
    let l = &mut t.c[N];
    // A start or a stop is recorded: nothing more of the transfer moves.
    if !l.on || l.stop && !std::env::var_os("NOSTOP").is_some() || l.start { return; }
    let done = u32::try_from((at.as_ps().saturating_sub(l.t0) / D).min(u64::from(l.n))).expect("few");
    let place = |a: u32| watches.iter().find(|w| a.wrapping_sub(w.base) < w.len).map(|w| (w.at + a - w.base) as usize).expect("watched");
    while l.moved < done {
        let (from, to) = (place(l.src + 4 * l.moved), place(l.dst + 4 * l.moved));
        region.copy_within(from..from + 4, to);
        l.moved += 1;
    }
}
const fn lazy<const N: usize>(master: u32) -> Lazy<T> { Lazy { master, mover: move_l::<N>, eager: |t, view, _| { t.c[N].id = None; view.wake_at(after(t.c[N].t0, t.c[N].moved + 1)); } } }
const fn master<const N: usize>(target: u32) -> Master<T> { Master { target, wake: wake_l::<N>, answer: |t, v, _, got| answer_l::<N>(t, v, got) } }
const MASTER_L: Master<T> = master::<0>(L);
const MASTER_K: Master<T> = master::<1>(K);
const MASTER_M: Master<T> = Master { target: M, wake: |t, _, _| { if !t.peek && (t.addr == L || t.addr == K) { return Some(Step::Write(word(t.addr), t.value)); } t.reading = true; Some(Step::Read(word(t.addr))) }, answer: |t, _, at, got| {
    if !t.reading { return None; }
    t.reading = false;
    let value = got.expect("in memory");
    t.log.push((at.as_ps(), value));
    t.stores.then(|| Step::Write(word(t.addr), value.wrapping_mul(5) + 1))
} };
const MODELS: &[Model<T>] = &[Model { target: X, wake: |t, view, at| { t.log.push((at.as_ps() | 1 << 60, sum(view))); let _ = view.store(12, Width::W32, 7 + at.as_ps() as u32); } }];
struct Line;
impl<C: Chip<State = T>> Connect<C> for Line {
    type Value = Level;
    const FROM: Option<u32> = Some(SW);
    const TO: Option<u32> = Some(X);
    const OUTPUT: fn(&T) -> &Output<Level> = |t| &t.sw;
    const INPUT: fn(&mut T) -> &mut Input<Level> = |t| &mut t.x;
    const REACTION: fn(&mut T, &mut View<'_>, Change<Level>) = |t, view, change| { t.log.push((change.at.as_ps() | 1 << 61, sum(view))); view.wake_at(Some(change.at)); };
}
/// L's own reaction: a stop, or a start.
struct Halts;
impl<C: Chip<State = T>> Connect<C> for Halts {
    type Value = Level;
    const FROM: Option<u32> = Some(HALT);
    const TO: Option<u32> = Some(L);
    const OUTPUT: fn(&T) -> &Output<Level> = |t| &t.halt;
    const INPUT: fn(&mut T) -> &mut Input<Level> = |t| &mut t.h;
    const REACTION: fn(&mut T, &mut View<'_>, Change<Level>) = |t, view, change| { let v = t.value; t.c[0].order(view, change.at, v); };
}
struct Board<const O: u8>;
impl<const O: u8> Chip for Board<O> {
    type State = T;
    const TARGETS: &'static [Target<T>] = TARGETS;
    const MODELS: &'static [Model<T>] = MODELS;
    const MASTERS: &'static [Master<T>] = match O { 0 => &[MASTER_M, MASTER_L, MASTER_K], 1 => &[MASTER_L, MASTER_M, MASTER_K], _ => &[MASTER_K, MASTER_L, MASTER_M] };
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Line>(), Connection::of::<Halts>()];
    const LAZY: &'static [Lazy<T>] = &[lazy::<1>(K), lazy::<0>(L)];
}
fn next(s: &mut u64) -> u32 { *s ^= *s << 13; *s ^= *s >> 7; *s ^= *s << 17; (*s >> 11) as u32 }
fn play<const O: u8>(seed: u64, lazy: bool) -> (Vec<(u64, u32)>, u64, u64, u64) {
    let mut r = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut bus = Bus::<Board<O>>::new(T { lazy, c: Default::default(), halt: Output::new(Level::Low), h: Input::new(Level::Low), value: 0, addr: RAM, stores: false, reading: false, peek: false, sw: Output::new(Level::Low), x: Input::new(Level::Low), log: vec![] });
    for b in bus.view_mut(RAM).expect("ram") { *b = next(&mut r) as u8; }
    for b in bus.view_mut(F).expect("flash") { *b = next(&mut r) as u8; }
    let (mut t, mut end) = (100, Instant::from_ps(0));
    for _ in 0..120 {
        t += 50 * u64::from(1 + next(&mut r) % 4);
        let at = Instant::from_ps(t);
        // The core runs on to `t`, or a run ends there, where host code looks: only then, or with the run's end or a slot
        // reached, the bus wakes, and the next run gets its end.
        let ends = next(&mut r) % 3 == 0;
        if ends || end <= at || bus.head().is_some_and(|head| head <= at) {
            bus.wake_each(at, WakeUntil::Due, |_| ());
            end = bus.head().unwrap_or(Instant::from_ps(t + 10_000));
            bus.end_run_at(end);
        }
        if ends {
            bus.settle(at);
            let seen = bus.view(RAM).expect("ram").iter().chain(bus.view(X).expect("mail")).chain(bus.view(F).expect("flash")).fold(0_u32, |h, &b| h.rotate_left(3) ^ u32::from(b));
            bus.state_mut().log.push((t | 1 << 62, seen));
        }
        // One instruction: one or two accesses at one instant.
        for _ in 0..1 + next(&mut r) % 2 {
            let any = |r: &mut u64| if next(r) % 4 == 0 { X + 4 * (next(r) % 4) } else if next(r) % 5 == 0 { F + 4 * (next(r) % 16) } else { RAM + 4 * (next(r) % 64) };
            let (addr, value) = match next(&mut r) % 15 {
                14 => { if std::env::var_os("NOCORE").is_none() { let count = if next(&mut r) % 2 == 0 { L } else { K }; bus.meet(count, Width::W32, false, at); let (v, _) = bus.read(word(count), || at).expect("in"); bus.state_mut().log.push((t | 1 << 59, v)); } continue; }
                0..=2 => (L, next(&mut r) & 0x7FFF),
                10 | 11 => (K, if next(&mut r) % 4 == 0 { u32::MAX } else { next(&mut r) & 0x7FFF }),
                12 => (HALT, if next(&mut r) % 2 == 0 { u32::MAX } else { next(&mut r) & 0x7FFF }),
                3 => (L, if next(&mut r) % 3 == 0 { u32::MAX } else { next(&mut r) & 0x7FFF }),
                4 | 5 => (M, next(&mut r) & 0x1FFF & if next(&mut r) % 2 == 0 { 0xFF } else { 0x1FFF }),
                6 => (SW, 1),
                7 => (any(&mut r), next(&mut r)),
                // The slow version's helper: the catch-up of a hit, then the access.
                _ => { let addr = any(&mut r); bus.meet(addr, Width::W32, false, at); let (v, _) = bus.read(word(addr), || at).expect("in"); bus.state_mut().log.push((t | 3 << 60, v)); continue; }
            };
            bus.meet(addr, Width::W32, true, at);
            bus.write(word(addr), value, || at).expect("in");
        }
    }
    let (sets, hits, refused) = bus.watch_counts();
    (bus.state().log.clone(), sets, hits, refused)
}
fn main() {
    if let Ok(off) = std::env::var("OFF") { sim::memory::watch::OFF.store(1 << off.parse::<u32>().expect("a rule"), std::sync::atomic::Ordering::Relaxed); }
    let n: Vec<u64> = std::env::args().skip(1).map(|a| a.parse().expect("n")).collect();
    let (mut bad, mut sets, mut hits, mut refused, mut log) = (0, 0, 0, 0, 0);
    for seed in n[0]..=n[1] {
        for first in 0..3 {
            let play = |lazy| match first { 0 => play::<0>(seed, lazy), 1 => play::<1>(seed, lazy), _ => play::<2>(seed, lazy) };
            let ((eager, ..), (lazy, s, h, no)) = (play(false), play(true));
            (sets, hits, refused, log) = (sets + s, hits + h, refused + no, log + eager.len());
            if let Some(k) = (0..eager.len().max(lazy.len())).find(|&k| eager.get(k) != lazy.get(k)) {
                bad += 1;
                if bad < 6 { println!("seed {seed} order {first}: entry {k}: eager {:x?} lazy {:x?}", eager.get(k), lazy.get(k)); }
            }
        }
    }
    println!("{} chips, {bad} differ; sets {sets} refused {refused} looks {hits} entries {log}", 3 * (n[1] - n[0] + 1));
}
