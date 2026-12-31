//! Prototype of feature 10's note, from ../watches/core.rs: the acts of the core beside a lazy master, in translated code. A copier of 16 words, one each 4
//! cycles, lazy or eager by its state, into a RAM that the code takes inline, into a small one that the routines serve, or out
//! of the flash. A program starts it and acts once, by name, after 0 to 79 NOPs: so 1 cycle before, at, and after every unit;
//! whole, and cut at every cycle and every seventh. Lazy equals eager in the cycles, the registers, and the memories at every
//! cut. Then two cores on one bus. `engine-core`; a rule is left out by the build's
//! SPIKE_OFF. New: an output in the middle of a memory, a start in the register's callback with no slot in the run, and a frame that starts
//! the transfer from its handler's side. Code run from an output is feature 11's: those acts run under CODE=1 alone.
use sim::Budget;
use sim::memory::*;
use sim::signal::Input;
use sim::time::{Clock, CoreClock, CycleAt, Cycles1, Freq, Instant};
use sim_arch_armv8m::{Armv8m, Armv8mConfig, PriorityBits};
use sim_engine::{Core, TrackedBus, Translator};
use sim_model_bench::memory::{Flash as Rom, Ram};
use sim_model_cortex_m::{CortexM, CortexMChip, CortexMConfig};
const FLASH: u32 = 0x0800_0000;
/// Its registers: the count, the status, the stop, the start; the RAM behind it, so that an `STM` runs from the start on.
const DEV: u32 = 0x2000_FFF0;
const BIG: u32 = 0x2001_0000;
/// In the middle of the same RAM.
const MID: u32 = BIG + 0x4000;
const SMALL: u32 = 0x2003_0000;
const DATA: u32 = 0x2003_1000;
const N: u32 = 16;
const CYCLE: u64 = 6_250;
static EVERY: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(4 * CYCLE);
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place { Big, Mid, Small, Flash }
#[derive(Clone, Debug, PartialEq)]
struct T { every: u64, lazy: bool, place: Place, on: bool, start: bool, stop: bool, t0: u64, moved: u32, value: Option<u32>, id: Option<()>, hits: u64, clock: Input<Clock> }
struct Dev;
impl MemoryView for Dev {
    const SIZE: u32 = 16;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 16, read: true, write: true }];
    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> { Ok(0) }
    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> { Ok(()) }
}
fn word(a: u32) -> Transfer { Transfer::new(a, Width::W32).expect("aligned") }
const fn dst(p: Place) -> u32 { match p { Place::Small => SMALL, Place::Mid => MID, _ => BIG } }
const fn src(p: Place) -> u32 { match p { Place::Big => BIG + 0x800, Place::Mid => MID + 0x800, Place::Small => DATA, Place::Flash => FLASH + 0x800 } }
fn due(t: &T, unit: u32) -> Option<Instant> { Some(Instant::from_ps(t.t0 + t.every * u64::from(unit))) }
struct K;
macro_rules! ram { ($base:expr, $n:literal) => { Target { base: $base, shape: Shape::of::<Ram<$n>>(), read: |_, v, a| read(&mut Ram::<$n>, v, a), write: |_, v, a, x| write(&mut Ram::<$n>, v, a, x) } } }
impl Chip for K {
    type State = T;
    const TARGETS: &'static [Target<T>] = &[
        Target { base: FLASH, shape: Shape::of::<Rom<0x1000>>(), read: |_, v, a| read(&mut Rom::<0x1000>, v, a), write: |_, v, a, x| write(&mut Rom::<0x1000>, v, a, x) },
        Target { base: DEV, shape: Shape::of::<Dev>(), read: |t, _, a| Ok(match a.offset() { 0 => t.moved, 4 => u32::from(t.on), _ => 0 }), write: |t, v, a, x| {
            let at: Instant = a.instant().into();
            match a.offset() {
                8 if t.on => { t.stop = true; v.wake_at(Some(at)); }
                4 if !t.on && !t.start => { (t.on, t.t0, t.moved) = (true, at.as_ps(), 0); set(t, v); }
                12 if !t.on && !t.start => { t.start = true; v.wake_at(Some(Instant::from_ps(at.as_ps() + CYCLE * u64::from(x & 0x3F)))); }
                _ => {}
            }
            Ok(())
        } },
        ram!(BIG, 0x1_0000), ram!(SMALL, 0x400), ram!(DATA, 0x400),
    ];
    const MASTERS: &'static [Master<T>] = &[Master { target: DEV, wake: |t, v, at| {
        t.value = None;
        if t.stop { (t.stop, t.on) = (false, false); clear(t, v); return None; }
        let from = src(t.place);
        if t.start {
            (t.start, t.on, t.t0, t.moved) = (false, true, at.as_ps(), 0);
            set(t, v);
            return None;
        }
        if t.id.is_some() { clear(t, v); t.on = false; return None; }
        Some(Step::Read(word(from + 4 * t.moved)))
    }, answer: |t, v, _, got| {
        let got = got.expect("in memory");
        if t.value.is_none() { t.value = Some(got); return Some(Step::Write(word(dst(t.place) + 4 * t.moved), got)); }
        t.moved += 1;
        if t.moved < N { v.wake_at(due(t, t.moved + 1)); } else { t.on = false; }
        None
    } }];
    const INTERCEPTORS: &'static [Interceptor<T>] = &[Interceptor { target: DEV, catch_up: |t, bytes, at| {
        t.hits += 1;
        let done = if t.on && !t.stop { u32::try_from((at.as_ps().saturating_sub(t.t0) / t.every).min(u64::from(N))).expect("few") } else { 0 };
        while t.moved < done {
            let x = bytes.load(src(t.place) + 4 * t.moved, Width::W32).expect("plain");
            bytes.store(dst(t.place) + 4 * t.moved, Width::W32, x).expect("plain");
            t.moved += 1;
        }
    } }];
}
fn ranges(p: Place) -> [AddressRange; 2] {
    [(dst(p), true), (src(p), false)].map(|(b, read)| AddressRange { start: b.into(), end: u64::from(b + 4 * N), read, write: true })
}
fn set(t: &mut T, v: &mut View<'_>) {
    if t.lazy { t.id = Some(()); for r in ranges(t.place) { v.intercept(r); } }
    v.wake_at(due(t, if t.lazy { N } else { 1 }));
}
fn clear(t: &mut T, v: &mut View<'_>) { if t.id.take().is_some() { for r in ranges(t.place) { v.release(r); } } }
impl CortexMChip for K { const CLOCK: fn(&T) -> &Input<Clock> = |t| &t.clock; }
fn mov32(rd: u16, v: u32) -> [u16; 4] {
    let h = |top: u16, i: u32| { let i = i as u16; [top | (i >> 11 & 1) << 10 | i >> 12, (i >> 8 & 7) << 12 | rd << 8 | (i & 0xFF)] };
    let [a, b] = h(0xF240, v & 0xFFFF);
    let [c, d] = h(0xF2C0, v >> 16);
    [a, b, c, d]
}
const END: u32 = 4 * N;
/// An access of `op` at `offset` of the base register: r5 the output's, r7 the input's; r0 loaded, r6 stored.
fn at(op: u16, base: u16, offset: i32) -> Vec<u16> {
    let rt = if op & 0x10 == 0 { 6 } else { 0 };
    if offset < 0 { vec![op & !0x80 | base, rt << 12 | 0xC00 | offset.unsigned_abs() as u16] } else { vec![op | 0x80 | base, rt << 12 | offset as u16] }
}
struct Act { name: String, before: Vec<u16>, body: Vec<u16>, sp: Option<u32>, code: bool, first: bool }
fn acts(p: Place) -> Vec<Act> {
    let mut all = vec![];
    let mut add = |name: String, body: Vec<u16>| all.push(Act { name, before: vec![], body, sp: None, code: false, first: false });
    let end = END as i32;
    for (base, of) in [(5, "output"), (7, "input")] {
        for (load, store, n) in [(0xF810, 0xF800, 1), (0xF830, 0xF820, 2), (0xF850, 0xF840, 4)] {
            for offset in [-n, 0, 4, 20, end - n, end] {
                add(format!("loads {n} bytes at {offset} of the {of}"), at(load, base, offset));
                add(format!("stores {n} bytes at {offset} of the {of}"), at(store, base, offset));
            }
        }
        for offset in [-2_i32, 2, 21, end - 2] {
            if offset > 0 || p != Place::Small {
                add(format!("loads an unaligned word at {offset} of the {of}"), at(0xF850, base, offset));
                add(format!("stores an unaligned word at {offset} of the {of}"), at(0xF840, base, offset));
            }
        }
        add(format!("LDM of the {of}"), vec![0xE890 | base, 0x010F]);
        add(format!("STM of the {of}"), vec![0xE880 | base, 0x014F]);
        add(format!("LDRD of the {of}"), vec![0xE9D0 | base, 0x0102]);
        add(format!("STRD of the {of}"), vec![0xE9C0 | base, 0x6402]);
        add(format!("a store and a load at the {of}, twice"), [at(0xF840, base, 8), at(0xF850, base, 8), at(0xF840, base, 40), at(0xF850, base, 40)].concat());
    }
    add("reads the count".into(), vec![0x6820]);
    add("reads the count twice, then the output".into(), [vec![0x6820, 0x6821], at(0xF850, 5, 12)].concat());
    add("writes the stop".into(), vec![0x60A4]);
    add("writes the stop, then loads the output".into(), [vec![0x60A4], at(0xF850, 5, 32)].concat());
    add("writes the start again".into(), vec![0x60E3]);
    for sp in [0, 4, 32, END - 4, END, END + 12, END + 32] {
        let mut act = Act { name: format!("an exception's frame below {sp} of the output"), before: vec![], body: vec![0xDF00], sp: Some(dst(p) + 32 + sp), code: false, first: false };
        if sp >= END { act.sp = Some(src(p).max(dst(p)) + 32 + sp - END); act.name = format!("an exception's frame below {} of the input", sp - END); }
        if act.sp.is_some_and(|sp| p != Place::Small || sp < DATA + 0x400) { all.push(act); }
    }
    for from in [0, 1, 6, 20, 30].into_iter().filter(|_| std::env::var_os("CODE").is_some()) {
        let body = [&mov32(1, dst(p) + 2 * from + 1)[..], &[0x4788, 0x4788]].concat();
        all.push(Act { name: format!("runs the output from halfword {from}"), before: vec![], body, sp: None, code: true, first: false });
    }
    // The core sleeps while the transfer starts; SysTick wakes it.
    let tick = [&mov32(1, 0xE000_E010)[..], &mov32(2, 90), &[0x604A, 0x2203, 0x600A]].concat();
    all.push(Act { name: "sleeps, and its handler loads and stores".into(), before: tick, body: vec![0xBF30, 0xBF30, 0xBF30], sp: None, code: false, first: false });
    // The frame's fourth word, r3, is the start; the rest of it lies in the output, or beside it. The start by the program is left out.
    if p != Place::Small {
        for loads in 0..12 {
            let body = [vec![0xDF00], vec![0xBF00; 2 * loads], at(0xF850, 5, 0), vec![0x1840], at(0xF850, 5, 20), vec![0x1840, 0x6821]].concat();
            all.push(Act { name: format!("an exception's frame starts it, then {} NOPs and loads", 2 * loads), before: vec![], body, sp: Some(dst(p) + 16), code: false, first: true });
        }
    }
    // str r3, [r4, #4]: the start in the callback; the run's end lies past the transfer's, so no slot ends the run. Then a load.
    for nops in [0, 3, 9, 22, 41] {
        for (what, op) in [("loads the output", at(0xF850, 5, 0)), ("loads its last word", at(0xF850, 5, END as i32 - 4)), ("stores the input", at(0xF840, 7, 4)), ("takes a frame in it", vec![0xDF00])] {
            all.push(Act { name: format!("starts it in the callback, then {nops} NOPs and {what}"), before: vec![], body: [vec![0x6063], vec![0xBF00; nops], op, vec![0x1840]].concat(), sp: Some(dst(p) + 40), code: false, first: true });
        }
    }
    // Code in the RAM below the output, first translated while the ranges stand, and rewritten.
    if p == Place::Mid {
        let call = |then: Vec<u16>| [&mov32(1, BIG + 0x2001)[..], &[0x4788], &then].concat();
        let rewrite = [&mov32(1, BIG + 0x2000)[..], &mov32(2, 0x3002), &[0x800A, 0xF041, 0x0101, 0x4788]].concat();
        for (name, body) in [("then loads the output", at(0xF850, 5, 0)), ("then stores the input", at(0xF840, 7, 60)), ("then rewrites it and runs it again", rewrite)] {
            all.push(Act { name: format!("runs code of its RAM, {name}"), before: vec![], body: call(body), sp: None, code: false, first: false });
        }
    }
    // Only over an output behind the registers.
    if p == Place::Mid { return all; }
    // stm r9, {r3, r4, r5, r6}: the start, then three words of the output's memory at the same instant.
    all.push(Act { name: "an STM that starts it and runs on over its output".into(), before: vec![], body: [vec![0xE889, 0x0078], at(0xF850, 5, 0), at(0xF850, 5, 4)].concat(), sp: None, code: false, first: true });
    all
}
fn bus(lazy: bool, place: Place, code: bool) -> Bus<K> {
    let clock = Input::new(Clock::new(Freq::from_hz(160_000_000).expect("hz"), Instant::from_ps(0)));
    let mut bus = Bus::<K>::new(T { every: EVERY.load(std::sync::atomic::Ordering::Relaxed), lazy, place, on: false, start: false, stop: false, t0: 0, moved: 0, value: None, id: None, hits: 0, clock });
    let fill = |bytes: &mut [u8], inc: u16, k: usize| for (i, h) in bytes[..END as usize].chunks_mut(2).enumerate() {
        let x = if code { if i == END as usize / 2 - 1 { 0x4770 } else { inc } } else { ((i * 509 + 77) * k) as u16 };
        h.copy_from_slice(&x.to_le_bytes());
    };
    let o = if place == Place::Mid { 0x4000 } else { 0 };
    fill(&mut bus.view_mut(dst(place)).expect("in")[o..], 0x3002, 3);
    let (target, at) = match place { Place::Big => (BIG, 0x800), Place::Mid => (BIG, 0x4800), Place::Small => (DATA, 0), Place::Flash => (FLASH, 0x800) };
    fill(&mut bus.view_mut(target).expect("in")[at..], 0x3001, 1);
    bus.view_mut(BIG).expect("in")[0x2000..0x2004].copy_from_slice(&[1, 0x30, 0x70, 0x47]); // adds r0, #1; bx lr
    bus
}
fn machine(lazy: bool, place: Place, act: &Act, pad: usize) -> CortexM<K> {
    let mut bus = bus(lazy, place, act.code);
    let sp = act.sp.unwrap_or(BIG + 0x8000);
    let mut code = [&mov32(4, DEV)[..], &mov32(5, dst(place)), &mov32(7, src(place)), &mov32(6, 0x5A5A_A5A5), &mov32(8, 0x1234_5678), &mov32(9, DEV + 12), &act.before].concat();
    code.extend(mov32(3, if act.name.starts_with("sleeps") { 40 + pad as u32 % 24 } else { 0 })); // the start's delay
    if !act.first { code.push(0x60E3); } // str r3, [r4, #12]
    code.extend(std::iter::repeat_n(0xBF00, if act.name.starts_with("sleeps") { pad / 24 } else { pad }));
    code.extend(&act.body);
    code.extend(mov32(1, 100)); code.extend([0x3901, 0xD1FD, 0xBE00, 0xE7FE]);
    let f = bus.view_mut(FLASH).expect("flash");
    let mut put = |a: usize, h: &[u16]| for (i, x) in h.iter().enumerate() { f[a + 2 * i..a + 2 * i + 2].copy_from_slice(&x.to_le_bytes()); };
    for i in 0..64 { let x = if i == 0 { sp } else if i == 1 { FLASH + 0x401 } else { FLASH + 0x201 }; put(4 * i, &[x as u16, (x >> 16) as u16]); }
    put(0x200, &[0x9901, 0x68AA, 0x4051, 0x612E, 0x4770]); // ldr r1, [sp, #4]; ldr r2, [r5, #8]; eors r1, r2; str r6, [r5, #16]; bx lr
    put(0x400, &code);
    CortexM::new(CortexMConfig { vtor: FLASH, halting_debug: true }, bus, Translator::new().expect("host"))
}
fn main() {
    // The cycles of a unit, 4; with 24 the act whose frame starts the transfer returns before its pc is overwritten.
    if let Ok(n) = std::env::var("EVERY") { EVERY.store(n.parse::<u64>().expect("n") * CYCLE, std::sync::atomic::Ordering::Relaxed); }
    // What a poll of a running transfer's count costs where nothing is due: 16 units, one each 100 000 cycles; `core poll 0|1 POLLS`.
    if std::env::args().nth(1).as_deref() == Some("poll") {
        let n = |k| std::env::args().nth(k).expect("n").parse::<u32>().expect("n");
        // movw/movt r1, polls; ldr r0, [r4]; subs r1; bne
        let act = Act { name: "poll".into(), before: vec![], body: [&mov32(1, n(3))[..], &[0x6820, 0x3901, 0xD1FC]].concat(), sp: None, code: false, first: false };
        EVERY.store(100_000 * CYCLE, std::sync::atomic::Ordering::Relaxed);
        let mut c = machine(n(2) == 1, Place::Big, &act, 0);
        c.run_until(Instant::from_ps(CYCLE * 1_500_000));
        println!("cycles {} stopped {} hits {}", c.cycles().get(), c.stop().is_some(), c.bus().state().hits);
        return;
    }
    let end = Instant::from_ps(CYCLE * 700);
    let views = |b: &Bus<K>| [(BIG, 0), (BIG, 0x4000), (SMALL, 0), (DATA, 0), (FLASH, 0)].map(|(v, o)| { let v = &b.view(v).expect("in")[o..]; v[..0x80].iter().chain(&v[v.len().min(0x880) - 0x80..v.len().min(0x880)]).fold(0_u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)) });
    let all: Vec<_> = [Place::Big, Place::Mid, Place::Small, Place::Flash].into_iter().flat_map(|place| acts(place).into_iter().map(move |act| (place, act))).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || { let (mut runs, mut hits, mut turned, mut endless, mut bad) = (0, 0, 0, 0, vec![]); while let Some((place, act)) = all.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) { let (place, mut wrong) = (*place, 0); for pad in 0..80 { for cut in [0_u64, 1, 7] {
        let run = |lazy| {
            let (mut c, mut seen, mut t) = (machine(lazy, place, act, pad), vec![], 0);
            let sum = |c: &CortexM<K>| (c.cycles(), c.state().r, c.state().sp, c.bus().state().moved, views(c.bus()));
            if cut == 0 { c.run_until(end); } else { while c.stop().is_none() && t < end.as_ps() { t += CYCLE * cut; c.run_until(Instant::from_ps(t)); seen.push(sum(&c)); } }
            seen.push(sum(&c));
            (seen, c.bus().state().hits, c.stop().is_some())
        };
        let ((eager, _, stopped), (lazy, h, _)) = (run(false), run(true));
        endless += usize::from(!stopped);
        (runs, hits, turned) = (runs + 1, hits + h, turned + usize::from(h > 0));
        if eager != lazy { wrong += 1; if wrong == 1 { bad.push(format!("  {place:?}: {}, {pad} NOPs, cut {cut}", act.name)); } }
    } } } (runs, hits, turned, endless, bad) };
    let done: Vec<_> = std::thread::scope(|s| { let threads: Vec<_> = (0..8).map(|_| s.spawn(work)).collect(); threads.into_iter().map(|t| t.join().expect("no panic")).collect() });
    let sum = |f: fn(&(i32, u64, usize, usize, Vec<String>)) -> u64| done.iter().map(f).sum::<u64>();
    let first: Vec<_> = done.iter().flat_map(|d| &d.4).collect();
    println!("{} acts, {} runs, {} of them with a hit, {} hits, {} that run on; {} acts differ", all.len(), sum(|d| d.0 as u64), sum(|d| d.2 as u64), sum(|d| d.1), sum(|d| d.3 as u64), first.len());
    for name in first.iter().take(6) { println!("{name}"); }
    // Two cores: the first starts the transfer, both load, store, and sum its output in turns of a few cycles.
    let (mut pairs, mut differ, mut hits) = (0, 0, 0);
    for pad in 0..40 { for turn in [1_u64, 3, 8, 50] {
        let run = |lazy| {
            let mut bus = bus(lazy, Place::Big, false);
            let f = bus.view_mut(FLASH).expect("flash");
            let program = |start: &[u16]| [start, &vec![0xBF00; pad], &[0x6828, 0x1812, 0x6A28, 0x1812, 0x616E, 0x6FF8, 0x1812, 0x3901, 0xD1F7, 0xBE00]].concat();
            for (at, code) in [(0x100, program(&[0x60E3])), (0x300, program(&[0xBF00]))] { for (i, x) in code.iter().enumerate() { f[at + 2 * i..at + 2 * i + 2].copy_from_slice(&x.to_le_bytes()); } }
            let mut bus = TrackedBus::new(bus);
            let mut cores = [0x100, 0x300].map(|at| {
                let mut arch = Armv8m::new(Armv8mConfig { priority_bits: PriorityBits::new(4).expect("bits"), dsp: true }, |_| Cycles1::ONE).expect("a core");
                let s = arch.state_mut();
                (s.t, s.halting_debug) = (1, 1); s.pc = FLASH + at; s.r[4] = DEV; s.r[5] = BIG; s.r[7] = BIG + 0x800 - 0x7C + 8; s.r[6] = 99 + at; s.r[1] = 30; s.sp = BIG + 0x8000;
                (Core::new(arch), Translator::<Armv8m, K>::new().expect("host"), 0_u64)
            });
            let clock = CoreClock::new(Clock::new(Freq::from_hz(160_000_000).expect("hz"), Instant::from_ps(0)));
            let mut seen = vec![];
            for t in 1..=600 / turn { for (core, translator, done) in &mut cores {
                while *done < t * turn {
                    let end = bus.wake(Instant::from_ps(*done * CYCLE), Instant::from_ps(t * turn * CYCLE));
                    let n = clock.clock().first_at_or_after(end) - CycleAt::new(*done);
                    let ran = translator.run(core, &mut bus, Budget { clock, first: CycleAt::new(*done), cycles: n }).cycles.get();
                    *done = if ran == 0 { t * turn } else { *done + ran };
                    // Eager units end the run of the core that is ahead and move, so the core behind reads them early; `AHEAD=1` moves
                    // the lazy ones there, too.
                    if std::env::var_os("AHEAD").is_some() { bus.settle(Instant::from_ps(*done * CYCLE - 1)); }
                }
                seen.push((core.arch().state().r, *done));
            } }
            bus.settle(Instant::from_ps(600 * CYCLE));
            (seen, views(bus.bus()), bus.bus().state().hits)
        };
        let (eager, lazy) = (run(false), run(true));
        if (&eager.0, eager.1) != (&lazy.0, lazy.1) { println!("  two cores: {pad} NOPs, turns of {turn}: first at {:?}, memory {}", eager.0.iter().zip(&lazy.0).position(|(a, b)| a != b), eager.1 == lazy.1); }
        pairs += 1; differ += usize::from((eager.0, eager.1) != (lazy.0, lazy.1)); hits += lazy.2;
    } }
    println!("two cores: {pairs} runs, {differ} differ; {hits} hits");
}
