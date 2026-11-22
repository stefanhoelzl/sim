//! A `#[model]` model's register window, on a harness: a sub-word access acts on its lanes without a warning, and the
//! register list's `window` sizes it; an alias register (`#[alias(..)]`) acts as the register its offset selects.

use sim_machine::{BuildError, Harness};
use sim_periph::access::Request;
use sim_periph::model::Reply;
use sim_periph::{BusError, Size, Warning};

/// One register: `DATA`, plain storage.
macro_rules! cell_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            DATA @ 0x0 reset 0x1122_3344 { V @ 0:32 rw; }
        } }
    };
}

/// A model of one plain register.
#[sim_regs_macro::model(regs = cell_regs)]
pub mod quiet {
    /// The model's description.
    pub struct Quiet {}

    struct Model {}
}

#[test]
fn a_sub_word_access_acts_on_its_lanes_without_a_warning() {
    let mut quiet = Harness::of(quiet::Quiet::default()).expect("the harness builds");
    assert_eq!(
        quiet.access(Request::read(0x1).with_size(Size::Byte, Size::Byte.lanes_at(0x1))),
        Reply::ok(0x33)
    );
    assert_eq!(
        quiet.access(Request::write(0x2, 0xAABB).with_size(Size::Half, Size::Half.lanes_at(0x2))),
        Reply::ok(0)
    );
    assert_eq!(
        quiet.access(Request::read(0x0)),
        Reply::ok(0xAABB_3344),
        "the write reached its lanes"
    );
    assert_eq!(quiet.warnings(), [], "no warning");
}

/// `DATA` of `cell_regs` in a window of 0x400 bytes, the peripheral's boundary.
macro_rules! wide_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            window 0x400;
            DATA @ 0x0 reset 0x1122_3344 { V @ 0:32 rw; }
        } }
    };
}

/// A model whose window is larger than its register list.
#[sim_regs_macro::model(regs = wide_regs)]
pub mod wide {
    /// The model's description.
    pub struct Wide {}

    struct Model {}
}

/// `DATA` of `cell_regs` in a window that ends with it.
macro_rules! exact_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            window 0x4;
            DATA @ 0x0 reset 0x1122_3344 { V @ 0:32 rw; }
        } }
    };
}

/// A model whose window is exactly its register list.
#[sim_regs_macro::model(regs = exact_regs)]
pub mod narrow {
    /// The model's description.
    pub struct Narrow {}

    struct Model {}
}

#[test]
fn a_harness_places_a_model_with_its_window() {
    let mut h = Harness::of(wide::Wide::default()).expect("the harness builds");
    assert_eq!(
        h.access(Request::read(0x3FC)),
        Reply::ok(0),
        "inside the window, no register"
    );
    assert_eq!(h.warnings(), [Warning::Unmapped { offset: 0x3FC }]);
    let next = Harness::default()
        .at(0x0, wide::Wide::default())
        .at(0x400, quiet::Quiet::default())
        .build();
    assert!(next.is_ok(), "the next window starts at the end");
    let inside = Harness::default()
        .at(0x0, wide::Wide::default())
        .at(0x200, quiet::Quiet::default())
        .build();
    assert!(
        matches!(inside, Err(BuildError::OutputOverlap(..))),
        "{inside:?}"
    );
    let narrow = Harness::default()
        .at(0x0, narrow::Narrow::default())
        .at(0x4, quiet::Quiet::default())
        .build();
    let mut narrow = narrow.expect("the window ends with the register list");
    assert_eq!(narrow.access(Request::read(0x0)), Reply::ok(0x1122_3344));
}

/// `SEL` selects the register `ALIAS` stands for (`SEL.N` x 2); `COUNT` has a read and a write method, `FLAGS` a
/// write-1-to-set flag, `CLR` a read-clear bit; 0x10 has no register.
macro_rules! alias_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            SEL @ 0x0 reset 0x0 { N @ 0:5 rw; }
            COUNT @ 0x4 reset 0x0 { V @ 0:32 rw; }
            FLAGS @ 0x8 reset 0x0 { F @ 0 rw + w1s; }
            CLR @ 0xC reset 0x0 { V @ 0 rw + rc; }
            ALIAS @ 0x20 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A model whose `ALIAS` acts as the register `SEL.N` x 2 selects (model.md "Read and write methods"); an odd
/// `SEL.N` selects an unaligned offset.
#[sim_regs_macro::model(regs = alias_regs)]
pub mod aliased {
    use sim_periph::State;

    /// The model's description.
    pub struct Aliased {}

    #[alias(ALIAS, offset = u32::from(*self.sel.n) * 2)]
    struct Model {
        /// The value `COUNT` holds.
        count: State<u32>,
    }

    impl Model {
        /// `COUNT` reads its value plus 1.
        #[read(COUNT)]
        fn count(&self) -> u32 {
            *self.count + 1
        }

        /// `COUNT` takes twice the written value.
        #[write(COUNT)]
        fn set_count(&mut self, req: AliasedCountWrite) {
            *self.count = req.written().bits() * 2;
        }
    }
}

#[test]
fn an_alias_register_reads_and_writes_the_register_its_offset_selects_through_its_methods() {
    const ALIAS: u32 = 0x20;
    let mut h = Harness::of(aliased::Aliased::default()).expect("the harness builds");
    h.access(Request::write(0x0, 2));
    assert_eq!(h.access(Request::write(ALIAS, 5)), Reply::ok(0));
    assert_eq!(
        h.access(Request::read(0x4)),
        Reply::ok(11),
        "the write method of COUNT ran"
    );
    assert_eq!(
        h.access(Request::read(ALIAS)),
        Reply::ok(11),
        "the read method of COUNT"
    );
    assert_eq!(
        h.access(Request::read(ALIAS + 1).with_size(Size::Byte, Size::Byte.lanes_at(ALIAS + 1))),
        Reply::ok(0),
        "the same lanes"
    );
    h.access(Request::write(0x0, 4));
    h.access(Request::write(ALIAS, 1));
    assert_eq!(
        h.access(Request::read(0x8)),
        Reply::ok(1),
        "the w1s mode of FLAGS set it"
    );
    h.access(Request::write(ALIAS, 0));
    assert_eq!(
        h.access(Request::read(ALIAS)),
        Reply::ok(1),
        "a 0 leaves it set"
    );
    assert_eq!(h.warnings(), []);
}

#[test]
fn an_alias_read_of_a_register_with_read_actions_takes_the_bus_read() {
    const ALIAS: u32 = 0x20;
    let mut h = Harness::of(aliased::Aliased::default()).expect("the harness builds");
    h.access(Request::write(0xC, 1));
    h.access(Request::write(0x0, 6));
    assert_eq!(
        h.access(Request::read(ALIAS)),
        Reply::ok(1),
        "CLR's bit, through the alias"
    );
    assert_eq!(
        h.access(Request::read(0xC)),
        Reply::ok(0),
        "the read cleared it"
    );
}

#[test]
fn an_alias_of_an_offset_without_a_register_is_the_policy_s_unmapped_access() {
    const ALIAS: u32 = 0x20;
    let mut h = Harness::of(aliased::Aliased::default()).expect("the harness builds");
    h.access(Request::write(0x0, 8));
    assert_eq!(h.access(Request::read(ALIAS)), Reply::ok(0), "read as zero");
    assert_eq!(
        h.access(Request::write(ALIAS, 7)),
        Reply::ok(0),
        "write ignored"
    );
    assert_eq!(
        h.warnings(),
        [
            Warning::Unmapped { offset: 0x10 },
            Warning::Unmapped { offset: 0x10 }
        ]
    );
    h.access(Request::write(0x0, 16));
    assert_eq!(
        h.access(Request::read(ALIAS)),
        Reply::ok(0),
        "an alias that selects itself reads its own storage"
    );
}

#[test]
fn an_alias_access_the_policy_refuses_at_its_target_is_refused() {
    const ALIAS: u32 = 0x20;
    let mut h = Harness::of(aliased::Aliased::default()).expect("the harness builds");
    h.access(Request::write(0x0, 1));
    assert_eq!(
        h.access(Request::read(ALIAS)),
        Reply::err(BusError::BadAccess),
        "a word at 0x2"
    );
    assert_eq!(
        h.access(Request::write(ALIAS, 1)),
        Reply::err(BusError::BadAccess)
    );
}
