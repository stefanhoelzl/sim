//! A `#[model]` model in its instance ([`sim_periph::instance_of`]), driven through `dyn Instance` as an owner of a
//! slot table drives it: its register accesses, its warnings, and its snapshot.

/// The register list of `Meter`: `CR` with `EN`, `DATA`, whose read takes the next sample, and `COUNT`, a view of
/// the samples taken.
macro_rules! meter_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CR @ 0x0 reset 0x0 {
                EN @ 0 rw;
            }
            DATA @ 0x4 reset 0x0 {
                VALUE @ 0:16 ro;
            }
            COUNT @ 0x8 reset 0x0 {
                COUNT @ 0:8 ro;
            }
        } }
    };
}

/// A meter whose samples a write of `CR.EN` fills and a read of `DATA` takes, warning on an empty read.
#[sim_regs_macro::model(regs = meter_regs)]
pub mod meter {
    use sim_periph::model::Effects;
    use sim_periph::{FieldWrite, SimDuration, Stamp, State, Warning};

    /// The meter's description.
    pub struct Meter {}

    struct Model {
        #[default([0; 40])]
        samples: State<[u16; 40]>,
        next: State<u8>,
        taken: Stamp,
    }

    impl Model {
        #[write(CR.EN)]
        fn enable(&mut self, req: FieldWrite<MeterCr, bool>) {
            let on = req.written();
            *self.cr.en = on;
            if on {
                for (n, sample) in self.samples.iter_mut().enumerate() {
                    *sample = u16::try_from(n).unwrap_or(0) * 3;
                }
            }
        }

        #[read(DATA)]
        fn take(&mut self, fx: &mut Effects) -> u32 {
            if !*self.cr.en {
                fx.warn(Warning::Model {
                    model: "Meter",
                    name: "Off",
                });
                return 0;
            }
            let value = self.samples[usize::from(*self.next)];
            *self.next += 1;
            self.taken.record_after(SimDuration::from_ps(3));
            u32::from(value)
        }

        #[read(COUNT)]
        fn count(&self) -> u8 {
            *self.next
        }
    }
}

#[cfg(test)]
mod tests {
    use super::meter::Meter;
    type Model = <Meter as sim_periph::model::Description>::Model;
    use sim_periph::model::{Description, ModelDef};
    use sim_periph::regs::Access;
    use sim_periph::{Env, Instance, Instant, Mmio, Size, StandInHost, Warning, instance_of};

    /// A sink that counts the entries it is handed to flip.
    #[derive(Default)]
    struct Flipped(u32);

    impl sim_periph::EntrySink for Flipped {
        fn flip(&mut self, entries: &sim_periph::EntryReaders) {
            self.0 += u32::from(!entries.is_empty());
        }
    }

    fn instance() -> Box<dyn Instance<StandInHost>> {
        let row = sim_types::track::Row::try_from(1).expect("a row");
        instance_of::<Model, StandInHost>(row, Meter::default().create())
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

    fn write(
        m: &mut dyn Instance<StandInHost>,
        host: &mut StandInHost,
        offset: u32,
        value: u32,
        ps: u64,
    ) {
        let (access, mmio) = at(offset, ps);
        m.write(access, mmio, value, &mut env(host, ps))
            .expect("the write answers");
    }

    #[test]
    fn a_read_with_an_action_is_handled_and_a_pure_read_is_not() {
        let mut host = StandInHost::default();
        let mut m = instance();
        m.start(&mut env(&mut host, 0));
        let (access, mmio) = at(0x8, 0);
        let pure = m.read(access, mmio, &mut env(&mut host, 0));
        assert_eq!(
            (pure.value, pure.handled),
            (Ok(0), false),
            "COUNT reads `&self`"
        );
        let (access, mmio) = at(0x4, 0);
        let taken = m.read(access, mmio, &mut env(&mut host, 0));
        assert!(taken.handled, "DATA's read takes a sample");
    }

    #[test]
    fn an_action_warns_through_its_effects_and_the_owner_takes_the_warnings() {
        let mut host = StandInHost::default();
        let mut m = instance();
        assert_eq!(read(&mut *m, &mut host, 0x4, 0), 0);
        assert!(m.has_end_work(), "a warning waits");
        let mut out = Vec::new();
        m.take_warnings(&mut out);
        assert_eq!(
            out,
            [Warning::Model {
                model: "Meter",
                name: "Off"
            }]
        );
        assert!(!m.has_end_work());
    }

    #[test]
    fn routed_accesses_take_the_routes_register() {
        let mut host = StandInHost::default();
        let mut m = instance();
        let (access, mmio) = at(0x0, 0);
        let route = sim_periph::RouteAccess {
            at: access,
            offset: 0,
        };
        let written = m.routed_write(&route, mmio, 1, &mut host);
        assert_eq!((written.value, written.handled), (Ok(0), true));
        let (access, mmio) = at(0x4, 0);
        let route = sim_periph::RouteAccess {
            at: access,
            offset: 4,
        };
        assert_eq!(m.routed_read(&route, mmio, &mut host).value, Ok(0));
        assert_eq!(read(&mut *m, &mut host, 0x4, 0), 3, "the second sample");
        assert_eq!(
            m.access_check(Some(access), sim_periph::Attrs::DEBUG, false),
            Ok(())
        );
    }

    #[test]
    fn a_model_snapshots_and_restores_to_the_same_run() {
        let mut host = StandInHost::default();
        let mut m = instance();
        m.start(&mut env(&mut host, 0));
        write(&mut *m, &mut host, 0x0, 1, 1);
        assert_eq!(read(&mut *m, &mut host, 0x4, 2), 0);
        assert_eq!(read(&mut *m, &mut host, 0x4, 3), 3);
        let saved = m.save_state();

        let mut restored = instance();
        let mut state = restored.decode_state(&saved).expect("the bytes read back");
        assert!(restored.restore_state(
            &mut *state,
            Instant::from_ps(3),
            &mut StandInHost::default()
        ));
        restored.relink(&mut host);
        for (ps, expected) in [(4, 6), (5, 9), (6, 12)] {
            assert_eq!(
                read(&mut *m, &mut host, 0x4, ps),
                expected,
                "the original run"
            );
            assert_eq!(
                read(&mut *restored, &mut host, 0x4, ps),
                expected,
                "the restored run"
            );
        }
        assert_eq!(
            read(&mut *restored, &mut host, 0x8, 7),
            5,
            "COUNT as in the original"
        );
        assert_eq!(
            m.save_state(),
            restored.save_state(),
            "both runs end in the same state"
        );
    }

    #[test]
    fn bytes_of_another_state_are_refused_before_anything_changes() {
        let mut m = instance();
        let saved = m.save_state();
        let mut longer = saved.clone();
        longer.push(0);
        let error = m.decode_state(&longer).expect_err("a byte left over");
        assert!(error.what.ends_with("Model"), "named by the model: {error}");
        assert!(
            m.decode_state(&saved[..saved.len() - 1]).is_err(),
            "a short state"
        );
        let mut other: Box<dyn std::any::Any> = Box::new(0_u8);
        assert!(
            !m.restore_state(&mut *other, Instant::ZERO, &mut StandInHost::default()),
            "a state of another type"
        );
        assert_eq!(m.save_state(), saved, "nothing changed");
    }

    #[test]
    fn a_model_without_ports_has_no_changes_and_no_timer() {
        let mut host = StandInHost::default();
        let mut m = instance();
        let mut asked = 0;
        m.consume(&mut |_| {
            asked += 1;
            true
        });
        assert_eq!(asked, 0, "no output port to consume");
        m.start(&mut env(&mut host, 0));
        assert_eq!(m.changes(), &[]);
        m.commit(&mut StandInHost::default());
        let mut handed = Vec::new();
        assert!(
            !m.commit_clocks(
                &mut |port, _| handed.push(port),
                &mut StandInHost::default()
            )
            .moved
        );
        assert!(handed.is_empty() && !m.has_clock_work());
        assert_eq!(m.next_timer(), None);
        assert!(!m.fire_timer(&mut env(&mut host, 1)).ran());
        assert!(!m.has_end_work());
        let mut flips = Flipped::default();
        m.end_instant(&mut flips);
        m.drop_instant(&mut flips);
        assert_eq!(
            (flips.0, m.changes().len()),
            (0, 0),
            "nothing to end or drop"
        );
    }

    #[test]
    fn a_model_without_inputs_or_a_deferral_has_no_sampling_and_no_clock() {
        let mut host = StandInHost::default();
        let mut m = instance();
        let sampled = m.sampled_inputs();
        assert!(sampled.is_empty());
        m.sample_restored(&sampled);
        let mut clocks = 0;
        m.visit_clocks(&mut |_, _| clocks += 1);
        assert_eq!(clocks, 0);
        assert_eq!(m.model_name(), std::any::type_name::<Model>());
        assert_eq!(m.state_bytes(), size_of::<Model>());
        m.catch_up(false, &mut env(&mut host, 1));
        m.catch_up(true, &mut env(&mut host, 1));
        assert!(
            host.bus.accesses().is_empty() && m.changes().is_empty(),
            "a model that is no deferred writer catches up nothing"
        );
    }

    #[test]
    fn a_model_whose_memos_have_not_settled_gives_the_image_no_view_or_formula() {
        use sim_periph::{CellId, EntryIndex, GreenFormula, GreenView};
        let mut host = StandInHost::default();
        let mut m = instance();
        let place = m.move_to(std::num::NonZeroU32::MIN, 1);
        assert!(place.words() > 0, "the row holds the cells");
        m.start(&mut env(&mut host, 0));
        m.register_entry(CellId::NONE, EntryIndex::Page(0));
        let mut flips = Flipped::default();
        m.hand_flips(&mut flips);
        assert_eq!(flips.0, 0, "no cell changed, so no entry flips");
        let (image, _) = m.window_image().expect("the register block's image");
        assert!(
            std::sync::Arc::ptr_eq(&image, &m.images()[0]),
            "the registered one"
        );
        assert_eq!(
            m.images().len(),
            1,
            "the register block's image, registered"
        );
        assert_eq!(m.image_entries(), 0);
        assert!(m.store_ok(0, 0), "no reader of CR's cells");
        let now = Instant::ZERO;
        assert_eq!(
            m.formula_green(2, EntryIndex::Page(0), now),
            GreenFormula::NotYet
        );
        assert_eq!(m.view_green(2, EntryIndex::Page(0), now), GreenView::NotYet);
    }
}
