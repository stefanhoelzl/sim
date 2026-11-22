//! The debugger's accesses of a machine without a probe ([`System::debug`](crate::system::System::debug)): on a core
//! whose ports a matrix attaches, they take the list of the core's port by the core's port rule, issued on the
//! debugger's port with the debug attribute.

use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_periph::access::{MasterPort, Request};
use sim_periph::model::{PortIndex, Reply};
use sim_periph::{Freq, Size};
use sim_periph_generic::FixedClock;

use crate::{BusMatrix, Composite, Machine, Memory, MemoryBlock};
use by_master::ByMaster;
use spy::Spy;

/// SRAM's first word, on S-AHB, and the word behind `ByMaster`.
const SRAM: u32 = 0x2000_0000;
const BY: u32 = 0x2001_0000;

/// Acting middleware: keeps the master port and the debug attribute of each access it sees.
#[sim_regs_macro::model]
pub(crate) mod spy {
    use sim_periph::State;
    use sim_periph::access::{MasterPort, Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::Effects;

    /// The spy's description.
    pub struct Spy {}

    struct Model {
        seen: State<Vec<(MasterPort, bool)>>,
    }

    /// What the spy of `m` saw: the master port and the debug attribute of each access.
    pub(crate) fn seen(m: &crate::Machine) -> Vec<(MasterPort, bool)> {
        let spy = m.find::<super::Spy>("spy").unwrap();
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
            self.seen.push((req.master(), req.attrs().debug));
            Route::pass()
        }
    }
}

/// Pure middleware that decides on the master alone, never reading the attributes: it answers 1 to an access of a
/// master port with index 1 (the core's S-AHB) and 2 to any other (the debugger's port has index 0).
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

/// A core whose S-AHB port is a matrix input that reaches SRAM with the spy in front, and `ByMaster` in front of
/// a second memory at `BY`; no probe.
#[derive(Composite)]
struct SAhbOnly {
    cpu: CortexM,
    hclk: FixedClock,
    sram: MemoryBlock,
    spy: Spy,
    by: ByMaster,
    by_ram: MemoryBlock,
    matrix: BusMatrix,
}

fn machine() -> Machine {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).unwrap())
        .build();
    hclk.clock().to(cpu.processor_clock());
    let (spy, matrix) = (Spy::default(), BusMatrix::new());
    let s_ahb = matrix.input(cpu.port(CorePort::SAhb));
    let sram = MemoryBlock::new(Memory::ram(0x1000));
    (matrix.output(SRAM..SRAM + 0x1000))
        .with(spy.middleware())
        .to(&sram)
        .from([s_ahb]);
    let (by, by_ram) = (ByMaster::default(), MemoryBlock::new(Memory::ram(0x1000)));
    (matrix.output(BY..BY + 0x1000))
        .with(by.middleware())
        .to(&by_ram)
        .from([s_ahb]);
    let board = SAhbOnly {
        cpu,
        hclk,
        sram,
        spy,
        by,
        by_ram,
        matrix,
    };
    Machine::build(&board).unwrap()
}

/// A host's debug access without a probe takes S-AHB's list for SRAM, issued on the debugger's port with the debug
/// attribute; an address the core's unattached C-AHB port would take finds no path.
#[test]
fn a_debugger_read_takes_the_core_path() {
    let mut m = machine();
    let write = m.with_cx(|sys, cx| sys.debug(cx, (SRAM, Size::Word), Some(0x55)));
    let read = m.with_cx(|sys, cx| sys.debug(cx, (SRAM, Size::Word), None));
    assert_eq!((write, read), (Ok(0), Ok(0x55)), "a write answers 0");
    let code = m.with_cx(|sys, cx| sys.debug(cx, (0x0800_0000, Size::Word), None));
    assert!(code.is_err(), "C-AHB is attached nowhere: {code:?}");
    let debugger = m.debugger_port();
    assert_eq!(spy::seen(&m), [(debugger, true), (debugger, true)]);
}

/// A place isn't keyed by the master, so a debug access neither keeps one nor is served from one: after an access of
/// the core's S-AHB port keeps its place at `BY`, the debugger's read there gets the answer `ByMaster` gives the
/// debugger, and a later S-AHB access still gets its own.
#[test]
fn a_step_that_decides_on_the_master_answers_the_debugger_its_own() {
    let mut m = machine();
    let s_ahb = MasterPort::from_parts(0, CorePort::SAhb.index());
    let core = |m: &mut Machine| {
        let req = Request::read(BY).issued_by(s_ahb);
        m.with_cx(|sys, cx| {
            let now = sys.now();
            sys.chain_access(cx, &req, now).into_reply().unwrap()
        })
    };
    assert_eq!(
        core(&mut m),
        Reply::ok(1),
        "the core's access keeps its place"
    );
    let debugged = m.with_cx(|sys, cx| sys.debug(cx, (BY, Size::Word), None));
    assert_eq!(
        debugged,
        Ok(2),
        "the debugger's own answer, not the place's"
    );
    assert_eq!(
        core(&mut m),
        Reply::ok(1),
        "the core's place still serves the core"
    );
}
