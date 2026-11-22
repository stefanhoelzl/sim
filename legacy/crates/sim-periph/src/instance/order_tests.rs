//! Every `#[on(x)]` reaction that matches an input runs, in source order, each at its own place among the model's
//! actions (model.md "The order of actions in one instant"): one sampling entry per port and reaction, each in the
//! snapshot's samplings in flight; a port whose every reaction has a watch guard is watched while one passes.

use sim_types::Level;
use sim_types::track::Row;

use crate::model::Description;
use crate::{Env, Fire, Instance, Instant, StandInHost, described};

/// Two filtered reactions on `a` with one on `b` between them; on `c` one guarded and one plain reaction; on `d` two
/// guarded reactions, one of whose guards passes; on `e` one guarded reaction whose guard doesn't. Each logs a
/// letter.
#[sim_regs_macro::model]
mod order {
    use crate::{Change, Level, LevelChange, Sampled, State};

    /// The model's description.
    pub struct Order {}

    struct Model {
        pub a: Sampled<Level>,
        pub b: Sampled<Level>,
        pub c: Sampled<Level>,
        pub d: Sampled<Level>,
        pub e: Sampled<Level>,
        armed: State<bool>,
        #[default(true)]
        other: State<bool>,
        log: State<Vec<char>>,
    }

    impl Model {
        #[on(a, when = change.is_rising())]
        fn rose(&mut self) {
            self.log.push('r');
        }

        #[on(b)]
        fn between(&mut self) {
            self.log.push('b');
        }

        #[on(a, when = change.is_rising() || change.is_falling())]
        fn changed(&mut self, change: &Change<Level>) {
            self.log.push(if change.is_rising() { 'R' } else { 'F' });
        }

        #[on(c, when = *self.armed)]
        fn armed_c(&mut self) {
            self.log.push('x');
        }

        #[on(c)]
        fn plain_c(&mut self) {
            self.log.push('c');
        }

        #[on(d, when = *self.armed)]
        fn armed_d(&mut self) {
            self.log.push('y');
        }

        #[on(d, when = *self.other)]
        fn other_d(&mut self) {
            self.log.push('d');
        }

        #[on(e, when = *self.armed)]
        fn armed_e(&mut self) {
            self.log.push('z');
        }
    }

    /// The letters the reactions logged.
    pub(super) fn log(model: &Model) -> String {
        model.log.iter().collect()
    }
}

type Model = <order::Order as Description>::Model;

/// A started instance of the model with its host.
struct Rig {
    m: Box<dyn Instance<StandInHost>>,
    host: StandInHost,
}

impl Rig {
    fn new() -> Self {
        let row = Row::try_from(1).expect("a row");
        let mut rig = Self {
            m: crate::instance_of::<Model, StandInHost>(row, order::Order::default().create()),
            host: StandInHost::default(),
        };
        rig.m.start(&mut env(&mut rig.host, 0));
        rig
    }

    /// `port` takes `level` at `ps`, delivered by a commit: whether it asked for a sampling.
    fn store(
        &mut self,
        port: crate::model::ModelInput<Model, Level>,
        level: Level,
        ps: u64,
    ) -> bool {
        let at = Instant::from_ps(ps);
        self.m.store_input(port, (level, at), &mut self.host).timer
    }

    /// Fires the next entry due at `ps`: whether one ran.
    fn fire(&mut self, ps: u64) -> bool {
        self.m.fire_timer(&mut env(&mut self.host, ps)) == Fire::Framework
    }

    /// Fires every entry due at `ps`; how many ran.
    fn settle(&mut self, ps: u64) -> usize {
        let mut fired = 0;
        while self.m.next_timer().is_some_and(|(at, _)| at.as_ps() <= ps) {
            assert!(self.fire(ps), "a due entry runs");
            fired += 1;
        }
        fired
    }

    fn log(&self) -> String {
        let model = described::<Model, StandInHost>(&*self.m).expect("the model");
        order::log(model)
    }

    /// A fresh instance restored to `self`'s state and samplings in flight at `ps`.
    fn snapshot(&self, ps: u64) -> Self {
        let (bytes, sampled) = (self.m.save_state(), self.m.sampled_inputs());
        let mut other = Self::new();
        let state = &mut other.m.decode_state(&bytes).expect("the model's state");
        let now = Instant::from_ps(ps);
        assert!(
            other
                .m
                .restore_state(&mut **state, now, &mut StandInHost::default())
        );
        other.m.sample_restored(&sampled);
        other
    }
}

/// The handler environment of `host` at `ps`.
fn env(host: &mut StandInHost, ps: u64) -> Env<'_, StandInHost> {
    Env {
        now: Instant::from_ps(ps),
        host,
    }
}

#[test]
fn every_reaction_to_an_input_runs_in_source_order_each_at_its_own_place() {
    let mut rig = Rig::new();
    assert!(rig.store(Model::__input_a(), Level::High, 10));
    assert!(rig.store(Model::__input_b(), Level::High, 10));
    assert_eq!(
        rig.settle(11),
        3,
        "one entry per reaction: a's two, b's one"
    );
    assert_eq!(
        rig.log(),
        "rbR",
        "a's first filter, b's reaction, then a's second filter"
    );
    rig.store(Model::__input_a(), Level::Low, 20);
    rig.settle(21);
    assert_eq!(rig.log(), "rbRF", "a fall passes the second filter only");
}

#[test]
fn a_snapshot_before_the_sampling_restores_both_reactions() {
    let mut rig = Rig::new();
    rig.store(Model::__input_a(), Level::High, 10);
    rig.store(Model::__input_b(), Level::High, 10);
    let mut other = rig.snapshot(10);
    rig.settle(11);
    assert_eq!(other.settle(11), 3);
    assert_eq!(other.log(), rig.log(), "the restored run is the same");
}

#[test]
fn a_snapshot_between_the_reactions_restores_the_ones_left() {
    let mut rig = Rig::new();
    rig.store(Model::__input_a(), Level::High, 10);
    rig.store(Model::__input_b(), Level::High, 10);
    assert!(rig.fire(11));
    assert_eq!(
        rig.log(),
        "r",
        "the sampling latched a and b, a's first reaction ran"
    );
    let mut other = rig.snapshot(11);
    assert_eq!(other.settle(11), 2, "b's reaction and a's second are left");
    assert_eq!(other.log(), "rbR");
    rig.settle(11);
    assert_eq!(other.log(), rig.log());
}

#[test]
fn a_port_with_one_reaction_without_a_watch_guard_is_watched_and_that_reaction_runs() {
    let mut rig = Rig::new();
    assert!(
        rig.store(Model::__input_c(), Level::High, 10),
        "c is watched"
    );
    rig.settle(11);
    assert_eq!(rig.log(), "c", "the guarded reaction's guard is false");
}

#[test]
fn a_port_whose_reactions_all_have_watch_guards_is_watched_while_one_passes() {
    let mut rig = Rig::new();
    assert!(
        rig.store(Model::__input_d(), Level::High, 10),
        "d is watched"
    );
    rig.settle(11);
    assert_eq!(rig.log(), "d", "the reaction whose guard passes");
    assert!(
        !rig.store(Model::__input_e(), Level::High, 20),
        "e's one guard is false: it takes the value at once, unwatched"
    );
    assert_eq!(rig.settle(30), 0);
    assert_eq!(rig.log(), "d");
}

#[test]
fn each_port_has_one_sampling_entry_per_reaction_of_its_input() {
    assert_eq!(
        super::positions::<Model>(),
        [
            (crate::timer::places(&[0, 2]), 1),
            (crate::timer::places(&[1]), 1),
            (crate::timer::places(&[3, 4]), 1),
            (crate::timer::places(&[5, 6]), 1),
            (crate::timer::places(&[7]), 1)
        ],
        "a at the first and third place, b at the second"
    );
}
