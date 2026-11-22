//! Pin nets (machine-description.md "Pin nets", ports.md "The pin pair", "Sampled inputs").
//!
//! `to` forms nets as connected components, a net resolves all its drives at once in the commit phase of the drive
//! change and delivers a changed level only, its sampled readers taking it 1 ps later; pulls apply in the start
//! instant, a contention is a resolution like any other, a ring oscillator through a polled pin is a derivation cycle,
//! and a model reset leaves the net alone. A level the net hands its reader is a timer entry of the reader, and the
//! drive is a commit of its driver that runs no handler of it (profiling.md "Models, timers, and reconcile"). The
//! build checks two explicit nets joined, an observer that a pin's wire and a value wire both drive, and a host pin
//! joined to a pin of an outside part.
//!
//! Host pins and taps (machine-description.md "Taps"): a host pin drives its net from the absolute time of
//! `pin_set_at` on (inputs of one time in call order), a run split or a replay of `host_inputs` gives the same
//! edges, a past time is an error, taps see level and drive changes on nets only.
//!
//! A model reacts to a change of its pin's level only, so the changes of a wire's whole resolution (a contention,
//! a release that keeps the level) are a pin tap's record; a reader logs the resolution it finds at each of
//! its reactions.

use serde::{Deserialize, Serialize};
use sim_iface::{DigitalLevel, Drive, Resolved};
use sim_machine::{
    BuildError, HostInput, HostPin, Machine, Memory, PinChange, PinError, PinNet, PinObserver,
    PinRecorder, PinTapId,
};
use sim_periph::{Instant, Level, Resolve, SimDuration};

pub mod input_log;
mod stop;

use crate::desc::{Held, TestBoard};
use crate::profile_models::calls_of;
use crate::support::{FLASH, load_spin};

/// The instants of the stimuli (ps).
const T1: u64 = 5_000_000;
const T2: u64 = 7_000_000;
const T3: u64 = 9_000_000;

/// Pushes an item into `go` at each of its instants.
#[sim_regs_macro::model]
pub mod stim {
    use sim_periph::time::{Step, Timeline, TimelineExt};
    use sim_periph::{Instant, State, Stream};

    /// The stimulus's description.
    pub struct Stim {
        /// Its instants (ps), ascending.
        at: Vec<u64>,
    }

    struct Model {
        /// The instants passed so far.
        done: State<usize>,
        pub go: Stream<()>,
    }

    impl Model {
        /// True from its next instant on; never once all passed.
        fn next_due(&self) -> impl Timeline<Value = bool> {
            match self.at.get(*self.done) {
                Some(&at) => Step::now(false).then_at(Instant::from_ps(at), true).left(),
                None => Step::now(false).right(),
            }
        }

        #[on(self.next_due())]
        fn tick(&mut self) {
            self.go.push(());
            *self.done += 1;
        }
    }
}

/// Drives its steps one after the other on its pin `drive`, a step per item on `go`; an item on `rst` resets it
/// (back to the first step).
#[sim_regs_macro::model]
pub mod pad {
    use sim_iface::Drive;
    use sim_periph::{Level, Pin, Polled, Sampled, State, Stream};

    /// The pad's description.
    pub struct Pad {
        /// Its drives, the first one from the start.
        steps: Vec<Drive>,
    }

    struct Model {
        step: State<usize>,
        pub drive: Pin<Polled<Level>>,
        pub go: Sampled<Stream<()>>,
        pub rst: Sampled<Stream<()>>,
    }

    impl Model {
        /// The drive of the current step.
        #[must_use]
        pub fn drive(&self) -> Drive {
            self.steps[*self.step]
        }

        #[on(go)]
        fn go(&mut self) {
            *self.step = (*self.step + 1).min(self.steps.len() - 1);
        }

        #[on(rst)]
        fn rst(&mut self) {
            self.reset();
        }
    }
}

/// Reads its pin `level`, which it never drives, and logs the wire's resolution at each reaction to a change of the
/// level: (instant in ps, resolution).
#[sim_regs_macro::model]
pub mod led {
    use sim_iface::{Drive, Resolved};
    use sim_periph::time::Stamp;
    use sim_periph::{Level, Pin, Sampled, State};

    /// The led's description.
    pub struct Led {}

    struct Model {
        pub level: Pin<Sampled<Level>>,
        log: State<Vec<(u64, Resolved)>>,
        /// The instant of the last change.
        at: Stamp,
    }

    impl Model {
        /// Released.
        #[must_use]
        pub fn level(&self) -> Drive {
            Drive::Released
        }

        #[on(level)]
        fn changed(&mut self) {
            self.at.record();
            let seen = (self.at.expect("recorded").as_ps(), self.level.resolved());
            self.log.push(seen);
        }
    }

    impl Model {
        /// Its log: (instant in ps, resolution).
        pub(crate) fn log(&self) -> &[(u64, Resolved)] {
            &self.log
        }

        /// The wire's resolution.
        pub(crate) fn resolved(&self) -> Resolved {
            self.level.resolved()
        }
    }
}

/// Drives the inverse of the level of its pin `level`.
#[sim_regs_macro::model]
pub mod inverter {
    use sim_iface::Drive;
    use sim_periph::{Level, Pin, Polled};

    /// The inverter's description.
    pub struct Inverter {}

    struct Model {
        pub level: Pin<Polled<Level>>,
    }

    impl Model {
        /// The inverse of its level.
        #[must_use]
        pub fn level(&self) -> Drive {
            Drive::from(!self.level.is_high())
        }
    }
}

/// Observes a level on its plain input `level` (ports.md "The pin pair": an observer of a pin's wire) and hands it on
/// as its output `copy`, for a wire.
#[sim_regs_macro::model]
pub mod observer {
    use sim_periph::{Level, Sampled};

    /// The observer's description.
    pub struct Observer {}

    struct Model {
        pub level: Sampled<Level>,
    }

    impl Model {
        /// The level it observes.
        #[must_use]
        pub fn copy(&self) -> Level {
            *self.level
        }
    }
}

use inverter::Inverter;
use led::Led;
use observer::Observer;
use pad::Pad;
use stim::Stim;

fn clean(level: Level) -> Resolved {
    Resolved::new(DigitalLevel::Clean(level))
}

fn pad(d: &mut TestBoard, name: &str, steps: &[Drive]) -> Held<Pad> {
    d.part(name, Pad::builder().steps(steps.to_vec()).build())
}

fn led(d: &mut TestBoard, name: &str) -> Held<Led> {
    d.part(name, Led::default())
}

/// When a reader of a pad's net reacts to a step the stimulus pushes at `t` (ports.md "Sampled inputs": a sampled
/// input takes a change 1 ps later): the pad samples `go` at [`resolved`]`(t)` and steps, its net resolves the new
/// drive in that instant, and the reader samples the level 1 ps after that.
const fn stepped(t: u64) -> u64 {
    resolved(t) + 1
}

/// When a pad's net resolves the drive of a step the stimulus pushes at `t`: the pad samples `go` 1 ps after `t`.
const fn resolved(t: u64) -> u64 {
    t + 1
}

/// When a reader of a host pin's net reacts to a drive set for `t`: the net resolves it at `t`, and the reader
/// samples it 1 ps later.
pub(crate) const fn hosted(t: u64) -> u64 {
    t + 1
}

/// A stimulus `name` whose `go` steps each of `pads`.
fn stim(d: &mut TestBoard, name: &str, at: &[u64], pads: &[&Held<Pad>]) {
    let stim = d.part(name, Stim::builder().at(at.to_vec()).build());
    for pad in pads {
        stim.go().to(pad.go());
    }
}

/// A clocked core with flash; the test adds its parts.
fn desc() -> TestBoard {
    let (mut d, _) = TestBoard::clocked(1_000_000);
    d.memory("flash", FLASH, 0x1000, Memory::flash);
    d
}

/// A run of [`run`].
struct Ran {
    m: Machine,
    /// The tap on the wire of the pin.
    tap: PinTapId,
    /// The wire's resolution at the start, which a reader takes with no reaction (a join of a `#[model]` input).
    start: Resolved,
}

/// The machine of `d`, its core running `b .` from flash and a tap recording the wire of `pin`, run past [`T3`].
fn run(d: TestBoard, pin: &str) -> Ran {
    let mut m = d.build().unwrap();
    load_spin(&mut m);
    let start = m.pin_level::<Drive>(pin).unwrap();
    let tap = m.add_pin_tap(pin, PinRecorder::<Drive>::new()).unwrap();
    m.run_for(SimDuration::from_ps(T3 + 1_000_000)).unwrap();
    Ran { m, tap, start }
}

/// What `led` logged: (instant in ps, the resolution at its reaction).
fn log(m: &Machine, led: &Held<Led>) -> Vec<(u64, Resolved)> {
    m.model(led.handle(m)).log().to_vec()
}

/// The changes of the wire's resolution that `tap` recorded: (instant in ps, resolution).
fn edges(m: &Machine, tap: PinTapId) -> Vec<(u64, Resolved)> {
    let recorder: &PinRecorder<Drive> = m.pin_tap(tap).unwrap();
    (recorder.edges().iter())
        .map(|&(t, level)| (t.as_ps(), level))
        .collect()
}

#[test]
fn ports_wired_to_each_other_get_the_level_resolved_in_the_instant_of_the_drive_change() {
    let mut d = desc();
    let pad = pad(&mut d, "pad", &[Drive::Released, Drive::from(true)]);
    let led = led(&mut d, "led");
    pad.drive().to(led.level());
    stim(&mut d, "stim", &[T1], &[&pad]);
    let r = run(d, "led.level");
    // Floating at the start (the level of a net nobody drove: no delivery), High from the change on.
    let floating = Resolved::new(DigitalLevel::Floating { last: Level::Low });
    assert_eq!(r.start, floating);
    assert_eq!(edges(&r.m, r.tap), [(resolved(T1), clean(Level::High))]);
    assert_eq!(log(&r.m, &led), [(stepped(T1), clean(Level::High))]);
    assert_eq!(r.m.model(led.handle(&r.m)).resolved(), clean(Level::High));
}

/// profiling.md "Models, timers, and reconcile": a level a pin's wire hands its reader is a timer entry of the
/// reader's model, 1 ps after the drive's change, and the drive is a commit of the driving pin, counted once; the
/// drive itself runs no handler of the pad: its one timer entry is its sampling of `go`.
#[test]
fn a_pins_level_is_a_timer_entry_of_its_reader_and_its_drive_a_commit_of_its_driver() {
    let mut d = desc();
    let pad = pad(&mut d, "pad", &[Drive::Released, Drive::from(true)]);
    let led = led(&mut d, "led");
    pad.drive().to(led.level());
    stim(&mut d, "stim", &[T1], &[&pad]);
    d.profiler(sim_machine::Recorder::full());
    let mut m = d.build().unwrap();
    load_spin(&mut m);
    m.run_for(SimDuration::from_ps(2 * T1)).unwrap();
    assert_eq!(log(&m, &led), [(stepped(T1), clean(Level::High))]);
    let calls =
        |m: &mut Machine, frames: &[&str]| calls_of(m, &[&["guest:(time)"], frames].concat());
    assert_eq!(
        calls(&mut m, &["timers", "model:led::timer"]),
        1,
        "the reader's sampling"
    );
    assert_eq!(
        calls(&mut m, &["settle", "commit pad.drive"]),
        1,
        "the drive's commit"
    );
    assert_eq!(
        calls(&mut m, &["timers", "model:pad::timer"]),
        1,
        "its sampling of `go`: a drive runs no handler"
    );
}

#[test]
fn ports_joined_through_ports_and_a_named_net_form_one_net_with_its_pull() {
    let mut d = desc();
    let pad = pad(&mut d, "pad", &[Drive::Released, Drive::from(false)]);
    let near = led(&mut d, "near");
    let far = led(&mut d, "far");
    let sda = PinNet::new("sda");
    sda.pull(Drive::Weak(Level::High));
    near.level().to(&sda);
    pad.drive().to(near.level());
    far.level().to(pad.drive());
    stim(&mut d, "stim", &[T1], &[&pad]);
    let r = run(d, "sda");
    // The pull-up applies in the start instant; the push-pull low overrides it.
    assert_eq!(r.start, clean(Level::High));
    assert_eq!(edges(&r.m, r.tap), [(resolved(T1), clean(Level::Low))]);
    let expected = [(stepped(T1), clean(Level::Low))];
    assert_eq!(log(&r.m, &near), expected);
    assert_eq!(log(&r.m, &far), expected);
}

#[test]
fn two_drivers_changing_in_one_commit_phase_give_one_resolution_and_no_glitch() {
    let mut d = desc();
    let a = pad(&mut d, "a", &[Drive::from(true), Drive::Released]);
    let b = pad(&mut d, "b", &[Drive::Released, Drive::from(true)]);
    let led = led(&mut d, "led");
    a.drive().to(led.level());
    b.drive().to(led.level());
    stim(&mut d, "stim", &[T1], &[&a, &b]);
    let mut r = run(d, "led.level");
    // A hands over to B in one commit phase: the level stays High, so it is not delivered again (no Floating
    // or Contention in between) and nothing warns.
    assert_eq!(r.start, clean(Level::High));
    assert_eq!(edges(&r.m, r.tap), []);
    assert_eq!(log(&r.m, &led), []);
    assert_eq!(r.m.take_warnings().kept, []);
}

#[test]
fn a_contention_is_a_level_the_readers_get_and_the_net_warns_nothing() {
    let mut d = desc();
    let weak = pad(&mut d, "weak", &[Drive::Weak(Level::Low)]);
    let high = pad(&mut d, "high", &[Drive::from(true)]);
    let lows = [Drive::Released, Drive::from(false), Drive::Released];
    let low = pad(&mut d, "low", &lows);
    let led = led(&mut d, "led");
    let short = [
        Drive::Released,
        Drive::from(false),
        Drive::Strong(Level::Low),
        Drive::Released,
    ];
    let again = pad(&mut d, "again", &short);
    for pad in [&high, &low, &again] {
        pad.drive().to(weak.drive());
    }
    led.level().to(weak.drive());
    stim(&mut d, "stim", &[T1, T2, T3], &[&low, &again]);
    let mut r = run(d, "led.level");
    let contention = Resolved::new(DigitalLevel::Contention { last: Level::High });
    // T1: `low` and `again` short `high` out; T2: `low` releases, `again` keeps shorting (it steps to an equal
    // drive): no change; T3: `again` releases, the net is clean again.
    let expected = [
        (resolved(T1), contention),
        (resolved(T3), clean(Level::High)),
    ];
    assert_eq!(r.start, clean(Level::High));
    assert_eq!(edges(&r.m, r.tap), expected);
    // A contention keeps the level its readers read (its last clean one): no reaction.
    assert_eq!(log(&r.m, &led), []);
    // The net only resolves and delivers: the tap records the contention (pin.md "Resolution"), and the net warns
    // nothing.
    assert_eq!(r.m.take_warnings().kept, []);
}

#[test]
fn a_ring_oscillator_through_a_polled_pin_is_a_derivation_cycle() {
    let mut d = desc();
    let inv = d.part("inv", Inverter::default());
    inv.level().to(&PinNet::new("ring"));
    // The polled pin's drive reads its own level; the drive is a node of the cycle check.
    let slots = vec!["inv".to_owned()];
    assert_eq!(
        d.build().unwrap_err(),
        BuildError::DerivationCycle { slots }
    );
}

#[test]
fn a_reset_of_a_party_leaves_the_net_state_alone() {
    let mut d = desc();
    let pad = pad(&mut d, "pad", &[Drive::Released, Drive::from(true)]);
    let led = led(&mut d, "led");
    pad.drive().to(led.level());
    stim(&mut d, "go", &[T1], &[&pad]);
    let rst = d.part("rst", Stim::builder().at(vec![T2]).build());
    rst.go().to(pad.rst());
    let r = run(d, "led.level");
    // The reset releases the pin: the net floats at the last clean level it kept (High), not at a reset value; the
    // level its reader reads stays High: no reaction.
    let floating = Resolved::new(DigitalLevel::Floating { last: Level::High });
    let expected = [(resolved(T1), clean(Level::High)), (resolved(T2), floating)];
    assert_eq!(edges(&r.m, r.tap), expected);
    assert_eq!(log(&r.m, &led), [(stepped(T1), clean(Level::High))]);
    assert_eq!(r.m.model(led.handle(&r.m)).resolved(), floating);
}

#[test]
fn a_port_in_two_named_nets_is_a_build_error() {
    let mut d = desc();
    let led = led(&mut d, "led");
    let (n1, n2) = (PinNet::new("n1"), PinNet::new("n2"));
    led.level().to(&n1);
    led.level().to(&n2);
    let error = d.build().unwrap_err();
    assert_eq!(error, BuildError::PinTwoNets("n1".into(), "n2".into()));
    assert_eq!(
        error.to_string(),
        "the pin nets n1 and n2 are joined into one"
    );
}

#[test]
fn wiring_ports_of_two_named_nets_together_is_a_build_error() {
    let mut d = desc();
    let a = led(&mut d, "a");
    let b = led(&mut d, "b");
    a.level().to(&PinNet::new("scl"));
    b.level().to(&PinNet::new("sda"));
    a.level().to(b.level());
    let error = d.build().unwrap_err();
    assert_eq!(error, BuildError::PinTwoNets("scl".into(), "sda".into()));
}

/// ports.md "Wiring": an observer of a pin's wire takes the net's level; a value output wired to it as well is a
/// second driver, in either order of the parts, while the pins of one net share one wire.
#[test]
fn a_level_input_a_pins_wire_and_a_value_wire_drive_is_a_build_error() {
    let multiple = BuildError::MultipleDrivers {
        part: "seen".into(),
        port: "level",
        index: 0,
    };
    for source_first in [true, false] {
        let mut d = desc();
        let source = source_first.then(|| d.part("source", Observer::default()));
        let led = led(&mut d, "led");
        let seen = d.part("seen", Observer::default());
        let source = source.unwrap_or_else(|| d.part("source", Observer::default()));
        led.level().to(seen.level());
        source.copy().to(seen.level());
        assert_eq!(
            d.build().unwrap_err(),
            multiple,
            "source first: {source_first}"
        );
    }
    let mut d = desc();
    let (a, b) = (led(&mut d, "a"), led(&mut d, "b"));
    let seen = d.part("seen", Observer::default());
    a.level().to(b.level());
    a.level().to(seen.level());
    b.level().to(seen.level());
    assert!(d.build().is_ok(), "two pins of one net observed");
}

/// machine-description.md "Build": everything connected is part of the description, so a host pin joined to a pin
/// of a part no composite holds is unreachable, seen from the host pin.
#[test]
fn a_host_pin_joined_to_a_pin_of_a_part_outside_the_description_is_a_build_error() {
    let mut d = desc();
    let host = HostPin::<Drive>::new();
    let outside = Led::default();
    outside.level().to(&host);
    d.add("host", host);
    assert_eq!(
        d.build().unwrap_err(),
        BuildError::Unreachable {
            from: "host".into(),
            part: std::any::type_name::<Led>(),
        }
    );
}

#[test]
fn pin_nets_and_host_pins_show_what_they_are() {
    let net = PinNet::new("sda");
    net.pull(Drive::Weak(Level::High));
    assert_eq!(
        format!("{net:?}"),
        "PinNet { name: \"sda\", pulls: [Weak(High)] }"
    );
    let text = format!("{:?}", HostPin::<Drive>::default());
    assert!(
        text.starts_with("HostPin { kind: \"") && text.ends_with("Drive>\", .. }"),
        "{text}"
    );
}

// ------------------------------------------------------------------------------------------------ host pins,
// taps (machine-description.md "Taps")

/// A second resolving kind: a wired OR.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Bit(bool);

impl Resolve for Bit {
    type Level = Self;

    fn resolve(drives: &[Self], _: &Self) -> Self {
        Self(drives.iter().any(|b| b.0))
    }
}

/// Counts the changes its net hands it and the edges among them.
#[derive(Debug, Default)]
struct Changes {
    count: usize,
    edges: usize,
    drives: Vec<Vec<Drive>>,
}

impl PinObserver<Drive> for Changes {
    fn change(&mut self, change: &PinChange<'_, Drive>) {
        self.count += 1;
        self.edges += usize::from(change.edge);
        self.drives.push(change.drives.to_vec());
    }
}

/// A clocked core with flash, a host pin `button` joined to the level input of `led` through the net `btn`
/// with a pull-up; the machine, its core running `b .`. The pull-up applies in the start instant, where `led` takes
/// it with no reaction (a join of a `#[model]` input): its log starts empty.
fn button() -> (Machine, Held<Led>) {
    let mut d = desc();
    let led = led(&mut d, "led");
    let host = HostPin::new();
    let btn = PinNet::new("btn");
    btn.pull(Drive::Weak(Level::High));
    host.join(&btn);
    led.level().to(&host);
    d.add("button", host);
    let mut m = d.build().unwrap();
    load_spin(&mut m);
    assert_eq!(m.model(led.handle(&m)).resolved(), clean(Level::High));
    (m, led)
}

fn at(ps: u64) -> Instant {
    Instant::from_ps(ps)
}

/// Presses the button at T1 and releases it at T3.
fn press(m: &mut Machine) {
    m.pin_set_at("button", at(T1), Drive::from(false)).unwrap();
    m.pin_set_at("button", at(T3), Drive::Released).unwrap();
}

fn to_end(m: &mut Machine) {
    let rest = T3 + 1_000_000 - m.now().as_ps();
    m.run_for(SimDuration::from_ps(rest)).unwrap();
}

#[test]
fn a_host_pin_drives_its_net_from_the_set_time_on() {
    let (mut m, led) = button();
    let tap = m
        .add_pin_tap("led.level", PinRecorder::<Drive>::new())
        .unwrap();
    press(&mut m);
    to_end(&mut m);
    // The net resolves at the set times; its reader reacts one instant later.
    let edges = [(T1, clean(Level::Low)), (T3, clean(Level::High))];
    let read = edges.map(|(t, level)| (hosted(t), level));
    assert_eq!(log(&m, &led), read);
    let recorder: &PinRecorder<Drive> = m.pin_tap(tap).unwrap();
    let seen: Vec<(u64, Resolved)> = (recorder.edges().iter())
        .map(|&(t, level)| (t.as_ps(), level))
        .collect();
    assert_eq!(seen, edges);
    assert_eq!(m.pin_level::<Drive>("button"), Ok(clean(Level::High)));
    assert!(format!("{recorder:?}").starts_with("PinRecorder { edges: [("));
}

#[test]
fn the_pin_nets_and_their_pending_host_inputs_are_snapshot_state() {
    let (mut m, led) = button();
    press(&mut m);
    m.run_for(SimDuration::from_ps(T1.midpoint(T3))).unwrap();
    let snapshot = m.snapshot().unwrap();
    to_end(&mut m);
    let expected = (log(&m, &led), m.pin_level::<Drive>("button"));
    m.restore(&snapshot).unwrap();
    assert_eq!(
        m.pin_level::<Drive>("button"),
        Ok(clean(Level::Low)),
        "pressed, the release pending again"
    );
    to_end(&mut m);
    assert_eq!((log(&m, &led), m.pin_level::<Drive>("button")), expected);
}

#[test]
fn inputs_of_one_time_take_effect_in_call_order_whenever_they_were_set() {
    let (mut m, led) = button();
    m.pin_set_at("button", at(T2), Drive::from(true)).unwrap();
    m.pin_set_at("button", at(T1), Drive::from(false)).unwrap();
    m.pin_set_at("button", at(T1), Drive::from(true)).unwrap();
    m.pin_set_at("button", at(T2), Drive::from(false)).unwrap();
    to_end(&mut m);
    // T1: low, then high (the last call of the time wins); T2: high, then low.
    let expected = [(hosted(T2), clean(Level::Low))];
    assert_eq!(log(&m, &led), expected);
}

#[test]
fn split_runs_and_a_replay_of_the_host_inputs_give_the_same_edges() {
    let (mut whole, led) = button();
    press(&mut whole);
    to_end(&mut whole);
    // The same inputs, each set during a pause of a split run just before its time.
    let (mut split, _) = button();
    split.run_for(SimDuration::from_ps(T1 - 1)).unwrap();
    split
        .pin_set_at("button", at(T1), Drive::from(false))
        .unwrap();
    split.run_for(SimDuration::from_ps(T2 - T1)).unwrap();
    split.pin_set_at("button", at(T3), Drive::Released).unwrap();
    to_end(&mut split);
    assert_eq!(log(&split, &led), log(&whole, &led));
    // The log replays the run on a fresh machine.
    let inputs: Vec<HostInput<Drive>> = split.host_inputs().cloned().collect();
    assert_eq!(inputs, whole.host_inputs().cloned().collect::<Vec<_>>());
    assert_eq!(
        inputs[0],
        HostInput {
            time: at(T1),
            pin: "button".into(),
            drive: Drive::from(false)
        }
    );
    let (mut replay, _) = button();
    for input in &inputs {
        replay
            .pin_set_at(&input.pin, input.time, input.drive)
            .unwrap();
    }
    to_end(&mut replay);
    assert_eq!(log(&replay, &led), log(&whole, &led));
    assert_eq!(replay.host_inputs::<Bit>().count(), 0);
}

#[test]
fn a_host_input_at_or_before_the_current_time_is_an_error_and_not_logged() {
    let (mut m, _) = button();
    m.run_for(SimDuration::from_ps(T1)).unwrap();
    for t in [at(T1), at(T1 - 1)] {
        let error = m.pin_set_at("button", t, Drive::from(false)).unwrap_err();
        assert_eq!(error, PinError::Past { at: t, now: at(T1) });
    }
    assert_eq!(
        PinError::Past {
            at: at(1),
            now: at(2)
        }
        .to_string(),
        "a host input at Instant(1) is not after the current time Instant(2)"
    );
    assert_eq!(m.host_inputs::<Drive>().count(), 0);
}

/// A pad driving a LED, a LED in no net, and a host pin of another kind in the net `bits`.
fn named() -> Machine {
    let mut d = desc();
    let reader = led(&mut d, "led");
    let pad = pad(&mut d, "pad", &[Drive::from(true)]);
    let _lone = led(&mut d, "lone");
    pad.drive().to(reader.level());
    let other = HostPin::<Bit>::new();
    other.join(&PinNet::new("bits"));
    d.add("bit", other);
    d.build().unwrap()
}

#[test]
fn the_pin_api_names_host_pins_nets_and_the_ports_in_and_outside_nets() {
    let mut m = named();
    for name in ["led.level", "pad.drive"] {
        assert_eq!(m.pin_level::<Drive>(name), Ok(clean(Level::High)));
    }
    assert_eq!(m.pin_level::<Bit>("bits"), Ok(Bit(false)));
    // A port in no net is a lone pin: it takes a tap and has the level of its own drive, released and unpulled.
    assert!(m.add_pin_tap("lone.level", Changes::default()).is_ok());
    assert_eq!(
        m.pin_level::<Drive>("lone.level"),
        Ok(Resolved::new(DigitalLevel::Floating { last: Level::Low }))
    );
    assert_eq!(
        m.pin_set_at("led.level", at(T1), Drive::from(true)),
        Err(PinError::NotHost("led.level".into()))
    );
}

#[test]
fn the_pin_api_refuses_a_net_of_another_kind() {
    let mut m = named();
    let kind = PinError::Kind("bit".into());
    assert_eq!(
        m.pin_set_at("bit", at(T1), Drive::from(true)),
        Err(kind.clone())
    );
    assert_eq!(m.pin_level::<Drive>("bit"), Err(kind.clone()));
    assert_eq!(m.add_pin_tap("bit", Changes::default()), Err(kind));
    assert_eq!(m.host_inputs::<Drive>().count(), 0);
}

#[test]
fn pin_errors_say_what_is_wrong() {
    let texts = [
        PinError::Unknown("x".into()).to_string(),
        PinError::NotHost("x".into()).to_string(),
        PinError::Kind("x".into()).to_string(),
    ];
    assert_eq!(
        texts,
        [
            "no pin net is named x",
            "x is no host pin",
            "the pin net of x is of another kind"
        ]
    );
}

#[test]
fn a_tap_sees_drive_changes_without_an_edge_and_can_be_removed() {
    let mut d = desc();
    let a = pad(&mut d, "a", &[Drive::from(true), Drive::Released]);
    let b = pad(&mut d, "b", &[Drive::from(true)]);
    let host = HostPin::new();
    let net = PinNet::new("net");
    host.join(&net);
    a.drive().to(&net);
    b.drive().to(&net);
    d.add("host", host);
    stim(&mut d, "stim", &[T1], &[&a]);
    let mut m = d.build().unwrap();
    load_spin(&mut m);
    let tap = m.add_pin_tap("net", Changes::default()).unwrap();
    let recorder = m
        .add_pin_tap("a.drive", PinRecorder::<Drive>::new())
        .unwrap();
    // T2: the host drives what the net already resolves to: no change at all.
    m.pin_set_at("host", at(T2), Drive::Released).unwrap();
    to_end(&mut m);
    // T1: `a` releases, `b` keeps the net High: a change of the drives, no edge.
    let changes: &Changes = m.pin_tap(tap).unwrap();
    assert_eq!((changes.count, changes.edges), (1, 0));
    let drives = vec![Drive::Released, Drive::Released, Drive::from(true)];
    assert_eq!(changes.drives, [drives]);
    assert_eq!(
        m.pin_tap::<PinRecorder<Drive>>(recorder).unwrap().edges(),
        []
    );
    assert!(m.pin_tap::<PinRecorder<Drive>>(tap).is_none());
    assert!(m.remove_pin_tap(tap));
    assert!(!m.remove_pin_tap(tap));
    assert!(m.pin_tap::<Changes>(tap).is_none());
}

/// Drives High on pin `drive[high]` only.
#[sim_regs_macro::model]
pub mod pair {
    use sim_iface::Drive;
    use sim_periph::{Each, Level, Pin, Polled, PortNumber};

    /// A pin of the pair.
    pub(crate) type Line = PortNumber<0, 1>;

    /// The pair's description.
    pub struct Pair {
        /// The pin that drives High.
        #[default(0)]
        high: usize,
    }

    struct Model {
        pub drive: Each<Line, Pin<Polled<Level>>>,
    }

    impl Model {
        /// High on `drive[high]`, low on the other.
        #[must_use]
        pub fn drive(&self, n: Line) -> Drive {
            Drive::from(usize::from(n) == *self.high)
        }
    }
}

#[test]
fn an_array_port_in_a_net_is_named_with_its_index() {
    let mut d = desc();
    let pair = d.part("pair", pair::Pair::builder().high(1).build());
    let led = led(&mut d, "led");
    pair.drive(1).to(led.level());
    let mut m = d.build().unwrap();
    assert_eq!(
        m.pin_level::<Drive>("pair.drive[1]"),
        Ok(clean(Level::High))
    );
    let tap = m.add_pin_tap("pair.drive[1]", PinRecorder::<Drive>::default());
    assert!(m.remove_pin_tap(tap.unwrap()));
}

#[test]
fn host_pins_of_other_nets_keep_their_drive_when_one_is_set() {
    let mut d = desc();
    let a = led(&mut d, "a");
    let b = led(&mut d, "b");
    let (host_a, host_b) = (HostPin::<Drive>::new(), HostPin::<Drive>::new());
    a.level().to(&host_a);
    b.level().to(&host_b);
    d.add("host_a", host_a);
    d.add("host_b", host_b);
    let mut m = d.build().unwrap();
    m.pin_set_at("host_b", at(T1), Drive::from(true)).unwrap();
    m.pin_set_at("host_a", at(T2), Drive::from(true)).unwrap();
    to_end(&mut m);
    assert_eq!(log(&m, &a), [(hosted(T2), clean(Level::High))]);
    assert_eq!(log(&m, &b), [(hosted(T1), clean(Level::High))]);
}
