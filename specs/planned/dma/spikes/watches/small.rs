//! Prototype of feature 6's note: a watch over a RAM of 1 KiB, a small range, which the engine's routines serve: a chip of a
//! flash, that RAM, and a copier, lazy or eager by its state. A program starts a copy into the small RAM and reads, writes, and
//! loads several words of it, after every number of NOPs; whole and cut at every cycle; lazy equals eager. `small`
use sim::memory::watch::{Lazy, Watch};
use sim::memory::*;
use sim::signal::Input;
use sim::time::{Clock, Freq, Instant};
use sim_engine::Translator;
use sim_model_bench::memory::{Flash as Rom, Ram};
use sim_model_cortex_m::{CortexM, CortexMChip, CortexMConfig};
const FLASH: u32 = 0x0800_0000;
const SMALL: u32 = 0x2000_0000;
const DEV: u32 = 0x4000_0000;
const N: u32 = 16;
/// A unit every 4 cycles of 6 250 ps.
const D: u64 = 25_000;
#[derive(Clone, Debug, PartialEq)]
struct T { lazy: bool, flashed: bool, flash: Rom<0x1000>, ram: Ram<0x400>, on: bool, start: bool, t0: u64, moved: u32, value: Option<u32>, id: Option<u8>, clock: Input<Clock> }
struct Dev;
impl MemoryView for Dev {
    const SIZE: u32 = 4;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 4, read: true, write: true }];
    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> { Ok(0) }
    fn write(&mut self, view: &mut View<'_>, _: usize, access: Access, _: u32) -> Result<(), BusFault> { view.wake_at(Some(access.instant().into())); Ok(()) }
}
fn word(a: u32) -> Transfer { Transfer::new(a, Width::W32).expect("aligned") }
const DST: u32 = SMALL + 0x40;
/// The source, by the run: in a RAM of its own, or in the flash.
const DATA: u32 = SMALL + 0x1000;
fn src(t: &T) -> u32 { if t.flashed { FLASH + 0x800 } else { DATA } }
struct K;
impl Chip for K {
    type State = T;
    const TARGETS: &'static [Target<T>] = &[
        Target { base: FLASH, shape: Shape::of::<Rom<0x1000>>(), read: |t, v, a| read(&mut t.flash, v, a), write: |t, v, a, x| write(&mut t.flash, v, a, x) },
        Target { base: SMALL, shape: Shape::of::<Ram<0x400>>(), read: |t, v, a| read(&mut t.ram, v, a), write: |t, v, a, x| write(&mut t.ram, v, a, x) },
        Target { base: DATA, shape: Shape::of::<Ram<0x400>>(), read: |t, v, a| read(&mut t.ram, v, a), write: |t, v, a, x| write(&mut t.ram, v, a, x) },
        Target { base: DEV, shape: Shape::of::<Dev>(), read: |_, v, a| read(&mut Dev, v, a), write: |t, v, a, x| { t.start = true; write(&mut Dev, v, a, x) } },
    ];
    const MASTERS: &'static [Master<T>] = &[Master { target: DEV, wake: |t, v, at| {
        t.value = None;
        if t.start {
            (t.start, t.on, t.t0, t.moved) = (false, true, at.as_ps(), 0);
            if t.lazy { t.id = v.watch(u64::from(DST)..u64::from(DST + 4 * N), &[u64::from(src(t))..u64::from(src(t) + 4 * N)]); assert!(t.id.is_some()); }
            v.wake_at(Some(Instant::from_ps(t.t0 + D * u64::from(if t.id.is_some() { N } else { 1 }))));
            return None;
        }
        if let Some(id) = t.id.take() { v.release(id); t.on = false; return None; }
        Some(Step::Read(word(src(t) + 4 * t.moved)))
    }, answer: |t, v, _, got| {
        let got = got.expect("in memory");
        if t.value.is_none() { t.value = Some(got); return Some(Step::Write(word(DST + 4 * t.moved), got)); }
        t.moved += 1;
        if t.moved < N { v.wake_at(Some(Instant::from_ps(t.t0 + D * u64::from(t.moved + 1)))); } else { t.on = false; }
        None
    } }];
    const LAZY: &'static [Lazy<T>] = &[Lazy { master: DEV, mover: |t: &mut T, region: &mut [u8], w: &[Watch], at| {
        let done = if t.on { u32::try_from((at.as_ps().saturating_sub(t.t0) / D).min(u64::from(N))).expect("few") } else { 0 };
        let place = |a: u32| w.iter().find(|w| a.wrapping_sub(w.base) < w.len).map(|w| (w.at + a - w.base) as usize).expect("watched");
        while t.moved < done { let from = place(src(t) + 4 * t.moved); region.copy_within(from..from + 4, place(DST + 4 * t.moved)); t.moved += 1; }
    }, eager: |t, v, _| { t.id = None; v.wake_at(Some(Instant::from_ps(t.t0 + D * u64::from(t.moved + 1)))); } }];
}
impl CortexMChip for K { const CLOCK: fn(&T) -> &Input<Clock> = |t| &t.clock; }
fn mov32(rd: u16, v: u32) -> [u16; 4] {
    let h = |top: u16, i: u32| { let i = i as u16; [top | (i >> 11 & 1) << 10 | i >> 12, (i >> 8 & 7) << 12 | rd << 8 | (i & 0xFF)] };
    let [a, b] = h(0xF240, v & 0xFFFF);
    let [c, d] = h(0xF2C0, v >> 16);
    [a, b, c, d]
}
fn machine(lazy: bool, flashed: bool, pad: usize, body: &[u16]) -> CortexM<K> {
    let clock = Input::new(Clock::new(Freq::from_hz(160_000_000).expect("hz"), Instant::from_ps(0)));
    let mut bus = Bus::<K>::new(T { lazy, flashed, flash: Rom, ram: Ram, on: false, start: false, t0: 0, moved: 0, value: None, id: None, clock });
    let mut code = [&mov32(4, DEV)[..], &mov32(5, DST), &[0x6024]].concat(); // str r4, [r4]
    code.extend(std::iter::repeat_n(0xBF00, pad));
    code.extend(body);
    code.extend(mov32(1, 100)); code.extend([0x3901, 0xD1FD, 0xBE00, 0xE7FE]);
    let f = bus.view_mut(FLASH).expect("flash");
    for (i, x) in [SMALL + 0x400, FLASH + 0x101].iter().enumerate() { f[4 * i..4 * i + 4].copy_from_slice(&x.to_le_bytes()); }
    for (i, x) in code.iter().enumerate() { f[0x100 + 2 * i..0x102 + 2 * i].copy_from_slice(&x.to_le_bytes()); }
    for i in 0..0x100 { f[0x800 + i] = (3 * i + 1) as u8; }
    for (i, b) in bus.view_mut(DATA).expect("data")[..0x100].iter_mut().enumerate() { *b = (3 * i + 1) as u8; }
    CortexM::new(CortexMConfig { vtor: FLASH, halting_debug: true }, bus, Translator::new().expect("host"))
}
fn main() {
    if let Ok(off) = std::env::var("OFF") { sim::memory::watch::OFF.store(1 << off.parse::<u32>().expect("a rule"), std::sync::atomic::Ordering::Relaxed); }
    let bodies: [&[u16]; 5] = [
        &[0x6828, 0x6869, 0x68AA, 0x6A2B], // ldr r0 to r3
        &[0xE895, 0x000F],                 // ldm.w r5, {r0-r3}
        &[0x702C, 0x60AC, 0x842C, 0x6828, 0x68A9, 0x6A2A], // strb, str, strh over the output, then loads
        &[0xF8D5, 0x0003, 0xF8D5, 0x103D], // unaligned loads, the second across the output's end
        &[0xE885, 0x0030, 0x6828, 0x6869], // stm.w r5, {r4, r5}, then loads
    ];
    let end = Instant::from_ps(6_250 * 2_000);
    let sum = |c: &CortexM<K>| (c.cycles(), c.state().r, c.bus().view(SMALL).expect("ram").to_vec());
    let (mut runs, mut bad, mut hits) = (0, 0, 0);
    for flashed in [false, true] { for (b, body) in bodies.iter().enumerate() { for pad in 0..80 { for cut in [0_u64, 1, 7] {
        let run = |lazy| {
            let (mut c, mut seen, mut t) = (machine(lazy, flashed, pad, body), vec![], 0);
            if cut == 0 { c.run_until(end); } else { while c.stop().is_none() { t += 6_250 * cut; c.run_until(Instant::from_ps(t)); seen.push(sum(&c)); } }
            seen.push(sum(&c));
            (seen, c.bus().watch_counts().1)
        };
        let ((eager, _), (lazy, h)) = (run(false), run(true));
        (runs, hits) = (runs + 1, hits + h);
        if eager != lazy { bad += 1; if bad < 5 { println!("body {b} pad {pad} cut {cut} differs"); } }
    } } } }
    println!("{runs} runs, {bad} differ; hits {hits}");
}
