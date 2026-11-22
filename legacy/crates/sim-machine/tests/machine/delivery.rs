//! Timeline outputs on the machine (time.md "Steps"): lazy == eager.
//!
//! A model whose value output returns a timeline that rises at an edge count of its clock input, delivered by the
//! framework (no model code runs), drives its consumer exactly as an eager twin whose trigger on the same count sets
//! a plain flag: the same changes at the same instants, under one stimulus (equal instants included).

use sim_machine::{Handle, Machine, Memory};
use sim_periph::SimDuration;

use crate::desc::TestBoard;
use crate::support::{FLASH, load_spin};
use eager::Eager;
use lazy::Lazy;
use pacer::Pacer;
use recorder::Recorder;

/// The stimulus: every `period` of root time the next value of a fixed linear congruential sequence (0: clear
/// the flag, `n`: it rises `n` cycles on), `count` times.
#[sim_regs_macro::model]
pub mod pacer {
    use sim_periph::time::{Step, Timeline, TimelineExt};
    use sim_periph::{Instant, State, Stream};

    /// The pacer's description.
    pub struct Pacer {
        /// The time between two values (ps).
        period: u64,
        /// How many values it pushes.
        count: u32,
    }

    struct Model {
        #[default(7)]
        seed: State<u32>,
        /// The values pushed so far.
        sent: State<u32>,
        pub go: Stream<u16>,
    }

    impl Model {
        /// True from the instant of the next value on; never once all are pushed.
        fn next_due(&self) -> impl Timeline<Value = bool> {
            if *self.sent < *self.count {
                let at = u64::from(*self.sent + 1) * *self.period;
                Step::now(false).then_at(Instant::from_ps(at), true).left()
            } else {
                Step::now(false).right()
            }
        }

        #[on(self.next_due())]
        fn tick(&mut self) {
            *self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let value = u16::try_from((*self.seed >> 16) % 6).unwrap_or(0);
            self.go.push(value);
            *self.sent += 1;
        }
    }
}

/// The flag as a timeline: `irq` rises at an edge count of `clk`, built from that count and the clock input;
/// `handled` counts its reactions.
#[sim_regs_macro::model]
pub mod lazy {
    use sim_periph::model::Effects;
    use sim_periph::time::{Timeline, TimelineExt};
    use sim_periph::{Clock, Level, Polled, Sampled, State, Stream};

    use crate::models::due;

    /// The lazy flag's description.
    pub struct Lazy {}

    struct Model {
        pub clk: Polled<Clock>,
        pub go: Sampled<Stream<u16>>,
        rise: State<Option<u64>>,
        handled: State<u32>,
    }

    impl Model {
        #[on(go)]
        fn go(&mut self, fx: &mut Effects, items: &[u16]) {
            *self.handled += 1;
            let now = fx.value(&*self.clk);
            for &value in items {
                *self.rise = (value != 0).then(|| now + u64::from(value));
            }
        }

        /// High from the edge count `rise` of `clk` on.
        #[must_use]
        pub fn irq(&self) -> impl Timeline<Value = Level> {
            due(*self.clk, *self.rise).map(Level::from)
        }
    }

    impl Model {
        /// Its reactions so far.
        pub(crate) fn handled(&self) -> u32 {
            *self.handled
        }
    }
}

/// The same flag, eager: a trigger at the edge count, whose action sets a plain flag.
#[sim_regs_macro::model]
pub mod eager {
    use sim_periph::model::Effects;
    use sim_periph::{Clock, Level, Polled, Sampled, State, Stream};

    use crate::models::due;

    /// The eager flag's description.
    pub struct Eager {}

    struct Model {
        pub clk: Polled<Clock>,
        pub go: Sampled<Stream<u16>>,
        high: State<bool>,
        /// The edge count of `clk` the flag rises at, if pending.
        rise: State<Option<u64>>,
    }

    impl Model {
        #[on(go)]
        fn go(&mut self, fx: &mut Effects, items: &[u16]) {
            *self.high = false;
            let now = fx.value(&*self.clk);
            for &value in items {
                *self.rise = (value != 0).then(|| now + u64::from(value));
            }
        }

        #[on(due(*self.clk, *self.rise))]
        fn rise(&mut self) {
            *self.high = true;
            *self.rise = None;
        }

        /// The flag.
        #[must_use]
        pub fn irq(&self) -> Level {
            Level::from(*self.high)
        }
    }
}

/// Logs the changes of its two level inputs: `(ps, input, level)`, 0 for the lazy flag, 1 for the eager one.
#[sim_regs_macro::model]
pub mod recorder {
    use sim_periph::time::Stamp;
    use sim_periph::{Level, Sampled, State};

    /// The recorder's description.
    pub struct Recorder {}

    struct Model {
        pub lazy: Sampled<Level>,
        pub eager: Sampled<Level>,
        log: State<Vec<(u64, u8, Level)>>,
        /// The instant of the last reaction.
        at: Stamp,
    }

    impl Model {
        #[on(lazy)]
        fn lazy(&mut self) {
            self.at.record();
            let seen = (self.at.expect("recorded").as_ps(), 0, *self.lazy);
            self.log.push(seen);
        }

        #[on(eager)]
        fn eager(&mut self) {
            self.at.record();
            let seen = (self.at.expect("recorded").as_ps(), 1, *self.eager);
            self.log.push(seen);
        }
    }

    impl Model {
        /// Its log: `(ps, input, level)`.
        pub(crate) fn log(&self) -> &[(u64, u8, Level)] {
            &self.log
        }
    }
}

struct Testbed {
    m: Machine,
    lazy: Handle<Lazy>,
    recorder: Handle<Recorder>,
}

/// A core and both flags on a 1 MHz clock, the pacer every `period` (`count` values), all on one recorder.
fn testbed(period: SimDuration, count: u32) -> Testbed {
    let (mut d, hclk) = TestBoard::clocked(1_000_000);
    let pacer = d.part(
        "pacer",
        Pacer::builder().period(period.as_ps()).count(count).build(),
    );
    let lazy = d.part("lazy", Lazy::default());
    let eager = d.part("eager", Eager::default());
    let recorder = d.part("recorder", Recorder::default());
    hclk.clock().to(lazy.clk());
    hclk.clock().to(eager.clk());
    pacer.go().to(lazy.go());
    pacer.go().to(eager.go());
    lazy.irq().to(recorder.lazy());
    eager.irq().to(recorder.eager());
    d.memory("flash", FLASH, 0x1000, Memory::flash);
    let mut m = d.build().unwrap();
    load_spin(&mut m);
    Testbed {
        lazy: lazy.handle(&m),
        recorder: recorder.handle(&m),
        m,
    }
}

/// The changes of input `which` of the recorder, as `(ps, level)`.
fn changes(r: &Testbed, which: u8) -> Vec<(u64, sim_periph::Level)> {
    let log = r.m.model(r.recorder).log().iter();
    log.filter(|e| e.1 == which).map(|e| (e.0, e.2)).collect()
}

#[test]
fn a_described_flag_drives_its_consumer_exactly_as_its_eager_twin() {
    // 2.5 µs between values: rises fall between them, on them (equal instants with the pacer) and are replaced
    // before they are reached.
    for period in [2_500_000, 3_000_000] {
        let mut r = testbed(SimDuration::from_ps(period), 200);
        r.m.run_for(SimDuration::from_ps(period * 210)).unwrap();
        let (lazy, eager) = (changes(&r, 0), changes(&r, 1));
        assert!(
            lazy.len() > 50,
            "the flag rose and was cleared often: {}",
            lazy.len()
        );
        assert_eq!(lazy, eager, "period {period} ps");
        assert_eq!(
            r.m.model(r.lazy).handled(),
            200,
            "only the stimulus ran model code"
        );
    }
}
