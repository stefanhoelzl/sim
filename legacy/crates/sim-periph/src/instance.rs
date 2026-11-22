//! The instance of a `#[model]` model ([`InstanceOf`], crate-private): one model with its framework state, the part
//! of a machine slot that keeps the rules of the peripheral model (peripheral-model.md "Concepts"). An owner reaches
//! it as [`crate::Instance`] (`slot.rs`) or, for a core, through [`crate::CoreInstance`]. Inputs come from wiring
//! only, every handler's effects are collected right after it, and the commit of the instant stores the anchors
//! and schedules the triggers (instants.md "The commit").
//!
//! Every handler entry books itself through the owner's host (mmio.md "Concepts"):
//! [`crate::RegisterHost::touch`] before the handler (a pure read included), [`crate::RegisterHost::after`] with the
//! [`crate::HandlerEffects`] after a handler that can have changed the model.
//!
//! The model lives in a [`Tracked`]: every change of it runs in an operation of the instance, whose take hands
//! the instance each written cell that something watches.

mod model;
mod tracked;

pub use model::instance_of;
pub use model::{
    InputField, InputStore, Kept, KeptPort, KeptReader, KeptStream, KeptVisitor, ModelInput,
    ModelOutput, ModelStream, ModelStreamOutput, NotedField, NotedStreamField, OutputSlot,
    SampledField, SampledGroup, StreamField, StreamInput, StreamItem,
};
pub(crate) use model::{InstanceOf, Items};

pub(crate) use tracked::Operation;
#[cfg(test)]
pub(crate) use tracked::in_operation;
pub(crate) use tracked::{Phase, Places, Tracked, bookkeeping};

use crate::timer::{TimerQueue, Watch};
use crate::track::MemoId;
use crate::{BusError, SlotId};
use sim_types::Instant;

/// Trigger `index` of the model in instance `slot`, whose memo is `id`, at the commit of `now`: evaluated by
/// `timeline` at `now` in its memo's frame and scheduled if its memo is red and no decided change of it is still to
/// run. Whether its entry moved.
pub(crate) fn schedule_trigger(
    (timers, memos): (
        &mut TimerQueue,
        &mut crate::track::Memos<'_, crate::request::MethodAnswer>,
    ),
    (slot, index, id): (SlotId, usize, MemoId),
    now: Instant,
    timeline: impl FnOnce(Instant) -> Option<Watch>,
) -> bool {
    if timers.fires_pending(index, now) || !memos.is_red(id) {
        return false;
    }
    let watch = memos.recompute(id, || watch_until(timeline, (index, now), timers));
    timers.schedule_timeline((slot, index), now, watch)
}

/// Trigger `index` evaluated by `timeline` at `at` in its memo's frame ([`schedule_trigger`]): its watch, and as
/// the memo's expiry the instant its entry goes to, `at` itself for a change the handlers of `at` caused (so it is
/// evaluated again once that ran).
fn watch_until(
    timeline: impl FnOnce(Instant) -> Option<Watch>,
    (index, at): (usize, Instant),
    timers: &TimerQueue,
) -> Option<Watch> {
    let watch = timeline(at);
    let zero = watch.is_some_and(|w| timers.zero_delay(index, at, &w));
    let until = if zero {
        Some(at)
    } else {
        watch.and_then(|w| w.next())
    };
    if let Some(until) = until {
        sim_types::track::expire(until);
    }
    watch
}

/// What a timer firing ran ([`crate::Instance::fire_timer`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fire {
    /// Nothing was due: nothing ran.
    Nothing,
    /// The reaction of the model's trigger of this index ran.
    Trigger(usize),
    /// A framework entry ran: an input's sampling (with its reaction), a timeline output's next change, or the
    /// noted inputs' reactions.
    Framework,
}

impl Fire {
    /// Whether anything ran.
    #[must_use]
    pub const fn ran(self) -> bool {
        !matches!(self, Fire::Nothing)
    }
}

/// A register access as an [`crate::Instance`] served it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub struct Served {
    /// The read data (0 for a write), or the model's bus error.
    pub value: Result<u32, BusError>,
    /// A handler that can change the model ran and its effects were collected and booked; `false` for a pure
    /// read, after which nothing changed.
    pub handled: bool,
}

#[cfg(test)]
#[path = "instance_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "continuous_tests.rs"]
mod continuous_tests;

#[cfg(test)]
#[path = "timeline_model_tests.rs"]
mod timeline_tests;
