//! The types of the access path: the memory system an access belongs to, one access as the path sees it, the route
//! a step gives it, the master port that issued it, and the bus error.
//!
//! A memory system ([`MemorySystem`]) fixes the attributes and the errors of every access. A request
//! ([`Request`]) carries its kind, address, size, lanes, data, attributes, and the master port ([`MasterPort`]) that
//! issued it; a step on the path answers with a route ([`Route`]). A register rule answers with a
//! [`RegisterAccess`], and a selector ([`Selector`]) picks the table an access uses.
//!
//! Until each architecture brings its own attribute and error types, every memory system names the one neutral
//! set [`NeutralAttrs`] and [`BusError`], and the framework's own memory system `Neutral` stands for them where no
//! architecture is named, as in the requests [`Request::read`] and [`Request::write`] build.

pub(crate) mod request;
pub(crate) mod route;
mod system;

pub use request::{Kind, MasterPort, Request};
pub(crate) use route::{Delay, Way};
pub use route::{RegisterAccess, Route, Selector};
pub use sim_types::BusError;
pub use sim_types::mem::NeutralAttrs;
pub use system::{MemorySystem, Neutral};
