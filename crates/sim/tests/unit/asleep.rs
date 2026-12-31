//! The wake-ups beside a sleeping core (`Bus::wake_each` with `WakeUntil::CoreInput`; specs/architecture/agenda.md, "The
//! run loop"): they go on through each instant that changes no input of the core, and stop after the first that
//! changes one, with everything due at it woken and nothing later. The expected values are worked out by hand.

use core::ops::Range;

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connection, Consumer, Master, MemoryView, Model,
    ModelId, Producer, Shape, Step, Target, Transfer, View, WakeUntil, Width,
};
use sim::signal::{Change, Digital, Input, Outputs};
use sim::time::{Instant, SimDuration};
use sim_test_support::allocations;

use crate::signals::flip;

/// The model's target, the two masters', the horn, whose accesses raise its line into the core, and the RAM.
const MODEL: u32 = 0x100;
const MASTERS: [u32; 2] = [0x200, 0x300];
const HORN: u32 = 0x400;
const RAM: u32 = 0x1000;

/// The horn's registers: an access raises the line, raises it and is refused, or arms the model at its instant by the
/// horn's second line.
const RAISE: u32 = 0x0;
const REFUSED: u32 = 0x4;
const ARM: u32 = 0x8;

/// Who raises a line into the core.
#[derive(Clone, Copy, Debug, PartialEq)]
enum By {
    Nobody,
    /// The callback of the first master's transfer.
    Write,
    /// The same, of one that is then refused.
    RefusedWrite,
    RefusedRead,
    /// The first master's own functions.
    Wake,
    Answer,
    /// The model, at its own instant.
    Model,
    /// The model, which the first master's transfer arms at its instant, so that it wakes between two transfers.
    ModelBetween,
}

/// The state: the wake-ups, each by its target and its instant; the instant from which on a line rises, and by whom;
/// and the lines.
#[derive(Clone, Debug, PartialEq)]
struct Toy {
    log: Vec<(u32, u64)>,
    from: u64,
    by: By,
    master: Outputs<Digital, 1>,
    horn: Outputs<Digital, 2>,
    model: Outputs<Digital, 1>,
    core: [Input<Digital>; 3],
    armed: Input<Digital>,
}

/// A register window with callbacks both ways and no bytes: a write arms the slot at the instant it holds, in ps.
struct Regs;

impl MemoryView for Regs {
    const SIZE: u32 = 0x10;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x10,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        _: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        view.wake_at(Some(Instant::from_ps(value.into())));
        Ok(())
    }
}

/// A window of 0x40 plain bytes.
struct Bytes;

impl MemoryView for Bytes {
    const SIZE: u32 = 0x40;
    const BACKED: u32 = 0x40;
    const RANGES: &'static [CallbackRange] = &[];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// An access of the horn's register `register`.
fn horn(toy: &mut Toy, register: u32) -> Result<(), BusFault> {
    if register == ARM {
        flip(&mut toy.horn, GO);
        return Ok(());
    }
    toy.horn.set(RAISED, Digital::HIGH);
    if register == REFUSED {
        return Err(BusFault::new());
    }
    Ok(())
}

/// The target of the registers at `base`.
const fn regs(base: u32) -> Target<Toy> {
    Target {
        base,
        shape: Shape::of::<Regs>(),
        read: |_, view, access| sim::memory::read(&mut Regs, view, access),
        write: |_, view, access, value| sim::memory::write(&mut Regs, view, access, value),
    }
}

/// The word transfer at `addr`.
fn word(addr: u32) -> Transfer {
    Transfer::new(addr, Width::W32).expect("an aligned word")
}

/// The first master's wake-up at `at`, each 100 ps: a write of the RAM's first word, or, from the toy's instant on, the
/// operation that raises a line.
fn first(toy: &mut Toy, view: &mut View<'_>, at: Instant) -> Option<Step> {
    toy.log.push((MASTERS[0], at.as_ps()));
    view.wake_at(Some(at + SimDuration::from_ps(100)));
    let by = if at.as_ps() < toy.from {
        By::Nobody
    } else {
        toy.by
    };
    match by {
        By::Write => Some(Step::Write(word(HORN + RAISE), 1)),
        By::RefusedWrite => Some(Step::Write(word(HORN + REFUSED), 1)),
        By::RefusedRead => Some(Step::Read(word(HORN + REFUSED))),
        By::ModelBetween => Some(Step::Write(word(HORN + ARM), 1)),
        By::Wake => {
            toy.master.set(0, Digital::HIGH);
            None
        }
        By::Nobody | By::Answer | By::Model => Some(Step::Write(word(RAM), 1)),
    }
}

/// The answer of its transfer: the last one, but for the one that arms the model, after which it writes the RAM's first
/// word. The model wakes before that, so that the last wake-up isn't the master's at the next answer.
fn answered(
    toy: &mut Toy,
    _: &mut View<'_>,
    at: Instant,
    _: Result<u32, BusFault>,
) -> Option<Step> {
    if at.as_ps() < toy.from {
        return None;
    }
    if toy.by == By::Answer {
        toy.master.set(0, Digital::HIGH);
    }
    let armed = toy.by == By::ModelBetween && toy.log.last() == Some(&(MASTERS[0], at.as_ps()));
    armed.then(|| Step::Write(word(RAM), 1))
}

struct Board;

impl Chip for Board {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = &[
        regs(MODEL),
        regs(MASTERS[0]),
        regs(MASTERS[1]),
        Target {
            base: HORN,
            shape: Shape::of::<Regs>(),
            read: |toy, _, access| horn(toy, access.offset()).map(|()| 0),
            write: |toy, _, access, _| horn(toy, access.offset()),
        },
        Target {
            base: RAM,
            shape: Shape::of::<Bytes>(),
            read: |_, view, access| sim::memory::read(&mut Bytes, view, access),
            write: |_, view, access, value| sim::memory::write(&mut Bytes, view, access, value),
        },
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<Woken, 0, ToCore<2>>(),
        Connection::of::<First, 0, ToCore<0>>(),
        Connection::of::<Horn, RAISED, ToCore<1>>(),
        Connection::of::<Horn, GO, Go>(),
    ];
    const MODELS: &'static [Model<Toy>] = &[Model::at(&[MODEL], |toy, _, at| {
        toy.log.push((MODEL, at.as_ps()));
        toy.model.set(0, Digital::HIGH);
    })];
    const MASTERS: &'static [Master<Toy>] = &[
        Master {
            target: MASTERS[0],
            wake: first,
            answer: answered,
        },
        // It wakes once, and writes the RAM's second word.
        Master {
            target: MASTERS[1],
            wake: |toy, _, at| {
                toy.log.push((MASTERS[1], at.as_ps()));
                Some(Step::Write(word(RAM + 0x20), 1))
            },
            answer: |_, _, _, _| None,
        },
    ];
}

/// The lines of the outputs.
const RAISED: usize = 0;
const GO: usize = 1;

/// The first master's output, its line into the core.
struct First;

impl Producer<Board> for First {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(MASTERS[0]));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.master;
}

/// The horn's outputs: its line into the core, and its word to the model.
struct Horn;

impl Producer<Board> for Horn {
    type Outputs = Outputs<Digital, 2>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(HORN));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.horn;
}

/// The model's output, its line into the core.
struct Woken;

impl Producer<Board> for Woken {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(MODEL));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.model;
}

/// Line `N` into the core: the first master's, the horn's, and the model's.
struct ToCore<const N: usize>;

impl<const N: usize> Consumer<Board> for ToCore<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.core[N];
}

/// The horn's word to the model, which wakes at its instant.
struct Go;

impl Consumer<Board> for Go {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(MODEL));
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.armed;
    const REACTION: fn(&mut Toy, &mut View<'_>, Change<Digital>) =
        |_, view, change| view.wake_at(Some(change.at));
}

/// The bus whose first master wakes at 100 ps and each 100 ps after, and whose line `by` raises from 300 ps on; the
/// second master due at 300, the model, where it is `by`, at 300, else never.
fn board(by: By) -> Bus<Board> {
    let mut bus = Bus::new(Toy {
        log: Vec::new(),
        from: 300,
        by,
        master: Outputs::new([Digital::LOW]),
        horn: Outputs::new([Digital::LOW; 2]),
        model: Outputs::new([Digital::LOW]),
        core: [Input::new(Digital::LOW); 3],
        armed: Input::new(Digital::LOW),
    });
    let mut arm = |base, at| {
        bus.write(word(base), at, || Instant::from_ps(0))
            .expect("armed");
    };
    arm(MASTERS[0], 100);
    arm(MASTERS[1], 300);
    if by == By::Model {
        arm(MODEL, 300);
    }
    bus
}

/// Wakes `bus` through `through` ps up to `until`: the instant it reached, in ps, and each hull of stores.
fn woken(bus: &mut Bus<Board>, through: u64, until: WakeUntil) -> (u64, Vec<Range<u64>>) {
    let mut stored = Vec::new();
    let reached = bus.wake_each(Instant::from_ps(through), until, |one| stored.push(one));
    (reached.as_ps(), stored)
}

/// The wake-ups of `bus` by target and instant.
fn log(bus: &Bus<Board>) -> &[(u32, u64)] {
    &bus.state().log
}

/// Whoever raises the line at 300 ps, a refused transfer among them, the wake-ups stop there: the second master, due at
/// the same instant, has woken, and the first, due next at 400, hasn't. From there they go on: no input changes again,
/// so they reach their bound.
fn stops_at(by: By) {
    let mut bus = board(by);
    let (reached, stored) = woken(&mut bus, 1_000, WakeUntil::CoreInput);
    assert_eq!(reached, 300);
    let model = [By::Model, By::ModelBetween].contains(&by);
    let mut expected = vec![(MASTERS[0], 100), (MASTERS[0], 200), (MASTERS[0], 300)];
    match by {
        By::Model => expected.insert(2, (MODEL, 300)),
        By::ModelBetween => expected.push((MODEL, 300)),
        _ => {}
    }
    expected.push((MASTERS[1], 300));
    assert_eq!((log(&bus), model), (&expected[..], expected.len() == 5));
    // The first master's writes of its word, at 300 too where another raises the line, and the second's.
    let writes = 2 + usize::from([By::Answer, By::Model, By::ModelBetween].contains(&by));
    let mut hulls = vec![0x1000..0x1004; writes];
    hulls.push(0x1020..0x1024);
    assert_eq!(stored, hulls);
    assert_eq!(bus.head(), Some(Instant::from_ps(400)));
    assert_eq!(woken(&mut bus, 450, WakeUntil::CoreInput).0, 450);
    assert!(log(&bus).contains(&(MASTERS[0], 400)));
}

sim_test_support::test_each!(stops_at; [
    a_write_s_line_stops_the_wake_ups_at_its_instant = By::Write,
    a_refused_write_s_line_stops_the_wake_ups_at_its_instant = By::RefusedWrite,
    a_refused_read_s_line_stops_the_wake_ups_at_its_instant = By::RefusedRead,
    a_wake_s_line_stops_the_wake_ups_at_its_instant = By::Wake,
    an_answer_s_line_stops_the_wake_ups_at_its_instant = By::Answer,
    a_model_s_line_stops_the_wake_ups_at_its_instant = By::Model,
    the_line_of_a_model_between_two_transfers_stops_the_wake_ups_at_its_instant = By::ModelBetween,
]);

/// With no change of an input of the core, and with [`WakeUntil::Due`] with one, every wake-up due runs, and the bound
/// is what they reach; the record is left empty.
#[test]
fn wake_ups_that_change_no_input_or_run_until_due_reach_their_bound() {
    let mut quiet = board(By::Nobody);
    assert_eq!(woken(&mut quiet, 1_000, WakeUntil::CoreInput).0, 1_000);
    assert_eq!(log(&quiet).len(), 11);
    let mut due = board(By::Write);
    assert_eq!(woken(&mut due, 1_000, WakeUntil::Due).0, 1_000);
    assert_eq!(log(&due).len(), 11);
    assert_eq!((quiet.changed(), due.changed()), (&(0..0), &(0..0)));
}

#[test]
fn wake_ups_up_to_an_input_of_the_core_allocate_nothing() {
    let mut bus = board(By::Write);
    bus.state_mut().log.reserve(4_096);
    let counted = allocations(|| {
        for k in 1..1_000 {
            let through = Instant::from_ps(100 * k);
            let _ = bus.wake_each(through, WakeUntil::CoreInput, |_| {});
        }
    });
    assert_eq!((counted, log(&bus).len()), (0, 1_000));
}
