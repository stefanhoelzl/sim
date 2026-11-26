// Parameters that differ from the pattern's fields: `n` and `d` swapped.
use sim::conformance::described::TestIsa;
use sim::desc::{Reg, RegNotPc, Word};

#[derive(Clone, Copy, Debug)]
struct Probe {
    d: RegNotPc,
    n: Reg,
    value: Word,
}

#[sim::desc::instruction(isa = TestIsa)]
impl Probe {
    #[sim::desc::ir]
    fn operation(&self, isa: &TestIsa) {
        isa.state.r[self.d] = isa.state.r[self.n] + self.value;
    }

    #[sim::desc::encoding(0b11111110, d[4], n[4], v[8], 0b00000000)]
    fn t1(n: u32, d: u32, v: u32) -> Decoded<Self> {
        Ok(Self { d: RegNotPc::new(d).ok_or(Decode::Unpredictable)?, n: Reg::new(n), value: Word::new(v) })
    }
}

fn main() {}
