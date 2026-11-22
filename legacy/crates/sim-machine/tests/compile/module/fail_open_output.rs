// An output without its target takes no clock (it leads nowhere until `.to` names the target), and so no inputs
// that reach it.
use sim_machine::BusMatrix;
use sim_periph::Freq;
use sim_periph_generic::FixedClock;

fn main() {
    let hclk = FixedClock::builder().freq(Freq::hz(1_000_000).unwrap()).build();
    let matrix = BusMatrix::new();
    let _ = matrix.output(0x2000_0000..0x2000_1000).clocked_by(hclk.clock());
}
