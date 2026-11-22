//! A `when` filter on a wired input (ports.md "Watch guards and filters").
//!
//! A wired value is no `Seek` source, so every change is sampled and the filter decides at the sampling whether the
//! action runs.

/// A source: its line rises at 5 ns, falls at 10 ns, and rises again at 15 ns.
#[sim_regs_macro::model]
pub mod pulser {
    use sim_periph::{Instant, Level, Step, Timeline};

    /// The source's description.
    pub struct Pulser {}

    struct Model {}

    impl Model {
        /// Low, high from 5 ns, low from 10 ns, high from 15 ns.
        #[must_use]
        pub fn line(&self) -> impl Timeline<Value = Level> {
            Step::now(Level::Low)
                .then_at(Instant::from_ps(5_000), Level::High)
                .then_at(Instant::from_ps(10_000), Level::Low)
                .then_at(Instant::from_ps(15_000), Level::High)
        }
    }
}

/// A rise counter: a sampled line whose action a filter passes only for a rise.
#[sim_regs_macro::model]
pub mod counter {
    use sim_periph::State;
    use sim_periph::time::LevelChange;
    use sim_periph::{Level, Sampled};

    /// The counter's description.
    pub struct Counter {}

    struct Model {
        pub trg: Sampled<Level>,
        rises: State<u8>,
    }

    impl Model {
        /// The rises the action counted.
        #[must_use]
        pub fn rises(&self) -> u8 {
            *self.rises
        }

        /// The line as last sampled.
        #[must_use]
        pub fn level(&self) -> Level {
            *self.trg
        }

        #[on(trg, when = change.is_rising())]
        fn rise(&mut self) {
            *self.rises += 1;
        }
    }
}

use sim_cortex_m::{CortexM, CortexMSpec};
use sim_machine::{Composite, Machine};
use sim_periph::{Freq, Level, SimDuration};
use sim_periph_generic::FixedClock;

use counter::Counter;
use pulser::Pulser;

/// A clocked core, the source, and the counter.
#[derive(Composite)]
struct Board {
    cpu: CortexM,
    hclk: FixedClock,
    src: Pulser,
    dst: Counter,
}

/// What the counter holds at the end of a run to `ps`: its rises and its line.
fn after(ps: u64) -> (u8, Level) {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).expect("a rate"))
        .build();
    hclk.clock().to(cpu.processor_clock());
    let board = Board {
        cpu,
        hclk,
        src: Pulser::default(),
        dst: Counter::default(),
    };
    board.src.line().to(board.dst.trg());
    let mut m = Machine::build(&board).expect("the board builds");
    m.run_for(SimDuration::from_ps(ps)).expect("the run");
    let dst = m.model(m.find::<Counter>("dst").expect("the counter"));
    (dst.rises(), dst.level())
}

#[test]
fn a_filtered_wired_input_runs_its_action_only_for_the_changes_that_pass() {
    assert_eq!(after(7_000), (1, Level::High), "the first rise passes");
    assert_eq!(
        after(12_000),
        (1, Level::Low),
        "the fall is delivered, its action filtered out"
    );
    assert_eq!(after(20_000), (2, Level::High), "the second rise passes");
}
