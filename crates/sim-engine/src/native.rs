//! The engine's one unsafe module (coding-guidelines.md, "unsafe"): the context the generated code reads and writes,
//! the entry into the generated code, and the `extern "C"` slow paths it calls. Valgrind's memcheck with
//! `--smc-check=all` runs the engine's tests (translator.md, "Tests that decide done").

#![expect(
    unsafe_code,
    reason = "entering generated code and the slow paths it calls (coding-guidelines.md, \"unsafe\")"
)]

use core::mem::offset_of;

use sim::SLOW_FAULT;
use sim::memory::{AccessKind, AddressSpace, Align, Fault, FaultKind, Width};

/// The entries of the indirect table, a power of two.
pub(crate) const TABLE: usize = 4096;
/// The mask of a table index.
pub(crate) const TABLE_MASK: u32 = 4095;
/// The most regions whose host address the context holds; any after them take the slow paths.
pub(crate) const REGIONS: usize = 8;

/// An entry of the indirect table: a pc and the host address of its block.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct Entry {
    pub(crate) pc: u32,
    pad: u32,
    pub(crate) code: u64,
}

impl Entry {
    /// The entry of the block at host address `code` for `pc`.
    pub(crate) fn new(pc: u32, code: usize) -> Self {
        Self {
            pc,
            pad: 0,
            code: code as u64,
        }
    }
}

/// What the generated code reads and writes besides the host registers; its layout is [`sim::Layout`]'s.
#[repr(C)]
#[derive(Debug)]
pub(crate) struct Context {
    /// The cycles left before the deadline, less one.
    pub(crate) budget: i64,
    /// The pc an exit leaves.
    pub(crate) pc: u32,
    /// The [`sim::ExitReason`] of an exit.
    pub(crate) reason: u32,
    /// The host address of the jump an unchained exit asks to patch.
    pub(crate) patch: usize,
    /// The stack pointer of the entry stub, which the exit stub restores.
    rsp: u64,
    /// The state words of the core being run.
    pub(crate) words: *mut u32,
    /// The address space of the core being run.
    pub(crate) space: *mut AddressSpace,
    /// The fault of the last slow-path access that faulted.
    pub(crate) fault: Fault,
    /// The host address of each region of the layout.
    pub(crate) regions: [u64; REGIONS],
    /// The indirect table.
    pub(crate) table: [Entry; TABLE],
}

impl Context {
    /// A context with an empty table, which the engine points at its miss stub.
    #[expect(
        clippy::large_stack_arrays,
        reason = "the table, 64 KiB, is built once per translator on its way into the box"
    )]
    pub(crate) fn new() -> Box<Self> {
        Box::new(Self {
            budget: 0,
            pc: 0,
            reason: 0,
            patch: 0,
            rsp: 0,
            words: core::ptr::null_mut(),
            space: core::ptr::null_mut(),
            fault: Fault {
                kind: FaultKind::Unmapped,
                addr: 0,
                access: AccessKind::Read,
            },
            regions: [0; REGIONS],
            table: [Entry::new(0, 0); TABLE],
        })
    }
}

/// The offset of a field of the context, which is a few KiB.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    reason = "the context is a few dozen KiB: its offsets fit an i32"
)]
const fn offset(offset: usize) -> i32 {
    offset as i32
}

pub(crate) const BUDGET: i32 = offset(offset_of!(Context, budget));
pub(crate) const PC: i32 = offset(offset_of!(Context, pc));
pub(crate) const REASON: i32 = offset(offset_of!(Context, reason));
pub(crate) const PATCH: i32 = offset(offset_of!(Context, patch));
pub(crate) const RSP: i32 = offset(offset_of!(Context, rsp));
pub(crate) const WORDS: i32 = offset(offset_of!(Context, words));
pub(crate) const TABLE_AT: i32 = offset(offset_of!(Context, table));

/// The offset of the host address of region `index` of the layout.
pub(crate) const fn region(index: usize) -> i32 {
    offset(offset_of!(Context, regions) + 8 * index)
}

/// Runs the generated code at host address `code` through the entry stub at `entry`, with `context`.
pub(crate) fn enter(entry: *const u8, context: &mut Context, code: usize) {
    // SAFETY: `entry` is the entry stub the engine assembled at the start of its arena, which follows the System V
    // ABI of this signature: it saves the callee-saved registers, and returns through the exit stub after the code it
    // jumps to, a block of the same arena compiled for this context's layout. The arena isn't written while the code
    // runs, and the context's pointers are the core's state words and address space, which the run borrows mutably.
    let stub = unsafe {
        core::mem::transmute::<*const u8, extern "sysv64" fn(*mut Context, usize)>(entry)
    };
    stub(context, code);
}

/// The width and alignment of a slow path's access word: the bytes in bits 7:0, natural alignment in bit 8.
const fn access(word: u32) -> (Width, Align) {
    let width = match word & 0xFF {
        1 => Width::W8,
        2 => Width::W16,
        _ => Width::W32,
    };
    let align = if word >> 8 & 1 == 1 {
        Align::Natural
    } else {
        Align::Any
    };
    (width, align)
}

/// The result of a slow path: the value, or the fault bit with the fault kept in the context.
fn result(context: &mut Context, access: Result<u32, Fault>) -> u64 {
    match access {
        Ok(value) => u64::from(value),
        Err(fault) => {
            context.fault = fault;
            SLOW_FAULT
        }
    }
}

/// The slow-path load the generated code calls: `address` read through the address space.
///
/// # Safety
/// `context` points to the context the generated code was entered with, which nothing else refers to during the
/// call, and its `space` to the address space of the core being run, which the run borrows mutably.
unsafe extern "C" fn slow_load(context: *mut Context, address: u32, word: u32) -> u64 {
    // SAFETY: the caller's contract: the context is the entered one, unreferenced during the call.
    let context = unsafe { &mut *context };
    // SAFETY: the caller's contract: the address space is the core's, which nothing else refers to during the call.
    let space = unsafe { &*context.space };
    let (width, align) = access(word);
    let read = space.read(address, width, align);
    result(context, read)
}

/// The slow-path store the generated code calls: `value` written at `address` through the address space.
///
/// # Safety
/// As [`slow_load`]'s.
unsafe extern "C" fn slow_store(context: *mut Context, address: u32, word: u32, value: u32) -> u64 {
    // SAFETY: as in `slow_load`.
    let context = unsafe { &mut *context };
    // SAFETY: as in `slow_load`.
    let space = unsafe { &mut *context.space };
    let (width, align) = access(word);
    let written = space.write(address, width, value, align).map(|()| 0);
    result(context, written)
}

/// The host address of [`slow_load`], its provenance exposed: the generated code calls it with the context it is
/// entered with.
pub(crate) fn slow_load_address() -> usize {
    let load: unsafe extern "C" fn(*mut Context, u32, u32) -> u64 = slow_load;
    (load as *const ()).expose_provenance()
}

/// The host address of [`slow_store`], its provenance exposed, as [`slow_load_address`]'s.
pub(crate) fn slow_store_address() -> usize {
    let store: unsafe extern "C" fn(*mut Context, u32, u32, u32) -> u64 = slow_store;
    (store as *const ()).expose_provenance()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_access_word_names_its_width_and_alignment() {
        assert_eq!(access(1), (Width::W8, Align::Any));
        assert_eq!(access(2 | 1 << 8), (Width::W16, Align::Natural));
        assert_eq!(access(4), (Width::W32, Align::Any));
    }
}
