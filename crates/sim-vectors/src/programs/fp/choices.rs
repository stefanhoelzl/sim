//! What the manual leaves open or contradicts: each program claims its end alone, and its outcome is what this board
//! gives. A *RDY bit 1 with HFRDY 0 is UNPREDICTABLE [DDI0553 rB.z §E2.1.401 p.2079]: its programs claim the
//! board's end, a `HardFault` taken, as with every *RDY bit 0.

use super::Shown;
use crate::format::programs::{End, Need::Nvic};

/// The programs.
pub(super) fn programs() -> Vec<Shown> {
    let open = |name| Shown::open(name, End::Bkpt(0));
    vec![
        open("clronret-off").shows(&["RQFCN"]),
        open("clronret-held").shows(&["RQFCN"]),
        open("limit-inside").shows(&["RVBHY", "RZLZG"]),
        open("limit-inside-at-once").shows(&["RZLZG"]),
        Shown::open("bfrdy-alone", End::Bkpt(3))
            .needs(&[Nvic])
            .shows(&["RQFWH", "RRJHJ"]),
        Shown::open("ufrdy-alone", End::Bkpt(3)).shows(&["RQFWH"]),
        open("entry-over-lazy").shows(&["RVBHY"]),
        open("entry-over-at-once").shows(&["RSGKY"]),
        open("limit-basic-8").shows(&["RZLZG"]),
        open("limit-basic-16").shows(&["RZLZG"]),
        open("limit-basic-24").shows(&["RZLZG"]),
        open("limit-fp-8").shows(&["RZLZG"]),
        open("limit-words").shows(&["RZLZG"]),
        open("refused-inside").shows(&["RZLZG", "RKWNM"]),
        Shown::open("bfrdy-masked", End::Lockup)
            .needs(&[Nvic])
            .shows(&["RQFWH", "RRJHJ"]),
        open("narrow-fpccr").shows(&["RVBHY"]),
        open("behind-lazy").shows(&["RMFPR"]),
        open("behind-at-once").shows(&["RMFPR"]),
        open("undefined").shows(&["RGHDJ"]),
        open("empty-list").shows(&["RGHDJ"]),
    ]
}
