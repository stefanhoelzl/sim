//! Stamps in a model on the harness.
//!
//! A reaction records the instant of its delivery and a trigger's action the instant of its change, each the instant
//! of its own action (timelines.md "Concepts"). A root-sampled input reacts 1 ps after its change (instants.md,
//! `k = 1`).

/// Records when `go` rose, records the deadline 5 ns later, and records when the deadline's trigger fired.
#[sim_regs_macro::model]
pub mod stamper {
    use sim_periph::time::{Stamp, Step};
    use sim_periph::{Level, Sampled, SimDuration};

    /// The stamper's description.
    pub struct Stamper {}

    struct Model {
        pub go: Sampled<Level>,
        deadline: Stamp,
        rose: Stamp,
        fired: Stamp,
    }

    impl Model {
        #[on(go)]
        fn go(&mut self) {
            self.rose.record();
            self.deadline.record_after(SimDuration::from_ps(5_000));
        }

        #[on(Step::events(&self.deadline))]
        fn timeout(&mut self) {
            self.fired.record();
        }
    }

    mod inspected {
        use sim_machine::Harness;
        use sim_periph::{Instant, Level};

        use super::{Model, Stamper};

        #[test]
        fn each_action_records_its_own_instant() {
            let stamper = Stamper::default();
            let go = stamper.go();
            let mut h = Harness::default()
                .join(stamper)
                .build()
                .expect("the harness builds");
            h.advance_to(Instant::from_ps(3_000));
            h.drive(&go, Level::High);
            h.advance_to(Instant::from_ps(20_000));
            assert_eq!(
                h.inspect(|m: &Model| *m.rose),
                Some(Instant::from_ps(3_001)),
                "the reaction's, at the sampling 1 ps after the drive"
            );
            assert_eq!(
                h.inspect(|m: &Model| *m.fired),
                Some(Instant::from_ps(8_001)),
                "the trigger's"
            );
        }
    }
}
