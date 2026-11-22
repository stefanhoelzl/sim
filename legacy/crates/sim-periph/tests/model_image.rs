//! The register image of a `#[model]` model in its instance ([`sim_periph::instance_of`]): the kinds its methods
//! give each register, a formula of a counter read method, a store the image may serve, and a restore that keeps
//! the registered image.

/// The register list of `Gauge`: `CR` plain; `SET`, whose field has a write method; `LEVEL` with a `&self` read
/// method; `TICKS`, whose read method returns a counter; `ACT` with an action; and three registers whose field may
/// be absent: `OPT` with a `&self` read method, `OPTW` plain, `OPTT` whose read method returns a counter.
macro_rules! gauge_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CR @ 0x0 reset 0x0 { EN @ 0 rw; MODE @ 1:2 rw; }
            SET @ 0x4 reset 0x0 { V @ 0:8 rw; }
            LEVEL @ 0x8 reset 0x0 { V @ 0:8 ro; }
            TICKS @ 0xC reset 0x0 { T @ 0:16 ro; }
            ACT @ 0x10 reset 0x0 { N @ 0:8 ro; }
            OPT @ 0x14 reset 0x0 { O @ 0:4 ro requires(extra = Present); }
            OPTW @ 0x18 reset 0x0 { W @ 0:4 rw requires(extra = Present); }
            OPTT @ 0x1C reset 0x0 { T @ 0:16 ro requires(extra = Present); }
        } }
    };
}

/// A gauge whose registers cover every kind its methods give.
#[sim_regs_macro::model(regs = gauge_regs)]
pub mod gauge {
    use sim_periph::time::Counter;
    use sim_periph::time::check::anchor;
    use sim_periph::{Anchored, Clock, FieldWrite, State};

    /// Whether the gauge's option exists.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Feature {
        /// It exists.
        Present,
        /// It doesn't.
        Absent,
    }

    /// The gauge's description.
    pub struct Gauge {
        extra: Feature,
    }

    struct Model {
        set: State<u8>,
        acts: State<u8>,
    }

    impl Model {
        #[write(SET.V)]
        fn set(&mut self, req: FieldWrite<GaugeSet, u8>) {
            *self.set = req.written();
        }

        #[read(LEVEL)]
        fn level(&self) -> u8 {
            *self.set + *self.cr.mode
        }

        #[read(TICKS)]
        fn ticks(&self) -> Anchored<Counter> {
            anchor(Counter::on(Clock::root().divide(4)).wrap(0xFFFF))
        }

        #[read(ACT)]
        fn act(&mut self) -> u8 {
            *self.acts += 1;
            *self.acts
        }

        #[read(OPT.O)]
        fn opt(&self) -> u8 {
            7
        }

        #[read(OPTT)]
        fn opt_ticks(&self) -> Anchored<Counter> {
            anchor(Counter::on(Clock::root().divide(4)).wrap(0xFFFF))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::gauge::{Feature, Gauge};
    type Model = <Gauge as sim_periph::model::Description>::Model;
    use sim_periph::model::{Description, ModelDef};
    use sim_periph::regs::Access;
    use sim_periph::{
        EntryIndex, Env, GreenFormula, Instance, Instant, Mmio, Size, StandInHost, instance_of,
    };
    use sim_types::image::{
        ALLOW_APART, ALLOW_FORMULA, ALLOW_LOAD, ALLOW_STORE, ALLOW_VIEW, ImagePage,
    };
    use std::sync::Arc;

    fn instance() -> Box<dyn Instance<StandInHost>> {
        instance_with(Feature::Present)
    }

    fn instance_with(extra: Feature) -> Box<dyn Instance<StandInHost>> {
        let row = sim_types::track::Row::try_from(1).expect("a row");
        let model = Gauge::builder().extra(extra).build().create();
        instance_of::<Model, StandInHost>(row, model)
    }

    /// The allowances of the registers of an instance whose option is `extra`.
    fn allowances(extra: Feature) -> Vec<u8> {
        let (_, layout) = instance_with(extra)
            .window_image()
            .expect("the register block's image");
        (0..8).map(|i| layout.allowance(i)).collect()
    }

    fn at(offset: u32, ps: u64) -> (Access, Mmio) {
        let table = <Model as ModelDef>::REGISTERS.expect("a model with registers has a table");
        let located = (table.locate)(offset, Size::Word).expect("a register");
        let access = located.expect("a register");
        (access, Mmio::new(offset, Size::Word, Instant::from_ps(ps)))
    }

    fn env(host: &mut StandInHost, ps: u64) -> Env<'_, StandInHost> {
        Env {
            now: Instant::from_ps(ps),
            host,
        }
    }

    fn read(
        m: &mut dyn Instance<StandInHost>,
        host: &mut StandInHost,
        offset: u32,
        ps: u64,
    ) -> u32 {
        let (access, mmio) = at(offset, ps);
        m.read(access, mmio, &mut env(host, ps))
            .value
            .expect("the read answers")
    }

    fn started() -> (Box<dyn Instance<StandInHost>>, StandInHost) {
        let mut host = StandInHost::default();
        let mut m = instance();
        m.move_to(std::num::NonZeroU32::MIN, 1);
        m.start(&mut env(&mut host, 0));
        (m, host)
    }

    fn registered(m: &dyn Instance<StandInHost>) -> Arc<[ImagePage]> {
        let (image, _) = m.window_image().expect("the register block's image");
        assert!(Arc::ptr_eq(&image, &m.images()[0]), "the registered image");
        image
    }

    #[test]
    fn each_register_gets_the_kinds_its_methods_allow() {
        assert_eq!(
            allowances(Feature::Present),
            [
                ALLOW_LOAD | ALLOW_STORE,
                ALLOW_LOAD,
                ALLOW_APART | ALLOW_VIEW,
                ALLOW_APART | ALLOW_FORMULA,
                ALLOW_APART,
                ALLOW_APART | ALLOW_VIEW,
                ALLOW_LOAD | ALLOW_STORE,
                ALLOW_APART | ALLOW_FORMULA,
            ],
            "CR plain, SET's write method takes the store, LEVEL a view, TICKS a formula, ACT neither; the option \
             present, OPT, OPTW, and OPTT as without `requires`"
        );
    }

    #[test]
    fn a_field_the_instance_rules_out_takes_the_view_the_formula_and_the_store_away() {
        assert_eq!(
            allowances(Feature::Absent),
            [
                ALLOW_LOAD | ALLOW_STORE,
                ALLOW_LOAD,
                ALLOW_APART | ALLOW_VIEW,
                ALLOW_APART | ALLOW_FORMULA,
                ALLOW_APART,
                ALLOW_APART,
                ALLOW_LOAD,
                ALLOW_APART,
            ],
            "only OPT, OPTW, and OPTT change: no view, store, or formula over their absent field"
        );
        let (mut m, mut host) = (instance_with(Feature::Absent), StandInHost::default());
        m.move_to(std::num::NonZeroU32::MIN, 1);
        m.start(&mut env(&mut host, 0));
        let (access, mmio) = at(0x18, 1);
        m.write(access, mmio, 0xF, &mut env(&mut host, 1))
            .expect("the write answers");
        assert_eq!(
            read(&mut *m, &mut host, 0x18, 2),
            0,
            "OPTW's field is absent"
        );
        assert_eq!(read(&mut *m, &mut host, 0x1C, 8), 0, "so is OPTT's");
    }

    #[test]
    fn a_counter_read_method_is_served_from_its_formula_slot() {
        let (mut m, mut host) = started();
        assert_eq!(read(&mut *m, &mut host, 0xC, 8), 2, "the counter at 8 ps");
        let entry = EntryIndex::Image(3);
        let mut formula = GreenFormula::NotYet;
        for ps in 9..40 {
            read(&mut *m, &mut host, 0xC, ps);
            formula = m.formula_green(3, entry, Instant::from_ps(ps));
            if formula != GreenFormula::NotYet {
                break;
            }
        }
        assert!(
            matches!(formula, GreenFormula::Formula(_)),
            "settled: {formula:?}"
        );
        assert_eq!(
            m.formula_green(2, entry, Instant::from_ps(40)),
            GreenFormula::NotYet,
            "LEVEL has no formula slot"
        );
    }

    #[test]
    fn the_image_stores_a_word_until_a_green_memo_reads_it() {
        let (mut m, mut host) = started();
        assert!(m.store_ok(0, 9), "CR's cells: no reader");
        assert_eq!(
            read(&mut *m, &mut host, 0x8, 1),
            0,
            "LEVEL reads CR.MODE: pure, its memo green on CR"
        );
        assert!(!m.store_ok(0, 9), "the green memo reads CR");
    }

    #[test]
    fn a_read_with_an_action_runs_its_method_at_each_read() {
        let (mut m, mut host) = started();
        assert_eq!(read(&mut *m, &mut host, 0x10, 1), 1);
        assert_eq!(
            read(&mut *m, &mut host, 0x10, 2),
            2,
            "no pure read: the action ran again"
        );
    }

    #[test]
    fn a_restore_keeps_the_registered_image_with_the_saved_words() {
        let (mut m, mut host) = started();
        let (access, mmio) = at(0x4, 1);
        m.write(access, mmio, 0x2A, &mut env(&mut host, 1))
            .expect("the write answers");
        let (access, mmio) = at(0x0, 1);
        m.write(access, mmio, 0x5, &mut env(&mut host, 1))
            .expect("the write answers");
        let saved = m.save_state();

        let (mut restored, _) = started();
        let image = registered(&*restored);
        let mut state = restored.decode_state(&saved).expect("the bytes read back");
        assert!(restored.restore_state(
            &mut *state,
            Instant::from_ps(2),
            &mut StandInHost::default()
        ));
        restored.relink(&mut host);
        assert!(
            Arc::ptr_eq(&image, &registered(&*restored)),
            "the same image"
        );
        assert_eq!(read(&mut *restored, &mut host, 0x0, 3), 0x5, "CR restored");
        assert_eq!(
            read(&mut *restored, &mut host, 0x8, 3),
            0x2C,
            "LEVEL over the restored cells"
        );
        assert_eq!(m.save_state(), restored.save_state());
    }

    #[test]
    fn the_allowance_of_a_register_follows_its_methods() {
        use sim_periph::__private::image_allowance;
        let all = ALLOW_LOAD | ALLOW_STORE;
        assert_eq!(image_allowance((false, true, false), false), all);
        assert_eq!(image_allowance((false, true, false), true), ALLOW_LOAD);
        assert_eq!(
            image_allowance((true, true, false), false),
            ALLOW_APART | ALLOW_VIEW
        );
        assert_eq!(
            image_allowance((true, true, true), true),
            ALLOW_APART | ALLOW_FORMULA
        );
        assert_eq!(
            image_allowance((true, false, false), false),
            ALLOW_APART,
            "an action"
        );
    }
}
