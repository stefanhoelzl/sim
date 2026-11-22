//! `#[model]` models wired through their generated handles deliver (ports.md "Delivery", "Joining").
//!
//! A value output reaches a sampled and a polled input, and a stream output a stream input, each through the typed
//! end its handle carries; a port group's handle carries the end of the port its number names.

/// A source: `wave` rises from 1 to 2 at 5 ns, and a trigger on it pushes 7 into `tx`.
#[sim_regs_macro::model]
pub mod source {
    use sim_periph::{Instant, PortNumber, Step, Stream, Timeline};

    /// A lane of the source and the sink.
    pub type Lane = PortNumber<1, 2>;

    /// The source's description.
    pub struct Source {}

    struct Model {
        pub tx: Stream<u8>,
    }

    impl Model {
        /// 1, then 2 from 5 ns on.
        #[must_use]
        pub fn wave(&self) -> impl Timeline<Value = u8> {
            Step::now(1).then_at(Instant::from_ps(5_000), 2)
        }

        /// Lane `n`: its number, times the wave from 5 ns on.
        #[must_use]
        pub fn lane(&self, n: Lane) -> impl Timeline<Value = u8> {
            let n = u8::try_from(n.number()).unwrap_or(u8::MAX);
            Step::now(n).then_at(Instant::from_ps(5_000), 2 * n)
        }

        #[on(self.wave())]
        fn push(&mut self) {
            self.tx.push(7);
        }
    }
}

/// A sink: `cmd` (sampled) counts its reactions, `vin` is polled, and `rx` (a sampled stream) sums its items.
#[sim_regs_macro::model]
pub mod sink {
    use sim_periph::{Each, Polled, Sampled, State, Stream};

    use super::source::Lane;

    /// The sink's description.
    pub struct Sink {}

    struct Model {
        pub cmd: Sampled<u8>,
        pub vin: Polled<u8>,
        pub rx: Sampled<Stream<u8>>,
        pub lanes: Each<Lane, Sampled<u8>>,
        pub levels: Each<Lane, Polled<u8>>,
        reacted: State<u8>,
        sum: State<u8>,
    }

    impl Model {
        #[on(cmd)]
        fn took(&mut self) {
            *self.reacted += 1;
        }

        #[on(rx)]
        fn got(&mut self, items: &[u8]) {
            *self.sum += items.iter().sum::<u8>();
        }
    }

    mod tests {
        use sim_cortex_m::{CortexM, CortexMSpec};
        use sim_machine::{Composite, Machine};
        use sim_periph::{Freq, SimDuration};
        use sim_periph_generic::FixedClock;

        use super::super::source::Lane;
        use super::super::source::Source;
        use super::Sink;

        /// A clocked core, a source, and a sink.
        #[derive(Composite)]
        struct Board {
            cpu: CortexM,
            hclk: FixedClock,
            src: Source,
            dst: Sink,
        }

        /// What the sink holds: `cmd`, `vin`, its reactions to `cmd`, and the sum of `rx`'s items.
        fn seen(m: &Machine) -> (u8, u8, u8, u8) {
            let sink = m.model(m.find::<Sink>("dst").expect("the sink"));
            (*sink.cmd, *sink.vin, *sink.reacted, *sink.sum)
        }

        #[test]
        fn generated_handles_deliver_values_and_a_stream() {
            let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
            let hclk = FixedClock::builder()
                .freq(Freq::hz(1_000_000).expect("a rate"))
                .build();
            hclk.clock().to(cpu.processor_clock());
            let board = Board {
                cpu,
                hclk,
                src: Source::default(),
                dst: Sink::default(),
            };
            board.src.wave().to(board.dst.cmd());
            board.src.wave().to(board.dst.vin());
            board.src.tx().to(board.dst.rx());
            let mut m = Machine::build(&board).expect("the board builds");
            assert_eq!(seen(&m), (1, 1, 0, 0), "joined to the wave, no reaction");
            m.run_for(SimDuration::from_ps(10_000)).expect("the run");
            assert_eq!(
                seen(&m),
                (2, 2, 1, 7),
                "the rise reached both inputs, the pushed item the stream input"
            );
        }

        #[test]
        fn a_group_handle_delivers_to_the_port_its_number_names() {
            let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
            let hclk = FixedClock::builder()
                .freq(Freq::hz(1_000_000).expect("a rate"))
                .build();
            hclk.clock().to(cpu.processor_clock());
            let board = Board {
                cpu,
                hclk,
                src: Source::default(),
                dst: Sink::default(),
            };
            let lane = |n: usize| Lane::try_from(n).expect("a lane");
            board.src.lane(2).to(board.dst.lanes(1));
            board.src.lane(1).to(board.dst.lanes(2));
            board.src.lane(2).to(board.dst.levels(1));
            let mut m = Machine::build(&board).expect("the board builds");
            let lanes = |m: &Machine| {
                let sink = m.model(m.find::<Sink>("dst").expect("the sink"));
                (
                    *sink.lanes[lane(1)],
                    *sink.lanes[lane(2)],
                    *sink.levels[lane(1)],
                )
            };
            assert_eq!(lanes(&m), (2, 1, 2), "each lane joined its source lane");
            m.run_for(SimDuration::from_ps(10_000)).expect("the run");
            assert_eq!(
                lanes(&m),
                (4, 2, 4),
                "the rise reached both lanes and the polled one"
            );
        }
    }
}
