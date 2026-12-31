// The signals and the pads of one model have a mark each, in one list: 1 and 64 with one word of 64 marks don't
// compile, and with two they do (specs/architecture/signals.md, "Decisions").
use sim::signal::{Digital, MicroVolts, Pad, PadOutput, PinOutputs, Pull};

const FREE: PadOutput = Pad::new(MicroVolts::ZERO, MicroVolts::ZERO).release(Pull::None);

fn main() {
    let _ = PinOutputs::<1, 64, 2>::new([Digital::LOW], [FREE; 64]);
    let _ = PinOutputs::<1, 64>::new([Digital::LOW], [FREE; 64]);
}
