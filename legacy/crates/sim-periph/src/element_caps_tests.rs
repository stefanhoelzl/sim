//! Unit tests of the element shims and the trait probe through `#[derive(Element)]` (the compile-time side is in
//! `tests/compile/element`).

use super::*;
use crate::element::{AttrSet, Attrs, Domain, Key, Kind, Until};
use crate::{AccessKind, BusError, Instant, MasterId, MemBus, SimDuration, Size};
use sim_regs_macro::{Element, ModelWarning};

/// The warnings of `Everything` when it observes an access that succeeded or faulted.
#[derive(ModelWarning)]
enum EverythingWarning {
    Observed,
    ObservedFault,
}

fn kept<T>(value: T) -> Cacheable<T> {
    Cacheable {
        value,
        until: Until::Change,
        within: None,
    }
}

const OFF: Caps = Caps {
    translate: false,
    guard: false,
    timing: false,
    reconcile: false,
    target: false,
    shape: false,
    observe: false,
};

/// Every capability; `Guard::refused` left at its default.
#[derive(Debug, Default, Element)]
struct Everything {
    handled: Vec<&'static str>,
}

impl Translate for Everything {
    fn translate(&self, req: &Req) -> Cacheable<Rewrite> {
        kept(Rewrite::To {
            addr: req.addr() + 0x100,
            width: req.width(),
            data: crate::element::DataOp::Replicate,
        })
    }
}

impl Guard for Everything {
    fn check(&self, req: &Req) -> Cacheable<Verdict> {
        kept(if req.debug() {
            Verdict::Pass
        } else {
            Verdict::Silent
        })
    }
}

impl Timing for Everything {
    fn delay(&self, _req: &Req) -> Cacheable<Delay> {
        kept(Delay::Total(SimDuration::from_ps(2_000)))
    }
}

impl Reconcile for Everything {
    fn pending(&self, req: &Req) -> Cacheable<bool> {
        kept(req.master() == MasterId::new(1))
    }

    fn reconcile(&mut self, _req: &Request, _bus: &mut dyn Bus) {
        self.handled.push("reconcile");
    }
}

impl Target for Everything {
    fn access(&mut self, req: &Req) -> Lease<Response> {
        kept(Ok(req.addr())).into()
    }
}

impl Shape for Everything {
    fn shape(&self, req: &Req) -> Cacheable<Reshape> {
        kept(if req.kind() == AccessKind::Data {
            Reshape::Same
        } else {
            Reshape::Lanes {
                shift: 16,
                mask: 0xFFFF,
            }
        })
    }
}

impl Observe for Everything {
    fn interest(&self, req: &Req) -> Cacheable<bool> {
        kept(req.security() == Domain(0))
    }

    fn observe(&self, seen: &Seen, rec: &mut dyn Record) {
        rec.warn(if seen.response.is_ok() {
            EverythingWarning::Observed.into()
        } else {
            EverythingWarning::ObservedFault.into()
        });
    }
}

/// One capability only: every other shim falls back.
#[derive(Debug, Element)]
struct OnlyTarget;

impl Target for OnlyTarget {
    fn access(&mut self, _req: &Req) -> Lease<Response> {
        kept(Err(BusError::Denied)).into()
    }
}

/// A path element that answers nothing (a bridge): its target shim falls back.
#[derive(Debug, Element)]
struct OnlyShape;

impl Shape for OnlyShape {
    fn shape(&self, _req: &Req) -> Cacheable<Reshape> {
        kept(Reshape::Same)
    }
}

fn value<T>(answer: Option<Cacheable<T>>) -> Option<T> {
    answer.map(|c| c.value)
}

fn load() -> Request {
    Request {
        key: Key {
            addr: 0x20,
            width: Size::Word,
            kind: Kind::Load,
            attrs: Attrs {
                privilege: 0,
                security: Domain(0),
                debug: false,
                master: MasterId::new(1),
                kind: AccessKind::VectorFetch,
            },
        },
        data: None,
        at: Instant::from_ps(10),
    }
}

#[test]
fn the_probe_finds_every_implemented_capability() {
    let all = Caps {
        translate: true,
        guard: true,
        timing: true,
        reconcile: true,
        target: true,
        shape: true,
        observe: true,
    };
    assert_eq!(Everything::CAPS, all);
    let only_target = Caps {
        target: true,
        ..OFF
    };
    assert_eq!(OnlyTarget::CAPS, only_target);
    let only_shape = Caps { shape: true, ..OFF };
    assert_eq!(OnlyShape::CAPS, only_shape);
}

#[test]
fn an_element_has_a_capability_if_any_flag_is_set() {
    assert!(!OFF.any());
    let observe = Caps {
        observe: true,
        ..OFF
    };
    assert!(observe.any() && Everything::CAPS.any());
}

#[test]
fn the_shims_answer_through_the_capability_traits_and_record_what_they_read() {
    let issued = load();
    let mut e = Everything::default();
    let req = Req::new(&issued);
    assert_eq!(
        value(e.__translate(&req)),
        Some(Rewrite::To {
            addr: 0x120,
            width: Size::Word,
            data: crate::element::DataOp::Replicate
        })
    );
    assert_eq!(value(e.__guard(&req)), Some(Verdict::Silent));
    assert_eq!(
        value(e.__timing(&req)),
        Some(Delay::Total(SimDuration::from_ps(2_000)))
    );
    assert_eq!(value(e.__reconcile_pending(&req)), Some(true));
    assert_eq!(
        e.__target(&req).map(|l| l.cacheable().value),
        Some(Ok(0x20))
    );
    assert_eq!(
        value(e.__shape(&req)),
        Some(Reshape::Lanes {
            shift: 16,
            mask: 0xFFFF
        })
    );
    assert_eq!(value(e.__observe_interest(&req)), Some(true));
    let all = [
        AttrSet::WIDTH,
        AttrSet::DEBUG,
        AttrSet::MASTER,
        AttrSet::KIND,
        AttrSet::SECURITY,
    ]
    .into_iter()
    .fold(AttrSet::EMPTY, AttrSet::union);
    assert_eq!(req.recorded(), all);
}

#[test]
fn the_handler_shims_run_the_element_handlers() {
    let issued = load();
    let mut bus = MemBus::default();
    let mut e = Everything::default();
    e.__guard_refused(&issued, Verdict::Fault(BusError::Denied));
    e.__reconcile(&issued, &mut bus);
    let mut recorded = Vec::new();
    let ok = Seen {
        request: &issued,
        response: Ok(1),
    };
    e.__observe(&ok, &mut recorded);
    let fault = Seen {
        request: &issued,
        response: Err(BusError::Unmapped),
    };
    e.__observe(&fault, &mut recorded);
    assert_eq!(e.handled, ["reconcile"]);
    let observed = [
        EverythingWarning::Observed,
        EverythingWarning::ObservedFault,
    ]
    .map(crate::Warning::from);
    assert_eq!(
        recorded, observed,
        "the Observe handler records, its element unchanged"
    );
    assert_eq!(bus.accesses(), []);
}

#[test]
fn capabilities_an_element_lacks_answer_nothing_and_do_nothing() {
    let issued = load();
    let req = Req::new(&issued);
    let mut bus = MemBus::default();
    let mut e = OnlyTarget;
    assert!(e.__translate(&req).is_none());
    assert!(e.__guard(&req).is_none());
    assert!(e.__timing(&req).is_none());
    assert!(e.__reconcile_pending(&req).is_none());
    assert!(e.__shape(&req).is_none());
    assert!(e.__observe_interest(&req).is_none());
    e.__guard_refused(&issued, Verdict::Silent);
    e.__reconcile(&issued, &mut bus);
    let mut recorded: Vec<crate::Warning> = Vec::new();
    let seen = Seen {
        request: &issued,
        response: Ok(0),
    };
    e.__observe(&seen, &mut recorded);
    assert_eq!(recorded, []);
    assert_eq!(
        e.__target(&req).map(|l| l.cacheable().value),
        Some(Err(BusError::Denied))
    );
    assert!(req.recorded().is_empty() && bus.accesses().is_empty());
}

#[test]
fn an_element_without_a_target_answers_no_access() {
    let issued = load();
    let req = Req::new(&issued);
    assert!(OnlyShape.__target(&req).is_none());
    assert_eq!(value(OnlyShape.__shape(&req)), Some(Reshape::Same));
}

/// A `#[model]` module whose `Model` is a path element: Translate and Shape.
#[sim_regs_macro::model]
mod widen {
    use crate::element::{Cacheable, Req, Reshape, Rewrite, Shape, Translate, Until};

    /// A widening element.
    pub struct Widen {}

    #[derive(sim_regs_macro::Element)]
    struct Model {}

    impl Translate for Model {
        fn translate(&self, req: &Req) -> Cacheable<Rewrite> {
            Cacheable::new(
                Rewrite::To {
                    addr: req.addr() & !3,
                    width: crate::Size::Word,
                    data: crate::element::DataOp::Replicate,
                },
                Until::Forever,
            )
        }
    }

    impl Shape for Model {
        fn shape(&self, _: &Req) -> Cacheable<Reshape> {
            Cacheable::new(Reshape::Same, Until::Forever)
        }
    }
}

#[test]
fn the_probe_finds_the_capabilities_of_a_model_modules_model() {
    use crate::FrontElement;
    type Model = <widen::Widen as FrontElement>::Model;
    let caps = Caps {
        translate: true,
        shape: true,
        ..OFF
    };
    assert_eq!(<Model as Element>::CAPS, caps);
    let model = widen::Widen::default().into_model();
    let issued = load();
    let req = Req::new(&issued);
    assert!(matches!(
        value(model.__translate(&req)),
        Some(Rewrite::To {
            addr: 0x20,
            width: Size::Word,
            ..
        })
    ));
    assert_eq!(value(model.__shape(&req)), Some(Reshape::Same));
    assert_eq!(value(model.__guard(&req)), None, "no Guard");
}
