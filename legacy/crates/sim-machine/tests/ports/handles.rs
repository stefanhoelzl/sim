//! The generated port handles of `#[model]` descriptions wire through `.to`.
//!
//! ports.md "Wiring": an output to an input of its value type, fan-out, a
//! numbered port by its number, a named port by its variant; the build checks the wires as it checks the
//! hand-written handles'.

use sim_cortex_m::{CortexM, CortexMSpec};
use sim_machine::{BuildError, Composite, Machine};
use sim_periph::Freq;
use sim_periph_generic::FixedClock;

/// A source: one output and a named output group.
#[sim_regs_macro::model]
pub mod source {
    use sim_periph::{Level, State};
    use sim_regs_macro::PortIndex;

    /// The source's events.
    #[derive(PortIndex)]
    pub enum Event {
        /// The first.
        Update,
        /// The second.
        Trigger,
    }

    /// The source's description.
    pub struct Source {}

    struct Model {
        on: State<bool>,
    }

    impl Model {
        /// High while on.
        #[must_use]
        pub fn irq(&self) -> Level {
            Level::from(*self.on)
        }

        /// High while on, for the trigger only.
        #[must_use]
        pub fn event(&self, e: Event) -> Level {
            Level::from(*self.on && e == Event::Trigger)
        }
    }
}

/// A sink: one sampled input and four numbered lines.
#[sim_regs_macro::model]
pub mod sink {
    use sim_periph::{Each, Level, PortNumber, Sampled};

    /// A line of the sink.
    pub type Line = PortNumber<1, 4>;

    /// The sink's description.
    pub struct Sink {}

    struct Model {
        pub trg: Sampled<Level>,
        pub lines: Each<Line, Sampled<Level>>,
    }
}

use sink::Sink;
use source::{Event, Source};

/// A clocked core, a source, and two sinks.
#[derive(Composite)]
struct Board {
    cpu: CortexM,
    hclk: FixedClock,
    src: Source,
    a: Sink,
    b: Sink,
}

fn board() -> Board {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).expect("a frequency"))
        .build();
    hclk.clock().to(cpu.processor_clock());
    Board {
        cpu,
        hclk,
        src: Source::default(),
        a: Sink::default(),
        b: Sink::default(),
    }
}

fn error(board: &Board) -> BuildError {
    Machine::build(board).expect_err("a build error")
}

#[test]
fn generated_handles_wire_outputs_to_inputs_by_number_and_by_variant() {
    let board = board();
    board.src.irq().to(board.a.trg());
    board.src.irq().to(board.b.lines(4));
    board.src.event(Event::Trigger).to(board.a.lines(1));
    let m = Machine::build(&board).unwrap();
    let open: Vec<(&str, &str)> = m
        .unconnected()
        .iter()
        .map(|(n, p)| (n.as_str(), *p))
        .filter(|(n, _)| ["src", "a", "b"].contains(n))
        .collect();
    assert_eq!(
        open,
        [("b", "trg")],
        "fan-out from irq, a line of each sink"
    );
}

#[test]
fn a_number_outside_a_numbered_port_fails_the_build_naming_the_number_as_written() {
    for number in [5, 0] {
        let board = board();
        board.src.irq().to(board.a.lines(number));
        assert_eq!(
            error(&board),
            BuildError::PortOutOfRange {
                part: "a".to_owned(),
                port: "lines",
                index: number
            },
            "line {number}"
        );
    }
}

#[test]
fn two_outputs_on_one_input_fail_the_build() {
    let board = board();
    board.src.irq().to(board.a.trg());
    board.src.event(Event::Update).to(board.a.trg());
    assert_eq!(
        error(&board),
        BuildError::MultipleDrivers {
            part: "a".to_owned(),
            port: "trg",
            index: 0
        }
    );
}
