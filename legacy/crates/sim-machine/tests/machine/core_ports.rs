//! The core's master ports on a matrix and the debugger's accesses (memory-access.md "Interconnects"): a debug
//! access takes the list of the core's port that the core's port rule names for its address, with the debug
//! attribute, issued on the debugger's own port; an address in the core's private part (the PPB) takes no port.

use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_machine::{BuildOptions, BusMatrix, Composite, Machine, Memory, MemoryBlock, ProbeId};
use sim_periph::Freq;
use sim_periph::access::MasterPort;
use sim_periph_generic::FixedClock;
use sim_types::{Addr, DebugAccess, DebugEvent, Probe, ProbeAction};

use holdup::Holdup;
use slow::Slow;
use spy::Spy;

/// The last word of the Code region, on C-AHB, and the first of SRAM, on S-AHB.
const CODE: u32 = 0x1FFF_FFFC;
const SRAM: u32 = 0x2000_0000;
/// Where the code memory starts: one page below SRAM.
const CODE_BASE: u32 = SRAM - 0x1000;
/// Behind the slow middleware, on S-AHB.
const SLOW: u32 = 0x3000_0000;
/// Behind `Holdup`, on S-AHB.
const HOLD: u32 = 0x3100_0000;
/// `DHCSR`, in the PPB [DDI0553 rB.z §D1.2.39 p.1531].
const DHCSR: u32 = 0xE000_EDF0;
/// `DHCSR.C_DEBUGEN` and the key a debugger's write carries in `DHCSR[31:16]` [DDI0553 rB.z §D1.2.39 p.1531]: a
/// debugger's write of `DBGKEY | C_DEBUGEN` reads back with `C_DEBUGEN` set.
const C_DEBUGEN: u32 = 1;
const DBGKEY: u32 = 0xA05F << 16;

/// Acting middleware: keeps the master port, the debug attribute, and the address of each access it sees.
#[sim_regs_macro::model]
pub mod spy {
    use sim_machine::Machine;
    use sim_periph::State;
    use sim_periph::access::{MasterPort, Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::Effects;

    /// The spy's description.
    pub struct Spy {}

    struct Model {
        seen: State<Vec<(MasterPort, bool, u32)>>,
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(
            &mut self,
            _: &mut Effects<'_>,
            (): (),
            req: &Request<Neutral>,
        ) -> Route<Neutral> {
            self.seen
                .push((req.master(), req.attrs().debug, req.addr()));
            Route::pass()
        }
    }

    /// What the spy `name` of `m` saw: the master port, the debug attribute, and the address of each access.
    #[must_use]
    pub(crate) fn seen(m: &Machine, name: &str) -> Vec<(MasterPort, bool, u32)> {
        let spy = m.find::<super::Spy>(name).unwrap();
        m.model(spy).seen.to_vec()
    }
}

/// Pure middleware that passes every access after two edges of its clock.
#[sim_regs_macro::model]
pub mod slow {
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

/// Acting middleware with timed answers, counting its calls: at offset 0 it stalls until 1 us, at offset 4 it
/// answers [`holdup::LATE`] after two edges of its clock.
#[sim_regs_macro::model]
pub mod holdup {
    use sim_machine::Machine;
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::{Effects, Reply};
    use sim_periph::time::{Latency, Seek, Step};
    use sim_periph::{Clock, Instant, Polled, State};

    /// The value of the answer after a latency.
    pub(crate) const LATE: u32 = 0x77;

    /// The middleware's description.
    pub struct Holdup {}

    struct Model {
        pub clk: Polled<Clock>,
        calls: State<u32>,
    }

    impl Model {
        /// Open from 1 us.
        fn open() -> impl Seek<Value = bool> {
            Step::now(false).then_at(Instant::from_ps(1_000_000), true)
        }
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(
            &mut self,
            _: &mut Effects<'_>,
            (): (),
            req: &Request<Neutral>,
        ) -> Route<Neutral> {
            *self.calls += 1;
            if req.addr().is_multiple_of(8) {
                return Route::answer(Reply::stall_until(&Self::open(), true));
            }
            Route::answer(Reply::ok(LATE).after(Latency::edges(&*self.clk, 2)))
        }
    }

    /// How often the middleware of `m` was called.
    pub(crate) fn calls(m: &Machine) -> u32 {
        let holdup = m.find::<super::Holdup>("holdup").unwrap();
        *m.model(holdup).calls
    }
}

/// A board whose core's ports are inputs of a matrix, each with a spy in front: C-AHB reaches the code memory below
/// SRAM, S-AHB reaches SRAM, the slow memory behind the slow middleware, and the held memory behind `Holdup`. The
/// core masters no address space.
#[derive(Composite)]
struct CoreOnMatrix {
    cpu: CortexM,
    hclk: FixedClock,
    code: MemoryBlock,
    sram: MemoryBlock,
    slow_ram: MemoryBlock,
    hold_ram: MemoryBlock,
    c_spy: Spy,
    s_spy: Spy,
    slow: Slow,
    holdup: Holdup,
    matrix: BusMatrix,
}

impl CoreOnMatrix {
    fn new() -> Self {
        let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
        let hclk = FixedClock::builder()
            .freq(Freq::hz(1_000_000).unwrap())
            .build();
        hclk.clock().to(cpu.processor_clock());
        let (c_spy, s_spy, slow) = (Spy::default(), Spy::default(), Slow::default());
        hclk.clock().to(slow.clk());
        let matrix = BusMatrix::new();
        let c_ahb = matrix
            .input(cpu.port(CorePort::CAhb))
            .with(c_spy.middleware());
        let s_ahb = matrix
            .input(cpu.port(CorePort::SAhb))
            .with(s_spy.middleware());
        let (code, sram, slow_ram) = (
            MemoryBlock::new(Memory::ram(0x1000)),
            MemoryBlock::new(Memory::ram(0x1000)),
            MemoryBlock::new(Memory::ram(0x1000)),
        );
        matrix.output(CODE_BASE..SRAM).to(&code).from([c_ahb]);
        matrix.output(SRAM..SRAM + 0x1000).to(&sram).from([s_ahb]);
        matrix
            .output(SLOW..SLOW + 0x1000)
            .with(slow.middleware())
            .to(&slow_ram)
            .from([s_ahb]);
        let (holdup, hold_ram) = (Holdup::default(), MemoryBlock::new(Memory::ram(0x1000)));
        hclk.clock().to(holdup.clk());
        (matrix.output(HOLD..HOLD + 0x1000))
            .with(holdup.middleware())
            .to(&hold_ram)
            .from([s_ahb]);
        Self {
            cpu,
            hclk,
            code,
            sram,
            slow_ram,
            hold_ram,
            c_spy,
            s_spy,
            slow,
            holdup,
            matrix,
        }
    }
}

/// One debug access of a probe: a write of the value, or a read.
type Op = (u32, Option<u32>);

/// A probe that makes its accesses when it is attached and keeps what each answered.
struct Debugging {
    ops: Vec<Op>,
    answers: Vec<Result<u32, u32>>,
}

/// The debug access `(addr, value)` through `t`: a write answers its value, a read the word; a fault its address.
fn access(t: &mut dyn DebugAccess, (addr, value): Op) -> Result<u32, u32> {
    let answer = if let Some(v) = value {
        t.write(Addr::new(addr), &v.to_le_bytes()).map(|()| v)
    } else {
        let mut b = [0; 4];
        t.read(Addr::new(addr), &mut b)
            .map(|()| u32::from_le_bytes(b))
    };
    answer.map_err(|f| f.addr.get())
}

impl Probe for Debugging {
    fn on_event(&mut self, ev: DebugEvent<'_>, t: &mut dyn DebugAccess) -> ProbeAction {
        if let DebugEvent::Attached = ev {
            for &op in &self.ops {
                self.answers.push(access(t, op));
            }
        }
        ProbeAction::Continue
    }
}

/// The board with a probe that makes `ops` when it is attached, at build.
fn debugged(ops: Vec<Op>) -> (Machine, ProbeId) {
    let mut options = BuildOptions::new();
    let probe = options.probe(Debugging {
        ops,
        answers: Vec::new(),
    });
    (
        Machine::build_with(&CoreOnMatrix::new(), options).unwrap(),
        probe,
    )
}

/// What the probe `id` of `m` got for each of its accesses.
fn answers(m: &Machine, id: ProbeId) -> Vec<Result<u32, u32>> {
    m.probe::<Debugging>(id).unwrap().answers.clone()
}

/// The probe's accesses take the core's path by the core's port rule: those at the last word of the Code region
/// C-AHB's list and those at SRAM's first word S-AHB's, each issued on the debugger's port with the debug attribute;
/// the PPB's `DHCSR` takes neither and reaches the core [RM0456 r7 Table 1 p.129, §2.1.1 p.131, §2.1.3 p.132]
/// [PM0264 r8 §2.3.1 p.21].
#[test]
fn a_debugger_read_takes_the_core_path() {
    let ops = vec![
        (CODE, Some(0x1234)),
        (SRAM, Some(0x5678)),
        (DHCSR, Some(DBGKEY | C_DEBUGEN)),
        (CODE, None),
        (SRAM, None),
        (DHCSR, None),
    ];
    let (m, id) = debugged(ops);
    let got = answers(&m, id);
    assert_eq!(
        got[..5],
        [
            Ok(0x1234),
            Ok(0x5678),
            Ok(DBGKEY | C_DEBUGEN),
            Ok(0x1234),
            Ok(0x5678)
        ]
    );
    let dhcsr = got[5].unwrap();
    assert_eq!(
        dhcsr & C_DEBUGEN,
        C_DEBUGEN,
        "the write reached the core: {dhcsr:#x}"
    );
    let debugger = m.debugger_port();
    assert_eq!(
        spy::seen(&m, "c_spy"),
        [(debugger, true, CODE), (debugger, true, CODE)],
        "C-AHB: the Code region only"
    );
    assert_eq!(
        spy::seen(&m, "s_spy"),
        [(debugger, true, SRAM), (debugger, true, SRAM)],
        "S-AHB: SRAM only, and not the PPB"
    );
}

/// The debugger's port is no part's: `part_of` finds no part for it, while the core's ports, in the core's slot 0,
/// are the core's.
#[test]
fn the_debugger_s_port_is_its_own() {
    let board = CoreOnMatrix::new();
    let (c, s) = (
        board.cpu.port(CorePort::CAhb),
        board.cpu.port(CorePort::SAhb),
    );
    let m = Machine::build(&board).unwrap();
    assert_eq!(m.part_of(m.debugger_port()), None);
    assert_eq!(m.port(&c), Some(MasterPort::from_parts(0, 0)));
    assert_eq!(m.port(&s), Some(MasterPort::from_parts(0, 1)));
    assert_eq!(m.part_of(MasterPort::from_parts(0, 1)), Some("cpu"));
}

/// `DV4-debug-immediate`: a debug access behind a middleware that passes after two edges completes at once, with
/// the memory's answer, and the machine's time stays.
#[test]
fn a_debugger_access_behind_a_latency_completes_at_once() {
    let (m, id) = debugged(vec![(SLOW + 4, Some(9)), (SLOW + 4, None)]);
    assert_eq!(answers(&m, id), [Ok(9), Ok(9)]);
    assert_eq!(m.now(), sim_periph::Instant::ZERO, "no latency added");
    let mut word = [0; 4];
    assert!(m.read_memory(SLOW + 4, &mut word));
    assert_eq!(u32::from_le_bytes(word), 9);
}

/// An address no output of the port decodes gets the default slave's error: the probe's access faults there.
#[test]
fn a_debugger_access_no_output_decodes_faults() {
    let (m, id) = debugged(vec![(0x0800_0000, None), (0x4000_0000, Some(1))]);
    assert_eq!(answers(&m, id), [Err(0x0800_0000), Err(0x4000_0000)]);
}

/// `DV4-debug-immediate` on the core's path: a debugger read that a step stalls until 1 us answers the attempt's
/// answer (0, a stall carries no value) at once, and one the step answers after a latency answers its value at once;
/// the machine's time stays, and nothing is held: a run past the stall's end calls the step no more.
#[test]
fn a_debugger_access_a_step_stalls_or_delays_answers_at_once() {
    let (mut m, id) = debugged(vec![(HOLD, None), (HOLD + 4, None)]);
    assert_eq!(answers(&m, id), [Ok(0), Ok(holdup::LATE)]);
    assert_eq!(m.now(), sim_periph::Instant::ZERO, "no latency, no hold");
    assert_eq!(holdup::calls(&m), 2, "one call each");
    m.run_for(sim_periph::SimDuration::from_ps(2_000_000))
        .unwrap();
    assert_eq!(holdup::calls(&m), 2, "no repeat at the stall's end");
}

/// A core whose C-AHB port reaches a flash (the vector table and the program) and whose S-AHB port reaches SRAM and,
/// behind [`slow::Slow`], a RAM at `SLOW`.
#[derive(Composite)]
struct RunOnMatrix {
    cpu: CortexM,
    hclk: FixedClock,
    flash: MemoryBlock,
    sram: MemoryBlock,
    slow: Slow,
    slow_ram: MemoryBlock,
    matrix: BusMatrix,
}

/// The flash of [`RunOnMatrix`].
const FLASH: u32 = 0x0800_0000;

/// [`RunOnMatrix`] at 100 MHz with `recorder`, running `program` from `FLASH + 8` (the stack at the end of SRAM).
fn run_on_matrix(program: &[u16], recorder: sim_machine::Recorder) -> Machine {
    let board = RunOnMatrix {
        cpu: CortexM::builder().spec(CortexMSpec::CORTEX_M33).build(),
        hclk: FixedClock::builder()
            .freq(Freq::hz(100_000_000).unwrap())
            .build(),
        flash: MemoryBlock::new(Memory::flash(0x1000)),
        sram: MemoryBlock::new(Memory::ram(0x1000)),
        slow: Slow::default(),
        slow_ram: MemoryBlock::new(Memory::ram(0x1000)),
        matrix: BusMatrix::new(),
    };
    board.hclk.clock().to(board.cpu.processor_clock());
    board.hclk.clock().to(board.slow.clk());
    let c_ahb = board.matrix.input(board.cpu.port(CorePort::CAhb));
    let s_ahb = board.matrix.input(board.cpu.port(CorePort::SAhb));
    (board.matrix.output(FLASH..FLASH + 0x1000))
        .to(&board.flash)
        .from([c_ahb]);
    (board.matrix.output(SRAM..SRAM + 0x1000))
        .to(&board.sram)
        .from([s_ahb]);
    (board.matrix.output(SLOW..SLOW + 0x1000))
        .with(board.slow.middleware())
        .to(&board.slow_ram)
        .from([s_ahb]);
    let mut options = BuildOptions::new();
    options.profiler(recorder);
    let mut m = Machine::build_with(&board, options).unwrap();
    // SP, the reset vector (Thumb, at 8), then the program.
    let mut halves = vec![0x1000, 0x2000, 0x0009, 0x0800];
    halves.extend_from_slice(program);
    let image: Vec<u8> = halves.iter().flat_map(|h| h.to_le_bytes()).collect();
    assert!(m.write_memory(FLASH, &image));
    m
}

/// The word at `addr`.
fn word(m: &Machine, addr: u32) -> u32 {
    let mut word = [0; 4];
    assert!(m.read_memory(addr, &mut word));
    u32::from_le_bytes(word)
}

/// A CPU load whose walk a step's latency pauses (`ldr r2, [r1]` of the RAM behind [`slow::Slow`], two edges of
/// 100 MHz) answers once its walk resumes at the latency's end, where the CPU's hold ends (`held.rs`): the `str`
/// after it stores the RAM's word to SRAM. With the recorder off and counting.
#[test]
fn a_cpu_load_behind_a_latency_answers_at_its_resume() {
    // `mov.w r0, #SRAM`; `mov.w r1, #SLOW`; `ldr r2, [r1]`; `str r2, [r0]`; `b .`.
    let program = [0xF04F, 0x5000, 0xF04F, 0x5140, 0x680A, 0x6002, 0xE7FE];
    for recorder in [
        sim_machine::Recorder::off(),
        sim_machine::Recorder::counting(),
    ] {
        let mut m = run_on_matrix(&program, recorder);
        assert!(m.write_memory(SLOW, &7u32.to_le_bytes()));
        m.run_for(sim_periph::SimDuration::from_ps(1_000_000))
            .unwrap();
        assert_eq!(word(&m, SRAM), 7);
    }
}
