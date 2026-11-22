//! A `#[model]` model's noted inputs, hidden until phase 5's handshake rebuild removes them.
//!
//! `#[noted]` on a polled input makes its field the input's noted store, and its `#[on_noted(x)]` reaction takes
//! the changes at the model's next entry, one call per note, in the order the lines were noted. Model code reads a
//! line's current value through `self.x.value(line)`.
//!
//! As in [`super`], the tests drive the model's instance and hand each wire's value to the port by hand.

/// The register list of `Taker`: `SR` (`TAKEN`, `LAST`, `HIGH`, `REQ`).
macro_rules! taker_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            SR @ 0x0 reset 0x0 { TAKEN @ 0:8 ro; LAST @ 8:8 ro; HIGH @ 16 ro; REQ @ 17 ro; }
        } }
    };
}

/// A taker: four noted lines with no wake, and a noted request woken at the next edge of its clock input.
#[sim_regs_macro::model(regs = taker_regs)]
pub mod taker {
    use sim_periph::model::Effects;
    use sim_periph::model::noted::{Note, NoteChange};
    use sim_periph::{Clock, Each, Level, Polled, PortNumber, State, Warning};

    /// A line of the taker.
    pub type Line = PortNumber<0, 3>;

    /// The taker's description.
    pub struct Taker {}

    struct Model {
        #[noted]
        pub irq: Each<Line, Polled<Level>>,
        #[noted]
        #[sampled(clock = *self.hclk)]
        pub req: Polled<bool>,
        pub hclk: Polled<Clock>,
        taken: State<u8>,
        last: State<u8>,
        requested: State<bool>,
    }

    impl Model {
        #[read(SR.TAKEN)]
        fn taken(&self) -> u8 {
            *self.taken
        }

        #[read(SR.LAST)]
        fn last(&self) -> u8 {
            *self.last
        }

        #[read(SR.HIGH)]
        fn high(&self) -> bool {
            self.irq.value(2) == Some(&Level::High)
        }

        #[read(SR.REQ)]
        fn requested(&self) -> bool {
            *self.requested
        }

        #[on_noted(irq)]
        fn line(&mut self, note: Note<Level>) {
            let high = note.change == NoteChange::Level(Level::High);
            *self.taken += 1;
            *self.last = u8::try_from(note.line).unwrap_or(0) * 10 + u8::from(high);
        }

        #[on_noted(req)]
        fn request(&mut self, fx: &mut Effects, note: Note<bool>) {
            *self.requested = note.change == NoteChange::Level(true);
            fx.warn(Warning::Model {
                model: "Taker",
                name: "Request",
            });
        }
    }

    /// The delivery targets of the ports: the generated entries.
    pub mod ports {
        use super::Model;
        use sim_periph::model::ModelInput;
        use sim_periph::{Anchored, Clock, Level};

        /// Line `line` of `irq`, input 0.
        #[must_use]
        pub const fn irq(line: usize) -> ModelInput<Model, Level> {
            Model::__input_irq(line)
        }

        /// `req`, input 1.
        pub const REQ: ModelInput<Model, bool> = Model::__input_req();

        /// `hclk`, input 2: the wake clock of `req`.
        pub const HCLK: ModelInput<Model, Anchored<Clock>> = Model::__input_hclk();
    }
}

use sim_periph::model::{Description, InputKind, InputValue, ModelDef, ModelInput};
use sim_periph::{Env, Fire, Instance, Instant, Level, Mmio, Size, StandInHost};
use taker::Taker;
use taker::ports::{REQ, irq};
type Model = <Taker as sim_periph::model::Description>::Model;

/// The taker's instance, started at 0, with its host.
struct Testbed {
    m: Box<dyn Instance<StandInHost>>,
    host: StandInHost,
}

impl Testbed {
    fn new() -> Self {
        let row = sim_types::track::Row::try_from(1).expect("a row");
        let mut testbed = Self {
            m: sim_periph::instance_of::<Model, StandInHost>(row, Taker::default().create()),
            host: StandInHost::default(),
        };
        testbed.m.move_to(std::num::NonZeroU32::MIN, 1);
        testbed.m.start(&mut Env {
            now: Instant::ZERO,
            host: &mut testbed.host,
        });
        testbed
    }

    /// The wire of `port` changes to `value` at `ps`.
    fn store<V: InputValue>(&mut self, port: ModelInput<Model, V>, value: V, ps: u64) {
        let at = Instant::from_ps(ps);
        self.m.store_input(port, (value, at), &mut self.host);
    }

    /// The model's next entry at `ps`.
    fn entry(&mut self, ps: u64) -> Fire {
        self.m.fire_timer(&mut Env {
            now: Instant::from_ps(ps),
            host: &mut self.host,
        })
    }

    /// `SR` at `ps`: the notes taken, the last line with its level, line 2's level, and the request.
    fn status(&mut self, ps: u64) -> (u32, u32, u32, u32) {
        let table = <Model as ModelDef>::REGISTERS.expect("registers");
        let located = (table.locate)(0, Size::Word).expect("a register");
        let access = located.expect("a register");
        let mmio = Mmio::new(0, Size::Word, Instant::from_ps(ps));
        let env = &mut Env {
            now: Instant::from_ps(ps),
            host: &mut self.host,
        };
        let sr = self.m.read(access, mmio, env).value.expect("a register");
        (sr & 0xFF, (sr >> 8) & 0xFF, (sr >> 16) & 1, (sr >> 17) & 1)
    }
}

#[test]
fn a_noted_input_lists_its_store_its_wake_and_its_drain() {
    let table = <Model as ModelDef>::PORTS;
    let kinds: Vec<(&str, usize, Option<bool>)> = (table.inputs.iter())
        .map(|i| {
            let wake = match i.kind {
                InputKind::Noted { wake, .. } => Some(wake.is_some()),
                _ => None,
            };
            (i.name, i.count, wake)
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ("irq", 4, Some(false)),
            ("req", 1, Some(true)),
            ("hclk", 1, None)
        ],
        "two noted inputs, `req` woken by its clock"
    );
    assert!(
        table.reactions.is_empty(),
        "a noted reaction is no `#[on]` one"
    );
}

#[test]
fn the_next_entry_takes_each_note_with_one_call_in_the_order_the_lines_were_noted() {
    let mut testbed = Testbed::new();
    testbed.store(irq(1), Level::High, 10);
    testbed.store(irq(3), Level::High, 15);
    testbed.store(irq(1), Level::Low, 20);
    testbed.store(irq(2), Level::High, 25);
    assert_eq!(testbed.entry(30), Fire::Framework, "the noted reaction ran");
    assert_eq!(
        testbed.status(30),
        (4, 21, 1, 0),
        "four calls: line 1 rise and fall, line 3, then line 2 last; line 2 reads high"
    );
    assert_eq!(testbed.entry(40), Fire::Nothing, "nothing left");
}

#[test]
fn a_noted_reaction_takes_its_note_with_the_effects() {
    let mut testbed = Testbed::new();
    testbed.store(REQ, true, 10);
    assert_eq!(testbed.entry(30), Fire::Framework);
    assert_eq!(testbed.status(30).3, 1, "the request was taken");
    let mut warnings = Vec::new();
    testbed.m.take_warnings(&mut warnings);
    assert_eq!(
        warnings,
        [sim_periph::Warning::Model {
            model: "Taker",
            name: "Request"
        }],
        "the warning the reaction gave through its effects"
    );
}

/// The register list of `Wide`: `SR` (`LINES`, the lines its store holds; `LAST`, the line it took last).
macro_rules! wide_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            SR @ 0x0 reset 0x0 { LINES @ 0:20 ro; }
            LAST @ 0x4 reset 0x0 { LINE @ 0:20 ro; }
        } }
    };
}

/// A noted group of 70 000 lines: more than a `u16` counts.
#[sim_regs_macro::model(regs = wide_regs)]
pub mod wide {
    use sim_periph::model::noted::Note;
    use sim_periph::{Each, Level, Polled, PortNumber, State};

    /// A line of the group.
    pub type Line = PortNumber<0, 69_999>;

    /// The description.
    pub struct Wide {}

    struct Model {
        #[noted]
        pub irq: Each<Line, Polled<Level>>,
        last: State<u32>,
    }

    impl Model {
        #[read(SR.LINES)]
        fn lines(&self) -> u32 {
            (0..70_000)
                .map(|n| u32::from(self.irq.value(n).is_some()))
                .sum()
        }

        #[read(LAST.LINE)]
        fn last(&self) -> u32 {
            *self.last
        }

        #[on_noted(irq)]
        fn line(&mut self, note: Note<Level>) {
            *self.last = u32::try_from(note.line).unwrap_or(0);
        }
    }

    /// The delivery targets of the ports: the generated entries.
    pub mod ports {
        use super::Model;
        use sim_periph::Level;
        use sim_periph::model::ModelInput;

        /// Line `line` of `irq`.
        #[must_use]
        pub const fn irq(line: usize) -> ModelInput<Model, Level> {
            Model::__input_irq(line)
        }
    }
}

/// A noted group counts its lines as `usize` from its `PortIndex` to its store, through `#[model]`: a group of
/// 70 000 lines holds every line, and a note of its last line, 69 999, reaches the noted reaction.
#[test]
fn a_noted_group_of_more_lines_than_a_u16_counts_holds_every_line() {
    type Wide = <wide::Wide as Description>::Model;
    let table = <Wide as ModelDef>::PORTS;
    assert_eq!(table.inputs[0].count, 70_000);
    let row = sim_types::track::Row::try_from(1).expect("a row");
    let mut host = StandInHost::default();
    let mut m = sim_periph::instance_of::<Wide, StandInHost>(row, wide::Wide::default().create());
    m.move_to(std::num::NonZeroU32::MIN, 1);
    m.start(&mut Env {
        now: Instant::ZERO,
        host: &mut host,
    });
    let at = Instant::from_ps(10);
    m.store_input(wide::ports::irq(69_999), (Level::High, at), &mut host);
    let now = Instant::from_ps(30);
    let _ = m.fire_timer(&mut Env {
        now,
        host: &mut host,
    });
    let table = <Wide as ModelDef>::REGISTERS.expect("registers");
    let mut read = |offset: u32| {
        let access = (table.locate)(offset, Size::Word)
            .expect("a register")
            .expect("a register");
        let mmio = Mmio::new(offset, Size::Word, now);
        let env = &mut Env {
            now,
            host: &mut host,
        };
        m.read(access, mmio, env).value.expect("a register")
    };
    assert_eq!(read(0), 70_000, "every line of the group");
    assert_eq!(read(4), 69_999, "the note of line 69 999 taken");
}
