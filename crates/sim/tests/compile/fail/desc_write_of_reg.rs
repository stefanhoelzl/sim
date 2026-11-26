// A state write through a `Reg`, which may be 15: only a `RegNotPc` is written.
use sim::conformance::described::TestIsa;
use sim::desc::{Decode, Decoded, Reg, RegNotPc, Word};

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
        isa.state.r[self.n] = isa.state.r[self.d] + self.value;
    }

    #[sim::desc::encoding(0b11111110, d[4], n[4], v[8], 0b00000000)]
    fn t1(d: u32, n: u32, v: u32) -> Decoded<Self> {
        Ok(Self { d: RegNotPc::new(d).ok_or(Decode::Unpredictable)?, n: Reg::new(n), value: Word::new(v) })
    }
}

fn main() {}
