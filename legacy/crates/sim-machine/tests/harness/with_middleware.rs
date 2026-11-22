//! The test core on the harness's interconnect (testing.md "Several models and memory").
//!
//! `.with(range, middleware)` puts a middleware position in front of the placed parts in `range`, and the test core's
//! accesses pass it with their master port. A middleware's timed answer, and a register's timed answer behind
//! middleware, time the access: it completes after a latency at its instant, and a stall repeats it (memory-access.md
//! "Replies and latency").

use sim_machine::{BuildError, Harness, Memory, TestPort};
use sim_periph::access::Request;
use sim_periph::model::Reply;
use sim_periph::{Freq, Instant, Size};

use lag::Lag;
use reader::Reader;
use spy::Spy;
use timed::Timed;
use toll::Toll;
use widen::Widen;

/// Where the tests place memory.
const SRAM: u32 = 0x2000_0000;
/// Where the tests place `Timed`, and its registers.
const TIMED: u32 = 0x4000_0000;
const AFTER: u32 = TIMED;
const STALL: u32 = TIMED + 0x4;

const fn ns(v: u64) -> Instant {
    Instant::from_ps(v * 1_000)
}

/// Acting middleware: keeps the master port of each access it sees, in order.
#[sim_regs_macro::model]
pub mod spy {
    use sim_machine::Harness;
    use sim_periph::State;
    use sim_periph::access::{MasterPort, Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::Effects;

    /// The spy's description.
    pub struct Spy {}

    struct Model {
        seen: State<Vec<MasterPort>>,
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(
            &mut self,
            _: &mut Effects<'_>,
            (): (),
            req: &Request<Neutral>,
        ) -> Route<Neutral> {
            self.seen.push(req.master());
            Route::pass()
        }
    }

    /// The master ports of the accesses the spy in `h` saw.
    #[must_use]
    pub fn seen(h: &Harness) -> Vec<MasterPort> {
        h.inspect(|m: &Model| m.seen.to_vec())
    }
}

/// Acting middleware in front of a memory: it answers a write after two edges of `clk`, and holds a read until 1 us,
/// then passes it.
#[sim_regs_macro::model]
pub mod toll {
    use sim_periph::access::{Kind, Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::{Effects, Reply};
    use sim_periph::time::{Latency, Seek, Step};
    use sim_periph::{Clock, Instant, Polled};

    /// The toll's description.
    pub struct Toll {}

    struct Model {
        pub clk: Polled<Clock>,
    }

    impl Model {
        /// Open from 1 us.
        fn open() -> impl Seek<Value = bool> {
            Step::now(false).then_at(Instant::from_ps(1_000_000), true)
        }
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(
            &mut self,
            fx: &mut Effects<'_>,
            (): (),
            req: &Request<Neutral>,
        ) -> Route<Neutral> {
            if req.kind() == Kind::Write {
                return Route::answer(Reply::ok(0).after(Latency::edges(&*self.clk, 2)));
            }
            if fx.value(&Self::open()) {
                Route::pass()
            } else {
                Route::answer(Reply::stall_until(&Self::open(), true))
            }
        }
    }
}

/// Acting middleware: passes every access after two edges of its clock `clk`.
#[sim_regs_macro::model]
pub mod lag {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::Effects;
    use sim_periph::time::Latency;
    use sim_periph::{Clock, Polled};

    /// The lag's description.
    pub struct Lag {}

    struct Model {
        pub clk: Polled<Clock>,
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(&mut self, _: &mut Effects<'_>, (): (), _: &Request<Neutral>) -> Route<Neutral> {
            Route::pass().after(Latency::edges(&*self.clk, 2))
        }
    }
}

/// `AFTER` (a read answered after three edges of `bus`) and `STALL` (a read stalled until 1 us), each reading
/// [`timed::VALUE`].
macro_rules! timed_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            AFTER @ 0x0 reset 0x0 { V @ 0:32 ro; }
            STALL @ 0x4 reset 0x0 { V @ 0:32 ro; }
        } }
    };
}

/// A peripheral whose reads answer with a latency or a stall.
#[sim_regs_macro::model(regs = timed_regs)]
pub mod timed {
    use sim_periph::model::Reply;
    use sim_periph::time::{Latency, Now, Seek, Step};
    use sim_periph::{BusError, Clock, Instant, Polled};

    /// The value both registers read.
    pub const VALUE: u32 = 0x1234_5678;

    /// The description.
    pub struct Timed {}

    struct Model {
        pub bus: Polled<Clock>,
    }

    impl Model {
        /// Busy until 1 us.
        fn busy() -> impl Seek<Value = bool> {
            Step::now(true).then_at(Instant::from_ps(1_000_000), false)
        }

        #[read(AFTER)]
        fn after(&self) -> Reply<u32, BusError> {
            Reply::ok(VALUE).after(Latency::edges(&*self.bus, 3))
        }

        #[read(STALL)]
        fn stall(&self) -> Reply<u32, BusError> {
            if Now::default().value(&Self::busy()) {
                return Reply::stall_until(&Self::busy(), false);
            }
            Reply::ok(VALUE)
        }
    }
}

/// Middleware whose response step reads the reply from 1 us on (a stall before then has no value to read): it keeps
/// the last value or error it read, and passes the reply on unchanged. Before 1 us it writes nothing, so its place
/// skips it until the timeline it read changes.
#[sim_regs_macro::model]
pub mod reader {
    use sim_machine::Harness;
    use sim_periph::access::{Neutral, Request};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::{Effects, Reply};
    use sim_periph::time::Step;
    use sim_periph::{BusError, Instant, State};

    /// The reader's description.
    pub struct Reader {}

    struct Model {
        read: State<Option<Result<u32, BusError>>>,
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn response(
            &mut self,
            fx: &mut Effects<'_>,
            (): (),
            _: &Request<Neutral>,
            reply: Reply<u32, BusError>,
        ) -> Reply<u32, BusError> {
            if fx.value(&Step::now(false).then_at(Instant::from_ps(1_000_000), true)) {
                *self.read = Some(reply.into_result());
            }
            reply
        }
    }

    /// The last value or error the reader in `h` read.
    #[must_use]
    pub fn read(h: &Harness) -> Option<Result<u32, BusError>> {
        h.inspect(|m: &Model| *m.read)
    }
}

/// Pure middleware that widens a narrow access to the word that holds it.
#[sim_regs_macro::model]
pub mod widen {
    use sim_periph::Size;
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;

    /// The widener's description.
    pub struct Widen {}

    struct Model {}

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        fn request(&self, (): (), req: &Request<Neutral>) -> Route<Neutral> {
            if req.size() == Size::Word {
                return Route::pass();
            }
            Route::forward(
                req.with_addr(req.addr() & !3)
                    .with_size(Size::Word, u32::MAX),
            )
        }
    }
}

#[test]
fn a_with_middleware_sees_the_test_core_accesses() {
    let spy = Spy::default();
    let front = spy.middleware();
    let mut h = Harness::default()
        .at(SRAM, Memory::new(0x10))
        .at(SRAM + 0x10, Memory::new(0x10))
        .with(SRAM..SRAM + 0x10, front)
        .join(spy)
        .build()
        .expect("the harness builds");
    assert_eq!(h.access(Request::write(SRAM + 4, 7)), Reply::ok(0));
    assert_eq!(
        h.on(TestPort::P1).access(Request::read(SRAM + 4)),
        Reply::ok(7)
    );
    assert_eq!(h.access(Request::read(SRAM + 0x14)), Reply::ok(0));
    let (p0, p1) = (h.port(TestPort::P0), h.port(TestPort::P1));
    assert_eq!(
        spy::seen(&h),
        [p0, p1],
        "the accesses to the part in its range, with their ports"
    );
}

/// A write the toll answers after two edges of its 25 MHz clock completes at the second edge, 80 ns; a read it holds
/// until 1 us repeats there and reads the memory.
#[test]
fn a_with_middleware_answering_after_or_stall_times_the_access() {
    let toll = Toll::default();
    let (front, clk) = (toll.middleware(), toll.clk());
    let mut h = Harness::default()
        .at(SRAM, Memory::new(0x10))
        .with(SRAM..SRAM + 0x10, front)
        .join(toll)
        .build()
        .expect("the harness builds");
    h.clock(&clk, Freq::hz(25_000_000).ok());
    assert_eq!(h.access(Request::write(SRAM, 7)), Reply::ok(0));
    assert_eq!(h.now(), ns(80), "the second edge");
    assert_eq!(
        h.access(Request::read(SRAM)),
        Reply::ok(0),
        "the toll kept the write"
    );
    assert_eq!(h.now(), ns(1_000), "the repeat");
    let served: Vec<_> = h
        .accesses(SRAM..SRAM + 0x10)
        .iter()
        .map(|a| (a.at, a.value))
        .collect();
    assert_eq!(
        served,
        [(ns(1_000), None)],
        "the repeat alone reached the memory"
    );
}

/// A harness of `Timed` at `TIMED`, its bus clock at 25 MHz from 0 (an edge every 40 ns), with `with` in front.
fn timed(with: impl FnOnce(sim_machine::HarnessBuilder) -> sim_machine::HarnessBuilder) -> Harness {
    let timed = Timed::default();
    let bus = timed.bus();
    let mut h = with(Harness::default().at(TIMED, timed))
        .build()
        .expect("the harness builds");
    h.clock(&bus, Freq::hz(25_000_000).ok());
    h
}

/// `AFTER` read at 1 us completes at the third edge after it, 1120 ns: the reader in front reads its value, not the
/// marker of a timed answer, and a byte read the widener forwards as a word keeps its lane.
#[test]
fn a_timed_register_behind_a_middleware_keeps_its_timing_after() {
    let reader = Reader::default();
    let front = reader.middleware();
    let mut h = timed(|b| b.with(TIMED..TIMED + 8, front).join(reader));
    h.advance_to(ns(1_000));
    assert_eq!(h.access(Request::read(AFTER)), Reply::ok(timed::VALUE));
    assert_eq!(h.now(), ns(1_120), "the third edge after 1 us");
    assert_eq!(
        reader::read(&h),
        Some(Ok(timed::VALUE)),
        "the reader read the value"
    );
    let widen = Widen::default();
    let front = widen.middleware();
    let mut h = timed(|b| b.with(TIMED..TIMED + 8, front).join(widen));
    h.advance_to(ns(1_000));
    let byte = Request::read(AFTER + 1).with_size(Size::Byte, Size::Byte.lanes_at(AFTER + 1));
    assert_eq!(h.access(byte), Reply::ok(0x56), "lane 1 of the word");
    assert_eq!(
        h.now(),
        ns(1_120),
        "the widened read completes at its answer's instant"
    );
}

/// `STALL` read at 0 repeats at 1 us, where it answers: the reader in front, which passes the stall on, reads the
/// repeat's value, and a byte read the widener forwards repeats too and keeps its lane.
#[test]
fn a_timed_register_behind_a_middleware_repeats_its_stall() {
    let reader = Reader::default();
    let front = reader.middleware();
    let mut h = timed(|b| b.with(TIMED..TIMED + 8, front).join(reader));
    assert_eq!(h.access(Request::read(STALL)), Reply::ok(timed::VALUE));
    assert_eq!(h.now(), ns(1_000), "the repeat at 1 us");
    assert_eq!(
        reader::read(&h),
        Some(Ok(timed::VALUE)),
        "the repeat's value"
    );
    let widen = Widen::default();
    let front = widen.middleware();
    let mut h = timed(|b| b.with(TIMED..TIMED + 8, front).join(widen));
    let byte = Request::read(STALL + 2).with_size(Size::Byte, Size::Byte.lanes_at(STALL + 2));
    assert_eq!(h.access(byte), Reply::ok(0x34), "lane 2 of the word");
    assert_eq!(h.now(), ns(1_000), "the widened read repeats at 1 us");
}

/// A middleware range that covers a placed part only partly is refused: an access outside it would pass the
/// middleware.
#[test]
fn a_with_range_that_cuts_a_placed_part_is_refused() {
    let spy = Spy::default();
    let front = spy.middleware();
    let e = Harness::default()
        .at(SRAM, Memory::new(0x10))
        .at(SRAM + 0x10, Memory::new(0x10))
        .with(SRAM..SRAM + 0x18, front)
        .join(spy)
        .build()
        .map(|_| ());
    let why = format!(
        "memory2 (only partly in the middleware range {:#x?})",
        SRAM..SRAM + 0x18
    );
    assert_eq!(e, Err(BuildError::Placement(why)));
}

/// A middleware range that meets no placed part is refused: the middleware would sit in front of nothing.
#[test]
fn a_with_range_that_meets_no_placed_part_is_refused() {
    let spy = Spy::default();
    let front = spy.middleware();
    let e = Harness::default()
        .at(SRAM, Memory::new(0x10))
        .with(SRAM + 0x10..SRAM + 0x20, front)
        .join(spy)
        .build()
        .map(|_| ());
    let why = format!(
        "the middleware range {:#x?} (no placed part in it)",
        SRAM + 0x10..SRAM + 0x20
    );
    assert_eq!(e, Err(BuildError::Placement(why)));
}

/// An access the lag passes after two edges of its 25 MHz clock (an edge every 40 ns from 0) reaches the memory at
/// the second edge and completes there with the memory's answer: the write at 0 at 80 ns, the read at 80 ns at
/// 160 ns (memory-access.md "Replies and latency").
#[test]
fn a_with_middleware_passing_after_a_latency_reaches_the_memory_at_its_end() {
    let lag = Lag::default();
    let (front, clk) = (lag.middleware(), lag.clk());
    let mut h = Harness::default()
        .at(SRAM, Memory::new(0x10))
        .with(SRAM..SRAM + 0x10, front)
        .join(lag)
        .build()
        .expect("the harness builds");
    h.clock(&clk, Freq::hz(25_000_000).ok());
    assert_eq!(h.access(Request::write(SRAM + 4, 5)), Reply::ok(0));
    assert_eq!(h.now(), ns(80), "the write's second edge");
    assert_eq!(h.access(Request::read(SRAM + 4)), Reply::ok(5));
    assert_eq!(h.now(), ns(160), "the read's second edge");
    let served: Vec<_> = h
        .accesses(SRAM..SRAM + 0x10)
        .iter()
        .map(|a| (a.at, a.value))
        .collect();
    assert_eq!(
        served,
        [(ns(80), Some(5)), (ns(160), None)],
        "the memory answers at the lag's end"
    );
}
