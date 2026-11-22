//! The routed path of the CPU's MMIO accesses (mmio.md "The routed path", "Block end"): its block-end rule (a
//! routed access that is not pure ends the block iff a handler made something due before the run's deadline,
//! `Agenda::wake`) keeps the first lowering of a timer's key where one instruction lowers it below the deadline
//! and raises it again.

use sim_machine::{EngineConfig, Handle};

use crate::support::{A, LOOPS, STM_REARM, Testbed, testbed_with, us};

use rearmer::Rearmer;

/// Where the rearmer sits (the firmware's `REARMER`).
const REARMER: u32 = 0x4000_3400;

/// `ARM` (0x0), `AGAIN` (0x4), `FIRED` (0x8); values in the model's cells.
macro_rules! rearmer_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            ARM @ 0x0 reset 0x0 { V @ 0:32 rw; }
            AGAIN @ 0x4 reset 0x0 { V @ 0:32 rw; }
            FIRED @ 0x8 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A device with one timer that `ARM` (offset 0) and `AGAIN` (offset 4) both (re)start, after the written number of
/// ns, and a pure-read register `FIRED` (offset 8: the timer's expiries).
#[sim_regs_macro::model(regs = rearmer_regs, unmapped = Fault)]
mod rearmer {
    use sim_periph::time::{Stamp, Step};
    use sim_periph::{FieldWrite, State};

    use crate::support::ns;

    /// The rearmer's description.
    pub struct Rearmer {}

    struct Model {
        fired: State<u32>,
        alarm: Stamp,
    }

    impl Model {
        #[on(Step::events(&self.alarm))]
        fn alarm(&mut self) {
            *self.fired += 1;
        }

        #[write(ARM.V)]
        fn armed(&mut self, req: FieldWrite<RearmerArm, u32>) {
            self.start(req.written());
        }

        #[write(AGAIN.V)]
        fn armed_again(&mut self, req: FieldWrite<RearmerAgain, u32>) {
            self.start(req.written());
        }

        #[read(FIRED.V)]
        fn fired_read(&self) -> u32 {
            *self.fired
        }
    }

    impl Model {
        /// (Re)starts the timer after `v` ns.
        fn start(&mut self, v: u32) {
            self.alarm.record_after(ns(u64::from(v)));
        }

        /// The timer's expiries.
        pub(crate) fn expiries(&self) -> u32 {
            *self.fired
        }
    }
}

/// The firmware's test machine running `program` with the rearmer at `REARMER`.
fn rearmer_machine(program: u32) -> (Testbed, Handle<Rearmer>) {
    let mut held = None;
    let r = testbed_with(program, EngineConfig::default(), |d, _| {
        held = Some(d.mapped("rearmer", Rearmer::default(), REARMER, 0x10));
    });
    let rearmer = held.unwrap().handle(&r.m);
    (r, rearmer)
}

/// mmio.md "Guarantees": an STM whose first store arms the timer at once (before the run's deadline) and whose second
/// re-arms it 1 ms later, made twice (the second time both stores take their routes). The routed rule keeps the
/// first lowering (the generic rule asked for the exit after the first store already): the timer never fires.
#[test]
fn an_stm_lowering_then_raising_a_timer_never_fires_it() {
    let (mut r, rearmer) = rearmer_machine(STM_REARM);
    r.m.run_for(us(5)).unwrap();
    assert_eq!(r.word(LOOPS), 2, "both passes ran");
    assert_eq!(r.word(A), 0, "re-armed beyond the run each time");
    assert_eq!(r.m.model(rearmer).expiries(), 0);
}
