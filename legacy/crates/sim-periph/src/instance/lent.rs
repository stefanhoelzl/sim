//! What a `#[model(core)]` model's instance does beyond a model's (core-machine.md "Concepts"): the machine lends
//! the core for its calls (`on_event`, a helper call, a debugger's register transfer), runs its run bookkeeping
//! outside any handler, and keeps the core's part of a snapshot ([`crate::CoreInstance`]).

use std::fmt;

use sim_types::Instant;

use super::{InstanceOf, MemoIds, bookkeeping, drain_noted, take_resets};
use crate::instance::Phase;
use crate::model::{Effects, ModelDef};
use crate::{Bus, BusHost, Cpu, Env, RunEnd};

impl<M: ModelDef> fmt::Debug for InstanceOf<M> {
    /// The slot, the model's type and the time of its last handler; the model's cells and the framework state are
    /// left out.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InstanceOf")
            .field("slot", &self.slot())
            .field("model", &std::any::type_name::<M>())
            .field("now", &self.now)
            .finish_non_exhaustive()
    }
}

impl<M: ModelDef> InstanceOf<M> {
    /// Runs `f` on the model, its effects, and the bus of `env` at [`Env::now`] as a handler that may master the bus
    /// and returns a result (a core call): touched before; in one operation the noted reactions first, then `f`, and
    /// the resets it requested have their framework's part run; after it, its effects are collected and booked, its
    /// warnings kept with the model's.
    /// The call is the framework's bookkeeping ([`bookkeeping`]): the machine calls the core at a split of a run
    /// too.
    #[inline]
    pub(crate) fn lend<B: BusHost, R>(
        &mut self,
        env: &mut Env<'_, B>,
        f: impl FnOnce(&mut M, &mut Effects<'_>, &mut dyn Bus) -> R,
    ) -> R {
        bookkeeping(self, |s| &mut s.tracked, |s| s.lent(Phase::Action, env, f))
    }

    /// [`InstanceOf::lend`] for a middleware step that another master's access runs ([`InstanceOf::step`]): a bus
    /// access that reaches the model, numbered in the model's order of its instant like any other (instants.md "The
    /// order of actions in one instant").
    #[inline]
    pub(crate) fn lend_access<B: BusHost, R>(
        &mut self,
        env: &mut Env<'_, B>,
        f: impl FnOnce(&mut M, &mut Effects<'_>, &mut dyn Bus) -> R,
    ) -> R {
        self.lent(Phase::Access, env, f)
    }

    /// The body of [`InstanceOf::lend`] with its operation in `phase`.
    #[inline]
    fn lent<B: BusHost, R>(
        &mut self,
        phase: Phase,
        env: &mut Env<'_, B>,
        f: impl FnOnce(&mut M, &mut Effects<'_>, &mut dyn Bus) -> R,
    ) -> R {
        self.touch(env);
        let (now, slot, inputs, noted) =
            (env.now, self.tracked.slot(), &mut self.inputs, self.noted);
        let fx = &mut Effects::new(&mut self.warnings);
        let (result, reset, drain_reset) =
            self.tracked
                .with_operation_in(phase, now, |model, operation| {
                    let model = &mut model.0;
                    let drain_reset =
                        noted && drain_noted(model, (fx, operation), inputs, (now, slot));
                    let result = f(model, fx, env.host.bus());
                    (
                        result,
                        take_resets(model, operation, inputs, (now, slot)),
                        drain_reset,
                    )
                });
        if noted {
            self.drained(drain_reset);
        }
        self.after_reset(reset);
        self.collect(env);
        result
    }

    /// Runs the core's run hook ([`Cpu::run_ended`]) for a run that ended after `cycles` cycles, as `end` says, in an
    /// operation of the instance at [`Env::now`], outside any handler (the core's run bookkeeping: no touch). An
    /// anchor a handler of the run left red commits first, at that handler's instant. If the hook then wrote a
    /// framework cell or one a memo reads (an output, a `#[continuous]` method, a trigger), or the head of the queue
    /// moved, its effects are collected and booked as after a handler; otherwise nothing is booked. The hook is the
    /// framework's bookkeeping ([`bookkeeping`]).
    pub(crate) fn run_ended<B: BusHost>(
        &mut self,
        (cycles, end): (u64, RunEnd),
        env: &mut Env<'_, B>,
    ) where
        M: Cpu,
    {
        bookkeeping(
            self,
            |s| &mut s.tracked,
            |s| {
                let head = s.tracked.timers_mut().next_key();
                s.commit_anchors();
                let fx = &mut Effects::new(&mut s.warnings);
                s.tracked.with_operation(env.now, |model, _| {
                    model.0.run_ended(fx, cycles, end);
                });
                if s.wrote_effects(env.now) || s.tracked.timers_mut().next_key() != head {
                    s.collect(env);
                }
            },
        );
    }

    /// Whether the operations since the last handler wrote a framework cell or a cell that a memo reads (it is red
    /// at `now`). The memo of a value output nothing consumes is never evaluated, so it stays red and counts for
    /// nothing.
    fn wrote_effects(&self, now: Instant) -> bool {
        !self.tracked.logged().is_empty()
            || self.tracked.any_red_in(0..MemoIds::<M>::READ_METHODS, now)
            || (self.tracked).any_red_of(self.outputs.consumed(), self.outputs.first_word(), now)
    }
}
