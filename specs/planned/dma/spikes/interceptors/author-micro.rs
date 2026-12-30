//! THROWAWAY: the costs per access on a chip with interceptors: runs 40 000 accesses of one register through the
//! helper, the fast path off, on a chip of a peripheral of eight callback registers with plain ones between, and one of
//! a callback over its whole window. `spike check` shows that a changed range and an intercepted page take effect.
use sim::memory::{
    Access, AddressRange, Bus, BusFault, CallbackRange, Chip, Interceptor, Master, MemoryView,
    Shape, Target, Transfer, View, Width,
};
use sim::signal::Input;
use sim::time::{Clock, Freq, Instant};
use sim_model_bench::cpu_only::{CpuOnly, FLASH, FLASH_SIZE, SRAM, SRAM_SIZE, TestMachine};
use sim_model_bench::memory::{Flash, Ram};
use sim_model_cortex_m::{CortexM, CortexMChip, CortexMConfig};

const MIXED: u32 = 0x4000_0000;
const WHOLE: u32 = 0x4000_0400;

/// Eight callback registers, every other word from 0; the other words plain.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Mixed(u32);
const fn register(start: u32) -> CallbackRange {
    CallbackRange {
        start,
        end: start + 4,
        read: true,
        write: true,
    }
}
const EIGHT: &[CallbackRange] = &[
    register(0),
    register(8),
    register(16),
    register(24),
    register(32),
    register(40),
    register(48),
    register(56),
];
impl MemoryView for Mixed {
    const SIZE: u32 = 0x400;
    const BACKED: u32 = 0x400;
    const RANGES: &'static [CallbackRange] = EIGHT;
    #[inline(always)]
    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        self.0 = self.0.wrapping_add(1);
        Ok(self.0)
    }
    #[inline(always)]
    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, value: u32) -> Result<(), BusFault> {
        self.0 = value;
        Ok(())
    }
}
/// A callback over the whole window, which backs nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Whole(u32);
impl MemoryView for Whole {
    const SIZE: u32 = 0x400;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x400,
        read: true,
        write: true,
    }];
    #[inline(always)]
    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        self.0 = self.0.wrapping_add(1);
        Ok(self.0)
    }
    #[inline(always)]
    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, value: u32) -> Result<(), BusFault> {
        self.0 = value;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Board<const N: usize> {
    lazy: [bool; 2],
    list: Vec<(bool, AddressRange)>,
    ranges: [Option<(u32, u32)>; 2],
    memories: CpuOnly,
    mixed: Mixed,
    whole: Whole,
}
impl<const N: usize> Chip for Board<N> {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: FLASH,
            shape: Shape::of::<Flash<FLASH_SIZE>>(),
            read: |m: &mut Self, view, access| {
                sim::memory::read(&mut m.memories.flash, view, access)
            },
            write: |m: &mut Self, view, access, value| {
                sim::memory::write(&mut m.memories.flash, view, access, value)
            },
        },
        Target {
            base: SRAM,
            shape: Shape::of::<Ram<SRAM_SIZE>>(),
            read: |m: &mut Self, view, access| {
                sim::memory::read(&mut m.memories.sram, view, access)
            },
            write: |m: &mut Self, view, access, value| {
                sim::memory::write(&mut m.memories.sram, view, access, value)
            },
        },
        Target {
            base: MIXED,
            shape: Shape::of::<Mixed>(),
            read: |m: &mut Self, view, access| sim::memory::read(&mut m.mixed, view, access),
            write: |m: &mut Self, view, access, value| {
                sim::memory::write(&mut m.mixed, view, access, value)
            },
        },
        Target {
            base: WHOLE,
            shape: Shape::of::<Whole>(),
            read: |m: &mut Self, view, access| sim::memory::read(&mut m.whole, view, access),
            write: |m: &mut Self, view, access, value| {
                sim::memory::write(&mut m.whole, view, access, value)
            },
        },
        dma::<N, 0>(),
        dma::<N, 1>(),
    ];
    const MASTERS: &'static [Master<Self>] = &[master::<N, 0>(), master::<N, 1>()];
    const INTERCEPTORS: &'static [Interceptor<Self>] = match N {
        0 => &[],
        1 => &[lazy::<N, 0>()],
        _ => &[lazy::<N, 0>(), lazy::<N, 1>()],
    };
}
const DMA: u32 = 0x4000_0800;
/// A lazy master whose catch-up does nothing: its wake-up sets its range, or releases it.
const fn dma<const N: usize, const K: usize>() -> Target<Board<N>> {
    Target {
        base: DMA + 0x400 * K as u32,
        shape: Shape::of::<Whole>(),
        read: |m, view, access| sim::memory::read(&mut m.whole, view, access),
        write: |_, view, access, _| {
            view.wake_at(Some(access.instant().into()));
            Ok(())
        },
    }
}
const fn master<const N: usize, const K: usize>() -> Master<Board<N>> {
    Master {
        target: DMA + 0x400 * K as u32,
        answer: |_, _, _, _| None,
        wake: |m, view, _| {
            for (add, range) in &m.list {
                if *add {
                    view.intercept(*range)
                } else {
                    view.release(*range)
                }
            }
            if let Some((base, len)) = m.ranges[K].filter(|_| !m.lazy[K]) {
                m.lazy[K] = true;
                view.intercept(AddressRange {
                    start: base.into(),
                    end: u64::from(base + len),
                    read: true,
                    write: true,
                });
            }
            None
        },
    }
}
const fn lazy<const N: usize, const K: usize>() -> Interceptor<Board<N>> {
    Interceptor {
        target: DMA + 0x400 * K as u32,
        catch_up: |m, _, _| m.mixed.0 = m.mixed.0.wrapping_add(1),
    }
}
impl<const N: usize> CortexMChip for Board<N> {
    const CLOCK: fn(&Self) -> &Input<Clock> = |m| &m.memories.clock;
}

fn mov32(rd: u16, v: u32) -> [u16; 4] {
    let h = |top: u16, i: u32| {
        [
            top | (i >> 11 & 1) as u16 * 0x400 | (i >> 12) as u16,
            ((i >> 8 & 7) as u16) << 12 | rd << 8 | (i & 0xFF) as u16,
        ]
    };
    let ([a, b], [c, d]) = (h(0xF240, v & 0xFFFF), h(0xF2C0, v >> 16));
    [a, b, c, d]
}

fn board<const N: usize>(ranges: [Option<(u32, u32)>; 2]) -> Bus<Board<N>> {
    let freq = Freq::from_hz(160_000_000).expect("a frequency");
    let mut bus = Bus::new(Board {
        lazy: [false; 2],
        list: vec![],
        ranges,
        memories: CpuOnly::reset(freq),
        mixed: Mixed(0),
        whole: Whole(0),
    });
    let at = Instant::from_ps(0);
    for (k, range) in ranges.iter().enumerate() {
        if range.is_some() {
            bus.write(
                Transfer::new(DMA + 0x400 * k as u32, Width::W32).expect("aligned"),
                1,
                || at,
            )
            .expect("a register");
            bus.wake(at);
        }
    }
    bus
}

/// Ten thousand rounds of four accesses at `addr`.
fn machine<const N: usize>(addr: u32, store: bool, bus: Bus<Board<N>>) -> CortexM<Board<N>> {
    let mut bus = bus;
    let mut code = [mov32(0, addr), mov32(2, 10_000)].concat();
    for _ in 0..4 {
        code.extend(if store {
            [0xF8C0, 0x1000]
        } else {
            [0xF8D0, 0x1000]
        });
    }
    code.extend([0x3A01, 0xD1F5, 0xBE00, 0xE7FE]);
    let flash = bus.view_mut(FLASH).expect("the flash");
    let mut put = |at: usize, half: &[u16]| {
        for (k, x) in half.iter().enumerate() {
            flash[at + 2 * k..at + 2 * k + 2].copy_from_slice(&x.to_le_bytes());
        }
    };
    put(0, &[0x1000, 0x2000, 0x0401, 0x0800]);
    put(0x400, &code);
    CortexM::new(
        CortexMConfig {
            vtor: FLASH,
            halting_debug: true,
        },
        bus,
        sim_engine::__private::without_fast_path().expect("a translator"),
    )
}

#[inline(never)]
fn window<const N: usize>(core: &mut CortexM<Board<N>>) {
    core.run_until(Instant::from_ps(u64::MAX / 2));
}

/// micro N AT READ|WRITE [BASE:LEN]...: AT an address in hex; a range of each master.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args[0] == "wall" { return wall(); }
    if args[0] == "sets" {
        return sets(&args[1]);
    }
    let hex = |s: &str| u32::from_str_radix(s, 16).expect("hex");
    let mut ranges = [None; 2];
    for (k, r) in args[3..].iter().enumerate() {
        let (b, l) = r.split_once(':').expect("a range");
        ranges[k] = Some((hex(b), hex(l)));
    }
    let (addr, store) = (hex(&args[1]), args[2] == "write");
    match args[0].as_str() {
        "0" => go::<0>(addr, store, ranges),
        "1" => go::<1>(addr, store, ranges),
        _ => go::<2>(addr, store, ranges),
    }
}
fn go<const N: usize>(addr: u32, store: bool, ranges: [Option<(u32, u32)>; 2]) {
    let mut core = machine(addr, store, board::<N>(ranges));
    window(&mut core);
    let s = core.bus().state();
    println!(
        "stop {} r1 {} calls {} cycles {}",
        core.stop().is_some(),
        core.state().r[1],
        s.mixed.0,
        core.cycles().get()
    );
}

/// sets KIND: 1 000 rounds of one wake-up whose acts are KIND's.
fn sets(kind: &str) {
    let r = |at: u64, len: u64, read: bool| AddressRange {
        start: 0x2000_0000 + at,
        end: 0x2000_0000 + at + len,
        read,
        write: true,
    };
    let (a, b) = (r(0, 0x100, true), r(0x1000, 0x100, false));
    let first = kind == "first";
    let mut bus = board::<1>([None, None]);
    if !first {
        bus.state_mut().ranges[0] = Some((0x2000_8000, 4));
        poke(&mut bus);
    }
    let big = |n: u64| {
        let x = r(0x1_0000, n * 1024, true);
        vec![(true, x), (false, x)]
    };
    let acts = match kind {
        "none" => vec![],
        "one" => vec![(true, a), (false, a)],
        "copy" => vec![(true, a), (true, b), (false, a), (false, b)],
        "16k" => big(16),
        "64k" => big(64),
        "256k" => big(256),
        _ => vec![(true, a)],
    };
    bus.state_mut().list = acts;
    if !first {
        poke(&mut bus);
    }
    if first {
        sets_window(&mut bus, 1);
    } else {
        sets_window(&mut bus, 1000);
    }
}
fn poke(bus: &mut Bus<Board<1>>) {
    let at = Instant::from_ps(0);
    bus.write(Transfer::new(DMA, Width::W32).expect("aligned"), 1, || at)
        .expect("a register");
    bus.wake(at);
}
#[inline(never)]
fn sets_window(bus: &mut Bus<Board<1>>, n: u32) {
    for _ in 0..n {
        poke(bus);
    }
}
/// first-wall: ns of a bus's first range and of its drop, and of the second one's.
fn wall() {
    let a = AddressRange { start: 0x2000_0000, end: 0x2000_0100, read: true, write: true };
    let mut t = [vec![], vec![], vec![]];
    for _ in 0..2_000 {
        let mut bus = board::<1>([None, None]);
        bus.state_mut().list = vec![(true, a)];
        let s = std::time::Instant::now(); poke(&mut bus); t[0].push(s.elapsed().as_nanos());
        let s = std::time::Instant::now(); poke(&mut bus); t[1].push(s.elapsed().as_nanos());
        let s = std::time::Instant::now(); drop(bus); t[2].push(s.elapsed().as_nanos());
    }
    println!("median ns: first, second, drop {:?}", t.map(|mut v| { v.sort_unstable(); v[v.len() / 2] }));
}
