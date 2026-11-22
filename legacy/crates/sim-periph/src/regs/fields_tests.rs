//! The field requests: what each accessor gives, and which of them are recorded reads.

use sim_types::track::{self, RowPlace};

use super::*;
use crate::{Attrs, Instant, Mmio};

/// A register marker as `#[model]` generates one, whose written value is the plain word.
#[derive(Clone, Copy, Debug)]
enum Reg {}

impl WrittenRegister for Reg {
    type Written = u32;

    fn of_bits(bits: u32) -> u32 {
        bits
    }
}

/// A halfword access at lane 2 of a register, by unprivileged software.
fn req() -> AccessRequest {
    let mmio = Mmio::new(0x2, Size::Half, Instant::ZERO).with(Attrs::UNPRIVILEGED);
    AccessRequest::new(mmio, 0, 0xFFFF_0000)
}

/// Whether `f` read a cell outside its frame: its result is unmemoizable.
fn unmemoizable<R>(f: impl FnOnce() -> R) -> bool {
    track::frame(RowPlace::UNPLACED, &mut Vec::new(), f)
        .2
        .unknown
}

#[test]
fn a_request_attribute_read_is_recorded() {
    let (read, write) = (
        field_read::<Reg>(req()),
        field_write::<Reg, u8>(req(), 0x1234_0000, (0x000F_0000, 16)),
    );
    assert!(unmemoizable(|| *read.attrs() == NeutralAttrs::UNPRIVILEGED));
    assert!(unmemoizable(|| *write.attrs() == NeutralAttrs::UNPRIVILEGED));
    assert!(
        unmemoizable(|| read.size()),
        "the size, a recorded read too"
    );
    assert!(
        unmemoizable(|| write.lanes()),
        "the lanes, a recorded read too"
    );
    assert!(
        !unmemoizable(|| write.written()),
        "the written value isn't one"
    );
    assert!(!unmemoizable(|| write.register()));
}

#[test]
fn a_field_request_gives_its_access() {
    let read = field_read::<Reg>(req());
    let write = field_write::<Reg, u8>(req(), 0x1234_0000, (0x000F_0000, 16));
    let copied = (read, write);
    assert_eq!(
        (copied.0.size(), copied.0.lanes(), *copied.0.attrs()),
        (Size::Half, 0xFFFF_0000, NeutralAttrs::UNPRIVILEGED)
    );
    assert_eq!(
        (write.written(), write.register(), write.size()),
        (0x4, 0x1234_0000, Size::Half)
    );
    assert!(format!("{read:?}").starts_with("FieldRead { req: AccessRequest {"));
    assert!(format!("{write:?}").starts_with("FieldWrite { req: AccessRequest {"));
    assert!(format!("{write:?}").contains("data: 305397760, value: 4"));
}
