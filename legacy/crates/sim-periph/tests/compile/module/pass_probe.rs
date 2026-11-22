// The trait probe on stable Rust: on a concrete element, the derive's consts say which capability traits it
// implements (checked at compile time) and its shims call exactly those traits (checked at run time); a `#[model]`
// module's `Model` is an element too, whose description is then the path element (`FrontElement`).
use sim_periph::__private::{Caps, Element};
use sim_periph::FrontElement;
use sim_periph::element::{
    AttrSet, Attrs, Cacheable, Domain, Key, Kind, Lease, Observe, Reconcile, Record, Req, Request, Reshape, Rewrite,
    Seen, Shape, Target, Translate, Until, Verdict,
};
use sim_periph::{AccessKind, Bus, BusError, Instant, MasterId, MemBus, Response, Size, Warning};
use sim_regs_macro::{Element, ModelWarning};

#[derive(ModelWarning)]
enum FilterWarning {
    Seen,
}

fn forever<T>(value: T) -> Cacheable<T> {
    Cacheable { value, until: Until::Forever, within: None }
}

// A security filter as a `#[model]` path element: a Guard with a refusal handler, and a Timing, on its `Model`;
// its description is the element.
#[sim_regs_macro::model]
mod filter {
    use sim_periph::element::{Cacheable, Delay, Guard, Req, Request, Timing, Until, Verdict};
    use sim_periph::{BusError, Level, Polled, SimDuration, State};
    use sim_regs_macro::Element;

    /// A filter.
    pub struct Filter {}

    #[derive(Element)]
    struct Model {
        pub enable: Polled<Level>,
        refused: State<u32>,
    }

    impl Guard for Model {
        fn check(&self, req: &Req) -> Cacheable<Verdict> {
            let value = if req.privilege() == 0 { Verdict::Pass } else { Verdict::Fault(BusError::Denied) };
            Cacheable { value, until: Until::Change, within: Some(0..0x400) }
        }

        fn refused(&mut self, _req: &Request, _verdict: Verdict) {
            *self.refused += 1;
        }
    }

    impl Timing for Model {
        fn delay(&self, _req: &Req) -> Cacheable<Delay> {
            super::forever(Delay::Add(SimDuration::from_ps(1_000)))
        }
    }

    /// The refusals so far.
    pub(super) fn refused(model: &Model) -> u32 {
        *model.refused
    }
}

// A pure path element (no model): Translate and Shape only.
#[derive(Debug, Element)]
struct Bridge;

impl Translate for Bridge {
    fn translate(&self, req: &Req) -> Cacheable<Rewrite> {
        let _ = req.width();
        forever(Rewrite::Same)
    }
}

impl Shape for Bridge {
    fn shape(&self, _req: &Req) -> Cacheable<Reshape> {
        forever(Reshape::Lanes { shift: 8, mask: 0xFF })
    }
}

// The other three capabilities.
#[derive(Debug, Default, Element)]
struct Memory {
    caught_up: u32,
}

impl Reconcile for Memory {
    fn pending(&self, _req: &Req) -> Cacheable<bool> {
        forever(true)
    }

    fn reconcile(&mut self, _req: &Request, _bus: &mut dyn Bus) {
        self.caught_up += 1;
    }
}

impl Target for Memory {
    fn access(&mut self, _req: &Req) -> Lease<Response> {
        forever(Ok(0x5A)).into()
    }
}

impl Observe for Memory {
    fn interest(&self, _req: &Req) -> Cacheable<bool> {
        forever(false)
    }

    fn observe(&self, _seen: &Seen, rec: &mut dyn Record) {
        rec.warn(FilterWarning::Seen.into());
    }
}

/// The model of path element `E`.
type ModelOf<E> = <E as FrontElement>::Model;

// The probe's consts resolve at compile time.
const _: () = {
    assert!(matches!(
        <ModelOf<filter::Filter> as Element>::CAPS,
        Caps {
            guard: true, timing: true,
            translate: false, reconcile: false, target: false, shape: false, observe: false,
        }
    ));
    assert!(matches!(
        Bridge::CAPS,
        Caps {
            translate: true, shape: true,
            guard: false, timing: false, reconcile: false, target: false, observe: false,
        }
    ));
    assert!(matches!(
        Memory::CAPS,
        Caps {
            reconcile: true, target: true, observe: true,
            translate: false, guard: false, timing: false, shape: false,
        }
    ));
};

fn main() {
    let issued = Request {
        key: Key {
            addr: 0x10,
            width: Size::Word,
            kind: Kind::Load,
            attrs: Attrs {
                privilege: 1,
                security: Domain(0),
                debug: false,
                master: MasterId::new(0),
                kind: AccessKind::Data,
            },
        },
        data: None,
        at: Instant::from_ps(0),
    };
    let req = Req::new(&issued);
    let mut bus = MemBus::default();

    // Filter: the description creates the model its slot holds; its two traits answer through the shims, the five
    // others are off.
    let mut filter: ModelOf<filter::Filter> = filter::Filter::default().into_model();
    let verdict = filter.__guard(&req).map(|c| c.value);
    assert_eq!(verdict, Some(Verdict::Fault(BusError::Denied)));
    assert_eq!(req.recorded(), AttrSet::PRIVILEGE);
    filter.__guard_refused(&issued, Verdict::Silent);
    assert_eq!(filter::refused(&filter), 1);
    assert!(filter.__timing(&req).is_some());
    assert!(filter.__translate(&req).is_none() && filter.__shape(&req).is_none());
    assert!(filter.__reconcile_pending(&req).is_none() && filter.__target(&req).is_none());
    assert!(filter.__observe_interest(&req).is_none());

    // Bridge: Translate and Shape; the handlers of capabilities it lacks do nothing.
    let mut bridge = Bridge;
    assert_eq!(bridge.__translate(&req).map(|c| c.value), Some(Rewrite::Same));
    assert!(bridge.__shape(&req).is_some() && bridge.__guard(&req).is_none());
    bridge.__guard_refused(&issued, Verdict::Silent);
    bridge.__reconcile(&issued, &mut bus);

    // Memory: Reconcile, Target, Observe; the handlers run the traits.
    let mut memory = Memory::default();
    assert_eq!(memory.__reconcile_pending(&req).map(|c| c.value), Some(true));
    memory.__reconcile(&issued, &mut bus);
    let answer = memory.__target(&req).map(|lease| lease.cacheable().value);
    assert_eq!(answer, Some(Ok(0x5A)));
    assert_eq!(memory.__observe_interest(&req).map(|c| c.value), Some(false));
    let mut recorded = Vec::new();
    memory.__observe(&Seen { request: &issued, response: Ok(0) }, &mut recorded);
    assert_eq!((memory.caught_up, recorded.len()), (1, 1));
    filter.__observe(&Seen { request: &issued, response: Ok(0) }, &mut recorded);
    assert_eq!(recorded, [Warning::from(FilterWarning::Seen)], "the filter has no Observe");
}
