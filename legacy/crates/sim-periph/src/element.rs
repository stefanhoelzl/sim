//! Path elements of the unified memory access (memory-access.md "Concepts").
//!
//! The capability traits, one per
//! capability, and the answers they give as data ([`Rewrite`], [`Verdict`], [`Reshape`], `Delay`), so the engine
//! can store and compose them.
//!
//! The framework walks a placement's stack in the order Translate -> Guard -> Timing -> Reconcile -> Target ->
//! Shape (reverse) -> Observe; no element owns a `next`. Each cacheable question is a `&self` method that sees the
//! access through [`Req`] (which records the attributes the answer read); each effect is a separate `&mut self`
//! handler that sees the plain [`Request`]. An element implements its capability traits and derives
//! `#[derive(Element)]` (crate `sim-regs-macro`), which finds them. The machine walks the elements in front of a
//! window (`walk`); [`crate::through`] refuses an element with Timing or Reconcile at build time (memory-access.md
//! "Limits").

use crate::{Bus, BusError, Response, Size, Warning};

pub use sim_types::mem::{
    AttrSet, Attrs, Cacheable, Delay, Domain, HostSpan, Key, Kind, Lasting, Lease, RegionId, Req,
    Request, Until,
};

/// Rewrites the request for the elements behind it: an alias, a remap, a bank swap, a widening.
pub trait Translate {
    /// The rewrite of `req`.
    fn translate(&self, req: &Req) -> Cacheable<Rewrite>;
}

/// A rewrite of a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rewrite {
    /// The request goes on unchanged.
    Same,
    /// The request goes on at `addr` with `width`, its store data changed by `data`.
    To {
        /// The new address.
        addr: u32,
        /// The new width.
        width: Size,
        /// What happens to the store data.
        data: DataOp,
    },
}

/// What a [`Rewrite`] does to the store data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataOp {
    /// The data goes on unchanged.
    Same,
    /// A byte or half-word goes into every lane of the word (an APB bridge).
    Replicate,
}

/// May end the access before the target.
pub trait Guard {
    /// The verdict on `req`.
    fn check(&self, req: &Req) -> Cacheable<Verdict>;

    /// The handler of a verdict other than [`Verdict::Pass`], run on every refused access (a cached verdict
    /// too): raise an event through the element's output ports. Default: nothing.
    fn refused(&mut self, _req: &Request, _verdict: Verdict) {}
}

/// A [`Guard`]'s verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The access goes on.
    Pass,
    /// The access ends with the bus error.
    Fault(BusError),
    /// The access ends silently: a load reads 0, a store is ignored.
    Silent,
}

/// Delays the access.
pub trait Timing {
    /// The delay of `req`.
    fn delay(&self, req: &Req) -> Cacheable<Delay>;
}

/// Brings lazy target state exact before the target answers (a deferred writer, a lazy model).
pub trait Reconcile {
    /// Whether `req` needs [`Reconcile::reconcile`] first.
    fn pending(&self, req: &Req) -> Cacheable<bool>;

    /// The handler: catch up so the target answers `req` exactly; may master the bus for the element's own
    /// catch-up.
    fn reconcile(&mut self, req: &Request, bus: &mut dyn Bus);
}

/// Answers the access: the end of every stack.
pub trait Target {
    /// The response to `req`, and the host bytes later accesses may use directly.
    fn access(&mut self, req: &Req) -> Lease<Response>;
}

/// Changes the response on the way back to the master.
pub trait Shape {
    /// The change of the response to `req`.
    fn shape(&self, req: &Req) -> Cacheable<Reshape>;
}

/// A change of a response.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reshape {
    /// The response goes back unchanged.
    Same,
    /// The addressed lanes of the word: shifted right by `shift` bits, then masked with `mask` (an APB bridge).
    Lanes {
        /// The right shift in bits.
        shift: u8,
        /// The mask after the shift.
        mask: u32,
    },
}

/// Sees the final access; changes nothing the access reads.
///
/// The answering state (what [`Observe::interest`] and the other capabilities answer from) and what an observer
/// records are apart (memory-access.md "Invalidation"): the handler sees the element as `&self` and records into the
/// framework's [`Record`], so seeing an access can never change a cached answer and writes no cell of the element,
/// so no learned entry that read it flips.
pub trait Observe {
    /// Whether the element wants to see `req`.
    fn interest(&self, req: &Req) -> Cacheable<bool>;

    /// The handler, in the access instant: the access as the master issued it and its final response; what it
    /// records goes to `rec`.
    fn observe(&self, seen: &Seen, rec: &mut dyn Record);
}

/// Where an [`Observe`] handler records what it saw: the framework keeps it apart from the element's answering
/// state ([`Observe`]).
pub trait Record {
    /// Logs `warning` for the element, at the access instant.
    fn warn(&mut self, warning: Warning);
}

/// What an [`Observe`] element sees: the issued request and the final response.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen<'a> {
    /// The request as the master issued it.
    pub request: &'a Request,
    /// The final response.
    pub response: Response,
}

/// A plain log of warnings records them in order (the record of a harness's elements).
impl Record for Vec<Warning> {
    fn warn(&mut self, warning: Warning) {
        self.push(warning);
    }
}
