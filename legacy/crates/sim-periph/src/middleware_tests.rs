//! Unit tests of the middleware traits: their default steps and the blanket implementation.

use super::*;
use crate::BusError;
use crate::access::{Neutral, Way};

/// Middleware with neither step written.
struct Silent;

impl MemoryAccessMiddleware<Neutral> for Silent {
    type Position = ();
}

/// Acting middleware with neither step written.
struct SilentMut;

impl MemoryAccessMiddlewareMut<Neutral> for SilentMut {
    type Position = ();
}

/// Pure middleware that answers every request with its value, and turns every reply into an error.
struct Answers(u32);

impl MemoryAccessMiddleware<Neutral> for Answers {
    type Position = ();

    fn request(&self, (): (), _req: &Request<Neutral>) -> Route<Neutral> {
        Route::answer(Reply::ok(self.0))
    }

    fn response(
        &self,
        (): (),
        _req: &Request<Neutral>,
        _reply: Reply<u32, BusError>,
    ) -> Reply<u32, BusError> {
        Reply::err(BusError::Denied)
    }
}

/// Whether `route` passes the request on unchanged, with no range.
fn passes(route: Route<Neutral>) -> bool {
    matches!(route.into_parts(), (Way::Pass, None))
}

#[test]
fn default_steps_pass() {
    let req = Request::read(0x10);
    assert!(passes(MemoryAccessMiddleware::request(&Silent, (), &req)));
    assert_eq!(
        MemoryAccessMiddleware::response(&Silent, (), &req, Reply::ok(7)),
        Reply::ok(7)
    );
    let (mut warnings, mut m) = (Vec::new(), SilentMut);
    let fx = &mut Effects::new(&mut warnings);
    assert!(passes(MemoryAccessMiddlewareMut::request(
        &mut m,
        fx,
        (),
        &req
    )));
    assert_eq!(
        MemoryAccessMiddlewareMut::response(&mut m, fx, (), &req, Reply::err(BusError::Unmapped)),
        Reply::err(BusError::Unmapped)
    );
}

#[test]
fn the_blanket_implementation_serves_the_mut_trait() {
    let (mut warnings, mut m) = (Vec::new(), Answers(5));
    let fx = &mut Effects::new(&mut warnings);
    let req = Request::write(0x20, 1);
    let (way, within) = MemoryAccessMiddlewareMut::request(&mut m, fx, (), &req).into_parts();
    assert!(
        matches!(way, Way::Answer(r) if r == Reply::ok(5)),
        "{way:?}"
    );
    assert_eq!(within, None);
    assert_eq!(
        MemoryAccessMiddlewareMut::response(&mut m, fx, (), &req, Reply::ok(1)),
        Reply::err(BusError::Denied)
    );
    // The blanket's steps are the pure ones also for a middleware whose steps are the defaults.
    let mut silent = Silent;
    assert!(passes(MemoryAccessMiddlewareMut::request(
        &mut silent,
        fx,
        (),
        &req
    )));
}

/// A middleware model at one position that writes no step.
#[sim_regs_macro::model]
mod quiet {
    use crate::access::Neutral;
    use crate::middleware::MemoryAccessMiddleware;

    /// A quiet middleware.
    pub struct Quiet {}

    struct Model {}

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();
    }
}

/// An acting middleware model at two positions that writes its response step, and a master with two ports.
#[sim_regs_macro::model]
mod tally {
    use crate::BusError;
    use crate::State;
    use crate::access::{Neutral, Request};
    use crate::middleware::{MasterPorts, MemoryAccessMiddlewareMut};
    use crate::model::{Effects, Reply};
    use sim_regs_macro::PortIndex;

    /// A tally of replies.
    pub struct Tally {}

    #[derive(PortIndex)]
    #[expect(
        unreachable_pub,
        reason = "the position type of `pub struct Model`, in a private test module"
    )]
    pub enum Side {
        Front,
        FlashObserver,
    }

    #[derive(PortIndex)]
    #[expect(
        unreachable_pub,
        reason = "the port type of `pub struct Model`, in a private test module"
    )]
    pub enum Lane {
        A,
        B,
    }

    struct Model {
        seen: State<u32>,
    }

    impl Model {
        #[position]
        pub fn front(&self) -> Side {
            Side::Front
        }

        #[position]
        pub fn flash_observer(&self) -> Side {
            Side::FlashObserver
        }
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = Side;

        fn response(
            &mut self,
            _fx: &mut Effects,
            _pos: Side,
            _req: &Request<Neutral>,
            reply: Reply<u32, BusError>,
        ) -> Reply<u32, BusError> {
            *self.seen += 1;
            reply
        }
    }

    impl MasterPorts for Model {
        type Port = Lane;
    }
}

/// A gate in front of two peripherals, whose position handles are named apart from its variants (memory-access.md
/// "Positions").
#[sim_regs_macro::model]
mod gate {
    use crate::access::Neutral;
    use crate::middleware::MemoryAccessMiddleware;
    use sim_regs_macro::PortIndex;

    /// The gate.
    pub struct Gate {}

    #[derive(PortIndex)]
    #[expect(
        unreachable_pub,
        reason = "the position type of `pub struct Model`, in a private test module"
    )]
    pub enum BusGate {
        Usart1,
        Tim2,
    }

    struct Model {}

    impl Model {
        #[position]
        pub fn usart1_bus(&self) -> BusGate {
            BusGate::Usart1
        }

        #[position]
        pub fn tim2_bus(&self) -> BusGate {
            BusGate::Tim2
        }
    }

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = BusGate;
    }
}

#[test]
fn a_declared_position_fn_is_its_handle() {
    let gate = gate::Gate::default();
    let (usart1, tim2) = (gate.usart1_bus(), gate.tim2_bus());
    assert_eq!(usart1.position(), gate::BusGate::Usart1);
    assert_eq!(tim2.position(), gate::BusGate::Tim2);
    assert_eq!(usart1.part(), tim2.part());
}

#[test]
fn the_response_flag_follows_a_written_response() {
    use crate::describe::ResponseStep;
    let tally = tally::Tally::default();
    assert_eq!(tally.front().response(), ResponseStep::Written);
    assert_eq!(tally.flash_observer().response(), ResponseStep::Written);
    assert_eq!(
        quiet::Quiet::default().middleware().response(),
        ResponseStep::Default
    );
}

#[test]
fn a_position_handle_carries_its_part_and_position() {
    let (tally, other) = (tally::Tally::default(), tally::Tally::default());
    let (front, observer) = (tally.front(), tally.flash_observer().clone());
    assert_eq!(front.position(), tally::Side::Front);
    assert_eq!(observer.position(), tally::Side::FlashObserver);
    assert_eq!(front.part(), observer.part());
    assert_ne!(front.part(), other.front().part());
    let quiet = quiet::Quiet::default().middleware();
    assert_eq!(quiet.position(), ());
    assert_eq!(
        format!("{observer:?}"),
        "MiddlewareHandle { part: \"sim_periph::middleware::tests::tally::Tally\", position: FlashObserver, \
         response: Written }"
    );
}

#[test]
fn a_port_handle_carries_its_part_and_port() {
    let (tally, other) = (tally::Tally::default(), tally::Tally::default());
    let b = tally.port(tally::Lane::B);
    assert_eq!(b.port(), tally::Lane::B);
    assert_eq!(b.part(), tally.port(tally::Lane::A).part());
    assert_ne!(b.part(), other.port(tally::Lane::B).part());
}

/// A step is `Send` (a host may run its machine on any one thread).
#[test]
fn a_step_is_send() {
    use crate::describe::ResponseStep;
    use crate::walk::{Step, middleware};
    fn send<T: Send>(t: T) -> T {
        t
    }
    let step = Step::new(
        0,
        ResponseStep::Default,
        middleware::<SilentMut, Neutral, Neutral>(()),
    );
    drop(send(step));
}
