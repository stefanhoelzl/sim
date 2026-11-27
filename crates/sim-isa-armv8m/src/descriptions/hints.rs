//! The hints and barriers that do nothing in a single-core model without speculation: YIELD and CSDB, and the
//! barriers DMB, DSB, ISB, SSBB, PSSBB, each a NOP of its class. The memory system is the core's own and in order,
//! so no access waits for a barrier.

use sim::desc::{Decoded, encoding, instruction};

use crate::translate::{Effects, Emitter};
use crate::{Armv8m, CostClass};

/// The NOPs: each struct, its title, its class, and its encodings.
macro_rules! nops {
    ($($ty:ident, $doc:tt, $class:ident, { $($encoding:tt)* };)*) => {
        $(
            #[derive(Clone, Copy, Debug)]
            pub(crate) struct $ty;

            #[doc = $doc]
            #[instruction(isa = Armv8m)]
            impl $ty {
                /// Nothing but its cycles.
                fn emit(&self, x: &mut Emitter) {
                    let _ = x;
                }

                fn effects(&self) -> Effects {
                    Effects::default()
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
    Yield, "YIELD [DDI0553 rB.z §C2.4.493 p.1440]", Hint, {
        #[encoding(0b1011111100010000)]
        fn t1() -> Decoded<Self> {
            Ok(Self)
        }

        #[encoding(0b111100111010, z1[4], 0b10, z2[1], 0b0, z3[1], 0b000, 0b00000001)]
        fn t2(z1: u32, z2: u32, z3: u32) -> Decoded<Self> {
            let _ = (z1, z2, z3);
            Ok(Self)
        }
    };
    Csdb, "CSDB [DDI0553 rB.z §C2.4.44 p.608]", Hint, {
        #[encoding(0b111100111010, z1[4], 0b10, z2[1], 0b0, z3[1], 0b000, 0b00010100)]
        fn t1(z1: u32, z2: u32, z3: u32) -> Decoded<Self> {
            let _ = (z1, z2, z3);
            Ok(Self)
        }
    };
    Dmb, "DMB [DDI0553 rB.z §C2.4.58 p.632]", Barrier, {
        #[encoding(0b111100111011, z1[4], 0b10, z2[1], 0b0, z3[4], 0b0101, option[4])]
        fn t1(z1: u32, z2: u32, z3: u32, option: u32) -> Decoded<Self> {
            let _ = (z1, z2, z3, option);
            Ok(Self)
        }
    };
    Dsb, "DSB [DDI0553 rB.z §C2.4.59 p.633]", Barrier, {
        /// `option` 0000 is SSBB and 0100 PSSBB, the more specific patterns.
        #[encoding(0b111100111011, z1[4], 0b10, z2[1], 0b0, z3[4], 0b0100, option[4])]
        fn t1(z1: u32, z2: u32, z3: u32, option: u32) -> Decoded<Self> {
            let _ = (z1, z2, z3, option);
            Ok(Self)
        }
    };
    Isb, "ISB [DDI0553 rB.z §C2.4.65 p.643]", Barrier, {
        #[encoding(0b111100111011, z1[4], 0b10, z2[1], 0b0, z3[4], 0b0110, option[4])]
        fn t1(z1: u32, z2: u32, z3: u32, option: u32) -> Decoded<Self> {
            let _ = (z1, z2, z3, option);
            Ok(Self)
        }
    };
    Ssbb, "SSBB [DDI0553 rB.z §C2.4.212 p.890]", Barrier, {
        #[encoding(0b111100111011, z1[4], 0b10, z2[1], 0b0, z3[4], 0b0100, 0b0000)]
        fn t1(z1: u32, z2: u32, z3: u32) -> Decoded<Self> {
            let _ = (z1, z2, z3);
            Ok(Self)
        }
    };
    Pssbb, "PSSBB [DDI0553 rB.z §C2.4.146 p.797]", Barrier, {
        #[encoding(0b111100111011, z1[4], 0b10, z2[1], 0b0, z3[4], 0b0100, 0b0100)]
        fn t1(z1: u32, z2: u32, z3: u32) -> Decoded<Self> {
            let _ = (z1, z2, z3);
            Ok(Self)
        }
    };
}
