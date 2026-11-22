//! Taps and levels of lone pins (machine-description.md "Taps").
//!
//! A `#[model]` pin port in no net has its path as its name, so `Machine::pin_level` reads its own drive's
//! resolution and `Machine::add_pin_tap` sees each change of that drive, as they do for a net.

use serde::{Deserialize, Serialize};
use sim_cortex_m::{CortexM, CortexMSpec};
use sim_machine::{Composite, Machine, PinChange, PinError, PinObserver, PinRecorder, PinTapId};
use sim_periph::{DigitalLevel, Drive, Freq, Instant, Level, Resolve, Resolved, SimDuration};
use sim_periph_generic::FixedClock;

use lamp::Lamp;

/// A part with a pin `led` that drives a timeline and a pin array `row` with a pull-down on each pin.
#[sim_regs_macro::model]
pub mod lamp {
    use sim_periph::time::{Step, Timeline};
    use sim_periph::{Drive, Each, Instant, Level, Pin, Polled, PortNumber};

    /// A pin of the row.
    pub type Line = PortNumber<0, 1>;

    /// The part's description.
    pub struct Lamp {}

    struct Model {
        pub led: Pin<Polled<Level>>,
        pub row: Each<Line, Pin<Polled<Level>>>,
    }

    impl Model {
        /// A pull-up, a strong high from 1 ns (the same level), a strong low from 2 ns, released from 3 ns.
        #[must_use]
        pub fn led(&self) -> impl Timeline<Value = Drive> {
            Step::now(Drive::Weak(Level::High))
                .then_at(Instant::from_ps(1_000), Drive::Strong(Level::High))
                .then_at(Instant::from_ps(2_000), Drive::Strong(Level::Low))
                .then_at(Instant::from_ps(3_000), Drive::Released)
        }

        /// A pull-down.
        #[must_use]
        pub fn row(&self, _: Line) -> Drive {
            Drive::Weak(Level::Low)
        }
    }
}

/// A clocked core and three lamps: the `led`s of `a` and `b` in one net, every other pin lone.
#[derive(Composite)]
struct Board {
    cpu: CortexM,
    hclk: FixedClock,
    a: Lamp,
    b: Lamp,
    c: Lamp,
}

/// The machine of [`Board`].
fn machine() -> Machine {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).unwrap())
        .build();
    hclk.clock().to(cpu.processor_clock());
    let (a, b) = (Lamp::default(), Lamp::default());
    a.led().to(b.led());
    let board = Board {
        cpu,
        hclk,
        a,
        b,
        c: Lamp::default(),
    };
    Machine::build(&board).unwrap()
}

/// `m` run until `ps` picoseconds.
fn run_to(m: &mut Machine, ps: u64) {
    let left = ps - m.now().as_ps();
    m.run_for(SimDuration::from_ps(left)).unwrap();
}

/// A resolution of level `digital`.
const fn res(digital: DigitalLevel) -> Resolved {
    Resolved::new(digital)
}

const HIGH: Resolved = res(DigitalLevel::Clean(Level::High));
const LOW: Resolved = res(DigitalLevel::Clean(Level::Low));
const RELEASED: Resolved = res(DigitalLevel::Floating { last: Level::Low });

/// One change a tap saw: when, the level, whether the level changed, the drives.
type Seen = (u64, Resolved, bool, Vec<Drive>);

/// Records every change its tap is handed.
#[derive(Debug, Default)]
struct Changes(Vec<Seen>);

impl PinObserver<Drive> for Changes {
    fn change(&mut self, change: &PinChange<'_, Drive>) {
        let seen = (
            change.at.as_ps(),
            *change.level,
            change.edge,
            change.drives.to_vec(),
        );
        self.0.push(seen);
    }
}

/// The changes tap `id` of `m` saw.
fn seen(m: &Machine, id: PinTapId) -> &[Seen] {
    &m.pin_tap::<Changes>(id).unwrap().0
}

#[test]
fn the_level_of_a_lone_pin_is_its_own_drive_resolved() {
    let mut m = machine();
    let level = |m: &Machine, pin: &str| m.pin_level::<Drive>(pin).expect(pin);
    assert_eq!(level(&m, "c.led"), HIGH, "the pull-up at the start");
    assert_eq!(level(&m, "c.row[1]"), LOW, "a pin of an array");
    run_to(&mut m, 2_500);
    assert_eq!(level(&m, "c.led"), LOW);
    run_to(&mut m, 3_500);
    assert_eq!(level(&m, "c.led"), RELEASED, "the last clean level");
}

#[test]
fn a_tap_on_a_lone_pin_sees_each_change_of_its_drive_with_the_edge() {
    let mut m = machine();
    let id = m
        .add_pin_tap("c.led", Changes::default())
        .expect("a lone pin");
    let edges = (m.add_pin_tap("c.led", PinRecorder::<Drive>::new())).expect("a second tap");
    run_to(&mut m, 4_000);
    let strong = |level| vec![Drive::Strong(level)];
    assert_eq!(
        seen(&m, id),
        [
            (1_000, HIGH, false, strong(Level::High)),
            (2_000, LOW, true, strong(Level::Low)),
            (3_000, RELEASED, true, vec![Drive::Released]),
        ],
        "one drive, the pin's own"
    );
    let recorder = m.pin_tap::<PinRecorder<Drive>>(edges).expect("a recorder");
    let at = |ps| Instant::from_ps(ps);
    assert_eq!(recorder.edges(), [(at(2_000), LOW), (at(3_000), RELEASED)]);
}

#[test]
fn a_tap_on_a_joined_pin_is_its_net_s() {
    let mut m = machine();
    let id = m.add_pin_tap("b.led", Changes::default()).expect("a net");
    run_to(&mut m, 2_500);
    let both = |drive| vec![drive, drive];
    assert_eq!(
        seen(&m, id),
        [
            (1_000, HIGH, false, both(Drive::Strong(Level::High))),
            (2_000, LOW, true, both(Drive::Strong(Level::Low))),
        ],
        "the drives of both parties"
    );
    assert_eq!(m.pin_level::<Drive>("a.led"), m.pin_level::<Drive>("b.led"));
}

#[test]
fn a_removed_lone_tap_sees_no_more_changes() {
    let mut m = machine();
    let (gone, kept) = (
        m.add_pin_tap("c.led", Changes::default()).expect("a tap"),
        m.add_pin_tap("c.led", Changes::default()).expect("a tap"),
    );
    run_to(&mut m, 1_500);
    assert!(m.remove_pin_tap(gone), "the lone pin had the tap");
    assert!(!m.remove_pin_tap(gone), "once");
    assert!(m.pin_tap::<Changes>(gone).is_none());
    run_to(&mut m, 4_000);
    assert_eq!(seen(&m, kept).len(), 3, "the other tap stays");
    assert!(
        m.pin_tap::<PinRecorder<Drive>>(kept).is_none(),
        "a tap of another type"
    );
}

/// A second resolving kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Bit(bool);

impl Resolve for Bit {
    type Level = Self;

    fn resolve(drives: &[Self], _: &Self) -> Self {
        Self(drives.iter().any(|b| b.0))
    }
}

/// A tap of [`Bit`] nets that records nothing.
struct Quiet;

impl PinObserver<Bit> for Quiet {
    fn change(&mut self, _: &PinChange<'_, Bit>) {}
}

#[test]
fn a_path_of_no_pin_is_unknown_and_a_lone_pin_of_another_kind_a_kind_error() {
    let mut m = machine();
    for name in ["c.row[2]", "c.led[0]", "d.led"] {
        let unknown = Some(PinError::Unknown(name.to_owned()));
        assert_eq!(m.pin_level::<Drive>(name).err(), unknown, "{name}");
        let tap = m.add_pin_tap(name, PinRecorder::<Drive>::new());
        assert_eq!(tap.err(), unknown, "{name}");
    }
    let kind = Some(PinError::Kind("c.led".to_owned()));
    assert_eq!(m.pin_level::<Bit>("c.led").err(), kind);
    assert_eq!(m.add_pin_tap("c.led", Quiet).err(), kind);
}
