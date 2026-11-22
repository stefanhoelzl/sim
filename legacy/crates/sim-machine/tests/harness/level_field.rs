//! A field read method that returns a `Level`, or a timeline of one (`FieldValue for Level`): `High` reads 1, `Low`
//! reads 0.

use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::model::Reply;
use sim_periph::{Instant, SimDuration};

/// The registers of `Line`: `NOW.V` (a `Level`), `LATER.V` (a timeline of `Level`).
macro_rules! line_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            NOW @ 0x0 reset 0x0 { V @ 0 ro; }
            LATER @ 0x4 reset 0x0 { V @ 0 ro; }
        } }
    };
}

/// A line whose fields read its input level, and that level 1 ns later.
#[sim_regs_macro::model(regs = line_regs)]
pub mod line {
    use sim_periph::time::{Step, Timeline};
    use sim_periph::{Instant, Level, Polled};

    /// The line's description.
    pub struct Line {}

    struct Model {
        pub level: Polled<Level>,
    }

    impl Model {
        #[read(NOW.V)]
        fn now(&self) -> Level {
            *self.level
        }

        /// `Low` before 1 ns, the input level from then on.
        #[read(LATER.V)]
        fn later(&self) -> impl Timeline<Value = Level> {
            Step::now(Level::Low).then_at(Instant::from_ps(1_000), *self.level)
        }
    }
}

#[test]
fn a_level_read_and_a_level_timeline_read_give_1_for_high_and_0_for_low() {
    use sim_periph::Level;

    let line = line::Line::default();
    let level = line.level();
    let mut h = Harness::of(line).expect("the harness builds");
    assert_eq!(
        (h.access(Request::read(0x0)), h.access(Request::read(0x4))),
        (Reply::ok(0), Reply::ok(0))
    );
    h.drive(&level, Level::High);
    assert_eq!(h.access(Request::read(0x0)), Reply::ok(1), "a Level read");
    assert_eq!(
        h.access(Request::read(0x4)),
        Reply::ok(0),
        "the timeline before its change"
    );
    h.advance_to(Instant::from_ps(1_000));
    assert_eq!(
        h.access(Request::read(0x4)),
        Reply::ok(1),
        "the timeline at High"
    );
    h.drive(&level, Level::Low);
    h.advance(SimDuration::from_ps(10));
    assert_eq!(
        (h.access(Request::read(0x0)), h.access(Request::read(0x4))),
        (Reply::ok(0), Reply::ok(0))
    );
}
