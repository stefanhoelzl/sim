//! The placement of a `#[model]` part's register window (memory-access.md "Interconnects"): an interconnect output
//! that leads to it, an alias at a further output, and the build's errors.
#![expect(
    clippy::expect_used,
    reason = "test helpers outside #[test] fns; a failed expect is a test failure"
)]

/// The register list of `Latch`: `DATA` (a read-write word) at 0x0 and `FLAG` at 0x8.
macro_rules! latch_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            DATA @ 0x0 reset 0x0 { V @ 0:32 rw; }
            FLAG @ 0x8 reset 0x0 { ON @ 0 rw; }
        } }
    };
}

/// A latch: a register that keeps what the bus writes.
#[sim_regs_macro::model(regs = latch_regs)]
pub mod latch {
    /// The latch's description.
    pub struct Latch {}

    struct Model {}

    impl Model {
        /// What the bus wrote into `DATA`.
        #[must_use]
        pub fn data(&self) -> u32 {
            *self.data.v
        }
    }
}

/// A model without registers.
#[sim_regs_macro::model]
pub mod plain {
    use sim_periph::State;

    /// The description of a model without registers.
    pub struct Plain {}

    struct Model {
        n: State<u8>,
    }
}

use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_machine::{BuildError, BuildOptions, BusMatrix, Composite, Machine};
use sim_periph::Freq;
use sim_periph_generic::FixedClock;
use sim_types::{Addr, DebugAccess, DebugEvent, Probe, ProbeAction};

use latch::Latch;
use plain::Plain;

/// Where the latch's window is.
const LATCH: u32 = 0x4000_0000;
/// Where its alias is.
const ALIAS: u32 = 0x5000_0000;

/// Writes `value` to each address on attach, then reads each back.
#[derive(Debug, Default)]
struct Poke {
    writes: Vec<(u32, u32)>,
    read: Vec<Result<u32, String>>,
}

impl Probe for Poke {
    fn on_event(&mut self, ev: DebugEvent<'_>, t: &mut dyn DebugAccess) -> ProbeAction {
        if ev == DebugEvent::Attached {
            for &(addr, value) in &self.writes {
                let _ = t.write(Addr::new(addr), &value.to_le_bytes());
            }
            for &(addr, _) in &self.writes {
                let mut b = [0; 4];
                let read = t
                    .read(Addr::new(addr), &mut b)
                    .map(|()| u32::from_le_bytes(b));
                self.read.push(read.map_err(|e| e.to_string()));
            }
        }
        ProbeAction::Pass
    }
}

/// A clocked core whose ports are on the bus matrix `sys`, a latch, and a model without registers.
#[derive(Composite)]
struct Board {
    cpu: CortexM,
    hclk: FixedClock,
    sys: BusMatrix,
    latch: Latch,
    plain: Plain,
}

impl Board {
    fn new() -> Self {
        let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
        let hclk = FixedClock::builder()
            .freq(Freq::hz(1_000_000).expect("a rate"))
            .build();
        hclk.clock().to(cpu.processor_clock());
        let sys = BusMatrix::new();
        sys.input(cpu.port(CorePort::CAhb));
        sys.input(cpu.port(CorePort::SAhb));
        Self {
            cpu,
            hclk,
            sys,
            latch: Latch::default(),
            plain: Plain::default(),
        }
    }

    /// Builds it with a probe that makes `writes`; the machine and what the probe read back.
    fn build(
        self,
        writes: Vec<(u32, u32)>,
    ) -> Result<(Machine, Vec<Result<u32, String>>), BuildError> {
        let mut options = BuildOptions::new();
        let probe = options.probe(Poke {
            writes,
            read: Vec::new(),
        });
        let m = Machine::build_with(&self, options)?;
        let read = m.probe::<Poke>(probe).expect("the probe").read.clone();
        Ok((m, read))
    }
}

/// The register windows of part `name`: (base, size).
fn windows(m: &Machine, name: &str) -> Vec<(u32, u32)> {
    let part = m.parts().find(|p| p.name == name).expect("the part");
    part.windows().map(|w| (w.base, w.size)).collect()
}

/// What the latch's `DATA` holds.
fn data(m: &Machine) -> u32 {
    m.model(m.find::<Latch>("latch").expect("the latch")).data()
}

#[test]
fn a_placed_description_answers_the_bus_at_its_window() {
    let board = Board::new();
    board.sys.output(LATCH..LATCH + 0xC).to(&board.latch);
    let (m, read) = board
        .build(vec![(LATCH, 0x1234_5678), (LATCH + 4, 7)])
        .expect("the board builds");
    assert_eq!(
        windows(&m, "latch"),
        [(LATCH, 0xC)],
        "the size of its output"
    );
    assert_eq!(data(&m), 0x1234_5678, "the write reached the register");
    assert_eq!(
        read,
        [Ok(0x1234_5678), Ok(0)],
        "a read gives it back; an offset without a register reads 0"
    );
    assert!(
        windows(&m, "plain").is_empty(),
        "an unplaced part has no window"
    );
}

#[test]
fn a_further_placement_is_an_alias_of_the_same_registers() {
    let board = Board::new();
    board.sys.output(LATCH..LATCH + 0x400).to(&board.latch);
    board.sys.output(ALIAS..ALIAS + 0x400).to(&board.latch);
    let (m, read) = board.build(vec![(ALIAS, 9)]).expect("the board builds");
    assert_eq!(
        windows(&m, "latch"),
        [(LATCH, 0x400), (ALIAS, 0x400)],
        "both windows, of the size the outputs give"
    );
    assert_eq!((data(&m), read), (9, vec![Ok(9)]));
}

#[test]
fn placements_of_different_sizes_fail_the_build() {
    let board = Board::new();
    board.sys.output(LATCH..LATCH + 0x400).to(&board.latch);
    board.sys.output(ALIAS..ALIAS + 0x800).to(&board.latch);
    let err = board.build(Vec::new()).err();
    assert_eq!(err, Some(BuildError::Placement("latch".to_owned())));
}

#[test]
fn a_placed_description_outside_the_description_fails_the_build() {
    let board = Board::new();
    let stray = Latch::default();
    board.sys.output(LATCH..LATCH + 0xC).to(&stray);
    let err = board.build(Vec::new()).err();
    assert_eq!(
        err,
        Some(BuildError::Unreachable {
            from: "sys".to_owned(),
            part: std::any::type_name::<Latch>(),
        })
    );
}
