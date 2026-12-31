//! One copier whose transfer `Transfers` describes, on a chip that lists its interceptor and on one that doesn't, where
//! each transfer is eager: what a run shows on the first is what it shows on the second.
//!
//! - An output, and an input, in a target with a model, whose wake-up reads and writes the bytes with no access: the
//!   transfer is eager on both.
//! - `NimBLE`'s CCM (specs/planned/dma/dma-report.md at `70e57ea9b`, "The milestone's questions"): a radio, another
//!   master, writes the source at its own pace while the copier decrypts it lazily behind the radio; the core polls a
//!   byte of the output, writes over it, and reads its head.

use sim::memory::{
    Access, Bus, BusFault, Bytes, Chip, Connection, Consumer, Interceptor, Master, Model, ModelId,
    Producer, Shape, Step, Target, Transfer, TransferPlan, Transfers, View, WakeUntil, Width,
};
use sim::signal::{Change, Digital, Input, Outputs};
use sim::time::{Instant, SimDuration};

use super::toy::{self, Regs, at, every, flip, low, memory, plain, ps, word};

/// Plain bytes, the plain bytes of a target with a model, a bell whose line sets the model's slot, the registers of the
/// copier, and those of another master, listed before the copier or after it.
const RAM: u32 = 0x1000;
const WELL: u32 = 0x2000;
const BELL: u32 = 0x3000;
const COPIER: u32 = 0x3100;
const OTHER: u32 = 0x3200;

/// A transfer: its addresses, its bytes, those of a unit, a unit's period, and what each byte is changed by.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Job {
    from: u32,
    to: u32,
    bytes: u32,
    unit: u32,
    period: u32,
    key: u8,
}

impl Job {
    const fn units(&self) -> u32 {
        self.bytes / self.unit
    }

    fn width(&self) -> Width {
        if self.unit == 1 {
            Width::W8
        } else {
            Width::W32
        }
    }

    /// `value`, a unit read, as it is written.
    const fn made(&self, value: u32) -> u32 {
        value ^ u32::from_le_bytes([self.key; 4]) & (u32::MAX >> (32 - 8 * self.unit))
    }

    /// The transfer of the unit `k` on the surface at `base`.
    fn unit_at(&self, base: u32, k: u32) -> Transfer {
        Transfer::new(base + self.unit * k, self.width()).expect("an aligned unit")
    }
}

/// The copier: its job, the units it made, its start, and whether the framework makes its units.
#[derive(Clone, Debug, Default, PartialEq)]
struct Copier {
    job: Job,
    moved: u32,
    started: u64,
    reading: bool,
    transfers: Transfers<1>,
    lazies: u32,
}

impl Copier {
    /// The instant of the unit `k`, from 0 on.
    fn at(&self, k: u32) -> Instant {
        ps(self.started + u64::from(self.job.period) * u64::from(k + 1))
    }

    fn start(&mut self, view: &mut View<'_>, now: Instant) {
        (self.moved, self.started) = (0, now.as_ps());
        let job = self.job;
        let range = |base: u32| u64::from(base)..u64::from(base + job.bytes);
        let plan = TransferPlan {
            inputs: &[range(job.from)],
            outputs: &[range(job.to)],
            units: job.units(),
            pace: Some(every(self.at(0).as_ps(), job.period.into())),
            copies: job.key == 0,
        };
        let lazy = self.transfers.start(view, 0, &plan);
        self.lazies += u32::from(lazy);
        let next = if lazy { job.units() - 1 } else { 0 };
        view.wake_at(Some(self.at(next)));
    }

    fn wake(&mut self, view: &mut View<'_>) -> Option<Step> {
        self.moved += self.transfers.end(view, 0);
        if self.moved == self.job.units() {
            return None;
        }
        self.reading = true;
        let from = self.job.unit_at(self.job.from, self.moved);
        Some(Step::Read(from))
    }

    fn catch_up(&mut self, bytes: &mut Bytes<'_>, through: Instant) {
        let job = self.job;
        self.transfers.catch_up(bytes, through, |_, units, bytes| {
            for k in units {
                let (from, to) = (job.unit_at(job.from, k), job.unit_at(job.to, k));
                let value = bytes.load(from.addr(), from.width())?;
                bytes.store(to.addr(), to.width(), job.made(value))?;
            }
            Ok(())
        });
    }

    fn answer(&mut self, view: &mut View<'_>, got: Result<u32, BusFault>) -> Option<Step> {
        let value = got.expect("a transfer in memory");
        if core::mem::take(&mut self.reading) {
            let to = self.job.unit_at(self.job.to, self.moved);
            return Some(Step::Write(to, self.job.made(value)));
        }
        self.moved += 1;
        view.wake_at((self.moved < self.job.units()).then(|| self.at(self.moved)));
        None
    }
}

/// What the other master does at its wake-ups: one transfer, or a radio's, which writes the bytes 0x80, 0x81, ... of a
/// packet, one each period.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Task {
    One(Step),
    Radio { to: u32, left: u8, period: u32 },
}

#[derive(Clone, Debug, PartialEq)]
struct Toy {
    copier: Copier,
    task: Task,
    /// What the model's wake-up stores, where it does.
    stores: Option<(u32, u32)>,
    bell: Outputs<Digital, 1>,
    rung: Input<Digital>,
    /// How long after its line the model wakes.
    delay: u32,
    log: Vec<(u64, u32)>,
}

impl Toy {
    /// The next transfer of the other master.
    fn act(&mut self, view: &mut View<'_>, now: Instant) -> Step {
        let (to, left, period) = match self.task {
            Task::One(step) => return step,
            Task::Radio { to, left, period } => (to, left, period),
        };
        self.task = Task::Radio {
            to: to + 1,
            left: left - 1,
            period,
        };
        view.wake_at((left > 1).then(|| now + SimDuration::from_ps(period.into())));
        let byte = Transfer::new(to, Width::W8).expect("a byte");
        Step::Write(byte, 0x80 + (to & 0x3F))
    }
}

/// The bell's output, its line.
struct Bell;

impl<const LISTED: bool, const FIRST: bool> Producer<Board<LISTED, FIRST>> for Bell {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(BELL));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.bell;
}

struct Rung;

impl<const LISTED: bool, const FIRST: bool> Consumer<Board<LISTED, FIRST>> for Rung {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(WELL));
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.rung;
    const REACTION: fn(&mut Toy, &mut View<'_>, Change<Digital>) = |toy, view, change| {
        view.wake_at(Some(change.at + SimDuration::from_ps(toy.delay.into())));
    };
}

/// The chip, the copier's interceptor `LISTED` or not, the other master `FIRST` in the list or last.
struct Board<const LISTED: bool, const FIRST: bool>;

const COPIES: Master<Toy> = Master {
    target: COPIER,
    wake: |toy, view, _| toy.copier.wake(view),
    answer: |toy, view, _, got| toy.copier.answer(view, got),
};

const OTHERS: Master<Toy> = Master {
    target: OTHER,
    wake: |toy, view, now| Some(toy.act(view, now)),
    answer: |toy, _, now, got| {
        if let Task::One(Step::Read(_)) = toy.task {
            toy.log
                .push((now.as_ps(), got.expect("a transfer in memory")));
        }
        None
    },
};

/// A write wakes the master of `base` that many picoseconds later.
fn delayed(view: &mut View<'_>, access: &Access<'_>, delay: u32) {
    view.wake_at(Some(at(access) + SimDuration::from_ps(delay.into())));
}

impl<const LISTED: bool, const FIRST: bool> Chip for Board<LISTED, FIRST> {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = &[
        plain::<_, 0x100>(RAM),
        plain::<_, 0x40>(WELL),
        Target {
            base: BELL,
            shape: Shape::of::<Regs<4>>(),
            read: |_, _, _| Ok(0),
            write: |toy, _, _, delay| {
                toy.delay = delay;
                flip(&mut toy.bell, 0);
                Ok(())
            },
        },
        Target {
            base: COPIER,
            shape: Shape::of::<Regs<4>>(),
            read: |toy, _, _| Ok(toy.copier.moved + toy.copier.transfers.moved(0)),
            write: |toy, view, access, _| {
                toy.copier.start(view, at(&access));
                Ok(())
            },
        },
        Target {
            base: OTHER,
            shape: Shape::of::<Regs<4>>(),
            read: |_, _, _| Ok(0),
            write: |_, view, access, delay| {
                delayed(view, &access, delay);
                Ok(())
            },
        },
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Bell, 0, Rung>()];
    const MODELS: &'static [Model<Toy>] = &[Model::at(&[WELL], |toy, view, now| {
        let sum = (0..16).fold(0, |sum: u32, k| {
            sum.rotate_left(5) ^ view.load(4 * k, Width::W32).expect("a word")
        });
        toy.log.push((now.as_ps(), sum));
        if let Some((offset, value)) = toy.stores {
            view.store(offset, Width::W32, value).expect("a word");
        }
    })];
    const MASTERS: &'static [Master<Toy>] = if FIRST {
        &[OTHERS, COPIES]
    } else {
        &[COPIES, OTHERS]
    };
    const INTERCEPTORS: &'static [Interceptor<Toy>] = if LISTED {
        &[Interceptor {
            target: COPIER,
            catch_up: |toy, bytes, through| toy.copier.catch_up(bytes, through),
        }]
    } else {
        &[]
    };
}

/// The chip with `job` and `task`, its memories filled.
fn board<const LISTED: bool, const FIRST: bool>(
    job: Job,
    task: Task,
    stores: Option<(u32, u32)>,
) -> Bus<Board<LISTED, FIRST>> {
    let mut bus = Bus::new(Toy {
        copier: Copier {
            job,
            ..Copier::default()
        },
        task,
        stores,
        bell: Outputs::new([Digital::LOW]),
        rung: low(),
        delay: 0,
        log: vec![],
    });
    toy::fill(&mut bus, RAM, |k| 0x5000_0000 + k);
    toy::fill(&mut bus, WELL, |k| 0x4000_0000 + k);
    bus
}

/// Who touches the well at an instant.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Actor {
    /// The model, whose slot a line set before, or sets at the instant.
    Model,
    Armed,
    /// The other master, listed first or last.
    First,
    Last,
    Core,
    Host,
    HostView,
}

/// What a run of a cell showed: the log, the last byte's memories, and the value read.
type Played = (Vec<(u64, u32)>, [Vec<u32>; 2], u32, u32);

/// The copy of four words, one every 100 ps from 1 100 ps on, into the well or out of it, and the act of `actor` at `when`
/// on the word of a unit: a write, or a read.
fn play<const LISTED: bool, const FIRST: bool>(
    (into, writes): (bool, bool),
    actor: Actor,
    when: u64,
) -> Played {
    let (from, to) = if into {
        (RAM, WELL)
    } else {
        (WELL, RAM + 0x40)
    };
    let job = Job {
        from,
        to,
        bytes: 16,
        unit: 4,
        period: 100,
        key: 0,
    };
    let unit = u32::try_from(when.saturating_sub(1_050) / 100).expect("a unit");
    let addr = WELL + 4 * unit.min(3);
    let step = if writes {
        Step::Write(word(addr), 0xAAAA_0000)
    } else {
        Step::Read(word(addr))
    };
    let stores = writes.then_some((addr - WELL, 0xAAAA_0000));
    let mut bus = board::<LISTED, FIRST>(job, Task::One(step), stores);
    let mut write = |now: u64, to: u32, value: u32| {
        bus.wake_each(ps(now), WakeUntil::Due, |_| {});
        bus.write(word(to), value, || ps(now)).expect("a register");
    };
    let delay = u32::try_from(when - 1_000).expect("a short run");
    write(1_000, COPIER, 1);
    match actor {
        Actor::Model => write(1_000, BELL, delay),
        Actor::First | Actor::Last => write(1_000, OTHER, delay),
        Actor::Armed => write(when, BELL, 0),
        Actor::Core | Actor::Host | Actor::HostView => {}
    }
    bus.wake_each(ps(when), WakeUntil::Due, |_| {});
    let read = match actor {
        Actor::Core => toy::general(&mut bus, step, ps(when)).expect("the well"),
        Actor::Host => {
            bus.wake(ps(when));
            toy::general(&mut bus, step, ps(when)).expect("the well")
        }
        Actor::HostView => {
            bus.wake(ps(when));
            memory(&bus, WELL)[unit.min(3) as usize]
        }
        _ => 0,
    };
    bus.wake(ps(2_000));
    let state = bus.state();
    assert_eq!(state.copier.lazies, 0, "a transfer beside a model is eager");
    let words = [RAM, WELL].map(|base| memory(&bus, base));
    (state.log.clone(), words, read, state.copier.moved)
}

/// Every act of `actor`, a read and a write, on an output and on an input in the well, at instants around each unit's.
fn beside_a_model(actor: Actor) {
    let units = (1..=4).flat_map(|unit| [-1, 0, 1].map(|off: i64| (1_000 + 100 * unit, off)));
    for (at, off) in units {
        let when = u64::wrapping_add_signed(at, off);
        for way in [(true, true), (true, false), (false, true), (false, false)] {
            let [listed, eager] = if actor == Actor::First {
                [play::<true, true>, play::<false, true>]
            } else {
                [play::<true, false>, play::<false, false>]
            };
            let runs = [listed(way, actor, when), eager(way, actor, when)];
            assert!(runs[0] == runs[1], "{way:?} at {when}: {runs:x?}");
        }
    }
}

mod a_target_with_a_model {
    use super::{Actor, beside_a_model};
    sim_test_support::test_each!(beside_a_model; [
        its_wake_up = Actor::Model,
        its_wake_up_that_the_core_sets = Actor::Armed,
        a_master_listed_first = Actor::First,
        a_master_listed_last = Actor::Last,
        the_core = Actor::Core,
        host_code_by_the_bus = Actor::Host,
        host_code_by_a_view = Actor::HostView,
    ]);
}

/// The packet of the radio, its copy, and the instants: a byte each 800 ps, the first at 2 000 ps; the copy starts at
/// 3 000, and makes a byte each 800 ps from 3 900 on.
const PACKET: u32 = RAM;
const CLEAR: u32 = RAM + 0x80;
const BYTES: u8 = 16;
const KEY: u8 = 0x5A;

/// What the core reads of the output, polled each 50 ps, until the byte 2 is there, over which it writes; then the head at
/// every poll; and the units moved in the copy's registers.
fn decrypt<const LISTED: bool>() -> (Vec<(u64, u32)>, Vec<u32>, u32) {
    let job = Job {
        from: PACKET,
        to: CLEAR,
        bytes: BYTES.into(),
        unit: 1,
        period: 800,
        key: KEY,
    };
    let radio = Task::Radio {
        to: PACKET,
        left: BYTES,
        period: 800,
    };
    let mut bus = board::<LISTED, true>(job, radio, None);
    let run = |bus: &mut Bus<_>, now: u64| {
        bus.wake_each(ps(now), WakeUntil::Due, |_| {});
    };
    bus.write(word(OTHER), 2_000, || ps(0)).expect("the radio");
    run(&mut bus, 3_100);
    bus.write(word(COPIER), 1, || ps(3_100))
        .expect("the copier");
    let byte = |k: u32| Transfer::new(CLEAR + k, Width::W8).expect("a byte");
    let (mut read, mut found) = (vec![], false);
    for now in (3_150..18_000).step_by(50) {
        run(&mut bus, now);
        let polled = if found { word(CLEAR) } else { byte(2) };
        let (value, _) = bus.read(polled, || ps(now)).expect("the output");
        read.push((now, value));
        if !found && value == 0x82 ^ u32::from(KEY) {
            found = true;
            bus.write(byte(2), 0xEE, || ps(now)).expect("the output");
        }
    }
    let (count, _) = bus.read(word(COPIER), || ps(18_000)).expect("the count");
    bus.wake(ps(18_000));
    assert_eq!(bus.state().copier.lazies, u32::from(LISTED));
    (read, memory(&bus, RAM), count)
}

#[test]
fn a_ccm_that_decrypts_behind_the_radio_is_read_as_it_is_written() {
    let (read, ram, count) = decrypt::<true>();
    // The byte 2 is made at 3 100 + 3 x 800 ps; its old value is 0x00.
    let found = read.iter().find(|&&(_, value)| value != 0);
    assert_eq!(found, Some(&(5_500, 0x82 ^ u32::from(KEY))));
    // Then the head: the byte 3, of an old value 0x50, comes at 6 300, and the core's 0xEE stays.
    let of = |now: u64| read.iter().find(|&&(at, _)| at == now).expect("a poll").1;
    assert_eq!((of(5_550), of(6_250)), (0x50EE_DBDA, 0x50EE_DBDA));
    assert_eq!((of(6_300), of(17_950)), (0xD9EE_DBDA, 0xD9EE_DBDA));
    assert_eq!(ram[0x21..0x24], [0xDDDC_DFDE, 0xD1D0_D3D2, 0xD5D4_D7D6]);
    assert_eq!(count, BYTES.into());
    let eager = decrypt::<false>();
    assert!((read, ram, count) == eager, "as eager");
}
