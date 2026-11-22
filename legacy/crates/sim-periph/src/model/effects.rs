//! What an action may do besides writing its cells (model.md "Effects"): report a model warning and read a
//! timeline's value at the action's instant; and the answer of a read or write method that can fail (`Reply`).

use std::fmt;

use sim_types::Instant;
use sim_types::track::{self, Completion, Table};

use crate::Warning;
use crate::time::{Latency, Now, Seek, Timeline};

/// The effects of an action: `fx.warn(w)` and `fx.value(&timeline)`. The framework hands one to each action that
/// takes `fx: &mut Effects` and collects its warnings.
///
/// ```
/// use sim_periph::model::Effects;
/// use sim_periph::time::Step;
/// use sim_periph::Warning;
/// use sim_types::Instant;
///
/// let mut warnings = Vec::new();
/// let mut fx = Effects::new(&mut warnings);
/// assert_eq!(fx.value(&Step::now(1_u8).then_at(Instant::from_ps(5), 2)), 1);
/// fx.warn(Warning::Model { model: "Lamp", name: "TooBright" });
/// assert_eq!(warnings.len(), 1);
/// ```
pub struct Effects<'a> {
    warnings: &'a mut Vec<Warning>,
}

impl<'a> Effects<'a> {
    /// The effects of an action whose warnings go to `warnings`.
    #[doc(hidden)]
    pub const fn new(warnings: &'a mut Vec<Warning>) -> Self {
        Self { warnings }
    }

    /// Reports the model warning `w`.
    pub fn warn(&mut self, w: impl Into<Warning>) {
        self.warnings.push(w.into());
    }

    /// The number of warnings raised so far: the mark from which [`Effects::since`] lists those raised after it.
    pub(crate) fn mark(&self) -> usize {
        self.warnings.len()
    }

    /// The warnings raised since `mark`, in order.
    pub(crate) fn since(&self, mark: usize) -> &[Warning] {
        self.warnings.get(mark..).unwrap_or_default()
    }

    /// Reports the warnings `kept` again, in order, each kept with the register bits of the read method that raised
    /// it: those a memoized view raised, at a read its memo answers that reads the byte lanes `lanes` (register
    /// position). A warning whose bits lie outside the lanes isn't reported (register-dsl.md "Register methods").
    pub(crate) fn replay(&mut self, kept: &[(Warning, u32)], lanes: u32) {
        for &(w, bits) in kept {
            if bits & lanes != 0 {
                self.warnings.push(w);
            }
        }
    }

    /// Keeps, of the warnings raised since `mark` (`raised`, each with its register bits), those whose bits meet the
    /// byte lanes `lanes` of the read that raised them, in order (register-dsl.md "Register methods").
    pub(crate) fn keep_lanes(&mut self, mark: usize, raised: &[(Warning, u32)], lanes: u32) {
        self.warnings.truncate(mark);
        self.replay(raised, lanes);
    }

    /// The value of `timeline` at the instant of the running action; its next change is the expiry of the
    /// action's result (time.md "Values in actions").
    pub fn value<T: Timeline>(&mut self, timeline: &T) -> T::Value {
        Now::default().value(timeline)
    }

    /// The instant of the running action or call, an untracked read of the time. The core reads it for the point
    /// where its instructions resume after [`crate::Cpu::on_event`], and in its run hook after a run that ended
    /// [`crate::RunEnd::Retry`] (core-machine.md "The core boundary"), and it is
    /// the one reader once GPDMA's kept engine and the framework's test masters, which also read it until their
    /// rewrite on transfer masters, are gone.
    #[doc(hidden)]
    #[must_use]
    pub fn instant(&self) -> Instant {
        Now::default().instant()
    }
}

impl fmt::Debug for Effects<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Effects")
            .field("warnings", &self.warnings.len())
            .finish()
    }
}

/// The answer of a read or write method that can fail: the value (`Reply::ok(v)`) or the error answer
/// (`Reply::err(e)`).
///
/// It completes when it reaches the master or after a latency (`.after(latency)`); a stall
/// (`Reply::stall_until(timeline, value)`) holds the access instead and repeats it.
///
/// ```
/// use sim_periph::model::Reply;
///
/// let r: Reply<u32, &str> = Reply::ok(5);
/// assert_eq!(r.into_result(), Ok(5));
/// assert_eq!(Reply::<u32, _>::from(Err("bus")), Reply::err("bus"));
/// ```
///
/// Reading a reply's value (`into_result`, a comparison, and printing it) is recorded like a cell read, so a
/// response step that reads the reply it got runs for every access.
#[derive(Clone, Copy, Eq)]
pub struct Reply<V, E>(Answer<V, E>);

/// What a reply answers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Answer<V, E> {
    /// The value or the error, complete when it reaches the master.
    Done(Result<V, E>),
    /// The value or the error, complete at this instant, its latency counted from the step's instant (`None`:
    /// never, as on a stopped clock).
    After(Result<V, E>, Option<Instant>),
    /// No value: the access is held until the instant the stall's timeline has its value, counted from the
    /// step's instant (`None`: no known change), then repeated.
    Stall(Option<Instant>),
}

/// Records a read of a reply's value in the innermost route walk.
fn read_reply() {
    track::read_in(Table::Machine, track::REPLY_CELL);
}

/// The step's instant, which a reply's or a route's latency or a stall counts from: a read no cell carries, which
/// marks the innermost level unmemoizable ([`track::unmemoizable`]), so a timed or stalling place is a call, never a
/// memo; an attempt takes no read for it, its time being in the reply's completion.
pub(crate) fn step_instant() -> Instant {
    track::unmemoizable();
    track::instant()
}

impl<V: fmt::Debug, E: fmt::Debug> fmt::Debug for Reply<V, E> {
    /// `Reply(Ok(v))` or `Reply(Err(e))`, `Reply { answer, completes }` after a latency, or
    /// `Reply { stall_until }`; a read of the reply.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        read_reply();
        match &self.0 {
            Answer::Done(result) => f.debug_tuple("Reply").field(result).finish(),
            Answer::After(result, at) => f
                .debug_struct("Reply")
                .field("answer", result)
                .field("completes", at)
                .finish(),
            Answer::Stall(until) => f.debug_struct("Reply").field("stall_until", until).finish(),
        }
    }
}

impl<V: PartialEq, E: PartialEq> PartialEq for Reply<V, E> {
    /// Equal values or equal errors complete at the same instant, or equal stalls; a read of both replies.
    fn eq(&self, other: &Self) -> bool {
        read_reply();
        self.0 == other.0
    }
}

impl<V, E> Reply<V, E> {
    /// The value, complete when it reaches the master.
    pub const fn ok(v: V) -> Self {
        Self(Answer::Done(Ok(v)))
    }

    /// The error answer `e`, complete when it reaches the master.
    pub const fn err(e: E) -> Self {
        Self(Answer::Done(Err(e)))
    }

    /// The access completes after `latency`.
    ///
    /// The latency counts from the step's instant, and a second one from where the first ends. A latency of no edge
    /// is none. A stall keeps none: its repeat answers again, with its own.
    #[must_use]
    pub fn after(self, latency: Latency) -> Self {
        if latency.is_none() {
            return self;
        }
        Self(match self.0 {
            Answer::Done(result) => Answer::After(result, latency.complete_from(step_instant())),
            Answer::After(result, at) => {
                Answer::After(result, at.and_then(|at| latency.complete_from(at)))
            }
            stall @ Answer::Stall(_) => stall,
        })
    }

    /// The access is held until `timeline` has `value`, repeated against the committed state then, and completes
    /// after its latency counted from there.
    ///
    /// `.after` on a stall has no effect: the repeat's own answer carries its latency. A timeline that already has
    /// `value` repeats the access in the same instant.
    pub fn stall_until<T: Seek>(timeline: &T, value: T::Value) -> Self {
        Self(Answer::Stall(timeline.seek_from(step_instant(), value)))
    }

    /// The value or the error.
    ///
    /// # Errors
    /// The error answer, for a reply made by [`Reply::err`].
    ///
    /// # Panics
    /// For a reply made by [`Reply::stall_until`], which has no value: the access it answers repeats
    /// (`stall-reply-value`).
    pub fn into_result(self) -> Result<V, E> {
        read_reply();
        match self.0 {
            Answer::Done(result) | Answer::After(result, _) => result,
            // invariant-not-enforced: stall-reply-value (a stall has no value; only the framework reads it)
            Answer::Stall(_) => panic!("a stall has no value: the access repeats"),
        }
    }

    /// The value or the error without recording the read, the framework's own read of a model's answer; its
    /// completion joined into `timing`. `None` for a stall, which has no value.
    pub(crate) fn into_unrecorded(self, timing: &mut Option<Completion>) -> Option<Result<V, E>> {
        let (answer, completion) = match self.0 {
            Answer::Done(result) => return Some(result),
            Answer::After(result, at) => (Some(result), Completion::At(at)),
            Answer::Stall(until) => (None, Completion::Repeat(until)),
        };
        *timing = Some(timing.map_or(completion, |before| before.join(completion)));
        answer
    }

    /// The reply of `answer` completing as `timing` says, the framework's own: complete when it reaches the master
    /// (`None`), at an instant (`Completion::At`, a latency's), or held and repeated (`Completion::Repeat`, a stall,
    /// whose attempt's answer the repeat replaces). [`Reply::into_unrecorded`] takes it apart again.
    pub(crate) fn completing(answer: Result<V, E>, timing: Option<Completion>) -> Self {
        Self(match timing {
            None => Answer::Done(answer),
            Some(Completion::At(at)) => Answer::After(answer, at),
            Some(Completion::Repeat(until)) => Answer::Stall(until),
        })
    }

    /// The reply, a stall of it repeated at `expiry` at the latest, the framework's own: where the step that made
    /// it read a timeline's value, the stall repeats where that value may change, or at its own end if that comes
    /// first. A latency's completion and an answer stay.
    pub(crate) fn repeat_by(self, expiry: track::Expiry) -> Self {
        match (self.0, expiry.instant()) {
            (Answer::Stall(until), Some(at)) => {
                Self(Answer::Stall(Some(until.unwrap_or(at).min(at))))
            }
            (answer, _) => Self(answer),
        }
    }

    /// Whether the reply completes after a latency or stalls: an answer of its instant, which no place keeps.
    pub(crate) const fn timed(&self) -> bool {
        !matches!(self.0, Answer::Done(_))
    }

    /// Whether the two replies are equal, a comparison the walk doesn't record: the framework's own.
    pub(crate) fn same(&self, other: &Self) -> bool
    where
        V: PartialEq,
        E: PartialEq,
    {
        self.0 == other.0
    }

    /// The reply with its value mapped by `f`, its error, completion, and stall kept; a read the walk doesn't
    /// record: the framework's narrowing of a widened read.
    pub(crate) fn map_value(self, f: impl FnOnce(V) -> V) -> Self {
        Self(match self.0 {
            Answer::Done(result) => Answer::Done(result.map(f)),
            Answer::After(result, at) => Answer::After(result.map(f), at),
            stall @ Answer::Stall(_) => stall,
        })
    }
}

impl<E> Reply<u32, E> {
    /// A reply other than this one: the inverted value of a value, else the value 0, complete when it reaches the
    /// master (the walk's probe of a response step that read no reply value).
    pub(crate) const fn probe(&self) -> Self {
        match &self.0 {
            Answer::Done(Ok(v)) | Answer::After(Ok(v), _) => Self::ok(!*v),
            Answer::Done(Err(_)) | Answer::After(Err(_), _) | Answer::Stall(_) => Self::ok(0),
        }
    }
}

impl<V, E> From<Result<V, E>> for Reply<V, E> {
    fn from(result: Result<V, E>) -> Self {
        Self(Answer::Done(result))
    }
}

#[cfg(test)]
#[path = "effects_tests.rs"]
mod tests;
