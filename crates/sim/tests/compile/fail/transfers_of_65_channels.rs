// A master describes the transfers of at most 64 channels, the bits of a word: 65 don't compile once one is made
// (specs/architecture/interceptors.md, "Lazy transfers").
use sim::memory::Transfers;

fn main() {
    let _ = Transfers::<64>::default();
    let _ = Transfers::<65>::default();
}
