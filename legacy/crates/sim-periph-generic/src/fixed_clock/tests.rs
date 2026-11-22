//! The fixed clock on a harness: a probe with a polled clock input reads its rate and its edges.
use super::FixedClock;
use sim_machine::Harness;
use sim_periph::Freq;
use sim_periph::access::Request;
use sim_periph::model::Reply;

/// The registers of `Probe`: `HZ` (the clock's rate in Hz, 0 while stopped) and `EDGE8` (the instant of its edge 8
/// in ps).
macro_rules! probe_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            HZ @ 0x0 reset 0x0 { V @ 0:32 ro; }
            EDGE8 @ 0x4 reset 0x0 { V @ 0:32 ro; }
        } }
    };
}

/// A consumer of a clock that shows it in its registers.
#[sim_regs_macro::model(regs = probe_regs)]
mod probe {
    use sim_periph::{Clock, Polled};

    /// The probe's description.
    pub struct Probe {}

    struct Model {
        pub clk: Polled<Clock>,
    }

    impl Model {
        #[read(HZ.V)]
        fn hz(&self) -> u32 {
            self.clk
                .freq()
                .map_or(0, |f| u32::try_from(f.num() / f.den()).unwrap_or(u32::MAX))
        }

        #[read(EDGE8.V)]
        fn edge8(&self) -> u32 {
            self.clk
                .edge_instant(8)
                .map_or(0, |t| u32::try_from(t.as_ps()).unwrap_or(u32::MAX))
        }
    }
}

#[test]
fn a_fixed_clock_runs_at_its_frequency_from_the_start() {
    let freq = Freq::hz(32_768).expect("a rate");
    let fixed = FixedClock::builder().freq(freq).build();
    let probe = probe::Probe::default();
    fixed.clock().to(probe.clk());
    let mut h = Harness::default()
        .at(0, probe)
        .join(fixed)
        .build()
        .expect("the harness builds");
    assert_eq!(h.access(Request::read(0x0)), Reply::ok(32_768));
    assert_eq!(
        h.access(Request::read(0x4)),
        Reply::ok(244_140_625),
        "its edges are exact"
    );
}
