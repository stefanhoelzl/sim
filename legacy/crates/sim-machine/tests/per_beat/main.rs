//! The harness's `.per_beat()`, the reference configuration of a deferred writer (testing.md "Concepts"):
//! the default asks the writer to catch up in bulk (`CatchUpRequest::batch`), and `.per_beat()` asks it to catch up
//! one beat at a time, at the same catch-ups.

use sim_machine::{Harness, HarnessBuilder, Memory};
use sim_periph::SimDuration;
use sim_periph::access::Request;
use sim_periph::model::Reply;

/// Where the test places memory.
const SRAM: u32 = 0x2000_0000;

/// `COVER` (a write covers 16 bytes of `SRAM` as a destination), `ASKED` (bit 0 once a catch-up was asked to batch,
/// bit 1 once one wasn't), `UPS` (the catch-ups so far).
macro_rules! writer_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            COVER @ 0x0 reset 0x0 { V @ 0:32 rw; }
            ASKED @ 0x4 reset 0x0 { N @ 0:32 ro; }
            UPS @ 0x8 reset 0x0 { N @ 0:32 ro; }
        } }
    };
}

/// A deferred writer that notes how the framework asks it to catch up.
#[sim_regs_macro::model(regs = writer_regs)]
pub mod writer {
    use sim_periph::{Bus, CatchUpRequest, Covered, Deferral, State};

    /// The writer's description.
    pub struct Writer {}

    /// One master port, which the harness attaches to its interconnect: the writer reaches the bytes it covers
    /// through it.
    impl sim_periph::middleware::MasterPorts for Model {
        type Port = ();
    }

    struct Model {
        deferral: Deferral,
        asked: State<u32>,
        ups: State<u32>,
    }

    impl Model {
        #[write(COVER.V)]
        fn cover(&mut self) {
            self.deferral
                .cover([Covered::destination(crate::SRAM..crate::SRAM + 16)]);
        }

        #[read(ASKED.N)]
        fn asked(&self) -> u32 {
            *self.asked
        }

        #[read(UPS.N)]
        fn ups(&self) -> u32 {
            *self.ups
        }

        #[catch_up]
        fn catch_up(&mut self, req: CatchUpRequest, _: &mut dyn Bus) {
            *self.asked |= if req.batch { 1 } else { 2 };
            *self.ups += 1;
        }
    }
}

/// The writer at 0 and memory at `SRAM`.
fn setup() -> HarnessBuilder {
    Harness::default()
        .at(0, writer::Writer::default())
        .at(SRAM, Memory::new(0x1000))
}

/// The script: cover, run, and read the writer's catch-ups so far and how it was asked.
fn script(h: &mut Harness) -> [Reply<u32, sim_periph::BusError>; 2] {
    h.access(Request::write(0x0, 1));
    h.advance(SimDuration::from_ps(10));
    let ups = h.access(Request::read(0x8));
    [ups, h.access(Request::read(0x4))]
}

/// Two catch-ups in either configuration, one at the end of each run (the write's and the advance's).
#[test]
fn per_beat_catches_up_one_beat_at_a_time_and_the_default_in_bulk() {
    let mut bulk = setup().build().expect("the harness builds");
    let mut reference = setup().per_beat().build().expect("the harness builds");
    assert_eq!(
        script(&mut bulk),
        [Reply::ok(2), Reply::ok(1)],
        "the default batches"
    );
    assert_eq!(
        script(&mut reference),
        [Reply::ok(2), Reply::ok(2)],
        "per_beat: one beat at a time"
    );
}
