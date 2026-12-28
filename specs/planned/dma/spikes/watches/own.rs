//! Prototype of feature 6's note: writes into a flash while a lazy transfer reads it. A master of two channels, D: channel 0
//! copies from the flash into the RAM, lazy where it may be; channel 1 copies from the RAM into the flash, or within the
//! RAM, eagerly. Another master, M, and the core write into the flash too, and read what channel 0 writes. The flash's write
//! callback refuses (0), ignores (1), stores the word (2), or stores it and another one beside it (3).
//! `RULE` picks the conflicts that D finds: `window` (the note's), `ranges`, `none`. `flash FIRST LAST`
use sim::memory::watch::{Lazy, Watch};
use sim::memory::{Access, Bus, BusFault, CallbackRange, Chip, Master, MemoryView, Shape, Step, Target, Transfer, View, WakeUntil, Width};
use sim::time::{Instant, SimDuration};

const F: u32 = 0x1000;
const RAM: u32 = 0x2000;
const D: u32 = 0x3000;
const M: u32 = 0x4000;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
struct Channel { on: bool, start: bool, stop: bool, t0: u64, every: u64, n: u32, moved: u32, src: u32, dst: u32, id: Option<u8>, failed: bool }
#[derive(Clone, Debug, PartialEq)]
struct T { lazy: bool, rule: u8, first: usize, c: [Channel; 2], doing: Option<(usize, bool)>, last: usize, at: u64, demoted: u64, addr: u32, value: Option<u32>, reading: bool, log: Vec<(u64, u32)> }

struct Ram;
impl MemoryView for Ram {
    const SIZE: u32 = 0x100;
    const BACKED: u32 = 0x100;
    const RANGES: &'static [CallbackRange] = &[];
    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> { Err(BusFault::new()) }
    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> { Err(BusFault::new()) }
}
struct Regs;
impl MemoryView for Regs {
    const SIZE: u32 = 8;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 8, read: true, write: true }];
    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> { Ok(0) }
    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> { Ok(()) }
}
struct Flash<const KIND: u8>;
impl<const KIND: u8> MemoryView for Flash<KIND> {
    const SIZE: u32 = 64;
    const BACKED: u32 = 64;
    const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 64, read: false, write: true }];
    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> { Err(BusFault::new()) }
    fn write(&mut self, view: &mut View<'_>, _: usize, access: Access, value: u32) -> Result<(), BusFault> {
        if KIND == 0 { return Err(BusFault::new()); }
        if KIND >= 2 { view.store(access.offset(), Width::W32, value)?; }
        if KIND == 3 { view.store(access.offset() ^ 8, Width::W32, value.rotate_left(9))?; }
        Ok(())
    }
}
fn word(addr: u32) -> Transfer { Transfer::new(addr, Width::W32).expect("aligned") }
const fn ends(c: &Channel, unit: u32) -> u64 { c.t0 + c.every * unit as u64 }
const fn meets(a: (u32, u32), b: (u32, u32)) -> bool { a.0 < b.0 + b.1 && b.0 < a.0 + a.1 }
impl T {
    /// Whether channel 1's writes conflict with what channel 0 reads.
    fn conflict(&self) -> bool {
        let [a, b] = &self.c;
        let written = if self.rule == 2 && b.dst < RAM { (F, 64) } else { (b.dst, 4 * b.n) };
        a.on && b.on && self.rule != 0 && (b.dst == D && std::env::var_os("OWN").is_some()) || a.on && b.on && self.rule != 0 && meets((a.src, 4 * a.n), written)
    }
    /// The next unit due now, in the channels' order, of those not done yet at this instant.
    fn next(&mut self) -> Option<Step> {
        while self.last < 2 {
            let k = self.last ^ self.first;
            self.last += 1;
            let c = &self.c[k];
            if c.on && !c.stop && c.id.is_none() && ends(c, c.moved + 1) == self.at { self.doing = Some((k, true)); return Some(Step::Read(word(c.src + 4 * c.moved))); }
        }
        None
    }
    fn plan(&self, view: &mut View<'_>) {
        if self.c.iter().any(|c| c.stop) { return; }
        let due = self.c.iter().filter(|c| c.on).map(|c| ends(c, if c.id.is_some() { c.n } else { c.moved + 1 })).min();
        view.wake_at(due.map(Instant::from_ps));
    }
    fn wake(&mut self, view: &mut View<'_>, at: Instant) -> Option<Step> {
        (self.at, self.last, self.doing) = (at.as_ps(), 0, None);
        for k in 0..2 {
            let c = &mut self.c[k];
            if c.stop { (c.stop, c.on) = (false, false); if let Some(id) = c.id.take() { view.release(id); } }
            if let Some(id) = c.id && ends(c, c.n) == self.at { assert_eq!(c.moved, c.n); view.release(id); (c.id, c.on) = (None, false); }
        }
        let starts = [self.c[0].start, self.c[1].start];
        for c in &mut self.c { if c.start { (c.start, c.on, c.t0) = (false, true, self.at); } }
        if starts[1] && self.conflict() && let Some(id) = self.c[0].id.take() { view.release(id); self.demoted += 1; }
        if starts[0] && self.lazy && !self.conflict() {
            let c = &mut self.c[0];
            let range = |a: u32| u64::from(a)..u64::from(a + 4 * c.n);
            c.id = view.watch(range(c.dst), &[range(c.src)]);
            assert!(c.id.is_some());
        }
        let step = self.next();
        if step.is_none() { self.plan(view); }
        step
    }
    fn answer(&mut self, view: &mut View<'_>, got: Result<u32, BusFault>) -> Option<Step> {
        let (k, reading) = self.doing.expect("a step");
        let c = &mut self.c[k];
        let step = match (reading, got) {
            (true, Ok(value)) => { let value = if c.dst == D { u32::MAX } else { value }; self.doing = Some((k, false)); return Some(Step::Write(word(c.dst + 4 * c.moved), value)); }
            (_, Err(_)) => { (c.on, c.failed) = (false, true); self.next() }
            (false, Ok(_)) => { c.moved += 1; c.on = c.moved < c.n; self.next() }
        };
        if step.is_none() { self.plan(view); }
        step
    }
    /// The register of channel `k`: a stop, or a start.
    fn order(&mut self, k: usize, view: &mut View<'_>, at: Instant, v: u32) {
        let c = &mut self.c[k];
        if v == u32::MAX { if c.on { c.stop = true; view.wake_at(Some(at)); } return; }
        if c.on || c.start { return; }
        let (n, flash, ram) = (1 + (v >> 8 & 7), F + 4 * (v & 7), RAM + 0x80 + 4 * (v >> 3 & 15));
        let (src, dst) = if k == 0 { (flash, ram) } else { (RAM + 4 * (v >> 3 & 7), if v >> 11 & 3 == 0 { D } else if v >> 11 & 3 == 1 { RAM + 0x40 + 4 * (v & 7) } else { flash }) };
        let n = if dst == D { 1 } else { n };
        *c = Channel { start: true, every: 100 + 50 * u64::from(v >> 13 & 1), n, src, dst, ..Channel::default() };
        view.wake_at(Some(at));
    }
}
fn mover(t: &mut T, region: &mut [u8], watches: &[Watch], at: Instant) {
    let c = &mut t.c[0];
    if !c.on || c.stop || c.id.is_none() { return; }
    let done = u32::try_from((at.as_ps().saturating_sub(c.t0) / c.every).min(u64::from(c.n))).expect("few");
    let place = |a: u32| watches.iter().find(|w| a.wrapping_sub(w.base) < w.len).map(|w| (w.at + a - w.base) as usize).expect("watched");
    while c.moved < done { let from = place(c.src + 4 * c.moved); region.copy_within(from..from + 4, place(c.dst + 4 * c.moved)); c.moved += 1; }
}
struct Board<const KIND: u8, const FIRST: bool>;
impl<const KIND: u8, const FIRST: bool> Board<KIND, FIRST> {
    const D: Master<T> = Master { target: D, wake: |t, v, at| t.wake(v, at), answer: |t, v, _, got| t.answer(v, got) };
    const M: Master<T> = Master { target: M, wake: |t, _, _| { t.reading = t.value.is_none(); Some(t.value.map_or(Step::Read(word(t.addr)), |v| Step::Write(word(t.addr), v))) }, answer: |t, _, at, got| { t.log.push((at.as_ps(), got.unwrap_or(0xBAD))); None } };
}
impl<const KIND: u8, const FIRST: bool> Chip for Board<KIND, FIRST> {
    type State = T;
    const TARGETS: &'static [Target<T>] = &[
        Target { base: F, shape: Shape::of::<Flash<KIND>>(), read: |_, v, a| sim::memory::read(&mut Flash::<KIND>, v, a), write: |_, v, a, x| sim::memory::write(&mut Flash::<KIND>, v, a, x) },
        Target { base: RAM, shape: Shape::of::<Ram>(), read: |_, v, a| sim::memory::read(&mut Ram, v, a), write: |_, v, a, x| sim::memory::write(&mut Ram, v, a, x) },
        Target { base: D, shape: Shape::of::<Regs>(), read: |_, _, _| Ok(0), write: |t, view, access, v| { t.order(access.offset() as usize / 4, view, access.instant().into(), v); Ok(()) } },
        Target { base: M, shape: Shape::of::<Regs>(), read: |_, _, _| Ok(0), write: |t, view, access, v| {
            t.addr = if v & 1 != 0 { F + 4 * (v >> 1 & 15) } else { RAM + 4 * (v >> 1 & 63) };
            t.value = (v & 128 != 0).then_some(v.wrapping_mul(0x9E37_79B9));
            let at: Instant = access.instant().into();
            view.wake_at(Some(at + SimDuration::from_ps(50 * u64::from(v >> 8 & 7))));
            Ok(())
        } },
    ];
    const MASTERS: &'static [Master<T>] = if FIRST { &[Self::M, Self::D] } else { &[Self::D, Self::M] };
    const LAZY: &'static [Lazy<T>] = &[Lazy { master: D, mover, eager: |t, view, _| { t.c[0].id = None; t.plan(view); } }];
}
fn next(s: &mut u64) -> u32 { *s ^= *s << 13; *s ^= *s >> 7; *s ^= *s << 17; (*s >> 11) as u32 }
fn play<const KIND: u8, const FIRST: bool>(seed: u64, lazy: bool, rule: u8) -> (Vec<(u64, u32)>, [u64; 3]) {
    let mut r = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let state = T { lazy, rule, first: (seed & 1) as usize, c: [Channel::default(); 2], doing: None, last: 0, at: 0, demoted: 0, addr: F, value: None, reading: false, log: vec![] };
    let mut bus = Bus::<Board<KIND, FIRST>>::new(state);
    for base in [F, RAM] { for b in bus.view_mut(base).expect("memory") { *b = next(&mut r) as u8; } }
    let (mut t, mut end) = (100, Instant::from_ps(0));
    for _ in 0..150 {
        t += 50 * u64::from(1 + next(&mut r) % 3);
        let at = Instant::from_ps(t);
        let looks = next(&mut r) % 3 == 0;
        if looks || end <= at || bus.head().is_some_and(|head| head <= at) {
            bus.wake_each(at, WakeUntil::Due, |_| ());
            end = bus.head().unwrap_or(Instant::from_ps(t + 10_000));
            bus.end_run_at(end);
        }
        if looks {
            bus.settle(at);
            let seen = bus.view(F).expect("flash").iter().chain(bus.view(RAM).expect("ram")).fold(0_u32, |h, &b| h.rotate_left(3) ^ u32::from(b));
            bus.state_mut().log.push((t | 1 << 62, seen));
        }
        let v = next(&mut r);
        let (addr, value) = match next(&mut r) % 10 {
            0 | 1 => (D, if v % 5 == 0 { u32::MAX } else { v & 0xFFFF }),
            2 | 3 => (D + 4, if v % 5 == 0 { u32::MAX } else { v & 0xFFFF }),
            4 | 5 => (M, v & 0xFFFF),
            // The core programs the flash.
            6 | 7 => (F + 4 * (v % 16), v),
            8 => (RAM + 4 * (v % 64), v),
            _ => { let a = RAM + 4 * (v % 64); bus.meet(a, Width::W32, false, at); let (x, _) = bus.read(word(a), || at).expect("in"); bus.state_mut().log.push((t | 3 << 60, x)); continue; }
        };
        bus.meet(addr, Width::W32, true, at);
        let refused = bus.write(word(addr), value, || at).is_err();
        assert_eq!(refused, KIND == 0 && addr < RAM);
    }
    let (sets, hits, _) = bus.watch_counts();
    (bus.state().log.clone(), [sets, hits, bus.state().demoted])
}
fn all<const KIND: u8>(name: &str, seeds: core::ops::RangeInclusive<u64>, rule: u8) {
    let (mut bad, mut chips, mut sum) = (0, 0, [0; 3]);
    for seed in seeds { for first in [false, true] {
        let play = |lazy| if first { play::<KIND, true>(seed, lazy, rule) } else { play::<KIND, false>(seed, lazy, rule) };
        let ((eager, _), (lazy, n)) = (play(false), play(true));
        chips += 1;
        bad += u32::from(eager != lazy);
        for k in 0..3 { sum[k] += n[k]; }
    } }
    println!("{name:28} {chips} chips, {bad} differ; sets {} looks {} conflicts {}", sum[0], sum[1], sum[2]);
}
fn main() {
    let n: Vec<u64> = std::env::args().skip(1).map(|a| a.parse().expect("n")).collect();
    let rule = match std::env::var("RULE").as_deref() { Ok("none") => 0, Ok("ranges") => 1, _ => 2 };
    all::<0>("refuses a write", n[0]..=n[1], rule);
    all::<1>("ignores a write", n[0]..=n[1], rule);
    all::<2>("stores the word", n[0]..=n[1], rule);
    all::<3>("stores another word too", n[0]..=n[1], rule);
}
