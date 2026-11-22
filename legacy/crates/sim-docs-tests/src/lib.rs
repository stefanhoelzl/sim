//! The Rust examples of the Markdown files in `specs/` and `docs/` (outside `specs/planned/`)
//! as doctests: each file that holds a `rust` block is included here, only when rustdoc collects the doctests
//! (specs/writing-style.md, gate statement 9 checks that every such file is included).
#![forbid(unsafe_code)]

#[cfg(doctest)]
#[doc = include_str!("../../../specs/architecture/machine-description.md")]
mod machine_description {}

#[cfg(doctest)]
#[doc = include_str!("../../../specs/architecture/timelines.md")]
mod timelines {}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/reference/interfaces/pin.md")]
mod pin {}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/reference/interfaces/uart.md")]
mod uart {}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/reference/model/model.md")]
mod model {}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/reference/model/ports.md")]
mod ports {}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/reference/model/time.md")]
mod time {}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/reference/model/testing.md")]
mod testing {}
