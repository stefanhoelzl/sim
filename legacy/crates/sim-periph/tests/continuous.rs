//! The `#[continuous]` methods of a `#[model]` model in its instance ([`sim_periph::instance_of`]): a recomputed
//! counter continues from its value at the change (time.md "Anchor continuity with `#[continuous]`"), its handle loads
//! it, its anchor survives a snapshot, and a `pub` clock is a clock output; at a reset the anchor of a method marked
//! `#[survives(kind)]` keeps its count and phase, and every other restarts.

/// The register list of `Osc`: `CR.DIV` (the root clock divided by `DIV + 1` drives the counter), `CNT` (the counter
/// at the read's instant), and `LOAD`, whose write loads the counter.
macro_rules! osc_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CR @ 0x0 reset 0x0 {
                DIV @ 0:8 rw;
            }
            CNT @ 0x4 reset 0x0 {
                CNT @ 0:32 ro;
            }
            LOAD @ 0x8 reset 0x0 {
                VALUE @ 0:16 rw;
            }
        } }
    };
}

/// A counter on the root clock divided by `DIV + 1`, and that clock as a clock output.
#[sim_regs_macro::model(regs = osc_regs)]
pub mod osc {
    use sim_periph::FieldWrite;
    use sim_periph::time::{Anchored, Clock, Counter};

    /// The oscillator's description.
    pub struct Osc {}

    struct Model {}

    impl Model {
        /// The root clock divided by `DIV + 1`.
        #[continuous]
        pub fn clk(&self) -> Clock {
            Clock::root().divide(u32::from(*self.cr.div) + 1)
        }

        #[continuous]
        fn ticks(&self) -> Counter {
            Counter::on(*self.clk())
        }

        #[read(CNT)]
        fn cnt(&self) -> Anchored<Counter> {
            self.ticks()
        }

        #[write(LOAD.VALUE)]
        fn load(&mut self, req: FieldWrite<OscLoad, u16>) {
            self.ticks_mut().load(req.written().into());
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{Model, Osc};
        use sim_periph::model::{Description, ModelDef};
        use sim_periph::regs::Access;
        use sim_periph::{Env, Fire, Instance, Instant, Mmio, Size, StandInHost, instance_of};

        fn env(host: &mut StandInHost, ps: u64) -> Env<'_, StandInHost> {
            Env {
                now: Instant::from_ps(ps),
                host,
            }
        }

        fn instance() -> Box<dyn Instance<StandInHost>> {
            let row = sim_types::track::Row::try_from(1).expect("a row");
            instance_of::<Model, StandInHost>(row, Osc::default().create())
        }

        fn at(offset: u32, ps: u64) -> (Access, Mmio) {
            let table = <Model as ModelDef>::REGISTERS.expect("a model with registers");
            let located = (table.locate)(offset, Size::Word).expect("a register");
            let access = located.expect("a register");
            (access, Mmio::new(offset, Size::Word, Instant::from_ps(ps)))
        }

        /// The owner's instant `ps`: every entry due fires, then the commit, until the commit moves no entry.
        fn settle(m: &mut dyn Instance<StandInHost>, host: &mut StandInHost, ps: u64) {
            loop {
                while m.fire_timer(&mut env(host, ps)) != Fire::Nothing {}
                if !m
                    .commit_clocks(&mut |_, _| {}, &mut StandInHost::default())
                    .moved
                {
                    break;
                }
            }
        }

        fn write(
            m: &mut dyn Instance<StandInHost>,
            host: &mut StandInHost,
            (offset, value, ps): (u32, u32, u64),
        ) {
            let (access, mmio) = at(offset, ps);
            m.write(access, mmio, value, &mut env(host, ps))
                .expect("the write answers");
            settle(m, host, ps);
        }

        fn read(m: &mut dyn Instance<StandInHost>, host: &mut StandInHost, ps: u64) -> u32 {
            let (access, mmio) = at(0x4, ps);
            m.read(access, mmio, &mut env(host, ps))
                .value
                .expect("the read answers")
        }

        fn started() -> (Box<dyn Instance<StandInHost>>, StandInHost) {
            let (mut m, mut host) = (instance(), StandInHost::default());
            m.start(&mut env(&mut host, 0));
            settle(&mut *m, &mut host, 0);
            (m, host)
        }

        #[test]
        fn a_recomputed_counter_continues_from_its_value_at_the_change() {
            let (mut m, mut host) = started();
            assert_eq!(read(&mut *m, &mut host, 100), 100, "one count per ps");
            write(&mut *m, &mut host, (0x0, 9, 100));
            assert_eq!(
                read(&mut *m, &mut host, 200),
                110,
                "100 at the change, then one per 10 ps"
            );
        }

        #[test]
        fn the_handle_loads_the_counter_at_the_actions_instant() {
            let (mut m, mut host) = started();
            write(&mut *m, &mut host, (0x8, 1_000, 50));
            assert_eq!(read(&mut *m, &mut host, 80), 1_030);
        }

        #[test]
        fn the_anchor_survives_a_snapshot() {
            let (mut m, mut host) = started();
            write(&mut *m, &mut host, (0x0, 9, 100));
            let saved = m.save_state();
            let mut restored = instance();
            let mut state = restored.decode_state(&saved).expect("the bytes read back");
            assert!(restored.restore_state(
                &mut *state,
                Instant::from_ps(100),
                &mut StandInHost::default()
            ));
            restored.relink(&mut host);
            assert_eq!(
                read(&mut *restored, &mut host, 200),
                110,
                "continued, not restarted"
            );
            assert_eq!(read(&mut *m, &mut host, 200), 110);
        }

        #[test]
        fn a_clock_output_that_reads_no_polled_input_hands_none_and_another_port_nothing() {
            // The oscillator has no polled input: its clock output reads none, and its anchor's commit changes no
            // read set. Port 1 is no output, so its watch hands nothing.
            let (mut m, mut host) = started();
            let mut reads = Vec::new();
            m.watch_reads(0, &mut |input| reads.push(input));
            m.watch_reads(1, &mut |input| reads.push(input));
            assert_eq!(reads, Vec::<usize>::new());
            let (access, mmio) = at(0x0, 100);
            m.write(access, mmio, 9, &mut env(&mut host, 100))
                .expect("the write answers");
            let commit = m.commit_clocks(&mut |_, _| {}, &mut StandInHost::default());
            assert!(!commit.reread, "the divided clock reads no polled input");
        }

        #[test]
        fn a_pub_clock_is_a_clock_output_and_another_method_none() {
            assert_eq!(<Model as ModelDef>::CONTINUOUS, 2);
            assert_eq!(<Model as ModelDef>::CLOCK_OUTPUTS, [Some(0), None]);
            let model = Osc::default().create();
            assert!(model.continuous_clock(0).is_some());
            assert!(model.continuous_clock(1).is_none(), "ticks is no output");
        }
    }
}

/// The register list of `Pair`: `KEPT` and `FRESH`, each counter at the read's instant, and `RST`, whose write of
/// `WARM` resets the pair warm (1) or cold (0).
macro_rules! pair_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            KEPT @ 0x0 reset 0x0 {
                CNT @ 0:32 ro;
            }
            FRESH @ 0x4 reset 0x0 {
                CNT @ 0:32 ro;
            }
            RST @ 0x8 reset 0x0 {
                WARM @ 0 rw;
            }
        } }
    };
}

/// Two counters of the root clock divided by `div` (10): `kept` survives a warm reset, `fresh` survives none.
#[sim_regs_macro::model(regs = pair_regs)]
pub mod pair {
    use sim_periph::time::{Anchored, Clock, Counter};
    use sim_periph::{FieldWrite, State};
    use sim_regs_macro::ResetKind;

    /// The pair's reset kinds.
    #[derive(ResetKind)]
    pub enum Kind {
        /// Power-on.
        Cold,
        /// A reset line.
        Warm,
    }

    /// The pair's description.
    pub struct Pair {}

    struct Model {
        #[default(10)]
        div: State<u32>,
    }

    impl Model {
        #[continuous]
        #[survives(Warm)]
        fn kept(&self) -> Counter {
            Counter::on(Clock::root().divide(*self.div))
        }

        #[continuous]
        fn fresh(&self) -> Counter {
            Counter::on(Clock::root().divide(*self.div))
        }

        /// A constant form, which reads no cell: clippy (`--all-targets`, `unused_self` of the pedantic set) checks
        /// that its body may keep the `&self` the framework fixes.
        #[continuous]
        fn root(&self) -> Clock {
            Clock::root()
        }

        #[read(KEPT)]
        fn kept_cnt(&self) -> Anchored<Counter> {
            self.kept()
        }

        #[read(FRESH)]
        fn fresh_cnt(&self) -> Anchored<Counter> {
            self.fresh()
        }

        #[write(RST.WARM)]
        fn reset_to(&mut self, req: FieldWrite<PairRst, bool>) {
            self.reset(if req.written() {
                Kind::Warm
            } else {
                Kind::Cold
            });
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{Kind, Model, Pair};
        use sim_periph::model::{Description, ModelDef};
        use sim_periph::{Env, Fire, Instance, Instant, Mmio, Size, StandInHost, instance_of};

        fn env(host: &mut StandInHost, ps: u64) -> Env<'_, StandInHost> {
            Env {
                now: Instant::from_ps(ps),
                host,
            }
        }

        fn settle(m: &mut dyn Instance<StandInHost>, host: &mut StandInHost, ps: u64) {
            loop {
                while m.fire_timer(&mut env(host, ps)) != Fire::Nothing {}
                if !m
                    .commit_clocks(&mut |_, _| {}, &mut StandInHost::default())
                    .moved
                {
                    break;
                }
            }
        }

        /// The counts of `kept` and `fresh` read at `ps`.
        fn counts(
            m: &mut dyn Instance<StandInHost>,
            host: &mut StandInHost,
            ps: u64,
        ) -> (u32, u32) {
            let mut read = |offset| {
                let table = <Model as ModelDef>::REGISTERS.expect("a model with registers");
                let located = (table.locate)(offset, Size::Word).expect("a register");
                let access = located.expect("a register");
                let mmio = Mmio::new(offset, Size::Word, Instant::from_ps(ps));
                (m.read(access, mmio, &mut env(host, ps)).value).expect("the read answers")
            };
            (read(0x0), read(0x4))
        }

        /// The write of `RST` at `ps` that resets the pair `kind`, not settled.
        fn write_rst(
            m: &mut dyn Instance<StandInHost>,
            host: &mut StandInHost,
            kind: Kind,
            ps: u64,
        ) {
            let table = <Model as ModelDef>::REGISTERS.expect("a model with registers");
            let located = (table.locate)(0x8, Size::Word).expect("a register");
            let access = located.expect("a register");
            let mmio = Mmio::new(0x8, Size::Word, Instant::from_ps(ps));
            let warm = u32::from(kind == Kind::Warm);
            (m.write(access, mmio, warm, &mut env(host, ps))).expect("the write answers");
        }

        fn reset(m: &mut dyn Instance<StandInHost>, host: &mut StandInHost, kind: Kind, ps: u64) {
            write_rst(m, host, kind, ps);
            settle(m, host, ps);
        }

        /// A model whose `#[continuous]` methods are no clock outputs has clock work only while an anchor is red: none
        /// once committed, some after a reset restarts its anchors.
        #[test]
        fn continuous_methods_without_a_clock_output_have_clock_work_only_while_an_anchor_is_red() {
            assert_eq!(<Model as ModelDef>::CLOCK_OUTPUTS, [None, None, None]);
            let row = sim_types::track::Row::try_from(1).expect("a row");
            let mut m = instance_of::<Model, StandInHost>(row, Pair::default().create());
            let mut host = StandInHost::default();
            m.start(&mut env(&mut host, 0));
            assert!(m.has_clock_work(), "started: the anchors to commit");
            settle(&mut *m, &mut host, 0);
            assert!(!m.has_clock_work(), "committed");
            write_rst(&mut *m, &mut host, Kind::Cold, 1_000);
            assert!(m.has_clock_work(), "the reset restarted the anchors");
            settle(&mut *m, &mut host, 1_000);
            assert!(!m.has_clock_work(), "committed again");
        }

        #[test]
        fn a_surviving_anchor_keeps_its_count_and_phase_and_every_other_restarts() {
            let row = sim_types::track::Row::try_from(1).expect("a row");
            let mut m = instance_of::<Model, StandInHost>(row, Pair::default().create());
            let mut host = StandInHost::default();
            m.start(&mut env(&mut host, 0));
            settle(&mut *m, &mut host, 0);
            assert_eq!(counts(&mut *m, &mut host, 1_005), (100, 100));
            reset(&mut *m, &mut host, Kind::Warm, 1_005);
            assert_eq!(
                counts(&mut *m, &mut host, 1_010),
                (101, 0),
                "kept counts on at its edges; fresh restarted at 1 005 ps"
            );
            assert_eq!(
                counts(&mut *m, &mut host, 1_015),
                (101, 1),
                "fresh's phase from the reset"
            );
            reset(&mut *m, &mut host, Kind::Cold, 2_000);
            assert_eq!(
                counts(&mut *m, &mut host, 2_010),
                (1, 1),
                "a cold reset restarts both"
            );
        }
    }
}
