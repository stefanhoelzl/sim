//! The bookkeeping of an instance's memo table, read through the inspection seam [`InstanceOf::memo_table`]:
//! a view credits its memo nothing.

use sim_types::track::Row;

use super::{InstanceOf, MemoIds};
use crate::regs::Access;
use crate::slot::{GreenView, Instance};
use crate::track::{MemoId, VIEW_GREENS};
use crate::{EntryIndex, Env, Instant, Mmio, Size, StandInHost};

/// `VALUE.V`: plain storage, shown through a `&self` read method.
macro_rules! shower_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            VALUE @ 0x0 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A model whose `VALUE` register is read through a `&self` method of the cell a write stores.
#[sim_regs_macro::model(regs = shower_regs)]
mod shower {
    use crate::{FieldWrite, State};

    /// The shower's description.
    pub struct Shower {}

    struct Model {
        value: State<u32>,
    }

    impl Model {
        #[write(VALUE.V)]
        fn set(&mut self, req: FieldWrite<ShowerValue, u32>) {
            *self.value = req.written();
        }

        #[read(VALUE)]
        fn show(&self) -> u32 {
            *self.value
        }
    }
}

/// The model of the shower.
type ShowerModel = <shower::Shower as crate::model::Description>::Model;

/// The handler environment of `host` at `ps`.
fn env(host: &mut StandInHost, ps: u64) -> Env<'_, StandInHost> {
    Env {
        now: Instant::from_ps(ps),
        host,
    }
}

/// The access to `VALUE`.
fn value() -> Access {
    let table = <ShowerModel as crate::model::ModelDef>::REGISTERS.expect("a register table");
    (table.locate)(0x0, Size::Word)
        .ok()
        .flatten()
        .expect("the register `VALUE`")
}

/// A shower whose `VALUE` read method answered `greens` reads green after its recording, at time 1 ps.
fn shower_with_greens(host: &mut StandInHost, greens: u32) -> InstanceOf<ShowerModel> {
    use crate::model::Description;
    let row = Row::try_from(1).expect("a row");
    let mut m = InstanceOf::new(row, shower::Shower::default().create());
    m.start(&mut env(host, 0));
    let now = Instant::from_ps(1);
    m.write(
        value(),
        Mmio::new(0x0, Size::Word, now),
        5,
        &mut env(host, 1),
    )
    .expect("the write");
    for _ in 0..=greens {
        let read = m.read(value(), Mmio::new(0x0, Size::Word, now), &mut env(host, 1));
        assert_eq!(read.value, Ok(5));
    }
    let flips = &mut StandInHost::default();
    let _ = Instance::<StandInHost>::commit(&mut m, flips);
    Instance::<StandInHost>::end_instant(&mut m, flips);
    m
}

/// The view of a settled green memo credits it nothing: its green answers stay those it gave.
#[test]
fn a_view_credits_its_memo_nothing() {
    let mut host = StandInHost::default();
    let mut m = shower_with_greens(&mut host, VIEW_GREENS);
    let index = value().index();
    let entry = EntryIndex::Image(3);
    assert_eq!(
        Instance::<StandInHost>::view_green(&mut m, index, entry, Instant::from_ps(1)),
        GreenView::View {
            value: 5,
            expiry: None
        }
    );
    let memo = MemoId::new(MemoIds::<ShowerModel>::READ_METHODS + index);
    assert_eq!(m.memo_table().greens(memo), VIEW_GREENS);
}
