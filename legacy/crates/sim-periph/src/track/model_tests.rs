//! The cells of a model's own fields: a `#[model]` model's visit gives its cells ids in declaration order, then its
//! register fields from the next word of the dirty buffer.

use super::*;
use crate::regs::image::Images;
use sim_types::track::{Row, RowPlace};

/// `A`: two fields. `B`: one field. `C`: two fields. Five field cells.
macro_rules! mixed_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            A @ 0x0 reset 0x0 { A0 @ 0 rw; A1 @ 1 rw; }
            B @ 0x4 reset 0x0 { B @ 0:32 rw; }
            C @ 0x8 reset 0x0 { C0 @ 0:4 rw; C1 @ 4:4 rw; }
        } }
    };
}

/// A model with cells of each kind and a register list.
#[sim_regs_macro::model(regs = mixed_regs)]
mod mixed {
    use crate::State;
    use sim_types::track::RowPlace;

    /// The description of the model.
    pub struct Mixed {}

    struct Model {
        count: State<u32>,
        #[default(1)]
        x: State<u32>,
        #[default(2)]
        y: State<u32>,
        channels: State<[bool; 2]>,
        #[default(3)]
        last: State<u8>,
    }

    impl Model {
        /// The indexes in `row` of the cells, in declaration order.
        pub(super) fn cells(&self, row: RowPlace) -> [Option<u32>; 5] {
            [
                self.count.place(),
                self.x.place(),
                self.y.place(),
                self.channels.place(),
                self.last.place(),
            ]
            .map(|place| row.index_of(place))
        }

        /// The span of the register fields.
        pub(super) fn fields(&self) -> crate::CellSpan {
            self.__regs.storage.span()
        }

        pub(super) fn last(&self) -> u8 {
            *self.last
        }
    }
}

/// The cells of a `#[model]` model follow its declaration order, an array cell one cell; the register fields come
/// after them, from the next word of the dirty buffer.
#[test]
fn a_model_module_s_cells_follow_the_declaration_order_and_its_fields_the_next_word() {
    use crate::model::{Description, ModelDef};
    let mut model = mixed::Mixed::default().create();
    let (mut changed, mut framework) = (Vec::new(), FrameworkCells::default());
    let row = RowPlace::new(std::num::NonZeroU32::MIN, 69);
    let mut v = CellVisitor::new(
        (Row::FIRST, row),
        &mut changed,
        &mut framework,
        Images::off(),
    );
    ModelDef::visit_cells(&mut model, &mut v);
    let count = v.count();
    assert_eq!(model.cells(row), [0, 1, 2, 3, 4].map(Some));
    assert_eq!(
        model.fields(),
        row.span(64, 5),
        "`A`, `B`, and `C`: the cells from the next word of the dirty buffer, cell 64"
    );
    assert_eq!(count, 69);
    assert_eq!(
        changed,
        vec![(0, 0x1F), (1, 0x1F)],
        "every cell got its first place: the field cells, one mark per word"
    );
    assert_eq!(model.last(), 3);
}
