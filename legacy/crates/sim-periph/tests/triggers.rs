//! The `#[on(timeline)]` triggers of a `#[model]` model in its instance ([`sim_periph::instance_of`]): a trigger
//! runs at its timeline's change, in source order; a change an action of the instant causes after a trigger's place
//! runs that trigger once, after the action (model.md "The order of actions in one instant"); a false guard watches
//! nothing; a filter runs the action only for the changes that pass, with the change it passed.

/// The register list of `Pair`: `CR` with `EN` (the guard of `early`) and `KICK` (`late` records `early_at`),
/// `LATE`, whose write records `late_at` `AFTER` ps later, and `WROTE`, the count of `late`'s runs.
macro_rules! pair_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CR @ 0x0 reset 0x1 {
                EN @ 0 rw;
                KICK @ 1 rw;
            }
            LATE @ 0x4 reset 0x0 {
                AFTER @ 0:16 rw;
            }
            WROTE @ 0x8 reset 0x0 {
                COUNT @ 0:8 ro;
            }
        } }
    };
}

/// Two triggers in source order, `early` on `early_at`'s event (while `CR.EN`) and `late` on `late_at`'s, then two
/// filters on `late_at`'s event, one that passes its rise and one that passes nothing. `log` holds `(action,
/// wrote as the action saw it)`; the test rig adds the instant it ran the action at.
#[sim_regs_macro::model(regs = pair_regs)]
pub mod pair {
    use sim_periph::model::Effects;
    use sim_periph::time::Change;
    use sim_periph::{FieldWrite, SimDuration, Stamp, State, Step};

    /// The pair's description.
    pub struct Pair {}

    struct Model {
        early_at: Stamp,
        late_at: Stamp,
        wrote: State<u8>,
        log: State<Vec<(char, u8)>>,
    }

    impl Model {
        #[on(Step::events(&self.early_at), when = *self.cr.en)]
        fn early(&mut self) {
            self.logs('e');
        }

        #[on(Step::events(&self.late_at))]
        fn late(&mut self, fx: &mut Effects) {
            let _ = fx;
            *self.wrote += 1;
            self.logs('l');
            if *self.cr.kick {
                self.early_at.record();
            }
        }

        #[on(Step::events(&self.late_at), when = change.to())]
        fn rose(&mut self, change: &Change<bool>) {
            self.logs(if change.to() { 'r' } else { '?' });
        }

        #[on(Step::events(&self.late_at), when = !change.to())]
        fn fell(&mut self) {
            self.logs('f');
        }

        #[write(LATE.AFTER)]
        fn arm(&mut self, req: FieldWrite<PairLate, u16>) {
            let after = req.written();
            *self.late.after = after;
            self.late_at
                .record_after(SimDuration::from_ps(after.into()));
        }

        #[read(WROTE)]
        fn count(&self) -> u8 {
            *self.wrote
        }

        /// Logs action `action` with the count of `late`'s runs it saw.
        fn logs(&mut self, action: char) {
            let wrote = *self.wrote;
            self.log.push((action, wrote));
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{Model, Pair};
        use sim_periph::model::{Description, ModelDef};
        use sim_periph::regs::Access;
        use sim_periph::{Env, Fire, Instance, Instant, Mmio, Size, StandInHost, instance_of};

        /// The instant the tests arm `late` for.
        const T: u64 = 5_000;

        /// A started instance of a [`Pair`].
        struct Rig {
            m: Box<dyn Instance<StandInHost>>,
            host: StandInHost,
            fired: Vec<Fire>,
            /// The actions the model logged, each with the instant the rig fired it at.
            ran: Vec<(u64, char, u8)>,
        }

        fn env(host: &mut StandInHost, ps: u64) -> Env<'_, StandInHost> {
            Env {
                now: Instant::from_ps(ps),
                host,
            }
        }

        impl Rig {
            fn new() -> Self {
                let row = sim_types::track::Row::try_from(1).expect("a row");
                let mut rig = Self {
                    m: instance_of::<Model, StandInHost>(row, Pair::default().create()),
                    host: StandInHost::default(),
                    fired: Vec::new(),
                    ran: Vec::new(),
                };
                rig.m.start(&mut env(&mut rig.host, 0));
                rig.settle(0);
                rig
            }

            /// A bus write of `value` to the register at `offset` at `ps`, then the instant's commit.
            fn write(&mut self, offset: u32, value: u32, ps: u64) {
                let table = <Model as ModelDef>::REGISTERS.expect("a model with registers");
                let located = (table.locate)(offset, Size::Word).expect("a register");
                let access: Access = located.expect("a register");
                let mmio = Mmio::new(offset, Size::Word, Instant::from_ps(ps));
                (self.m)
                    .write(access, mmio, value, &mut env(&mut self.host, ps))
                    .expect("the write answers");
                self.settle(ps);
            }

            /// The owner's instant `ps`: every entry due fires, then the commit, until the commit moves no entry.
            fn settle(&mut self, ps: u64) {
                loop {
                    loop {
                        let fired = self.m.fire_timer(&mut env(&mut self.host, ps));
                        if fired == Fire::Nothing {
                            break;
                        }
                        self.fired.push(fired);
                        let logged = self.logged();
                        let new = logged[self.ran.len()..].iter();
                        self.ran
                            .extend(new.map(|&(action, wrote)| (ps, action, wrote)));
                    }
                    let mut host = StandInHost::default();
                    if !self.m.commit_clocks(&mut |_, _| {}, &mut host).moved {
                        break;
                    }
                }
            }

            /// Every instant with an entry up to `ps`.
            fn run_to(&mut self, ps: u64) {
                while let Some((at, _)) = self.m.next_timer().filter(|(at, _)| at.as_ps() <= ps) {
                    self.settle(at.as_ps());
                }
            }

            /// What the model logged.
            fn logged(&self) -> Vec<(char, u8)> {
                let model = sim_periph::described::<Model, StandInHost>(&*self.m).expect("a pair");
                model.log.to_vec()
            }

            /// The actions with the instants they ran at.
            fn log(&self) -> Vec<(u64, char, u8)> {
                self.ran.clone()
            }
        }

        #[test]
        fn a_trigger_runs_at_its_timelines_change_and_its_filters_take_the_changes_that_pass() {
            let mut rig = Rig::new();
            assert_eq!(rig.m.next_timer(), None, "no stamp holds an event");
            rig.write(0x4, 5_000, 0);
            assert_eq!(rig.m.next_timer().map(|(at, _)| at.as_ps()), Some(T));
            rig.run_to(T - 1);
            assert_eq!(rig.log(), []);
            rig.run_to(T);
            assert_eq!(
                rig.log(),
                [(T, 'l', 1), (T, 'r', 1)],
                "late, then the filter that passes the rise, with its change; the other filter never runs"
            );
            assert_eq!(
                rig.fired,
                [Fire::Trigger(1), Fire::Trigger(2)],
                "the open moves the other filter's entry on: the rise fails its filter"
            );
        }

        #[test]
        fn a_trigger_whose_timeline_a_later_action_changes_at_its_instant_runs_once_after_it() {
            let mut rig = Rig::new();
            rig.write(0x0, 0b11, 0);
            rig.write(0x4, 5_000, 0);
            rig.run_to(2 * T);
            assert_eq!(
                rig.log(),
                [(T, 'l', 1), (T, 'r', 1), (T, 'e', 1)],
                "early once, at the same instant, after late, seeing its write"
            );
        }

        #[test]
        fn a_false_guard_watches_nothing() {
            let mut rig = Rig::new();
            rig.write(0x0, 0b10, 0);
            rig.write(0x4, 5_000, 0);
            rig.run_to(2 * T);
            assert_eq!(
                rig.log(),
                [(T, 'l', 1), (T, 'r', 1)],
                "early_at holds T, unwatched"
            );
            rig.write(0x0, 0b11, 2 * T);
            rig.run_to(3 * T);
            assert_eq!(
                rig.log().len(),
                2,
                "early_at's change is past: watched again, nothing is due"
            );
        }
    }
}

/// A filter on a timeline that can seek: `wave` rises at `RISE` and falls at `FALL`, and `fell` and `matched_fall`
/// filter its falls.
#[sim_regs_macro::model]
pub mod pulse {
    use sim_periph::time::{Seek, Step};
    use sim_periph::{Instant, State};

    /// The instant `wave` rises at, in ps.
    pub const RISE: u64 = 1_000;
    /// The instant `wave` falls at, in ps.
    pub const FALL: u64 = 2_000;

    /// `false`, `true` from `RISE`, `false` again from `FALL`.
    fn wave() -> impl Seek<Value = bool> {
        let rise = Step::now(false).then_at(Instant::from_ps(RISE), true);
        rise.then_at(Instant::from_ps(FALL), false)
    }

    /// The pulse's description.
    pub struct Pulse {}

    struct Model {
        falls: State<u8>,
        matched: State<u8>,
    }

    impl Model {
        #[on(wave(), when = !change.to())]
        fn fell(&mut self) {
            *self.falls += 1;
        }

        /// The same filter inside a macro call: `change` in its tokens makes it a filter as well.
        #[on(wave(), when = matches!((change.from(), change.to()), (true, false)))]
        fn matched_fall(&mut self) {
            *self.matched += 1;
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{FALL, Model, Pulse};
        use sim_periph::model::Description;
        use sim_periph::{Env, Fire, Instant, StandInHost, instance_of};

        fn env(host: &mut StandInHost, ps: u64) -> Env<'_, StandInHost> {
            Env {
                now: Instant::from_ps(ps),
                host,
            }
        }

        #[test]
        fn a_filter_on_a_seek_timeline_schedules_the_change_that_passes_and_not_the_one_that_fails()
        {
            let row = sim_types::track::Row::try_from(1).expect("a row");
            let mut m = instance_of::<Model, StandInHost>(row, Pulse::default().create());
            let mut host = StandInHost::default();
            m.start(&mut env(&mut host, 0));
            while m
                .commit_clocks(&mut |_, _| {}, &mut StandInHost::default())
                .moved
            {}
            let next = m.next_timer().map(|(at, _)| at.as_ps());
            assert_eq!(next, Some(FALL), "no entry at the rise, one at the fall");
            assert_eq!(m.fire_timer(&mut env(&mut host, FALL)), Fire::Trigger(0));
            assert_eq!(m.fire_timer(&mut env(&mut host, FALL)), Fire::Trigger(1));
            assert_eq!(m.fire_timer(&mut env(&mut host, FALL)), Fire::Nothing);
            while m
                .commit_clocks(&mut |_, _| {}, &mut StandInHost::default())
                .moved
            {}
            assert_eq!(m.next_timer(), None, "no change after the fall");
            let model = sim_periph::described::<Model, StandInHost>(&*m).expect("a pulse");
            assert_eq!(*model.falls, 1);
            assert_eq!(*model.matched, 1);
        }
    }
}

/// Three triggers on one timeline that changes at `AT`: `first` lowers the value it takes there from 3 to 2, so the
/// change the open decided for the two filters after it is no longer the change at their actions: `kept` (`to >= 2`)
/// still passes, `lost` (`to == 3`) no longer does.
#[sim_regs_macro::model]
pub mod mover {
    use sim_periph::time::{Change, Step, Timeline};
    use sim_periph::{Instant, State};

    /// The instant the timeline changes at, in ps.
    pub const AT: u64 = 1_000;

    /// The mover's description.
    pub struct Mover {}

    struct Model {
        lowered: State<u8>,
        kept: State<Vec<(u8, u8)>>,
        lost: State<u8>,
    }

    impl Model {
        /// 0, then `3 - lowered` from `AT`.
        fn level(&self) -> impl Timeline<Value = u8> {
            Step::now(0).then_at(Instant::from_ps(AT), 3 - *self.lowered)
        }

        #[on(self.level())]
        fn first(&mut self) {
            *self.lowered = 1;
        }

        #[on(self.level(), when = change.to() >= 2)]
        fn kept(&mut self, change: &Change<u8>) {
            self.kept.push((change.from(), change.to()));
        }

        #[on(self.level(), when = change.to() == 3)]
        fn lost(&mut self) {
            *self.lost += 1;
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{AT, Model, Mover};
        use sim_periph::model::Description;
        use sim_periph::{Env, Fire, Instant, StandInHost, instance_of};

        fn env(host: &mut StandInHost, ps: u64) -> Env<'_, StandInHost> {
            Env {
                now: Instant::from_ps(ps),
                host,
            }
        }

        #[test]
        fn a_filtered_action_runs_only_for_a_change_that_still_passes_after_an_earlier_action_moved_it()
         {
            runs_at(AT);
        }

        /// An entry that fires after its instant (a run hook fires late entries at `now`) reads its change and checks
        /// its filter at its own instant, not at `now`, where the timeline doesn't change.
        #[test]
        fn a_filtered_action_whose_entry_fires_late_sees_the_change_at_its_entry() {
            runs_at(AT + 500);
        }

        /// The mover's entries at `AT`, fired at `ps`: `first`, then `kept` with the change 0 -> 2, and not `lost`.
        fn runs_at(ps: u64) {
            let row = sim_types::track::Row::try_from(1).expect("a row");
            let mut m = instance_of::<Model, StandInHost>(row, Mover::default().create());
            let mut host = StandInHost::default();
            m.start(&mut env(&mut host, 0));
            while m
                .commit_clocks(&mut |_, _| {}, &mut StandInHost::default())
                .moved
            {}
            assert_eq!(m.next_timer().map(|(at, _)| at.as_ps()), Some(AT));
            let fired: Vec<Fire> = std::iter::from_fn(|| {
                let fire = m.fire_timer(&mut env(&mut host, ps));
                (fire != Fire::Nothing).then_some(fire)
            })
            .collect();
            assert_eq!(
                fired,
                [Fire::Trigger(0), Fire::Trigger(1), Fire::Trigger(2)],
                "the open decided all three on the change 0 -> 3"
            );
            while m
                .commit_clocks(&mut |_, _| {}, &mut StandInHost::default())
                .moved
            {}
            assert_eq!(m.next_timer(), None, "no change after AT, none run again");
            let model = sim_periph::described::<Model, StandInHost>(&*m).expect("a mover");
            assert_eq!(
                *model.kept,
                [(0, 2)],
                "kept runs once, with the change at its action"
            );
            assert_eq!(
                *model.lost, 0,
                "lost's change no longer passes: it runs nothing"
            );
        }
    }
}
