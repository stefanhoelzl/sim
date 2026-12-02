//! The engine's one unsafe module (coding-guidelines.md, "unsafe"): the memory of the generated code, mapped twice
//! (specs/planned/vectors-and-speed/two-maps.md), the context the generated code reads and writes, the entry into the
//! generated code, and the `extern "C"` slow paths it calls. Valgrind's memcheck with `--smc-check=all` runs the
//! engine's tests (translator.md, "Tests that decide done").

#![expect(
    unsafe_code,
    reason = "the code's memory, entering generated code, and the slow paths (coding-guidelines.md, \"unsafe\")"
)]

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
compile_error!(
    "the translator's code memory is written for Linux x86-64: a memfd mapped twice, once to write and once to run; \
     another host needs its own `CodeMemory` (write at an offset, the address to run at, make the changes visible)"
);

use core::arch::x86_64::__cpuid;
use core::ffi::CStr;
use core::mem::offset_of;
use std::fs::File;
use std::io;
use std::os::fd::FromRawFd;

use memmap2::{MmapOptions, MmapRaw};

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

    /// The empty entry: an entry of pc 0, which a guest can branch to, that leads to the miss stub at host address
    /// `miss`.
    pub(crate) fn empty(miss: usize) -> Self {
        Self::new(0, miss)
    }
}

/// What the generated code reads and writes besides the host registers; its layout is [`sim::Layout`]'s.
#[repr(C)]
#[derive(Debug)]
pub(crate) struct Context {
    /// The cycles left before the deadline, less one, and less the max of the block that runs.
    pub(crate) budget: i64,
    /// The pc an exit leaves.
    pub(crate) pc: u32,
    /// The [`sim::ExitReason`] of an exit.
    pub(crate) reason: u32,
    /// The host address just past the jump an unchained exit asks to patch, or of the block of a partial exit.
    pub(crate) patch: usize,
    /// The stack pointer of the entry stub, which the exit stub restores.
    rsp: u64,
    /// The host flags: at a patched stop, as `pushfq` gives them; at an entry at a boundary, those it loads.
    pub(crate) flags: u64,
    /// The state of the core being run.
    pub(crate) state: *mut u8,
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
    /// A context with an empty table, whose entries lead to the miss stub at host address `miss`.
    #[expect(
        clippy::large_stack_arrays,
        reason = "the table, 64 KiB, is built once per translator on its way into the box"
    )]
    pub(crate) fn new(miss: usize) -> Box<Self> {
        Box::new(Self {
            budget: 0,
            pc: 0,
            reason: 0,
            patch: 0,
            rsp: 0,
            flags: 0,
            state: core::ptr::null_mut(),
            space: core::ptr::null_mut(),
            fault: Fault {
                kind: FaultKind::Unmapped,
                addr: 0,
                access: AccessKind::Read,
            },
            regions: [0; REGIONS],
            table: [Entry::empty(miss); TABLE],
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

/// The offset of one of the context's first fields, which the code reaches with an 8-bit displacement: the budget and the
/// regions' host addresses, the last of them at 120 (`the_offsets_are_the_fields`).
const fn short_offset(offset: usize) -> i8 {
    offset.to_le_bytes()[0].cast_signed()
}

pub(crate) const BUDGET: i8 = short_offset(offset_of!(Context, budget));
pub(crate) const PC: i32 = offset(offset_of!(Context, pc));
pub(crate) const REASON: i32 = offset(offset_of!(Context, reason));
pub(crate) const PATCH: i32 = offset(offset_of!(Context, patch));
pub(crate) const RSP: i32 = offset(offset_of!(Context, rsp));
pub(crate) const FLAGS: i32 = offset(offset_of!(Context, flags));
pub(crate) const STATE: i32 = offset(offset_of!(Context, state));
pub(crate) const TABLE_AT: i32 = offset(offset_of!(Context, table));

/// The offset of the host address of region `index` of the layout.
pub(crate) const fn region(index: usize) -> i8 {
    short_offset(offset_of!(Context, regions) + 8 * index)
}

/// The name of the code's memfd, as /proc/self/maps shows it.
const NAME: &CStr = c"sim-arena";

/// The memory of the generated code: one file in memory, mapped shared twice, once to write and once to run, so that no
/// address is both writable and executable, and a write makes no system call.
///
/// A write goes to an address other than the one the code runs at. Intel asks for a serializing instruction between
/// such a write and the run of the changed code, since it checks prefetched instructions by linear address (Intel SDM
/// 325462-093, vol. 3A §14.6 and vol. 3B §25.29.1; `CPUID` serializes, vol. 3A §11.3). AMD checks by physical address
/// and needs none on the writing thread (24593 rev. 3.46 §7.6.1). [`enter`] runs it after a write, and at the first
/// entry of a run, since the thread may have moved between runs, on every host.
#[derive(Debug)]
pub(crate) struct CodeMemory {
    run: MmapRaw,
    write: MmapRaw,
    /// Whether the memory was written, or a run started, since the generated code was last entered.
    written: bool,
}

/// Names the mapping that an error is about.
fn named(mapping: &'static str) -> impl FnOnce(io::Error) -> io::Error {
    move |error| io::Error::new(error.kind(), format!("the arena's {mapping}: {error}"))
}

/// An empty memory file `name`; the flag is `MFD_CLOEXEC` alone, as `memfd_create(2)` gives it (two-maps.md, "How").
fn memfd(name: &CStr) -> io::Result<File> {
    // SAFETY: `name` is a C string that outlives the call, which writes no memory of ours.
    let fd = unsafe { libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call returned a new open file descriptor, which nothing else owns.
    Ok(unsafe { File::from_raw_fd(fd) })
}

/// The map of the `size` bytes of `file` that the code runs at.
fn map_run(file: &File, size: usize) -> io::Result<MmapRaw> {
    // SAFETY: the map becomes an `MmapRaw` at once, which hands out no reference to bytes that could change under it.
    unsafe { MmapOptions::new().len(size).map_exec(file) }
        .map(MmapRaw::from)
        .map_err(named("executable mapping"))
}

/// The map of the `size` bytes of `file` that the code is written through.
fn map_write(file: &File, size: usize) -> io::Result<MmapRaw> {
    MmapOptions::new()
        .len(size)
        .map_raw(file)
        .map_err(named("writable mapping"))
}

impl CodeMemory {
    /// `size` bytes of zeros.
    ///
    /// # Errors
    /// The error of the memory file or of one of its two maps, with the name of it.
    pub(crate) fn new(size: usize) -> io::Result<Self> {
        memfd(NAME)
            .and_then(|file| file.set_len(size as u64).map(|()| file))
            .map_err(named("memory file"))
            .and_then(|file| {
                map_run(&file, size).and_then(|run| {
                    map_write(&file, size).map(|write| Self {
                        run,
                        write,
                        written: false,
                    })
                })
            })
    }

    /// The host address the first byte runs at.
    pub(crate) fn base(&self) -> *const u8 {
        self.run.as_ptr()
    }

    /// Writes the bytes of `code` at `offset`.
    ///
    /// # Panics
    /// When they don't all lie in the memory.
    pub(crate) fn write(&mut self, offset: usize, code: impl ExactSizeIterator<Item = u8>) {
        // SAFETY: the map is valid for reads and writes of its length, its bytes initialized (the kernel's zeros or
        // written here), and mapped until `self` is dropped; `new` sized the file and closed it, so nothing truncates
        // it. No other reference to its bytes is alive, and no generated code runs: the slices of `code` and the call
        // of `enter` borrow `self`, which this call holds by `&mut`.
        let bytes =
            unsafe { core::slice::from_raw_parts_mut(self.write.as_mut_ptr(), self.write.len()) };
        let end = offset.saturating_add(code.len());
        self.written = true;
        for (byte, value) in bytes[offset..end].iter_mut().zip(code) {
            *byte = value;
        }
    }

    /// The first `len` bytes, where they run.
    ///
    /// # Panics
    /// When the memory is shorter.
    pub(crate) fn code(&self, len: usize) -> &[u8] {
        // SAFETY: as in `write`, the map is valid for reads, initialized, and never truncated. Its bytes change only
        // through `write`, which takes `self` by `&mut`, and the slice borrows `self`.
        let bytes = unsafe { core::slice::from_raw_parts(self.run.as_ptr(), self.run.len()) };
        &bytes[..len]
    }

    /// Makes the next entry serialize, as a write does: a run starts, and the thread may have moved to another core by
    /// a system call since the last entry, whose return by `SYSRET` doesn't serialize.
    pub(crate) const fn arm(&mut self) {
        self.written = true;
    }

    /// Whether the memory was written, or a run started, since the generated code was last entered: the test seam of
    /// the `CPUID`.
    #[cfg(test)]
    pub(crate) const fn written(&self) -> bool {
        self.written
    }
}

/// Runs the generated code at host address `code`, which `memory` holds, through the entry stub at `entry`, with
/// `context`; first, after a write or at a run's first entry, makes what was written to `memory` visible to the
/// instruction fetch.
pub(crate) fn enter(memory: &mut CodeMemory, entry: *const u8, context: &mut Context, code: usize) {
    if core::mem::take(&mut memory.written) {
        __cpuid(0);
    }
    // SAFETY: `entry` is the entry or the resume stub the engine assembled at the start of its arena, which follows
    // the System V ABI of this signature: it saves the callee-saved registers, and returns through the exit stub
    // after the code it jumps to, a block of the same arena compiled for this context's layout, at its start or
    // past its check, or through the resume stub at one of its boundaries, the state and the host flags as the ISA
    // left them for it (`Translate::resumed`). A jump the engine wrote over a boundary's code leads to the stop
    // routine, which leaves as any exit does. The arena isn't written while the code runs, since writes take the
    // memory by `&mut`, which this call holds; what was written before it runs after the serializing `CPUID` of the
    // first entry since, on this core; a thread moved to another core during the run returns there by `IRET`, which
    // serializes, or by `ERETU` on a host with FRED, the accepted exception (two-maps.md, "Risks"); one moved
    // between runs meets the `CPUID` of the next run's first entry. The context's pointers are the core's state and
    // address space, which the run borrows mutably.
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

    /// The bytes of a memory of the tests.
    const SIZE: usize = 1 << 16;

    #[test]
    fn a_write_shows_at_the_address_the_code_runs_at_and_sets_the_flag() {
        let mut memory = CodeMemory::new(SIZE).unwrap();
        assert_eq!((memory.code(4), memory.written()), (&[0; 4][..], false));
        memory.write(1, [0xAA, 0xBB].into_iter());
        assert_eq!(memory.code(4), [0, 0xAA, 0xBB, 0]);
        assert_eq!(memory.code(4).as_ptr(), memory.base());
        assert!(memory.written());
    }

    #[test]
    fn a_write_and_a_code_up_to_the_end_are_allowed() {
        let mut memory = CodeMemory::new(SIZE).unwrap();
        memory.write(SIZE - 2, [0xAA, 0xBB].into_iter());
        assert_eq!(memory.code(SIZE).len(), SIZE);
        assert_eq!(memory.code(SIZE)[SIZE - 2..], [0xAA, 0xBB]);
    }

    /// Whether `access` of a memory of `SIZE` bytes panics.
    fn refused(access: impl FnOnce(&mut CodeMemory)) -> bool {
        let mut memory = CodeMemory::new(SIZE).unwrap();
        let access = core::panic::AssertUnwindSafe(|| access(&mut memory));
        std::panic::catch_unwind(access).is_err()
    }

    #[test]
    fn a_memory_file_the_host_refuses_is_an_error() {
        // memfd_create(2): EINVAL for a name longer than 249 bytes.
        let name = std::ffi::CString::new([b'a'; 250]).unwrap();
        let error = memfd(&name).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn an_error_names_the_file_or_the_mapping_it_is_about() {
        // A length past the largest file offset has no memory file; /dev/null can't be mapped (mmap(2): ENODEV).
        let null = File::open("/dev/null").unwrap();
        for (error, name) in [
            (CodeMemory::new(usize::MAX).unwrap_err(), "memory file"),
            (map_run(&null, SIZE).unwrap_err(), "executable mapping"),
            (map_write(&null, SIZE).unwrap_err(), "writable mapping"),
        ] {
            let start = format!("the arena's {name}: ");
            assert!(error.to_string().starts_with(&start), "{error}");
        }
    }

    #[test]
    fn a_write_past_the_end_is_refused() {
        assert!(refused(|m| m.write(SIZE - 1, [0; 2].into_iter())));
        assert!(refused(|m| m.write(SIZE + 1, [0; 0].into_iter())));
        assert!(refused(|m| m.write(usize::MAX, [0; 2].into_iter())));
    }

    #[test]
    fn a_code_longer_than_the_memory_is_refused() {
        assert!(refused(|m| drop(m.code(SIZE + 1).to_vec())));
        assert!(refused(|m| drop(m.code(usize::MAX).to_vec())));
    }

    #[test]
    fn an_access_word_names_its_width_and_alignment() {
        assert_eq!(access(1), (Width::W8, Align::Any));
        assert_eq!(access(2 | 1 << 8), (Width::W16, Align::Natural));
        assert_eq!(access(4), (Width::W32, Align::Any));
    }

    /// An offset that isn't its field's, as an 8-bit one of a field past byte 127, is another address.
    #[test]
    fn the_offsets_are_the_fields() {
        assert_eq!(usize::try_from(BUDGET), Ok(offset_of!(Context, budget)));
        for k in 0..REGIONS {
            let field = offset_of!(Context, regions) + 8 * k;
            assert_eq!(usize::try_from(region(k)), Ok(field));
        }
        for field in [offset_of!(Context, pc), offset_of!(Context, table)] {
            assert_eq!(usize::try_from(offset(field)), Ok(field));
        }
    }
}
