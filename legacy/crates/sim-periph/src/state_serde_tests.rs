//! The guards of `state-serde-round-trips` (sim-periph README "Invariants not enforced by types") on `#[model]`
//! models: a snapshot of a model whose state does not serialize panics, and the saved state of one whose state does
//! not read back is refused when it is decoded.

use super::*;
use crate::model::Description;

/// A field whose serde writes but never reads back.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(super) struct WriteOnly;

impl<'de> Deserialize<'de> for WriteOnly {
    fn deserialize<D: serde::Deserializer<'de>>(_: D) -> Result<Self, D::Error> {
        Err(serde::de::Error::custom("never"))
    }
}

/// A field whose serde fails outright.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub(super) struct ReadOnly;

impl Serialize for ReadOnly {
    fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("never"))
    }
}

/// A model whose state does not read back.
#[sim_regs_macro::model]
mod unreadable {
    use super::WriteOnly;
    use crate::State;

    /// The description.
    pub struct Unreadable {}

    struct Model {
        field: State<WriteOnly>,
    }

    impl Model {}
}

/// A model whose state does not serialize.
#[sim_regs_macro::model]
mod unwritable {
    use super::ReadOnly;
    use crate::State;

    /// The description.
    pub struct Unwritable {}

    struct Model {
        field: State<ReadOnly>,
    }

    impl Model {}
}

/// The instance of the model `D` describes, in [`SLOT`].
fn instance<D: Description<Model: crate::model::ModelDef + Send> + Default>()
-> Box<dyn crate::Instance<StandInHost>> {
    crate::instance_of::<D::Model, StandInHost>(SLOT.row(), D::default().create())
}

#[test]
fn a_model_whose_state_does_not_read_back_is_refused_at_its_decode() {
    let mut m = instance::<unreadable::Unreadable>();
    let bytes = m.save_state();
    assert!(m.decode_state(&bytes).is_err());
}

#[test]
#[should_panic(expected = "does not serialize")]
fn a_model_whose_state_cannot_be_written_panics_at_its_snapshot() {
    let m = instance::<unwritable::Unwritable>();
    drop(m.save_state());
}
