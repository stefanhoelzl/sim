//! A `#[model]` clock output drives polled clock inputs on a clock net (ports.md "Polled inputs").
//!
//! The output is a `pub` `#[continuous]` method that returns a `Clock`; its generated handle wires it to the polled
//! clock inputs of other `#[model]` parts.

/// A clock source: the root clock divided by 1 000, by 2 000 from 5 ns on.
#[sim_regs_macro::model]
pub mod osc {
    use sim_periph::{Clock, Instant, State, Step, Timeline};

    /// The source's description.
    pub struct Osc {}

    struct Model {
        #[default(1_000)]
        div: State<u32>,
    }

    impl Model {
        /// The output clock.
        #[continuous]
        pub fn clk(&self) -> Clock {
            Clock::root().divide(*self.div)
        }

        /// Low, then high from 5 ns on: when the divider changes.
        fn switch() -> impl Timeline<Value = bool> {
            Step::now(false).then_at(Instant::from_ps(5_000), true)
        }

        #[on(Self::switch())]
        fn slow_down(&mut self) {
            *self.div = 2_000;
        }
    }
}

/// A consumer of a clock: its rate is that of its clock input.
#[sim_regs_macro::model]
pub mod user {
    use sim_periph::{Clock, Freq, Polled};

    /// The consumer's description.
    pub struct User {}

    struct Model {
        pub hclk: Polled<Clock>,
    }

    impl Model {
        /// The rate of the clock input, `None` while it is stopped.
        #[must_use]
        pub fn rate(&self) -> Option<Freq> {
            self.hclk.freq()
        }
    }
}

use sim_cortex_m::{CortexM, CortexMSpec};
use sim_machine::{Composite, Machine};
use sim_periph::{Freq, SimDuration};
use sim_periph_generic::FixedClock;

use osc::Osc;
use user::User;

/// A clocked core, a clock source, and two consumers.
#[derive(Composite)]
struct Board {
    cpu: CortexM,
    hclk: FixedClock,
    osc: Osc,
    a: User,
    b: User,
}

/// The rate consumer `name` reads, in Hz (a whole number of Hz here).
fn rate(m: &Machine, name: &str) -> Option<u64> {
    let user = m.model(m.find::<User>(name).expect("a consumer"));
    user.rate().map(|f| f.num() / f.den())
}

#[test]
fn a_clock_output_drives_its_consumers_and_hands_each_change() {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).expect("a rate"))
        .build();
    hclk.clock().to(cpu.processor_clock());
    let board = Board {
        cpu,
        hclk,
        osc: Osc::default(),
        a: User::default(),
        b: User::default(),
    };
    board.osc.clk().to(board.a.hclk());
    board.osc.clk().to(board.b.hclk());
    let mut m = Machine::build(&board).expect("the board builds");
    assert_eq!(
        (rate(&m, "a"), rate(&m, "b")),
        (Some(1_000_000_000), Some(1_000_000_000)),
        "both joined the source's clock at the start"
    );
    m.run_for(SimDuration::from_ps(10_000)).expect("the run");
    assert_eq!(
        (rate(&m, "a"), rate(&m, "b")),
        (Some(500_000_000), Some(500_000_000)),
        "the divider's change reached both"
    );
    let open = m.unconnected().iter().filter(|(_, input)| *input == "hclk");
    assert_eq!(
        open.count(),
        0,
        "both inputs are driven: {:?}",
        m.unconnected()
    );
}

/// A consumer of a group of three clocks: the rate of each.
#[sim_regs_macro::model]
pub mod taps {
    use sim_periph::{Clock, Each, Polled, PortIndex, PortNumber};

    /// A clock of the group.
    pub type Tap = PortNumber<0, 2>;

    /// The consumer's description.
    pub struct Taps {}

    struct Model {
        pub clocks: Each<Tap, Polled<Clock>>,
    }

    impl Model {
        /// The rate of each clock of the group in Hz, 0 while it is stopped.
        #[must_use]
        pub fn rates(&self) -> [u64; 3] {
            [0, 1, 2].map(|n| {
                let tap = Tap::from_index(n).expect("a clock of the group");
                self.clocks[tap].freq().map_or(0, |f| f.num() / f.den())
            })
        }
    }
}

/// A clocked core, a clock source, and a consumer of a clock group.
#[derive(Composite)]
struct Tapped {
    cpu: CortexM,
    hclk: FixedClock,
    osc: Osc,
    taps: taps::Taps,
}

#[test]
fn a_clock_wire_to_an_element_of_a_clock_group_drives_that_element_only() {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).expect("a rate"))
        .build();
    hclk.clock().to(cpu.processor_clock());
    let board = Tapped {
        cpu,
        hclk,
        osc: Osc::default(),
        taps: taps::Taps::default(),
    };
    board.osc.clk().to(board.taps.clocks(1));
    let mut m = Machine::build(&board).expect("the board builds");
    let rates = |m: &Machine| m.model(m.find::<taps::Taps>("taps").expect("taps")).rates();
    assert_eq!(
        rates(&m),
        [0, 1_000_000_000, 0],
        "element 1 runs, the others stand"
    );
    m.run_for(SimDuration::from_ps(10_000)).expect("the run");
    assert_eq!(
        rates(&m),
        [0, 500_000_000, 0],
        "the change reached element 1 only"
    );
}
