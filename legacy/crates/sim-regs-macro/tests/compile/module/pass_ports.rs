//! A model module with every input kind, samplings, guards, filters, reactions taking their parameters by name, and
//! value outputs (one port, a port array, a timeline) and a stream output compiles.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    use sim_periph::model::Effects;
    use sim_periph::time::{Change, LevelChange};
    use sim_periph::{Anchored, Clock, Each, Instant, Level, Polled, PortNumber, Sampled, State, Step, Stream, Timeline};
    use sim_regs_macro::PortIndex;

    pub type Line = PortNumber<1, 4>;

    #[derive(PortIndex)]
    pub enum Event {
        Update,
        Trigger,
    }

    pub struct Demo {}

    struct Model {
        pub hclk: Polled<Clock>,
        #[sampled(clock = *self.hclk, edges = 2)]
        pub trg: Sampled<Level>,
        pub vin: Polled<u16>,
        #[sampled(clock = self.kernel_clock())]
        pub lines: Each<Line, Sampled<bool>>,
        pub samples: Sampled<Stream<u16>>,
        pub tx: Stream<u8>,
        level: State<u8>,
    }

    impl Model {
        pub fn irq(&self) -> Level {
            Level::from(*self.level > 2)
        }

        pub fn event(&self, e: Event) -> Level {
            Level::from(e == Event::Update && *self.cr.en)
        }

        pub fn wave(&self) -> impl Timeline<Value = Level> {
            Step::now(Level::Low).then_at(Instant::from_ps(5), Level::from(*self.level > 0))
        }

        fn kernel_clock(&self) -> Anchored<Clock> {
            *self.hclk
        }

        fn selected(&self, n: Line) -> bool {
            *self.cr.en && n.number() > 1
        }

        #[read(SR.FULL)]
        fn full(&self) -> bool {
            *self.level > 2 && *self.vin > 0
        }

        #[on(trg, when = change.is_rising())]
        fn trigger(&mut self, fx: &mut Effects, change: &Change<Level>) {
            let _ = (fx, change);
            *self.level += 1;
        }

        #[on(lines[n], when = self.selected(n))]
        fn line(&mut self, n: Line) {
            *self.level = u8::try_from(n.number()).unwrap_or(0);
        }

        #[on(lines)]
        fn any(&mut self, change: &Change<bool>) {
            let _ = change;
        }

        #[on(samples, when = *self.cr.en)]
        fn filtered(&mut self, items: &[u16]) {
            *self.level = u8::try_from(items.len()).unwrap_or(0);
            self.tx.push(*self.level);
        }
    }
}

fn main() {
    use sim_periph::PortIndex;
    let _ = demo::Demo::default();
    let all: Vec<_> = (0..demo::Event::COUNT).filter_map(demo::Event::from_index).collect();
    assert_eq!(all, [demo::Event::Update, demo::Event::Trigger]);
    assert_eq!((demo::Event::Trigger.name(), format!("{:?}", demo::Event::Update)), ("Trigger", "Update".to_owned()));
    assert!(demo::Event::Update < demo::Event::Trigger);
}
