//! The signal path of `#[model]` models (ports.md "Value outputs", "Stream outputs", "Sampled inputs"): a source with
//! two stream outputs and a value output wired to two sinks (fan-out), delivered by a minimal run loop the way the
//! machine does it with its slots' instances ([`sim_periph::instance_of`]): the source's action, its commit, which
//! lists each port whose value changed or whose stream grew in the instant, the hand-over of each listed port through
//! its wires into the sinks' inputs, and the sinks' samplings on the root clock, one picosecond later, with their
//! reactions. A value output delivers only its net change per instant; a stream output delivers every item, in
//! order. The loop allocates nothing once the buffers have their capacity.
#![expect(
    clippy::expect_used,
    reason = "test helpers outside #[test] fns; a failed expect is a test failure"
)]

use std::marker::PhantomData;

use serde::{Deserialize, Serialize};
use sim_periph::model::{
    Description, ModelDef, ModelOutput, ModelStream, ModelStreamOutput, OutputItem,
};
use sim_periph::regs::Access;
use sim_periph::{
    Env, Fire, Instance, Instant, Level, Mmio, Size, StandInHost, Stream, Warning, described,
    instance_of,
};

/// A frame of words: a stream item too big to copy around (a reaction takes the items by reference).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame([u32; 4]);

/// The register list of `Source`: a bus write to `DATA` is its stimulus.
macro_rules! source_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            DATA @ 0x0 reset 0x0 {
                V @ 0:32 rw;
            }
        } }
    };
}

/// A write pushes the low and the high half-word on `tx`, and with bit 31 set the frame `[value, 1, 2, 3]` on
/// `frame`; `line` follows bit 0 of the last write. `delay` exercises the zero-allocation path of triggers: every
/// write records its event 1 ps later, and its trigger warns.
#[sim_regs_macro::model(regs = source_regs)]
pub mod source {
    use super::Frame;
    use sim_periph::model::Effects;
    use sim_periph::{FieldWrite, Level, SimDuration, Stamp, State, Step, Stream};
    use sim_regs_macro::ModelWarning;

    /// The warning of the source.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, ModelWarning)]
    pub enum SourceWarning {
        /// The event of `delay`.
        Delay,
    }

    /// The source's description.
    pub struct Source {}

    struct Model {
        pub tx: Stream<u16>,
        pub frame: Stream<Frame>,
        bit0: State<bool>,
        delay: Stamp,
    }

    impl Model {
        /// Bit 0 of the last write.
        #[must_use]
        pub fn line(&self) -> Level {
            Level::from(*self.bit0)
        }

        #[on(Step::events(&self.delay))]
        #[expect(
            clippy::unused_self,
            reason = "a trigger is a method of the model; this one only warns"
        )]
        fn delayed(&mut self, fx: &mut Effects) {
            fx.warn(SourceWarning::Delay);
        }

        #[write(DATA.V)]
        fn data(&mut self, req: FieldWrite<SourceData, u32>) {
            let value = req.written();
            let [lo, hi] =
                [value & 0xFFFF, value >> 16].map(|h| u16::try_from(h).unwrap_or(u16::MAX));
            self.tx.push(lo);
            self.tx.push(hi);
            if value >> 31 == 1 {
                self.frame.push(Frame([value, 1, 2, 3]));
            }
            *self.bit0 = value & 1 == 1;
            self.delay.record_after(SimDuration::from_ps(1));
        }
    }

    /// The ports the wires take their values from: the generated entries.
    pub mod ports {
        use super::Model;
        use crate::Frame;
        use sim_periph::Level;
        use sim_periph::model::{ModelOutput, ModelStreamOutput};

        /// `line`, value output 0 (flat port 0).
        pub const LINE: ModelOutput<Model, Level> = Model::__output_line();
        /// `tx`, stream output 0 (flat port 1).
        pub const TX: ModelStreamOutput<Model, u16> = Model::__stream_tx();
        /// `frame`, stream output 1 (flat port 2).
        pub const FRAME: ModelStreamOutput<Model, Frame> = Model::__stream_frame();
    }
}

/// Adds what arrives on `rx` (and the first word of each `frame`) and echoes `rx` on `echo`; `level` follows the
/// `line` input, whose changes it counts.
#[sim_regs_macro::model]
pub mod sink {
    use super::Frame;
    use sim_periph::{Level, Sampled, State, Stream};

    /// The sink's description.
    pub struct Sink {}

    struct Model {
        pub rx: Sampled<Stream<u16>>,
        pub line: Sampled<Level>,
        pub frame: Sampled<Stream<Frame>>,
        pub echo: Stream<u16>,
        sum: State<u32>,
        changes: State<u32>,
    }

    impl Model {
        /// The sampled level of `line`.
        #[must_use]
        pub fn level(&self) -> Level {
            *self.line
        }

        #[on(rx)]
        fn received(&mut self, items: &[u16]) {
            for &item in items {
                *self.sum = self.sum.wrapping_add(u32::from(item));
                self.echo.push(item);
            }
        }

        #[on(line)]
        fn line_changed(&mut self) {
            *self.changes += 1;
        }

        #[on(frame)]
        fn framed(&mut self, items: &[Frame]) {
            for item in items {
                *self.sum = self.sum.wrapping_add(item.0[0]);
            }
        }
    }

    /// The delivery targets and the outputs of the ports: the generated entries.
    pub mod ports {
        use super::Model;
        use crate::Frame;
        use sim_periph::Level;
        use sim_periph::model::{ModelInput, ModelOutput, ModelStream, ModelStreamOutput};

        /// `rx`, a stream input.
        pub const RX: ModelStream<Model, u16> = Model::__input_rx();
        /// `line`, a value input.
        pub const LINE: ModelInput<Model, Level> = Model::__input_line();
        /// `frame`, a stream input.
        pub const FRAME: ModelStream<Model, Frame> = Model::__input_frame();
        /// `level`, value output 0 (flat port 0).
        pub const LEVEL: ModelOutput<Model, Level> = Model::__output_level();
        /// `echo`, stream output 0 (flat port 1).
        pub const ECHO: ModelStreamOutput<Model, u16> = Model::__stream_echo();
    }

    /// The cells the tests read.
    pub mod read {
        use super::Model;

        /// The sum of what arrived.
        #[must_use]
        pub fn sum(m: &Model) -> u32 {
            *m.sum
        }

        /// The count of the changes of `line`.
        #[must_use]
        pub fn changes(m: &Model) -> u32 {
            *m.changes
        }
    }
}

use sink::Sink;
use source::{Source, SourceWarning};

/// The handler environment of `host` at `ps`.
fn env(host: &mut StandInHost, ps: u64) -> Env<'_, StandInHost> {
    Env {
        now: Instant::from_ps(ps),
        host,
    }
}

/// A machine-owned slot of the model of description `D`: the instance, what the machine lends it, its warnings, and
/// (where `logging`) the ports it listed at its commits, shown with their values.
struct Slot<D: Description> {
    m: Box<dyn Instance<StandInHost>>,
    host: StandInHost,
    warnings: Vec<Warning>,
    logging: bool,
    shown: Vec<String>,
    listed: Vec<usize>,
    description: PhantomData<D>,
}

impl<D: Description + Default + Listed> Slot<D>
where
    D::Model: Send,
{
    /// A model after its first instant: started at 0, its first evaluations delivered.
    fn new(row: u32) -> Self {
        let row = sim_types::track::Row::try_from(row).expect("a row");
        let mut slot = Self {
            m: instance_of::<D::Model, StandInHost>(row, D::default().create()),
            host: StandInHost::default(),
            warnings: Vec::new(),
            logging: true,
            shown: Vec::new(),
            listed: Vec::with_capacity(4),
            description: PhantomData,
        };
        slot.m.start(&mut env(&mut slot.host, 0));
        slot.settle(0);
        slot.commit();
        slot
    }

    /// The owner's instant `ps`: every entry due fires, then the commit of the clocks (where the triggers are
    /// scheduled), until that commit moves no entry; then the warnings taken.
    fn settle(&mut self, ps: u64) {
        loop {
            while self.m.fire_timer(&mut env(&mut self.host, ps)) != Fire::Nothing {}
            if !self
                .m
                .commit_clocks(&mut |_, _| {}, &mut StandInHost::default())
                .moved
            {
                break;
            }
        }
        self.m.take_warnings(&mut self.warnings);
    }

    /// Every instant with an entry up to `ps`.
    fn run_to(&mut self, ps: u64) {
        while let Some((at, _)) = self.m.next_timer().filter(|(at, _)| at.as_ps() <= ps) {
            self.settle(at.as_ps());
        }
    }

    /// The commit of the instant: the ports listed as changed, in port order, then shown (where `logging`) and
    /// handed. The ports stay in `listed` for the wires until the next commit.
    fn commit(&mut self) {
        self.listed.clear();
        self.listed
            .extend(self.m.changes().iter().map(|s| s.port()));
        self.listed.sort_unstable();
        self.m.commit(&mut self.host);
        if self.logging {
            for &port in &self.listed {
                self.shown.push(D::show(&*self.m, port));
            }
        }
    }

    /// The end of the instant: the handed streams released.
    fn end(&mut self) {
        self.m.end_instant(&mut self.host);
    }

    fn model(&self) -> &D::Model {
        described::<D::Model, StandInHost>(&*self.m).expect("the slot's model")
    }

    fn value<V: OutputItem + Copy>(&self, port: ModelOutput<D::Model, V>) -> Option<V> {
        self.m.output_value(port).copied()
    }

    fn stream<T>(&self, port: ModelStreamOutput<D::Model, T>) -> &Stream<T> {
        self.m.stream_output(port)
    }
}

/// How the test shows a listed port of a model: its name and its value, a stream by the items it holds for the
/// instant (every item before the instant was released at the end of the last one).
trait Listed: Description {
    fn show(instance: &dyn Instance<StandInHost>, port: usize) -> String;
}

/// Flat ports: `line` (0), `tx` (1), `frame` (2).
impl Listed for Source {
    fn show(instance: &dyn Instance<StandInHost>, port: usize) -> String {
        use source::ports::{FRAME, LINE, TX};
        match port {
            0 => format!("line={:?}", instance.output_value(LINE).expect("evaluated")),
            1 => format!("tx={:?}", instance.stream_output(TX).since(0)),
            _ => format!("frame={:?}", instance.stream_output(FRAME).since(0)),
        }
    }
}

/// Flat ports: `level` (0), `echo` (1).
impl Listed for Sink {
    fn show(instance: &dyn Instance<StandInHost>, port: usize) -> String {
        use sink::ports::{ECHO, LEVEL};
        match port {
            0 => format!(
                "level={:?}",
                instance.output_value(LEVEL).expect("evaluated")
            ),
            _ => format!("echo={:?}", instance.stream_output(ECHO).since(0)),
        }
    }
}

/// One source wired to two sinks: `tx` to `rx` of both (fan-out), `line` to `line` of the first, `frame` to
/// `frame` of the second.
struct Machine {
    source: Slot<Source>,
    sinks: [Slot<Sink>; 2],
    /// The instant of the next writes, in ps.
    now: u64,
}

impl Machine {
    fn new() -> Self {
        Self {
            source: Slot::new(1),
            sinks: [Slot::new(2), Slot::new(3)],
            now: 0,
        }
    }

    /// A bus write to the source, then the delivery of its instant.
    fn write(&mut self, value: u32) {
        self.source_write(value);
        self.deliver();
    }

    /// A bus write to the source at `now` (no delivery yet: further actions may run in the same instant).
    fn source_write(&mut self, value: u32) {
        let table = <<Source as Description>::Model as ModelDef>::REGISTERS.expect("registers");
        let located = (table.locate)(0, Size::Word).expect("DATA is a register");
        let data: Access = located.expect("DATA is a register");
        let mmio = Mmio::new(0, Size::Word, Instant::from_ps(self.now));
        let source = &mut self.source;
        let written = source
            .m
            .write(data, mmio, value, &mut env(&mut source.host, self.now));
        assert_eq!(written, Ok(()));
    }

    /// The source's instant `now`: its commit, the hand-over of each listed port through its wires, the end of its
    /// instant; then the sinks' samplings 1 ps later, with their reactions, commits, and ends.
    fn deliver(&mut self) {
        use sink::ports::{FRAME as FRAME_IN, LINE as LINE_IN, RX};
        use source::ports::{FRAME, LINE, TX};
        let Self {
            source,
            sinks: [a, b],
            now,
        } = self;
        let at = Instant::from_ps(*now);
        source.settle(*now);
        source.commit();
        for &port in &source.listed {
            match port {
                0 => {
                    let level = source.value(LINE).expect("evaluated");
                    a.m.store_input(LINE_IN, (level, at), &mut a.host);
                }
                1 => {
                    let tx = source.stream(TX);
                    a.m.store_stream(RX, (tx, at), &mut a.host);
                    b.m.store_stream(RX, (tx, at), &mut b.host);
                }
                _ => {
                    let frame = source.stream(FRAME);
                    b.m.store_stream(FRAME_IN, (frame, at), &mut b.host);
                }
            }
        }
        source.end();
        for sink in [a, b] {
            sink.run_to(*now + 1);
            sink.commit();
            sink.end();
        }
    }

    /// Ends the instant: every entry before the next instant runs, the shown ports and the warnings go, and the
    /// next writes come 1 ns later.
    fn clear(&mut self) {
        let next = self.now + 1_000;
        self.source.run_to(next - 1);
        self.source.warnings.clear();
        self.source.shown.clear();
        for sink in &mut self.sinks {
            sink.run_to(next - 1);
            sink.shown.clear();
        }
        self.now = next;
    }

    /// Shows no listed port from here on: the steady state allocates nothing.
    fn quiet(&mut self) {
        self.source.logging = false;
        for sink in &mut self.sinks {
            sink.logging = false;
        }
    }
}

fn level(sink: &Slot<Sink>) -> Level {
    sink.value(sink::ports::LEVEL).expect("evaluated")
}

fn sum(sink: &Slot<Sink>) -> u32 {
    sink::read::sum(sink.model())
}

fn changes(sink: &Slot<Sink>) -> u32 {
    sink::read::changes(sink.model())
}

#[test]
fn values_are_delivered_port_by_port_with_fan_out() {
    let mut m = Machine::new();
    m.write(0x8002_0041);
    assert_eq!(
        m.source.shown,
        [
            "line=High",
            "tx=[65, 32770]",
            "frame=[Frame([2147614785, 1, 2, 3])]"
        ],
        "each port whose value changed or whose stream grew, once"
    );
    assert_eq!(m.source.stream(source::ports::TX).count(), 2);
    assert_eq!(sum(&m.sinks[0]), 0x41 + 0x8002);
    assert_eq!(sum(&m.sinks[1]), 0x41 + 0x8002 + 0x8002_0041);
    assert_eq!(
        (level(&m.sinks[0]), level(&m.sinks[1])),
        (Level::High, Level::Low)
    );
    assert_eq!(
        m.sinks[0].shown,
        ["level=High", "echo=[65, 32770]"],
        "the items in order; the value output once, with its net value"
    );
    assert_eq!(m.sinks[1].shown, ["echo=[65, 32770]"]);
}

#[test]
fn value_outputs_list_their_changes_and_keep_their_value_across_instants() {
    let mut m = Machine::new();
    m.write(1);
    m.clear();
    m.write(3);
    assert_eq!(m.source.shown, ["tx=[3, 0]"], "no change on line");
    m.clear();
    m.write(0);
    assert_eq!(m.source.shown[0], "line=Low");
    assert_eq!(level(&m.sinks[0]), Level::Low);
    assert_eq!(changes(&m.sinks[0]), 2, "high, low");
}

/// A machine whose `line` was delivered low.
fn line_delivered_low() -> Machine {
    let mut m = Machine::new();
    m.write(0);
    m.clear();
    m
}

#[test]
fn a_value_pulse_within_one_instant_delivers_nothing() {
    let mut m = line_delivered_low();
    m.source_write(1);
    m.source_write(0);
    m.deliver();
    assert_eq!(
        m.source.shown,
        ["tx=[1, 0, 0, 0]"],
        "only the stream: high then low on line is no net change"
    );
    assert_eq!(level(&m.sinks[0]), Level::Low);
    assert_eq!(changes(&m.sinks[0]), 0);
}

#[test]
fn a_value_output_delivers_its_final_value_once() {
    let mut m = line_delivered_low();
    for value in [1, 0, 1] {
        m.source_write(value);
    }
    m.deliver();
    let line: Vec<_> = (m.source.shown.iter())
        .filter(|s| s.starts_with("line="))
        .collect();
    assert_eq!(line, ["line=High"]);
    assert_eq!(level(&m.sinks[0]), Level::High);
    assert_eq!(changes(&m.sinks[0]), 1);
}

#[test]
fn stream_outputs_deliver_every_item_in_order() {
    let mut m = line_delivered_low();
    for value in [0x0002_0001, 0x0001_0001, 0x0003_0000] {
        m.source_write(value);
    }
    m.deliver();
    for sink in &m.sinks {
        let echoed: Vec<_> = (sink.shown.iter())
            .filter(|s| s.starts_with("echo="))
            .collect();
        assert_eq!(echoed, ["echo=[1, 2, 1, 1, 0, 3]"]);
    }
}

#[test]
fn a_stream_output_lists_its_items_until_the_end_of_the_instant_releases_them() {
    let mut sink = Slot::<Sink>::new(2);
    assert_eq!(
        sink.shown,
        [] as [String; 0],
        "the first evaluation was delivered"
    );
    let stream = Stream::after(0, 1);
    let rx: ModelStream<_, u16> = sink::ports::RX;
    sink.m
        .store_stream(rx, (&stream, Instant::from_ps(10)), &mut sink.host);
    sink.run_to(11);
    sink.commit();
    assert_eq!(sink.shown, ["echo=[1]"], "the echo");
    sink.end();
    sink.shown.clear();
    sink.commit();
    assert_eq!(sink.shown, [] as [String; 0], "released");
}

#[test]
fn the_steady_state_loop_does_not_allocate() {
    let mut m = Machine::new();
    m.quiet();
    let step = |m: &mut Machine, i: u32| {
        m.write(i.wrapping_mul(0x8001_0003));
        m.clear();
    };
    for i in 0..4 {
        step(&mut m, i);
    }
    let info = allocation_counter::measure(|| {
        for i in 0..1_000 {
            step(&mut m, i);
        }
    });
    assert_eq!(info.count_total, 0, "{info:?}");
    assert!(sum(&m.sinks[1]) != sum(&m.sinks[0]), "frames arrived");
    let counted = allocation_counter::measure(|| drop(std::hint::black_box(vec![0u8])));
    assert_eq!(counted.count_total, 1, "the counter is active");
}

#[test]
fn triggers_and_warnings_run_in_the_loop() {
    let mut m = Machine::new();
    m.write(1);
    assert_eq!(m.source.warnings, [], "the event is 1 ps later");
    // The commit of the clocks at the write's instant schedules the trigger (timelines.md "Triggers on timelines").
    m.source.run_to(m.now + 1);
    assert_eq!(m.source.warnings, [Warning::from(SourceWarning::Delay)]);
    m.clear();
    assert_eq!(m.source.warnings, []);
}
