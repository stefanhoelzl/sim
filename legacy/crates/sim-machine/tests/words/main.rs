//! The hidden word view of a `#[model]` model's registers (kept until phase 5 with GPDMA's engine), on a harness:
//! a word read sees every field's write and records every field's cell, a word write lands in every field cell
//! and wakes the readers of the fields it changes, and the locked-bit pattern of GPDMA's engine (GPDMA-022,
//! GPDMA-023) holds.

use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::model::Reply;
use sim_periph::{SimDuration, Warning};

/// `CR` (`EN`, and `MODE`, locked while `EN` = 1), `SET` (a write sets `MODE` through its field cell), `WORD` (reads
/// `CR` through the word view), `PUT` (a write stores its word into `CR` through the word view).
macro_rules! lock_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CR @ 0x0 reset 0x0 { EN @ 0 rw; MODE @ 8:8 rw; }
            SET @ 0x4 reset 0x0 { V @ 0:8 rw; }
            WORD @ 0x8 reset 0x0 { V @ 0:32 ro; }
            PUT @ 0xC reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A model whose `CR` write keeps `MODE` while `EN` = 1, as GPDMA's `keep` does, on the word view.
#[sim_regs_macro::model(regs = lock_regs)]
pub mod lock {
    use sim_periph::FieldWrite;
    use sim_periph::model::Effects;
    use sim_regs_macro::ModelWarning;

    /// The warning of the model.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, ModelWarning)]
    pub enum LockWarning {
        /// A write that would change `MODE` while `EN` = 1: `MODE` kept.
        LockedFieldWrite,
    }

    /// The model's description.
    pub struct Lock {}

    struct Model {}

    impl Model {
        /// `MODE`, a reader of one field's cell.
        pub fn mode(&self) -> u8 {
            *self.cr.mode
        }

        /// `EN`, a reader of the other field's cell.
        pub fn en(&self) -> bool {
            *self.cr.en
        }

        /// `CR` as one word: a reader of every field.
        pub fn whole(&self) -> u32 {
            self.__word_cr()
        }

        /// The locked-bit pattern: the word before, the written one, and `MODE` kept while `EN` = 1.
        #[write(CR)]
        fn cr(&mut self, fx: &mut Effects, req: LockCrWrite) {
            let value = req.written().bits();
            let old = self.__word_cr();
            let locked = if old & 1 != 0 { 0xFF00 } else { 0 };
            if (old ^ value) & locked != 0 {
                fx.warn(LockWarning::LockedFieldWrite);
            }
            self.__set_word_cr(value & !locked | old & locked);
        }

        #[write(SET.V)]
        fn set(&mut self, req: FieldWrite<LockSet, u8>) {
            *self.cr.mode = req.written();
        }

        #[read(WORD.V)]
        fn word(&self) -> u32 {
            self.__word_cr()
        }

        #[write(PUT.V)]
        fn put(&mut self, req: FieldWrite<LockPut, u32>) {
            self.__set_word_cr(req.written());
        }
    }
}

const CR: u32 = 0x0;
const SET: u32 = 0x4;
const WORD: u32 = 0x8;
const PUT: u32 = 0xC;

#[test]
fn a_word_read_sees_each_field_write() {
    let mut h = Harness::of(lock::Lock::default()).expect("the harness builds");
    h.access(Request::write(SET, 0x5A));
    assert_eq!(
        h.access(Request::read(WORD)),
        Reply::ok(0x5A00),
        "MODE through its field cell"
    );
    h.access(Request::write(CR, 0x1));
    assert_eq!(
        h.access(Request::read(WORD)),
        Reply::ok(0x1),
        "EN and MODE through the register's write"
    );
}

#[test]
fn a_word_write_lands_in_every_field_cell_and_wakes_their_readers() {
    let d = lock::Lock::default();
    let (mode, en, whole) = (d.mode(), d.en(), d.whole());
    let mut h = Harness::of(d).expect("the harness builds");
    h.advance(SimDuration::from_ps(10));
    h.access(Request::write(PUT, 0x3301));
    let put = h.now();
    assert_eq!(
        h.access(Request::read(CR)),
        Reply::ok(0x3301),
        "every field stored"
    );
    assert_eq!(h.history(&mode), [(put, 0x33)], "MODE's reader woke");
    assert_eq!(h.history(&en), [(put, true)], "EN's reader woke");
    h.advance(SimDuration::from_ps(10));
    h.access(Request::write(SET, 0x44));
    let set = h.now();
    assert_eq!(
        h.history(&whole),
        [(put, 0x3301), (set, 0x4401)],
        "the word's reader woke at each field's change"
    );
    h.advance(SimDuration::from_ps(10));
    h.access(Request::write(PUT, 0x4401));
    assert_eq!(h.history(&mode).len(), 2, "an unchanged word wakes nobody");
}

#[test]
fn the_lock_pattern_keeps_the_locked_field_and_warns() {
    let mut h = Harness::of(lock::Lock::default()).expect("the harness builds");
    h.access(Request::write(CR, 0x2200));
    assert_eq!(
        h.access(Request::read(CR)),
        Reply::ok(0x2200),
        "unlocked while EN = 0"
    );
    h.access(Request::write(CR, 0x2201));
    assert_eq!(h.warnings(), [], "MODE unchanged: no warning");
    h.access(Request::write(CR, 0x7701));
    assert_eq!(
        h.access(Request::read(CR)),
        Reply::ok(0x2201),
        "MODE kept while EN = 1"
    );
    assert_eq!(
        h.warnings(),
        [Warning::from(lock::LockWarning::LockedFieldWrite)]
    );
    h.access(Request::write(CR, 0x7700));
    assert_eq!(
        h.access(Request::read(CR)),
        Reply::ok(0x2200),
        "EN cleared, MODE still kept by the write that clears it"
    );
    h.access(Request::write(CR, 0x7700));
    assert_eq!(
        h.access(Request::read(CR)),
        Reply::ok(0x7700),
        "writable again"
    );
}
