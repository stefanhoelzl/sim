//! What the code `#[model]` generates needs to name (peripheral-model.md "Concepts"): `pub` only because
//! proc-macro output expands in the model's crate, hidden from the documentation, and not for models. Besides
//! generated code only the framework crates sim-periph, sim-regs-macro and sim-machine name it, held by the layer
//! check. It holds:
//! - the description of a model: cell and register-field accessors, the register table and its image items,
//!   anchor slots, the path-element capabilities, and the seals of the traits only generated code implements;
//! - the steps of a generated reset ([`resolve_lone_pins`], [`restart_anchors`]), which run on the model's own
//!   cells inside its reset, a trigger's change and filter at its entry's instant ([`change_at`], [`passes`]), and
//!   the read of the running entry's instant ([`value_now`]);
//! - the seams of `sim_machine::Harness`'s test core: its instance, its recorders' histories, and the clock a
//!   harness drives ([`driven_clock`]);
//! - the walk of an access along its chain, which the machine runs on its interconnects' lists ([`Chain`]), and the
//!   two ways between a reply and its answer with its completion: a window target's timed answer as the timed reply
//!   the chain's steps see ([`timed_reply`]), and the reply at the chain's end as the answer and completion its master
//!   holds by ([`answer_reply`]).
//!
//! None of it sets an input, takes a stream's items, or retracts an output: the framework does that with
//! crate-private operations ([`crate::Instance`]).

use crate::model::ModelDef;
use crate::{Anchored, Clock};
use sim_types::Instant;

/// The seal of [`crate::FrontElement`]: only `#[derive(Element)]` on a `#[model]`'s `Model` implements it.
#[diagnostic::on_unimplemented(
    message = "`{Self}` implements `FrontElement` by hand",
    label = "a hand-written `impl FrontElement`",
    note = "a path element is a `#[model]` whose `Model` derives `#[derive(Element)]`"
)]
pub trait FrontElementSeal {}

/// The seal of [`crate::Peer`]: only the port handles and the machine's pin nets and host pins implement it.
#[diagnostic::on_unimplemented(
    message = "`{Self}` implements `Peer` by hand",
    label = "a hand-written `impl Peer`",
    note = "a wire ends at a port handle, a pin net, or a host pin"
)]
pub trait PeerSeal {}

/// The watch of a trigger whose `when` guard reads `change`: the bounded search on a `Seek` timeline of a finite
/// value, every change on any other (ports.md "Details and edge cases").
pub use crate::timer::{ChangeFilter, Filtered, SeekFilter};

/// The form of a request and of a paused walk in a machine's snapshot.
pub use crate::access::request::{RequestForm, request_form, request_of_form, why_code, why_of};
/// The selector of a table (memory-access.md "Selectors"): what `#[model]` wires for a model that implements
/// `Selector`, and its value with the type erased, which the machine keeps.
pub use crate::access::route::{SelectorValue, select};

/// The selector of a model `T` (`ModelDef::SELECTOR`): its value into the value kept between its computations, and
/// whether it changed.
pub type Select<T> = fn(&T, &mut Option<Box<dyn SelectorValue>>) -> bool;
pub use crate::element_caps::{Caps, Element, Fallback, Probe};
/// What `#[model]` generates for parameters, cells, and register fields. `FieldRef` is the type of a read field
/// path, which the expected messages of the compile tests name by this path.
pub use crate::model::cells::{
    CellInit, ElementField, ElementFields, ElementIndex, FieldRef, FieldValue, Param, element,
    element_field, element_word, field, field_mut, reset_word, set_word, word,
};
pub use crate::regs::block::RegisterBlock;
/// The hidden bits a chain's rules hand a window target (`sim-machine`'s chains).
pub use crate::regs::block::access_hiding;
/// The field requests' register marker and their constructors: generated code builds a field method's request
/// only here.
pub use crate::regs::fields::{WrittenRegister, field_read, field_write};
pub use crate::regs::image::{ImageVisitor, image_allows, image_masks, image_words};
/// The register table of a model, its register block, and the items of the block's register image, which the
/// code `#[model]` generates names.
pub use crate::regs::mapped::MappedMemory;
/// What `#[model]` generates for the bus side of its registers.
pub use crate::regs::methods::{
    AccessRequest, FieldBits, RegisterMethods, Timing, answer, answer_reply, answer_result,
    answer_timeline, completion, image_allowance, lane_merged, merge, registers, written_reply,
    written_result,
};
/// What `#[model]` generates for its access check (`#[model(.., check = ..)]`) and its access rules
/// (`#[access(..)]`), and for the image allowances of the registers under them.
pub use crate::regs::methods::{access_check, checked_allowance, rule};
pub use crate::regs::storage::{StorageShape, reset_values};
/// The test core's slot-0 instance of `sim_machine::Harness` and its recorders' histories.
pub use crate::test_core::{
    History, Observed, Recorded, RecorderStep, TestCore, TestCoreState, history,
};
pub use crate::time::anchors::{
    AnchorCommit, AnchorSlot, AnchorSlots, Anchorable, Unnamed, anchor_mut, anchored,
    restart_anchor,
};
pub use crate::track::CellsSeal;
/// The entries of a run of pages, which [`EntryIndex::pages`](crate::EntryIndex::pages) gives.
pub use crate::track::PageEntries;
/// The walk of an access along a chain of middleware to its target, and the places it leaves.
pub use crate::walk::{
    Chain, Kept, Middleware, PLACES, Parts, Paused, PausedForm, Place, PlaceId, Step, Visit, Went,
    middleware,
};
/// The serde of the generated register blocks and of the slots of a model's anchors (`#[serde(crate = ..)]`), so a
/// model crate needs no serde of its own.
pub use serde;
pub use sim_types::image::{ImageLayout, SizedLayout};

/// The change of `timeline` at `at`, the instant of a trigger's entry, on the current state.
///
/// For an action that takes `change: &Change<T>`: its value one picosecond before and at the instant (both its value
/// at [`Instant::ZERO`] there).
pub fn change_at<T: crate::time::Timeline<Value: Copy>>(
    timeline: &T,
    at: Instant,
) -> crate::time::Change<T::Value> {
    let before = at
        .checked_sub(sim_types::SimDuration::from_ps(1))
        .unwrap_or(at);
    crate::time::Change::new(timeline.value_at(before), timeline.value_at(at))
}

/// Whether `watch`, a trigger's filtered watch evaluated at its entry's instant on the current state, has a passing
/// change there.
///
/// The action of a decided entry runs only then, so a change an earlier action of the instant undid or turned into
/// one that fails runs nothing (ports.md "Details and edge cases").
#[must_use]
pub fn passes(watch: Option<crate::model::Watch>) -> bool {
    watch.is_some_and(|w| w.changes())
}

/// The value of `timeline` at the instant of the running entry: a pin pair's drive as the model's reset resolves a
/// lazy pin ([`crate::model::ModelDef::resolve_lone_pins`]).
pub fn value_now<T: crate::time::Timeline>(timeline: &T) -> T::Value {
    timeline.value_at(sim_types::track::instant())
}

/// The first step of a model's reset `self.reset(..)`: each lazy pin resolves its drive before the reset.
///
/// The generated reset calls the model trait ([`ModelDef::resolve_lone_pins`]) here, in `sim-periph`, as the
/// model crates' clippy.toml bans its methods in their own code.
pub fn resolve_lone_pins<M: ModelDef>(model: &mut M) {
    model.resolve_lone_pins();
}

/// The last cell step of a model's reset for `kind`: every `#[continuous]` method not marked to survive it
/// restarts ([`ModelDef::restart_anchors`]), called here as [`resolve_lone_pins`] is.
pub fn restart_anchors<M: ModelDef>(model: &mut M, kind: M::Reset) {
    model.restart_anchors(kind);
}

/// The clock a harness's clock source drives from `at` on: `freq` (`None`: stopped), continued from `held`, the
/// clock the input holds (`None`: the stopped clock of an unconnected input).
#[must_use]
pub fn driven_clock(
    held: Option<&Anchored<Clock>>,
    freq: Option<crate::Freq>,
    at: Instant,
) -> Anchored<Clock> {
    let stopped = Anchored::stopped();
    held.unwrap_or(&stopped).driven(freq, at)
}

/// The stopped clock that has counted no edge, the value of an unconnected clock input.
///
/// The machine's start joins every polled clock input of a `#[model]` part with it (ports.md "Joining"), so the
/// cycle check knows the input's cell before the producer's first commit.
#[must_use]
pub fn stopped_clock() -> Anchored<Clock> {
    Anchored::stopped()
}

/// The reply of a register access's answer `answer` with its completion `timing` ([`completion`]).
///
/// It completes when it reaches the master, after its latency, or it is a stall that repeats the access. A chain's
/// window target answers with it, so the chain's steps see a timed reply, and [`answer_reply`] takes it apart at the
/// chain's end.
#[must_use]
pub fn timed_reply(
    answer: crate::Response,
    timing: Timing,
) -> crate::model::Reply<u32, crate::BusError> {
    crate::model::Reply::completing(answer, timing)
}
