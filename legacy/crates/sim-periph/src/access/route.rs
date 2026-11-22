//! What a step on the path does with an access: the route of a middleware's request step, the answer of a register
//! rule, and the selector of a table.

use std::any::Any;
use std::fmt;
use std::ops::Range;

use sim_types::Instant;

use super::{MemorySystem, Request};
use crate::model::{Reply, step_instant};
use crate::time::Latency;

/// What a request step does with the access (the framework's view of a [`Route`]).
pub(crate) enum Way<M: MemorySystem> {
    /// The request goes on unchanged.
    Pass,
    /// A changed request goes on.
    Forward(Request<M>),
    /// The step answers; the path behind it doesn't run.
    Answer(Reply<u32, M::Error>),
}

/// When a pass or a forward reaches the step behind it after its latency: at the instant inside, or never (`None`: a
/// clock that stops before its edge).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Delay(pub(crate) Option<Instant>);

/// The route a middleware's request step returns: the request goes on unchanged, a changed request goes on, or the
/// middleware answers. A route takes a latency ([`Route::after`]).
///
/// ```
/// use sim_periph::access::{Neutral, Request, Route};
/// use sim_periph::model::Reply;
///
/// let req = Request::read(0x2000_0010);
/// let _remapped: Route<Neutral> = Route::forward(req.with_addr(0x0800_0010));
/// let _busy: Route<Neutral> = Route::answer(Reply::ok(0)).within(0x2000_0000..0x2000_1000);
/// ```
pub struct Route<M: MemorySystem> {
    way: Way<M>,
    within: Option<Range<u32>>,
    delay: Option<Delay>,
}

impl<M: MemorySystem> Route<M> {
    /// The request goes on unchanged, without a copy.
    #[must_use]
    pub const fn pass() -> Self {
        Self {
            way: Way::Pass,
            within: None,
            delay: None,
        }
    }

    /// The changed request `req` goes on: a remap, an attribution, or a widening.
    #[must_use]
    pub const fn forward(req: Request<M>) -> Self {
        Self {
            way: Way::Forward(req),
            within: None,
            delay: None,
        }
    }

    /// The middleware answers `reply`; the path behind it doesn't run.
    #[must_use]
    pub const fn answer(reply: Reply<u32, M::Error>) -> Self {
        Self {
            way: Way::Answer(reply),
            within: None,
            delay: None,
        }
    }

    /// The same route for every access in `range` around the accessed address.
    #[must_use]
    pub fn within(self, range: Range<u32>) -> Self {
        Self {
            within: Some(range),
            ..self
        }
    }

    /// The route after `latency`, counted from the step's instant: a pass or a forward reaches the step behind it
    /// (or the target) once `latency` has passed, so the rest of the path runs then; an answer completes after it
    /// ([`Reply::after`]). A second latency counts from where the first ends; a latency of no edge is none.
    ///
    /// ```
    /// use sim_periph::access::{Neutral, Route};
    /// use sim_periph::time::{check, Clock, Latency};
    ///
    /// let hclk = check::anchor(Clock::root().divide(1_000_000)); // an edge every microsecond
    /// let _wait_states: Route<Neutral> = Route::pass().after(Latency::edges(&hclk, 2));
    /// ```
    #[must_use]
    pub fn after(self, latency: Latency) -> Self {
        if latency.is_none() {
            return self;
        }
        match self.way {
            Way::Answer(reply) => Self {
                way: Way::Answer(reply.after(latency)),
                ..self
            },
            way @ (Way::Pass | Way::Forward(_)) => {
                let from = self
                    .delay
                    .map_or_else(|| Some(step_instant()), |Delay(at)| at);
                Self {
                    way,
                    delay: Some(Delay(from.and_then(|t| latency.complete_from(t)))),
                    ..self
                }
            }
        }
    }

    /// When the pass or the forward reaches the step behind it, if the route has a latency (the framework's).
    pub(crate) const fn delay(&self) -> Option<Delay> {
        self.delay
    }

    /// Its way and the range `within` gave it, if any (the framework's).
    pub(crate) fn into_parts(self) -> (Way<M>, Option<Range<u32>>) {
        (self.way, self.within)
    }

    /// The same route in the memory system `N`, whose attributes and errors are this one's.
    pub(crate) fn into_system<N: MemorySystem<Attrs = M::Attrs, Error = M::Error>>(
        self,
    ) -> Route<N> {
        let way = match self.way {
            Way::Pass => Way::Pass,
            Way::Forward(req) => Way::Forward(req.into_system()),
            Way::Answer(reply) => Way::Answer(reply),
        };
        Route {
            way,
            within: self.within,
            delay: self.delay,
        }
    }
}

impl<M: MemorySystem> fmt::Debug for Way<M>
where
    M::Attrs: fmt::Debug,
    M::Error: fmt::Debug,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pass => f.write_str("Pass"),
            Self::Forward(req) => f.debug_tuple("Forward").field(req).finish(),
            Self::Answer(reply) => f.debug_tuple("Answer").field(reply).finish(),
        }
    }
}

impl<M: MemorySystem> fmt::Debug for Route<M>
where
    M::Attrs: fmt::Debug,
    M::Error: fmt::Debug,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Route")
            .field("way", &self.way)
            .field("within", &self.within)
            .field("delay", &self.delay)
            .finish()
    }
}

/// What a register field's access rule answers, with `E` the memory system's error.
///
/// A memory system whose error isn't the bus error refuses with its own error:
///
/// ```
/// use sim_periph::access::{MemorySystem, NeutralAttrs, RegisterAccess};
///
/// #[derive(Clone, Copy, Debug, PartialEq)]
/// enum Fault {
///     Secure,
/// }
///
/// enum Faulting {}
///
/// impl MemorySystem for Faulting {
///     type Attrs = NeutralAttrs;
///     type Error = Fault;
/// }
///
/// fn secure_only(attrs: &NeutralAttrs) -> RegisterAccess<<Faulting as MemorySystem>::Error> {
///     if attrs.secure() { RegisterAccess::Allow } else { RegisterAccess::Refuse(Fault::Secure) }
/// }
///
/// assert_eq!(secure_only(&NeutralAttrs::PRIVILEGED), RegisterAccess::Allow);
/// let non_secure = NeutralAttrs { security: sim_types::mem::Domain(1), ..NeutralAttrs::PRIVILEGED };
/// assert_eq!(secure_only(&non_secure), RegisterAccess::Refuse(Fault::Secure));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegisterAccess<E> {
    /// The access goes on to the storage or the method.
    Allow,
    /// The field reads 0, and a write to it is ignored.
    Hide,
    /// The access answers the error.
    Refuse(E),
}

/// A view of its owner's cells whose value selects the table an access uses.
///
/// A machine refuses to build when a selector's owner is both a step and the target of one list
/// (`BuildError::SelectorOnItsOwnList` of `sim-machine`).
///
/// ```
/// use sim_periph::access::Selector;
///
/// #[derive(Clone, PartialEq, Eq)]
/// enum MpuKey {
///     Off,
///     Regions(u8),
/// }
///
/// struct Mpu {
///     enable: bool,
///     regions: u8,
/// }
///
/// impl Selector for Mpu {
///     type Key = MpuKey;
///     fn key(&self) -> MpuKey {
///         if self.enable { MpuKey::Regions(self.regions) } else { MpuKey::Off }
///     }
/// }
///
/// assert!(Mpu { enable: false, regions: 3 }.key() == MpuKey::Off);
/// ```
pub trait Selector {
    /// The value that selects the table.
    type Key: Clone + Eq + Send + 'static;
    /// The current value.
    fn key(&self) -> Self::Key;
}

/// A selector's value with its type erased ([`Selector::Key`]): the machine keeps the values its tables hold and
/// compares them by the key's own `Eq`, never by a hash.
#[doc(hidden)]
pub trait SelectorValue: Any + Send {
    /// Whether `other` is the same value.
    fn same(&self, other: &dyn SelectorValue) -> bool;
    /// A copy, for a table that holds the value.
    fn boxed(&self) -> Box<dyn SelectorValue>;
    /// The value, for a downcast.
    fn as_any(&self) -> &dyn Any;
    /// The value, for a downcast that writes it.
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

impl<K: Clone + Eq + Send + 'static> SelectorValue for K {
    fn same(&self, other: &dyn SelectorValue) -> bool {
        other.as_any().downcast_ref::<Self>() == Some(self)
    }

    fn boxed(&self) -> Box<dyn SelectorValue> {
        Box::new(self.clone())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

impl fmt::Debug for dyn SelectorValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SelectorValue")
    }
}

/// The value of the selector `model` into `value`, which keeps it between computations; whether it changed. A value
/// of the key's type is written in place, so a computation allocates only the first time (what `#[model]` wires for
/// a model that implements [`Selector`]).
#[doc(hidden)]
pub fn select<T: Selector>(model: &T, value: &mut Option<Box<dyn SelectorValue>>) -> bool {
    let key = model.key();
    match value
        .as_mut()
        .and_then(|v| v.as_any_mut().downcast_mut::<T::Key>())
    {
        Some(held) if *held == key => false,
        Some(held) => {
            *held = key;
            true
        }
        None => {
            *value = Some(Box::new(key));
            true
        }
    }
}

#[cfg(test)]
#[path = "route_tests.rs"]
mod tests;
