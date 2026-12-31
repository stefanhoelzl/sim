//! A core beside interceptors, in translated code (specs/architecture/access-site.md, "The limits of a chip that lists
//! an interceptor"): a chip with two copiers, masters whose units are lazy, moved by their interceptor when something
//! looks, or eager, each unit a wake-up. The oracle is the eager one: a machine of each runs side by side, and at every
//! return to host code the cycles, the registers, the units moved, and the memories are equal.
//!
//! - `acts`: every act of a core on the ranges, by name, at instants around a unit's own, whole and in slices;
//! - `code`: code translated and rewritten beside a range, and with none;
//! - `fp`: an FP context, saved lazily, stored by an entry, and loaded by a return, over a range;
//! - `frames`: an exception's frame that starts the copy, the first of the two pinned limits;
//! - `turns`: two cores on one bus in turns, the second;
//! - `two`: both copiers' ranges, in one memory and in two;
//! - `seeds`: random programs;
//! - `straddle`: an FP context across an end of a RAM;
//! - `warm`: a set and a release allocate, flush, and compile nothing.

use sim::memory::{
    Access, AddressRange, Bus, BusFault, Bytes, CallbackRange, Chip, Interceptor, Master,
    MemoryView, Shape, Step, Target, Transfer, View, Width,
};
use sim::signal::{Digital, Input};
use sim::time::Instant;
use sim_arch_armv8m::Fpu;
use sim_engine::Translator;
use sim_model_bench::memory::{Flash as Rom, Ram};
use sim_model_cortex_m::{CortexM, CortexMChip};

use crate::{BKPT, PS_PER_CYCLE, clock, config};

mod acts;
mod code;
mod fp;
mod frames;
mod seeds;
mod straddle;
mod table;
mod turns;
mod two;
mod warm;

/// The flash: 16 vectors, the one handler of every exception, the program, and data to copy from.
const FLASH: u32 = 0x0800_0000;
const HANDLER: u32 = FLASH + 0x200;
const PROGRAM: u32 = FLASH + 0x400;
const CONSTANTS: u32 = FLASH + 0xE00;
/// The registers of the two copiers, the first's right before the large RAM, so that an `STM` or a frame runs on from
/// them into it.
const SECOND: u32 = 0x2000_FFE0;
const FIRST: u32 = 0x2000_FFF0;
/// A RAM of 64 KiB, which the code tests at the site; and two of 1 KiB, which the routines serve.
const LARGE: u32 = 0x2001_0000;
const SMALL: u32 = 0x2003_0000;
const OTHER: u32 = 0x2003_1000;

/// A copier's registers. A read of `COUNT` answers the units moved, one of `STATUS` whether it runs. A write of `NOW`
/// starts the copy inside the callback, with no wake-up at its instant; one of `STOP`, but of 0, stops it; one of
/// `START` starts it by a wake-up, that many cycles later. A write of `COUNT` does as one of `START` where the test
/// opens it.
const COUNT: u32 = 0x0;
const STATUS: u32 = 0x4;
const NOW: u32 = 0x4;
const STOP: u32 = 0x8;
const START: u32 = 0xC;

/// A copy: `units` words from `from` to `to`, one each `every` cycles.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Copy {
    from: u32,
    to: u32,
    units: u32,
    every: u64,
}

impl Copy {
    /// Its output, both ways, and the writes of its input.
    fn ranges(&self) -> [AddressRange; 2] {
        [(self.to, true), (self.from, false)].map(|(base, read)| AddressRange {
            start: base.into(),
            end: u64::from(base) + 4 * u64::from(self.units),
            read,
            write: true,
        })
    }
}

/// What a copier's next wake-up does before anything else.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Asked {
    Nothing,
    Start,
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Copier {
    copy: Copy,
    lazy: bool,
    /// Whether it runs: a lazy one's ranges stand.
    on: bool,
    asked: Asked,
    /// The start's instant, and the units moved.
    started: u64,
    moved: u32,
    /// The value that a unit's read answered, until its write.
    value: Option<u32>,
    /// How often its interceptor was called.
    called: u32,
}

impl Copier {
    const fn new(copy: Copy, lazy: bool) -> Self {
        Self {
            copy,
            lazy,
            on: false,
            asked: Asked::Nothing,
            started: 0,
            moved: 0,
            value: None,
            called: 0,
        }
    }

    /// The instant of the unit `unit`, from 1 on.
    const fn at(&self, unit: u32) -> Instant {
        Instant::from_ps(self.started + self.copy.every * PS_PER_CYCLE * unit as u64)
    }

    /// The copy starts at `now`: its ranges where it is lazy, and the wake-up of its first unit, or of its last.
    fn begin(&mut self, view: &mut View<'_>, now: Instant) {
        (self.on, self.started, self.moved) = (true, now.as_ps(), 0);
        for range in self.copy.ranges().into_iter().filter(|_| self.lazy) {
            view.intercept(range);
        }
        let next = if self.lazy { self.copy.units } else { 1 };
        view.wake_at(Some(self.at(next)));
    }

    fn end(&mut self, view: &mut View<'_>) {
        self.on = false;
        for range in self.copy.ranges().into_iter().filter(|_| self.lazy) {
            view.release(range);
        }
    }

    fn wake(&mut self, view: &mut View<'_>, now: Instant) -> Option<Step> {
        self.value = None;
        match core::mem::replace(&mut self.asked, Asked::Nothing) {
            Asked::Stop => self.end(view),
            Asked::Start => self.begin(view, now),
            Asked::Nothing if self.on && self.lazy => {
                assert_eq!(self.moved, self.copy.units, "caught up before its end");
                self.end(view);
            }
            Asked::Nothing if self.on => {
                return Some(Step::Read(word(self.copy.from + 4 * self.moved)));
            }
            Asked::Nothing => {}
        }
        None
    }

    fn answer(&mut self, view: &mut View<'_>, got: Result<u32, BusFault>) -> Option<Step> {
        let got = got.expect("a transfer in memory");
        if self.value.is_none() {
            self.value = Some(got);
            return Some(Step::Write(word(self.copy.to + 4 * self.moved), got));
        }
        self.moved += 1;
        self.on = self.moved < self.copy.units;
        view.wake_at(self.on.then(|| self.at(self.moved + 1)));
        None
    }

    fn catch_up(&mut self, bytes: &mut Bytes<'_>, through: Instant) {
        self.called += 1;
        let runs = self.on && self.asked != Asked::Stop;
        while runs && self.moved < self.copy.units && self.at(self.moved + 1) <= through {
            let (from, to) = (self.copy.from, self.copy.to);
            let got = bytes.load(from + 4 * self.moved, Width::W32);
            let value = got.expect("plain bytes");
            let put = bytes.store(to + 4 * self.moved, Width::W32, value);
            put.expect("plain bytes");
            self.moved += 1;
        }
    }

    const fn read(&self, offset: u32) -> u32 {
        match offset {
            COUNT => self.moved,
            STATUS => self.on as u32,
            _ => 0,
        }
    }

    /// A write of `value` at `offset`, whether a write of `COUNT` starts it by `opens`.
    fn write(
        &mut self,
        view: &mut View<'_>,
        (offset, now): (u32, Instant),
        value: u32,
        opens: bool,
    ) {
        let idle = !self.on && self.asked == Asked::Nothing;
        match offset {
            NOW if idle => self.begin(view, now),
            STOP if self.on && value != 0 => {
                self.asked = Asked::Stop;
                view.wake_at(Some(now));
            }
            START | COUNT if idle && (opens || offset == START) => {
                self.asked = Asked::Start;
                let delay = PS_PER_CYCLE * u64::from(value & 0x3F);
                view.wake_at(Some(Instant::from_ps(now.as_ps() + delay)));
            }
            _ => {}
        }
    }
}

/// An aligned word.
fn word(addr: u32) -> Transfer {
    Transfer::new(addr, Width::W32).expect("an aligned word")
}

#[derive(Clone, Debug, PartialEq)]
struct Toy {
    copiers: [Copier; 2],
    /// Whether a write of a copier's `COUNT` starts it.
    opens: bool,
    /// The interceptors called, in their order, by the copier's number, while the test asks for them.
    order: Option<Vec<usize>>,
    clock: Input<Digital>,
}

impl Toy {
    fn new(copiers: [Copier; 2]) -> Self {
        Self {
            copiers,
            opens: false,
            order: None,
            clock: clock(),
        }
    }

    fn called(&self) -> u32 {
        self.copiers.iter().map(|copier| copier.called).sum()
    }
}

/// 16 bytes of registers, callbacks both ways, no bytes.
struct Registers;

impl MemoryView for Registers {
    const SIZE: u32 = 0x10;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x10,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// The registers of copier `K` at `base`.
const fn registers<const K: usize>(base: u32) -> Target<Toy> {
    Target {
        base,
        shape: Shape::of::<Registers>(),
        read: |toy, _, access| Ok(toy.copiers[K].read(access.offset())),
        write: |toy, view, access, value| {
            let at = (access.offset(), access.instant().into());
            toy.copiers[K].write(view, at, value, toy.opens);
            Ok(())
        },
    }
}

/// The RAM of `N` bytes at `base`.
const fn ram<const N: u32>(base: u32) -> Target<Toy> {
    Target {
        base,
        shape: Shape::of::<Ram<N>>(),
        read: |_, view, access| sim::memory::read(&mut Ram::<N>, view, access),
        write: |_, view, access, value| sim::memory::write(&mut Ram::<N>, view, access, value),
    }
}

/// Copier `K`, whose registers lie at `target`: the master and its interceptor.
const fn master<const K: usize>(target: u32) -> Master<Toy> {
    Master {
        target,
        wake: |toy, view, now| toy.copiers[K].wake(view, now),
        answer: |toy, view, _, got| toy.copiers[K].answer(view, got),
    }
}

const fn interceptor<const K: usize>(target: u32) -> Interceptor<Toy> {
    Interceptor {
        target,
        catch_up: |toy, bytes, through| {
            toy.order.iter_mut().for_each(|order| order.push(K));
            toy.copiers[K].catch_up(bytes, through);
        },
    }
}

/// The chip: the second copier's interceptor stands before the first's.
struct Board;

impl Chip for Board {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = &[
        Target {
            base: FLASH,
            shape: Shape::of::<Rom<0x1000>>(),
            read: |_, view, access| sim::memory::read(&mut Rom::<0x1000>, view, access),
            write: |_, view, access, value| {
                sim::memory::write(&mut Rom::<0x1000>, view, access, value)
            },
        },
        registers::<1>(SECOND),
        registers::<0>(FIRST),
        ram::<0x1_0000>(LARGE),
        ram::<0x400>(SMALL),
        ram::<0x400>(OTHER),
    ];
    const MASTERS: &'static [Master<Toy>] = &[master::<0>(FIRST), master::<1>(SECOND)];
    const INTERCEPTORS: &'static [Interceptor<Toy>] =
        &[interceptor::<1>(SECOND), interceptor::<0>(FIRST)];
}

impl CortexMChip for Board {
    const CLOCK: fn(&Toy) -> &Input<Digital> = |toy| &toy.clock;
    const FPU: Fpu = Fpu::FPV5_SINGLE;
}

/// Writes `bytes` at `addr` of the bus's bytes, as host code.
fn put(bus: &mut Bus<Board>, addr: u32, bytes: &[u8]) {
    let base = [OTHER, SMALL, LARGE, FLASH]
        .into_iter()
        .find(|&b| b <= addr);
    let base = base.expect("a memory holds the address");
    let at = usize::try_from(addr - base).expect("an offset");
    let view = bus.view_mut(base).expect("a memory has bytes");
    view[at..at + bytes.len()].copy_from_slice(bytes);
}

/// The bytes of `halfwords`.
fn bytes(halfwords: &[u16]) -> Vec<u8> {
    halfwords.iter().flat_map(|h| h.to_le_bytes()).collect()
}

/// The word `k` of the data at `base`, a hash of its address: each byte differs from that of another place.
fn datum(base: u32, k: u32) -> u32 {
    let x = (base + 4 * k).wrapping_mul(0x9E37_79B9);
    let x = (x ^ x >> 15).wrapping_mul(0x85EB_CA6B);
    x ^ x >> 13
}

/// The machine of the state `toy`: the stack pointer `sp` at reset, `program` and `handler` in the flash, and 0x80 bytes
/// of data at each copy's input and output.
fn machine(toy: Toy, sp: u32, program: &[u16], handler: &[u16]) -> CortexM<Board> {
    let copies = toy.copiers.map(|copier| copier.copy);
    let mut bus = Bus::<Board>::new(toy);
    for copy in copies {
        for base in [copy.from, copy.to] {
            for k in 0..0x20 {
                put(&mut bus, base + 4 * k, &datum(base, k).to_le_bytes());
            }
        }
    }
    let vectors = (0..16).map(|n| match n {
        0 => sp,
        1 => PROGRAM | 1,
        _ => HANDLER | 1,
    });
    let vectors: Vec<u8> = vectors.flat_map(u32::to_le_bytes).collect();
    put(&mut bus, FLASH, &vectors);
    put(&mut bus, HANDLER, &bytes(handler));
    assert!(
        program.len() < 0x480,
        "the program ends below the constants"
    );
    put(&mut bus, PROGRAM, &bytes(program));
    let translator = Translator::new().expect("the translator builds");
    CortexM::new(config(FLASH, true), bus, translator)
}

/// The instant of the edge of cycle `n`.
const fn cycle(n: u64) -> Instant {
    Instant::from_ps(n * PS_PER_CYCLE)
}

/// Whether a run of `lazy` shows what the run of `eager` does: the cycles, the core's state, the units moved, whether
/// each copy runs, and every byte.
fn same(lazy: &CortexM<Board>, eager: &CortexM<Board>) -> bool {
    let copies = |core: &CortexM<Board>| core.bus().state().copiers.map(|c| (c.moved, c.on));
    lazy.cycles() == eager.cycles()
        && lazy.state() == eager.state()
        && copies(lazy) == copies(eager)
        && [LARGE, SMALL, OTHER]
            .iter()
            .all(|&base| lazy.bus().view(base) == eager.bus().view(base))
}

/// Runs `lazy` and `eager` side by side to the cycle `end` or to their halts, in slices of `slice` cycles: the first
/// cycle at whose return to host code they differ.
fn differ(
    (lazy, eager): (&mut CortexM<Board>, &mut CortexM<Board>),
    slice: u64,
    end: u64,
) -> Option<u64> {
    let mut to = 0;
    while to < end && eager.stop().is_none() {
        to = (to + slice).min(end);
        lazy.run_until(cycle(to));
        eager.run_until(cycle(to));
        if !same(lazy, eager) {
            return Some(to);
        }
    }
    None
}

/// `SUBS r1, #1` (T2, §C2.4.246) and `BNE` back to it (T1, §C2.4.19), then a halt: 3 cycles for each of the `n` turns.
fn wait(n: u32) -> Vec<u16> {
    [&crate::agenda::mov32(1, n)[..], &[0x3901, 0xD1FD, BKPT]].concat()
}
