//! A change of a polled sampling clock moves the samplings on it and books the timer: a sampled input whose
//! clock doubles before its edge samples at the new clock's edge, and one whose clock stops waits for the restart.

use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::model::Reply;
use sim_periph::{Freq, Instant, SimDuration};

/// The registers of `Taker`: `AT.NS` (the instant of the last reaction to `trg`, in ns), `N.V` (the reactions).
macro_rules! taker_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            AT @ 0x0 reset 0x0 { NS @ 0:32 ro; }
            N @ 0x4 reset 0x0 { V @ 0:8 ro; }
        } }
    };
}

/// A taker of `trg`, sampled on the polled clock `clk`.
#[sim_regs_macro::model(regs = taker_regs)]
pub mod taker {
    use sim_periph::time::Stamp;
    use sim_periph::{Clock, Polled, Sampled, State};

    /// The taker's description.
    pub struct Taker {}

    struct Model {
        pub clk: Polled<Clock>,
        #[sampled(clock = *self.clk)]
        pub trg: Sampled<bool>,
        took: Stamp,
        reactions: State<u8>,
    }

    impl Model {
        #[on(trg)]
        fn took(&mut self) {
            self.took.record();
            *self.reactions += 1;
        }

        #[read(AT.NS)]
        fn at(&self) -> u32 {
            let ns = (*self.took).map_or(0, |t| t.as_ps() / 1_000);
            u32::try_from(ns).unwrap_or(u32::MAX)
        }

        #[read(N.V)]
        fn reactions(&self) -> u8 {
            *self.reactions
        }
    }
}

use taker::Taker;

const AT: u32 = 0x0;
const N: u32 = 0x4;

fn ns(v: u64) -> Instant {
    Instant::from_ps(v * 1_000)
}

/// A harness on a taker whose clock runs at 10 MHz from 0, its edges at 100 ns, 200 ns, ..., with the handles of
/// `clk` and `trg`.
fn taker() -> (
    Harness,
    sim_periph::describe::InputHandle<Taker, sim_periph::Clock>,
    sim_periph::describe::InputHandle<Taker, bool>,
) {
    let taker = Taker::default();
    let (clk, trg) = (taker.clk(), taker.trg());
    let mut h = Harness::of(taker).expect("the harness builds");
    h.clock(&clk, Freq::hz(10_000_000).ok());
    (h, clk, trg)
}

#[test]
fn a_sampling_whose_clock_doubles_before_its_edge_comes_at_the_new_clock_s_edge() {
    let (mut h, clk, trg) = taker();
    h.advance_to(ns(120));
    h.drive(&trg, true);
    h.advance_to(ns(130));
    h.clock(&clk, Freq::hz(20_000_000).ok());
    h.advance(SimDuration::from_ps(200_000));
    assert_eq!(h.access(Request::read(N)), Reply::ok(1));
    assert_eq!(
        h.access(Request::read(AT)),
        Reply::ok(180),
        "the first edge of the new grid after 130 ns, not the old 200 ns"
    );
}

#[test]
fn a_sampling_whose_clock_stops_waits_for_the_restart() {
    let (mut h, clk, trg) = taker();
    h.advance_to(ns(120));
    h.drive(&trg, true);
    h.advance_to(ns(150));
    h.clock(&clk, None);
    h.advance_to(ns(400));
    assert_eq!(
        h.access(Request::read(N)),
        Reply::ok(0),
        "no sampling while the clock stands"
    );
    h.clock(&clk, Freq::hz(10_000_000).ok());
    h.advance(SimDuration::from_ps(300_000));
    assert_eq!(h.access(Request::read(N)), Reply::ok(1));
    assert_eq!(
        h.access(Request::read(AT)),
        Reply::ok(500),
        "one period after the restart"
    );
}
