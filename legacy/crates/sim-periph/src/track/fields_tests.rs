//! Register fields as cells: the field cells of a `#[model]` model's register list, their reads through the field
//! paths and the bus, and the writes of the bus semantics and of model code, field by field.

use std::num::NonZeroU32;

use sim_types::track::{self, Row, RowPlace};

use super::memo::Change;
use super::tests::Fixture;
use super::*;
use crate::model::{Description, Effects, ModelDef};
use crate::regs::Access;
use crate::regs::image::Images;
use crate::{Instant, Mmio, ReadMemos, Size};

/// The register list of [`fields`]: `CR1` with `UE` (bit 0) and `TXEIE` (bit 7); `ISR` with the read-clear `RXNE`
/// (bit 5) and the write-1-to-clear `TC` (bit 6), set at reset because model code only clears it; `KEY`, a
/// write-once byte; `DR`, one field of the whole word; `CH[2]` with `EN` (bits 0-3) and `PRIO` (bits 4-7).
macro_rules! field_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CR1 @ 0x0 reset 0x0 { UE @ 0 rw; TXEIE @ 7 rw; }
            ISR @ 0x4 reset 0x40 { RXNE @ 5 rw + rc; TC @ 6 rw + w1c; }
            KEY @ 0x8 reset 0x0 { KEY @ 0:8 rw + wonce; }
            DR @ 0xC reset 0x0 { DR @ 0:32 rw; }
            CH[2] @ 0x10 stride 0x4 reset 0x0 { EN @ 0:4 rw; PRIO @ 4:4 rw; }
        } }
    };
}

/// A model of register fields only: model code is where a field path becomes a cell, so the tests read and write
/// the fields through these methods.
#[sim_regs_macro::model(regs = field_regs)]
mod fields {
    /// The description of the model.
    pub struct Fields {}

    struct Model {}

    impl Model {
        pub(super) fn ue(&self) -> bool {
            *self.cr1.ue
        }

        pub(super) fn txeie(&self) -> bool {
            *self.cr1.txeie
        }

        pub(super) fn rxne(&self) -> bool {
            *self.isr.rxne
        }

        pub(super) fn tc(&self) -> bool {
            *self.isr.tc
        }

        pub(super) fn key(&self) -> u8 {
            *self.key.key
        }

        pub(super) fn dr(&self) -> u32 {
            *self.dr.dr
        }

        /// `EN` and `PRIO` of `CH[c]`.
        pub(super) fn ch(&self, c: usize) -> (u8, u8) {
            (*self.ch[c].en, *self.ch[c].prio)
        }

        /// Builds the view of `CH[c]` and reads none of its fields.
        pub(super) fn view_ch(&self, c: usize) {
            let _view = &self.ch[c];
        }

        /// `EN` of `CH[c]`, read through the element's view.
        pub(super) fn en_by_view(&self, c: usize) -> u8 {
            let ch = &self.ch[c];
            *ch.en
        }

        pub(super) fn set_ue(&mut self, ue: bool) {
            *self.cr1.ue = ue;
        }

        pub(super) fn set_dr(&mut self, dr: u32) {
            *self.dr.dr = dr;
        }

        /// Sets `EN` and `PRIO` of `CH[c]`.
        pub(super) fn set_ch(&mut self, c: usize, en: u8, prio: u8) {
            *self.ch[c].en = en;
            *self.ch[c].prio = prio;
        }

        pub(super) fn set_rxne(&mut self) {
            *self.isr.rxne = true;
        }

        /// Whether a copy of the register storage equals it, and the cells a read of the copy's `ISR` word records
        /// (`f` runs the read).
        pub(super) fn copy_of_the_storage(&self, f: impl FnOnce(&dyn Fn())) -> bool {
            use crate::regs::RegisterBlock as _;
            let copy = self.__regs.clone();
            f(&|| _ = copy.word(1));
            copy == self.__regs
        }

        /// Drops a copy of the register storage.
        pub(super) fn drop_a_copy(&self) {
            drop(self.__regs.clone());
        }

        /// Assigns the register storage whole, a copy of itself.
        pub(super) fn assign_the_storage(&mut self) {
            self.__regs = self.__regs.clone();
        }
    }
}

/// The model of [`fields`].
type FieldsModel = <fields::Fields as Description>::Model;

/// A `#[model]` model as the tracking holds it: its cells are those [`ModelDef::visit_cells`] visits.
struct Placed<M>(M);

impl<M> CellsSeal for Placed<M> {}

impl<M: ModelDef> Cells for Placed<M> {
    fn visit_cells(&mut self, v: &mut CellVisitor<'_>) {
        ModelDef::visit_cells(&mut self.0, v);
    }
}

/// The field cells of [`fields`]: its fields numbered consecutively in storage order, each register's fields in
/// bit order.
const UE: u32 = 0;
const TXEIE: u32 = 1;
const RXNE: u32 = 2;
const TC: u32 = 3;
const KEY: u32 = 4;
const DR: u32 = 5;
const CH0: [u32; 2] = [6, 7];
const CH1: [u32; 2] = [8, 9];
/// The cell count of [`fields`]: its ten fields.
const CELLS: u32 = 10;
/// No cell.
const NOTHING: [u32; 0] = [];

/// A fresh model of [`fields`].
fn model() -> FieldsModel {
    fields::Fields::default().create()
}

/// The tracking of a model of [`fields`] with `memos` memos.
fn placed(memos: usize) -> Fixture<Placed<FieldsModel>> {
    Fixture::with(Placed(model()), memos)
}

/// The decoded word access at `offset` of model `M`, at 0.
fn at<M: ModelDef>(offset: u32) -> (Access, Mmio) {
    let regs = M::REGISTERS.expect("a register list");
    let located = (regs.locate)(offset, Size::Word).expect("a word access decodes");
    let access = located.expect("a register");
    (access, Mmio::new(offset, Size::Word, Instant::ZERO))
}

/// A bus write of the word `value` at `offset` of `m`.
fn bus_write<M: ModelDef>(m: &mut M, offset: u32, value: u32) {
    let (access, mmio) = at::<M>(offset);
    let mut warnings = Vec::new();
    let regs = M::REGISTERS.expect("a register list");
    (regs.write)(m, access, mmio, value, &mut Effects::new(&mut warnings)).expect("a plain write");
}

/// A bus read of the word at `offset` of `m`.
fn bus_read<M: ModelDef>(m: &mut M, offset: u32) -> u32 {
    let (access, mmio) = at::<M>(offset);
    let mut warnings = Vec::new();
    let fx = &mut Effects::new(&mut warnings);
    let regs = M::REGISTERS.expect("a register list");
    (regs.read)(m, access, mmio, &mut ReadMemos::off(), fx).expect("a plain read")
}

/// The pure bus read of the word at `offset` of `m`: a register without a read action.
fn word<M: ModelDef>(m: &M, offset: u32) -> u32 {
    let (access, mmio) = at::<M>(offset);
    let regs = M::REGISTERS.expect("a register list");
    let read = (regs.read_pure)(m, access, mmio, &mut ReadMemos::off());
    read.expect("a pure read").expect("a plain read")
}

/// The row of the fixture's cells: from word 1, one word.
const ROW: RowPlace = RowPlace::new(NonZeroU32::MIN, CELLS);

/// The owner of [`ROW`] in these tests.
const OWNER: u64 = u64::MAX - 1;

/// The cells `change` writes in an operation, under the watch `watch`.
fn logged_under<M>(m: &mut M, watch: [&[u64]; 2], change: impl FnOnce(&mut M)) -> Vec<u32> {
    track::install(OWNER, (0, track::fresh_tag()), ROW, watch);
    let mark = track::enter();
    let _ = track::take(OWNER, ROW, &mark, none(), &mut Vec::new());
    change(m);
    let mut log = Vec::new();
    let closed = track::take(OWNER, ROW, &mark, watch, &mut log);
    track::leave(mark);
    assert_eq!(closed, track::Closed::Kept, "no cell replaced");
    track::ids(&log)
}

/// The cells `change` writes in an operation, every cell watched.
fn logged<M>(m: &mut M, change: impl FnOnce(&mut M)) -> Vec<u32> {
    logged_under(m, all(), change)
}

/// The ids of a frame's words, with [`CellId::NONE`] last for a cell outside the row.
fn with_unknown(mut ids: Vec<u32>, recorded: track::Recorded) -> Vec<u32> {
    if recorded.unknown {
        ids.push(CellId::NONE.index());
    }
    ids
}

/// The cells `read` records in a frame.
fn recorded(read: impl FnOnce()) -> Vec<u32> {
    let mut reads = Vec::new();
    let ((), _, recorded) = track::frame(ROW, &mut reads, read);
    with_unknown(track::ids(&reads), recorded)
}

/// The cells `read` records in a route walk.
fn walked(read: impl FnOnce()) -> Vec<u32> {
    let mut reads = Vec::new();
    track::walk(track::Table::Slot(Row::FIRST), &mut reads, read);
    reads.iter().filter_map(|r| ROW.local(r.cell)).collect()
}

#[test]
fn a_model_s_field_cells_follow_one_another_from_its_base_one_mark_per_word() {
    let f = placed(0);
    let m = &f.model.0;
    assert_eq!(recorded(|| _ = (m.rxne(), m.tc())), [RXNE, TC]);
    assert_eq!(recorded(|| _ = m.dr()), [DR], "one field of the whole word");
    assert_eq!(recorded(|| _ = m.ch(1)), CH1);
    let mut changed = Vec::new();
    let mut models = (Placed(model()), Placed(model()));
    let mut framework = super::cell::FrameworkCells::default();
    let place = RowPlace::new(NonZeroU32::MIN, 64 + CELLS);
    let mut v = CellVisitor::new(
        (Row::FIRST, place),
        &mut changed,
        &mut framework,
        Images::off(),
    );
    models.0.visit_cells(&mut v);
    models.1.visit_cells(&mut v);
    assert_eq!(
        v.count(),
        64 + CELLS,
        "the second model's fields from the next word of the dirty buffer"
    );
    assert_eq!(
        changed,
        [(0, 0x3FF), (1, 0x3FF)],
        "the field cells of each model, one mark per dirty word"
    );
    changed.clear();
    let mut framework = super::cell::FrameworkCells::default();
    let mut v = CellVisitor::new(
        (Row::FIRST, place),
        &mut changed,
        &mut framework,
        Images::off(),
    );
    models.0.visit_cells(&mut v);
    assert!(changed.is_empty(), "the same base: no cell changed");
}

/// `A` and `B`: one field each.
macro_rules! plain_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            A @ 0x0 reset 0x0 { A @ 0:8 rw; }
            B @ 0x4 reset 0x0 { B @ 0:8 rw; }
        } }
    };
}

/// A model of two registers of one field each.
#[sim_regs_macro::model(regs = plain_regs)]
mod plain {
    /// The description of the model.
    pub struct Plain {}

    struct Model {}

    impl Model {
        pub(super) fn a(&self) -> u8 {
            *self.a.a
        }

        pub(super) fn b(&self) -> u8 {
            *self.b.b
        }
    }
}

#[test]
fn a_model_of_one_field_per_word_has_one_cell_per_word() {
    let f = Fixture::with(Placed(plain::Plain::default().create()), 0);
    let m = &f.model.0;
    let cells = [recorded(|| _ = m.a()), recorded(|| _ = m.b())];
    assert_eq!(
        cells,
        [[0], [1]],
        "no lanes: the words' cells follow one another"
    );
}

/// A word read through the bus records the cells of all the fields of its register; a field path records its
/// field's cell only.
#[test]
fn a_word_read_records_every_field_cell_and_a_field_path_its_own() {
    let f = placed(0);
    let m = &f.model.0;
    assert_eq!(recorded(|| _ = word(m, 0x0)), [UE, TXEIE]);
    assert_eq!(recorded(|| _ = m.txeie()), [TXEIE]);
    assert_eq!(recorded(|| _ = m.ue()), [UE]);
    assert_eq!(recorded(|| _ = word(m, 0x10)), CH0);
    assert_eq!(
        (recorded(|| _ = word(m, 0xC)), recorded(|| _ = m.ch(1))),
        (vec![DR], CH1.to_vec()),
        "a read of a register: its field cells"
    );
}

#[test]
fn a_walk_names_each_field_cell_a_read_records() {
    let f = placed(0);
    let m = &f.model.0;
    assert_eq!(walked(|| _ = word(m, 0x0)), [UE, TXEIE]);
    assert_eq!(walked(|| _ = m.txeie()), [TXEIE]);
}

/// A field is one cell: a memo of one field stays green on a write of another field of its word and goes red on
/// a write of its own; a memo of the whole word goes red on a write of any field.
#[test]
fn a_field_reader_stays_green_on_a_write_of_another_field_of_its_word() {
    let mut f = placed(4);
    let eval_all = |f: &mut Fixture<Placed<FieldsModel>>| {
        f.eval(0, |r| u32::from(r.0.rxne()) | u32::from(r.0.tc()) << 1);
        f.eval(1, |r| u32::from(r.0.ue()));
        f.eval(2, |r| u32::from(r.0.txeie()));
        f.eval(3, |r| word(&r.0, 0x0));
    };
    eval_all(&mut f);
    f.operation(|r| r.0.set_rxne());
    let red = |f: &Fixture<Placed<FieldsModel>>| (f.red(0), f.red(1), f.red(2), f.red(3));
    assert_eq!(red(&f), (true, false, false, false), "RXNE: another word");
    eval_all(&mut f);
    f.operation(|r| bus_write(&mut r.0, 0x0, 0x80));
    assert_eq!(
        red(&f),
        (false, false, true, true),
        "TXEIE written: its reader and the reader of the word, not UE's"
    );
    assert_eq!(f.eval(2, |r| u32::from(r.0.txeie())), (Change::Changed, 1));
    eval_all(&mut f);
    f.operation(|r| bus_write(&mut r.0, 0x0, 0x81));
    assert_eq!(red(&f), (false, true, false, true), "UE written");
}

#[test]
fn a_memo_of_a_word_goes_red_on_a_write_of_that_word_only() {
    let mut f = placed(2);
    f.eval(0, |r| word(&r.0, 0xC));
    f.eval(1, |r| word(&r.0, 0x0));
    f.operation(|r| r.0.set_dr(5));
    assert!(f.red(0));
    assert!(!f.red(1), "another word");
    assert_eq!(f.eval(0, |r| word(&r.0, 0xC)), (Change::Changed, 5));
}

#[test]
fn a_store_marks_the_fields_it_changes_and_nothing_if_it_changes_none() {
    let mut f = placed(0);
    let m = &mut f.model.0;
    assert_eq!(logged(m, |m| bus_write(m, 0xC, 0)), NOTHING);
    assert_eq!(logged(m, |m| bus_write(m, 0xC, 7)), [DR]);
    assert_eq!(
        logged(m, |m| bus_write(m, 0x10, 0x21)),
        CH0,
        "two fields changed: both"
    );
    assert_eq!(
        logged(m, |m| bus_write(m, 0x10, 0x41)),
        [CH0[1]],
        "two bits of one field changed: that field"
    );
}

/// The word-level fast path: a store to a word with no watched field lists nothing; with one watched field, it
/// lists the watched field cells it changed.
#[test]
fn a_store_lists_only_the_watched_fields_it_changes() {
    let mut f = placed(0);
    let m = &mut f.model.0;
    let watch_txeie: [&[u64]; 2] = [&[1 << TXEIE], &[0]];
    assert_eq!(
        logged_under(m, watch_txeie, |m| bus_write(m, 0xC, 1)),
        NOTHING,
        "no watched field in the word"
    );
    assert_eq!(
        logged_under(m, watch_txeie, |m| bus_write(m, 0x0, 0x1)),
        NOTHING,
        "UE changed, TXEIE is watched"
    );
    assert_eq!(
        logged_under(m, watch_txeie, |m| bus_write(m, 0x0, 0x80)),
        [TXEIE],
        "both changed: the watched one"
    );
}

#[test]
fn the_bus_semantics_log_the_fields_they_change() {
    let mut f = placed(0);
    let m = &mut f.model.0;
    assert_eq!(
        logged(m, FieldsModel::set_rxne),
        [RXNE],
        "the model sets RXNE; TC is set from reset"
    );
    assert_eq!(
        logged(m, |m| bus_write(m, 0x4, 0x60)),
        [TC],
        "the w1c clear"
    );
    assert_eq!(logged(m, |m| _ = bus_read(m, 0x4)), [RXNE], "the rc read");
    assert_eq!(
        logged(m, |m| _ = bus_read(m, 0x4)),
        NOTHING,
        "nothing left to clear"
    );
    assert_eq!(
        logged(m, |m| bus_write(m, 0x0, 0)),
        NOTHING,
        "a write that changes no bit"
    );
    assert_eq!(logged(m, |m| bus_write(m, 0x0, 0x80)), [TXEIE]);
}

#[test]
fn a_write_once_lock_is_no_field_change() {
    let mut f = placed(0);
    let m = &mut f.model.0;
    assert_eq!(
        logged(m, |m| bus_write(m, 0x8, 0)),
        NOTHING,
        "only the lock changed"
    );
    assert_eq!(logged(m, |m| bus_write(m, 0x8, 0x12)), NOTHING, "locked");
    assert_eq!(m.key(), 0);
}

#[test]
fn an_element_write_logs_its_fields() {
    let mut f = placed(2);
    f.eval(0, |r| word(&r.0, 0x14));
    f.eval(1, |r| word(&r.0, 0x10));
    f.operation(|r| r.0.set_ch(1, 3, 0));
    assert!(f.red(0));
    assert!(!f.red(1), "another element");
    assert_eq!(logged(&mut f.model.0, |m| m.set_ch(1, 3, 1)), [CH1[1]]);
    assert_eq!(recorded(|| _ = f.model.0.key()), [KEY], "KEY's one field");
}

#[test]
fn a_model_not_visited_yet_reads_unknown_cells_and_writes_none() {
    let mut m = model();
    let none = CellId::NONE.index();
    assert_eq!(recorded(|| _ = m.txeie()), [none]);
    let ((), wrote, _) = track::frame(ROW, &mut Vec::new(), || {
        assert_eq!(
            logged(&mut m, |m| m.set_ue(true)),
            NOTHING,
            "no place: the scratch word"
        );
    });
    assert_eq!(wrote, track::Wrote::Cells, "but the write happened");
}

#[test]
fn a_word_s_table_maps_each_changed_bit_to_the_cell_of_its_field() {
    let fields_of = |fields, bits| crate::regs::WordFields::of(0, fields).changed(bits);
    let cr1 = 0x1 | 0x80;
    assert_eq!(fields_of(cr1, 0), 0, "no change");
    assert_eq!(fields_of(cr1, 0x80), 0b10, "the second field's cell");
    assert_eq!(fields_of(cr1, 0x81), 0b11, "both fields");
    assert_eq!(
        fields_of(cr1, 0x2),
        0b01,
        "a bit between two fields: the lower one's"
    );
    assert_eq!(
        fields_of(cr1, 0x100),
        0b10,
        "a bit above the highest field: its"
    );
    assert_eq!(
        fields_of(0x10, 0x1),
        0b1,
        "a bit below the lowest field: its"
    );
    assert_eq!(fields_of(0x1 | 0x10, 0xF0), 0b10, "four bits of one field");
    assert_eq!(fields_of(1 << 31, u32::MAX), 1);
    assert_eq!(
        fields_of(0x1 | 0x10, 0x8000_0001),
        0b11,
        "a bit of each, the top bit last"
    );
}

#[test]
fn a_run_has_one_cell_per_field() {
    let fields_of = |fields, bits| crate::regs::WordFields::of(0, fields).changed(bits);
    let run_of = |fields| crate::regs::WordFields::of(0, fields).run;
    assert_eq!(
        fields_of(u32::MAX, 1 << 31),
        1 << 31,
        "32 fields: the top one"
    );
    assert_eq!(
        (run_of(1), run_of(0x81), run_of(u32::MAX)),
        (1, 0b11, u32::MAX)
    );
    assert_eq!(run_of(0), 0);
}

/// A watch of every cell of the row, and of none.
fn all() -> [&'static [u64]; 2] {
    [&[u64::MAX], &[0]]
}

fn none() -> [&'static [u64]; 2] {
    [&[0], &[0]]
}

/// TIM `CR1` and USART `CR1` with the field lists `svd2regs` emits for them (`sim-periph-stm32` `regs/tim.rs`,
/// `regs/usart_v4.rs`; `EOBIE` without its parameter).
macro_rules! stm32_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            TIM_CR1 @ 0x0 reset 0x0 {
                CEN @ 0:1 rw;
                UDIS @ 1:1 rw;
                URS @ 2:1 rw;
                OPM @ 3:1 rw;
                DIR @ 4:1 rw;
                CMS @ 5:2 rw;
                ARPE @ 7:1 rw;
                CKD @ 8:2 rw;
                UIFREMAP @ 11:1 rw;
                DITHEN @ 12:1 rw;
            }
            USART_CR1 @ 0x4 reset 0x0 {
                UE @ 0:1 rw;
                UESM @ 1:1 rw;
                RE @ 2:1 rw;
                TE @ 3:1 rw;
                IDLEIE @ 4:1 rw;
                RXFNEIE @ 5:1 rw;
                TCIE @ 6:1 rw;
                TXFNFIE @ 7:1 rw;
                PEIE @ 8:1 rw;
                PS @ 9:1 rw;
                PCE @ 10:1 rw;
                WAKE @ 11:1 rw;
                M0 @ 12:1 rw;
                MME @ 13:1 rw;
                CMIE @ 14:1 rw;
                OVER8 @ 15:1 rw;
                DEDT @ 16:5 rw;
                DEAT @ 21:5 rw;
                RTOIE @ 26:1 rw;
                EOBIE @ 27:1 rw;
                M1 @ 28:1 rw;
                FIFOEN @ 29:1 rw;
                TXFEIE @ 30:1 rw;
                RXFFIE @ 31:1 rw;
            }
        } }
    };
}

/// The two control registers: the getters of TIM `CR1.CEN` and `CR1.ARPE` and USART `CR1.UE` and `CR1.TXFNFIE`.
#[sim_regs_macro::model(regs = stm32_regs)]
mod stm32 {
    /// The description of the model.
    pub struct Stm32 {}

    struct Model {}

    impl Model {
        pub(super) fn cen(&self) -> u32 {
            u32::from(*self.tim_cr1.cen)
        }

        pub(super) fn arpe(&self) -> u32 {
            u32::from(*self.tim_cr1.arpe)
        }

        pub(super) fn ue(&self) -> u32 {
            u32::from(*self.usart_cr1.ue)
        }

        pub(super) fn txfnfie(&self) -> u32 {
            u32::from(*self.usart_cr1.txfnfie)
        }
    }
}

/// A memo of TIM `CR1.CEN` stays green when `CR1.ARPE` changes and goes red when `CEN` changes; the same for
/// USART `CR1.TXFNFIE` against `CR1.UE`.
#[test]
fn a_memo_of_one_stm32_control_field_stays_green_on_a_change_of_another() {
    type Model = <stm32::Stm32 as Description>::Model;
    let mut f = Fixture::with(Placed(stm32::Stm32::default().create()), 2);
    let (tim, usart) = (0x0, 0x4);
    let store = |f: &mut Fixture<Placed<Model>>, offset, value| {
        f.operation(|r| bus_write(&mut r.0, offset, value));
    };
    f.eval(0, |r| r.0.cen());
    f.eval(1, |r| r.0.txfnfie());
    store(&mut f, tim, 0x80);
    store(&mut f, usart, 0x1);
    assert_eq!((f.red(0), f.red(1)), (false, false), "ARPE and UE changed");
    store(&mut f, tim, 0x81);
    store(&mut f, usart, 0x81);
    assert_eq!(
        (f.red(0), f.red(1)),
        (true, true),
        "CEN and TXFNFIE changed"
    );
    assert_eq!(f.eval(0, |r| r.0.cen()), (Change::Changed, 1));
    f.eval(1, |r| r.0.arpe());
    store(&mut f, tim, 0x1);
    assert!(f.red(1), "ARPE's memo: ARPE changed");
    assert!(!f.red(0), "CEN's memo: CEN kept");
    f.eval(1, |r| r.0.ue());
    store(&mut f, usart, 0x80);
    assert!(f.red(1), "UE's memo: UE changed");
}

/// A field store and the recompute of a field's memo are hot paths (coding-guidelines.md "Runtime hygiene"): once
/// warmed, a store that changes a watched field, the take, and the memo's recompute allocate nothing.
#[test]
fn a_warmed_field_store_and_field_memo_recompute_allocate_nothing() {
    let mut f = placed(1);
    let round = |f: &mut Fixture<Placed<FieldsModel>>, value: u32| {
        f.operation(|r| bus_write(&mut r.0, 0x0, value));
        f.eval(0, |r| u32::from(r.0.txeie()))
    };
    for value in [0x80, 0x1, 0x80, 0x1] {
        round(&mut f, value);
    }
    let info = allocation_counter::measure(|| {
        assert_eq!(round(&mut f, 0x81), (Change::Changed, 1));
        assert_eq!(round(&mut f, 0x1), (Change::Changed, 0));
    });
    assert_eq!(info.count_total, 0);
}

#[test]
fn a_copy_of_a_storage_is_not_visited_and_equals_it() {
    let f = placed(0);
    let mut reads = Vec::new();
    let equal = f.model.0.copy_of_the_storage(|read| reads = recorded(read));
    assert!(equal, "the places of the cells are no state");
    assert_eq!(
        reads,
        [CellId::NONE.index()],
        "a copy's cells have no place"
    );
}

/// A storage dropped in an operation of its owner (`self.__regs` assigned whole) lists the field cells of each of
/// its words, and the take says a cell was replaced; a copy, which has no place, lists nothing.
#[test]
fn a_storage_assigned_whole_records_the_replacement_of_every_field_cell() {
    let mut f = placed(0);
    track::install(OWNER, (0, track::fresh_tag()), ROW, all());
    let mark = track::enter();
    let _ = track::take(OWNER, ROW, &mark, none(), &mut Vec::new());
    f.model.0.drop_a_copy();
    let mut log = Vec::new();
    let copy = track::take(OWNER, ROW, &mark, all(), &mut log);
    assert_eq!((copy, log.len()), (track::Closed::Kept, 0), "a copy");
    f.model.0.assign_the_storage();
    let closed = track::take(OWNER, ROW, &mark, all(), &mut log);
    track::leave(mark);
    assert_eq!(closed, track::Closed::Replaced);
    assert_eq!(track::ids(&log), (0..CELLS).collect::<Vec<_>>());
}

/// `FOLD` with the method field `A` and the storage field `B`; `OWN`, a register with a register write method, with
/// the fields `V` and `W`.
macro_rules! method_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            FOLD @ 0x0 reset 0x30 { A @ 0:4 rw; B @ 4:4 rw; }
            OWN @ 0x4 reset 0x0 { V @ 0:4 rw; W @ 4:4 rw; }
        } }
    };
}

/// Write methods that store a field twice in one register write, the second time back to its value before.
#[sim_regs_macro::model(regs = method_regs)]
mod methods {
    use crate::FieldWrite;

    /// The description of the model.
    pub struct Methods {}

    struct Model {}

    impl Model {
        #[write(FOLD.A)]
        fn a(&mut self, req: FieldWrite<MethodsFold, u8>) {
            let b = *self.fold.b;
            *self.fold.b = 0xF;
            *self.fold.b = b;
            *self.fold.a = req.written();
        }

        #[write(OWN)]
        fn own(&mut self, req: MethodsOwnWrite) {
            *self.own.w = 0xF;
            *self.own.w = 0;
            *self.own.v = req.written().bits().to_le_bytes()[0] & 0xF;
        }
    }
}

/// The field cells of [`methods`]: `FOLD.A`, `FOLD.B`, `OWN.V`, `OWN.W`.
const FOLD_A: u32 = 0;
const OWN_V: u32 = 2;
const OWN_W: u32 = 3;

/// The tracked stores and the written cells of `change`.
fn stores_and_cells<M>(m: &mut M, change: impl FnOnce(&mut M)) -> (u32, Vec<u32>) {
    let before = track::lane_writes();
    let cells = logged(m, change);
    (track::lane_writes().wrapping_sub(before), cells)
}

/// The stores of a register write with field methods fold into one tracked store at its end, which records the
/// fields the write changed: `A`'s method stores `B` twice and `A` once, and `B` ends as before.
#[test]
fn one_tracked_store_per_register_write() {
    let mut f = Fixture::with(Placed(methods::Methods::default().create()), 0);
    let m = &mut f.model.0;
    assert_eq!(
        stores_and_cells(m, |m| bus_write(m, 0x0, 0x37)),
        (1, vec![FOLD_A]),
        "one store; `B` stored and back: no change"
    );
    assert_eq!(bus_read(m, 0x0), 0x37);
}

/// A register write method stores at once: each of its three stores is tracked and records the fields it changed,
/// `W` too, though its second store sets it back.
#[test]
fn a_register_write_method_records_each_changed_field() {
    let mut f = Fixture::with(Placed(methods::Methods::default().create()), 0);
    let m = &mut f.model.0;
    assert_eq!(
        stores_and_cells(m, |m| bus_write(m, 0x4, 0x5)),
        (3, vec![OWN_V, OWN_W])
    );
    assert_eq!(bus_read(m, 0x4), 0x5);
}

/// An element's view records nothing when it is built; a read through one of its cells records that field's cell
/// only, so a memo of it stays green on a write of another field of the element and turns red on a write of its own.
#[test]
fn an_element_view_records_only_the_field_read_through_it() {
    let mut f = placed(1);
    let m = &f.model.0;
    assert_eq!(recorded(|| m.view_ch(1)), NOTHING, "the view alone");
    assert_eq!(recorded(|| _ = m.en_by_view(1)), [CH1[0]], "`EN` alone");
    f.eval(0, |r| u32::from(r.0.en_by_view(1)));
    f.operation(|r| r.0.set_ch(1, 0, 3));
    assert!(!f.red(0), "`PRIO` written, `EN` unchanged");
    f.operation(|r| r.0.set_ch(1, 2, 3));
    assert!(f.red(0), "`EN` written");
}
