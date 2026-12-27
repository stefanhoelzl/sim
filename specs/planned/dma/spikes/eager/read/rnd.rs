#![allow(warnings, clippy::all)]
use sim::memory::*;
use sim::signal::{Change, Input, Level, Output};
use sim::time::{Clock, Freq, Instant, SimDuration};
use sim_engine::Translator;
use sim_model_bench::memory::{Flash as Rom, Ram};
use sim_model_cortex_m::*;
const FLASH: u32 = 0x0800_0000; const RAM: u32 = 0x2000_0000; const RAMS: u32 = 0x1_0000;
const DEV: u32 = 0x4000_0000; const MOD: u32 = 0x4000_1000;
#[derive(Clone, Debug, PartialEq)]
struct T { flash: Rom<0x1000>, ram: Ram<RAMS>, rng: u64, mrng: u64, left: u32, steps: u32,
  line: Output<Level>, line1: Output<Level>, start: Output<Level>, started: Input<Level>, cout: Output<Clock>,
  lines: Lines, clock: Input<Clock>, log: Vec<(u8, u64)>, rounds: u64, cr: std::cell::Cell<u64> }
fn next(s: &mut u64) -> u64 { *s ^= *s << 13; *s ^= *s >> 7; *s ^= *s << 17; *s >> 3 }
struct Dv; impl MemoryView for Dv { const SIZE: u32 = 0x20; const BACKED: u32 = 0;
 const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 0x20, read: true, write: true }];
 fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> { Err(BusFault::new()) }
 fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> { Err(BusFault::new()) } }
fn ck(i: u64, at: Instant) -> Clock { Clock::new(Freq::from_hz([160_000_000, 100_000_000, 48_000_000, 7_000_001][i as usize % 4]).unwrap(), at) }
struct K;
impl Chip for K { type State = T;
 const TARGETS: &'static [Target<T>] = &[
  Target { base: FLASH, shape: Shape::of::<Rom<0x1000>>(), read: |t, v, a| sim::memory::read(&mut t.flash, v, a), write: |t, v, a, x| sim::memory::write(&mut t.flash, v, a, x) },
  Target { base: RAM, shape: Shape::of::<Ram<RAMS>>(), read: |t, v, a| sim::memory::read(&mut t.ram, v, a), write: |t, v, a, x| sim::memory::write(&mut t.ram, v, a, x) },
  Target { base: DEV, shape: Shape::of::<Dv>(),
   read: |t, v, a| { let at: Instant = a.instant().into(); t.log.push((a.offset() as u8, at.as_ps()));
     match a.offset() { 0x10 => t.line.set(Level::Low), 0x14 => { t.line.set(Level::Low); return Err(BusFault::new()) } , 0x18 => t.line.set(Level::High), _ => {} } Ok(t.log.len() as u32) },
   write: |t, v, a, x| { let at: Instant = a.instant().into(); t.log.push((0x40 | a.offset() as u8, at.as_ps()));
     match a.offset() { 0 => v.wake_at(Some(at + SimDuration::from_ps(x.into()))), 4 => t.line.set(Level::High), 8 => { t.line.set(Level::High); return Err(BusFault::new()) }, 0xC => { t.line.set(Level::High); t.line.set(Level::Low) } , _ => t.line.set(Level::Low) } Ok(()) } },
  Target { base: MOD, shape: Shape::of::<Dv>(),
   read: |t, v, a| { let at: Instant = a.instant().into(); t.log.push((0x80 | a.offset() as u8, at.as_ps())); t.line1.set(Level::Low); Ok(3) },
   write: |t, v, a, x| { let at: Instant = a.instant().into(); t.log.push((0xC0 | a.offset() as u8, at.as_ps())); v.wake_at(Some(at + SimDuration::from_ps(x.max(1).into()))); Ok(()) } } ];
 const MODELS: &'static [Model<T>] = &[Model { target: MOD, wake: |t, v, at| {
   t.log.push((1, at.as_ps())); let r = next(&mut t.rng);
   match r % 12 { 0 | 1 => t.line1.set(Level::High), 2 => t.line1.set(Level::Low), 3 => { t.line1.set(Level::High); t.line1.set(Level::Low) }
     4 | 5 => t.start.set(Level::High), 6 => t.start.set(Level::Low), 7 => t.cout.set(ck(r >> 8, at)), _ => {} }
   let d = match (r >> 16) % 4 { 0 => 1 + (r >> 20) % 10, 1 => 6250 * (1 + (r >> 20) % 40), 2 => 1 + (r >> 20) % 7000, _ => 1 + (r >> 20) % 400_000 };
   v.wake_at(Some(at + SimDuration::from_ps(d))); } }];
 const MASTERS: &'static [Master<T>] = &[Master { target: DEV, wake: |t, v, at| {
   t.log.push((2, at.as_ps())); let r = next(&mut t.mrng); t.steps = (r % 4) as u32;
   if (r >> 4) % 4 != 0 { v.wake_at(Some(at + SimDuration::from_ps(1 + (r >> 8) % 90_000))); } else { v.wake_at(None) }
   if (r >> 30) % 9 == 0 { t.line.set(Level::High) }
   step(t) }, answer: |t, _, at, a| { t.log.push((if a.is_err() { 4 } else { 3 }, at.as_ps())); if t.steps == 0 { None } else { t.steps -= 1; if t.steps == 0 && next(&mut t.mrng) % 5 == 0 { t.line.set(Level::High) } step(t) } } }];
 const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Line<L0>>(), Connection::of::<Line<L1>>(), Connection::of::<Start>(), Connection::of::<Ck>()];
}
fn step(t: &mut T) -> Option<Step> { if t.steps == 0 { return None } let r = next(&mut t.mrng); let w = |a| Transfer::new(a, Width::W32).unwrap();
 Some(match r % 12 { 0 => Step::Write(w(DEV + 4), 1), 1 => Step::Write(w(DEV + 8), 1), 2 => Step::Write(w(DEV + 0x1C), 0), 3 => Step::Write(w(DEV + 0xC), 0), 4 => Step::Read(w(DEV + 0x14)), 5 => Step::Read(w(0x6000_0000)), 6 => Step::Read(w(MOD)), 7 => Step::Write(w(MOD), 1 + (r as u32 >> 8) % 9999),
  _ => Step::Write(w(RAM + 0x100 + (r as u32 >> 8) % 64 * 4), r as u32) }) }
struct L0; impl Interrupt<K> for L0 { const NUMBER: u16 = 0; const FROM: Option<u32> = Some(DEV); const OUTPUT: fn(&T) -> &Output<Level> = |t| &t.line; }
struct L1; impl Interrupt<K> for L1 { const NUMBER: u16 = 1; const FROM: Option<u32> = Some(MOD); const OUTPUT: fn(&T) -> &Output<Level> = |t| &t.line1; }
struct Start; impl Connect<K> for Start { type Value = Level; const FROM: Option<u32> = Some(MOD); const TO: Option<u32> = Some(DEV);
 const OUTPUT: fn(&T) -> &Output<Level> = |t| &t.start; const INPUT: fn(&mut T) -> &mut Input<Level> = |t| &mut t.started;
 const REACTION: fn(&mut T, &mut View<'_>, Change<Level>) = |t, v, c| { v.wake_at(Some(c.at)); }; }
struct Ck; impl Connect<K> for Ck { type Value = Clock; const FROM: Option<u32> = Some(MOD);
 const OUTPUT: fn(&T) -> &Output<Clock> = |t| &t.cout; const INPUT: fn(&mut T) -> &mut Input<Clock> = |t| &mut t.clock; }
impl CortexMChip for K { const CLOCK: fn(&T) -> &Input<Clock> = |t| { t.cr.set(t.cr.get() + 1); &t.clock }; const INTERRUPTS: u16 = 2; const LINES: Option<fn(&mut T) -> &mut Lines> = Some(|t| { t.rounds += 1; &mut t.lines }); }
fn mov32(rd: u16, v: u32) -> [u16; 4] { let h = |top: u16, i: u32| { let i = i as u16; [top | (i >> 11 & 1) << 10 | i >> 12, (i >> 8 & 7) << 12 | rd << 8 | (i & 0xFF)] }; let [a, b] = h(0xF240, v & 0xFFFF); let [c, d] = h(0xF2C0, v >> 16); [a, b, c, d] }
const fn ldr(t: u16, n: u16, i: u16) -> u16 { 0x6800 | (i / 4) << 6 | n << 3 | t }
const fn st(t: u16, n: u16, i: u16) -> u16 { 0x6000 | (i / 4) << 6 | n << 3 | t }
fn machine(seed: u64) -> CortexM<K> {
 let c = ck(0, Instant::from_ps(0));
 let mut bus = Bus::<K>::new(T { flash: Rom, ram: Ram, rng: seed.wrapping_mul(0x9E3779B97F4A7C15) | 1, mrng: seed.wrapping_mul(0xD1342543DE82EF95) | 1, left: 0, steps: 0, line: Output::new(Level::Low), line1: Output::new(Level::Low), start: Output::new(Level::Low), started: Input::new(Level::Low), cout: Output::new(c), lines: Lines::new(), clock: Input::new(c), log: vec![], rounds: 0, cr: std::cell::Cell::new(0) });
 let mut f = vec![0u8; 0x1000];
 let mut put = |a: u32, h: &[u16]| for (i, x) in h.iter().enumerate() { let p = (a - FLASH) as usize + 2 * i; f[p..p + 2].copy_from_slice(&x.to_le_bytes()); };
 let mut w = |a: u32, x: u32| put(a, &[x as u16, (x >> 16) as u16]);
 for n in 2..16 { w(FLASH + 4 * n, 0x0800_0301) } w(FLASH, RAM + 0x8000); w(FLASH + 4, FLASH + 0x101); w(FLASH + 60, FLASH + 0x281); w(FLASH + 64, FLASH + 0x201); w(FLASH + 68, FLASH + 0x241);
 put(FLASH + 0x300, &[0xBE00]);
 let mut code = [&mov32(4, DEV)[..], &mov32(2, 0xE000_E100), &mov32(5, 0xE000_E010), &mov32(6, MOD)].concat();
 code.extend([0x2303, st(3, 2, 0), 0x2000 | (40 + (seed % 200) as u16), st(0, 5, 4), st(0, 5, 8), 0x2007]);
 if seed % 3 != 0 { code.push(st(0, 5, 0)); }
 if seed % 5 == 0 { code.push(0xB672); }
 code.extend([st(3, 6, 0), st(3, 4, 0)]);
 code.push(if seed % 2 == 0 { 0xBF30 } else { 0xBF20 });
 if seed % 5 == 0 { code.extend([ldr(0, 4, 0x10), ldr(0, 6, 0)]); if seed % 10 == 0 { code.extend([st(3, 2, 0), 0xF8C2, 0x3080]); } }
 let n = code.len(); let mut at = n; while code[at - 1] & 0xFFEF != 0xBF20 { at -= 1 } at -= 1;
 code.push(ldr(0, 4, 0xC)); code.push(0xE000 | ((at as i32 - (code.len() as i32 + 2)) as u16 & 0x7FF));
 put(FLASH + 0x100, &code);
 put(FLASH + 0x200, &[ldr(0, 4, 0x10), 0x4770]); put(FLASH + 0x240, &[ldr(0, 6, 0), 0x4770]); put(FLASH + 0x280, &[ldr(0, 4, 0xC), 0x4770]);
 bus.view_mut(FLASH).unwrap().copy_from_slice(&f);
 CortexM::new(CortexMConfig { vtor: FLASH, halting_debug: true }, bus, Translator::new().unwrap()) }
#[test] fn rnd() { let mut crs = 0; let mut hash = 0xcbf29ce484222325u64; let (mut tot, mut wakes, mut rounds, mut stops) = (0, 0, 0, 0);
 for seed in 1..=400u64 { let end = Instant::from_ps(12_000_000 + seed);
  let mut a = machine(seed); let ra = a.run_until(end); if a.stop().is_some() { stops += 1 }
  let s = a.bus().state(); for x in &s.log { hash = (hash ^ (x.1 << 8 | u64::from(x.0))).wrapping_mul(0x100000001b3); } hash ^= a.cycles().get(); tot += s.log.len(); wakes += s.log.iter().filter(|x| x.0 == 1 || x.0 == 2).count(); rounds += s.rounds; crs += s.cr.get();
  for slice in [0u64, 3_125, 6_250, 7_000, 33_333, 250_001] { let mut b = machine(seed); let mut t = 0; let mut r = seed; let mut rb = Instant::from_ps(0);
   while t < end.as_ps() && b.stop().is_none() { t = (t + if slice == 0 { 1 + next(&mut r) % 50_000 } else { slice }).min(end.as_ps()); rb = b.run_until(Instant::from_ps(t)); }
   let (x, y) = (a.bus().state(), b.bus().state());
   let k = x.log.iter().zip(&y.log).position(|(p, q)| p != q);
   assert!(k.is_none() && x.log.len() == y.log.len(), "seed {seed} slice {slice}: {k:?} {} {} {:?} {:?}", x.log.len(), y.log.len(), &x.log[k.unwrap_or(1).max(3) - 3..][..5], &y.log[k.unwrap_or(1).max(3) - 3..][..5]);
   assert_eq!((a.cycles(), a.stop(), ra), (b.cycles(), b.stop(), if a.stop().is_some() { ra } else { rb }), "seed {seed} {slice}");
   assert_eq!(a.bus().view(RAM), b.bus().view(RAM)); assert_eq!(format!("{:?}{:?}{:?}{:?}", x.lines, x.clock, x.line, x.line1), format!("{:?}{:?}{:?}{:?}", y.lines, y.clock, y.line, y.line1)); assert_eq!(a.bus().head(), b.bus().head()); assert_eq!(a.state(), b.state(), "seed {seed}"); } }
 println!("hash {hash:x} log {tot} wakes {wakes} linescalls {rounds} clockcalls {crs} stops {stops}"); }
