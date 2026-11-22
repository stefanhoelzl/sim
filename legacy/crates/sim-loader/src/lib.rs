//! Firmware image loading (ELF).
//!
//! [`Image::from_elf`] parses an ELF32 little-endian Arm executable into a validated [`Image`]: the entry
//! point, the load image (what a flash programmer writes: file bytes at each segment's physical address)
//! and the defined symbols. Parse, don't validate: an `Image` always has non-overlapping segments that fit
//! the 32-bit address space.
//!
//! The loader knows nothing about machines. A machine checks an image against its memory map with
//! [`Image::check_within`] and copies it with [`Image::load_into`]. `.bss` is zero-filled only for segments
//! loaded where they run (LMA = VMA); otherwise the firmware's startup code clears it.
//!
//! The test-only `test-elf` feature adds `test_elf`, an ELF writer for tests of this and other crates.
//!
//! ```
//! use sim_loader::{Image, LoadTarget, Region};
//! use sim_types::Addr;
//!
//! struct Flat(Vec<u8>);
//! impl LoadTarget for Flat {
//!     type Error = ();
//!     fn write(&mut self, addr: Addr, bytes: &[u8]) -> Result<(), ()> {
//!         let at = addr.get() as usize;
//!         self.0.get_mut(at..at + bytes.len()).ok_or(())?.copy_from_slice(bytes);
//!         Ok(())
//!     }
//! }
//!
//! fn boot(elf: &[u8]) -> Result<Flat, Box<dyn std::error::Error>> {
//!     let image = Image::from_elf(elf)?;
//!     image.check_within(&[Region::new(Addr::new(0), 0x1000)])?;
//!     let mut mem = Flat(vec![0xFF; 0x1000]);
//!     image.load_into(&mut mem).map_err(|()| "write failed")?;
//!     Ok(mem)
//! }
//! # let _ = boot;
//! ```
#![forbid(unsafe_code)]

mod elf;
mod image;
#[cfg(feature = "test-elf")]
pub mod test_elf;

pub use image::{Image, LoadError, LoadTarget, Region, Segment, Symbol, SymbolKind};
