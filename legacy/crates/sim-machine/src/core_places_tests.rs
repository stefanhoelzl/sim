//! The CPU on its ports' places (memory-access.md "Places and `within`", "Interconnects"): on a core whose master
//! ports a matrix attaches, each of the CPU's ways in takes the list of the port the core's port rule names, the
//! places of the CPU's accesses teach its page view, the core's private part answers the PPB, and the taps sit behind
//! every place and every call that keeps none.

use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_engine::{PAGE_BITS, PageBits, TableKey};
use sim_periph::access::MasterPort;
use sim_periph::model::PortIndex;
use sim_periph::{Attrs, BusError, Freq, MasterId, Request, Size, Warning};
use sim_periph_generic::FixedClock;
use sim_profile::Counter;
use sim_types::SimDuration;
use sim_types::track::Completion;

use crate::description::{Flatten, Register, TestCorePart, TestPort};
use crate::harness::TestAccess;
use crate::{
    BusMatrix, Component, Composite, Exit, Interest, Machine, Memory, MemoryBlock, Recorder, Tap,
    TapHit,
};
use by_master::ByMaster;
use guard::Guard;
use spy::Spy;
use stored::Stored;
use timed::Timed;

/// The flash the core boots from, on C-AHB [PM0264 r8 §2.3.1 p.21].
const FLASH: u32 = 0x0800_0000;
/// A memory whose last word is the last of the Code region, on C-AHB.
const TOP: u32 = 0x1FFF_F000;
/// Two pages of SRAM behind `Guard`, the first address S-AHB serves.
const SRAM: u32 = 0x2000_0000;
/// A page of RAM behind `Timed`, on S-AHB.
const LATE_RAM: u32 = 0x2001_0000;
/// The `Stored` model's word, on S-AHB.
const STORED: u32 = 0x4000_0000;
/// `Guard`'s register, on S-AHB.
const GUARD: u32 = 0x4000_1000;
/// Behind `ByMaster`, on S-AHB.
const BY: u32 = 0x4000_2000;
/// The ITM's first word in the PPB, an offset of the core's window without a register [DDI0553 rB.z §B8.2 p.267].
const ITM: u32 = 0xE000_0000;
/// When `Timed` starts to answer [`timed::LATE_VALUE`] itself, in ps.
const LATE: u64 = 50_000_000;

/// Acting middleware: keeps the master port, whether it's a fetch, and the address of each access it sees.
#[sim_regs_macro::model]
pub(crate) mod spy {
    use sim_periph::State;
    use sim_periph::access::{Kind, MasterPort, Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::Effects;

    /// The spy's description.
    pub struct Spy {}

    struct Model {
        seen: State<Vec<(MasterPort, bool, u32)>>,
    }

    /// What the spy `name` of `m` saw: the master port, whether it's a fetch, and the address of each access.
    pub(crate) fn seen(m: &crate::Machine, name: &str) -> Vec<(MasterPort, bool, u32)> {
        let spy = m.find::<super::Spy>(name).unwrap();
        m.model(spy).seen.to_vec()
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(
            &mut self,
            _: &mut Effects<'_>,
            (): (),
            req: &Request<Neutral>,
        ) -> Route<Neutral> {
            let fetch = req.kind() == Kind::Fetch;
            self.seen.push((req.master(), fetch, req.addr()));
            Route::pass()
        }
    }
}

/// One read-write word at 0x0.
macro_rules! word_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            REG @ 0x0 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// Pure middleware that reads a cell: it refuses every access while its `REG` is not 0, and passes it otherwise, the
/// same for all of SRAM.
#[sim_regs_macro::model(regs = word_regs)]
pub(crate) mod guard {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;
    use sim_periph::model::Reply;
    use sim_periph::{BusError, FieldWrite, State};

    /// The guard.
    pub struct Guard {}

    struct Model {
        on: State<u32>,
    }

    impl Model {
        #[write(REG.V)]
        fn set(&mut self, req: FieldWrite<GuardReg, u32>) {
            *self.on = req.written();
        }
    }

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        fn request(&self, (): (), _: &Request<Neutral>) -> Route<Neutral> {
            let route = if *self.on == 0 {
                Route::pass()
            } else {
                Route::answer(Reply::err(BusError::Denied))
            };
            route.within(super::SRAM..super::SRAM + 0x2000)
        }
    }
}

/// Pure middleware that reads a timeline: it passes every access before [`super::LATE`], and answers
/// [`LATE_VALUE`] itself from then on, the same for all of its RAM.
#[sim_regs_macro::model]
pub(crate) mod timed {
    use sim_periph::Instant;
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;
    use sim_periph::model::Reply;
    use sim_periph::time::{Now, Step};

    /// What the middleware answers from [`super::LATE`] on.
    pub(crate) const LATE_VALUE: u32 = 0x77;

    /// The middleware's description.
    pub struct Timed {}

    struct Model {}

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        fn request(&self, (): (), _: &Request<Neutral>) -> Route<Neutral> {
            let late = Step::now(false).then_at(Instant::from_ps(super::LATE), true);
            let route = if Now::default().value(&late) {
                Route::answer(Reply::ok(LATE_VALUE))
            } else {
                Route::pass()
            };
            route.within(super::LATE_RAM..super::LATE_RAM + 0x1000)
        }
    }
}

/// Pure middleware that decides on the master alone: it answers 1 to an access of a master port with index 1 (the
/// core's S-AHB) and 2 to any other (the debugger's port has index 0).
#[sim_regs_macro::model]
pub(crate) mod by_master {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;
    use sim_periph::model::Reply;

    /// The middleware's description.
    pub struct ByMaster {}

    struct Model {}

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        fn request(&self, (): (), req: &Request<Neutral>) -> Route<Neutral> {
            Route::answer(Reply::ok(if req.master().index() == 1 { 1 } else { 2 }))
        }
    }
}

/// A model with one storage word.
#[sim_regs_macro::model(regs = word_regs)]
pub(crate) mod stored {
    /// The description of the storage word.
    pub struct Stored {}

    struct Model {}

    impl Model {
        /// The storage word.
        pub(crate) fn word(&self) -> u32 {
            *self.reg.v
        }
    }
}

/// The parts both forms of the test board share: the core with its clock, the memories, and the models.
struct Parts {
    cpu: CortexM,
    hclk: FixedClock,
    flash: MemoryBlock,
    top: MemoryBlock,
    sram: MemoryBlock,
    late_ram: MemoryBlock,
    stored: Stored,
}

impl Parts {
    fn new() -> Self {
        let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
        let hclk = FixedClock::builder()
            .freq(Freq::hz(1_000_000).unwrap())
            .build();
        hclk.clock().to(cpu.processor_clock());
        Self {
            cpu,
            hclk,
            flash: MemoryBlock::new(Memory::flash(0x1000)),
            top: MemoryBlock::new(Memory::ram(0x1000)),
            sram: MemoryBlock::new(Memory::ram(0x2000)),
            late_ram: MemoryBlock::new(Memory::ram(0x1000)),
            stored: Stored::default(),
        }
    }
}

/// The test board whose core's ports are inputs of a matrix: C-AHB reaches the flash and the top of the Code region,
/// S-AHB SRAM behind `Guard` (its register too), the RAM behind `Timed`, the `Stored` word, and `ByMaster`. With
/// `spied`, a `Spy` sits on each input (`c_spy`, `s_spy`), which makes every place of the core a call.
#[derive(Composite)]
struct OnMatrix {
    cpu: CortexM,
    hclk: FixedClock,
    flash: MemoryBlock,
    top: MemoryBlock,
    sram: MemoryBlock,
    late_ram: MemoryBlock,
    stored: Stored,
    guard: Guard,
    timed: Timed,
    by: ByMaster,
    by_ram: MemoryBlock,
    c_spy: Spy,
    s_spy: Spy,
    matrix: BusMatrix,
}

/// [`OnMatrix`], spied or not, built with a counting recorder.
fn on_matrix(spied: bool) -> Machine {
    on_matrix_with(spied, crate::BuildOptions::new())
}

/// [`OnMatrix`], spied or not, built with `options` and a counting recorder.
fn on_matrix_with(spied: bool, options: crate::BuildOptions) -> Machine {
    on_matrix_recorded(spied, options, Recorder::counting())
}

/// [`OnMatrix`], spied or not, built with `options` and `recorder`.
fn on_matrix_recorded(
    spied: bool,
    mut options: crate::BuildOptions,
    recorder: Recorder,
) -> Machine {
    let p = Parts::new();
    let (guard, timed, by) = (Guard::default(), Timed::default(), ByMaster::default());
    let (c_spy, s_spy, matrix) = (Spy::default(), Spy::default(), BusMatrix::new());
    let (mut c_ahb, mut s_ahb) = (
        matrix.input(p.cpu.port(CorePort::CAhb)),
        matrix.input(p.cpu.port(CorePort::SAhb)),
    );
    if spied {
        c_ahb = c_ahb.with(c_spy.middleware());
        s_ahb = s_ahb.with(s_spy.middleware());
    }
    matrix
        .output(FLASH..FLASH + 0x1000)
        .to(&p.flash)
        .from([c_ahb]);
    matrix.output(TOP..TOP + 0x1000).to(&p.top).from([c_ahb]);
    (matrix.output(SRAM..SRAM + 0x2000))
        .with(guard.middleware())
        .to(&p.sram)
        .from([s_ahb]);
    (matrix.output(LATE_RAM..LATE_RAM + 0x1000))
        .with(timed.middleware())
        .to(&p.late_ram)
        .from([s_ahb]);
    matrix
        .output(STORED..STORED + 0x400)
        .to(&p.stored)
        .from([s_ahb]);
    matrix.output(GUARD..GUARD + 0x400).to(&guard).from([s_ahb]);
    let by_ram = MemoryBlock::new(Memory::ram(0x1000));
    (matrix.output(BY..BY + 0x1000))
        .with(by.middleware())
        .to(&by_ram)
        .from([s_ahb]);
    let board = OnMatrix {
        cpu: p.cpu,
        hclk: p.hclk,
        flash: p.flash,
        top: p.top,
        sram: p.sram,
        late_ram: p.late_ram,
        stored: p.stored,
        guard,
        timed,
        by,
        by_ram,
        c_spy,
        s_spy,
        matrix,
    };
    options.profiler(recorder);
    Machine::build_with(&board, options).unwrap()
}

/// `m` with `code` at the flash: the halfwords from the flash's base, the vector table first (the core boots from
/// the flash, [`CortexMSpec::CORTEX_M33`]).
fn load(m: &mut Machine, code: &[u16]) {
    let image: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    assert!(m.write_memory(FLASH, &image));
}

/// The code `program` at offset 0x40 of the flash behind a vector table: the stack at SRAM's end, the reset at
/// 0x40, and the handlers `(exception, offset)` (Thumb addresses in the flash).
fn image(program: &[u16], handlers: &[(usize, u32)]) -> Vec<u16> {
    let mut halves = vec![0; 0x20];
    let mut vector = |n: usize, word: u32| {
        let [a, b, c, d] = word.to_le_bytes();
        halves[2 * n] = u16::from_le_bytes([a, b]);
        halves[2 * n + 1] = u16::from_le_bytes([c, d]);
    };
    vector(0, SRAM + 0x2000);
    vector(1, FLASH + 0x41);
    for &(n, offset) in handlers {
        vector(n, FLASH + offset + 1);
    }
    halves.extend_from_slice(program);
    halves
}

/// A word as the two halfwords of a literal.
const fn literal(word: u32) -> [u16; 2] {
    [(word & 0xFFFF) as u16, (word >> 16) as u16]
}

/// The program at 0x40 that loads the last word of the Code region and SRAM's first word, then spins:
/// `ldr r1, =TOP_END; ldr r0, [r1]; ldr r1, =SRAM; ldr r0, [r1]; b .` with the literals at 0x4C and 0x50.
fn two_loads() -> Vec<u16> {
    let [a, b] = literal(0x1FFF_FFFC);
    let [c, d] = literal(SRAM);
    image(
        &[0x4902, 0x6808, 0x4902, 0x6808, 0xE7FE, 0x0000, a, b, c, d],
        &[],
    )
}

/// The program at 0x40 that loads SRAM's first word ten times in a loop, then spins: `ldr r1, =SRAM; movs r2, #10;
/// ldr r0, [r1]; subs r2, #1; bne .-4; b .` with the literal at 0x4C.
fn ten_loads() -> Vec<u16> {
    let [a, b] = literal(SRAM);
    image(&[0x4902, 0x220A, 0x6808, 0x3A01, 0xD1FC, 0xE7FE, a, b], &[])
}

/// The machine's run counter `counter`.
fn count(m: &Machine, counter: Counter) -> u64 {
    m.sys.sh.state.book.cache.counts.get(counter)
}

/// The machine bits of the page view for the JIT page of `addr`.
fn bits(m: &Machine, addr: u32) -> PageBits {
    m.sys.sh.state.book.cache.bits(addr >> PAGE_BITS)
}

/// A word access of the CPU (a store of `data`, if any) with privilege `privileged`, issued as `CoreBench::access`
/// issues it: `System::access`.
fn cpu_access(
    m: &mut Machine,
    addr: u32,
    data: Option<u32>,
    privileged: bool,
) -> Result<u32, BusError> {
    m.with_cx(|sys, cx| {
        let req = Request::new(
            addr,
            Size::Word,
            data,
            sys.now(),
            Attrs::software(privileged),
        );
        sys.access(cx, &req)
    })
}

/// A debugger's word read at `addr`.
fn debug_read(m: &mut Machine, addr: u32) -> Result<u32, sim_types::MemFault> {
    m.with_cx(|sys, cx| sys.debug(cx, (addr, Size::Word), None))
}

/// The ports the core's port rule names: C-AHB below SRAM, S-AHB from it on.
fn ports() -> (MasterPort, MasterPort) {
    let port = |p: CorePort| MasterPort::from_parts(0, p.index());
    (port(CorePort::CAhb), port(CorePort::SAhb))
}

/// The data accesses the spy `name` of `m` saw at the addresses of `wanted`, with their ports: no fetch, no literal.
fn data_at(m: &Machine, name: &str, wanted: &[u32]) -> Vec<(MasterPort, u32)> {
    let seen = spy::seen(m, name).into_iter();
    let data = seen.filter(|&(_, fetch, addr)| !fetch && wanted.contains(&addr));
    data.map(|(port, _, addr)| (port, addr)).collect()
}

/// The core's port rule by address in a run: a load at the last word of the Code region reaches C-AHB's list, one at
/// SRAM's first word S-AHB's [RM0456 r7 Table 1 p.129, §2.1.1 p.131] [PM0264 r8 §2.3.1 p.21]. On S-AHB the CPU's
/// page test stays the core's: SRAM's page, which a pure step's place makes fast, takes the slow path once in ten
/// loads (one page learn for SRAM; the flash page of the literal is fast from the build), and a direct load there
/// learns it no more.
#[test]
fn a_cpu_access_takes_its_port_by_address() {
    let (c_ahb, s_ahb) = ports();
    let mut m = on_matrix(true);
    load(&mut m, &two_loads());
    assert_eq!(
        m.run_for(SimDuration::from_ps(50_000_000)).unwrap(),
        Exit::TimeReached
    );
    assert_eq!(
        data_at(&m, "c_spy", &[0x1FFF_FFFC, SRAM]),
        [(c_ahb, 0x1FFF_FFFC)]
    );
    assert_eq!(data_at(&m, "s_spy", &[0x1FFF_FFFC, SRAM]), [(s_ahb, SRAM)]);
    let mut m = on_matrix(false);
    let built = count(&m, Counter::CachePageLearns);
    load(&mut m, &ten_loads());
    assert!(m.write_memory(SRAM, &7u32.to_le_bytes()));
    assert_eq!(
        m.run_for(SimDuration::from_ps(100_000_000)).unwrap(),
        Exit::TimeReached
    );
    let ran = (
        m.core::<CortexM>().unwrap().registers().r[0],
        count(&m, Counter::CachePageLearns) - built,
        bits(&m, SRAM),
    );
    assert_eq!(
        ran,
        (7, 1, PageBits::SlowStore),
        "SRAM's page learned once, fast for loads"
    );
    let direct = (
        cpu_access(&mut m, SRAM, None, true),
        count(&m, Counter::CachePageLearns) - built,
    );
    assert_eq!(
        direct,
        (Ok(7), 1),
        "a page fast for loads learns nothing again"
    );
}

/// Every way of the CPU in takes the list of its port by the port rule: a direct access (`System::access`, as
/// `CoreBench::access` issues it), the generic path of a run's load, the run's fetches, and a debug read; the debug
/// read is a call that keeps no place, so `ByMaster` answers the CPU and the debugger each its own after the other.
#[test]
fn every_cpu_way_in_takes_its_port_s_places() {
    let mut m = on_matrix(true);
    assert!(m.write_memory(SRAM + 4, &5u32.to_le_bytes()));
    let direct = (
        cpu_access(&mut m, SRAM + 4, None, true),
        cpu_access(&mut m, 0x1FFF_FFFC, Some(9), true),
    );
    assert_eq!(direct, (Ok(5), Ok(0)), "a direct load and store");
    load(&mut m, &two_loads());
    m.run_for(SimDuration::from_ps(50_000_000)).unwrap();
    assert_eq!(
        m.core::<CortexM>().unwrap().registers().r[0],
        0,
        "SRAM's first word"
    );
    took_their_ports(&m);
    let read = debug_read(&mut m, SRAM + 4);
    let port = m.debugger_port();
    let last = spy::seen(&m, "s_spy").last().copied();
    assert_eq!(
        (read, last),
        (Ok(5), Some((port, false, SRAM + 4))),
        "the debugger's read"
    );
    let by = [
        cpu_access(&mut m, BY, None, true).ok(),
        debug_read(&mut m, BY).ok(),
        cpu_access(&mut m, BY, None, true).ok(),
    ];
    assert_eq!(
        by,
        [Some(1), Some(2), Some(1)],
        "the core's place, the debugger's own, the core's"
    );
}

/// The spies of `m` after [`every_cpu_way_in_takes_its_port_s_places`]'s direct accesses and run: the fetches took
/// C-AHB alone, each data access the port of its address, the direct ones first.
fn took_their_ports(m: &Machine) {
    let (c_ahb, s_ahb) = ports();
    let fetched = |name: &str| spy::seen(m, name).into_iter().filter(|s| s.1).count();
    assert!(
        fetched("c_spy") > 0 && fetched("s_spy") == 0,
        "the fetches take C-AHB"
    );
    let wanted = [0x1FFF_FFFC, SRAM, SRAM + 4];
    assert_eq!(
        (data_at(m, "c_spy", &wanted), data_at(m, "s_spy", &wanted)),
        (
            vec![(c_ahb, 0x1FFF_FFFC), (c_ahb, 0x1FFF_FFFC)],
            vec![(s_ahb, SRAM + 4), (s_ahb, SRAM)]
        ),
    );
}

/// The core's private part refuses an unprivileged access to an offset of the PPB without a register [DDI0553 rB.z
/// §B8.2 p.267]: a direct access as `CoreBench::access` issues it, and a load in a run, which bus-faults into the
/// `HardFault` handler; privileged software reads 0 with the unmapped warning, and a debugger's read isn't refused
/// [RM0456 r7 §75.1 p.3498].
#[test]
fn an_unprivileged_access_to_a_ppb_offset_without_a_register_is_refused() {
    let mut m = on_matrix(false);
    assert_eq!(cpu_access(&mut m, ITM, None, false), Err(BusError::Denied));
    assert_eq!(cpu_access(&mut m, ITM, None, true), Ok(0));
    let warned: Vec<_> = m.take_warnings().kept.iter().map(|w| w.warning).collect();
    assert_eq!(warned, [Warning::Unmapped { offset: 0 }]);
    assert_eq!(debug_read(&mut m, ITM), Ok(0));
    // `movs r0, #CONTROL; msr CONTROL, r0; isb; ldr r1, =ITM; ldr r0, [r1]; b .` at 0x40, the `HardFault` handler
    // `b .` at 0x50, the literal at 0x54.
    let run = |control: u16| {
        let [a, b] = literal(ITM);
        let program = [
            0x2000 | control,
            0xF380,
            0x8814,
            0xF3BF,
            0x8F6F,
            0x4902,
            0x6808,
            0xE7FE,
            0xE7FE,
            0x0000,
            a,
            b,
        ];
        let mut m = on_matrix(false);
        load(&mut m, &image(&program, &[(3, 0x50)]));
        m.run_for(SimDuration::from_ps(100_000_000)).unwrap();
        m.core::<CortexM>().unwrap().registers().r[15]
    };
    assert_eq!(
        run(1),
        FLASH + 0x50,
        "unprivileged: in the HardFault handler"
    );
    assert_eq!(
        run(0),
        FLASH + 0x4E,
        "privileged: at the end of the program"
    );
}

/// The Watch sits behind a call that keeps no place: a tap on SRAM's first word sees a debugger's read of it, as its
/// master issued it, with the debug attribute and the debugger's port. While a tap is on, a CPU access at an address
/// no output decodes gets the default slave's answer.
#[test]
fn a_tap_sees_a_debug_access() {
    let mut m = on_matrix(false);
    assert!(m.write_memory(SRAM, &3u32.to_le_bytes()));
    m.add_tap(Tap {
        range: SRAM..SRAM + 4,
        interest: Interest::Accesses,
        master: None,
    });
    let unmapped = 0x5000_0000;
    assert_eq!(
        cpu_access(&mut m, unmapped, None, true),
        Err(BusError::Unmapped)
    );
    assert_eq!(debug_read(&mut m, SRAM), Ok(3));
    let hits: Vec<TapHit> = m.take_tap_hits();
    assert_eq!(hits.len(), 1);
    let attrs = hits[0].request.attrs();
    assert_eq!(
        (attrs.debug, attrs.master),
        (true, MasterId::from(m.debugger_port()))
    );
    assert_eq!((hits[0].request.addr(), hits[0].response), (SRAM, Ok(3)));
}

/// Whether the place of a word load at `addr` on S-AHB is still in the port's table, and no flip marked a place to
/// go before the next access: the place a tap change leaves standing.
fn place_stands(m: &Machine, addr: u32) -> bool {
    let s_ahb = ports().1;
    let load = sim_periph::access::Request::read(addr).issued_by(s_ahb);
    let kept = m.sys.chains().holding(s_ahb, &load).is_some();
    kept && !m.sys.sh.state.book.cache.marks_places()
}

/// A tap change makes slow only the CPU's page views under its bytes (memory-access.md "Invalidation"), and the places
/// stay: of SRAM's two pages, which loads made fast, the tapped one turns slow and the other stays, while the place of
/// the loads stands (taps observe behind it); the tap sees the next load there, which that place serves; once the tap
/// goes, the place still stands, and that load teaches the page again.
#[test]
fn a_tap_change_flips_only_its_places() {
    let mut m = on_matrix(false);
    let both = |m: &mut Machine| {
        let loads = [SRAM, SRAM + 0x1000].map(|addr| cpu_access(m, addr, None, true));
        assert_eq!(loads, [Ok(0), Ok(0)]);
        (bits(m, SRAM), bits(m, SRAM + 0x1000))
    };
    assert_eq!(both(&mut m), (PageBits::SlowStore, PageBits::SlowStore));
    let tap = m.add_tap(Tap {
        range: SRAM..SRAM + 4,
        interest: Interest::Accesses,
        master: None,
    });
    assert!(place_stands(&m, SRAM), "after the tap came");
    assert_eq!(
        (bits(&m, SRAM), bits(&m, SRAM + 0x1000)),
        (PageBits::SlowAccess, PageBits::SlowStore)
    );
    assert_eq!(
        both(&mut m),
        (PageBits::SlowAccess, PageBits::SlowStore),
        "the tap wants the loads"
    );
    let hits: Vec<_> = (m.take_tap_hits().into_iter())
        .map(|h| h.request.attrs().master)
        .collect();
    assert_eq!(
        hits,
        [MasterId::from(ports().1)],
        "the tap sees the load its place served"
    );
    assert!(m.remove_tap(tap));
    assert!(place_stands(&m, SRAM), "after the tap went");
    assert_eq!(
        both(&mut m),
        (PageBits::SlowStore, PageBits::SlowStore),
        "a load teaches it again"
    );
}

/// `m` with the JIT page of `addr` slow until a place teaches it, as a page on a list without a step is only once a
/// tap came and went there: the page is fast from the build, a tap on its first word makes it slow, and it stays slow
/// when the tap goes.
fn untaught(m: &mut Machine, addr: u32) {
    let tap = m.add_tap(Tap {
        range: addr..addr + 4,
        interest: Interest::Accesses,
        master: None,
    });
    assert!(m.remove_tap(tap));
    assert_eq!(bits(m, addr), PageBits::SlowAccess, "untaught");
}

/// The page view has no page fast for stores alone, so the place of a store on a list without a step teaches its
/// page's loads too: one store makes the top of the Code region fast for loads and stores, while a load's place
/// teaches the loads alone (flash). Behind `Guard`, a step, a store's place teaches the stores alone: SRAM's page stays
/// slow until a load's place teaches its loads. The pages on the lists without a step are fast from the build, so a
/// tap there comes and goes first.
#[test]
fn a_store_s_place_on_a_list_without_a_step_teaches_its_page_s_loads_too() {
    let mut m = on_matrix(false);
    untaught(&mut m, TOP);
    untaught(&mut m, FLASH);
    assert_eq!(cpu_access(&mut m, TOP, Some(5), true), Ok(0));
    assert_eq!(bits(&m, TOP), PageBits::Fast, "a store: loads and stores");
    assert_eq!(cpu_access(&mut m, FLASH, None, true), Ok(0));
    assert_eq!(bits(&m, FLASH), PageBits::SlowStore, "a load: the loads");
    assert_eq!(cpu_access(&mut m, SRAM, Some(5), true), Ok(0));
    assert_eq!(
        bits(&m, SRAM),
        PageBits::SlowAccess,
        "behind a step: the store's own"
    );
    assert!(m.sys.sh.state.book.cache.is_fast(SRAM >> PAGE_BITS, true));
    assert_eq!(cpu_access(&mut m, SRAM, None, true), Ok(5));
    assert_eq!(bits(&m, SRAM), PageBits::Fast);
}

/// On a list without a step, a load's place first teaches the loads, and a store's place after it the stores (on a
/// page a tap came and went on, so it is slow before).
#[test]
fn a_load_s_place_then_a_store_s_make_a_page_fast() {
    let mut m = on_matrix(false);
    untaught(&mut m, TOP);
    assert_eq!(cpu_access(&mut m, TOP, None, true), Ok(0));
    assert_eq!(
        bits(&m, TOP),
        PageBits::SlowStore,
        "a load first: the loads"
    );
    assert_eq!(cpu_access(&mut m, TOP, Some(5), true), Ok(0));
    assert_eq!(bits(&m, TOP), PageBits::Fast, "then a store: the stores");
}

/// A tap that wants only stores slows only the stores of the page views under its bytes and leaves their loads fast
/// (memory-access.md "Invalidation": slow for the accesses a tap wants, as before for the others); it sees a store
/// there and no load.
#[test]
fn a_tap_on_stores_leaves_the_loads_of_its_page_fast() {
    let mut m = on_matrix(false);
    let stored = cpu_access(&mut m, SRAM, Some(5), true);
    let loaded = cpu_access(&mut m, SRAM, None, true);
    assert_eq!(
        (stored, loaded, bits(&m, SRAM)),
        (Ok(0), Ok(5), PageBits::Fast)
    );
    m.add_tap(Tap {
        range: SRAM..SRAM + 4,
        interest: Interest::Stores,
        master: None,
    });
    assert_eq!(bits(&m, SRAM), PageBits::SlowStore, "the loads stay fast");
    let accessed = [
        cpu_access(&mut m, SRAM, Some(6), true),
        cpu_access(&mut m, SRAM, None, true),
    ];
    let hits: Vec<_> = (m.take_tap_hits().into_iter())
        .map(|h| h.request.data)
        .collect();
    assert_eq!((accessed, hits), ([Ok(0), Ok(6)], vec![Some(6)]));
}

/// A tap of one master sees only that master's accesses, the master compared by the port's slot: a tap of the CPU
/// sees its load and not the debugger's read, and a tap of the debugger the reverse.
#[test]
fn a_tap_of_a_master_sees_only_its_accesses() {
    let mut m = on_matrix(false);
    let debugger = MasterId::from(m.debugger_port());
    let mut seen = |master: MasterId| {
        let tap = m.add_tap(Tap {
            range: SRAM..SRAM + 4,
            interest: Interest::Accesses,
            master: Some(master),
        });
        let cpu = cpu_access(&mut m, SRAM, None, true);
        let debug = debug_read(&mut m, SRAM);
        assert_eq!((cpu, debug), (Ok(0), Ok(0)));
        assert!(m.remove_tap(tap));
        let hits = m.take_tap_hits().into_iter();
        hits.map(|h| h.request.attrs().debug).collect::<Vec<_>>()
    };
    assert_eq!(seen(MasterId::new(0)), [false], "the CPU's tap");
    assert_eq!(seen(debugger), [true], "the debugger's tap");
}

/// On a core whose ports an interconnect attaches, the CPU's constant addresses and fetches read guest memory directly
/// only on a page a place made fast for loads, never at a window or an address no memory region holds.
#[test]
fn only_a_page_a_place_made_fast_counts_as_memory() {
    let mut m = on_matrix(false);
    assert!(!m.sys.is_memory(SRAM, 4), "slow from the start");
    assert_eq!(cpu_access(&mut m, SRAM, None, true), Ok(0));
    let at = |m: &Machine, addr| m.sys.is_memory(addr, 4);
    let reached = [at(&m, SRAM), at(&m, STORED), at(&m, 0x5000_0000)];
    assert_eq!(reached, [true, false, false], "SRAM, a window, nothing");
}

/// A constant address whose bytes run into the next page reads guest memory directly where both pages are fast for
/// loads and hold the same memory (jit-memory.md "Constant addresses"): not while the next page is slow, and never
/// across the border of two memories, whose host bytes don't continue.
#[test]
fn a_load_into_the_next_page_counts_as_memory_on_two_fast_pages_of_one_memory() {
    let mut m = on_matrix(false);
    let crossing = |m: &Machine, addr: u32| m.sys.memory_range(addr - 2, 4);
    assert_eq!(cpu_access(&mut m, SRAM, None, true), Ok(0));
    assert_eq!(crossing(&m, SRAM + 0x1000), None, "the next page is slow");
    assert_eq!(
        (bits(&m, TOP), crossing(&m, SRAM)),
        (PageBits::Fast, None),
        "two memories"
    );
    assert_eq!(cpu_access(&mut m, SRAM + 0x1000, None, true), Ok(0));
    let (sram, top) = (u64::from(SRAM), u64::from(TOP));
    assert_eq!(crossing(&m, SRAM + 0x1000), Some(sram..sram + 0x2000));
    assert_eq!(crossing(&m, SRAM + 0x2000), None, "past the memory");
    assert_eq!(m.sys.memory_range(TOP, 4), Some(top..top + 0x1000));
}

/// `a_place_with_an_expiry_gives_no_page_view` (4.10b1f): the place of a load behind `Timed`, whose walk read a
/// timeline, serves the CPU through the slow path only, so its expiry's serve-time check holds: after `LATE` the next
/// load gets `Timed`'s own answer. The place of a load behind `Guard`, whose step reads a cell and no timeline, gives
/// its page view; a store's place then makes the page fast for stores too, and a change of the cell `Guard` read
/// makes the page slow again.
#[test]
fn a_place_with_an_expiry_gives_no_page_view() {
    let mut m = on_matrix(false);
    let access = |m: &mut Machine, addr, data| (cpu_access(m, addr, data, true), bits(m, addr));
    assert_eq!(
        access(&mut m, LATE_RAM, None),
        (Ok(0), PageBits::SlowAccess),
        "no page view"
    );
    let stored = access(&mut m, SRAM, Some(4));
    assert_eq!(
        stored,
        (Ok(0), PageBits::SlowAccess),
        "a store's place alone"
    );
    let loaded = access(&mut m, SRAM, None);
    assert_eq!(
        loaded,
        (Ok(4), PageBits::Fast),
        "the control place's page view"
    );
    load(&mut m, &image(&[0xE7FE], &[]));
    m.run_for(SimDuration::from_ps(LATE + 1_000_000)).unwrap();
    let late = access(&mut m, LATE_RAM, None);
    assert_eq!(
        late,
        (Ok(timed::LATE_VALUE), PageBits::SlowAccess),
        "Timed's own answer"
    );
    assert_eq!(
        cpu_access(&mut m, GUARD, Some(1), true),
        Ok(0),
        "Guard's cell changes"
    );
    let refused = (bits(&m, SRAM), cpu_access(&mut m, SRAM, None, true));
    assert_eq!(
        refused,
        (PageBits::SlowAccess, Err(BusError::Denied)),
        "the page read it"
    );
}

/// Pure middleware that passes every access after two edges of its clock.
#[sim_regs_macro::model]
pub(crate) mod slow {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;
    use sim_periph::time::Latency;
    use sim_periph::{Clock, Polled};

    /// The slow middleware's description.
    pub struct Slow {}

    struct Model {
        pub clk: Polled<Clock>,
    }

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        fn request(&self, (): (), _: &Request<Neutral>) -> Route<Neutral> {
            Route::pass().after(Latency::edges(&*self.clk, 2))
        }
    }
}

/// Pure middleware that passes every access after three edges of its clock.
#[sim_regs_macro::model]
pub(crate) mod slower {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;
    use sim_periph::time::Latency;
    use sim_periph::{Clock, Polled};

    /// The slower middleware's description.
    pub struct Slower {}

    struct Model {
        pub clk: Polled<Clock>,
    }

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        fn request(&self, (): (), _: &Request<Neutral>) -> Route<Neutral> {
            Route::pass().after(Latency::edges(&*self.clk, 3))
        }
    }
}

/// Pure middleware that stalls every access until 1 us.
#[sim_regs_macro::model]
pub(crate) mod holdup {
    use sim_periph::Instant;
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;
    use sim_periph::model::Reply;
    use sim_periph::time::Step;

    /// The middleware's description.
    pub struct Holdup {}

    struct Model {}

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        fn request(&self, (): (), _: &Request<Neutral>) -> Route<Neutral> {
            let open = Step::now(false).then_at(Instant::from_ps(1_000_000), true);
            Route::answer(Reply::stall_until(&open, true))
        }
    }
}

/// Behind `Slow`, behind `Holdup`, behind both, and behind `Slow` and `Slower`, on S-AHB.
const SLOW: u32 = 0x3000_0000;
const HOLD: u32 = 0x3100_0000;
const BOTH: u32 = 0x3200_0000;
const TWICE: u32 = 0x3300_0000;

/// A core whose S-AHB port reaches a RAM behind [`slow::Slow`], one behind [`holdup::Holdup`], one behind both (the
/// latency first), and one behind two latencies, [`slow::Slow`]'s and [`slower::Slower`]'s.
#[derive(Composite)]
struct Delays {
    cpu: CortexM,
    hclk: FixedClock,
    slow: slow::Slow,
    slow2: slower::Slower,
    holdup: holdup::Holdup,
    slow_ram: MemoryBlock,
    hold_ram: MemoryBlock,
    both_ram: MemoryBlock,
    twice_ram: MemoryBlock,
    matrix: BusMatrix,
}

/// [`Delays`], built.
fn delays() -> Machine {
    let p = Parts::new();
    let (slow, slow2, holdup) = (
        slow::Slow::default(),
        slower::Slower::default(),
        holdup::Holdup::default(),
    );
    p.hclk.clock().to(slow.clk());
    p.hclk.clock().to(slow2.clk());
    let matrix = BusMatrix::new();
    let s_ahb = matrix.input(p.cpu.port(CorePort::SAhb));
    let ram = || MemoryBlock::new(Memory::ram(0x1000));
    let (slow_ram, hold_ram, both_ram, twice_ram) = (ram(), ram(), ram(), ram());
    let output = |at: u32| matrix.output(at..at + 0x1000);
    output(SLOW)
        .with(slow.middleware())
        .to(&slow_ram)
        .from([s_ahb]);
    output(HOLD)
        .with(holdup.middleware())
        .to(&hold_ram)
        .from([s_ahb]);
    (output(BOTH).with(slow.middleware()))
        .with(holdup.middleware())
        .to(&both_ram)
        .from([s_ahb]);
    (output(TWICE).with(slow.middleware()))
        .with(slow2.middleware())
        .to(&twice_ram)
        .from([s_ahb]);
    let board = Delays {
        cpu: p.cpu,
        hclk: p.hclk,
        slow,
        slow2,
        holdup,
        slow_ram,
        hold_ram,
        both_ram,
        twice_ram,
        matrix,
    };
    Machine::build(&board).unwrap()
}

/// A CPU access outside a run (the fetch's and the core's own sequences' path, which drop a latency:
/// `DV4-fetch-latency-dropped`, `DV4-core-sequences`) through a step's latency or stall answers timed, as a window's
/// timed answer does: the walk a latency paused goes on at once, so the memory answers now, and the access completes
/// at the latest latency's end (two edges of 1 MHz; of two latencies, which both count from now, the later one's,
/// three edges); a stall repeats the whole access when its step's timeline opens, at 1 us, also behind a latency.
#[test]
fn a_cpu_access_behind_a_latency_or_a_stall_answers_timed() {
    let mut m = delays();
    assert!(m.write_memory(SLOW, &3u32.to_le_bytes()));
    let mut timed = |addr| sim_periph::__private::completion(cpu_access(&mut m, addr, None, true));
    let us = |n: u64| Some(sim_types::Instant::from_ps(n * 1_000_000));
    assert_eq!(
        timed(SLOW),
        (Ok(3), Some(Completion::At(us(2)))),
        "the latency's end"
    );
    assert_eq!(
        timed(TWICE),
        (Ok(0), Some(Completion::At(us(3)))),
        "the later end"
    );
    assert_eq!(
        timed(HOLD),
        (Ok(0), Some(Completion::Repeat(us(1)))),
        "the stall's"
    );
    assert_eq!(
        timed(BOTH),
        (Ok(0), Some(Completion::Repeat(us(1)))),
        "a stall behind a latency"
    );
}

/// Pure middleware that reads the instant and passes every access: a read that lists no reader, so the place of its
/// walk goes at once.
#[sim_regs_macro::model]
pub(crate) mod clocked {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;
    use sim_periph::time::Now;

    /// The middleware's description.
    pub struct Clocked {}

    struct Model {}

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        fn request(&self, (): (), _: &Request<Neutral>) -> Route<Neutral> {
            let _ = Now::default().instant();
            Route::pass()
        }
    }
}

/// Pure middleware that passes every access, the same for the accessed bytes only (no `.within`).
#[sim_regs_macro::model]
pub(crate) mod narrow {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;

    /// The middleware's description.
    pub struct Narrow {}

    struct Model {}

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        fn request(&self, (): (), _: &Request<Neutral>) -> Route<Neutral> {
            Route::pass()
        }
    }
}

/// Pure middleware that forwards each access to the other page of its two-page RAM, the same for the whole page.
#[sim_regs_macro::model]
pub(crate) mod swap {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;

    /// The middleware's description.
    pub struct Swap {}

    struct Model {}

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        fn request(&self, (): (), req: &Request<Neutral>) -> Route<Neutral> {
            let page = req.addr() & !0xFFF;
            Route::forward(req.with_addr(req.addr() ^ 0x1000)).within(page..page + 0x1000)
        }
    }
}

/// Behind `Narrow`, behind `Swap`, and behind `Clocked`, on S-AHB.
const NARROW: u32 = 0x3400_0000;
const SWAP: u32 = 0x3500_0000;
const CLOCKED: u32 = 0x3600_0000;

/// A core whose S-AHB port reaches a RAM behind [`narrow::Narrow`], two pages of RAM behind [`swap::Swap`], and a RAM
/// behind [`clocked::Clocked`].
#[derive(Composite)]
struct Moved {
    cpu: CortexM,
    hclk: FixedClock,
    narrow: narrow::Narrow,
    swap: swap::Swap,
    clocked: clocked::Clocked,
    narrow_ram: MemoryBlock,
    swap_ram: MemoryBlock,
    clocked_ram: MemoryBlock,
    matrix: BusMatrix,
}

/// [`Moved`], built.
fn moved() -> Machine {
    let p = Parts::new();
    let board = Moved {
        cpu: p.cpu,
        hclk: p.hclk,
        narrow: narrow::Narrow::default(),
        swap: swap::Swap::default(),
        clocked: clocked::Clocked::default(),
        narrow_ram: MemoryBlock::new(Memory::ram(0x1000)),
        swap_ram: MemoryBlock::new(Memory::ram(0x2000)),
        clocked_ram: MemoryBlock::new(Memory::ram(0x1000)),
        matrix: BusMatrix::new(),
    };
    let matrix = &board.matrix;
    let s_ahb = matrix.input(board.cpu.port(CorePort::SAhb));
    (matrix.output(NARROW..NARROW + 0x1000))
        .with(board.narrow.middleware())
        .to(&board.narrow_ram)
        .from([s_ahb]);
    (matrix.output(SWAP..SWAP + 0x2000))
        .with(board.swap.middleware())
        .to(&board.swap_ram)
        .from([s_ahb]);
    (matrix.output(CLOCKED..CLOCKED + 0x1000))
        .with(board.clocked.middleware())
        .to(&board.clocked_ram)
        .from([s_ahb]);
    Machine::build(&board).unwrap()
}

/// Only a place that serves every access of a whole page at the same guest address gives a page view, and a store's
/// only for writable memory: the place of a step that passes the accessed bytes alone, and the place of a step that
/// moves the address to the other page of its RAM (the load reads that page), each serve the CPU through the slow
/// path, and so does a walk that read the instant, whose place goes at once; after a load made the flash's page fast
/// for loads, a store's place there leaves its stores slow.
#[test]
fn a_place_of_part_of_a_page_or_of_another_address_gives_no_page_view() {
    let mut m = moved();
    assert!(m.write_memory(SWAP + 0x1000, &7u32.to_le_bytes()));
    let mut access = |addr| (cpu_access(&mut m, addr, None, true), bits(&m, addr));
    assert_eq!(
        access(NARROW),
        (Ok(0), PageBits::SlowAccess),
        "part of the page"
    );
    assert_eq!(
        access(SWAP),
        (Ok(7), PageBits::SlowAccess),
        "another address"
    );
    assert_eq!(access(CLOCKED), (Ok(0), PageBits::SlowAccess), "no place");
    let mut m = on_matrix(false);
    assert_eq!(cpu_access(&mut m, FLASH + 0x100, None, true), Ok(0));
    let stored = cpu_access(&mut m, FLASH + 0x100, Some(1), true);
    assert_eq!(
        (stored, bits(&m, FLASH)),
        (Err(BusError::Denied), PageBits::SlowStore)
    );
}

/// The RAM word the test core and the fetcher reach, and the fetcher's `ADDR`.
const TAPPED: u32 = 0x2000_0000;
const FETCHER: u32 = 0x4000_0000;

/// A harness's test core and the [`Fetcher`](super::held_tests::fetcher::Fetcher), a bus master of the kept `bus`
/// parameter, whose ports a matrix attaches: both reach a RAM at [`TAPPED`], and the test core the fetcher's `ADDR`.
struct Fetching {
    core: TestCorePart,
    fetcher: super::held_tests::fetcher::Fetcher,
    ram: MemoryBlock,
    matrix: BusMatrix,
}

impl Component for Fetching {}

impl Register for Fetching {
    fn register(&self, at: &mut Flatten) {
        at.field("core", &self.core);
        at.field("fetcher", &self.fetcher);
        at.field("ram", &self.ram);
        at.field("matrix", &self.matrix);
    }
}

/// The Watch sits behind every place of every master's chain: a tap on a word of RAM sees the test core's store
/// there and the fetcher's read of it through its kept `bus`, each as its master port issued it, with its answer.
/// A test core has no port rule, so the tap is registered on the RAM's bytes themselves.
#[test]
fn a_tap_sees_the_accesses_of_every_master_on_the_chains() {
    let (core, fetcher) = (
        TestCorePart::new(Vec::new()),
        super::held_tests::fetcher::Fetcher::default(),
    );
    let (ram, matrix) = (MemoryBlock::new(Memory::new(0x1000)), BusMatrix::new());
    let handle = fetcher.port(());
    matrix.input(core.port(TestPort::P0));
    matrix.input(handle);
    matrix.output(TAPPED..TAPPED + 0x1000).to(&ram);
    matrix.output(FETCHER..FETCHER + 4).to(&fetcher);
    let rig = Fetching {
        core,
        fetcher,
        ram,
        matrix,
    };
    let mut m = Machine::build(&rig).unwrap();
    let fetching = MasterId::from(m.port(&handle).unwrap());
    let tap = Tap {
        range: TAPPED..TAPPED + 4,
        interest: Interest::Accesses,
        master: None,
    };
    let bytes = crate::target::Span {
        target: crate::target::TargetId::Memory(TAPPED),
        offsets: 0..4,
    };
    m.sys.sh.state.watch.add(tap, vec![bytes]);
    // Nothing fires at instant 0: the fetcher's read waits for a later one.
    m.run_for(SimDuration::from_ps(100)).unwrap();
    let core = MasterPort::from_parts(0, TestPort::P0.index());
    for (addr, data) in [(TAPPED, 9), (FETCHER, TAPPED)] {
        let write = sim_periph::access::Request::write(addr, data).issued_by(core);
        assert_eq!(m.test_access(TestAccess::of(&write)), Ok(Ok(0)));
    }
    m.run_for(SimDuration::from_ps(100)).unwrap();
    let hits: Vec<_> = (m.take_tap_hits().into_iter())
        .map(|h| (h.request.attrs().master, h.request.data, h.response))
        .collect();
    let core = MasterId::from(core);
    assert_eq!(
        hits,
        [(core, Some(9), Ok(0)), (fetching, None, Ok(9))],
        "the test core's store, then the fetcher's read"
    );
}

/// The lead of an address on a master port's list is a binary search of that port's outputs, sorted at the build: at
/// each output's first and last byte its own, and none below the first output, in a gap, or past the last, each in at
/// most `ceil(log2 n) + 1` compares of an output's first address for the port's `n` outputs.
#[test]
fn an_output_is_found_by_address_in_log_steps() {
    let m = on_matrix(false);
    let (_, s_ahb) = ports();
    let leads = &m.sys.topo.chains.leads;
    let at = |addr| {
        crate::path::LEAD_COMPARES.with(|n| n.set(0));
        let lead = leads.lead_of(s_ahb, addr).map(|lead| lead.output);
        let compares = crate::path::LEAD_COMPARES.with(std::cell::Cell::get);
        assert!(compares <= 4, "{addr:#x}: {compares} compares of 5 outputs");
        lead
    };
    let outputs = [
        (SRAM, 0x2000),
        (LATE_RAM, 0x1000),
        (STORED, 0x400),
        (GUARD, 0x400),
        (BY, 0x1000),
    ];
    for (start, size) in outputs {
        assert_eq!(at(start), Some((start, size)), "{start:#x}");
        assert_eq!(at(start + size - 1), Some((start, size)), "{start:#x}");
    }
    let none = [SRAM - 4, SRAM + 0x2000, STORED + 0x400 + 4, BY + 0x1000];
    assert_eq!(none.map(at), [None; 4]);
    let debugger = m.debugger_port();
    assert_eq!(leads.lead_of(debugger, SRAM), None, "a port no input names");
}

/// Three pages of RAM from `0x1FFF_E000` behind C-AHB, across `0x2000_0000`, where the port rule moves to S-AHB.
const ACROSS: u32 = 0x1FFF_E000;

/// A core whose C-AHB port reaches three pages of RAM from [`ACROSS`], across the port rule's boundary at
/// `0x2000_0000`.
#[derive(Composite)]
struct Across {
    cpu: CortexM,
    hclk: FixedClock,
    ram: MemoryBlock,
    matrix: BusMatrix,
}

/// A tap's bytes through an output across a boundary of the core's port rule are cut there: through C-AHB's output
/// over `0x1FFF_E000..0x2000_1000` the tap reaches only the bytes below `0x2000_0000`, which the rule gives C-AHB
/// [PM0264 r8 §2.3.1 p.21]; the CPU's load at the last word below it is tapped.
#[test]
fn a_tap_s_bytes_are_cut_at_the_port_rule_s_boundary() {
    let p = Parts::new();
    let (ram, matrix) = (MemoryBlock::new(Memory::ram(0x3000)), BusMatrix::new());
    let c_ahb = matrix.input(p.cpu.port(CorePort::CAhb));
    matrix
        .output(ACROSS..ACROSS + 0x3000)
        .to(&ram)
        .from([c_ahb]);
    let board = Across {
        cpu: p.cpu,
        hclk: p.hclk,
        ram,
        matrix,
    };
    let mut m = Machine::build(&board).unwrap();
    let bytes = |range| {
        (m.sys.spans(&range).into_iter())
            .map(|s| (s.offsets.start, s.offsets.end))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        bytes(0x1FFF_FFFC..0x2000_0004),
        [(0x1FFC, 0x2000)],
        "one word below the boundary"
    );
    assert_eq!(
        bytes(ACROSS..ACROSS + 0x3000),
        [(0, 0x2000)],
        "the two pages below it"
    );
    m.add_tap(Tap {
        range: 0x1FFF_FFFC..0x2000_0004,
        interest: Interest::Accesses,
        master: None,
    });
    assert_eq!(cpu_access(&mut m, 0x1FFF_FFFC, None, true), Ok(0));
    assert_eq!(m.take_tap_hits().len(), 1);
}

/// A core whose code sits in a flash behind [`slow::Slow`] on C-AHB, with SRAM for its stack on S-AHB.
#[derive(Composite)]
struct SlowCode {
    cpu: CortexM,
    hclk: FixedClock,
    slow: slow::Slow,
    flash: MemoryBlock,
    sram: MemoryBlock,
    matrix: BusMatrix,
}

/// `DV4-fetch-latency-dropped`: a fetch behind a step's latency reads its code at once at the translation, and takes
/// the timed answer of its walk, so no marker stays behind for a later access: the code behind `Slow` translates and
/// runs (`movs r0, #7; b .`), and the timed slot is empty after the run.
#[test]
fn a_fetch_behind_a_latency_reads_its_code() {
    let p = Parts::new();
    let (slow, matrix) = (slow::Slow::default(), BusMatrix::new());
    p.hclk.clock().to(slow.clk());
    let (c_ahb, s_ahb) = (
        matrix.input(p.cpu.port(CorePort::CAhb)),
        matrix.input(p.cpu.port(CorePort::SAhb)),
    );
    (matrix.output(FLASH..FLASH + 0x1000))
        .with(slow.middleware())
        .to(&p.flash)
        .from([c_ahb]);
    matrix.output(SRAM..SRAM + 0x2000).to(&p.sram).from([s_ahb]);
    let board = SlowCode {
        cpu: p.cpu,
        hclk: p.hclk,
        slow,
        flash: p.flash,
        sram: p.sram,
        matrix,
    };
    let mut m = Machine::build(&board).unwrap();
    load(&mut m, &image(&[0x2007, 0xE7FE], &[]));
    m.run_for(SimDuration::from_ps(100_000_000)).unwrap();
    let r0 = m.core::<CortexM>().unwrap().registers().r[0];
    assert_eq!((r0, sim_types::track::take_timed()), (7, None));
}

/// A core whose vectors sit in a plain flash on C-AHB and whose code sits in RAM at [`TOP`] behind
/// [`holdup::Holdup`] on C-AHB, with SRAM for its stack on S-AHB.
#[derive(Composite)]
struct StalledCode {
    cpu: CortexM,
    hclk: FixedClock,
    holdup: holdup::Holdup,
    flash: MemoryBlock,
    top: MemoryBlock,
    sram: MemoryBlock,
    matrix: BusMatrix,
}

/// `DV4-fetch-latency-dropped`: a fetch behind a step's stall has no code in its attempt, so the fetch fails, and it
/// takes the timed answer of its walk, so no marker stays behind: the reset handler at [`TOP`] behind `Holdup` never
/// runs (`movs r0, #7` there), the core takes the fetch's fault into the `HardFault` handler `b .` in the flash, and
/// the timed slot is empty after the run.
#[test]
fn a_fetch_behind_a_stall_faults() {
    let p = Parts::new();
    let (holdup, matrix) = (holdup::Holdup::default(), BusMatrix::new());
    let (c_ahb, s_ahb) = (
        matrix.input(p.cpu.port(CorePort::CAhb)),
        matrix.input(p.cpu.port(CorePort::SAhb)),
    );
    matrix
        .output(FLASH..FLASH + 0x1000)
        .to(&p.flash)
        .from([c_ahb]);
    (matrix.output(TOP..TOP + 0x1000))
        .with(holdup.middleware())
        .to(&p.top)
        .from([c_ahb]);
    matrix.output(SRAM..SRAM + 0x2000).to(&p.sram).from([s_ahb]);
    let board = StalledCode {
        cpu: p.cpu,
        hclk: p.hclk,
        holdup,
        flash: p.flash,
        top: p.top,
        sram: p.sram,
        matrix,
    };
    let mut m = Machine::build(&board).unwrap();
    let mut vectors = image(&[0xE7FE], &[(3, 0x40)]);
    vectors[2..4].copy_from_slice(&literal(TOP + 1));
    load(&mut m, &vectors);
    let code: Vec<u8> = [0x2007_u16, 0xE7FE]
        .iter()
        .flat_map(|h| h.to_le_bytes())
        .collect();
    assert!(m.write_memory(TOP, &code));
    m.run_for(SimDuration::from_ps(100_000_000)).unwrap();
    let regs = m.core::<CortexM>().unwrap().registers();
    let ended = (regs.r[0], regs.r[15], sim_types::track::take_timed());
    assert_eq!(ended, (0, FLASH + 0x40, None), "in the HardFault handler");
}

/// The deferred writer of the held-access tests, `held_tests::writer::Writer`, which covers `SRAM`'s first 16
/// bytes as its source and the 16 from `SRAM + 0x1000` as its destination at a write of its `GO`.
const WRITER_GO: u32 = 0x4000_2000;

/// A core and the writer, whose ports a matrix attaches: both reach SRAM with no step, the core the writer's `GO`.
#[derive(Composite)]
struct Granting {
    cpu: CortexM,
    hclk: FixedClock,
    sram: MemoryBlock,
    writer: super::held_tests::writer::Writer,
    matrix: BusMatrix,
}

/// [`Granting`], built.
fn granting() -> Machine {
    granting_with(crate::BuildOptions::new())
}

/// [`Granting`], built with `options`.
fn granting_with(options: crate::BuildOptions) -> Machine {
    let p = Parts::new();
    let (writer, matrix) = (
        super::held_tests::writer::Writer::default(),
        BusMatrix::new(),
    );
    let s_ahb = matrix.input(p.cpu.port(CorePort::SAhb));
    let written = matrix.input(writer.port(()));
    (matrix.output(SRAM..SRAM + 0x2000))
        .to(&p.sram)
        .from([s_ahb, written]);
    matrix
        .output(WRITER_GO..WRITER_GO + 4)
        .to(&writer)
        .from([s_ahb]);
    let board = Granting {
        cpu: p.cpu,
        hclk: p.hclk,
        sram: p.sram,
        writer,
        matrix,
    };
    Machine::build_with(&board, options).unwrap()
}

/// `Counter::CachePageLearns` counts walks to learn the page view, not pages: the build learns SRAM's two pages (a
/// list with no step, writable) by one walk of a load and one of a store over the whole run, so it counts 2, not 4.
#[test]
fn a_run_of_pages_learned_by_one_walk_counts_one_page_learn() {
    let mut options = crate::BuildOptions::new();
    options.profiler(Recorder::counting());
    let m = granting_with(options);
    let page = SRAM >> PAGE_BITS;
    assert!(
        [page, page + 1]
            .iter()
            .all(|&p| m.sys.sh.state.book.cache.bits(p) == PageBits::Fast),
        "both pages learned fast at the build"
    );
    assert_eq!(
        count(&m, Counter::CachePageLearns),
        2,
        "a load's walk and a store's"
    );
}

/// A deferred writer's grants keep the CPU's pages slow on a core whose ports an interconnect attaches
/// (machine-description.md "Deferred writers"): a page fast from the build (its list has no step) turns slow when the
/// writer's grant comes over it, and a load's place there then teaches it nothing while the grant holds.
#[test]
fn a_grant_makes_a_page_slow_and_keeps_it_slow() {
    let mut m = granting();
    let dst = SRAM + 0x1000;
    assert_eq!(bits(&m, dst), PageBits::Fast, "from the build");
    assert_eq!(cpu_access(&mut m, WRITER_GO, Some(1), true), Ok(0));
    let writer = m
        .find::<super::held_tests::writer::Writer>("writer")
        .unwrap();
    assert!(m.model(writer).covers(dst), "the grant");
    assert_eq!(bits(&m, dst), PageBits::SlowAccess, "the grant came");
    assert_eq!(cpu_access(&mut m, dst, None, true), Ok(0));
    assert_eq!(bits(&m, dst), PageBits::SlowAccess, "the grant holds");
}

/// The pages of a memory output that a port of the CPU reaches through a list with no step are fast from the build,
/// and every other page is slow until a place teaches it
/// (memory-access.md "Three views of the one cache"): the top of the Code region (no step) is fast, the flash (no step,
/// not writable) fast for loads, SRAM (behind `Guard`, a step) and the RAM behind `Timed` slow. The first translation
/// of [`two_loads`] compiles its constant-address load at the top of the Code region as memory, and its literal loads
/// from the flash, so the run's one slow load is SRAM's, whose place then teaches SRAM's page.
#[test]
fn a_memory_page_with_no_step_is_fast_from_the_start() {
    let mut options = crate::BuildOptions::new();
    options.jit(sim_engine::EngineConfig::compile_first());
    let mut m = on_matrix_with(false, options);
    let built = [TOP, FLASH, SRAM, LATE_RAM].map(|addr| bits(&m, addr));
    load(&mut m, &two_loads());
    m.run_for(SimDuration::from_ps(50_000_000)).unwrap();
    assert_eq!(
        count(&m, Counter::SlowLoads),
        1,
        "only the load behind Guard"
    );
    let expected = [
        PageBits::Fast,
        PageBits::SlowStore,
        PageBits::SlowAccess,
        PageBits::SlowAccess,
    ];
    assert_eq!(
        built, expected,
        "the top, the flash, behind Guard and Timed"
    );
    assert_eq!(bits(&m, SRAM), PageBits::SlowStore, "its place taught it");
}

/// A page on a list with no step is fast from the build and again after a restore, and so is its neighbor: a load
/// across the two pages of SRAM takes the page test of generated code, so the first page carries no bit of a slow
/// next page. After a deferred writer's grant made the second page slow, a restore to the build's state makes it fast
/// again.
#[test]
fn a_page_with_no_step_is_fast_again_after_a_restore() {
    let mut m = granting();
    let across = |m: &Machine| {
        let addr = SRAM + (1 << PAGE_BITS) - 2;
        m.exec.memory().fast_load(addr, Size::Word).is_some()
    };
    let dst = SRAM + 0x1000;
    let built = m.snapshot().unwrap();
    assert!(across(&m), "from the build");
    assert_eq!(cpu_access(&mut m, WRITER_GO, Some(1), true), Ok(0));
    assert_eq!(bits(&m, dst), PageBits::SlowAccess, "the grant came");
    m.restore(&built).unwrap();
    assert_eq!(
        (bits(&m, dst), across(&m)),
        (PageBits::Fast, true),
        "restored"
    );
}

/// The pages of a memory output on a list with no step read the same cells, so the build lists them as one reader:
/// SRAM's two pages are one entry, listed on the deferred writer's grants that the memory's steps read, and neither page
/// is an entry of its own.
#[test]
fn the_pages_of_a_list_with_no_step_are_one_reader() {
    let m = granting();
    let cache = &m.sys.sh.state.book.cache;
    let page = SRAM >> PAGE_BITS;
    let sram = (0..)
        .map_while(|k| cache.placement(k))
        .map(|run| run.within(page..page + 2))
        .find(|run| run.len() == 2)
        .expect("SRAM's two pages in one placement");
    let cells = &m.sys.sh.state.book.cells;
    let listed = |run: crate::cache::PageRun| {
        run.entries()
            .map(|e| cells.mask_of(e).len())
            .collect::<Vec<_>>()
    };
    let one = listed(sram);
    assert!(
        one.len() == 1 && one[0] > 0,
        "one entry for the run, listed"
    );
    let (first, second) = sram.split_at(page + 1);
    assert_eq!(
        [listed(first), listed(second)],
        [[0], [0]],
        "no page on its own"
    );
}

/// `CFSR` and its `STKERR` bit [DDI0553 rB.z §D1.2.10 p.1471].
const CFSR: u32 = 0xE000_ED28;
const STKERR: u32 = 1 << 12;

/// The core's own bus reaches the core's private part through the core's window: with the main stack in the PPB, an
/// `SVC`'s stacking is refused there (stacking into the PPB is CONSTRAINED UNPREDICTABLE, a `BusFault` or done
/// [DDI0553 rB.z §B8.2 p.267]; the core's window refuses while the core's handler runs), so the core takes a stacking
/// `BusFault`; a tap on the stack's bytes in the core's window sees the refused write.
#[test]
fn the_core_s_own_bus_reaches_its_private_part() {
    // `svc #0; b .` at 0x40, the SVC handler `b .` at 0x44, the main stack at the ITM's offset 0x100.
    let mut code = image(&[0xDF00, 0xE7FE, 0xE7FE], &[(11, 0x44)]);
    code[..2].copy_from_slice(&literal(ITM + 0x100));
    let mut m = on_matrix(false);
    load(&mut m, &code);
    m.add_tap(Tap {
        range: ITM + 0xE0..ITM + 0x100,
        interest: Interest::Stores,
        master: None,
    });
    m.run_for(SimDuration::from_ps(100_000_000)).unwrap();
    let cfsr = debug_read(&mut m, CFSR).unwrap();
    let refused = (m.take_tap_hits().into_iter()).find_map(|h| h.response.err());
    assert_eq!(
        (cfsr & STKERR, refused),
        (STKERR, Some(BusError::Denied)),
        "a stacking BusFault, the window's refusal"
    );
}

/// A restore drops every place and makes every page of the page view slow (places aren't snapshot state): a page a
/// load's place made fast is slow after the restore, its place is gone, and the next load teaches it again.
#[test]
fn a_restore_makes_every_page_slow_until_a_place_teaches_it() {
    let mut m = on_matrix(false);
    let snapshot = m.snapshot().unwrap();
    assert_eq!(cpu_access(&mut m, SRAM, None, true), Ok(0));
    assert_eq!(
        (bits(&m, SRAM), place_stands(&m, SRAM)),
        (PageBits::SlowStore, true)
    );
    m.restore(&snapshot).unwrap();
    assert_eq!(
        (bits(&m, SRAM), place_stands(&m, SRAM)),
        (PageBits::SlowAccess, false)
    );
    assert_eq!(cpu_access(&mut m, SRAM, None, true), Ok(0));
    assert_eq!(bits(&m, SRAM), PageBits::SlowStore, "taught again");
}

/// The program at 0x40 that loads SRAM's first word, then the `Stored` word over and over: `ldr r1, =SRAM;
/// ldr r0, [r1]; ldr r1, =STORED; ldr r0, [r1]; b .-2` with the literals at 0x4C and 0x50.
fn stored_loads() -> Vec<u16> {
    let [a, b] = literal(SRAM);
    let [c, d] = literal(STORED);
    image(
        &[0x4902, 0x6808, 0x4902, 0x6808, 0xE7FD, 0x0000, a, b, c, d],
        &[],
    )
}

// ---------------------------------------------------------------- selectors

/// The `Keyed` selector's registers: its key at 0x0, its gate at 0x4, and whether its handler switches at 0x8.
macro_rules! keyed_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            REG @ 0x0 reset 0x0 { V @ 0:32 rw; }
            GATE @ 0x4 reset 0x0 { V @ 0:32 rw; }
            ARM @ 0x8 reset 0x0 { V @ 0:32 rw; }
            LOCK @ 0xC reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// Where `Keyed`'s registers are, on C-AHB: a store there changes no table of S-AHB's.
const KEYED: u32 = 0x1000_0000;

/// When `Keyed`'s handler switches its key to [`keyed::ANSWERING`], if armed.
const SWITCH_AT: u64 = 20_000_000;

/// The timeline of [`SWITCH_AT`].
fn switch_at() -> impl sim_periph::time::Timeline<Value = bool> {
    sim_periph::time::Step::now(false).then_at(sim_periph::Instant::from_ps(SWITCH_AT), true)
}

/// When `Keyed`'s key turns to [`keyed::ANSWERING`] by a timeline while `ARM` is [`keyed::TIMED`]: no handler runs
/// then, so that instant is no point.
const TIMED_AT: u64 = 30_000_000;

/// The timeline of [`TIMED_AT`].
fn timed_at() -> impl sim_periph::time::Timeline<Value = bool> {
    sim_periph::time::Step::now(false).then_at(sim_periph::Instant::from_ps(TIMED_AT), true)
}

/// `Slow`'s `TICKS`, a timed view (its next edge, every 0.7 ms), behind `Keyed` on S-AHB.
const KEYED_SLOW: u32 = 0x4000_1000;

/// `Ticker`'s `TICKS`, a counter's formula, behind `Keyed` on S-AHB.
const KEYED_TICKER: u32 = 0x4000_2000;

/// `Keyed`'s registers on S-AHB too: `Keyed` is the target of a list of its own port that it is no step on.
const KEYED_S: u32 = 0x4000_3000;

/// An MPU-like selector (memory-access.md "Selectors") on S-AHB's outputs to SRAM and the `Stored` word: its key is
/// its `REG`, which a store writes, or its handler at [`SWITCH_AT`] while `ARM` is 1; while `ARM` is [`keyed::NESTED`]
/// the key reads a cell in a cell, a read that lists no reader, which the handler sets; under the key
/// [`keyed::ANSWERING`] its step answers SRAM's accesses itself, and while its `GATE` is set it refuses every access.
/// Its step reads the key under the selector's table, and the gate, which is no selector's cell.
#[sim_regs_macro::model(regs = keyed_regs)]
pub(crate) mod keyed {
    use sim_periph::access::{Neutral, NeutralAttrs, RegisterAccess, Request, Route, Selector};
    use sim_periph::middleware::MemoryAccessMiddleware;
    use sim_periph::model::Reply;
    use sim_periph::time::Now;
    use sim_periph::{BusError, FieldWrite, State};

    /// The key under which the step answers SRAM's accesses itself.
    pub(crate) const ANSWERING: u32 = 2;
    /// What it answers then.
    pub(crate) const ANSWER: u32 = 0x77;
    /// `ARM`'s value under which the key reads the cell in a cell: [`ANSWERING`] once the handler set it.
    pub(crate) const NESTED: u32 = 2;
    /// `ARM`'s value under which the key reads the timeline [`super::timed_at`].
    pub(crate) const TIMED: u32 = 3;
    /// `ARM`'s value under which `Keyed`'s rule lets its `LOCK` through: the key reads `ARM`, but its value stays.
    pub(crate) const OPEN: u32 = 4;

    /// The selector's description.
    pub struct Keyed {}

    /// A cell in a cell: a read of the inner one lists no reader.
    #[derive(Debug, serde::Serialize, serde::Deserialize)]
    pub(crate) struct Inner(State<bool>);

    impl Clone for Inner {
        fn clone(&self) -> Self {
            Self(State::new(*self.0))
        }
    }

    impl PartialEq for Inner {
        fn eq(&self, other: &Self) -> bool {
            *self.0 == *other.0
        }
    }

    struct Model {
        key: State<u32>,
        gate: State<u32>,
        armed: State<u32>,
        #[default(Inner(State::new(false)))]
        inner: State<Inner>,
    }

    impl Model {
        #[write(REG.V)]
        fn set(&mut self, req: FieldWrite<KeyedReg, u32>) {
            *self.key = req.written();
        }

        /// The rule over `LOCK`: it refuses unless `ARM` is [`OPEN`].
        #[access(LOCK)]
        fn locked(&self, _: &NeutralAttrs) -> RegisterAccess<BusError> {
            if *self.armed == OPEN {
                RegisterAccess::Allow
            } else {
                RegisterAccess::Refuse(BusError::Denied)
            }
        }

        #[write(GATE.V)]
        fn gate(&mut self, req: FieldWrite<KeyedGate, u32>) {
            *self.gate = req.written();
        }

        #[write(ARM.V)]
        fn arm(&mut self, req: FieldWrite<KeyedArm, u32>) {
            *self.armed = req.written();
        }

        #[on(super::switch_at())]
        fn switched(&mut self) {
            match *self.armed {
                1 => *self.key = ANSWERING,
                NESTED => *self.inner = Inner(State::new(true)),
                _ => {}
            }
        }
    }

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        fn request(&self, (): (), req: &Request<Neutral>) -> Route<Neutral> {
            let sram = super::SRAM..super::SRAM + 0x2000;
            let in_sram = sram.contains(&req.addr());
            let route = if *self.gate != 0 {
                Route::answer(Reply::err(BusError::Denied))
            } else if in_sram && *self.key == ANSWERING {
                Route::answer(Reply::ok(ANSWER))
            } else {
                Route::pass()
            };
            if in_sram {
                route.within(sram)
            } else {
                // The `Stored` word's window, or the 1 KiB window of `Slow` or `Ticker`.
                let window = req.addr() & !0x3FF;
                route.within(window..window + 0x400)
            }
        }
    }

    impl Selector for Model {
        type Key = u32;

        fn key(&self) -> u32 {
            let timed = *self.armed == TIMED && Now::default().value(&super::timed_at());
            if *self.armed == NESTED && *self.inner.0 || timed {
                return ANSWERING;
            }
            *self.key
        }
    }
}

/// Pure middleware that passes every access and reads nothing: a step on a list whose target is `Keyed`, which is
/// no step there.
#[sim_regs_macro::model]
pub(crate) mod passing {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;

    /// The step's description.
    pub struct Passing {}

    struct Model {}

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        fn request(&self, (): (), _: &Request<Neutral>) -> Route<Neutral> {
            Route::pass()
        }
    }
}

/// The test board of a selector: the core's ports are inputs of a matrix; C-AHB reaches the flash and `Keyed`'s
/// registers, S-AHB SRAM, the `Stored` word, `Slow`'s and `Ticker`'s `TICKS`, all behind `Keyed`, so `Keyed` selects
/// S-AHB's tables, and `Keyed`'s registers at [`KEYED_S`] behind `Passing`.
#[derive(Composite)]
struct OnKeyed {
    cpu: CortexM,
    hclk: FixedClock,
    flash: MemoryBlock,
    sram: MemoryBlock,
    stored: Stored,
    keyed: keyed::Keyed,
    passing: passing::Passing,
    slow: super::kinds_tests::slow::Slow,
    ticker: super::kinds_tests::ticker::Ticker,
    matrix: BusMatrix,
}

/// [`OnKeyed`], built with `options` and a counting recorder.
fn on_keyed(mut options: crate::BuildOptions) -> Machine {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).unwrap())
        .build();
    hclk.clock().to(cpu.processor_clock());
    let (flash, sram) = (
        MemoryBlock::new(Memory::flash(0x1000)),
        MemoryBlock::new(Memory::ram(0x2000)),
    );
    let (stored, keyed, matrix) = (Stored::default(), keyed::Keyed::default(), BusMatrix::new());
    let c_ahb = matrix.input(cpu.port(CorePort::CAhb));
    let s_ahb = matrix.input(cpu.port(CorePort::SAhb));
    matrix
        .output(FLASH..FLASH + 0x1000)
        .to(&flash)
        .from([c_ahb]);
    matrix.output(KEYED..KEYED + 0x400).to(&keyed).from([c_ahb]);
    let passing = passing::Passing::default();
    (matrix.output(KEYED_S..KEYED_S + 0x400))
        .with(passing.middleware())
        .to(&keyed)
        .from([s_ahb]);
    (matrix.output(SRAM..SRAM + 0x2000))
        .with(keyed.middleware())
        .to(&sram)
        .from([s_ahb]);
    (matrix.output(STORED..STORED + 0x400))
        .with(keyed.middleware())
        .to(&stored)
        .from([s_ahb]);
    let (slow, ticker) = (
        super::kinds_tests::slow::Slow::default(),
        super::kinds_tests::ticker::Ticker::default(),
    );
    (matrix.output(KEYED_SLOW..KEYED_SLOW + 0x400))
        .with(keyed.middleware())
        .to(&slow)
        .from([s_ahb]);
    (matrix.output(KEYED_TICKER..KEYED_TICKER + 0x400))
        .with(keyed.middleware())
        .to(&ticker)
        .from([s_ahb]);
    let board = OnKeyed {
        cpu,
        hclk,
        flash,
        sram,
        stored,
        keyed,
        passing,
        slow,
        ticker,
        matrix,
    };
    options.profiler(Recorder::counting());
    Machine::build_with(&board, options).unwrap()
}

/// The CPU's store of `key` to `Keyed`'s `REG`: the selector's new key, which S-AHB's accesses take from the next
/// one on.
fn select(m: &mut Machine, key: u32) {
    assert_eq!(cpu_access(m, KEYED, Some(key), true), Ok(0), "key {key}");
}

/// Whether the engine's current view lets a load of SRAM's first word through.
fn fast(m: &Machine) -> bool {
    m.exec.memory().fast_load(SRAM, Size::Word).is_some()
}

/// The bytes of the engine's page tables: one load and one store table per view.
fn tables(m: &Machine) -> usize {
    m.exec.memory_use().page_tables
}

/// The kind bits of the load entry of the `Stored` word in the cache's current view.
fn stored_kind(m: &Machine) -> u8 {
    let slot = m.find::<Stored>("stored").unwrap().slot().index();
    let images = &m.sys.sh.state.book.cache.images;
    images
        .view(slot, STORED, 0)
        .map_or(0, |id| images.kinds(id))
}

/// The program at 0x40 that loads SRAM's first word over and over: `ldr r1, =SRAM; ldr r0, [r1]; b .-2` with the
/// literal at 0x48.
fn sram_loop() -> Vec<u16> {
    let [a, b] = literal(SRAM);
    image(&[0x4901, 0x6808, 0xE7FD, 0x0000, a, b], &[])
}

/// The program at 0x40 that stores `key` to `Keyed`'s `REG`, then loads the `Stored` word over and over:
/// `ldr r1, =KEYED; movs r0, #key; str r0, [r1]; ldr r1, =STORED; ldr r0, [r1]; b .-2` with the literals at 0x4C and
/// 0x50.
fn key_then_stored(key: u8) -> Vec<u16> {
    let [a, b] = literal(KEYED);
    let [c, d] = literal(STORED);
    let movs = 0x2000 | u16::from(key);
    image(
        &[0x4902, movs, 0x6008, 0x4902, 0x6808, 0xE7FD, a, b, c, d],
        &[],
    )
}

/// The program at 0x40 that stores [`keyed::ANSWERING`] to `Keyed`'s `REG`, then loads SRAM's first word once:
/// `ldr r1, =KEYED; movs r0, #2; str r0, [r1]; ldr r1, =SRAM; ldr r0, [r1]; b .` with the literals at 0x4C and 0x50.
fn key_then_sram() -> Vec<u16> {
    let [a, b] = literal(KEYED);
    let [c, d] = literal(SRAM);
    image(
        &[0x4902, 0x2002, 0x6008, 0x4902, 0x6808, 0xE7FE, a, b, c, d],
        &[],
    )
}

/// The CPU's `r0`.
fn r0(m: &Machine) -> u32 {
    m.core::<CortexM>().unwrap().registers().r[0]
}

/// The options of [`on_keyed`] with load kinds off: each load of the `Stored` word in a run takes the slow path through
/// the chains.
fn no_load_kinds() -> crate::BuildOptions {
    let mut options = crate::BuildOptions::new();
    options.image_off(sim_engine::ImageKind::Load);
    options
}

/// The engine's view follows the CPU's table key, the tuple of its ports' keys, which S-AHB's selector picks: a new
/// key switches the engine to a fresh view, where SRAM's page is slow; back to the first key, the first view is as it
/// was.
#[test]
fn the_engine_s_view_follows_the_cpu_s_table_key() {
    let mut m = on_keyed(no_load_kinds());
    load(&mut m, &stored_loads());
    m.run_for(SimDuration::from_ps(50_000_000)).unwrap();
    assert!(fast(&m), "the run's load made SRAM's page fast");
    for key in 1..=3 {
        select(&mut m, key);
        assert!(!fast(&m), "key {key}: a fresh view");
        assert_eq!(cpu_access(&mut m, STORED, None, true), Ok(0));
    }
    select(&mut m, 0);
    assert!(fast(&m), "the first view, as it was");
}

/// A selector's store inside a run switches the view through the slow path's bus context when the run ends, and the
/// run's evictions follow the switch: with key 1 the least recently used of S-AHB's four tables (a selection uses its
/// key's table), the run's key 4 evicts key 1's view after its switch, and the next new tuple's view takes its slot.
#[test]
fn a_key_stored_in_a_run_switches_the_view_when_the_run_ends() {
    let mut m = on_keyed(no_load_kinds());
    load(&mut m, &key_then_stored(4));
    assert_eq!(cpu_access(&mut m, SRAM, None, true), Ok(0));
    for key in 1..=3 {
        select(&mut m, key);
        assert_eq!(cpu_access(&mut m, STORED, None, true), Ok(0));
    }
    select(&mut m, 0);
    assert!(fast(&m), "the first view");
    let views = tables(&m);
    m.run_for(SimDuration::from_ps(50_000_000)).unwrap();
    assert!(
        tables(&m) > views,
        "the run switched to a fresh view, of key 4"
    );
    let views = tables(&m);
    select(&mut m, 1);
    assert_eq!(
        (fast(&m), tables(&m)),
        (false, views),
        "S-AHB lost key 1 in the run: its view was evicted after the switch, and key 1's new view took its slot"
    );
}

/// After a selector switches to a new key, a load teaches that key's page view fast (the machine's and the engine's),
/// and a switch back finds the first key's pages still fast.
#[test]
fn a_switched_key_s_pages_are_taught_fast() {
    let mut m = on_keyed(crate::BuildOptions::new());
    assert_eq!(cpu_access(&mut m, SRAM, None, true), Ok(0));
    assert_eq!(
        bits(&m, SRAM),
        PageBits::SlowStore,
        "key 0's load taught it"
    );
    select(&mut m, 1);
    assert_eq!(m.sys.sh.state.book.cache.view(), m.sys.chains().cpu_view());
    assert_ne!(
        m.sys.chains().cpu_view(),
        TableKey::UNSELECTED,
        "key 1's view"
    );
    assert_eq!(
        (bits(&m, SRAM), fast(&m)),
        (PageBits::SlowAccess, false),
        "key 1's page view is fresh"
    );
    assert_eq!(cpu_access(&mut m, SRAM, None, true), Ok(0));
    assert_eq!(
        (bits(&m, SRAM), fast(&m)),
        (PageBits::SlowStore, true),
        "a load teaches key 1's page view"
    );
    select(&mut m, 0);
    assert_eq!(
        (bits(&m, SRAM), fast(&m)),
        (PageBits::SlowStore, true),
        "the first key's pages are still fast"
    );
}

/// The pages of a list with no step (flash, on C-AHB) are alike in every view: a fresh view of a new key has them as
/// the view before, the machine's and the engine's, while SRAM behind `Keyed` waits for its place; after a restore,
/// which slows every view and teaches the current one's, a parked view takes them when it is current again.
#[test]
fn a_view_takes_the_pages_of_a_list_with_no_step_from_the_view_before() {
    let mut m = on_keyed(crate::BuildOptions::new());
    let flash = |m: &Machine| {
        let engine = m.exec.memory().fast_load(FLASH, Size::Word).is_some();
        (bits(m, FLASH), engine)
    };
    let loads = (PageBits::SlowStore, true);
    assert_eq!(flash(&m), loads, "key 0: fast for loads from the build");
    select(&mut m, 1);
    assert_eq!(flash(&m), loads, "key 1's fresh view");
    assert_eq!(bits(&m, SRAM), PageBits::SlowAccess, "behind a step");
    load(&mut m, &image(&[0xE7FE], &[]));
    m.run_for(SimDuration::from_ps(1_000_000)).unwrap();
    let snapshot = m.snapshot().unwrap();
    m.restore(&snapshot).unwrap();
    select(&mut m, 0);
    assert_eq!(flash(&m), loads, "key 0's view, parked at the restore");
}

/// A tap and a flip slow the pages of every view: a store tap slows a parked view's stores, and a flip of a cell the
/// places read (`Keyed`'s gate) a parked view's page, its engine bits once the view is current again.
#[test]
fn a_tap_and_a_flip_slow_the_pages_of_every_view() {
    let mut m = on_keyed(crate::BuildOptions::new());
    assert_eq!(cpu_access(&mut m, SRAM, None, true), Ok(0));
    select(&mut m, 1);
    assert_eq!(cpu_access(&mut m, SRAM, None, true), Ok(0));
    assert_eq!(cpu_access(&mut m, SRAM, Some(0), true), Ok(0));
    assert_eq!(bits(&m, SRAM), PageBits::Fast, "key 1's stores taught too");
    // A fresh view of key 3, parked with every page slow, which the tap and the flip find slow already.
    select(&mut m, 3);
    select(&mut m, 0);
    let _tap = m.add_tap(Tap {
        range: SRAM..SRAM + 4,
        interest: Interest::Stores,
        master: None,
    });
    select(&mut m, 1);
    assert_eq!(
        bits(&m, SRAM),
        PageBits::SlowStore,
        "a store tap slowed the stores of the parked view too"
    );
    assert_eq!(cpu_access(&mut m, KEYED + 4, Some(1), true), Ok(0));
    select(&mut m, 0);
    assert_eq!(
        (bits(&m, SRAM), fast(&m)),
        (PageBits::SlowAccess, false),
        "the gate's flip slowed the parked view's page, its engine bits once it is current"
    );
}

/// A word with a kind under one key has its own kind (or none) under the other, and the first key's kind is back
/// after the switch back; a flip of a cell the word's place read (`Keyed`'s gate) clears every view's kind of it.
#[test]
fn a_selector_switch_keeps_each_view_s_kinds() {
    let mut m = on_keyed(crate::BuildOptions::new());
    assert_eq!(cpu_access(&mut m, STORED, None, true), Ok(0));
    assert_eq!(stored_kind(&m), sim_types::image::KIND_LOAD, "key 0's");
    select(&mut m, 1);
    assert_eq!(stored_kind(&m), 0, "key 1 has its own: none yet");
    assert_eq!(cpu_access(&mut m, STORED, None, true), Ok(0));
    assert_eq!(stored_kind(&m), sim_types::image::KIND_LOAD, "key 1's own");
    select(&mut m, 0);
    assert_eq!(
        stored_kind(&m),
        sim_types::image::KIND_LOAD,
        "key 0's is back"
    );
    // A fresh view of key 3, parked with no kind, which the flip finds clear.
    select(&mut m, 3);
    select(&mut m, 0);
    assert_eq!(cpu_access(&mut m, KEYED + 4, Some(1), true), Ok(0));
    assert_eq!(stored_kind(&m), 0, "the gate's flip cleared key 0's");
    select(&mut m, 1);
    assert_eq!(stored_kind(&m), 0, "and key 1's");
}

/// A view the chains evict drops its image entries and its pages: back at an evicted key, the fresh view has neither
/// the `Stored` word's kind nor SRAM's page.
#[test]
fn an_evicted_view_drops_its_image_entries() {
    let mut m = on_keyed(crate::BuildOptions::new());
    assert_eq!(cpu_access(&mut m, SRAM, None, true), Ok(0));
    assert_eq!(cpu_access(&mut m, STORED, None, true), Ok(0));
    assert_eq!(stored_kind(&m), sim_types::image::KIND_LOAD);
    for key in 1..=4 {
        select(&mut m, key);
        assert_eq!(cpu_access(&mut m, STORED, None, true), Ok(0));
    }
    assert_eq!(
        m.sys.sh.state.book.cache.parked_views(),
        (3, 3),
        "the views of keys 1 to 3 are parked; key 0's went with its table"
    );
    select(&mut m, 0);
    assert_eq!(
        (stored_kind(&m), bits(&m, SRAM)),
        (0, PageBits::SlowAccess),
        "key 4 evicted key 0's view: a fresh one"
    );
}

/// The swap takes effect for the next access after the selector's write commits: in the same instant, and in a run,
/// where the load right after the selector's store reads the new key's answer, not SRAM's fast page.
#[test]
fn the_swap_takes_effect_for_the_next_access() {
    let mut m = on_keyed(crate::BuildOptions::new());
    assert_eq!(cpu_access(&mut m, SRAM, None, true), Ok(0));
    select(&mut m, keyed::ANSWERING);
    assert_eq!(
        cpu_access(&mut m, SRAM, None, true),
        Ok(keyed::ANSWER),
        "the next access, in the same instant"
    );
    let mut m = on_keyed(crate::BuildOptions::new());
    load(&mut m, &key_then_sram());
    assert_eq!(cpu_access(&mut m, SRAM, None, true), Ok(0));
    assert!(fast(&m), "SRAM's page is fast under key 0");
    m.run_for(SimDuration::from_ps(50_000_000)).unwrap();
    assert_eq!(r0(&m), keyed::ANSWER, "the load right after the store");
}

/// `R2-M01`: a step under the selector's owner records none of the selector's cells: `Keyed`'s step reads its key, and
/// the key's change marks no place; back at the first key, its place serves again.
#[test]
fn a_step_under_the_owner_records_no_selector_cell() {
    let mut m = on_keyed(crate::BuildOptions::new());
    assert_eq!(cpu_access(&mut m, SRAM, None, true), Ok(0));
    select(&mut m, 1);
    assert!(
        !m.sys.sh.state.book.cache.marks_places(),
        "the key's change marked no place"
    );
    select(&mut m, 0);
    assert!(place_stands(&m, SRAM), "key 0's place, as it was");
}

/// Blocks compiled under a key run only under it: a new key's view compiles its own, a switch back runs the first
/// key's again, and an evicted key's blocks go with its view.
#[test]
fn a_block_under_an_evicted_key_is_invalidated() {
    let mut m = on_keyed(crate::BuildOptions::new());
    load(&mut m, &sram_loop());
    let translations = |m: &mut Machine| m.profiler().counts()[Counter::Translations];
    let run = |m: &mut Machine| m.run_for(SimDuration::from_ps(5_000_000)).unwrap();
    run(&mut m);
    let first = translations(&mut m);
    select(&mut m, 1);
    run(&mut m);
    let second = translations(&mut m);
    assert!(second > first, "key 1's view compiles its own blocks");
    select(&mut m, 0);
    run(&mut m);
    assert_eq!(translations(&mut m), second, "key 0's blocks run again");
    let garbage = m.exec.memory_use().garbage;
    for key in 3..=6 {
        select(&mut m, key);
        assert_eq!(cpu_access(&mut m, SRAM, None, true), Ok(0));
    }
    assert!(
        m.exec.memory_use().garbage > garbage,
        "keys 0 and 1 lost their tables: their views' blocks are invalidated"
    );
}

/// The CPU's `r0`, whether its engine view is the cache's, and whether SRAM's first word loads fast, after a run of
/// [`sram_loop`] with `Keyed`'s handler armed, to `end` in slices of `slice` ps, from a restore of a snapshot taken
/// at `restore` ps if any.
fn handled(end: u64, slice: u64, restore: Option<u64>) -> (u32, bool, bool) {
    let mut m = on_keyed(crate::BuildOptions::new());
    load(&mut m, &sram_loop());
    assert_eq!(cpu_access(&mut m, KEYED + 8, Some(1), true), Ok(0));
    let mut at = 0;
    let to = |m: &mut Machine, at: &mut u64, end: u64| {
        while *at < end {
            let step = slice.min(end - *at);
            m.run_for(SimDuration::from_ps(step)).unwrap();
            *at += step;
        }
    };
    if let Some(t) = restore {
        to(&mut m, &mut at, t);
        let snapshot = m.snapshot().unwrap();
        to(&mut m, &mut at, end);
        m.restore(&snapshot).unwrap();
        at = t;
    }
    to(&mut m, &mut at, end);
    let same = m.sys.sh.state.book.cache.view() == m.sys.chains().cpu_view();
    (r0(&m), same, fast(&m))
}

/// An `#[on(..)]` handler that writes the selector's cell switches the CPU's view: the loads before it read SRAM
/// through its fast page, and the next load after it, a JIT fast one in the old view, reads the new key's answer; in
/// one run, in split runs, and after a restore.
#[test]
fn a_selector_cell_written_by_a_handler_switches_the_cpu_s_view() {
    let before = handled(SWITCH_AT - 5_000_000, 50_000_000, None);
    assert_eq!(
        before,
        (0, true, true),
        "SRAM's word before the handler, loaded fast"
    );
    for (slice, restore) in [
        (50_000_000, None),
        (1_000_000, None),
        (3_000_000, None),
        (50_000_000, Some(10_000_000)),
    ] {
        let (r0, same, _) = handled(SWITCH_AT + 10_000_000, slice, restore);
        assert_eq!(
            (r0, same),
            (keyed::ANSWER, true),
            "slices of {slice} ps, restored at {restore:?}"
        );
    }
}

/// A selector whose computation read what lists no reader (`Keyed`'s key reads a cell in a cell while `ARM` is
/// [`keyed::NESTED`]) is computed again at every point: after its handler set that cell, which flips nothing the key
/// lists, the next access takes the key it then computes, and the CPU's view switches.
#[test]
fn a_selector_that_lists_no_reader_is_computed_at_every_point() {
    let mut m = on_keyed(crate::BuildOptions::new());
    load(&mut m, &image(&[0xE7FE], &[]));
    let armed = cpu_access(&mut m, KEYED + 8, Some(keyed::NESTED), true);
    assert_eq!(armed, Ok(0));
    assert_eq!(cpu_access(&mut m, SRAM, None, true), Ok(0));
    let first = m.sys.chains().cpu_view();
    m.run_for(SimDuration::from_ps(SWITCH_AT + 1_000_000))
        .unwrap();
    assert_eq!(cpu_access(&mut m, SRAM, None, true), Ok(0));
    assert_ne!(
        m.sys.chains().cpu_view(),
        first,
        "computed again: the key the handler's cell gives"
    );
}

/// A selector whose owner's slot is out of the table (a chain access its own handler issues) keeps its key and stays
/// stale, so the next point computes it.
#[test]
fn a_selector_whose_owner_is_out_of_the_table_stays_stale() {
    let mut m = on_keyed(crate::BuildOptions::new());
    select(&mut m, 1);
    let s = m.find::<keyed::Keyed>("keyed").unwrap().slot().index() as usize;
    let stale = m.with_cx(|sys, cx| {
        // `Keyed` is the board's only step owner, so its selector is owner 0.
        sys.sh.state.book.cache.stale_selector(0);
        let slot = crate::host::take_slot(&mut sys.sh, s);
        let req = Request::new(SRAM, Size::Word, None, sys.now(), Attrs::software(true));
        let _ = sys.access(cx, &req);
        // `sh.slots` holds the slots from slot 1 on (slot 0 is the core's), so slot `s` is at `s - 1`.
        sys.sh.slots[s - 1] = slot;
        sys.sh.state.book.cache.has_stale_selectors()
    });
    assert!(
        stale,
        "still stale after an access with its owner out of the table"
    );
    assert_eq!(cpu_access(&mut m, SRAM, None, true), Ok(0));
    assert!(
        !m.sys.sh.state.book.cache.has_stale_selectors(),
        "computed at the next access"
    );
}

/// A selector that changes many times between accesses of its port keeps the views and the page tables bounded by
/// the port's tables (design-leads.md "Tables and keys"): each new key takes a table at once, so past the first
/// eviction a key no access used evicts the least recently used one, and its view goes with it.
#[test]
fn a_selector_changed_between_accesses_keeps_the_views_bounded() {
    let mut m = on_keyed(crate::BuildOptions::new());
    for key in 1..=4 {
        select(&mut m, key);
    }
    let (views, parked) = (tables(&m), m.sys.sh.state.book.cache.parked_views());
    for key in 5..=40 {
        select(&mut m, key);
    }
    assert_eq!(
        (tables(&m), m.sys.sh.state.book.cache.parked_views()),
        (views, parked),
        "as many views as S-AHB has tables"
    );
}

/// A selector whose key reads a timeline (`Keyed`'s while `ARM` is [`keyed::TIMED`]) follows the timeline's change,
/// though no cell flips there: its walk's expiry keeps it stale, so a point after the change computes it, and the
/// CPU's view switches.
#[test]
fn a_selector_that_reads_a_timeline_follows_its_change() {
    let mut m = on_keyed(crate::BuildOptions::new());
    load(&mut m, &image(&[0xE7FE], &[]));
    let armed = cpu_access(&mut m, KEYED + 8, Some(keyed::TIMED), true);
    assert_eq!(armed, Ok(0));
    assert_eq!(cpu_access(&mut m, SRAM, None, true), Ok(0));
    let first = m.sys.chains().cpu_view();
    m.run_for(SimDuration::from_ps(TIMED_AT + 1_000_000))
        .unwrap();
    assert_eq!(cpu_access(&mut m, SRAM, None, true), Ok(0));
    assert_ne!(
        m.sys.chains().cpu_view(),
        first,
        "the key the timeline turned to"
    );
}

/// A selector left stale at a run's last point is current at the next run's first access: `Keyed`'s timeline turns
/// at [`TIMED_AT`], after the run's last point, the handler at [`SWITCH_AT`], and with no access after it, so the
/// run's end computes the key, and the engine's view, which the next run's accesses take, is the new key's.
#[test]
fn a_selector_stale_at_a_run_s_end_is_current_at_the_next_run() {
    let mut m = on_keyed(crate::BuildOptions::new());
    load(&mut m, &sram_loop());
    let armed = cpu_access(&mut m, KEYED + 8, Some(keyed::TIMED), true);
    assert_eq!(armed, Ok(0));
    let first = m.sys.chains().cpu_view();
    m.run_for(SimDuration::from_ps(TIMED_AT + 5_000_000))
        .unwrap();
    let view = m.sys.chains().cpu_view();
    assert_ne!(view, first, "computed at the run's end");
    assert_eq!(m.sys.sh.state.book.cache.view(), view, "the engine's view");
}

/// A restore computes the selector again: after a snapshot at key 0, a store of [`keyed::ANSWERING`], and the
/// restore, S-AHB's next load runs under key 0, not the stale port key, so the next store of `ANSWERING` finds no
/// place that load left in that key's table.
#[test]
fn a_restore_computes_the_selector_again() {
    let mut m = on_keyed(crate::BuildOptions::new());
    assert_eq!(cpu_access(&mut m, SRAM, None, true), Ok(0));
    load(&mut m, &image(&[0xE7FE], &[]));
    m.run_for(SimDuration::from_ps(1_000_000)).unwrap();
    let snapshot = m.snapshot().unwrap();
    select(&mut m, keyed::ANSWERING);
    m.restore(&snapshot).unwrap();
    assert_eq!(cpu_access(&mut m, SRAM, None, true), Ok(0), "key 0");
    select(&mut m, keyed::ANSWERING);
    assert_eq!(
        cpu_access(&mut m, SRAM, None, true),
        Ok(keyed::ANSWER),
        "key 2's answer"
    );
}

/// An owner that is also the target of a list of its own port it is no step on keeps that list's reads in its
/// places: `Keyed`'s rule over `LOCK` reads `ARM`, which its key reads too but doesn't follow, and the place keeps
/// its refusal; a store of [`keyed::OPEN`] to `ARM` keeps the key and drops the place, so S-AHB's next access of
/// `LOCK` runs the rule again and goes through.
#[test]
fn a_target_s_rule_reads_stay_in_its_own_port_s_places() {
    let mut m = on_keyed(crate::BuildOptions::new());
    let lock = KEYED_S + 0xC;
    for _ in 0..2 {
        assert_eq!(cpu_access(&mut m, lock, None, true), Err(BusError::Denied));
    }
    let view = m.sys.chains().cpu_view();
    let open = cpu_access(&mut m, KEYED + 8, Some(keyed::OPEN), true);
    assert_eq!(open, Ok(0));
    assert_eq!(m.sys.chains().cpu_view(), view, "the key stays");
    assert_eq!(
        cpu_access(&mut m, lock, None, true),
        Ok(0),
        "the rule runs again"
    );
}

/// A flip while a view is parked allocates nothing in steady state: the pending lists of the page views (SRAM's page)
/// and of the image entries (the `Stored` word's kind) go from view to view as the views switch.
#[test]
fn a_flip_while_a_view_is_parked_does_not_allocate() {
    let mut m = on_keyed(crate::BuildOptions::new());
    let round = |m: &mut Machine| {
        for key in [1, 0] {
            for addr in [SRAM, STORED] {
                assert_eq!(cpu_access(m, addr, None, true), Ok(0));
            }
            select(m, key);
            for gate in [1, 0] {
                assert_eq!(cpu_access(m, KEYED + 4, Some(gate), true), Ok(0));
            }
        }
    };
    for _ in 0..4 {
        round(&mut m);
    }
    // The test binary's counting allocator (`machine::profiler`'s tests install it) tallies this thread's allocations.
    sim_engine::set_attribution(true);
    round(&mut m);
    let allocs = sim_engine::take_allocs();
    sim_engine::set_attribution(false);
    assert_eq!(allocs.count, 0, "{allocs:?}");
}

/// A harness's test core and `Keyed` in front of a RAM at [`SRAM`] on the core's one port: no part acts at
/// instant 0, so the start is quiet.
struct QuietKeyed {
    core: TestCorePart,
    keyed: keyed::Keyed,
    ram: MemoryBlock,
    matrix: BusMatrix,
}

impl Component for QuietKeyed {}

impl Register for QuietKeyed {
    fn register(&self, at: &mut Flatten) {
        at.field("core", &self.core);
        at.field("keyed", &self.keyed);
        at.field("ram", &self.ram);
        at.field("matrix", &self.matrix);
    }
}

/// The machine computes the selectors as it starts, also at a quiet start: the CPU's first access runs under the
/// key of the selector's value, so it keeps the first view, and takes no table for the key before.
#[test]
fn a_quiet_start_computes_the_cpu_s_key() {
    let (core, keyed) = (TestCorePart::new(Vec::new()), keyed::Keyed::default());
    let (ram, matrix) = (MemoryBlock::new(Memory::new(0x2000)), BusMatrix::new());
    matrix.input(core.port(TestPort::P0));
    (matrix.output(SRAM..SRAM + 0x2000))
        .with(keyed.middleware())
        .to(&ram);
    let rig = QuietKeyed {
        core,
        keyed,
        ram,
        matrix,
    };
    let mut m = Machine::build(&rig).unwrap();
    let core = MasterPort::from_parts(0, TestPort::P0.index());
    let read = sim_periph::access::Request::read(SRAM).issued_by(core);
    assert_eq!(m.test_access(TestAccess::of(&read)), Ok(Ok(0)));
    assert_eq!(
        m.sys.chains().cpu_view(),
        TableKey::UNSELECTED,
        "the first view: the key of value 0"
    );
}

/// A harness's test core and `Keyed` behind its own middleware on the core's one port.
struct SelfKeyed {
    core: TestCorePart,
    keyed: keyed::Keyed,
    matrix: BusMatrix,
}

impl Component for SelfKeyed {}

impl Register for SelfKeyed {
    fn register(&self, at: &mut Flatten) {
        at.field("core", &self.core);
        at.field("keyed", &self.keyed);
        at.field("matrix", &self.matrix);
    }
}

/// A selector's owner that is both a step and the target of one list is refused at the build: the places of that
/// list would drop its rules' reads with the reads its key stands for.
#[test]
fn a_selector_owner_that_is_step_and_target_of_one_list_is_refused() {
    let (core, keyed, matrix) = (
        TestCorePart::new(Vec::new()),
        keyed::Keyed::default(),
        BusMatrix::new(),
    );
    matrix.input(core.port(TestPort::P0));
    (matrix.output(KEYED_S..KEYED_S + 0x400))
        .with(keyed.middleware())
        .to(&keyed);
    let rig = SelfKeyed {
        core,
        keyed,
        matrix,
    };
    let built = Machine::build(&rig);
    assert!(
        matches!(built, Err(crate::BuildError::SelectorOnItsOwnList(_))),
        "{:?}",
        built.err()
    );
}

/// The kind bits of the load entry of the word at `addr`, the first of the window of the part `name`, a register with a
/// `&self` read method, in the cache's current view.
fn word_kind<T: sim_periph::model::Description>(m: &Machine, name: &str, addr: u32) -> u8 {
    let slot = m.find::<T>(name).unwrap().slot().index();
    let images = &m.sys.sh.state.book.cache.images;
    (images.view(slot, addr, 0)).map_or(0, |id| images.kinds(id))
}

/// Loads of the word at `addr`, 10 µs apart (a memo settles in a later instant), until the place of the current key
/// teaches its kind, at most 64 (a failed try doubles the wait); the core spins between them.
fn teach(m: &mut Machine, kinded: impl Fn(&Machine) -> bool, addr: u32) {
    load(m, &image(&[0xE7FE], &[]));
    for _ in 0..64 {
        if kinded(m) {
            return;
        }
        assert!(cpu_access(m, addr, None, true).is_ok());
        m.run_for(SimDuration::from_ps(10_000_000)).unwrap();
    }
    assert!(kinded(m), "taught at {addr:#x}");
}

/// A view made under one key is that key's: key 0 and key 1 each make their own view of `Slow`'s timed `TICKS`, and
/// back at key 0 its kind is kept, serving the word both views share. The view's expiry while key 1 is current
/// clears it in key 0's parked view too, so key 0's kind is 0 at the switch back (its pending byte).
#[test]
fn a_view_made_under_a_key_is_kept_per_view_and_expires_in_every_view() {
    use sim_types::image::KIND_LOAD;
    let mut m = on_keyed(crate::BuildOptions::new());
    let kind = |m: &Machine| word_kind::<super::kinds_tests::slow::Slow>(m, "slow", KEYED_SLOW);
    let viewed = |m: &Machine| kind(m) == KIND_LOAD;
    teach(&mut m, viewed, KEYED_SLOW);
    select(&mut m, 1);
    assert_eq!(kind(&m), 0, "key 1 has no view yet");
    teach(&mut m, viewed, KEYED_SLOW);
    select(&mut m, 0);
    assert_eq!(kind(&m), KIND_LOAD, "key 0's view, kept");
    select(&mut m, 1);
    m.run_for(SimDuration::from_ps(1_000_000_000)).unwrap();
    assert_eq!(kind(&m), 0, "expired in key 1's view");
    select(&mut m, 0);
    assert_eq!(kind(&m), 0, "and in key 0's, at the switch back");
}

/// A formula made under one key is that key's: key 0 and key 1 each make their own formula of `Ticker`'s `TICKS`,
/// and back at key 0 its kind is kept.
#[test]
fn a_formula_made_under_a_key_is_kept_per_view() {
    use sim_types::image::KIND_FORMULA;
    let mut m = on_keyed(crate::BuildOptions::new());
    let kind =
        |m: &Machine| word_kind::<super::kinds_tests::ticker::Ticker>(m, "ticker", KEYED_TICKER);
    let formula = |m: &Machine| kind(m) == KIND_FORMULA;
    teach(&mut m, formula, KEYED_TICKER);
    select(&mut m, 1);
    assert_eq!(kind(&m), 0, "key 1 has no formula yet");
    teach(&mut m, formula, KEYED_TICKER);
    select(&mut m, 0);
    assert_eq!(kind(&m), KIND_FORMULA, "key 0's formula, kept");
}

/// The program at 0x40 that loads the `Stored` word, a word of `Guard`'s window without a register, and SRAM's first
/// word, then makes the access `last` (`ldr r0, [r1]` or `str r0, [r1]`) at `at`, whose fault's handler spins at 0x50:
/// `ldr r1, =..; ldr r0, [r1]` three times, `ldr r1, =at; last; b .`, with the literals from 0x54.
fn classed_accesses(last: u16, at: u32) -> Vec<u16> {
    let program = [
        0x4904, 0x6808, 0x4904, 0x6808, 0x4904, 0x6808, 0x4904, last, 0xE7FE, 0x0000,
    ];
    let literals = [STORED, GUARD + 0x100, SRAM, at].map(literal);
    let code: Vec<u16> = program.into_iter().chain(literals.concat()).collect();
    image(&code, &[(3, 0x50)])
}

/// The guest-rooted `access` and `mmio` stacks the profile of a run of [`classed_accesses`] counts.
fn booked_classes(last: u16, at: u32) -> Vec<String> {
    let mut m = on_matrix_recorded(false, crate::BuildOptions::new(), Recorder::full());
    load(&mut m, &classed_accesses(last, at));
    m.run_for(SimDuration::from_ps(50_000_000)).unwrap();
    let pcs = [0x42, 0x46, 0x4A, 0x4E].map(|offset| format!("guest:0x{:08x}", FLASH + offset));
    let profile = m.profiler().collect();
    let mut booked: Vec<String> = (profile.samples())
        .filter(|(stack, values)| values[1] > 0 && pcs.contains(&stack.frames[0].name))
        .filter(|(stack, _)| matches!(stack.frames[1].name.as_str(), "access" | "mmio"))
        .map(|(stack, _)| {
            let frames: Vec<&str> = stack.frames.iter().map(|f| f.name.as_str()).collect();
            frames.join(" <- ")
        })
        .collect();
    booked.sort_unstable();
    booked
}

/// On a core whose ports an interconnect attaches, the profile books each slow access with the reason of the target
/// of its port's list (profiling.md "MMIO and slow-path reasons") and names the register the access reaches: a window
/// is `mmio`, with the `Stored` word's register named and no register for `Guard`'s offset without one; memory behind a
/// step is `stack`; a store to flash is `readonly`; an address no output decodes is `unmapped`.
#[test]
fn a_slow_access_on_the_chains_is_booked_with_its_target_s_reason() {
    let at = |offset: u32, rest: &str| format!("guest:0x{:08x} <- {rest}", FLASH + offset);
    let windows = [
        at(0x42, "access <- load mmio"),
        at(0x42, "mmio <- reg:stored.REG r"),
        at(0x46, "access <- load mmio"),
        at(0x46, "mmio"),
        at(0x4A, "access <- load stack"),
    ];
    let with = |last: &str| {
        let mut all = windows.to_vec();
        all.push(at(0x4E, last));
        all
    };
    assert_eq!(
        booked_classes(0x6008, FLASH),
        with("access <- store readonly")
    );
    assert_eq!(
        booked_classes(0x6808, 0x5000_0000),
        with("access <- load unmapped")
    );
}

/// S-AHB never reaches FLASH [RM0456 r7 Figure 1 p.131, §2.1.3 p.132]: on a board whose flash output only C-AHB
/// reaches, an access issued on S-AHB at the flash's address answers the default slave's error, while C-AHB reads the
/// flash (the core's port rule never issues it on S-AHB, so the seam `Machine::chain_access` issues it).
#[test]
fn an_s_ahb_access_to_flash_answers_the_default_slave() {
    let mut m = on_matrix(false);
    load(&mut m, &[0x1234, 0x5678]);
    let (c_ahb, s_ahb) = ports();
    let now = sim_periph::Instant::ZERO;
    let read = sim_periph::access::Request::<sim_periph::access::Neutral>::read(FLASH);
    let code = m.chain_access(&read.clone().issued_by(c_ahb), now);
    let system = m.chain_access(&read.issued_by(s_ahb), now);
    assert_eq!(code, sim_periph::model::Reply::ok(0x5678_1234));
    assert_eq!(system, sim_periph::model::Reply::err(BusError::Unmapped));
}

/// The place index (mmio.md "The routed path"): the place as the CPU's shortcut.
mod shortcut {
    use super::*;

    /// A plain `Stored` window, one behind `Slow`, one behind `Deny`, `Deny`'s own window, the latch with its access
    /// rule, one behind a `Spy`, the alarm, and the deferred writer, all on S-AHB.
    const PLAIN: u32 = 0x4000_0000;
    const LATE_W: u32 = 0x4100_0000;
    const DENIED: u32 = 0x4200_0000;
    const DENY: u32 = 0x4300_0000;
    const LATCH: u32 = 0x4400_0000;
    const SPIED: u32 = 0x4500_0000;
    const ALARM: u32 = 0x4800_0000;
    const WRITER: u32 = 0x4900_0000;
    const NESTED: u32 = 0x4A00_0000;
    const NARROWED: u32 = 0x4B00_0000;
    /// `Gate`'s own window, and a `Stored` window behind `Gate`.
    const GATE: u32 = 0x4C00_0000;
    const GATED: u32 = 0x4D00_0000;

    /// One read-write word at 0x0.
    macro_rules! one_word {
        (@model { $($args:tt)* } { $($module:tt)* }) => {
            ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
                REG @ 0x0 reset 0x0 { V @ 0:32 rw; }
            } }
        };
    }

    /// The registers of the alarm and the writer: `REG`, read-write, and `CAUGHT`, read-only.
    macro_rules! writer_regs {
        (@model { $($args:tt)* } { $($module:tt)* }) => {
            ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
                REG @ 0x0 reset 0x0 { V @ 0:32 rw; }
                CAUGHT @ 0x4 reset 0x0 { V @ 0:32 ro; }
            } }
        };
    }

    /// An alarm: a write of `REG` starts it the written number of ps after the write (an `#[on]` trigger).
    #[sim_regs_macro::model(regs = writer_regs)]
    pub(crate) mod alarm {
        use sim_periph::time::{Stamp, Step};
        use sim_periph::{FieldWrite, SimDuration, State};

        /// The alarm.
        pub struct Alarm {}

        struct Model {
            alarm: Stamp,
            rang: State<u32>,
        }

        impl Model {
            #[write(REG.V)]
            fn start(&mut self, req: FieldWrite<AlarmReg, u32>) {
                (self.alarm).record_after(SimDuration::from_ps(u64::from(req.written())));
            }

            #[on(Step::events(&self.alarm))]
            fn ring(&mut self) {
                *self.rang += 1;
            }

            #[read(CAUGHT.V)]
            fn rang_read(&self) -> u32 {
                *self.rang
            }
        }
    }

    /// A deferred writer: `REG` stores what is written, and a write other than 0 covers the first 16 bytes of SRAM,
    /// which its port reaches, as a destination; it counts its catch-ups, which `CAUGHT` reads (a read method).
    #[sim_regs_macro::model(regs = writer_regs)]
    pub(crate) mod writer {
        use sim_periph::{Bus, CatchUpRequest, Covered, Deferral, FieldWrite, State};

        /// The writer.
        pub struct Writer {}

        impl sim_periph::middleware::MasterPorts for Model {
            type Port = ();
        }

        struct Model {
            deferral: Deferral,
            ups: State<u32>,
        }

        impl Model {
            #[write(REG.V)]
            fn cover(&mut self, req: FieldWrite<WriterReg, u32>) {
                *self.reg.v = req.written();
                if req.written() != 0 {
                    let sram = super::super::SRAM;
                    self.deferral.cover([Covered::destination(sram..sram + 16)]);
                }
            }

            #[catch_up]
            fn catch_up(&mut self, _: CatchUpRequest, _: &mut dyn Bus) {
                *self.ups += 1;
            }

            #[read(CAUGHT.V)]
            fn caught(&self) -> u32 {
                *self.ups
            }

            /// The catch-ups so far.
            pub(crate) fn ups(&self) -> u32 {
                *self.ups
            }
        }
    }

    /// Pure middleware that refuses every access while its `REG` is not 0, the bytes of the access only.
    #[sim_regs_macro::model(regs = one_word)]
    pub(crate) mod deny {
        use sim_periph::access::{Neutral, Request, Route};
        use sim_periph::middleware::MemoryAccessMiddleware;
        use sim_periph::model::Reply;
        use sim_periph::{BusError, FieldWrite, State};

        /// The middleware's description.
        pub struct Deny {}

        struct Model {
            on: State<u32>,
        }

        impl Model {
            #[write(REG.V)]
            fn set(&mut self, req: FieldWrite<DenyReg, u32>) {
                *self.on = req.written();
            }
        }

        impl MemoryAccessMiddleware<Neutral> for Model {
            type Position = ();

            fn request(&self, (): (), _: &Request<Neutral>) -> Route<Neutral> {
                if *self.on == 0 {
                    Route::pass()
                } else {
                    Route::answer(Reply::err(BusError::Denied))
                }
            }
        }
    }

    /// Two halves at 0x0.
    macro_rules! halves {
        (@model { $($args:tt)* } { $($module:tt)* }) => {
            ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
                DATA @ 0x0 reset 0x0 { LO @ 0:16 rw; HI @ 16:16 rw; }
            } }
        };
    }

    /// A latch whose high half is hidden from unprivileged software (an access rule).
    #[sim_regs_macro::model(regs = halves)]
    pub(crate) mod latch {
        use sim_periph::BusError;
        use sim_periph::access::{NeutralAttrs, RegisterAccess};

        /// The latch.
        pub struct Latch {}

        struct Model {}

        impl Model {
            #[access(DATA.HI)]
            fn privileged_high(&self, attrs: &NeutralAttrs) -> RegisterAccess<BusError> {
                if attrs.is_privileged() {
                    RegisterAccess::Allow
                } else {
                    RegisterAccess::Hide
                }
            }
        }
    }

    /// Pure middleware that gates a bus clock as the RCC's gate does (RCC-119): while its `REG` is 0 it answers every
    /// access itself, a read with 0 and a write ignored, and otherwise it passes the access.
    #[sim_regs_macro::model(regs = one_word)]
    pub(crate) mod gate {
        use sim_periph::access::{Neutral, Request, Route};
        use sim_periph::middleware::MemoryAccessMiddleware;
        use sim_periph::model::Reply;
        use sim_periph::{FieldWrite, State};

        /// The gate.
        pub struct Gate {}

        struct Model {
            on: State<u32>,
        }

        impl Model {
            #[write(REG.V)]
            fn set(&mut self, req: FieldWrite<GateReg, u32>) {
                *self.on = req.written();
            }
        }

        impl MemoryAccessMiddleware<Neutral> for Model {
            type Position = ();

            fn request(&self, (): (), _: &Request<Neutral>) -> Route<Neutral> {
                if *self.on == 0 {
                    Route::answer(Reply::ok(0))
                } else {
                    Route::pass()
                }
            }
        }
    }

    /// Pure middleware that reads a cell in a cell, which the visit of its model can't reach, so no reader can be
    /// listed on it: the place of an access behind it goes at once.
    #[sim_regs_macro::model]
    pub(crate) mod nested {
        use sim_periph::State;
        use sim_periph::access::{Neutral, Request, Route};
        use sim_periph::middleware::MemoryAccessMiddleware;

        /// The nested reader.
        pub struct Nested {}

        /// A cell in a cell.
        #[derive(Debug, serde::Serialize, serde::Deserialize)]
        pub(crate) struct Inner(State<bool>);

        impl Clone for Inner {
            fn clone(&self) -> Self {
                Self(State::new(*self.0))
            }
        }

        impl PartialEq for Inner {
            fn eq(&self, other: &Self) -> bool {
                *self.0 == *other.0
            }
        }

        struct Model {
            #[default(Inner(State::new(false)))]
            inner: State<Inner>,
        }

        impl MemoryAccessMiddleware<Neutral> for Model {
            type Position = ();

            fn request(&self, (): (), _: &Request<Neutral>) -> Route<Neutral> {
                let _ = *self.inner.0;
                Route::pass()
            }
        }
    }

    #[derive(Composite)]
    struct Short {
        cpu: CortexM,
        hclk: FixedClock,
        flash: MemoryBlock,
        sram: MemoryBlock,
        plain: Stored,
        late: Stored,
        denied: Stored,
        spied: Stored,
        slow: super::slow::Slow,
        deny: deny::Deny,
        latch: latch::Latch,
        spy: Spy,
        alarm: alarm::Alarm,
        writer: writer::Writer,
        nested: nested::Nested,
        behind: Stored,
        narrow: super::narrow::Narrow,
        narrowed: Stored,
        gate: gate::Gate,
        gated: Stored,
        matrix: BusMatrix,
    }

    /// [`Short`], with the load and store kinds of the register image off (so no word leaves the slow path).
    fn short() -> Machine {
        short_with(false)
    }

    /// [`Short`], with the load and store kinds of the register image on if `kinds`, else off.
    fn short_with(kinds: bool) -> Machine {
        short_recorded(kinds, Recorder::counting())
    }

    /// [`short_with`] with `recorder`.
    fn short_recorded(kinds: bool, recorder: Recorder) -> Machine {
        let p = Parts::new();
        let slow = super::slow::Slow::default();
        p.hclk.clock().to(slow.clk());
        let board = Short {
            cpu: p.cpu,
            hclk: p.hclk,
            flash: p.flash,
            sram: p.sram,
            plain: Stored::default(),
            late: Stored::default(),
            denied: Stored::default(),
            spied: Stored::default(),
            slow,
            deny: deny::Deny::default(),
            latch: latch::Latch::default(),
            spy: Spy::default(),
            alarm: alarm::Alarm::default(),
            writer: writer::Writer::default(),
            nested: nested::Nested::default(),
            behind: Stored::default(),
            narrow: super::narrow::Narrow::default(),
            narrowed: Stored::default(),
            gate: gate::Gate::default(),
            gated: Stored::default(),
            matrix: BusMatrix::new(),
        };
        wire_short(&board);
        let mut options = crate::BuildOptions::new();
        if !kinds {
            options.image_off(sim_engine::ImageKind::Load);
            options.image_off(sim_engine::ImageKind::Store);
        }
        options.profiler(recorder);
        Machine::build_with(&board, options).unwrap()
    }

    /// The outputs of [`Short`]'s matrix: the flash on C-AHB, SRAM and every window on S-AHB.
    fn wire_short(b: &Short) {
        let matrix = &b.matrix;
        let c_ahb = matrix.input(b.cpu.port(CorePort::CAhb));
        let s_ahb = matrix.input(b.cpu.port(CorePort::SAhb));
        matrix
            .output(FLASH..FLASH + 0x1000)
            .to(&b.flash)
            .from([c_ahb]);
        let written = matrix.input(b.writer.port(()));
        matrix
            .output(SRAM..SRAM + 0x2000)
            .to(&b.sram)
            .from([s_ahb, written]);
        let output = |at: u32| matrix.output(at..at + 0x400);
        output(PLAIN).to(&b.plain).from([s_ahb]);
        output(LATE_W)
            .with(b.slow.middleware())
            .to(&b.late)
            .from([s_ahb]);
        output(DENIED)
            .with(b.deny.middleware())
            .to(&b.denied)
            .from([s_ahb]);
        output(DENY).to(&b.deny).from([s_ahb]);
        output(LATCH).to(&b.latch).from([s_ahb]);
        output(SPIED)
            .with(b.spy.middleware())
            .to(&b.spied)
            .from([s_ahb]);
        output(ALARM).to(&b.alarm).from([s_ahb]);
        output(WRITER).to(&b.writer).from([s_ahb]);
        output(NESTED)
            .with(b.nested.middleware())
            .to(&b.behind)
            .from([s_ahb]);
        output(NARROWED)
            .with(b.narrow.middleware())
            .to(&b.narrowed)
            .from([s_ahb]);
        output(GATE).to(&b.gate).from([s_ahb]);
        output(GATED)
            .with(b.gate.middleware())
            .to(&b.gated)
            .from([s_ahb]);
    }

    /// The CPU's privileged word access at `addr` (a store of `data`, if any) on its slow path in a run
    /// (`System::cpu_access`): the answer.
    fn go(m: &mut Machine, addr: u32, data: Option<u32>) -> Result<u32, BusError> {
        go_as(m, (addr, data), true)
    }

    /// [`go`], privileged if `privileged`.
    fn go_as(
        m: &mut Machine,
        (addr, data): (u32, Option<u32>),
        privileged: bool,
    ) -> Result<u32, BusError> {
        timed(go_ends(m, (addr, data), privileged).0).0
    }

    /// The CPU's privileged load of `size` at `addr` on its slow path in a run: the answer.
    fn load_sized(m: &mut Machine, addr: u32, size: Size) -> Result<u32, BusError> {
        let access = crate::system::CpuAccess {
            addr,
            size,
            data: None,
            privileged: true,
            kind: sim_types::AccessKind::Data,
            at: 0,
        };
        let answered =
            m.with_cx(|sys, cx| sys.cpu_access::<crate::profiling::CountingHooks>(cx, access));
        timed(answered.0).0
    }

    /// [`go_as`]: the response and whether the block ends after the access.
    fn go_ends(
        m: &mut Machine,
        (addr, data): (u32, Option<u32>),
        privileged: bool,
    ) -> (Result<u32, BusError>, bool) {
        let access = crate::system::CpuAccess {
            addr,
            size: Size::Word,
            data,
            privileged,
            kind: sim_types::AccessKind::Data,
            at: 0,
        };
        m.with_cx(|sys, cx| sys.cpu_access::<crate::profiling::CountingHooks>(cx, access))
    }

    /// The answer of `response` and whether it is timed.
    fn timed(response: Result<u32, BusError>) -> (Result<u32, BusError>, bool) {
        let (answer, timing) = sim_periph::__private::completion(response);
        (answer, timing.is_some())
    }

    /// The CPU's accesses the place index served so far: a hit whose call didn't serve counts nothing.
    fn hits(m: &Machine) -> u64 {
        m.sys.chains().shortcut_hits
    }

    /// The accesses so far that took a table of a chain: the full path's walks and place calls.
    fn walks(m: &Machine) -> u64 {
        m.sys.chains().walks
    }

    /// The place index's fills so far: candidates and armings.
    fn fills(m: &Machine) -> u64 {
        m.sys.chains().index_fills()
    }

    /// The place index's entry arms on a place's third access: the first keeps the place, the second, which the place
    /// serves, leaves a candidate, the third arms it, and the fourth is the first hit.
    #[test]
    fn an_entry_arms_on_a_place_s_third_access() {
        let mut m = short();
        let mut seen = Vec::new();
        for _ in 0..4 {
            assert_eq!(go(&mut m, PLAIN, None), Ok(0));
            seen.push((fills(&m), hits(&m)));
        }
        assert_eq!(seen, [(0, 0), (1, 0), (2, 0), (2, 1)]);
    }

    /// An entry armed for a place stays as it is when an access that doesn't look the index up meets it: the replay
    /// of the CPU's stopped instruction makes its access on the generic path (`System::replay_access`), which the place
    /// serves, and the entry fills nothing again and hits the next access.
    #[test]
    fn a_replayed_access_leaves_an_armed_entry_as_it_is() {
        let mut m = short();
        for _ in 0..3 {
            assert_eq!(go(&mut m, PLAIN, None), Ok(0));
        }
        let armed = fills(&m);
        let access = crate::system::CpuAccess {
            addr: PLAIN,
            size: Size::Word,
            data: None,
            privileged: true,
            kind: sim_types::AccessKind::Data,
            at: 0,
        };
        let now = m.sys.now();
        let (replayed, _) = m.with_cx(|sys, cx| {
            sys.replay_access::<crate::profiling::CountingHooks>(cx, access, now)
        });
        assert_eq!(timed(replayed).0, Ok(0));
        assert_eq!(fills(&m), armed, "the replay fills nothing");
        let before = hits(&m);
        assert_eq!(go(&mut m, PLAIN, None), Ok(0));
        assert_eq!(hits(&m), before + 1, "the entry hits the next access");
    }

    /// The index's list of a place's entries: another place takes an entry from its middle, its tail, or its head,
    /// and the rest of the list stays; when the place goes, its entries go and the other place's stay.
    #[test]
    fn a_place_s_entries_go_with_it_and_another_place_takes_one_from_anywhere_in_its_list() {
        let mut m = short();
        // The id of the place that serves `addr`: its second access is served by it.
        let mut id = |addr| {
            assert_eq!([0; 2].map(|_| go(&mut m, addr, None)), [Ok(0); 2]);
            m.sys.chains().served().expect("a place served it")
        };
        let (a, b) = (id(PLAIN), id(DENY));
        let mut index = crate::path::PlaceIndex::new(m.sys.chains().slots());
        let candidate = crate::path::Fill::Candidate;
        for n in 1..=4 {
            index.keep((u64::from(n), n), u64::MAX, a, candidate);
        }
        for n in [3, 1, 4] {
            index.keep((u64::from(n) << 8, n), u64::MAX, b, candidate);
        }
        let named = |index: &crate::path::PlaceIndex| {
            let a = (1..=4).map(|n| index.indexed((u64::from(n), n), a).is_some());
            let b = (1..=4).map(|n| index.indexed((u64::from(n) << 8, n), b).is_some());
            (a.collect::<Vec<_>>(), b.collect::<Vec<_>>())
        };
        let taken = (
            vec![false, true, false, false],
            vec![true, false, true, true],
        );
        assert_eq!(named(&index), taken, "the middle, the tail, the head");
        let slot = a.slot_index() % u32::from(sim_periph::__private::PLACES);
        index.went(usize::from(a.chain()), 1 << slot);
        let went = (vec![false; 4], vec![true, false, true, true]);
        assert_eq!(named(&index), went, "a went");
    }

    /// Two keys on one entry (the accesses of `PLAIN` and of `Deny`'s register share the entry number per direction)
    /// take it from each other, and each answers its own word. `PLAIN`'s place gets an armed store entry and a load
    /// candidate; alternating loads of the two keys then take the load entry back and forth (from the head of
    /// `PLAIN`'s list of entries), and nothing hits; `Deny`'s stores take the store entry (from the tail of the list)
    /// and arm it; `PLAIN`'s next store takes it back, and its loads arm their entry again and hit from the second.
    #[test]
    fn two_keys_on_one_entry_take_it_from_each_other() {
        let mut m = short();
        assert_eq!([0; 3].map(|_| go(&mut m, PLAIN, Some(5))), [Ok(0); 3]);
        assert_eq!(go(&mut m, PLAIN, None), Ok(5));
        let both = |m: &mut Machine| [go(m, DENY, None), go(m, PLAIN, None)];
        let alternate = [0; 4].map(|_| both(&mut m));
        assert_eq!(alternate, [[Ok(0), Ok(5)]; 4]);
        assert_eq!(hits(&m), 0, "no key keeps the load entry");
        assert_eq!([0; 2].map(|_| go(&mut m, DENY, Some(0))), [Ok(0); 2]);
        assert_eq!(
            go(&mut m, PLAIN, Some(6)),
            Ok(0),
            "the store entry was Deny's"
        );
        assert_eq!([0; 4].map(|_| go(&mut m, PLAIN, None)), [Ok(6); 4]);
        assert_eq!(hits(&m), 3, "from the second load on");
    }

    /// A place with only pure steps to a window's register serves the CPU's later loads and stores of its key by one
    /// call (mmio.md "The routed path"): of each direction, the first access keeps its place, the second, which the
    /// place serves, leaves a candidate, the third arms it, and every later one hits, past no chain; the model sees
    /// each access, which counts as an MMIO access.
    #[test]
    fn a_routed_place_makes_one_dyn_call() {
        let mut m = short();
        let mmio = count(&m, Counter::Mmio);
        let mut answers = vec![
            go(&mut m, PLAIN, Some(5)),
            go(&mut m, PLAIN, None),
            go(&mut m, PLAIN, None),
            go(&mut m, PLAIN, Some(7)),
            go(&mut m, PLAIN, None),
            go(&mut m, PLAIN, Some(9)),
        ];
        let walked = walks(&m);
        answers.extend([
            go(&mut m, PLAIN, None),
            go(&mut m, PLAIN, Some(11)),
            go(&mut m, PLAIN, None),
        ]);
        assert_eq!(walks(&m), walked, "the hits take no chain");
        let stored = [
            Ok(0),
            Ok(5),
            Ok(5),
            Ok(0),
            Ok(7),
            Ok(0),
            Ok(9),
            Ok(0),
            Ok(11),
        ];
        assert_eq!(answers, stored);
        assert_eq!(hits(&m), 3, "the fourth load and store on");
        assert_eq!(
            fills(&m),
            4,
            "a candidate and its arming per direction, no miss after"
        );
        assert_eq!(count(&m, Counter::Mmio) - mmio, 9);
        let plain = m.find::<Stored>("plain").unwrap();
        assert_eq!(m.model(plain).word(), 11);
    }

    /// A place the index serves counts as used at its chain's eviction (SP4-ROUTE improvement 3): behind a step that
    /// keeps a place per accessed word, the load of `NARROWED`, kept before a cold load of the next word, then served
    /// by the index, outlives the cold one when the loads of `PLACES` other words keep their places past the chain's
    /// bound.
    #[test]
    fn an_index_served_place_outlives_a_cold_one_at_eviction() {
        let mut m = short();
        for _ in 0..3 {
            go(&mut m, NARROWED, None).unwrap();
        }
        go(&mut m, NARROWED + 4, None).unwrap();
        let before = hits(&m);
        go(&mut m, NARROWED, None).unwrap();
        assert_eq!(hits(&m), before + 1, "the index serves the hot load");
        for k in 2..2 + u32::from(sim_periph::__private::PLACES) {
            go(&mut m, NARROWED + 4 * k, None).unwrap();
        }
        let stands = [NARROWED, NARROWED + 4].map(|addr| place_stands(&m, addr));
        assert_eq!(
            stands,
            [true, false],
            "the cold place went, the hot one stays"
        );
        // Its hits counted once: without more, the places of `PLACES` new words evict it too.
        let places = u32::from(sim_periph::__private::PLACES);
        for k in 2 + places..2 + 2 * places {
            go(&mut m, NARROWED + 4 * k, None).unwrap();
        }
        assert!(!place_stands(&m, NARROWED), "its hits were taken");
    }

    /// The word behind `NARROWED` whose load has the entry number of `NARROWED`'s: the index folds the absolute word
    /// address `word` as `word ^ word >> 7 ^ word >> 14` to its seven bits ([`crate::route::Key::place_key`]). 129
    /// words on, `word` and `word >> 7` each gain 1 in their seven bits, which are 0 at `NARROWED`'s base, so they
    /// cancel, and the `>> 14` term is the same for both words.
    const COLLIDING: u32 = NARROWED + 4 * 129;

    /// A hit place whose entry another key takes keeps its hits (SP4-ROUTE improvement 3): the hot load of `NARROWED`
    /// is served by the index, then the load of [`COLLIDING`] leaves its candidate in that entry; when the loads of
    /// `PLACES` other words keep their places past the chain's bound, the hot place outlives the cold one.
    #[test]
    fn a_hit_place_whose_entry_another_key_takes_outlives_a_cold_one() {
        let mut m = short();
        for _ in 0..3 {
            go(&mut m, NARROWED, None).unwrap();
        }
        go(&mut m, NARROWED + 4, None).unwrap();
        let before = hits(&m);
        go(&mut m, NARROWED, None).unwrap();
        assert_eq!(hits(&m), before + 1, "the index serves the hot load");
        let filled = fills(&m);
        for _ in 0..2 {
            go(&mut m, COLLIDING, None).unwrap();
        }
        assert_eq!(fills(&m), filled + 1, "the colliding key's candidate");
        for k in 2..2 + u32::from(sim_periph::__private::PLACES) {
            go(&mut m, NARROWED + 4 * k, None).unwrap();
        }
        let stands = [NARROWED, NARROWED + 4].map(|addr| place_stands(&m, addr));
        assert_eq!(
            stands,
            [true, false],
            "the cold place went, the hot one stays"
        );
    }

    /// A place's hits survive a selector's switch, which empties the index while the old key's places stay live
    /// (SP4-ROUTE improvement 3): under key 0 the hot load of `NARROWED` is served by the index, after a cold load of
    /// the next word; under key 1 the loads of `PLACES` other words keep their places past the chain's bound; back at
    /// key 0, the hot place stands and the cold one went.
    #[test]
    fn a_hit_place_outlives_a_cold_one_across_a_selector_switch() {
        let mut m = keyed_narrowed();
        for _ in 0..3 {
            go(&mut m, NARROWED, None).unwrap();
        }
        go(&mut m, NARROWED + 4, None).unwrap();
        let before = hits(&m);
        go(&mut m, NARROWED, None).unwrap();
        assert_eq!(hits(&m), before + 1, "the index serves the hot load");
        super::select(&mut m, 1);
        for k in 2..2 + u32::from(sim_periph::__private::PLACES) {
            go(&mut m, NARROWED + 4 * k, None).unwrap();
        }
        super::select(&mut m, 0);
        let stands = [NARROWED, NARROWED + 4].map(|addr| place_stands(&m, addr));
        assert_eq!(
            stands,
            [true, false],
            "the cold place went, the hot one stays"
        );
    }

    /// The CPU, its flash, `Keyed` on C-AHB, and the `Stored` word behind `Keyed` and `Narrow` at `NARROWED` on S-AHB:
    /// a place per accessed word, in the table of `Keyed`'s key.
    #[derive(Composite)]
    struct KeyedNarrowed {
        cpu: CortexM,
        hclk: FixedClock,
        flash: MemoryBlock,
        keyed: super::keyed::Keyed,
        narrow: super::narrow::Narrow,
        narrowed: Stored,
        matrix: BusMatrix,
    }

    /// [`KeyedNarrowed`], with the image kinds off as in [`short`].
    fn keyed_narrowed() -> Machine {
        let p = Parts::new();
        let board = KeyedNarrowed {
            cpu: p.cpu,
            hclk: p.hclk,
            flash: p.flash,
            keyed: super::keyed::Keyed::default(),
            narrow: super::narrow::Narrow::default(),
            narrowed: Stored::default(),
            matrix: BusMatrix::new(),
        };
        let matrix = &board.matrix;
        let c_ahb = matrix.input(board.cpu.port(CorePort::CAhb));
        let s_ahb = matrix.input(board.cpu.port(CorePort::SAhb));
        (matrix.output(FLASH..FLASH + 0x1000))
            .to(&board.flash)
            .from([c_ahb]);
        (matrix.output(super::KEYED..super::KEYED + 0x400))
            .to(&board.keyed)
            .from([c_ahb]);
        (matrix.output(NARROWED..NARROWED + 0x400))
            .with(board.keyed.middleware())
            .with(board.narrow.middleware())
            .to(&board.narrowed)
            .from([s_ahb]);
        let mut options = crate::BuildOptions::new();
        options.image_off(sim_engine::ImageKind::Load);
        options.image_off(sim_engine::ImageKind::Store);
        options.profiler(Recorder::counting());
        Machine::build_with(&board, options).unwrap()
    }

    /// A place with an acting step (the spy) or a latency (`Slow`) keeps the full path: no hit.
    #[test]
    fn an_acting_step_or_a_latency_keeps_the_full_path() {
        let mut m = short();
        let answers = [0; 4].map(|_| go(&mut m, SPIED, Some(3)));
        assert_eq!(answers, [Ok(0); 4]);
        assert_eq!([0; 4].map(|_| go(&mut m, SPIED, None)), [Ok(3); 4]);
        assert_eq!(hits(&m), 0);
        let mut late = || {
            timed(m.with_cx(|sys, cx| {
                let access = crate::system::CpuAccess {
                    addr: LATE_W,
                    size: Size::Word,
                    data: None,
                    privileged: true,
                    kind: sim_types::AccessKind::Data,
                    at: 0,
                };
                sys.cpu_access::<crate::profiling::CountingHooks>(cx, access)
                    .0
            }))
        };
        assert_eq!(
            [late().1, late().1],
            [true; 2],
            "the latency holds each access"
        );
        assert_eq!(hits(&m), 0, "behind a latency");
    }

    /// A place kept for an attribute value (the latch's rule read the attributes) serves by the index only the
    /// accesses with its value: privileged stores and loads hit from the fourth access on; an unprivileged store
    /// misses, takes the full path, and its rule hides the high half; the privileged entry stays and hits again.
    #[test]
    fn a_place_kept_for_an_attribute_value_hits_only_with_it() {
        let mut m = short();
        let stores = [0; 4].map(|_| go(&mut m, LATCH, Some(0xFFFF_FFFF)));
        assert_eq!((stores, hits(&m)), ([Ok(0); 4], 1), "privileged stores");
        let loads = [0; 4].map(|_| go(&mut m, LATCH, None));
        assert_eq!((loads, hits(&m)), ([Ok(0xFFFF_FFFF); 4], 2));
        let unprivileged = [0; 4].map(|_| go_as(&mut m, (LATCH, Some(0x1234_5678)), false));
        assert_eq!(unprivileged, [Ok(0); 4]);
        assert_eq!(hits(&m), 2, "another privilege misses");
        assert_eq!(
            go(&mut m, LATCH, None),
            Ok(0xFFFF_5678),
            "the high half hidden"
        );
        assert_eq!(go(&mut m, LATCH, Some(1)), Ok(0));
        assert_eq!(
            (hits(&m), go(&mut m, LATCH, None)),
            (4, Ok(1)),
            "the entries stay"
        );
    }

    /// A refusal keeps the full path, and a cell flip drops the index's entry with its place: `Deny`'s write turns
    /// its refusal on at once, and off again; the load after it walks a new place, which the fourth load hits.
    #[test]
    fn a_refusal_keeps_the_full_path_and_a_flip_drops_the_entry() {
        let mut m = short();
        let four = |m: &mut Machine| [0; 4].map(|_| go(m, DENIED, None));
        assert_eq!(four(&mut m), [Ok(0); 4]);
        assert_eq!(hits(&m), 1);
        assert_eq!(go(&mut m, DENY, Some(1)), Ok(0));
        assert_eq!(four(&mut m), [Err(BusError::Denied); 4]);
        assert_eq!(hits(&m), 1, "a refusal");
        assert_eq!(go(&mut m, DENY, Some(0)), Ok(0), "Deny's second store");
        assert_eq!(four(&mut m), [Ok(0); 4]);
        assert_eq!(
            hits(&m),
            2,
            "the flip dropped the entry: the fourth load hits"
        );
    }

    /// A bus-clock gate in front of an indexed place, the RCC's gate as a step: while the gate is open the place's
    /// entry arms and hits; the gate's flip drops the entry, and the gate's answer takes the full path: loads read 0
    /// and a store is ignored; once the gate is open again, the word has kept its value and the entry arms again.
    #[test]
    fn a_gate_flip_drops_the_entry_and_the_gate_answers_on_the_full_path() {
        let mut m = short();
        // A store of `on` to the gate, then one of `word` (if any) to the gated word, then four loads of it: the
        // answers of the stores and the loads, and the index's hits after them.
        let run = |m: &mut Machine, on: u32, word: Option<u32>| {
            let stores = [
                go(m, GATE, Some(on)),
                word.map_or(Ok(0), |w| go(m, GATED, Some(w))),
            ];
            let loads = [0; 4].map(|_| go(m, GATED, None));
            (stores, loads, hits(m))
        };
        let open = run(&mut m, 1, Some(5));
        assert_eq!(open, ([Ok(0); 2], [Ok(5); 4], 1), "the fourth load hits");
        let closed = run(&mut m, 0, None);
        assert_eq!(closed, ([Ok(0); 2], [Ok(0); 4], 1), "the gate's answer");
        assert_eq!(go(&mut m, GATED, Some(9)), Ok(0), "a store it ignores");
        let again = run(&mut m, 1, None);
        // The word kept its value; the gate's answer filled no entry, and the entry armed again.
        assert_eq!(again, ([Ok(0); 2], [Ok(5); 4], 2), "the gate opens again");
    }

    /// A gate's flip while its key is parked: the flip of a cell that the place of a parked table read (`Keyed`'s
    /// gate) drops that place, so back under its key the access gets the gate's answer, not the place's; once the
    /// gate opens, the place arms an entry again.
    #[test]
    fn a_gate_flip_while_its_key_is_parked_drops_the_place_of_that_key() {
        let mut m = keyed();
        let four = |m: &mut Machine| [0; 4].map(|_| go(m, STORED, None));
        assert_eq!(four(&mut m), [Ok(0); 4]);
        assert_eq!(hits(&m), 1, "key 0's place hits");
        super::select(&mut m, 1);
        assert_eq!(go(&mut m, KEYED + 4, Some(1)), Ok(0), "the gate closes");
        super::select(&mut m, 0);
        assert_eq!(four(&mut m), [Err(BusError::Denied); 4], "under key 0");
        assert_eq!(go(&mut m, KEYED + 4, Some(0)), Ok(0), "the gate opens");
        assert_eq!(four(&mut m), [Ok(0); 4]);
        assert_eq!(hits(&m), 2, "key 0's new place hits");
    }

    /// A selector switch empties the index (the places of another table hold), and a restore drops every place: in
    /// each case the next access takes the full path: of four loads of the `Stored` word behind `Keyed`, a new
    /// table's or a restored machine's place hits on the fourth, and the place that stayed in key 0's table leaves its
    /// candidate on the first.
    #[test]
    fn a_selector_switch_and_a_restore_drop_the_index() {
        let mut options = crate::BuildOptions::new();
        options.image_off(sim_engine::ImageKind::Load);
        let mut m = super::on_keyed(options);
        let four = |m: &mut Machine| {
            let before = hits(m);
            assert_eq!([0; 4].map(|_| go(m, STORED, None)), [Ok(0); 4]);
            hits(m) - before
        };
        assert_eq!(four(&mut m), 1);
        super::select(&mut m, 1);
        assert_eq!(four(&mut m), 1, "key 1");
        super::select(&mut m, 0);
        assert_eq!(four(&mut m), 2, "back to key 0, whose place stayed");
        // A quiet instant to snapshot at: the selector's store opened one.
        load(&mut m, &image(&[0xE7FE], &[]));
        m.run_for(SimDuration::from_ps(1_000_000)).unwrap();
        let snapshot = m.snapshot().unwrap();
        m.restore(&snapshot).unwrap();
        assert_eq!(four(&mut m), 1, "after a restore");
    }

    /// [`super::on_keyed`] with no image kinds: the index serves each word access of an armed place.
    fn keyed() -> Machine {
        let mut options = crate::BuildOptions::new();
        options.image_off(sim_engine::ImageKind::Load);
        options.image_off(sim_engine::ImageKind::Store);
        super::on_keyed(options)
    }

    /// A store the index serves that changes a selector's key takes effect for the next access, as one the full path
    /// serves does: the selector's store to `Keyed`'s `REG` hits, and the next load of SRAM runs under the new key,
    /// whose step answers it, not from the place key 0's table keeps for it.
    #[test]
    fn a_hit_that_changes_a_selector_s_key_takes_effect_for_the_next_access() {
        let mut m = keyed();
        assert_eq!(go(&mut m, SRAM, None), Ok(0), "key 0: SRAM's own word");
        for _ in 0..3 {
            assert_eq!(go(&mut m, KEYED, Some(0)), Ok(0));
        }
        let before = hits(&m);
        assert_eq!(go(&mut m, KEYED, Some(keyed::ANSWERING)), Ok(0));
        assert_eq!(
            hits(&m),
            before + 1,
            "the index served the selector's store"
        );
        assert_eq!(
            go(&mut m, SRAM, None),
            Ok(keyed::ANSWER),
            "the next access runs under the new key"
        );
    }

    /// An access that changes its own port's key leaves the index no entry: the place that served it is in the old
    /// key's table. `Keyed`'s `REG` on S-AHB, behind `Passing`: a store keeps a place, the next one leaves a candidate,
    /// and the third, which switches S-AHB to key 1, fills nothing.
    #[test]
    fn an_access_that_switches_its_port_s_key_leaves_the_index_no_entry() {
        let mut m = keyed();
        assert_eq!([0; 2].map(|_| go(&mut m, KEYED_S, Some(0))), [Ok(0); 2]);
        let before = fills(&m);
        assert_eq!(go(&mut m, KEYED_S, Some(1)), Ok(0));
        assert_eq!(fills(&m), before, "no entry of key 0's place");
    }

    /// A tap sees every access: its arming empties the index, which serves nothing while it is on, and once it goes the
    /// index fills again ([`a_tap_s_removal_leaves_the_index_empty`]).
    #[test]
    fn a_tap_sees_the_accesses_the_index_would_serve() {
        let mut m = short();
        assert_eq!([0; 4].map(|_| go(&mut m, PLAIN, None)), [Ok(0); 4]);
        let tap = m.add_tap(Tap {
            range: PLAIN..PLAIN + 4,
            interest: Interest::Accesses,
            master: None,
        });
        assert_eq!(
            [go(&mut m, PLAIN, None), go(&mut m, PLAIN, None)],
            [Ok(0); 2]
        );
        assert_eq!((hits(&m), m.take_tap_hits().len()), (1, 2));
        assert!(m.remove_tap(tap));
        assert_eq!(go(&mut m, PLAIN, None), Ok(0));
        assert_eq!(hits(&m), 1, "the index is empty after the tap");
    }

    /// A tap's removal leaves the index empty, as its arming did: the place that still serves `PLAIN` takes its
    /// candidate and arm accesses again (`an_entry_arms_on_a_place_s_third_access`: a served access leaves a
    /// candidate, the next arms it, the one after hits).
    #[test]
    fn a_tap_s_removal_leaves_the_index_empty() {
        let mut m = short();
        assert_eq!([0; 4].map(|_| go(&mut m, PLAIN, None)), [Ok(0); 4]);
        let tap = m.add_tap(Tap {
            range: PLAIN..PLAIN + 4,
            interest: Interest::Accesses,
            master: None,
        });
        assert!(m.remove_tap(tap));
        let mut seen = Vec::new();
        for _ in 0..3 {
            assert_eq!(go(&mut m, PLAIN, None), Ok(0));
            seen.push(hits(&m));
        }
        assert_eq!(seen, [1, 1, 2]);
    }

    /// The MMIO frames of the CPU's accesses (profiling.md "MMIO and slow-path reasons"): an access on the generic
    /// way is one plain `mmio` frame with its register, and an access the place index serves has the same frame with
    /// the model frame below it, each counted by the admitted accesses. Four loads of `PLAIN`: the first three take
    /// the generic way, the fourth is the index's first hit (`an_entry_arms_on_a_place_s_third_access`).
    #[test]
    fn an_index_hit_records_the_model_frame_below_its_mmio_frame() {
        let mut m = short_recorded(false, Recorder::full());
        for _ in 0..4 {
            let access = crate::system::CpuAccess {
                addr: PLAIN,
                size: Size::Word,
                data: None,
                privileged: true,
                kind: sim_types::AccessKind::Data,
                at: 0,
            };
            let answered =
                m.with_cx(|sys, cx| sys.cpu_access::<crate::profiling::RecordingHooks>(cx, access));
            assert_eq!(timed(answered.0).0, Ok(0));
        }
        assert_eq!(hits(&m), 1);
        let profile = m.profiler().collect();
        let mut mmio = Vec::new();
        for (stack, values) in profile.samples() {
            let names: Vec<_> = stack.frames.iter().map(|f| f.name.as_str()).collect();
            if let [_, "mmio", below @ ..] = &names[..] {
                mmio.push((below.join(" ◄ "), values[1]));
            }
        }
        mmio.sort();
        assert_eq!(
            mmio,
            [
                ("reg:plain.REG r".to_owned(), 3),
                (
                    "reg:plain.REG r ◄ model:plain::read REG (incl. gate, booking)".to_owned(),
                    1
                ),
            ],
            "the frames of profiling.md \"The pprof file\""
        );
    }

    /// Four privileged word accesses at `addr` (stores of `data`, if any): whether the block ends after the fourth,
    /// the first the index serves.
    fn fourth_ends(m: &mut Machine, (addr, data): (u32, Option<u32>)) -> bool {
        let before = hits(m);
        let ends = [0; 4].map(|_| go_ends(m, (addr, data), true).1);
        assert_eq!(hits(m) - before, 1, "{addr:#x}: the fourth access hits");
        ends[3]
    }

    /// The routed block-end rule on the index's hits (mmio.md "Block end"): a hit ends the block only after a handler
    /// that can change the model ran and something is due before the run's deadline, never by the rule of the core's
    /// own window: a pure load ends none, a store to a plain word none (nothing is due), a store that starts the alarm
    /// ends it (its trigger is due), and a load after that none; no hit books a change for the core.
    #[test]
    fn a_hit_ends_the_block_by_the_routed_rule() {
        let mut m = short();
        m.sys
            .begin_run(sim_types::Instant::from_ps(1_000_000_000), 1_000);
        m.sys.sh.state.book.changed = false;
        assert!(!fourth_ends(&mut m, (PLAIN, None)), "a pure load");
        assert!(!fourth_ends(&mut m, (PLAIN, Some(1))), "nothing due");
        assert!(
            fourth_ends(&mut m, (ALARM, Some(100))),
            "the alarm's trigger"
        );
        assert!(!go_ends(&mut m, (PLAIN, None), true).1, "a pure load");
        assert!(!m.sys.sh.state.book.changed, "not the core's rule");
    }

    /// A deferred writer's own slot takes the full path while the writer covers bytes (`routed`): its accesses fill no
    /// entry, and an entry armed before the writer covered bytes hands its access to the full path, which catches the
    /// writer up before its handler.
    #[test]
    fn a_deferred_writer_s_slot_takes_the_full_path() {
        let mut m = short();
        let ups = |m: &Machine| m.model(m.find::<writer::Writer>("writer").unwrap()).ups();
        assert_eq!([0; 4].map(|_| go(&mut m, WRITER, None)), [Ok(0); 4]);
        assert_eq!((hits(&m), fills(&m)), (1, 2), "the load's entry armed");
        assert_eq!(
            go(&mut m, WRITER, Some(1)),
            Ok(0),
            "the writer covers bytes"
        );
        let (fills_before, ups_before) = (fills(&m), ups(&m));
        assert_eq!([0; 4].map(|_| go(&mut m, WRITER, Some(1))), [Ok(0); 4]);
        assert_eq!(fills(&m), fills_before, "the stores fill no entry");
        assert_eq!([0; 3].map(|_| go(&mut m, WRITER, None)), [Ok(1); 3]);
        assert_eq!(ups(&m) - ups_before, 7, "a catch-up before each handler");
    }

    /// The index's hit path allocates nothing (coding guidelines "Runtime hygiene"): once a load's and a store's
    /// entries are armed, a hundred hits of each allocate nothing.
    #[test]
    fn a_hit_allocates_nothing() {
        let mut m = short();
        for data in [None, Some(1)] {
            assert_eq!([0; 4].map(|_| go(&mut m, PLAIN, data)).len(), 4);
        }
        let before = hits(&m);
        sim_engine::set_attribution(true);
        for i in 0..100 {
            assert_eq!(go(&mut m, PLAIN, Some(i)), Ok(0));
            assert_eq!(go(&mut m, PLAIN, None), Ok(i));
        }
        let allocs = sim_engine::take_allocs();
        sim_engine::set_attribution(false);
        assert_eq!((hits(&m) - before, allocs.count), (200, 0));
    }

    /// The image wait of a word the index serves counts each access once, and its try runs from the hit at the wait's
    /// end (mmio.md "Register image"): `CAUGHT` of the alarm (a read method, whose memo isn't settled outside a run, so
    /// each try fails and the wait doubles: 1, 3, 7) waits 1 after the first access, 0, then 3 after the third access's
    /// try; the index's hits from the fourth access on count it down to 0, and the seventh access's try, a hit, sets 7.
    #[test]
    fn a_hit_counts_toward_the_image_wait_and_tries_at_its_end() {
        let mut m = short_with(true);
        let slot = m.find::<alarm::Alarm>("alarm").unwrap().slot().index();
        let images = &m.sys.sh.state.book.cache.images;
        let id = images.view(slot, ALARM + 4, 4).unwrap();
        let waits = [0; 8].map(|_| {
            assert_eq!(go(&mut m, ALARM + 4, None), Ok(0));
            let images = &m.sys.sh.state.book.cache.images;
            (images.wait(id), hits(&m))
        });
        let expected = [
            (1, 0),
            (0, 0),
            (3, 0),
            (2, 1),
            (1, 2),
            (0, 3),
            (7, 4),
            (6, 5),
        ];
        assert_eq!(waits, expected);
    }

    /// An access whose place goes at once (its walk read a cell no reader can be listed on) fills no entry and is
    /// served by the full path each time.
    #[test]
    fn a_place_that_goes_at_once_fills_no_entry() {
        let mut m = short();
        assert_eq!(go(&mut m, NESTED, Some(4)), Ok(0));
        assert_eq!([0; 4].map(|_| go(&mut m, NESTED, None)), [Ok(4); 4]);
        assert_eq!((fills(&m), hits(&m)), (0, 0));
    }

    /// An offset of a window without a register, which the register-policy layer reaches no register at, arms no
    /// entry: of four loads and four stores there, each leaves its candidate and none hits.
    #[test]
    fn an_offset_without_a_register_arms_no_entry() {
        let mut m = short();
        assert_eq!([0; 4].map(|_| go(&mut m, PLAIN + 4, None)), [Ok(0); 4]);
        assert_eq!([0; 4].map(|_| go(&mut m, PLAIN + 4, Some(3))), [Ok(0); 4]);
        assert_eq!((fills(&m), hits(&m)), (2, 0));
    }

    /// A load narrower than a word hits by the index like a word's, with no image entry to try: of four byte loads of
    /// the plain word's second byte, the fourth hits.
    #[test]
    fn a_byte_load_hits_with_no_image_entry() {
        let mut m = short_with(true);
        assert_eq!(go(&mut m, PLAIN, Some(0x0000_AB00)), Ok(0));
        let loads = [0; 4].map(|_| load_sized(&mut m, PLAIN + 1, Size::Byte));
        assert_eq!((loads, hits(&m)), ([Ok(0xAB); 4], 1));
    }
}
