//! The engine's register image as a harness shows it (hidden seams, kept until phase 6): `image_word` reads the word a
//! word load at an address reads, whatever its kind, and `image_allowance` the image kinds the register there allows.

use sim_machine::{Harness, Memory};
use sim_periph::access::Request;
use sim_periph::model::Reply;
use sim_periph::{BusError, SimDuration};

use crate::gate::Gate;
use crate::{CTL, GATE, LOCK, SRAM, WIDE};

/// A gate at `GATE` beside a memory at `SRAM`.
fn placed() -> Harness {
    Harness::default()
        .at(GATE, Gate::default())
        .at(SRAM, Memory::new(0x100))
        .build()
        .expect("the harness builds")
}

#[test]
fn an_image_word_follows_the_storage_writes_of_its_register() {
    let mut h = placed();
    assert_eq!(h.image_word(GATE + WIDE), Some(0), "the reset value");
    h.access(Request::write(GATE + WIDE, 0xA5A5_5A5A));
    assert_eq!(h.image_word(GATE + WIDE), Some(0xA5A5_5A5A));
    h.access(Request::write(GATE + CTL, 1));
    h.advance(SimDuration::from_ps(10));
    assert_eq!(h.image_word(GATE + CTL), Some(1), "a field of its own word");
    h.access(Request::write(GATE + LOCK, 3));
    assert_eq!(
        h.access(Request::write(GATE + LOCK, 0xFF)),
        Reply::err(BusError::Denied)
    );
    assert_eq!(
        h.image_word(GATE + LOCK),
        Some(3),
        "a refused write leaves the word"
    );
}

#[test]
fn no_image_maps_a_memory_or_an_address_without_a_placement() {
    let h = placed();
    assert_eq!(h.image_word(SRAM), None, "a memory");
    assert_eq!(h.image_word(0x1000_0000), None, "nothing placed");
}

/// The registers of `Gapped`: `PLAIN` (storage), a gap at 0x4, `SHOWN` (a read method).
macro_rules! gapped_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            PLAIN @ 0x0 reset 0x0 { V @ 0:32 rw; }
            SHOWN @ 0x8 reset 0x0 { V @ 0:8 ro; }
        } }
    };
}

/// A model whose register list has a gap.
#[sim_regs_macro::model(regs = gapped_regs)]
pub mod gapped {
    /// The model's description.
    pub struct Gapped {}

    struct Model {}

    impl Model {
        #[read(SHOWN.V)]
        fn shown(&self) -> u8 {
            7
        }
    }
}

#[test]
fn an_image_allowance_is_the_allow_bits_of_the_register_at_the_address() {
    use sim_types::image::{ALLOW_APART, ALLOW_LOAD};

    let h = Harness::default()
        .at(GATE, gapped::Gapped::default())
        .at(SRAM, Memory::new(0x100))
        .build()
        .expect("the harness builds");
    let plain = h.image_allowance(GATE).expect("a register");
    assert_ne!(plain & ALLOW_LOAD, 0, "storage loads from the image");
    let shown = h.image_allowance(GATE + 8).expect("a register");
    assert_eq!(
        (shown & ALLOW_APART, shown & ALLOW_LOAD),
        (ALLOW_APART, 0),
        "a read method: its view slot, no load"
    );
    assert_eq!(h.image_allowance(GATE + 4), None, "the gap");
    assert_eq!(h.image_allowance(SRAM), None, "a memory");
    assert_eq!(h.image_allowance(0x1000_0000), None, "nothing placed");
}
