//! The read-only inspection seam of machine and board tests: the model of the `#[model]` part a machine's handle
//! names (`Handle<D: Description>`), read through the part's instance, until the rewrite of those tests moves them
//! to ports and `Harness::inspect`.

use std::any::Any;

use crate::instance::InstanceOf;
use crate::model::ModelDef;
use crate::{Host, Instance};

/// The model of a `#[model]` instance, if it holds an `M` (a machine's `model` and `find`).
#[doc(hidden)]
#[must_use]
pub fn described<M: ModelDef, H: Host>(instance: &dyn Instance<H>) -> Option<&M> {
    let typed: Option<&InstanceOf<M>> = (instance as &dyn Any).downcast_ref();
    typed.map(InstanceOf::model)
}
