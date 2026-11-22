//! The register list of the test models, as `svd2regs` emits a `<x>_regs!` macro.

/// `CR` (`EN`, `MODE` with four values, `DIV`), `SR` (`FULL` read-only, `TC` write-1-to-clear), `CH[4]` with
/// `ON`, and `LINES` with the field array `L[8]`.
#[macro_export]
macro_rules! demo_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CR @ 0x0 reset 0x0 {
                EN @ 0 rw;
                MODE @ 1:2 rw values { A = 0, B = 1, C = 2, D = 3 };
                DIV @ 8:8 rw;
            }
            SR @ 0x4 reset 0x0 {
                FULL @ 0 ro;
                TC @ 1 rw + w1c;
                ERR @ 2 ro;
            }
            CH[4] @ 0x10 stride 0x4 reset 0x0 {
                ON @ 0 rw;
                BUSY @ 1 ro;
            }
            LINES @ 0x20 reset 0x0 {
                L[8] @ 0 rw;
            }
        } }
    };
}
