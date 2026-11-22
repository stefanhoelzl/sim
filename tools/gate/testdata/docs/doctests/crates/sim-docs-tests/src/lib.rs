//! The Rust examples of the Markdown files in `specs/` and `docs/` (outside `specs/planned/` and `specs/archive/`)
//! as doctests: each file that holds a `rust` block is included here, only when rustdoc collects the doctests
//! (specs/process/writing-style.md, the docs stage of the gate checks that every such file is included).
#![forbid(unsafe_code)]

#[cfg(doctest)]
#[doc = include_str!("../../../specs/architecture/machine-description.md")]
mod machine_description {}

#[cfg(doctest)]
#[doc = include_str!("../../../specs/architecture/time-functions.md")]
mod time_functions {}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/reference/interfaces/pin.md")]
mod pin {}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/reference/interfaces/uart.md")]
mod uart {}
