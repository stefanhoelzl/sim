//! Prototype of feature 6's spike: random programs whose accesses land in, beside, and across the buffers of running
//! channels and of the 2D unit. It prints a hash over every value loaded, every register, every cycle count, and the
//! RAM at the end; the build with lazy transfers must print the eager build's. `rndwatch FIRST LAST [-v]`
use sim::memory::Bus;
use sim::time::{Clock, Freq, Instant};
use sim_engine::Translator;
use sim_model_bench::{BenchMachine, cpu_only::TestMachine};
use sim_model_cortex_m::{CortexM, CortexMConfig};

const FLASH: u32 = 0x0800_0000;
const RAM: u32 = 0x2000_0000;
const DMA: u32 = 0x4040_B000;
/// Where the instructions that overwrite a program's lie: a RAM, whose watch isn't refused.
const CODES: u32 = RAM + 0x6000;

fn next(s: &mut u64) -> u32 {
    *s ^= *s << 13;
    *s ^= *s >> 7;
    *s ^= *s << 17;
    (*s >> 11) as u32
}
fn mov32(rd: u16, v: u32) -> [u16; 4] {
    let h = |top: u16, i: u32| { let i = i as u16; [top | (i >> 11 & 1) << 10 | i >> 12, (i >> 8 & 7) << 12 | rd << 8 | (i & 0xFF)] };
    let [a, b] = h(0xF240, v & 0xFFFF);
    let [c, d] = h(0xF2C0, v >> 16);
    [a, b, c, d]
}
fn machine(seed: u64, flash: bool) -> CortexM<BenchMachine> {
    // With `flash`, a destination and the core's stores may lie in the flash too, whose callback ignores a write.
    let to = if flash { 6 } else { 5 };
    let mut r = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut code: Vec<u16> = Vec::new();
    // r4 a source, r5 a destination, r6 the DMA, r0 the hash, r1 to r3 scratch, r7 5.
    let places = [RAM + 0x4000, RAM + 0x4100, RAM + 0x4180, RAM + 0x4200, RAM + 0x4300, FLASH + 0x8000];
    let reg = |code: &mut Vec<u16>, off: u32, v: u32| { code.extend(mov32(1, v)); code.extend([0xF8C6, 0x1000 | off as u16]); };
    let start = |code: &mut Vec<u16>, r: &mut u64| {
        let ch = next(r) % 3 * 32;
        let size = next(r) % 3;
        let count = 1 + next(r) % 60;
        let off = next(r) % 64 << size;
        reg(code, ch + 4, places[next(r) as usize % 6] + off);
        reg(code, ch + 8, places[next(r) as usize % to] + (next(r) % 64 << size));
        reg(code, ch + 12, count);
        reg(code, ch + 24, next(r) % 70);
        reg(code, ch, 1 | size << 9 | u32::from(next(r) % 5 != 0) << 7 | u32::from(next(r) % 5 != 0) << 8);
    };
    let unit = |code: &mut Vec<u16>, r: &mut u64| {
        let mode = next(r) % 4;
        let (f, b, o) = (next(r) % 2, next(r) % 2, 1);
        reg(code, 0x108, (1 + next(r) % 8) << 16 | (1 + next(r) % 5));
        for k in [0x10C, 0x114, 0x11C] { reg(code, k, places[next(r) as usize % 5] + (next(r) % 32) * 4); reg(code, k + 4, next(r) % 4); }
        reg(code, 0x124, next(r) << 8 ^ next(r));
        reg(code, 0x100, 1 | mode << 4 | f << 8 | b << 9 | o << 10);
    };
    code.extend(mov32(0, 0));
    code.extend(mov32(6, DMA));
    code.push(0x2705);
    for _ in 0..12 {
        for _ in 0..1 + next(&mut r) % 2 { if next(&mut r) % 4 == 0 { unit(&mut code, &mut r) } else { start(&mut code, &mut r) } }
        code.extend(mov32(4, places[next(&mut r) as usize % 6]));
        code.extend(mov32(5, places[next(&mut r) as usize % to]));
        for _ in 0..next(&mut r) % 40 {
            let (n, imm) = (4 + next(&mut r) % 2, next(&mut r) % 260);
            let (n16, i16) = (n as u16, imm as u16);
            let mut loaded = 0;
            match next(&mut r) % 16 {
                0 => { code.extend([0xF8D0 | n16, 0x1000 | i16]); loaded = 1; } // ldr.w r1, [rn, #imm], unaligned too
                1 => { code.extend([0xF8B0 | n16, 0x1000 | i16]); loaded = 1; }
                2 => { code.extend([0xF890 | n16, 0x1000 | i16]); loaded = 1; }
                3 => { code.extend([0xF8C5, i16]); }
                4 => { code.extend([0xF8A5, i16]); }
                5 => { code.extend([0xF885, i16]); }
                6 => { code.extend([0xF100 | n16, 0x0100 | (i16 & 0x7C)]); code.push(0xC90E); loaded = 3; } // add r1, rn, #; ldm r1, {r1-r3}
                7 => { code.extend([0xF105, 0x0100 | (i16 & 0x7C)]); code.push(0xC10D); } // stm r1!, {r0, r2, r3}
                8 => { code.extend([0xE9D0 | n16, 0x1200 | (i16 & 0x3F)]); loaded = 2; } // ldrd r1, r2
                9 => { code.extend([0xF8D6, 0x1000 | [4, 8, 12, 16, 36, 40, 44, 48][next(&mut r) as usize % 8]]); loaded = 1; } // a channel's register
                10 => { let ch = next(&mut r) % 3 * 32; code.extend([0x2100, 0xF8C6, 0x1000 | ch as u16]); } // a stop
                11 => { code.extend([0xF8D6, 0x1000 | 0x104]); loaded = 1; }
                12 => { code.push(if next(&mut r) % 3 == 0 { 0xBE01 } else { 0xBF00 }); } // a halt in the middle, or a NOP
                13 if next(&mut r) % 4 == 0 => start(&mut code, &mut r),
                _ => { code.extend([0xFBB0, 0xF2F7]); } // udiv r2, r0, r7: time
            }
            for k in 1..=loaded { code.extend([0x4040 | k << 3, 0x41F8, 0x3001 + k]); } // eors r0, rk; rors r0, r7; adds
        }
    }
    // The transfers end, then a halt.
    code.extend(mov32(1, 2000));
    code.extend([0x3901, 0xD1FD, 0xBE00, 0xE7FE]);
    let clock = Freq::from_hz(160_000_000).expect("hz");
    let mut bus = Bus::<BenchMachine>::new(BenchMachine::reset(clock));
    let f = bus.view_mut(FLASH).expect("flash");
    let mut put = |a: usize, h: &[u16]| for (i, x) in h.iter().enumerate() { f[a + 2 * i..a + 2 * i + 2].copy_from_slice(&x.to_le_bytes()); };
    for (i, x) in [RAM + 0x2000, FLASH + 0x401].iter().enumerate() { put(4 * i, &[*x as u16, (x >> 16) as u16]); }
    assert!(code.len() < 0x3C00, "{}", code.len());
    put(0x400, &code);
    let mut fill = |addr: u32, len: usize| for b in &mut bus.view_mut(addr).expect("view")[(addr & 0xFFFF) as usize..][..len] { *b = next(&mut r) as u8; };
    fill(FLASH + 0x8000, 0x400);
    fill(RAM + 0x4000, 0x800);
    let _: Clock = Clock::new(clock, Instant::from_ps(0));
    CortexM::new(CortexMConfig { vtor: FLASH, halting_debug: true }, bus, Translator::new().expect("host"))
}
/// A program in RAM whose own instructions a channel overwrites while it runs: `ADDS r0, #k` over `ADDS r0, #k`.
fn code_machine(seed: u64) -> CortexM<BenchMachine> {
    let mut r = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let at = RAM + 0x4000;
    let reg = |code: &mut Vec<u16>, off: u32, v: u32| { code.extend(mov32(1, v)); code.extend([0xF8C6, 0x1000 | off as u16]); };
    let mut code: Vec<u16> = Vec::new();
    let soft = |code: &mut Vec<u16>, r: &mut u64| {
        while code.len() % 2 != 0 { code.push(0xBF00); }
        let (from, len) = (code.len() as u32, 2 * (4 + next(r) % 30));
        for _ in 0..len { code.push(if next(r) % 5 == 0 { 0x41F8 } else { 0x3000 | (next(r) & 0xFF) as u16 }); }
        (from, len)
    };
    let mut places = Vec::new();
    // The regions first, so that each start knows them all: laid out twice, the second time with the final places.
    let layout = |places: &Vec<(u32, u32)>, r: &mut u64| {
        let (mut code, mut found) = (Vec::new(), Vec::new());
        for _ in 0..4 {
            found.push(soft(&mut code, r));
            for ch in 0..next(r) % 3 {
                let (from, len) = *places.get(next(r) as usize % places.len().max(1)).unwrap_or(&(0, 4));
                let word = next(r) % 2;
                let count = 1 + next(r) % (len >> word);
                let skip = next(r) % ((len >> word) - count + 1);
                reg(&mut code, ch * 32 + 4, CODES + (next(r) % 64) * 4);
                reg(&mut code, ch * 32 + 8, at + (from + (skip << word)) * 2);
                reg(&mut code, ch * 32 + 12, count);
                reg(&mut code, ch * 32, 1 | (1 + word) << 9 | 3 << 7);
            }
            if next(r) % 3 == 0 { code.extend([0x4968, 0x4048]); } // ldr r1, [pc, #416]; eors r0, r1: a load from the code
        }
        (code, found)
    };
    let state = r;
    for _ in 0..3 { r = state; (code, places) = layout(&places, &mut r); }
    code.push(0x3D01); // subs r5, #1
    let back = -(code.len() as i32) - 2;
    code.extend([0xF040 | ((back >> 31 & 1) as u16) << 10 | (back >> 11 & 0x3F) as u16, 0x8000 | ((back >> 17 & 1) as u16) << 13 | ((back >> 18 & 1) as u16) << 11 | (back & 0x7FF) as u16]); // bne.w
    code.extend(mov32(1, 800));
    code.extend([0x3901, 0xD1FD, 0xBE00, 0xE7FE]);
    let mut boot = [&mov32(0, 0)[..], &mov32(6, DMA), &mov32(5, 6), &mov32(1, at | 1), &[0x2705, 0x4708]].concat();
    boot.push(0xE7FE);
    let mut bus = Bus::<BenchMachine>::new(BenchMachine::reset(Freq::from_hz(160_000_000).expect("hz")));
    let mut put = |addr: u32, h: &[u16]| { let v = bus.view_mut(addr).expect("view"); let a = (addr & 0xFFFF) as usize; for (i, x) in h.iter().enumerate() { v[a + 2 * i..a + 2 * i + 2].copy_from_slice(&x.to_le_bytes()); } };
    for (i, x) in [RAM + 0x2000, FLASH + 0x401].iter().enumerate() { put(FLASH + 4 * i as u32, &[*x as u16, (x >> 16) as u16]); }
    put(FLASH + 0x400, &boot);
    let table: Vec<u16> = (0..0x400).map(|_| if next(&mut r) % 5 == 0 { 0x41F8 } else { 0x3000 | (next(&mut r) & 0xFF) as u16 }).collect();
    put(CODES, &table);
    assert!(code.len() < 0x400);
    put(at, &code);
    CortexM::new(CortexMConfig { vtor: FLASH, halting_debug: true }, bus, Translator::new().expect("host"))
}
/// Runs to `t`, and past each halt in the middle, `BKPT #1`, as a debugger does; the state at each halt into `seen`.
fn run(c: &mut CortexM<BenchMachine>, t: Instant, seen: &mut impl FnMut(&CortexM<BenchMachine>)) {
    loop {
        c.run_until(t);
        let Some(stop) = c.stop() else { return };
        if c.bus().fetch(stop.pc, sim::memory::Width::W16) != Ok(0xBE01) { return; }
        seen(c);
        c.resume(stop.pc + 2).expect("halted");
    }
}
fn main() {
    if let Ok(off) = std::env::var("OFF") { sim::memory::watch::OFF.store(1 << off.parse::<u32>().expect("a rule"), std::sync::atomic::Ordering::Relaxed); }
    let args: Vec<String> = std::env::args().collect();
    let (first, last) = (args[1].parse::<u64>().expect("n"), args[2].parse::<u64>().expect("n"));
    let of = match args.get(3).map(String::as_str) { Some("code") => code_machine, Some("flash") => |seed| machine(seed, true), _ => |seed| machine(seed, false) };
    let (mut all, mut hits, mut sets, mut refused, mut demoted, mut bad) = (0xcbf2_9ce4_8422_2325_u64, 0, 0, 0, 0, 0);
    let mut halted = 0;
    let end = 6_250 * 400_000;
    if args.last().is_some_and(|a| a == "trace") {
        let mut c = of(first);
        for k in 1..6_000_u64 {
            c.run_until(Instant::from_ps(6_250 * k));
            let v = c.bus().view(RAM).expect("ram");
            let pc = c.state().pc;
            let a = (pc.wrapping_sub(RAM) as usize).min(0x4FF0);
            println!("{} {pc:x} {:x} {:x} {:x} {}", c.cycles().get(), c.state().r[0], c.state().r[1], u32::from_le_bytes([v[a], v[a + 1], v[a + 2], v[a + 3]]), "");
            if c.stop().is_some() { break; }
        }
        return;
    }
    for seed in first..=last {
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        let mut mix = |x: u64| hash = (hash ^ x).wrapping_mul(0x0100_0000_01b3);
        let mut a = of(seed);
        let sum = |c: &CortexM<BenchMachine>| {
            let mut out = vec![c.cycles().get(), c.stop().is_some() as u64, u64::from(c.state().pc)];
            out.extend(c.state().r.iter().map(|&x| u64::from(x)));
            out.extend(c.bus().view(RAM).expect("ram")[0x4000..0x4800].iter().map(|&x| u64::from(x)));
            out.push(u64::from(c.bus().state().dma_lines()));
            out
        };
        let mut halts = Vec::new();
        run(&mut a, Instant::from_ps(end), &mut |c| halts.push(sum(c)));
        halted += halts.len();
        halts.iter().flatten().for_each(|&x| mix(x));
        let whole = sum(&a);
        whole.iter().for_each(|&x| mix(x));
        let (w_sets, w_hits, w_refused) = a.bus().watch_counts();
        hits += w_hits; sets += w_sets; refused += w_refused; demoted += a.bus().state().dma_demoted();
        let mut r = seed;
        let mut b = of(seed);
        let mut t = 0;
        let mut again = Vec::new();
        while t < end && b.stop().is_none() { t = (t + 1 + u64::from(next(&mut r)) % 60_000).min(end); run(&mut b, Instant::from_ps(t), &mut |c| again.push(sum(c))); all = sum(&b).iter().fold(all, |all, &x| (all ^ x).wrapping_mul(0x0100_0000_01b3)); }
        if sum(&b) != whole || again != halts { bad += 1; println!("seed {seed}: sliced differs"); }
        if args.last().is_some_and(|a| a == "-v") { println!("{seed} {hash:x} {} hits {} sets {}", whole[0], w_hits, w_sets); }
        all = (all ^ hash).wrapping_mul(0x0100_0000_01b3);
    }
    println!("hash {all:x} hits {hits} sets {sets} refused {refused} demoted {demoted} halts {halted} sliced differently {bad}");
}
