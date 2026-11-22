//! Memory access middleware and master ports (memory-access.md "The middleware traits", "Interconnects").
//!
//! A model on the access path implements one of the two middleware traits: [`MemoryAccessMiddleware`] for pure
//! steps, which take `&self`, or [`MemoryAccessMiddlewareMut`] for acting steps, which take `&mut self` and `fx`. The
//! framework calls the `Mut` trait; a blanket implementation covers every pure middleware with it, in the convention
//! of `Index` and `IndexMut`. Its `Position` names the places the model sits at: an enum for several, `()` for one.
//! A master declares its master ports through [`MasterPorts`].
//!
//! The `#[model]` macro sees each implementation in the model module and gives the description its handles. The
//! model declares one handle per position, as it declares a value output: a `pub fn` marked `#[position]` that
//! returns the position, and the description calls it by its name (`rcc.usart1_bus()`):
//!
//! ```text
//!  #[position]
//!  pub fn usart1_bus(&self) -> BusGate { BusGate::Usart1 }   // in `mod rcc`: the gate in front of USART1
//! ```
//!
//! The expansion takes the fn off `Model`: it declares the handle and isn't a method the model calls.
//! Each variant has exactly one handle; a variant without one, or with two, doesn't compile. A model at one position
//! has no enum: it sets `type Position = ()`, and its handle is `x.middleware()`. A position handle named like one of
//! its ports doesn't compile. A master has `x.port(p)`.
//!
//! ```text
//!  impl MemoryAccessMiddleware<M> for Model ──► blanket impl ─┐
//!  impl MemoryAccessMiddlewareMut<M> for Model ───────────────┴─► MemoryAccessMiddlewareMut<M>
//!                                                                   ──► the framework's calls
//! ```

use crate::access::{MemorySystem, Request, Route};
use crate::model::{Effects, PortIndex, Reply};

/// Pure memory access middleware: its steps read cells and the request and return a route or a reply, once per place
/// and position; the framework memoizes the answer.
///
/// ```
/// use sim_periph::access::{Neutral, Request, Route};
/// use sim_periph::middleware::MemoryAccessMiddleware;
///
/// struct Busy(bool);
///
/// impl MemoryAccessMiddleware<Neutral> for Busy {
///     type Position = ();
///
///     fn request(&self, _pos: (), _req: &Request<Neutral>) -> Route<Neutral> {
///         if self.0 { Route::answer(sim_periph::model::Reply::ok(0)) } else { Route::pass() }
///     }
/// }
/// ```
pub trait MemoryAccessMiddleware<M: MemorySystem> {
    /// The places of the model on the access path: an enum with `#[derive(PortIndex)]`, or `()` for one.
    type Position: PortIndex;

    /// The request step: by default, the request goes on unchanged.
    fn request(&self, pos: Self::Position, req: &Request<M>) -> Route<M> {
        let _ = (pos, req);
        Route::pass()
    }

    /// The response step: by default, the reply goes back unchanged.
    fn response(
        &self,
        pos: Self::Position,
        req: &Request<M>,
        reply: Reply<u32, M::Error>,
    ) -> Reply<u32, M::Error> {
        let _ = (pos, req);
        reply
    }
}

/// Acting memory access middleware: its steps take `&mut self` and `fx`, and the framework calls them per access
/// where they act; where a step writes no cell, its answer is memoized as a pure step's.
///
/// ```
/// use sim_periph::access::{Neutral, Request};
/// use sim_periph::middleware::MemoryAccessMiddlewareMut;
/// use sim_periph::model::{Effects, Reply};
/// use sim_periph::BusError;
///
/// struct Counter(u32);
///
/// impl MemoryAccessMiddlewareMut<Neutral> for Counter {
///     type Position = ();
///
///     fn response(&mut self, _fx: &mut Effects, _pos: (), _req: &Request<Neutral>, reply: Reply<u32, BusError>)
///         -> Reply<u32, BusError>
///     {
///         self.0 += 1;
///         reply
///     }
/// }
/// ```
pub trait MemoryAccessMiddlewareMut<M: MemorySystem> {
    /// The places of the model on the access path: an enum with `#[derive(PortIndex)]`, or `()` for one.
    type Position: PortIndex;

    /// The request step: by default, the request goes on unchanged.
    fn request(&mut self, fx: &mut Effects<'_>, pos: Self::Position, req: &Request<M>) -> Route<M> {
        let _ = (fx, pos, req);
        Route::pass()
    }

    /// The response step: by default, the reply goes back unchanged.
    fn response(
        &mut self,
        fx: &mut Effects<'_>,
        pos: Self::Position,
        req: &Request<M>,
        reply: Reply<u32, M::Error>,
    ) -> Reply<u32, M::Error> {
        let _ = (fx, pos, req);
        reply
    }
}

/// Every pure middleware is acting middleware that acts nowhere: its steps ignore `fx` and borrow `self` shared.
impl<M: MemorySystem, T: MemoryAccessMiddleware<M>> MemoryAccessMiddlewareMut<M> for T {
    type Position = T::Position;

    fn request(
        &mut self,
        _fx: &mut Effects<'_>,
        pos: Self::Position,
        req: &Request<M>,
    ) -> Route<M> {
        MemoryAccessMiddleware::request(self, pos, req)
    }

    fn response(
        &mut self,
        _fx: &mut Effects<'_>,
        pos: Self::Position,
        req: &Request<M>,
        reply: Reply<u32, M::Error>,
    ) -> Reply<u32, M::Error> {
        MemoryAccessMiddleware::response(self, pos, req, reply)
    }
}

/// A master: the ports it issues accesses on, an enum with `#[derive(PortIndex)]`, a [`PortNumber`] range, or `()`
/// for one. The description gets the handle `x.port(p)` of each.
///
/// [`PortNumber`]: crate::model::PortNumber
///
/// ```
/// use sim_periph::middleware::MasterPorts;
/// use sim_periph::model::PortIndex;
///
/// struct Dma;
///
/// impl MasterPorts for Dma {
///     type Port = ();
/// }
///
/// assert_eq!(<<Dma as MasterPorts>::Port as PortIndex>::COUNT, 1);
/// ```
pub trait MasterPorts {
    /// The master's ports.
    type Port: PortIndex;
}

#[cfg(test)]
#[path = "middleware_tests.rs"]
mod tests;
