//! The `unmodeled` registers of a `#[model]` model (the register list's mark, PWR-031 and the Default Stub's rule,
//! peripheral-model.md "Default stub"), on a harness: storage through the field modes (read-only, write-1-to-clear,
//! write-once, read-clear), the same storage for the debugger and unprivileged software, one `Unmodeled { offset }`
//! per register element at its first read or write, none at a peek, the marks kept by a reset and carried by a
//! snapshot, and no image mapping for a block of only unmodeled registers (mmio.md "Register image").
#![expect(
    clippy::expect_used,
    reason = "test helpers outside #[test] fns; a failed expect is a test failure"
)]

use sim_machine::Harness;
use sim_periph::Warning;
use sim_periph::access::{NeutralAttrs, Request};
use sim_periph::model::Reply;

/// `CR` (modeled storage), `SR` (unmodeled, reset 0x5, `LOCK` read-only), `PAD[2]` (an unmodeled array), and `RST`
/// (a write of 1 resets the model).
macro_rules! probe_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CR @ 0x0 reset 0x0 { V @ 0:8 rw; }
            SR @ 0x4 reset 0x5 unmodeled { FLAGS @ 0:8 rw; LOCK @ 8:8 ro; }
            PAD[2] @ 0x10 stride 0x4 reset 0x0 unmodeled { V @ 0:16 rw; }
            RST @ 0x20 reset 0x0 { GO @ 0 rw; }
        } }
    };
}

/// A model with two unmodeled registers and no code for them.
#[sim_regs_macro::model(regs = probe_regs)]
pub mod probe {
    use sim_periph::FieldWrite;

    /// The model's description.
    pub struct Probe {}

    struct Model {}

    impl Model {
        /// `RST.GO` = 1 resets the model.
        #[write(RST.GO)]
        fn restart(&mut self, req: FieldWrite<ProbeRst, bool>) {
            if req.written() {
                self.reset();
            }
        }
    }
}

const CR: u32 = 0x0;
const SR: u32 = 0x4;
const PAD0: u32 = 0x10;
const PAD1: u32 = 0x14;
const RST: u32 = 0x20;

fn harness() -> Harness {
    Harness::of(probe::Probe::default()).expect("the harness builds")
}

fn unmodeled(offset: u32) -> Warning {
    Warning::Unmodeled { offset }
}

#[test]
fn the_first_access_to_an_unmodeled_register_warns_once_with_its_offset() {
    let mut h = harness();
    h.access(Request::write(CR, 0x12));
    assert_eq!(h.access(Request::read(CR)), Reply::ok(0x12));
    assert_eq!(h.warnings(), [], "a modeled register doesn't warn");
    assert_eq!(
        h.access(Request::read(SR)),
        Reply::ok(0x5),
        "the reset value"
    );
    assert_eq!(h.warnings(), [unmodeled(SR)], "the first read warns");
    assert_eq!(h.access(Request::read(SR)), Reply::ok(0x5));
    h.access(Request::write(SR, 0xFFFF));
    assert_eq!(h.warnings(), [unmodeled(SR)], "later accesses don't");
    assert_eq!(
        h.access(Request::read(SR)),
        Reply::ok(0xFF),
        "a write is stored through the field modes: LOCK is read-only"
    );
}

#[test]
fn each_unmodeled_register_element_warns_on_its_own() {
    let mut h = harness();
    assert_eq!(h.access(Request::read(SR)), Reply::ok(0x5));
    h.access(Request::write(PAD1, 0x1234));
    assert_eq!(
        h.warnings(),
        [unmodeled(SR), unmodeled(PAD1)],
        "the other register warns on its own, at its first write"
    );
    assert_eq!(h.access(Request::read(PAD1)), Reply::ok(0x1234));
    assert_eq!(h.access(Request::read(PAD0)), Reply::ok(0));
    assert_eq!(
        h.warnings(),
        [unmodeled(SR), unmodeled(PAD1), unmodeled(PAD0)],
        "each element of an array has its own warning"
    );
}

#[test]
fn a_peek_reads_the_storage_without_a_warning() {
    let mut h = harness();
    assert_eq!(h.peek(SR), Some(0x5));
    assert_eq!(h.warnings(), [], "a peek never warns");
    assert_eq!(h.access(Request::read(SR)), Reply::ok(0x5));
    assert_eq!(
        h.warnings(),
        [unmodeled(SR)],
        "the first bus access still warns"
    );
}

#[test]
fn a_reset_restores_the_storage_and_keeps_the_marks() {
    let mut h = harness();
    h.access(Request::write(SR, 0x0A));
    h.access(Request::write(RST, 1));
    assert_eq!(
        h.access(Request::read(SR)),
        Reply::ok(0x5),
        "the reset value again"
    );
    assert_eq!(
        h.warnings(),
        [unmodeled(SR)],
        "a register already warned about stays warned"
    );
}

#[test]
fn a_snapshot_carries_the_storage_and_the_marks() {
    let mut h = harness();
    h.access(Request::write(SR, 0x0A));
    let snapshot = h.snapshot().expect("a snapshot");
    h.access(Request::write(SR, 0x0B));
    h.access(Request::write(PAD0, 7));
    h.restore(&snapshot).expect("the restore");
    let before = h.warnings().len();
    assert_eq!(
        h.access(Request::read(SR)),
        Reply::ok(0x0A),
        "the stored value of the snapshot"
    );
    assert_eq!(h.access(Request::read(PAD0)), Reply::ok(0));
    assert_eq!(
        &h.warnings()[before..],
        [unmodeled(PAD0)],
        "SR was warned about in the snapshot, PAD[0] not"
    );
}

/// The registers of `Silent`: only `unmodeled` ones, as a Default Stub's.
macro_rules! silent_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            window 0x400;
            ID @ 0x0 reset 0x3007_6482 unmodeled { ID @ 0:32 ro; }
            CFG @ 0x4 reset 0x0 unmodeled { V @ 0:8 rw; }
        } }
    };
}

/// A model whose registers are all unmodeled.
#[sim_regs_macro::model(regs = silent_regs)]
pub mod silent {
    /// The model's description.
    pub struct Silent {}

    struct Model {}
}

#[test]
fn a_block_of_only_unmodeled_registers_gets_no_image_mapping_and_still_serves_its_storage() {
    const PROBE: u32 = 0x4000_0000;
    const SILENT: u32 = 0x4000_0400;
    let mut h = Harness::default()
        .at(PROBE, probe::Probe::default())
        .at(SILENT, silent::Silent::default())
        .build()
        .expect("the harness builds");
    h.access(Request::write(PROBE + CR, 0x12));
    assert_eq!(
        h.image_word(PROBE + CR),
        Some(0x12),
        "a block with a register that allows a kind is mapped"
    );
    assert_eq!(h.image_word(SILENT), None, "no word of it can take a kind");
    assert_eq!(h.image_word(SILENT + 4), None);
    assert_eq!(h.access(Request::read(SILENT)), Reply::ok(0x3007_6482));
    h.access(Request::write(SILENT + 4, 0x1FF));
    assert_eq!(h.access(Request::read(SILENT + 4)), Reply::ok(0xFF));
    assert_eq!(h.warnings(), [unmodeled(0), unmodeled(4)]);
    assert_eq!(h.image_word(SILENT), None, "nor after its first accesses");
}

/// The registers of `Modes`: unmodeled, as a Default Stub's, with the field modes the SVD gives flag registers.
/// `SR`: `RDY` read-only, `DONE` write-1-to-clear, reset 0x3. `FLAGS`: `EVT` read-only and cleared by a read,
/// `KEY` write-once, reset 0x1.
macro_rules! modes_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            SR @ 0x0 reset 0x3 unmodeled { RDY @ 0 ro; DONE @ 1 rw + w1c; }
            FLAGS @ 0x4 reset 0x1 unmodeled { EVT @ 0 ro + rc; KEY @ 8:4 rw + wonce; }
        } }
    };
}

/// A model whose unmodeled registers carry write modifiers and a read action.
#[sim_regs_macro::model(regs = modes_regs)]
pub mod modes {
    /// The model's description.
    pub struct Modes {}

    struct Model {}
}

const MODES_SR: u32 = 0x0;
const MODES_FLAGS: u32 = 0x4;

fn modes() -> Harness {
    Harness::of(modes::Modes::default()).expect("the harness builds")
}

#[test]
fn a_store_to_an_unmodeled_register_goes_through_the_write_modifiers() {
    let mut h = modes();
    h.access(Request::write(MODES_SR, 0));
    assert_eq!(
        h.access(Request::read(MODES_SR)),
        Reply::ok(0x3),
        "the read-only bit keeps its value, 0 doesn't clear the w1c bit"
    );
    h.access(Request::write(MODES_SR, 0x3));
    assert_eq!(
        h.access(Request::read(MODES_SR)),
        Reply::ok(0x1),
        "1 clears the w1c bit"
    );
    h.access(Request::write(MODES_FLAGS, 0x500));
    h.access(Request::write(MODES_FLAGS, 0xA00));
    assert_eq!(
        h.peek(MODES_FLAGS).map(|v| v & 0xF00),
        Some(0x500),
        "write-once bits lock at the first write"
    );
}

#[test]
fn a_read_of_an_unmodeled_register_applies_its_read_action_after_its_value() {
    let mut h = modes();
    assert_eq!(
        h.access(Request::read(MODES_FLAGS)),
        Reply::ok(0x1),
        "the value before the read"
    );
    assert_eq!(
        h.access(Request::read(MODES_FLAGS)),
        Reply::ok(0x0),
        "read-clear"
    );
}

#[test]
fn the_debugger_and_unprivileged_software_see_the_same_unmodeled_storage() {
    let mut h = harness();
    assert_eq!(
        h.access(Request::write(PAD0, 0x11).with_attrs(NeutralAttrs::DEBUG)),
        Reply::ok(0)
    );
    assert_eq!(
        h.access(Request::read(PAD0).with_attrs(NeutralAttrs::UNPRIVILEGED)),
        Reply::ok(0x11)
    );
}
