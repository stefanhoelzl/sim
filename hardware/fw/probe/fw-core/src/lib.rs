#![doc = include_str!("../../../README.md")]
#![no_std]
#![forbid(unsafe_code)]
#![expect(
    clippy::doc_markdown,
    reason = "the crate text is the README, a design and user doc: names such as RP2350B and SoC in it are \
              prose, not code"
)]

#[cfg(test)]
extern crate std;

pub mod bridge;
pub mod clocks;
pub mod led;
pub mod usb_identity;
