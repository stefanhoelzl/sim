//! A `#[model]` deferred writer (kept until phase 5 with GPDMA's beat engine): its `Deferral` field covers
//! bytes of memory, and the framework runs its `#[catch_up]` method at the end of a run.

use sim_machine::{Harness, Memory};
use sim_periph::SimDuration;
use sim_periph::access::Request;
use sim_periph::model::Reply;

/// Where the test places memory.
const SRAM: u32 = 0x2000_0000;

/// `COVER` (a write covers 16 bytes of `SRAM` as a destination; 0 uncovers them), `UPS` (the catch-ups so far).
macro_rules! writer_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            COVER @ 0x0 reset 0x0 { V @ 0:32 rw; }
            UPS @ 0x4 reset 0x0 { N @ 0:32 ro; }
        } }
    };
}

/// A deferred writer that counts its catch-ups.
#[sim_regs_macro::model(regs = writer_regs)]
pub mod writer {
    use sim_periph::{Bus, CatchUpRequest, Covered, Deferral, FieldWrite, State};

    /// The writer's description.
    pub struct Writer {}

    /// One master port, which the harness attaches to its interconnect: the writer reaches the bytes it covers
    /// through it.
    impl sim_periph::middleware::MasterPorts for Model {
        type Port = ();
    }

    struct Model {
        deferral: Deferral,
        ups: State<u32>,
    }

    impl Model {
        #[write(COVER.V)]
        fn cover(&mut self, req: FieldWrite<WriterCover, u32>) {
            if req.written() == 0 {
                self.deferral.clear();
            } else {
                self.deferral
                    .cover([Covered::destination(crate::SRAM..crate::SRAM + 16)]);
            }
        }

        #[read(UPS.N)]
        fn ups(&self) -> u32 {
            *self.ups
        }

        #[catch_up]
        fn catch_up(&mut self, req: CatchUpRequest, bus: &mut dyn Bus) {
            let _ = (req, bus);
            *self.ups += 1;
        }
    }
}

#[test]
fn a_deferred_writer_catches_up_at_the_end_of_a_run_while_it_covers_bytes() {
    let mut h = Harness::default()
        .at(0, writer::Writer::default())
        .at(SRAM, Memory::new(0x1000))
        .build()
        .expect("the harness builds");
    h.advance(SimDuration::from_ps(10));
    assert_eq!(
        h.access(Request::read(0x4)),
        Reply::ok(0),
        "nothing covered: no catch-up"
    );
    h.access(Request::write(0x0, 1));
    h.advance(SimDuration::from_ps(10));
    assert_eq!(
        h.access(Request::read(0x4)),
        Reply::ok(2),
        "the covering writer caught up at the end of each run: the write's and the advance's"
    );
    h.access(Request::write(0x0, 0));
    h.advance(SimDuration::from_ps(10));
    let after = h.access(Request::read(0x4));
    h.advance(SimDuration::from_ps(10));
    assert_eq!(
        h.access(Request::read(0x4)),
        after,
        "uncovered: no further catch-up"
    );
}
