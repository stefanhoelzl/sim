#![allow(warnings, clippy::all)]
use sim::memory::*;
use sim::signal::{Change, Input, Level, Output};
use sim::time::{Clock, Freq, Instant, SimDuration};
use sim_engine::Translator;
use sim_model_bench::memory::{Flash as Rom, Ram};
use sim_model_cortex_m::*;
const FLASH: u32 = 0x0800_0000; const RAM: u32 = 0x2000_0000; const RAMS: u32 = 0x1_0000; const CODE: u32 = RAM + 0x400;
const DEV: u32 = 0x4000_0000; const N: usize = 40;
#[derive(Clone, Debug, PartialEq)]
struct T { flash: Rom<0x1000>, ram: Ram<RAMS>, rng: u64, steps: u32, adds: Vec<u32>, line: Output<Level>, lines: Lines, clock: Input<Clock>, log: Vec<(u32, u64, u32)>, }
fn next(s: &mut u64) -> u64 { *s ^= *s << 13; *s ^= *s >> 7; *s ^= *s << 17; *s >> 3 }
struct Dv; impl MemoryView for Dv { const SIZE: u32 = 0x40; const BACKED: u32 = 0;
 const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 0x40, read: true, write: true }];
 fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> { Err(BusFault::new()) }
 fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> { Err(BusFault::new()) } }
struct K;
impl Chip for K { type State = T;
 const TARGETS: &'static [Target<T>] = &[
  Target { base: FLASH, shape: Shape::of::<Rom<0x1000>>(), read: |t, v, a| sim::memory::read(&mut t.flash, v, a), write: |t, v, a, x| sim::memory::write(&mut t.flash, v, a, x) },
  Target { base: RAM, shape: Shape::of::<Ram<RAMS>>(), read: |t, v, a| sim::memory::read(&mut t.ram, v, a), write: |t, v, a, x| sim::memory::write(&mut t.ram, v, a, x) },
  Target { base: DEV, shape: Shape::of::<Dv>(),
   read: |t, v, a| { let at: Instant = a.instant().into(); t.log.push((a.offset(), at.as_ps(), 0));
     let r = next(&mut t.rng); if r % 3 != 0 { v.wake_at(Some(at + SimDuration::from_ps(if r % 2 == 0 { 0 } else { (r >> 8) % 60_000 }))) }
     if r % 11 == 0 { t.line.set(Level::High) }
     if a.offset() >= 0x20 { Err(BusFault::new()) } else { Ok(r as u32) } },
   write: |t, v, a, x| { let at: Instant = a.instant().into(); t.log.push((0x80 | a.offset(), at.as_ps(), x)); if a.offset() == 4 { t.line.set(Level::Low) } if a.offset() == 0xC { t.line.set(Level::High); let r = next(&mut t.rng); if r % 2 == 0 { v.wake_at(Some(at + SimDuration::from_ps((r >> 8) % 3 * 7000))) } return Err(BusFault::new()) } Ok(()) } } ];
 const MASTERS: &'static [Master<T>] = &[Master { target: DEV, wake: |t, v, at| { t.steps = (next(&mut t.rng) % 4) as u32; if t.steps == 3 { v.wake_at(Some(at + SimDuration::from_ps(1 + next(&mut t.rng) % 30_000))) } step(t) },
   answer: |t, _, at, a| { t.log.push((0x100, at.as_ps(), 0)); step(t) } }];
 const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Line<L0>>()];
}
fn step(t: &mut T) -> Option<Step> { if t.steps == 0 { return None } t.steps -= 1; let r = next(&mut t.rng); let a = t.adds[(r % t.adds.len() as u64) as usize]; Some(Step::Write(Transfer::new(a, Width::W16).unwrap(), 0x3700 | (r as u32 >> 8) % 256)) }
struct L0; impl Interrupt<K> for L0 { const NUMBER: u16 = 0; const FROM: Option<u32> = Some(DEV); const OUTPUT: fn(&T) -> &Output<Level> = |t| &t.line; }
impl CortexMChip for K { const CLOCK: fn(&T) -> &Input<Clock> = |t| &t.clock; const INTERRUPTS: u16 = 1; const LINES: Option<fn(&mut T) -> &mut Lines> = Some(|t| &mut t.lines); }
fn mov32(rd: u16, v: u32) -> [u16; 4] { let h = |top: u16, i: u32| { let i = i as u16; [top | (i >> 11 & 1) << 10 | i >> 12, (i >> 8 & 7) << 12 | rd << 8 | (i & 0xFF)] }; let [a, b] = h(0xF240, v & 0xFFFF); let [c, d] = h(0xF2C0, v >> 16); [a, b, c, d] }
const fn ldr(t: u16, n: u16, i: u16) -> u16 { 0x6800 | (i / 4) << 6 | n << 3 | t }
const fn st(t: u16, n: u16, i: u16) -> u16 { 0x6000 | (i / 4) << 6 | n << 3 | t }
fn machine(seed: u64) -> CortexM<K> {
 let c = Clock::new(Freq::from_hz(160_000_000).unwrap(), Instant::from_ps(0)); let mut r = seed.wrapping_mul(0x9E3779B97F4A7C15) | 1;
 let (mut body, mut adds) = (vec![], vec![]);
 while body.len() < N { match next(&mut r) % 16 { 0..=5 => { adds.push(CODE + 2 * body.len() as u32); body.push(0x3700 | (body.len() as u16 + 1)) }
   6 | 7 => body.push(ldr(0, 4, 0x10)), 8 => body.push(ldr(0, 4, 0x20)), 9 => body.push(ldr(0, 5, 0)), 10 => body.push(ldr(0, 6, 0)), 11 => body.push(0xCC03) /* ldm r4!,{r0,r1} */,
   12 => { body.push(st(7, 4, 0)) } 13 => { if let Some(a) = adds.last() { body.push(0x8000 | ((a - CODE) as u16 / 2) << 6 | 1 << 3 | 3) } } 14 => body.push(0x3B01 & 0xFFFF | 0) , _ => body.push(st(7, 4, 12)) }
   if body.last() == Some(&0xCC03) { body.push(0x3C08) } if body.last() == Some(&0x3B01) { body.pop(); body.push(0x2300 | 0); body.pop(); } }
 if adds.is_empty() { adds.push(RAM + 0x3000) }
 body.push(st(7, 4, 0)); body.push(0xE000 | ((-(body.len() as i32) - 2) as u16 & 0x7FF));
 let mut bus = Bus::<K>::new(T { flash: Rom, ram: Ram, rng: r, steps: 0, adds, line: Output::new(Level::Low), lines: Lines::new(), clock: Input::new(c), log: vec![] });
 let mut f = vec![0u8; 0x1000];
 let mut put = |f: &mut [u8], a: usize, h: &[u16]| for (i, x) in h.iter().enumerate() { let p = a + 2 * i; f[p..p + 2].copy_from_slice(&x.to_le_bytes()); };
 let words: Vec<u32> = (0..17).map(|n| match n { 0 => RAM + 0x8000, 1 => FLASH + 0x101, 16 => FLASH + 0x201, _ => FLASH + 0x301 }).collect();
 for (i, x) in words.iter().enumerate() { put(&mut f, 4 * i, &[*x as u16, (x >> 16) as u16]); }
 let mut code = [&mov32(4, DEV)[..], &mov32(2, 0xE000_E100), &mov32(5, 0x6000_0000), &mov32(6, RAM + RAMS - 2), &mov32(1, CODE), &mov32(3, 1), &[st(3, 2, 0)], &mov32(3, 0x3755), &mov32(2, CODE | 1), &[0x2700, 0x4710]].concat();
 put(&mut f, 0x100, &code);
 put(&mut f, 0x200, &[st(7, 4, 4), 0x4770]);
 put(&mut f, 0x300, &[0x9806, 0x3002, 0x9006, 0x4770]);
 bus.view_mut(FLASH).unwrap().copy_from_slice(&f);
 let v = bus.view_mut(RAM).unwrap(); put(v, 0x400, &body);
 CortexM::new(CortexMConfig { vtor: FLASH, halting_debug: true }, bus, Translator::new().unwrap()) }
#[test] fn loads() { println!("READS_CHANGE {}", Bus::<K>::READS_CHANGE); let (mut hash, mut tot, mut stops, mut kinds) = (0xcbf29ce484222325u64, 0, 0, [0; 5]);
 for seed in 1..=std::env::var("SEEDS").map_or(600u64, |s| s.parse().unwrap()) { let end = Instant::from_ps(6_250 * 3000);
  let mut a = machine(seed); let ra = a.run_until(end); if a.stop().is_some() { stops += 1; println!("{seed} {:?}", a.stop()) }
  let s = a.bus().state(); for x in &s.log { hash = (hash ^ (x.1 << 20 ^ u64::from(x.0) << 32 ^ u64::from(x.2))).wrapping_mul(0x100000001b3); kinds[match x.0 { 0x100 => 0, 0x20.. if x.0 < 0x80 => 1, 0x80.. => 2, _ => 3 }] += 1; } hash ^= a.cycles().get(); tot += s.log.len();
  for slice in [6_250u64, 0, 43_750] { let mut b = machine(seed); let (mut t, mut r) = (0, seed);
   while t < end.as_ps() && b.stop().is_none() { t = (t + if slice == 0 { 1 + next(&mut r) % 50_000 } else { slice }).min(end.as_ps()); b.run_until(Instant::from_ps(t)); }
   let (x, y) = (a.bus().state(), b.bus().state()); let k = x.log.iter().zip(&y.log).position(|(p, q)| p != q);
   assert!(k.is_none() && x.log.len() == y.log.len(), "seed {seed} slice {slice}: {k:?} {} {}", x.log.len(), y.log.len());
   assert_eq!((a.cycles(), a.state()), (b.cycles(), b.state()), "seed {seed} {slice}"); assert_eq!(a.bus().view(RAM), b.bus().view(RAM)); } }
 println!("hash {hash:x} log {tot} stops {stops} kinds {kinds:?}"); }
