# rndhalts.py <the design read's rnd.rs of feature 5a2> <out>: its random chips with a BKPT in each handler. One run
# and six slicings, each resumed past every halt to the end; at each halt the stop, the log's length, the agenda's
# head, and the core's state are compared, and the head must lie past the halt.
import sys
s=open(sys.argv[1]).read()
a="put(FLASH + 0x200, &[ldr(0, 4, 0x10), 0x4770]); put(FLASH + 0x240, &[ldr(0, 6, 0), 0x4770]); put(FLASH + 0x280, &[ldr(0, 4, 0xC), 0x4770]);"
assert s.count(a)==1
s=s.replace(a,"put(FLASH + 0x200, &[ldr(0, 4, 0x10), 0xBE00, 0x4770]); put(FLASH + 0x240, &[ldr(0, 6, 0), 0xBE00, 0x4770]); put(FLASH + 0x280, &[ldr(0, 4, 0xC), 0xBE00, 0x4770]);")
i=s.index("#[test] fn rnd()")
s=s[:i]+'''
type At = (Stop, usize, Option<Instant>, String);
fn ran(seed: u64, slice: u64, end: Instant) -> (Vec<At>, CortexM<K>, u64) {
 let (mut m, mut halts, mut t, mut r, mut lacks) = (machine(seed), vec![], 0, seed, 0);
 while t < end.as_ps() {
  t = if slice == 1 { end.as_ps() } else { (t + if slice == 0 { 1 + next(&mut r) % 50_000 } else { slice }).min(end.as_ps()) };
  loop { m.run_until(Instant::from_ps(t)); let Some(stop) = m.stop() else { break };
   if m.bus().head().is_some_and(|head| head <= stop.at) { lacks += 1; }
   halts.push((stop, m.bus().state().log.len(), m.bus().head(), format!("{:?}", m.state())));
   if stop.reason != sim_arch_armv8m::Stop::Halted || stop.pc == 0x0800_0300 { return (halts, m, lacks) }
   m.resume(stop.pc + 2).unwrap(); }
 } (halts, m, lacks) }
fn rnd(from: u64) { let (mut hash, mut n, mut lacks) = (0xcbf29ce484222325u64, 0, 0);
 for seed in from..from + 5 { let end = Instant::from_ps(12_000_000 + seed); let (ha, a, la) = ran(seed, 1, end); n += ha.len(); lacks += la;
  for x in &a.bus().state().log { hash = (hash ^ (x.1 << 8 | u64::from(x.0))).wrapping_mul(0x100000001b3); } hash ^= a.cycles().get();
  for slice in [0u64, 3_125, 6_250, 7_000, 33_333, 250_001] { let (hb, b, _) = ran(seed, slice, end);
   assert_eq!(ha, hb, "seed {seed} slice {slice}"); assert_eq!(a.bus().state().log, b.bus().state().log); assert_eq!(a.bus().view(RAM), b.bus().view(RAM)); assert_eq!(a.state(), b.state()); assert_eq!(a.cycles(), b.cycles()); } }
 println!("hash {from} {hash:x} halts {n} lacks {lacks}"); }
'''+"\n".join(f"#[test] fn rnd{k}() {{ rnd({1+5*k}) }}" for k in range(80))+"\n"
open(sys.argv[2],"w").write(s)
