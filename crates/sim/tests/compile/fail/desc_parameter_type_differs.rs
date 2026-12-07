// A parameter whose type differs from its field's: `v` is an `Imm<4>`, its field an `Imm<8>`.
use sim::desc::{Decode, Decoded, Field, Instruction, InstructionEntry, Isa, Reg, RegNotPc};
use sim::memory::Width;

struct TestIsa;

impl Isa for TestIsa {
    type FieldKind = ();
    type Facts = ();
    const INSTRUCTIONS: &'static [&'static InstructionEntry<Self>] = &[&<Probe as Instruction>::ENTRY];

    fn length(_: u16) -> Width {
        Width::W32
    }
}

/// A register field of 4 bits.
#[derive(Clone, Copy, Debug)]
struct R(u32);

impl Field<TestIsa, 4> for R {
    const KIND: () = ();

    fn from_bits(bits: u32) -> Self {
        Self(bits)
    }
}

/// An immediate of `N` bits.
#[derive(Clone, Copy, Debug)]
struct Imm<const N: u32>(u32);

impl<const N: u32> Field<TestIsa, N> for Imm<N> {
    const KIND: () = ();

    fn from_bits(bits: u32) -> Self {
        Self(bits)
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

    #[sim::desc::encoding(0b11111110, d: R[4], n: R[4], v: Imm<8>[8], 0b00000000)]
    fn t1(d: R, n: R, v: Imm<4>) -> Decoded<Self> {
        Ok(Self { d: RegNotPc::new(d.0).ok_or(Decode::Unpredictable)?, n: Reg::new(n.0), value: v.0 })
    }
}

fn main() {}
