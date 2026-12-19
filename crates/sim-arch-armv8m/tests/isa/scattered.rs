//! The vectors of the classes that access memory on a chip whose data lies in small ranges
//! (specs/architecture/access-site.md, "Invariants not enforced by types", `routine-carry`): the windows, the data and
//! the stack window one plain range of 20 KiB, which the routines serve, among four more small RAMs, so that the
//! routines' tree over windows has window leaves and gap leaves around the data's: gaps of 16 KiB and of about 8 MiB
//! below the data window, of just under 64 KiB and of about 16 MiB above the stack window (the code window's end lies
//! 32 KiB below the data window, so the gap of just under 64 KiB is above). No vector accesses the small RAMs, as none
//! accesses the RAM [`crate::Second`] maps above the stack window; the other classes access no data.

use sim::memory::{Bus, Chip, Shape, Target};
use sim_model_bench::memory::{Flash, Ram};

use crate::{
    CODE, CODE_SIZE, DATA, DATA_SIZE, Format, Runner, STACK, STACK_SIZE, TABLE, TABLE_SIZE,
    with_table,
};

/// The four small RAMs beside the windows: far and near below the data window, near and far above the stack window.
const FAR_BELOW: u32 = DATA - 0x80_0000;
const NEAR_BELOW: u32 = DATA - 0x4000 - SMALL_SIZE;
const NEAR_ABOVE: u32 = STACK + STACK_SIZE + 0xFF00;
const FAR_ABOVE: u32 = STACK + STACK_SIZE + 0xFF_C000;
const SMALL_SIZE: u32 = 0x100;

/// The oracles' windows and the four small RAMs as a chip's state.
#[derive(Clone, Debug, PartialEq)]
struct Scattered {
    table: Flash<TABLE_SIZE>,
    code: Flash<CODE_SIZE>,
    far_below: Ram<SMALL_SIZE>,
    near_below: Ram<SMALL_SIZE>,
    data: Ram<DATA_SIZE>,
    stack: Ram<STACK_SIZE>,
    near_above: Ram<SMALL_SIZE>,
    far_above: Ram<SMALL_SIZE>,
}

/// A target of a small RAM of [`Scattered`] at `base`, which `field` reaches.
macro_rules! small {
    ($base:expr, $field:ident) => {
        Target {
            base: $base,
            shape: Shape::of::<Ram<SMALL_SIZE>>(),
            read: |s, view, access| sim::memory::read(&mut s.$field, view, access),
            write: |s, view, access, value| sim::memory::write(&mut s.$field, view, access, value),
        }
    };
}

impl Chip for Scattered {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: TABLE,
            shape: Shape::of::<Flash<TABLE_SIZE>>(),
            read: |s, view, access| sim::memory::read(&mut s.table, view, access),
            write: |s, view, access, value| sim::memory::write(&mut s.table, view, access, value),
        },
        small!(FAR_BELOW, far_below),
        Target {
            base: CODE,
            shape: Shape::of::<Flash<CODE_SIZE>>(),
            read: |s, view, access| sim::memory::read(&mut s.code, view, access),
            write: |s, view, access, value| sim::memory::write(&mut s.code, view, access, value),
        },
        small!(NEAR_BELOW, near_below),
        Target {
            base: DATA,
            shape: Shape::of::<Ram<DATA_SIZE>>(),
            read: |s, view, access| sim::memory::read(&mut s.data, view, access),
            write: |s, view, access, value| sim::memory::write(&mut s.data, view, access, value),
        },
        Target {
            base: STACK,
            shape: Shape::of::<Ram<STACK_SIZE>>(),
            read: |s, view, access| sim::memory::read(&mut s.stack, view, access),
            write: |s, view, access, value| sim::memory::write(&mut s.stack, view, access, value),
        },
        small!(NEAR_ABOVE, near_above),
        small!(FAR_ABOVE, far_above),
    ];
}

impl Format for Scattered {
    fn zeros() -> Bus<Self> {
        with_table(Bus::new(Self {
            table: Flash,
            code: Flash,
            far_below: Ram,
            near_below: Ram,
            data: Ram,
            stack: Ram,
            near_above: Ram,
            far_above: Ram,
        }))
    }
}

/// The bus of [`Scattered`] holds each window's bytes, and each target's shape is its model's (`shape-is-the-model-s`).
#[test]
fn the_scattered_chip_holds_each_window_s_bytes_of_its_model_s_shape() {
    let bus = Scattered::zeros();
    let lengths: Vec<usize> = Scattered::TARGETS
        .iter()
        .map(|t| bus.view(t.base).expect("each window has a view").len())
        .collect();
    let sizes = [
        TABLE_SIZE, SMALL_SIZE, CODE_SIZE, SMALL_SIZE, DATA_SIZE, STACK_SIZE, SMALL_SIZE,
        SMALL_SIZE,
    ];
    assert_eq!(lengths, sizes.map(|n| n as usize));
    let shapes: Vec<Shape> = Scattered::TARGETS.iter().map(|t| t.shape).collect();
    let small = Shape::of::<Ram<SMALL_SIZE>>();
    assert_eq!(
        shapes,
        [
            Shape::of::<Flash<TABLE_SIZE>>(),
            small,
            Shape::of::<Flash<CODE_SIZE>>(),
            small,
            Shape::of::<Ram<DATA_SIZE>>(),
            Shape::of::<Ram<STACK_SIZE>>(),
            small,
            small,
        ]
    );
}

/// The vectors of the class of `file` and `encoding` on [`Scattered`], as `run_on` runs them on the other chips: each
/// decodes to its class's instruction and the encoding, and none diverges.
fn run(file: &str, encoding: &str) {
    let vectors = crate::load(file, Some(encoding));
    assert!(!vectors.is_empty(), "{file} {encoding}: no vector");
    let class = crate::class(file);
    for v in &vectors {
        let expected = Some((class.as_str(), encoding.to_owned()));
        assert_eq!(crate::decoded(v), expected, "{}: decodes to", v.name);
    }
    let refs: Vec<&crate::Vector> = vectors.iter().collect();
    let failures = crate::divergences_on(&refs, Runner::<Scattered>::new());
    let report: Vec<&String> = failures.iter().take(10).collect();
    assert!(
        failures.is_empty(),
        "{} of {} vectors of {file} {encoding} diverge; the first ones:\n{report:#?}",
        failures.len(),
        vectors.len()
    );
}

/// A test per class that accesses memory and encoding, each in a module of its class.
macro_rules! scattered {
    ($($test:ident => $file:literal [$($encoding:ident),+],)*) => {
        $(
            mod $test {
                $(
                    #[test]
                    fn $encoding() {
                        super::run($file, stringify!($encoding));
                    }
                )+
            }
        )*
    };
}

scattered! {
    lda => "lda" [t1],
    ldab => "ldab" [t1],
    ldaex => "ldaex" [t1],
    ldaexb => "ldaexb" [t1],
    ldaexh => "ldaexh" [t1],
    ldah => "ldah" [t1],
    ldm_ldmia_ldmfd => "ldm-ldmia-ldmfd" [t1, t2, t3],
    ldmdb_ldmea => "ldmdb-ldmea" [t1],
    ldr_immediate => "ldr-immediate" [t1, t2, t3, t4],
    ldr_literal => "ldr-literal" [t1, t2],
    ldr_register => "ldr-register" [t1, t2],
    ldrb_immediate => "ldrb-immediate" [t1, t2, t3],
    ldrb_literal => "ldrb-literal" [t1],
    ldrb_register => "ldrb-register" [t1, t2],
    ldrbt => "ldrbt" [t1],
    ldrd_immediate => "ldrd-immediate" [t1],
    ldrd_literal => "ldrd-literal" [t1],
    ldrex => "ldrex" [t1],
    ldrexb => "ldrexb" [t1],
    ldrexh => "ldrexh" [t1],
    ldrh_immediate => "ldrh-immediate" [t1, t2, t3],
    ldrh_literal => "ldrh-literal" [t1],
    ldrh_register => "ldrh-register" [t1, t2],
    ldrht => "ldrht" [t1],
    ldrsb_immediate => "ldrsb-immediate" [t1, t2],
    ldrsb_literal => "ldrsb-literal" [t1],
    ldrsb_register => "ldrsb-register" [t1, t2],
    ldrsbt => "ldrsbt" [t1],
    ldrsh_immediate => "ldrsh-immediate" [t1, t2],
    ldrsh_literal => "ldrsh-literal" [t1],
    ldrsh_register => "ldrsh-register" [t1, t2],
    ldrsht => "ldrsht" [t1],
    ldrt => "ldrt" [t1],
    stl => "stl" [t1],
    stlb => "stlb" [t1],
    stlex => "stlex" [t1],
    stlexb => "stlexb" [t1],
    stlexh => "stlexh" [t1],
    stlh => "stlh" [t1],
    stm_stmia_stmea => "stm-stmia-stmea" [t1, t2],
    stmdb_stmfd => "stmdb-stmfd" [t1, t2],
    str_immediate => "str-immediate" [t1, t2, t3, t4],
    str_register => "str-register" [t1, t2],
    strb_immediate => "strb-immediate" [t1, t2, t3],
    strb_register => "strb-register" [t1, t2],
    strbt => "strbt" [t1],
    strd_immediate => "strd-immediate" [t1],
    strex => "strex" [t1],
    strexb => "strexb" [t1],
    strexh => "strexh" [t1],
    strh_immediate => "strh-immediate" [t1, t2, t3],
    strh_register => "strh-register" [t1, t2],
    strht => "strht" [t1],
    strt => "strt" [t1],
    tbb_tbh => "tbb-tbh" [t1],
    vldm => "vldm" [t1, t2],
    vldr => "vldr" [t1, t2],
    vstm => "vstm" [t1, t2],
    vstr => "vstr" [t1, t2],
}
