//! The generated port handles wire with `.to`: a value output to an input of its value type, fan-out, a numbered
//! port by its number, a named port by its variant, and a timeline output by its value type; a polled clock group's
//! handle carries the typed end of its element.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    use sim_periph::time::Timeline;
    use sim_periph::{Clock, Each, Level, Polled, PortNumber, Sampled, State, Step};
    use sim_regs_macro::PortIndex;

    pub type Line = PortNumber<1, 4>;

    #[derive(PortIndex)]
    pub enum Event {
        Update,
        Trigger,
    }

    pub struct Demo {}

    struct Model {
        pub trg: Sampled<Level>,
        pub lines: Each<Line, Sampled<Level>>,
        pub vin: Polled<u16>,
        pub clocks: Each<Line, Polled<Clock>>,
        level: State<u8>,
    }

    impl Model {
        pub fn irq(&self) -> Level {
            Level::from(*self.level > 2)
        }

        pub fn event(&self, e: Event) -> Level {
            Level::from(e == Event::Update && *self.cr.en)
        }

        pub fn count(&self) -> u16 {
            u16::from(*self.level)
        }

        pub fn wave(&self) -> impl Timeline<Value = Level> {
            Step::now(*self.trg)
        }

        #[read(SR.FULL)]
        fn full(&self) -> bool {
            *self.level > 2 && *self.vin > 0
        }
    }
}

fn main() {
    use sim_periph::Level;

    let (a, b) = (demo::Demo::default(), demo::Demo::default());
    a.irq().to(b.trg());
    a.irq().to(b.lines(4));
    a.event(demo::Event::Trigger).to(b.lines(1));
    a.count().to(b.vin());
    a.wave().to(a.trg());
    let _: sim_periph::InputHandle<demo::Demo, Level> = b.lines(9);
    let _: sim_periph::InputHandle<demo::Demo, sim_periph::Clock> = b.clocks(2);
}
