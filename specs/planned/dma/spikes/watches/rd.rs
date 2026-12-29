//! Design read's cases.
use sim::memory::Bus;
use sim::time::{Freq, Instant};
use sim_engine::Translator;
use sim_model_bench::{BenchMachine, cpu_only::TestMachine};
use sim_model_cortex_m::{CortexM, CortexMConfig};
const FLASH: u32 = 0x0800_0000;
const RAM: u32 = 0x2000_0000;
const DMA: u32 = 0x4040_B000;
fn mov32(rd: u16, v: u32) -> [u16; 4] {
    let h = |top: u16, i: u32| { let i = i as u16; [top | (i >> 11 & 1) << 10 | i >> 12, (i >> 8 & 7) << 12 | rd << 8 | (i & 0xFF)] };
    let [a, b] = h(0xF240, v & 0xFFFF);
    let [c, d] = h(0xF2C0, v >> 16);
    [a, b, c, d]
}
fn machine(code: &[u16], handler: &[u16], sp: u32) -> CortexM<BenchMachine> {
    let mut bus = Bus::<BenchMachine>::new(BenchMachine::reset(Freq::from_hz(160_000_000).expect("hz")));
    let f = bus.view_mut(FLASH).expect("flash");
    let mut put = |a: usize, h: &[u16]| for (i, x) in h.iter().enumerate() { f[a + 2 * i..a + 2 * i + 2].copy_from_slice(&x.to_le_bytes()); };
    for i in 0..64 { let x = if i == 0 { sp } else if i == 1 { FLASH + 0x401 } else { FLASH + 0x201 }; put(4 * i, &[x as u16, (x >> 16) as u16]); }
    put(0x200, handler);
    put(0x400, code);
    for i in 0..0x400 { f[0x8000 + i] = (i * 7 + 1) as u8; }
    CortexM::new(CortexMConfig { vtor: FLASH, halting_debug: true }, bus, Translator::new().expect("host"))
}
fn start(count: u32, dst: u32) -> Vec<u16> {
    let mut c: Vec<u16> = mov32(6, DMA).to_vec();
    for (off, v) in [(4, FLASH + 0x8000), (8, dst), (12, count), (24, 0), (0, 1 | 2 << 9 | 3 << 7)] { c.extend(mov32(1, v)); c.extend([0xF8C6, 0x1000 | off as u16]); }
    c
}
fn sum(c: &CortexM<BenchMachine>) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    let mut m = |x: u64| h = (h ^ x).wrapping_mul(0x0100_0000_01b3);
    m(c.cycles().get()); c.state().r.iter().for_each(|&x| m(u64::from(x)));
    c.bus().view(RAM).expect("ram")[..0x8000].iter().for_each(|&x| m(u64::from(x)));
    h
}
fn main() {
    if let Ok(off) = std::env::var("OFF") { sim::memory::watch::OFF.store(1 << off.parse::<u32>().expect("a rule"), std::sync::atomic::Ordering::Relaxed); }
    let which = std::env::args().nth(1).expect("which");
    let end = Instant::from_ps(6_250 * 20_000);
    match which.as_str() {
        // A halt n instructions after a start: the words of the output that host code sees at the halt.
        "halt" => for n in 0..24 {
            let mut c = start(40, RAM + 0x4000);
            c.extend(std::iter::repeat_n(0xBF00, n)); c.extend([0xBE00, 0xE7FE]);
            let mut m = machine(&c, &[0xE7FE], RAM + 0x2000);
            m.run_until(end);
            let v = &m.bus().view(RAM).expect("ram")[0x4000..0x4000 + 160];
            println!("{n} cycles {} words {} {:x}", m.cycles().get(), v.chunks(4).filter(|w| w.iter().any(|&b| b != 0)).count(), sum(&m));
        },
        // SVC frames stacked and unstacked in the output and beside it, at every offset in time and place.
        "frame" => { let mut all = 0_u64; for n in (0..40).step_by(7) { for at in (0..48).step_by(5) { for cut in [0_u64, 3] {
            let mut c = start(40, RAM + 0x4000);
            c.extend(mov32(0, 0x1111_1111)); c.extend(mov32(2, 0x2222_2222)); c.extend(mov32(3, 0x3333_3333));
            c.extend(std::iter::repeat_n(0xBF00, n));
            for _ in 0..6 { c.extend([0xDF00, 0xBF00]); }
            c.extend(mov32(1, 400)); c.extend([0x3901, 0xD1FD, 0xBE00, 0xE7FE]);
            // the handler: ldr r1, [sp, #4]; eors r2, r1; bx lr
            let mut m = machine(&c, &[0x9901, 0x404A, 0x4770], RAM + 0x4000 + 4 * at);
            if cut == 0 { m.run_until(Instant::from_ps(6_250 * 3_000)); } else { let mut t = 0; while m.stop().is_none() && t < 6_250 * 3_000 { t += 6_250 * cut; m.run_until(Instant::from_ps(t)); all = (all ^ sum(&m)).wrapping_mul(0x0100_0000_01b3); } }
            all = (all ^ sum(&m)).wrapping_mul(0x0100_0000_01b3);
        } } } println!("frames {all:x}"); },
        "big" => { let mut c = start(40, RAM + 0x4000); c.extend(std::iter::repeat_n(0xBF00, 5)); c.extend([0x9900, 0xE7FF, 0xBF00, 0xBE00, 0xE7FE]);
            let mut m = machine(&c, &[0xE7FE], RAM + 0x2000); m.run_until(end); println!("cycles {} stop {}", m.cycles().get(), m.stop().is_some()); },
        "big" => { let mut c = start(40, RAM + 0x4000); c.extend(std::iter::repeat_n(0xBF00, 5)); c.extend([0x9900, 0xE7FF, 0xBF00, 0xBE00, 0xE7FE]);
            let mut m = machine(&c, &[0xE7FE], RAM + 0x2000); m.run_until(end); println!("cycles {} stop {}", m.cycles().get(), m.stop().is_some()); },
        _ => {}
    }
}
