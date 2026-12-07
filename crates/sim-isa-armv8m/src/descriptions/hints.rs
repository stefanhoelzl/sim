//! The hints and barriers that do nothing in a single-core model without speculation: YIELD and CSDB, and the
//! barriers DMB, DSB, ISB, SSBB, PSSBB, each a NOP of its class. The memory system is the core's own and in order,
//! so no access waits for a barrier.

use sim::desc::{Decoded, encoding, instruction};

use crate::fields::{BarrierOption, ShouldBe};

use crate::translate::{Effects, Emitter};
use crate::{Armv8m, CostClass, Unpredictable};

/// The effects of CSDB, SSBB, and PSSBB: UNPREDICTABLE anywhere in an IT block [DDI0553 rB.z §C2.4.44 p.608]
/// [DDI0553 rB.z §C2.4.212 p.890] [DDI0553 rB.z §C2.4.146 p.797].
fn barrier() -> Effects {
    Effects {
        in_it_block: Some(Unpredictable::BarrierInItBlock),
        ..Effects::default()
    }
}

/// The NOPs: each struct, its title, its class, its effects, and its encodings.
macro_rules! nops {
    ($($ty:ident, $doc:tt, $class:ident, $effects:expr, { $($encoding:tt)* };)*) => {
        $(
            #[derive(Clone, Copy, Debug)]
            pub(crate) struct $ty;

            #[doc = $doc]
            #[instruction(isa = Armv8m)]
            impl $ty {
                /// Nothing but its cycles.
                fn emit(&self, x: &mut Emitter<'_>) {
                    let _ = x;
                }

                fn effects(&self) -> Effects {
                    $effects
                }

                fn cost(&self) -> CostClass {
                    CostClass::$class
                }

                $($encoding)*
            }
        )*
    };
}

nops! {
    Yield, "YIELD [DDI0553 rB.z §C2.4.493 p.1440]", Hint, Effects::default(), {
        #[encoding(0b1011111100010000)]
        fn t1() -> Decoded<Self> {
            Ok(Self)
        }

        #[encoding(0b111100111010, z1: ShouldBe<0b1111>[4], 0b10, z2: ShouldBe<0>[1], 0b0, z3: ShouldBe<0>[1], 0b000, 0b00000001)]
        fn t2(z1: ShouldBe<0b1111>, z2: ShouldBe<0>, z3: ShouldBe<0>) -> Decoded<Self> {
            let _ = (z1, z3);
            z2.fixed(1)?;
            Ok(Self)
        }
    };
    Csdb, "CSDB [DDI0553 rB.z §C2.4.44 p.608]", Hint, barrier(), {
        #[encoding(0b111100111010, z1: ShouldBe<0b1111>[4], 0b10, z2: ShouldBe<0>[1], 0b0, z3: ShouldBe<0>[1], 0b000, 0b00010100)]
        fn t1(z1: ShouldBe<0b1111>, z2: ShouldBe<0>, z3: ShouldBe<0>) -> Decoded<Self> {
            let _ = (z1, z3);
            z2.fixed(1)?;
            Ok(Self)
        }
    };
    Dmb, "DMB [DDI0553 rB.z §C2.4.58 p.632]", Barrier, Effects::default(), {
        #[encoding(0b111100111011, z1: ShouldBe<0b1111>[4], 0b10, z2: ShouldBe<0>[1], 0b0, z3: ShouldBe<0b1111>[4], 0b0101, option: BarrierOption[4])]
        fn t1(z1: ShouldBe<0b1111>, z2: ShouldBe<0>, z3: ShouldBe<0b1111>, option: BarrierOption) -> Decoded<Self> {
            let _ = (z1, z3, option);
            z2.fixed(1)?;
            Ok(Self)
        }
    };
    Dsb, "DSB [DDI0553 rB.z §C2.4.59 p.633]", Barrier, Effects::default(), {
        /// `option` 0000 is SSBB and 0100 PSSBB, the more specific patterns.
        #[encoding(0b111100111011, z1: ShouldBe<0b1111>[4], 0b10, z2: ShouldBe<0>[1], 0b0, z3: ShouldBe<0b1111>[4], 0b0100, option: BarrierOption[4])]
        fn t1(z1: ShouldBe<0b1111>, z2: ShouldBe<0>, z3: ShouldBe<0b1111>, option: BarrierOption) -> Decoded<Self> {
            let _ = (z1, z3, option);
            z2.fixed(1)?;
            Ok(Self)
        }
    };
    Isb, "ISB [DDI0553 rB.z §C2.4.65 p.643]", Barrier, Effects::default(), {
        #[encoding(0b111100111011, z1: ShouldBe<0b1111>[4], 0b10, z2: ShouldBe<0>[1], 0b0, z3: ShouldBe<0b1111>[4], 0b0110, option: BarrierOption[4])]
        fn t1(z1: ShouldBe<0b1111>, z2: ShouldBe<0>, z3: ShouldBe<0b1111>, option: BarrierOption) -> Decoded<Self> {
            let _ = (z1, z3, option);
            z2.fixed(1)?;
            Ok(Self)
        }
    };
    Ssbb, "SSBB [DDI0553 rB.z §C2.4.212 p.890]", Barrier, barrier(), {
        #[encoding(0b111100111011, z1: ShouldBe<0b1111>[4], 0b10, z2: ShouldBe<0>[1], 0b0, z3: ShouldBe<0b1111>[4], 0b0100, 0b0000)]
        fn t1(z1: ShouldBe<0b1111>, z2: ShouldBe<0>, z3: ShouldBe<0b1111>) -> Decoded<Self> {
            let _ = (z1, z3);
            z2.fixed(1)?;
            Ok(Self)
        }
    };
    Pssbb, "PSSBB [DDI0553 rB.z §C2.4.146 p.797]", Barrier, barrier(), {
        #[encoding(0b111100111011, z1: ShouldBe<0b1111>[4], 0b10, z2: ShouldBe<0>[1], 0b0, z3: ShouldBe<0b1111>[4], 0b0100, 0b0100)]
        fn t1(z1: ShouldBe<0b1111>, z2: ShouldBe<0>, z3: ShouldBe<0b1111>) -> Decoded<Self> {
            let _ = (z1, z3);
            z2.fixed(1)?;
            Ok(Self)
        }
    };
}
