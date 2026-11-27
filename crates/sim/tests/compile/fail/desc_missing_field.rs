// A missing struct field: the decode function leaves `value` out.
use sim::desc::{Decode, Decoded, Instruction, InstructionEntry, Isa, Reg, RegNotPc};
use sim::memory::Width;

struct TestIsa;

impl Isa for TestIsa {
    const INSTRUCTIONS: &'static [&'static InstructionEntry<Self>] = &[&<Probe as Instruction>::ENTRY];

    fn length(_: u16) -> Width {
        Width::W32
    }
}

#[derive(Clone, Copy, Debug)]
struct Probe {
    d: RegNotPc,
    n: Reg,
    value: u32,
}

#[sim::desc::instruction(isa = TestIsa)]
impl Probe {
    fn emit(&self, x: &mut Vec<u32>) {
        x.push(self.value);
    }

    fn effects(&self) -> u32 {
        0
    }

    fn cost(&self) -> u32 {
        1
    }

    #[sim::desc::encoding(0b11111110, d[4], n[4], v[8], 0b00000000)]
    fn t1(d: u32, n: u32, v: u32) -> Decoded<Self> {
        let _ = v;
        Ok(Self { d: RegNotPc::new(d).ok_or(Decode::Unpredictable)?, n: Reg::new(n) })
    }
}

fn main() {}
