//! An instance driven through `dyn Instance<StandInHost>`, as an owner of a slot table drives it, and the typed
//! functions with their checked downcast, on `#[model]` models.

use super::*;
use crate::{Bus, Level, Size, SlotId, StandInHost};

const SLOT: SlotId = SlotId::new(2);

/// A word access at `offset` at `now`.
fn word(offset: u32, now: Instant) -> Mmio {
    Mmio::new(offset, Size::Word, now)
}

fn env(host: &mut StandInHost, ps: u64) -> Env<'_, StandInHost> {
    Env {
        now: Instant::from_ps(ps),
        host,
    }
}

/// A `#[model]` path element: it counts the strikes of its handler.
#[sim_regs_macro::model]
mod chime {
    use crate::State;
    use crate::element::{Cacheable, Req, Rewrite, Translate, Until};
    use sim_regs_macro::Element;

    /// A chime.
    pub struct Chime {}

    #[derive(Element)]
    struct Model {
        struck: State<u32>,
    }

    impl Translate for Model {
        fn translate(&self, _: &Req) -> Cacheable<Rewrite> {
            Cacheable::new(Rewrite::Same, Until::Forever)
        }
    }

    /// A strike.
    pub(super) fn strike(model: &mut Model) {
        *model.struck += 1;
    }

    /// The strikes so far.
    pub(super) fn struck(model: &Model) -> u32 {
        *model.struck
    }
}

use chime::Chime;

/// The chime in its slot after its first instant.
fn chime_slot(host: &mut StandInHost) -> Box<dyn Instance<StandInHost>> {
    use crate::model::Description;
    let mut slot = crate::instance_of::<_, StandInHost>(SLOT.row(), Chime::default().create());
    slot.start(&mut env(host, 0));
    slot
}

/// A `#[model]` model without registers and no path element: the state input `level` and the value output
/// `quiet`, high while `level` is low.
#[sim_regs_macro::model]
mod hush {
    use crate::{Level, Polled};

    /// A hush.
    pub struct Hush {}

    struct Model {
        pub level: Polled<Level>,
    }

    impl Model {
        /// High while `level` is low.
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub fn`, in a private test module"
        )]
        pub fn quiet(&self) -> Level {
            Level::from(!self.level.is_high())
        }
    }
}

use hush::Hush;

/// The model of the hush.
type HushModel = <Hush as crate::model::Description>::Model;

/// The hush in its slot after its first instant, its output consumed.
fn hush_slot(host: &mut StandInHost) -> Box<dyn Instance<StandInHost>> {
    use crate::model::Description;
    let mut slot = crate::instance_of::<_, StandInHost>(SLOT.row(), Hush::default().create());
    slot.consume(&mut |_| true);
    slot.start(&mut env(host, 0));
    slot
}

#[test]
fn a_model_without_registers_answers_register_accesses_as_unmapped_in_its_instance() {
    use crate::regs::locate_word;
    let mut host = StandInHost::default();
    let mut hush = hush_slot(&mut host);
    let located = locate_word(0x4, Size::Word).unwrap();
    let at = located.unwrap();
    let read = hush.read(at, word(0x4, Instant::ZERO), &mut env(&mut host, 0));
    assert_eq!(
        read,
        Served {
            value: Err(BusError::Unmapped),
            handled: false
        }
    );
    let write = hush.write(at, word(0x4, Instant::ZERO), 1, &mut env(&mut host, 0));
    assert_eq!(write, Err(BusError::Unmapped));
    assert_eq!(hush.access_check(None, Attrs::UNPRIVILEGED, false), Ok(()));
    assert!(hush.window_image().is_none(), "no register block");
    assert_eq!(hush.peek(0x4, Size::Word, (Instant::ZERO, &[])), None);
}

#[test]
#[should_panic(expected = "a port of another model")]
fn an_output_of_another_model_is_refused() {
    let mut host = StandInHost::default();
    let (hush, chime) = (hush_slot(&mut host), chime_slot(&mut host));
    let quiet = HushModel::__output_quiet();
    assert_eq!(
        hush.output_value(quiet),
        Some(&Level::High),
        "its own model's"
    );
    let _ = chime.output_value(quiet);
}

#[test]
#[should_panic(expected = "a port of another model")]
fn a_store_into_an_input_of_another_model_is_refused() {
    let mut host = StandInHost::default();
    let (mut hush, mut chime) = (hush_slot(&mut host), chime_slot(&mut host));
    let level = HushModel::__input_level();
    let stored = hush.store_input(level, (Level::High, Instant::ZERO), &mut host);
    assert!(stored.changed, "its own model's");
    chime.store_input(level, (Level::High, Instant::ZERO), &mut host);
}

#[test]
fn an_instance_holds_the_model_of_its_own_element_only() {
    let mut host = StandInHost::default();
    let (chime, hush) = (chime_slot(&mut host), hush_slot(&mut host));
    assert_eq!(chime.element::<Chime>().map(chime::struck), Some(0));
    assert!(hush.element::<Chime>().is_none(), "another model");
}

#[test]
fn a_model_elements_handler_runs_as_a_handler_of_its_slot_with_the_owners_bus() {
    let mut host = StandInHost::default();
    let mut chime = chime_slot(&mut host);
    let mut lent = 0;
    let mut strike = |m: &mut <Chime as crate::model::Description>::Model,
                      bus: Option<&mut dyn Bus>| {
        lent += usize::from(bus.is_some());
        chime::strike(m);
    };
    chime.handle_element::<Chime>(&mut strike, &mut env(&mut host, 3));
    hush_slot(&mut host).handle_element::<Chime>(&mut strike, &mut env(&mut host, 3));
    assert_eq!(lent, 1, "not on another model");
    assert_eq!(chime.element::<Chime>().map(chime::struck), Some(1));
}

/// The samplings in flight keep their ports as the instance numbers them, whatever their size: a snapshot holds
/// each port as it is, and its read back gives the same samplings.
#[test]
fn sampled_inputs_keep_every_port_as_it_is() {
    let wide = usize::MAX;
    let at = Instant::from_ps(7);
    let sampled = SampledInputs::of((
        vec![(wide, at, Some(3), None), (1, at, None, Some(true))],
        &[wide, 2],
    ));
    assert_eq!(
        sampled.placed().collect::<Vec<_>>(),
        [(wide, at, Some(3), None), (1, at, None, Some(true))]
    );
    assert_eq!(sampled.waiting().collect::<Vec<_>>(), [wide, 2]);
    let back: SampledInputs = crate::state::decode(&crate::state::encode(&sampled)).unwrap();
    assert_eq!((back, sampled.is_empty()), (sampled, false));
}
