//! `#[model]` pin pairs through their generated handles (ports.md "The pin pair", pin-usage.md "Declare a pin").
//!
//! A sampled pin and a polled pin array: a pad of one party pulls a wire low against the other's pull-up, the
//! sampled pin reacts to the fall, and the pad reads the resolved level, its own drive included.

/// A party: a sampled pin `sda` with a pull-up, and four polled pads, pad 2 pulling low from 5 ns on.
#[sim_regs_macro::model]
pub mod party {
    use sim_iface::Drive;
    use sim_periph::time::LevelChange;
    use sim_periph::{
        Each, Instant, Level, Pin, Polled, PortNumber, Sampled, State, Step, Timeline,
    };

    /// A pad of the party.
    pub type Pad = PortNumber<0, 3>;

    /// The party's description.
    pub struct Party {}

    struct Model {
        pub sda: Pin<Sampled<Level>>,
        pub pads: Each<Pad, Pin<Polled<Level>>>,
        falls: State<u8>,
    }

    impl Model {
        /// A pull-up.
        #[must_use]
        pub fn sda(&self) -> Drive {
            Drive::Weak(Level::High)
        }

        /// Released; pad 2 pulls low from 5 ns on.
        #[must_use]
        pub fn pads(&self, n: Pad) -> impl Timeline<Value = Drive> {
            let then = if n.number() == 2 {
                Drive::Strong(Level::Low)
            } else {
                Drive::Released
            };
            Step::now(Drive::Released).then_at(Instant::from_ps(5_000), then)
        }

        /// The falls `sda` reacted to.
        pub(crate) fn falls(&self) -> u8 {
            *self.falls
        }

        /// `sda` as sampled, and pad `n` as polled.
        pub(crate) fn levels(&self, n: Pad) -> (Level, Level) {
            (*self.sda, *self.pads[n])
        }

        #[on(sda, when = change.is_falling())]
        fn fell(&mut self) {
            *self.falls += 1;
        }
    }
}

use sim_cortex_m::{CortexM, CortexMSpec};
use sim_machine::{Composite, Machine};
use sim_periph::{Freq, Level, SimDuration};
use sim_periph_generic::FixedClock;

use party::{Pad, Party};

/// A clocked core and two parties.
#[derive(Composite)]
struct Board {
    cpu: CortexM,
    hclk: FixedClock,
    a: Party,
    b: Party,
}

/// What party `name` sees: `sda`, pad 2, and the falls of `sda`.
fn seen(m: &Machine, name: &str) -> (Level, Level, u8) {
    let party = m.model(m.find::<Party>(name).expect("a party"));
    let pad = Pad::try_from(2).expect("pad 2");
    let (sda, pad) = party.levels(pad);
    (sda, pad, party.falls())
}

#[test]
fn generated_pin_handles_join_a_pad_and_a_pin_into_one_wire() {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).expect("a rate"))
        .build();
    hclk.clock().to(cpu.processor_clock());
    let board = Board {
        cpu,
        hclk,
        a: Party::default(),
        b: Party::default(),
    };
    board.a.pads(2).to(board.b.sda());
    let mut m = Machine::build(&board).expect("the board builds");
    assert_eq!(seen(&m, "a").1, Level::High, "the pull-up of b");
    assert_eq!(
        seen(&m, "b"),
        (Level::High, Level::Low, 0),
        "joined, no reaction"
    );
    m.run_for(SimDuration::from_ps(10_000)).expect("the run");
    assert_eq!(
        seen(&m, "a").1,
        Level::Low,
        "a's pad reads its own strong low"
    );
    assert_eq!(seen(&m, "b").0, Level::Low, "b's pin took the fall");
    assert_eq!(seen(&m, "b").2, 1, "and reacted once");
}

#[test]
fn a_pad_number_outside_the_array_fails_the_build() {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).expect("a rate"))
        .build();
    hclk.clock().to(cpu.processor_clock());
    let board = Board {
        cpu,
        hclk,
        a: Party::default(),
        b: Party::default(),
    };
    board.a.pads(7).to(board.b.sda());
    let err = Machine::build(&board).err();
    assert_eq!(
        err,
        Some(sim_machine::BuildError::PortOutOfRange {
            part: "a".to_owned(),
            port: "pads",
            index: 7
        })
    );
}
