//! A wire to an element of a port group past 16 bits: the harness's source of line 69 999 of a noted group of
//! 70 000 lines delivers to that line, and the noted reaction takes it with its number.

use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::model::Reply;
use sim_periph::{Freq, Level, SimDuration};

/// The register of `Wide`: `LAST.LINE`, the line its noted reaction took last.
macro_rules! wide_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            LAST @ 0x0 reset 0x0 { LINE @ 0:20 ro; }
        } }
    };
}

/// A noted group of 70 000 lines, more than a `u16` counts, taken at the next edge of `hclk`.
#[sim_regs_macro::model(regs = wide_regs)]
pub mod wide {
    use sim_periph::model::noted::Note;
    use sim_periph::{Clock, Each, Level, Polled, PortNumber, State};

    /// A line of the group.
    pub type Line = PortNumber<0, 69_999>;

    /// The description.
    pub struct Wide {}

    struct Model {
        #[noted]
        #[sampled(clock = *self.hclk)]
        pub irq: Each<Line, Polled<Level>>,
        pub hclk: Polled<Clock>,
        last: State<u32>,
    }

    impl Model {
        #[read(LAST.LINE)]
        fn last(&self) -> u32 {
            *self.last
        }

        #[on_noted(irq)]
        fn line(&mut self, note: Note<Level>) {
            *self.last = u32::try_from(note.line).expect("a line of the group fits 20 bits");
        }
    }
}

#[test]
fn a_wire_to_line_69_999_of_a_noted_group_notes_that_line() {
    let wide = wide::Wide::default();
    let (line, hclk) = (wide.irq(69_999), wide.hclk());
    let mut h = Harness::of(wide).expect("the harness builds");
    h.clock(&hclk, Freq::hz(1_000_000_000).ok());
    h.drive(&line, Level::High);
    h.advance(SimDuration::from_ps(2_000));
    assert_eq!(
        h.access(Request::read(0x0)),
        Reply::ok(69_999),
        "the line the wire names, not 65 535"
    );
}
