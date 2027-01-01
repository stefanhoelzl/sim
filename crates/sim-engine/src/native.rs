//! The engine's one unsafe module (coding-guidelines.md, "unsafe"): the memory of the generated code, mapped twice, the
//! code's stack and the context above it, the entry into the generated code, and the `extern "C"` access it calls, a
//! read and a write per form for the architecture and the chip type of the translator, and valgrind's client request
//! that discards the translations of the code written. `./x memcheck` runs the engine's tests under valgrind's memcheck
//! with `--smc-check=all` (testing.md, "Memcheck").
//!
//! The memory of the code ([`CodeMemory`]) is one memory file mapped shared twice, once to write and once to run, so
//! that no address is writable and executable at once and writing code makes no system call. A port to another host
//! adds one implementation of it: a write at an offset, the address the code runs at, and the changes made visible. Its
//! limits:
//! - The `IRETQ` that serializes needs a thread without a user shadow stack, which Linux gives only on request.
//! - A thread moved to another core during a run, on a host that returns by `ERETU` (FRED), meets no serializing
//!   instruction: `ERETU` orders instructions as `SYSRET` does (Intel SDM 325462-093, vol. 3A §8.4.2.4, §8.5.2). Stale
//!   code then needs the other core to have fetched the address before the write; the risk is accepted.
//! - `vm.memfd_noexec=2` refuses the memory file, and `SELinux` or a seccomp filter may refuse the map that runs; each
//!   error names the mapping. An `RLIMIT_FSIZE` below the arena's size ends the process with SIGXFSZ when the file is
//!   sized (setrlimit(2)).
//! - Each page of the memory faults once per map; exhausted memory is a SIGBUS at a write; a forked child shares the
//!   code; a stray write into the map that writes changes code.
//!
//! # Valgrind's discard
//! Under valgrind, `--smc-check=all` finds changed code by a checksum, which a new block at a flushed block's address
//! can match, so that valgrind runs its translation of the old bytes. The engine tells valgrind of every write instead:
//! [`put`], the one writer of the code, copies the bytes into the map that writes and then issues
//! `VALGRIND_DISCARD_TRANSLATIONS` for exactly those bytes at the address they run at ([`discard`]). Every writer goes
//! through it: [`CodeMemory::write`], which places blocks, the stubs, and the routines, patches exits and the routines'
//! write limits, and writes the routines' table, and [`patch_exit`], which discards inside the access's call, before the
//! code returns into the changed block, where valgrind translates it again. Natively the request is a sequence of
//! instructions that changes nothing ([`client_request`]); `--smc-check=all` stays as the backstop.
//!
//! # Invariants not enforced by types
//! - **`code-discarded`** ([`put`]): every write to the code is followed by a discard of exactly its range, at the
//!   address it runs at, before the code runs again. No type carries it: the structure does, since the map that writes
//!   is reached only through `put`. Exit: valgrind runs a stale translation and the run under memcheck fails, the native
//!   run unchanged. Tests: `./x memcheck` on the ISA vectors of `SXTAB`, `SXTAH`, `UXTAB`, and `UXTAH`, whose blocks
//!   lie at a flushed block's address with an equal checksum;
//!   `the_client_request_changes_nothing_natively_and_reaches_valgrind_under_it`;
//!   `the_client_request_is_valgrind_s_byte_sequence`.

#![expect(
    unsafe_code,
    reason = "the code's memory, entering generated code, the access, and valgrind's client request \
              (coding-guidelines.md, \"unsafe\")"
)]

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
compile_error!(
    "the translator's code memory is written for Linux x86-64: a memfd mapped twice, once to write and once to run; \
     another host needs its own `CodeMemory` (write at an offset, the address to run at, make the changes visible)"
);

use core::arch::asm;
use core::ffi::CStr;
use core::marker::PhantomData;
use core::mem::offset_of;
use std::fs::File;
use std::io;
use std::os::fd::FromRawFd;

use memmap2::{MmapOptions, MmapRaw};

use sim::memory::{
    Bus, BusFault, Change, Chip, Code as BusCode, General, ROUTES, Routes, Transfer, Undelivered,
    route_in,
};
use sim::time::{AccessInstant, CoreClock, CycleAt, CycleCount};
use sim::{AccessForm, AccessTable, Direction, SLOW_ENDED, SLOW_FAULT, Translate};

use crate::arena;
use crate::code::{self, Code};
use crate::map::{MEMORIES, Map};
use crate::routine::{self, Routines};
use crate::stubs;
use crate::{Running, Tracked};
use sim::{AccessKind, Alignment, Fault, FaultKind, Transfers};

/// The entries of the indirect table, a power of two.
pub(crate) const TABLE: usize = 4096;
/// The mask of a table index.
pub(crate) const TABLE_MASK: u32 = 4095;

/// An entry of the indirect table: a pc and the host address of its block. Aligned to its 16 bytes, which keeps the
/// table, the context's last field, at a multiple of 16, each entry in one 16-byte line.
#[repr(C, align(16))]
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

/// What the generated code reads and writes besides the host registers; its layout is [`sim::Layout`]'s. It lies above
/// the code's stack ([`CodeStack`]), where the stack pointer is at depth 0.
#[repr(C)]
#[derive(Debug)]
pub(crate) struct Context {
    /// The cycles left before the deadline, less one, and less the max of the block that runs, at an entry and at an
    /// exit: the entry stub loads it into [`sim::BlockOut::BUDGET`], where the code holds it, and the exit stub stores
    /// it back. In between it keeps the entry's; an access's call passes the register's to the access.
    pub(crate) budget: i64,
    /// The host addresses of the chip's memories' first bytes, in the order of the map (`map::Map::memories`): the
    /// region's address plus each memory's offset in it, which the code reads a memory's bytes at.
    pub(crate) host: [u64; MEMORIES],
    /// The host addresses of the routines of the chip's small plain ranges, the loads' per width, then the stores';
    /// 0 where it has none.
    pub(crate) routines: [u64; 6],
    /// The pc an exit leaves.
    pub(crate) pc: u32,
    /// The [`sim::ExitReason`] of an exit.
    pub(crate) reason: u32,
    /// The host address just past the patch site of an unchained or a partial exit, which the engine patches.
    pub(crate) patch: usize,
    /// The stack pointer of the entry stub, which the exit stub restores.
    rsp: u64,
    /// The state of the core being run.
    pub(crate) state: *mut u8,
    /// The bus the core runs on, that of a `Tracked<Bus<C>>` of the chip type of the helpers the code calls: its
    /// address, with the provenance of the whole and without its type (invariant `space-is-the-bus`,
    /// specs/architecture/memory.md).
    pub(crate) space: *mut (),
    /// The core's cycle at which the budget is 0, counted from edge 0 of the core's clock: the run's first cycle, the
    /// cycles the run spent before the entry, and the budget the entry starts with.
    pub(crate) end: CycleCount,
    /// The fault of the last access that faulted.
    pub(crate) fault: Fault,
    /// The word of the boundary an exit after a store that wrote into translated code leaves.
    pub(crate) word: u32,
    /// Whether an access that faulted ended the core's run ([`Bus::take_end`]): the engine then ends the run at the
    /// fault's exit. `execute` clears it at each entry.
    pub(crate) ended: bool,
    /// The address of the exit of a change of code of the instruction of the last access that wrote it, 0 where that
    /// instruction has none: an access that may change translated code writes it before its call (`patched-exit`); a
    /// flush sets it to 0.
    pub(crate) exit: usize,
    /// The address the arena's first byte is written at, and the one it runs at: where the access patches a jump.
    pub(crate) code_write: *mut u8,
    pub(crate) code_run: usize,
    /// The indirect table, after every word of the access site, so that those lie at 8-bit displacements.
    pub(crate) table: [Entry; TABLE],
    /// What a run leaves where an access ended it inside a block ([`sim::Resume`]): after the table, which keeps its
    /// offset, since only a cold path reaches it.
    pub(crate) resume: sim::Resume,
    /// The sum of the budget and the access word of the load in [`read`], which [`read_general`] reads in their place,
    /// so that the helper keeps neither live through the route. After the table, since only Rust reaches it.
    pub(crate) before: u64,
    /// The core's clock of the run, its budget's, which an access's instant refers to. After the table, as `before`.
    pub(crate) clock: CoreClock,
    /// The core's cycle at the run's first cycle, its budget's.
    pub(crate) first: CycleAt,
    /// On a chip that lists an interceptor, for each memory, for reads and then for writes, the offsets that an access of
    /// each width and a frame must lie below to be served by the code ([`sim::Layout::limits`], `map::words`): the engine
    /// writes them where a run starts after a change of the ranges, and at each key check that takes another code key, a
    /// lowering's among them. After the table, which keeps its offset.
    pub(crate) limits: [[[u32; 4]; 2]; MEMORIES],
    /// The page table of the bus the core runs on ([`Bus::routes`]), which [`route`] reads: written at an entry with
    /// another bus or code key, where a run starts after a change of the ranges, and after each access that may change
    /// them ([`Context::reroute`]; invariant `table-is-the-bus-s`, specs/architecture/access-site.md).
    pub(crate) routes: *const Routes,
}

impl Context {
    /// Takes `routes`, the page table of the bus after an access that may have changed the ranges of the chip's
    /// interceptors, where it lists one, `intercepts`: a set or a release writes the table's bytes, which ends the pointer
    /// taken before it, and a first range gives the bus another table. Not generic over the chip, so that one instance
    /// takes both ways.
    #[inline]
    fn reroute(&mut self, intercepts: bool, routes: &Routes) {
        // invariant-not-enforced: table-is-the-bus-s (specs/architecture/access-site.md): the helpers of the accesses after
        // this one read the table by a pointer taken since the last change of it.
        // #[gamma::skip(cond.always_true, reason = "the chip type's one table again on a chip that lists none: it only costs")]
        if intercepts {
            self.routes = routes;
        }
    }

    /// Empties the indirect table, each entry leading to the miss stub at host address `miss`: the first entry, then
    /// the entries so far copied after themselves up to the table's end, a dozen copies rather than an entry at a time.
    pub(crate) fn empty_table(&mut self, miss: usize) {
        self.table[0] = Entry::empty(miss);
        let mut written = 1;
        while written < TABLE {
            let count = written.min(TABLE - written);
            self.table.copy_within(..count, written);
            written += count;
        }
    }
}

/// The bytes of the code's stack with its guard, a thread's default.
const STACK: usize = 2 << 20;

/// The bytes of the guard at the stack's bottom, which nothing may access: a multiple of any page size of x86-64.
const GUARD: usize = 64 << 10;

/// The code's stack and, above its top, the context: one anonymous mapping of the engine, whose lowest [`GUARD`] bytes
/// have no access, so that an overflow hits them and kills the process with SIGSEGV. The generated code and the Rust it
/// calls, a peripheral model's too, run on it; the entry stub moves the stack pointer to the context's base,
/// the stack's top (specs/architecture/translator.md, "The code's registers").
#[derive(Debug)]
pub(crate) struct CodeStack {
    map: MmapRaw,
}

/// The anonymous mapping of `len` bytes for a code stack.
fn map_stack(len: usize) -> io::Result<MmapRaw> {
    MmapOptions::new()
        .len(len)
        .stack()
        .map_anon()
        .map(MmapRaw::from)
        .map_err(named("the code stack's mapping"))
}

/// Gives the first [`GUARD`] bytes of `map`, or all of it if shorter, the protection `protection`.
fn protect(map: &MmapRaw, protection: libc::c_int) -> io::Result<()> {
    // SAFETY: the bytes lie in the mapping, which `map` owns, at its page-aligned start; mprotect(2) writes no memory of
    // ours, and the protection changes no byte.
    let done = unsafe { libc::mprotect(map.as_mut_ptr().cast(), GUARD.min(map.len()), protection) };
    if done == 0 {
        Ok(())
    } else {
        Err(named("the code stack's guard")(io::Error::last_os_error()))
    }
}

impl CodeStack {
    /// A stack with a context above it, built in place, whose table is empty, its entries leading to the miss stub at
    /// host address `miss`.
    ///
    /// # Errors
    /// The error of the mapping or of the guard's protection, with the name of it.
    pub(crate) fn new(miss: usize) -> io::Result<Self> {
        map_stack(STACK + size_of::<Context>())
            .and_then(|map| protect(&map, libc::PROT_NONE).map(|()| Self::built(map, miss)))
    }

    /// The stack of `map`, its guard protected, with the context built in place, whose table's entries lead to `miss`.
    fn built(map: MmapRaw, miss: usize) -> Self {
        let mut stack = Self { map };
        let context = stack.base();
        // SAFETY: the context lies in the mapping past the stack, at a page-aligned offset of a page-aligned mapping, so
        // aligned for `Context`; its pages are readable and writable, and nothing refers to them. Each field but the
        // table is written through a raw pointer before any reference to the context is made.
        unsafe {
            (&raw mut (*context).budget).write(0);
            (&raw mut (*context).host).write([0; MEMORIES]);
            (&raw mut (*context).routines).write([0; 6]);
            (&raw mut (*context).pc).write(0);
            (&raw mut (*context).reason).write(0);
            (&raw mut (*context).patch).write(0);
            (&raw mut (*context).rsp).write(0);
            (&raw mut (*context).state).write(core::ptr::null_mut());
            (&raw mut (*context).space).write(core::ptr::null_mut());
            // No table, until the first entry takes the bus's.
            // #[gamma::skip(stmt.delete_call, reason = "the context's field is written before any read of it")]
            (&raw mut (*context).routes).write(core::ptr::null());
            // Any clock, until the first entry sets the run's.
            // #[gamma::skip(stmt.delete_call, reason = "the context's field is written before any read of it")]
            (&raw mut (*context).clock).write(CoreClock::PICOSECONDS);
            // #[gamma::skip(stmt.delete_call, reason = "the context's field is written before any read of it")]
            (&raw mut (*context).first).write(CycleAt::ZERO);
            // No access served, until the first run writes them.
            // #[gamma::skip(stmt.delete_call, reason = "the context's field is written before any read of it, and only on a chip that lists an interceptor")]
            // #[gamma::skip(literal.int_increment, reason = "the context's field is written before any read of it, and only on a chip that lists an interceptor")]
            (&raw mut (*context).limits).write([[[0; 4]; 2]; MEMORIES]);
            (&raw mut (*context).end).write(CycleCount::ZERO);
            (&raw mut (*context).fault).write(Fault {
                kind: FaultKind::Bus,
                addr: 0,
                access: AccessKind::Read,
            });
            (&raw mut (*context).word).write(0);
            // #[gamma::skip(stmt.delete_call, reason = "the context's field is written before any read of it")]
            // #[gamma::skip(literal.bool_flip, reason = "the context's field is written before any read of it")]
            (&raw mut (*context).ended).write(false);
            // #[gamma::skip(stmt.delete_call, reason = "the context's field is written before any read of it")]
            // #[gamma::skip(literal.int_increment, reason = "the context's field is written before any read of it")]
            (&raw mut (*context).before).write(0);
            // #[gamma::skip(stmt.delete_call, reason = "the context's field is written before any read of it")]
            (&raw mut (*context).resume).write(sim::Resume::default());
            // A `let`, so that the block ends in a statement both semicolon lints accept.
            (&raw mut (*context).exit).write(0);
            (&raw mut (*context).code_write).write(core::ptr::null_mut());
            // #[gamma::skip(literal.int_increment, reason = "the context's field is written before any read of it")]
            let () = (&raw mut (*context).code_run).write(0);
        }
        stack.context_mut().empty_table(miss);
        stack
    }

    /// The context's base: the stack's top, where the context lies.
    fn base(&self) -> *mut Context {
        self.map.as_mut_ptr().wrapping_add(STACK).cast()
    }

    /// The host addresses of the stack, from its guard's first byte to the context.
    pub(crate) fn range(&self) -> core::ops::Range<usize> {
        self.map.as_ptr().addr()..self.base().addr()
    }

    /// The context.
    pub(crate) fn context(&self) -> &Context {
        // SAFETY: `new` built the context in place, aligned and initialized; it lives as long as the mapping, which
        // `self` owns, and changes only through `context_mut` or a run, which both borrow `self` mutably.
        unsafe { &*self.base() }
    }

    /// The context, to change.
    pub(crate) fn context_mut(&mut self) -> &mut Context {
        // SAFETY: as in `context`; the borrow of `self` is unique, so is the reference.
        unsafe { &mut *self.base() }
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

/// The offset of the context's first field, which the stubs reach with an 8-bit displacement: the budget, at 0
/// (`the_offsets_are_the_fields`).
pub(crate) const BUDGET: i8 = offset_of!(Context, budget).to_le_bytes()[0].cast_signed();
pub(crate) const PC: i32 = offset(offset_of!(Context, pc));
pub(crate) const REASON: i32 = offset(offset_of!(Context, reason));
pub(crate) const PATCH: i32 = offset(offset_of!(Context, patch));
pub(crate) const RSP: i32 = offset(offset_of!(Context, rsp));
pub(crate) const STATE: i32 = offset(offset_of!(Context, state));
pub(crate) const WORD: i32 = offset(offset_of!(Context, word));
pub(crate) const RESUME: i32 = offset(offset_of!(Context, resume));
pub(crate) const EXIT: i32 = offset(offset_of!(Context, exit));
pub(crate) const TABLE_AT: i32 = offset(offset_of!(Context, table));
pub(crate) const LIMITS: i32 = offset(offset_of!(Context, limits));

/// The offset in the context of memory `k`'s host address.
pub(crate) const fn host_at(k: usize) -> i32 {
    offset(offset_of!(Context, host) + 8 * k)
}

/// The offset in the context of the address of routine `k`, the loads' per width, then the stores'.
pub(crate) const fn routine_at(k: usize) -> i32 {
    offset(offset_of!(Context, routines) + 8 * k)
}

/// The name of the code's memfd, as /proc/self/maps shows it.
const NAME: &CStr = c"sim-arena";

/// The memory of the generated code: one file in memory, mapped shared twice, once to write and once to run, so that no
/// address is both writable and executable, and a write makes no system call.
///
/// A write goes to an address other than the one the code runs at. Intel asks for a serializing instruction between
/// such a write and the run of the changed code, since it checks prefetched instructions by linear address (Intel SDM
/// 325462-093, vol. 3A §14.6 and vol. 3B §25.29.1; [`serialize`]). AMD checks by physical address
/// and needs none on the writing thread (24593 rev. 3.46 §7.6.1). [`enter`] runs it after a write, and at the first
/// entry of a run, since the thread may have moved between runs, on every host.
#[derive(Debug)]
pub(crate) struct CodeMemory {
    run: MmapRaw,
    write: MmapRaw,
    /// Whether the memory was written, or a run started, since the generated code was last entered.
    written: bool,
}

/// Names the mapping or the file that an error is about, `mapping`.
pub(crate) fn named(mapping: &'static str) -> impl FnOnce(io::Error) -> io::Error {
    move |error| io::Error::new(error.kind(), format!("{mapping}: {error}"))
}

/// An empty memory file `name`; the flag is `MFD_CLOEXEC` alone, as `memfd_create(2)` gives it: that page doesn't name
/// `MFD_EXEC`, which a kernel before Linux 6.3 refuses as an unknown bit.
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
        .map_err(named("the arena's executable mapping"))
}

/// The map of the `size` bytes of `file` that the code is written through.
fn map_write(file: &File, size: usize) -> io::Result<MmapRaw> {
    MmapOptions::new()
        .len(size)
        .map_raw(file)
        .map_err(named("the arena's writable mapping"))
}

impl CodeMemory {
    /// `size` bytes of zeros.
    ///
    /// # Errors
    /// The error of the memory file or of one of its two maps, with the name of it.
    pub(crate) fn new(size: usize) -> io::Result<Self> {
        memfd(NAME)
            .and_then(|file| file.set_len(size as u64).map(|()| file))
            .map_err(named("the arena's memory file"))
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

    /// The host address the first byte is written at: where an access patches a jump into the running code
    /// ([`patch_exit`]).
    pub(crate) fn write_base(&self) -> *mut u8 {
        self.write.as_mut_ptr()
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
        let target = &mut bytes[offset..end];
        put(target, self.run.as_ptr().addr() + offset, code);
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
    /// the serializing instruction.
    #[cfg(test)]
    pub(crate) const fn written(&self) -> bool {
        self.written
    }
}

/// Writes `code` into `target`, bytes of the write map that run at host address `run`, then discards valgrind's
/// translations of them: the one writer of the generated code, so that every write is followed by a discard of exactly
/// its range before the code runs again (`code-discarded`, the module's "Invariants not enforced by types").
fn put(target: &mut [u8], run: usize, code: impl Iterator<Item = u8>) {
    for (byte, value) in target.iter_mut().zip(code) {
        *byte = value;
    }
    discard(run, target.len());
}

/// valgrind.h's `VG_USERREQ__DISCARD_TRANSLATIONS` (valgrind 3.22).
const DISCARD_TRANSLATIONS: usize = 0x1002;

/// Valgrind's `VALGRIND_DISCARD_TRANSLATIONS(run, len)`: under valgrind, it drops the translations of the `len` bytes
/// at host address `run`, so that the next run of them translates what they hold then; natively it does nothing.
fn discard(run: usize, len: usize) {
    client_request(0, &[DISCARD_TRANSLATIONS, run, len, 0, 0, 0]);
}

/// Valgrind's client request `request`, the request's code and its five arguments, as valgrind.h's
/// `VALGRIND_DO_CLIENT_REQUEST_EXPR` for amd64 issues it (valgrind 3.22, /usr/include/valgrind/valgrind.h): the
/// preamble, four rotations of `rdi`, then `xchg rbx, rbx`, with the request's address in `rax` and `default` in `rdx`,
/// where valgrind puts its answer. Natively the sequence changes nothing: the result is `default`.
fn client_request(default: usize, request: &[usize; 6]) -> usize {
    let result;
    // SAFETY: natively the four rotations of `rdi` add up to 128 bits and leave it as it was, and `xchg rbx, rbx`
    // leaves `rbx`; the flags, which the block doesn't preserve, and `rdx`, its output, are all that change. Under
    // valgrind, which recognizes the sequence by its bytes, the request reads the six words `request` borrows and
    // writes `rdx` alone. The block uses no stack.
    unsafe {
        // A `let`, so that the block ends in a statement both semicolon lints accept.
        let () = asm!(
            "rol rdi, 3",
            "rol rdi, 13",
            "rol rdi, 61",
            "rol rdi, 51",
            "xchg rbx, rbx",
            in("rax") request.as_ptr(),
            inout("rdx") default => result,
            options(nostack),
        );
    }
    result
}

/// Whether MXCSR has the control bits of a thread's default, which the generated code needs ([`stubs`]).
// #[gamma::skip(fn_value.bool_false, reason = "the holding stub, which a false answer takes, is right under any MXCSR, only slower")]
pub(crate) fn has_default_mxcsr() -> bool {
    // #[gamma::skip(literal.int_increment, reason = "the instruction writes the word before it is read")]
    let mut word = 0_u32;
    // SAFETY: the instruction stores MXCSR into the word that the pointer is to, and changes nothing else.
    unsafe {
        let () = asm!(
            "stmxcsr [{word}]",
            word = in(reg) &raw mut word,
            options(nostack, preserves_flags),
        );
    }
    // #[gamma::skip(bitwise.and_to_or, reason = "never true, and the holding stub, which a false answer takes, is right under any MXCSR, only slower")]
    // #[gamma::skip(bitwise.and_to_xor, reason = "never true, and the holding stub, which a false answer takes, is right under any MXCSR, only slower")]
    // #[gamma::skip(unary.remove_not, reason = "never true, and the holding stub, which a false answer takes, is right under any MXCSR, only slower")]
    word & !stubs::STICKY == stubs::MXCSR
}

/// Serializes the host's instruction stream by `IRETQ` to the next instruction, at the same privilege level (Intel SDM
/// 325462-093, vol. 3A §11.3). Not `CPUID`, which serializes too but leaves a virtual machine to its hypervisor.
fn serialize() {
    // SAFETY: the five words pushed are the frame of `IRETQ`, SS, RSP, RFLAGS, CS, and RIP, each the thread's own but
    // RIP, the block's end: it returns there with the stack pointer, the flags, and the segments it had. The pushes go
    // below the stack pointer, where a block without `nostack` may write.
    unsafe {
        let () = asm!(
            "mov {sp}, rsp",
            "mov {word:e}, ss",
            "push {word}",
            "push {sp}",
            "pushfq",
            "mov {word:e}, cs",
            "push {word}",
            "lea {word}, [rip + 2f]",
            "push {word}",
            "iretq",
            "2:",
            sp = out(reg) _,
            word = out(reg) _,
        );
    }
}

/// Runs the generated code at host address `code`, which `memory` holds, through the entry stub at `entry`, on `stack`
/// with its context; first, after a write or at a run's first entry, makes what was written to `memory` visible to the
/// instruction fetch.
pub(crate) fn enter(memory: &mut CodeMemory, entry: *const u8, stack: &mut CodeStack, code: usize) {
    if core::mem::take(&mut memory.written) {
        serialize();
    }
    // SAFETY: `entry` is the entry stub or the holding stub that the engine assembled at the start of its arena, which
    // follows the System V ABI of this signature: it saves the callee-saved registers and returns through the exit stub
    // after the code it jumps to, of the same arena compiled for this context's layout: a block at its start, or a
    // stepping version at the check of one of its boundaries, where the state is whole and the host flags hold nothing
    // the code reads (`Translate`'s `# Safety`), with the rest of the block's charge taken off the budget. The code
    // finds MXCSR's control bits at the default: the run read them at its start, and nothing since changed them
    // (`stubs`), or the holding stub loads the default and restores the word before it returns. The code uses the CPU's
    // features that the engine tested for or gave it by the layout's `fp`, after its test of the host. No entry reaches
    // a boundary inside the 5 bytes of a patched exit: the change of code that patched it took a fresh key, whose flush
    // forgot the version and its boundaries before the run that follows enters again. The arena isn't written while the
    // code runs, since writes take the memory by `&mut`, which this call holds, but for one patch (`patched-exit`): an
    // access that changed translated code writes, on this thread, between its call and its return, `jmp` to the exit
    // the context names over the 5 bytes at the end of that exit's instruction, which the running code reaches only
    // after the return, then serializes; the exit leaves as any exit does, and the flush that follows drops the
    // block. What was written before it runs after the serializing instruction of the first entry since, on this core;
    // a thread moved to another core during the run returns there by `IRET`, which serializes, or by `ERETU` on a host
    // with FRED, the accepted exception (the module's limits); one moved between runs meets that of the next run's
    // first entry. The context's pointers are the core's state and the bus with its tracking, two borrows the run
    // holds mutably, which don't overlap and which it doesn't use before the return. The code calls the architecture's
    // functions of the state itself (`BlockOut::call_state`) and passes each the state's pointer as its `&mut
    // I::State`: `pointers` made it from the `&mut I::State` of the architecture's value, the function takes the same
    // state and reads and writes only it (`Translate`'s `# Safety`), no reference to the state or to that value is
    // alive while the code runs, and no access helper, whose turn to the state is `own`'s, runs inside such a call, so
    // the function's is the one reference to the state during it. The stub makes the context's base, a pointer with the
    // provenance of the whole mapping of `stack`, which the call borrows mutably, the stack pointer: the code and the
    // Rust it calls run on the stack below the context, the code keeps the stack pointer the base less the depth
    // `BlockOut` knows, and every exit leaves at the base, where the exit stub reads the host's stack pointer back.
    let stub = unsafe {
        core::mem::transmute::<*const u8, extern "sysv64" fn(*mut Context, usize)>(entry)
    };
    stub(stack.base(), code);
}

/// The instant of an access whose access word is `word`, at the code's budget `budget`: the core's cycle at which its
/// instruction starts, the context's `end` less the budget, less the word, on the core's clock. It computes no instant,
/// only the cycle: a target that uses the access's instant as one does ([`AccessInstant`]).
#[inline]
const fn instant(context: &Context, budget: i64, word: u64) -> AccessInstant<'_> {
    let before = budget.cast_unsigned().wrapping_add(word);
    AccessInstant::new(&context.clock, cycle(context, before))
}

/// The core's cycle at which an access's instruction starts, from edge 0 of its clock: the context's `end` less
/// `before`, the sum of the code's budget and the access's word.
#[inline]
const fn cycle(context: &Context, before: u64) -> CycleAt {
    // invariant-not-enforced: access-in-run (specs/architecture/access-site.md): the cycle lies from the run's entry to
    // `end`, so the operations modulo 2^64 are exact.
    CycleAt::new(context.end.get().wrapping_sub(before))
}

/// The form `INDEX` of [`AccessForm::ALL`], as [`Form::FORM`]: an index out of its range doesn't compile.
struct Form<const INDEX: usize>;

impl<const INDEX: usize> Form<INDEX> {
    const FORM: AccessForm = AccessForm::ALL[INDEX];
}

/// The result of an access that failed with `fault`: the fault bit, the fault kept in the context.
const fn failed(context: &mut Context, fault: Fault) -> u64 {
    context.fault = fault;
    SLOW_FAULT
}

/// The fault `kind` of an access at `addr` in `direction`.
const fn fault(direction: Direction, kind: FaultKind, addr: u32) -> Fault {
    let access = match direction {
        Direction::Read => AccessKind::Read,
        Direction::Write => AccessKind::Write,
    };
    Fault { kind, addr, access }
}

/// The fault `kind` of the access of the form `FORM` at `address`, out of the path of one that succeeds: its one
/// transfer's bus fault, or the core's refusal.
#[cold]
#[inline(never)]
fn faulted<const FORM: usize>(context: &mut Context, kind: FaultKind, address: u32) -> u64 {
    failed(
        context,
        fault(Form::<FORM>::FORM.direction(), kind, address),
    )
}

/// The load at `address` that the core's alignment split into `transfers`, then its fault `then`, out of the path of
/// one transfer: each transfer read in order through the core's read until a bus fault; where all completed and one
/// changed translated code, its instruction's exit is patched ([`patch_exit`]). Generic over the chip alone, as
/// [`split_write`].
#[cold]
#[inline(never)]
fn split_read<C: Chip>(
    context: &mut Context,
    space: Space<'_, C>,
    transfers: &Transfers,
    (then, address): (Option<FaultKind>, u32),
    at: AccessInstant<'_>,
) -> u64 {
    let Space { code, bus } = space;
    let mut changed = 0;
    let done = transfers.read(|t| code::read((&mut *code, &mut *bus), t, || at, &mut changed));
    // #[gamma::skip(stmt.delete_call, reason = "no helper reads the pointer in between: a split access is its instruction's last, and a set of a range, the first with its new table too, ends the run, whose next start takes the pointer; a release keeps the table, and only ends the pointer's validity, which no test sees")]
    context.reroute(Bus::<C>::INTERCEPTS, bus.routes());
    ended(context, done, (Direction::Read, then, address), changed)
}

/// The store at `address` that the core's alignment split into `transfers`, then its fault `then`, out of the path of
/// one transfer: each transfer of `value` written in order through the core's write until a bus fault; where all
/// completed and one changed translated code, its instruction's exit is patched ([`patch_exit`]).
///
/// Generic over the chip alone, a function per direction, so that one chip's tests run every arm in one instance
/// (`FAILED_APPROACHES.md`, "llvm-cov counts the best single instantiation").
#[cold]
#[inline(never)]
fn split_write<C: Chip>(
    context: &mut Context,
    space: Space<'_, C>,
    transfers: &Transfers,
    (then, address, value): (Option<FaultKind>, u32, u32),
    at: AccessInstant<'_>,
) -> u64 {
    let Space { code, bus } = space;
    let mut changed = 0;
    let write = |t, bits| code::write((&mut *code, &mut *bus), (t, bits), || at, &mut changed);
    let done = transfers.write(value, write).map(|()| 0);
    // #[gamma::skip(stmt.delete_call, reason = "no helper reads the pointer in between: a split access is its instruction's last, and a set of a range, the first with its new table too, ends the run, whose next start takes the pointer; a release keeps the table, and only ends the pointer's validity, which no test sees")]
    context.reroute(Bus::<C>::INTERCEPTS, bus.routes());
    // #[gamma::skip(expr.increment, reason = "bit 0 of the answer, which the generated code doesn't read")]
    ended(context, done, (Direction::Write, then, address), changed)
}

/// The result of a split access in `direction` at `address` that ended as `done`, then the core's fault `then`, its
/// transfers' flags `flags` ([`code::CHANGED`], [`code::ENDED`]): the value read or 0, with [`SLOW_ENDED`] where a
/// transfer ended the core's run, or the fault bit, the context's `ended` set where one did. Where the access completed
/// and a transfer changed translated code, its instruction's exit is patched, unless one ended the run: the instruction
/// then leaves by the end, and the next run's key check flushes the code.
fn ended(
    context: &mut Context,
    done: Result<u32, Fault>,
    (direction, then, address): (Direction, Option<FaultKind>, u32),
    flags: u8,
) -> u64 {
    let end = flags & code::ENDED != 0;
    context.ended |= end;
    match (done, then) {
        (Ok(value), None) if end => u64::from(value) | SLOW_ENDED,
        (Ok(value), None) => {
            if flags == code::CHANGED {
                // #[gamma::skip(call_result.default, reason = "the call is made still, and its result, unit, is its type's default")]
                patch_exit(context);
            }
            u64::from(value)
        }
        (Ok(_), Some(kind)) => failed(context, fault(direction, kind, address)),
        (Err(fault), _) => failed(context, fault),
    }
}

/// The context's `state` and `space` of the core `core` being run, from two borrows of values that don't overlap: the
/// state's address from the architecture's value, which holds it, through [`Translate::state_mut`], and the bus's from
/// the tracked bus ([`bus_of`]). They hold until the engine next uses `core`: while the code runs, nothing makes a
/// reference to the architecture's value or to the tracked bus but through them.
pub(crate) fn pointers<I: Translate>(core: &mut Running<'_, I>) -> (*mut u8, *mut ()) {
    // SAFETY: the engine calls `Translate::state_mut` here for the run's state pointer, as its `# Safety` allows, and it
    // returns the same state at every call with no side effect, so the pointer to it stays valid while the run holds
    // the architecture's value and makes no other reference to it.
    let state = unsafe { core.arch.state_mut() };
    ((&raw mut *state).cast(), bus_of(core.tracked))
}

/// The context's `space` of `tracked`: the address of its bus, with the provenance of the whole tracked bus, so that a
/// helper reaches the bus at no offset and the code tracking from it. The bus at the space keeps the common load's path
/// one instruction shorter than the tracked bus at it (specs/planned/memory-access/bus.md at 53b89502d, "Changes by the
/// author").
///
/// The raw pointer to the whole comes first, and the field's from it with no reference between: a pointer made from a
/// reference to the bus alone couldn't step back to the code tracking.
const fn bus_of(tracked: &mut Tracked<dyn BusCode>) -> *mut () {
    let tracked = &raw mut *tracked;
    // SAFETY: `tracked` comes from the reference this call holds, so it points to a live tracked bus; the projection
    // computes the field's address from the bus's vtable, which the pointer carries, and reads and writes no memory of
    // the tracked bus.
    unsafe { (&raw mut (*tracked).bus).cast() }
}

/// What a helper reaches of the bus the core runs on: the code tracking and the bus, the two fields of [`Tracked`]. The
/// core's state is apart from both; the context's `state` reaches it.
struct Space<'a, C: Chip> {
    code: &'a mut Code,
    bus: &'a mut Bus<C>,
}

/// The context the generated code was entered with, and the code tracking and the bus of the chip type `C` that the
/// core runs on.
///
/// # Safety
/// `context` points to the context the generated code was entered with, which nothing else refers to during the call;
/// and its `space` to the bus of the run's `Tracked<Bus<C>>`, with the provenance of the whole, which the run borrows
/// mutably, and of which nothing else refers to the code tracking or the bus during the call. A caller that goes on in
/// another function that takes `entry` uses the references no more, and has none of them as a parameter, by itself or in
/// a [`Space`] by value: a parameter holds to the caller's end, used or not. A `&Space` is no such parameter: what holds
/// is the caller's two pointers, not what they point to.
#[inline]
unsafe fn entered<'a, C: Chip>(context: *mut Context) -> (&'a mut Context, Space<'a, C>) {
    // SAFETY: the caller's contract: the context is the entered one, unreferenced during the call.
    let context = unsafe { &mut *context };
    // invariant-not-enforced: space-is-the-bus (specs/architecture/memory.md): `execute` writes the address of the bus,
    // with the provenance of the whole tracked bus, at each entry; the code holds only the helpers of the table its
    // engine was made with; only `Translator<I, C>` makes and runs an engine, with the table of `I` and `C` and the
    // `Tracked<Bus<C>>` of a `TrackedBus<C>`, and no coercion turns it into another chip's translator. The bus lies at
    // its offset in it.
    let tracked = (context.space)
        .wrapping_byte_sub(offset_of!(Tracked<Bus<C>>, bus))
        .cast::<Tracked<Bus<C>>>();
    // SAFETY: the caller's contract and the invariant above: `tracked` is the run's tracked bus, borrowed mutably by the
    // run, which doesn't use that borrow while the code runs; the projections reach its two fields, which don't overlap,
    // and nothing else refers to them during the call. The state, which the context's `state` points to, the generated
    // code writes, and only [`own`] refers to during an access, lies in the core, another borrow of the run.
    let space = unsafe {
        Space {
            code: &mut (*tracked).code,
            bus: &mut (*tracked).bus,
        }
    };
    (context, space)
}

/// The route of `address` in the page table that the context at `entry` names ([`route_in`]).
///
/// # Safety
/// `entry` points to the context the generated code was entered with, of which nothing refers to `routes` mutably during
/// the call.
#[inline]
unsafe fn route(entry: *const Context, address: u32) -> usize {
    // SAFETY: the caller's contract: the context is the entered one, initialized, and the field is read, not referred to.
    let routes = unsafe { (*entry).routes };
    // invariant-not-enforced: table-is-the-bus-s (specs/architecture/access-site.md): `routes` was taken from the bus the
    // core runs on by `refresh` or `Engine::follow` before the entry, or by `Context::reroute`, after the last access that
    // may have changed the table.
    // SAFETY: by the invariant above the pointer comes from a reference to the table that the run's bus holds: the chip
    // type's, which nothing frees or writes, or the bus's own mapping, which lives as long as the bus, which the run
    // borrows, and whose bytes nothing wrote since. The reference ends with this call, during which nothing writes them.
    let routes = unsafe { &*routes };
    route_in(routes, address)
}

/// The load of the form `FORM` that the generated code calls for every load of it: the context's `before` stored, then
/// the function of `address`'s route in the bus's page table ([`Reads::TO`]), reached by a tail call with the helper's
/// own arguments, so that it keeps no frame (specs/architecture/route.md, "The helpers").
///
/// # Safety
/// As [`entered`]'s.
unsafe extern "C" fn read<I: Translate, C: Chip, const FORM: usize>(
    entry: *mut Context,
    address: u32,
    word: u64,
    other: u32,
    budget: i64,
) -> u64 {
    // The budget and the word enter the instant only as their sum, `before`, stored for the general and the unaligned
    // paths (specs/architecture/route.md, "The frameless helper").
    let before = budget.cast_unsigned().wrapping_add(word);
    // SAFETY: the caller's contract, which is `entered`'s: the context is the entered one, unreferenced during the call.
    unsafe { (*entry).before = before };
    // SAFETY: the caller's contract, which holds `route`'s: this function has no reference to the context.
    let route = unsafe { route(entry, address) };
    // #[gamma::skip(logical.and_remove_left, reason = "no page of a chip that lists no interceptor is marked, so the other operand is false where INTERCEPTS is")]
    // #[gamma::skip(logical.and_remove_right, reason = "the general path for every access of a chip that lists an interceptor: the same answer, and it only costs")]
    // #[gamma::skip(logical.and_to_or, reason = "the general path for every access of a chip that lists an interceptor: the same answer, and it only costs")]
    // #[gamma::skip(cond.always_true, reason = "the general path for every access of a chip that lists an interceptor: the same answer, and it only costs")]
    if Bus::<C>::INTERCEPTS && route >= ROUTES {
        // invariant-not-enforced: rare-from-scratch (specs/architecture/route.md): nothing was read yet, so
        // `read_general` makes the load from the same address and `before`, once, after the interceptors' catch-ups.
        // SAFETY: the caller's contract, which is `read_general`'s.
        return unsafe {
            read_general::<I, C, FORM>(
                entry, address,
                // #[gamma::skip(expr.increment, expr.decrement, reason = "a load's general path takes its cycle from the context's `before` and ignores its word, operand, and budget")]
                word,
                // #[gamma::skip(expr.increment, expr.decrement, reason = "a load's general path takes its cycle from the context's `before` and ignores its word, operand, and budget")]
                other,
                // #[gamma::skip(expr.increment, expr.decrement, reason = "a load's general path takes its cycle from the context's `before` and ignores its word, operand, and budget")]
                budget,
            )
        };
    }
    let to = Reads::<I, C, FORM>::TO[route & (ROUTES - 1)];
    // invariant-not-enforced: space-is-the-bus (specs/architecture/memory.md): this function has no reference to what
    // `entry` reaches, and the jump makes its own.
    // SAFETY: the caller's contract, which is each route's function's.
    unsafe { to(entry, address, word, other, budget) }
}

/// The load of [`read`] by the route `R`: `address` taken through the core's alignment, `I::align`, and the bus of the
/// chip type `C` at the route's target, at the access's instant; the value read, or the fault bit.
///
/// Its path is an aligned load's: any other leaves it by a tail call of [`read_general`] with its own arguments, so
/// that no call returns into it there and it keeps no frame (specs/architecture/route.md, "The frameless helper").
/// Where `BY_CALL`, the target's callback may ask its listed count by a call ([`read_by_call`]).
///
/// # Safety
/// As [`entered`]'s.
unsafe extern "C" fn read_at<
    I: Translate,
    C: Chip,
    const FORM: usize,
    R: Route<C>,
    const BY_CALL: bool,
>(
    entry: *mut Context,
    address: u32,
    word: u64,
    other: u32,
    budget: i64,
) -> u64 {
    let form = Form::<FORM>::FORM;
    // SAFETY: the caller's contract, which is `entered`'s.
    let (context, space) = unsafe { entered::<C>(entry) };
    let before = budget.cast_unsigned().wrapping_add(word);
    let Alignment::Aligned(transfer) = I::align(address, form.width(), form.align()) else {
        // invariant-not-enforced: rare-from-scratch (specs/architecture/route.md): up to here the load made no transfer
        // and changed nothing, so `read_general` redoes it from the same address and `before`, and makes it once.
        // SAFETY: the caller's contract, which is `read_general`'s.
        // #[gamma::skip(literal.int_increment, reason = "the callee ignores this argument")]
        // #[gamma::skip(literal.int_decrement, reason = "the callee ignores this argument")]
        return unsafe { read_general::<I, C, FORM>(entry, address, 0, other, 0) };
    };
    let shared = &*context;
    let quick = R::read::<BY_CALL>(&mut *space.bus, transfer, move || {
        instant(shared, 0, before)
    });
    let whole = Whole::<I, C, FORM, R, BY_CALL>::READ;
    // SAFETY: the caller's contract, which is `read_answered`'s; `whole` is `read_general` or `read_by_call`.
    unsafe { read_answered::<I, C, FORM>((entry, address, word, other, budget), quick, whole) }
}

/// The load that [`read_at`] goes on with where its quick read left all of it, picked by the compiler: the second
/// function of a target that has one ([`Route::BY_CALL`]), and after that, and for every other, the general path.
struct Whole<I, C, const FORM: usize, R, const BY_CALL: bool>(PhantomData<(I, C, R)>);

impl<I: Translate, C: Chip, const FORM: usize, R: Route<C>, const BY_CALL: bool>
    Whole<I, C, FORM, R, BY_CALL>
{
    const READ: Helper = if R::BY_CALL && !BY_CALL {
        read_by_call::<I, C, FORM, R>
    } else {
        read_general::<I, C, FORM>
    };
}

/// [`read_at`] of a target whose listed count isn't one to one with the core's clock, from the start: its callback asks
/// the count by a call, so it has a frame. Out of [`read_at`]'s line, with the helper's arguments, so that the read of
/// a count that is one to one keeps none.
///
/// # Safety
/// As [`entered`]'s.
#[inline(never)]
unsafe extern "C" fn read_by_call<I: Translate, C: Chip, const FORM: usize, R: Route<C>>(
    entry: *mut Context,
    address: u32,
    word: u64,
    other: u32,
    budget: i64,
) -> u64 {
    // invariant-not-enforced: rare-from-scratch (specs/architecture/route.md): the quick read of the caller made no
    // transfer, so this one makes the load from the same arguments, once.
    // SAFETY: the caller's contract, which is `read_at`'s: it passes its own arguments on and makes no reference.
    unsafe {
        read_at::<I, C, FORM, R, true>(
            entry, address, word,
            // #[gamma::skip(expr.increment, expr.decrement, reason = "a load ignores the operand")]
            other, budget,
        )
    }
}

/// The end of [`read_at`]: the quick read's answer `quick`, the access's arguments `entry` to `budget`, and the load that
/// makes it from the start where the quick read left all of it, `whole`. Generic over the form alone, not the route, so
/// that one instance holds every answer's arm.
///
/// It takes no reference to the context, the tracking, or the bus: a reference parameter holds for the whole call, in
/// which [`refused`], `whole`, and [`undelivered`] make their own from `entry` and write through them.
///
/// # Safety
/// As [`entered`]'s; `whole` is a function of the helper's contract, [`read_general`] or [`read_by_call`].
#[expect(
    clippy::inline_always,
    reason = "measured: called, it gives each load of a register a frame, 19 % of membench-registers-status and 27 % of \
              -timebase; the compiler inlines it by itself on the bench machine, and this keeps it so"
)]
#[inline(always)]
unsafe fn read_answered<I: Translate, C: Chip, const FORM: usize>(
    (entry, address, word, other, budget): (*mut Context, u32, u64, u32, i64),
    quick: Result<Result<(u32, Option<Change>), BusFault>, General>,
    whole: Helper,
) -> u64 {
    match quick {
        Ok(Ok((value, None))) => u64::from(value),
        Ok(Ok((value, Some(change)))) => {
            // SAFETY: the caller's contract, which is `entered`'s.
            let (context, space) = unsafe { entered::<C>(entry) };
            read_changed(context, space, (change, address), value)
        }
        // invariant-not-enforced: space-is-the-bus (specs/architecture/memory.md): this function holds no reference to
        // what `entry` reaches, and the call makes its own.
        // SAFETY: the caller's contract, which is `refused`'s.
        Ok(Err(BusFault { .. })) => unsafe {
            // #[gamma::skip(expr.decrement, reason = "the callee ignores a load's word, budget, and operand: its cycle is the context's `before`")]
            // #[gamma::skip(expr.increment, reason = "the callee ignores a load's word, budget, and operand: its cycle is the context's `before`")]
            refused::<I, C, FORM>(entry, address, word, other, budget)
        },
        // invariant-not-enforced: rare-from-scratch (specs/architecture/route.md): the quick read made no transfer and
        // changed nothing but the bus's record where it answers so, so `whole` makes the load from the same arguments,
        // once.
        // SAFETY: the caller's contract, which is `whole`'s, one of two functions of the helper's contract; as at a
        // direct call, this function holds no reference to what `entry` reaches, and the call makes its own.
        Err(General::Whole) => unsafe {
            whole(
                entry, address, word,
                // #[gamma::skip(expr.increment, expr.decrement, reason = "a load ignores the operand")]
                other, budget,
            )
        },
        // invariant-not-enforced: rare-from-scratch (specs/architecture/route.md): the transfer is made, and
        // `undelivered` makes none.
        // SAFETY: the caller's contract, which is `undelivered`'s, `entered`'s.
        // #[gamma::skip(expr.decrement, reason = "the callee ignores a load's word and budget: its cycle is the context's `before`")]
        // #[gamma::skip(expr.increment, reason = "the callee ignores a load's word and budget: its cycle is the context's `before`")]
        Err(General::Delivery(answer)) => unsafe {
            undelivered::<I, C, FORM>(entry, address, word, answer, budget)
        },
    }
}

/// A helper's signature: the context, the address, the access word, the other operand, and the budget.
type Helper = unsafe extern "C" fn(*mut Context, u32, u64, u32, i64) -> u64;

/// How a route's function reaches the bus: a target's quick access, none, or the bus's own route on a shared page.
trait Route<C: Chip> {
    /// Whether a read has a second function, whose callback may ask its listed count by a call ([`read_by_call`]).
    const BY_CALL: bool = false;
    /// The quick read, of the second function where `BY_CALL`.
    fn read<'m, const BY_CALL: bool>(
        bus: &mut Bus<C>,
        transfer: Transfer,
        at: impl Fn() -> AccessInstant<'m>,
    ) -> Result<Result<(u32, Option<Change>), BusFault>, General>;
    /// The quick write.
    fn write<'m>(
        bus: &mut Bus<C>,
        transfer: Transfer,
        value: u32,
        at: impl Fn() -> AccessInstant<'m>,
    ) -> Result<Result<Option<Change>, BusFault>, General>;
}

/// The route of the target `T`, whose window holds the page: its leaf.
struct To<const T: usize>;

impl<C: Chip, const T: usize> Route<C> for To<T> {
    const BY_CALL: bool = Bus::<C>::reads_by_call::<T>();

    #[inline]
    fn read<'m, const BY_CALL: bool>(
        bus: &mut Bus<C>,
        transfer: Transfer,
        at: impl Fn() -> AccessInstant<'m>,
    ) -> Result<Result<(u32, Option<Change>), BusFault>, General> {
        bus.read_quick_at::<T, BY_CALL, _>(transfer, at)
    }

    #[inline]
    fn write<'m>(
        bus: &mut Bus<C>,
        transfer: Transfer,
        value: u32,
        at: impl Fn() -> AccessInstant<'m>,
    ) -> Result<Result<Option<Change>, BusFault>, General> {
        bus.write_quick_at::<T, _>(transfer, value, at)
    }
}

/// The route 0: no window, a bus fault.
struct Gap;

impl<C: Chip> Route<C> for Gap {
    #[inline]
    fn read<'m, const BY_CALL: bool>(
        bus: &mut Bus<C>,
        _: Transfer,
        _: impl Fn() -> AccessInstant<'m>,
    ) -> Result<Result<(u32, Option<Change>), BusFault>, General> {
        Ok(Err(bus.unrouted()))
    }

    #[inline]
    fn write<'m>(
        bus: &mut Bus<C>,
        _: Transfer,
        _: u32,
        _: impl Fn() -> AccessInstant<'m>,
    ) -> Result<Result<Option<Change>, BusFault>, General> {
        Ok(Err(bus.unrouted()))
    }
}

/// The route of a shared page: the bus's quick access, by its own route, the tree.
struct Shared;

impl<C: Chip> Route<C> for Shared {
    #[inline]
    fn read<'m, const BY_CALL: bool>(
        bus: &mut Bus<C>,
        transfer: Transfer,
        at: impl Fn() -> AccessInstant<'m>,
    ) -> Result<Result<(u32, Option<Change>), BusFault>, General> {
        bus.read_quick(transfer, at)
    }

    #[inline]
    fn write<'m>(
        bus: &mut Bus<C>,
        transfer: Transfer,
        value: u32,
        at: impl Fn() -> AccessInstant<'m>,
    ) -> Result<Result<Option<Change>, BusFault>, General> {
        bus.write_quick(transfer, value, at)
    }
}

/// The load of the target `T` of the form `FORM`, picked by the compiler: [`read_at`] of its route below the
/// description's length, of the route 0 past it, so that no function of a target past the description is built.
struct ReadTo<I, C, const FORM: usize, const T: usize>(PhantomData<(I, C)>);

impl<I: Translate, C: Chip, const FORM: usize, const T: usize> ReadTo<I, C, FORM, T> {
    const AT: Helper = if T < C::TARGETS.len() {
        read_at::<I, C, FORM, To<T>, false>
    } else {
        read_at::<I, C, FORM, Gap, false>
    };
}

/// The store of the target `T`, as [`ReadTo`]'s.
struct WriteTo<I, C, const FORM: usize, const T: usize>(PhantomData<(I, C)>);

impl<I: Translate, C: Chip, const FORM: usize, const T: usize> WriteTo<I, C, FORM, T> {
    const AT: Helper = if T < C::TARGETS.len() {
        write_at::<I, C, FORM, To<T>>
    } else {
        write_at::<I, C, FORM, Gap>
    };
}

/// The functions of the targets `0` to `511` of one direction as an array, by the literals of `sim::targets!`.
macro_rules! helpers {
    ($to:ident; $($n:literal)*) => {
        [$($to::<I, C, FORM, $n>::AT),*]
    };
}

/// The loads of the form `FORM` by route.
struct Reads<I, C, const FORM: usize>(PhantomData<(I, C)>);

impl<I: Translate, C: Chip, const FORM: usize> Reads<I, C, FORM> {
    /// The function of each route.
    const TO: [Helper; ROUTES] = sim::by_route!(
        Helper;
        sim::targets!(helpers!(ReadTo)),
        read_at::<I, C, FORM, Gap, false>,
        read_at::<I, C, FORM, Shared, false>
    );
}

/// The stores of the form `FORM` by route.
struct Writes<I, C, const FORM: usize>(PhantomData<(I, C)>);

impl<I: Translate, C: Chip, const FORM: usize> Writes<I, C, FORM> {
    /// The function of each route.
    const TO: [Helper; ROUTES] = sim::by_route!(
        Helper;
        sim::targets!(helpers!(WriteTo)),
        write_at::<I, C, FORM, Gap>,
        write_at::<I, C, FORM, Shared>
    );
}

/// The end of [`read`] or [`write()`] whose quick access made its transfer, answered `answer`, and left its delivery
/// ([`General::Delivery`]): the bus delivers and ends the run at the access's instant ([`Bus::deliver_quick`]), and the
/// access answers as one of the general path. It makes no transfer: the address and the form's width are the
/// transfer's, which the quick access had aligned. Out of the access's path, with the helper's arguments but `answer`
/// in the place of the operand, so that the helper reaches it by a tail call. Its instant is a load's from the
/// context's `before`, and a store's from its word and its budget ([`before`]).
///
/// # Safety
/// As [`entered`]'s.
#[cold]
#[inline(never)]
unsafe extern "C" fn undelivered<I: Translate, C: Chip, const FORM: usize>(
    entry: *mut Context,
    address: u32,
    word: u64,
    answer: Undelivered,
    budget: i64,
) -> u64 {
    // SAFETY: the caller's contract, which is `entered`'s: this function is reached by a tail call alone, with the
    // helper's own `entry`, and makes its references anew. `read_answered` holds none at the call, and `write_answered`
    // holds its parameter `&Space` alone, which protects its two pointers and not what they point to.
    let (context, space) = unsafe { entered::<C>(entry) };
    let form = Form::<FORM>::FORM;
    // A load's `before` is the one `read` stored for this access: nothing writes it until the load is done.
    let before = before(context, form.direction(), (word, budget));
    let shared = &*context;
    // invariant-not-enforced: rare-from-scratch (specs/architecture/route.md): the address and the width are those of
    // the transfer that answered `answer`.
    let transfer = (address, form.width(), answer);
    let answer = (space.bus).deliver_quick(transfer, move || instant(shared, 0, before));
    context.reroute(Bus::<C>::INTERCEPTS, space.bus.routes());
    match answer {
        Ok((value, None)) => u64::from(value),
        Ok((value, Some(change))) => read_changed(context, space, (change, address), value),
        // The operand, 0: `refused` gives a store's to the core's own registers alone, which no target holds.
        // invariant-not-enforced: space-is-the-bus (specs/architecture/memory.md): `context` and `space` had their last
        // use above, and the call makes its own from `entry`.
        // SAFETY: the caller's contract, which is `refused`'s.
        // #[gamma::skip(literal.int_increment, reason = "the callee gives the operand to the core's own registers alone, which no target holds")]
        Err(BusFault { .. }) => unsafe {
            refused::<I, C, FORM>(
                entry, address,
                // #[gamma::skip(expr.increment, expr.decrement, reason = "the callee gives the word and the budget to the core's own registers alone, which no target holds")]
                word, 0,
                // #[gamma::skip(expr.increment, expr.decrement, reason = "the callee gives the word and the budget to the core's own registers alone, which no target holds")]
                budget,
            )
        },
    }
}

/// The load of [`read`] off its quick path, from the start: one transfer that the quick access left whole
/// ([`General::Whole`]), by the bus's general path; any other alignment by [`read_unaligned`]. Out of the
/// load's path, with the helper's arguments, so that [`read`] reaches it by a tail call and keeps no frame for it; the
/// instant from the context's `before`, which `read` stored, since the word and the budget live in no register past
/// `read`'s route (specs/architecture/route.md, "The frameless helper").
///
/// # Safety
/// As [`entered`]'s.
#[cold]
#[inline(never)]
unsafe extern "C" fn read_general<I: Translate, C: Chip, const FORM: usize>(
    entry: *mut Context,
    address: u32,
    _: u64,
    other: u32,
    _: i64,
) -> u64 {
    let form = Form::<FORM>::FORM;
    // SAFETY: the caller's contract, which is `entered`'s.
    let (context, space) = unsafe { entered::<C>(entry) };
    let (word, budget) = (context.before, 0);
    let Alignment::Aligned(transfer) = I::align(address, form.width(), form.align()) else {
        // invariant-not-enforced: space-is-the-bus (specs/architecture/memory.md): `context` and `space` aren't used
        // past the jump.
        // SAFETY: the caller's contract, which is `read_unaligned`'s.
        return unsafe { read_unaligned::<I, C, FORM>(entry, address, word, other, budget) };
    };
    let shared = &*context;
    let answer = (space.bus).read(transfer, move || instant(shared, budget, word));
    context.reroute(Bus::<C>::INTERCEPTS, space.bus.routes());
    match answer {
        Ok((value, None)) => u64::from(value),
        Ok((value, Some(change))) => read_changed(context, space, (change, address), value),
        // invariant-not-enforced: space-is-the-bus (specs/architecture/memory.md): `context` and `space` aren't used
        // past the call, which takes them anew from `entry`.
        // SAFETY: the caller's contract, which is `refused`'s.
        Err(BusFault { .. }) => unsafe {
            // #[gamma::skip(expr.decrement, reason = "the callee ignores a load's word, budget, and operand: its cycle is the context's `before`")]
            // #[gamma::skip(expr.increment, reason = "the callee ignores a load's word, budget, and operand: its cycle is the context's `before`")]
            refused::<I, C, FORM>(entry, address, word, other, budget)
        },
    }
}

/// The end of [`read`] at `address` whose answer carries a change, `value` read, and of an access of either direction
/// that left its delivery ([`undelivered`]), a store's value 0: where the change lies in translated code, a change of the
/// code and its instruction's exit patched ([`patch_exit`]), but where the access ended the run; and the end. Only a load
/// where the chip's reads may change code in a run that goes on ([`sim::Layout::reads_change`]) passes an exit, and one
/// inside which a model or a master woke has ended the run. Out of the access's path (specs/architecture/memory.md,
/// "Code tracking").
#[cold]
#[inline(never)]
fn read_changed<C: Chip>(
    context: &mut Context,
    Space { code, bus }: Space<'_, C>,
    (change, address): (Change, u32),
    value: u32,
) -> u64 {
    // #[gamma::skip(logical.and_remove_left, reason = "only a chip whose runs end sets an end bit or an end flag, so the other operand is false where ENDS_RUNS is")]
    let ends = Bus::<C>::ENDS_RUNS && change.ends_run();
    if code.touched(change, address, bus) {
        code.changed();
        // An access that also ended the run leaves by the end: the next run's key check flushes the code.
        // #[gamma::skip(cond.always_true, reason = "an access that also ends the run leaves by the end, so its exit's patch is never taken")]
        if !ends {
            patch_exit(context);
        }
    }
    if ends {
        u64::from(value) | SLOW_ENDED
    } else {
        u64::from(value)
    }
}

/// What an access whose transfer faulted does before its fault, by the chip `C`: nothing on a chip without connections,
/// models, and masters, whose access that faults stores nothing and ends no run; else the test of the stores of its
/// reactions and wake-ups and the end ([`reacted`]). Picked by the compiler.
struct Faults<C>(PhantomData<C>);

impl<C: Chip> Faults<C> {
    const REACTED: fn(&mut Context, Space<'_, C>) = if C::CONNECTIONS.is_empty() && !Bus::<C>::WAKES
    {
        unchanged::<C>
    } else {
        reacted::<C>
    };
}

/// Nothing: the access that faulted stored nothing.
#[inline]
const fn unchanged<C: Chip>(_: &mut Context, _: Space<'_, C>) {}

/// The end of [`read`] or [`write()`] whose transfer faulted on a chip with connections, models, or masters: where the
/// reactions or the wake-ups of the access stored into translated code, by the bus's record, a change of the code, with
/// no exit patched, since the fault leaves for the engine, whose key check flushes; the context's `ended` set from the
/// bus's end flag ([`Bus::take_end`]). Out of the access's path: only a chip with connections, models, or masters
/// reaches it.
#[cold]
#[inline(never)]
fn reacted<C: Chip>(context: &mut Context, Space { code, bus }: Space<'_, C>) {
    // #[gamma::skip(cond.always_true, reason = "a code change that wasn't needed: only the flush count differs")]
    if code.faulted(bus) {
        code.changed();
    }
    context.ended |= bus.take_end();
}

/// The load of [`read`] that the core's alignment doesn't answer with one transfer, split or refused, from the start:
/// out of the aligned path, with the helper's arguments, so that [`read`] reaches it by a tail call.
///
/// # Safety
/// As [`entered`]'s.
#[cold]
#[inline(never)]
unsafe extern "C" fn read_unaligned<I: Translate, C: Chip, const FORM: usize>(
    entry: *mut Context,
    address: u32,
    word: u64,
    _: u32,
    budget: i64,
) -> u64 {
    // SAFETY: the caller's contract, which is `entered`'s.
    let (context, space) = unsafe { entered::<C>(entry) };
    let form = Form::<FORM>::FORM;
    match I::align(address, form.width(), form.align()).transfers() {
        Ok((transfers, then)) => {
            // On a copy of the clock, since the access's end writes the context.
            let clock = context.clock;
            let before = budget.cast_unsigned().wrapping_add(word);
            let at = AccessInstant::new(&clock, cycle(context, before));
            split_read::<C>(context, space, &transfers, (then, address), at)
        }
        Err(kind) => faulted::<FORM>(context, kind, address),
    }
}

/// The store of the form `FORM` that the generated code calls for every store of it: the function of `address`'s route
/// in the bus's page table ([`Writes::TO`]), reached by a tail call with the helper's own arguments, as [`read`]'s.
///
/// # Safety
/// As [`entered`]'s.
unsafe extern "C" fn write<I: Translate, C: Chip, const FORM: usize>(
    entry: *mut Context,
    address: u32,
    word: u64,
    value: u32,
    budget: i64,
) -> u64 {
    // SAFETY: the caller's contract, which holds `route`'s: this function has no reference to the context.
    let route = unsafe { route(entry, address) };
    // #[gamma::skip(logical.and_remove_left, reason = "no page of a chip that lists no interceptor is marked, so the other operand is false where INTERCEPTS is")]
    // #[gamma::skip(logical.and_remove_right, reason = "the general path for every access of a chip that lists an interceptor: the same answer, and it only costs")]
    // #[gamma::skip(logical.and_to_or, reason = "the general path for every access of a chip that lists an interceptor: the same answer, and it only costs")]
    // #[gamma::skip(cond.always_true, reason = "the general path for every access of a chip that lists an interceptor: the same answer, and it only costs")]
    if Bus::<C>::INTERCEPTS && route >= ROUTES {
        // invariant-not-enforced: rare-from-scratch (specs/architecture/route.md): nothing was written yet, so
        // `write_general` makes the store from the same arguments, once, after the interceptors' catch-ups.
        // SAFETY: the caller's contract, which is `write_general`'s.
        return unsafe { write_general::<I, C, FORM>(entry, address, word, value, budget) };
    }
    let to = Writes::<I, C, FORM>::TO[route & (ROUTES - 1)];
    // invariant-not-enforced: space-is-the-bus (specs/architecture/memory.md): as at `read`'s jump.
    // SAFETY: the caller's contract, which is each route's function's.
    // #[gamma::skip(expr.increment, reason = "bit 0 of the answer, which the generated code doesn't read")]
    unsafe { to(entry, address, word, value, budget) }
}

/// The store of [`write()`] by the route `R`, through the core's write: `value` written, 0 or the fault bit. Where the
/// store changed bytes of a target inside its translated range, it patches its instruction's exit ([`patch_exit`]).
///
/// Its path is an aligned store's: any other leaves it by a tail call of [`write_general`] with its own arguments, as
/// [`read_at`]'s. After the bus's write, a store into translated code leaves it by a tail call of [`wiped`]: the bus's
/// answer is one value, so the test of the range folds into the target's leaf (specs/architecture/memory.md, "A
/// transfer at its target").
///
/// # Safety
/// As [`entered`]'s.
unsafe extern "C" fn write_at<I: Translate, C: Chip, const FORM: usize, R: Route<C>>(
    entry: *mut Context,
    address: u32,
    word: u64,
    value: u32,
    budget: i64,
) -> u64 {
    let form = Form::<FORM>::FORM;
    let Alignment::Aligned(transfer) = I::align(address, form.width(), form.align()) else {
        // invariant-not-enforced: rare-from-scratch (specs/architecture/route.md): up to here the store made no
        // transfer and changed nothing, so `write_general` redoes it from the same arguments and makes it once.
        // SAFETY: the caller's contract, which is `write_general`'s.
        // #[gamma::skip(expr.increment, reason = "bit 0 of the answer, which the generated code doesn't read")]
        return unsafe { write_general::<I, C, FORM>(entry, address, word, value, budget) };
    };
    // SAFETY: the caller's contract, which is `entered`'s.
    let (context, space) = unsafe { entered::<C>(entry) };
    let shared = &*context;
    let at = move || instant(shared, budget, word);
    let answer = R::write(&mut *space.bus, transfer, value, at);
    // SAFETY: the caller's contract, which is `write_answered`'s.
    // #[gamma::skip(expr.increment, reason = "bit 0 of the answer, which the generated code doesn't read")]
    unsafe {
        write_answered::<I, C, FORM>(
            (entry, address, word, value, budget),
            &space,
            transfer,
            answer,
        )
    }
}

/// The end of [`write_at`]: the quick write's answer `answer` of `transfer`, the access's arguments `entry` to `budget`.
/// Generic over the form alone, not the route, so that one instance holds every answer's arm.
///
/// # Safety
/// As [`entered`]'s; `space` is `entry`'s.
#[expect(
    clippy::inline_always,
    reason = "measured: left to the compiler, it is a call, which gives each store to a register a frame, 49 % of \
              membench-registers-writes"
)]
#[inline(always)]
unsafe fn write_answered<I: Translate, C: Chip, const FORM: usize>(
    (entry, address, word, value, budget): (*mut Context, u32, u64, u32, i64),
    space: &Space<'_, C>,
    transfer: Transfer,
    answer: Result<Result<Option<Change>, BusFault>, General>,
) -> u64 {
    let answer = match answer {
        Ok(answer) => answer,
        // invariant-not-enforced: rare-from-scratch (specs/architecture/route.md): the transfer is made, and
        // `undelivered` makes none.
        Err(General::Delivery(answer)) => {
            // SAFETY: the caller's contract, which is `undelivered`'s, `entered`'s; `space` protects its two pointers,
            // not what they point to, as at the call of `write_general`.
            // #[gamma::skip(expr.increment, reason = "bit 0 of the answer, which the generated code doesn't read")]
            return unsafe { undelivered::<I, C, FORM>(entry, address, word, answer, budget) };
        }
        // invariant-not-enforced: rare-from-scratch (specs/architecture/route.md): the quick write made no transfer and
        // changed nothing but the bus's record, so `write_general` redoes the store from the same arguments and makes
        // it once.
        Err(General::Whole) => {
            // SAFETY: the caller's contract, which is `write_general`'s.
            // #[gamma::skip(expr.increment, reason = "bit 0 of the answer, which the generated code doesn't read")]
            return unsafe { write_general::<I, C, FORM>(entry, address, word, value, budget) };
        }
    };
    // SAFETY: the caller's contract, which is `wrote`'s.
    // #[gamma::skip(expr.increment, reason = "bit 0 of the answer, which the generated code doesn't read")]
    unsafe {
        wrote::<I, C, FORM>(
            (entry, address, word, value, budget),
            space,
            transfer,
            answer,
        )
    }
}

/// The store of [`write()`] off its quick path, from the start: one transfer that the quick access left whole
/// ([`General::Whole`]), by the bus's general path; any other alignment by [`write_cold`]; as
/// [`read_general`]'s.
///
/// # Safety
/// As [`entered`]'s.
#[cold]
#[inline(never)]
unsafe extern "C" fn write_general<I: Translate, C: Chip, const FORM: usize>(
    entry: *mut Context,
    address: u32,
    word: u64,
    value: u32,
    budget: i64,
) -> u64 {
    let form = Form::<FORM>::FORM;
    let Alignment::Aligned(transfer) = I::align(address, form.width(), form.align()) else {
        // SAFETY: the caller's contract, which is `write_cold`'s.
        return unsafe { write_cold::<I, C, FORM>(entry, address, word, value, budget) };
    };
    // SAFETY: the caller's contract, which is `entered`'s.
    let (context, space) = unsafe { entered::<C>(entry) };
    let shared = &*context;
    let at = move || instant(shared, budget, word);
    let answer = space.bus.write(transfer, value, at);
    context.reroute(Bus::<C>::INTERCEPTS, space.bus.routes());
    // SAFETY: the caller's contract, which is `wrote`'s.
    // #[gamma::skip(expr.increment, reason = "bit 0 of the answer, which the generated code doesn't read")]
    unsafe {
        wrote::<I, C, FORM>(
            // #[gamma::skip(expr.increment, reason = "wiped_ended ignores every argument but entry, and bit 0 of its answer is not read")]
            // #[gamma::skip(expr.decrement, reason = "wiped_ended ignores every argument but entry, and bit 0 of its answer is not read")]
            (entry, address, word, value, budget),
            &space,
            transfer,
            answer,
        )
    }
}

/// The end of [`write()`] and [`write_general`] whose bus, in `space`, answered `answer` to `transfer`, with the helper's
/// arguments.
///
/// # Safety
/// As [`entered`]'s.
#[inline]
unsafe fn wrote<I: Translate, C: Chip, const FORM: usize>(
    (entry, address, word, value, budget): (*mut Context, u32, u64, u32, i64),
    space: &Space<'_, C>,
    transfer: Transfer,
    answer: Result<Option<Change>, BusFault>,
) -> u64 {
    // #[gamma::skip(expr.increment, reason = "bit 0 of the answer, which the generated code doesn't read")]
    match answer {
        Ok(Some(change)) if space.code.touched(change, transfer.addr(), space.bus) => {
            // invariant-not-enforced: space-is-the-bus (specs/architecture/memory.md): `context` and `space` aren't
            // used past the jump, which takes them anew from `entry`.
            // #[gamma::skip(logical.and_remove_left, reason = "only a chip whose runs end sets an end bit or an end flag, so the other operand is false where ENDS_RUNS is")]
            if Bus::<C>::ENDS_RUNS && change.ends_run() {
                // SAFETY: the caller's contract, which is `wiped_ended`'s.
                return unsafe {
                    wiped_ended::<C>(
                        entry,
                        // #[gamma::skip(expr.decrement, reason = "the callee reads none of its arguments but the context's")]
                        address,
                        // #[gamma::skip(expr.decrement, reason = "the callee reads none of its arguments but the context's")]
                        word,
                        // #[gamma::skip(expr.decrement, reason = "the callee reads none of its arguments but the context's")]
                        value,
                        // #[gamma::skip(expr.decrement, reason = "the callee reads none of its arguments but the context's")]
                        budget,
                    )
                };
            }
            // SAFETY: the caller's contract, which is `wiped`'s.
            unsafe {
                wiped::<C>(
                    entry,
                    // #[gamma::skip(expr.decrement, reason = "the callee reads none of its arguments but the context's")]
                    address,
                    // #[gamma::skip(expr.decrement, reason = "the callee reads none of its arguments but the context's")]
                    word,
                    // #[gamma::skip(expr.decrement, reason = "the callee reads none of its arguments but the context's")]
                    value,
                    // #[gamma::skip(expr.decrement, reason = "the callee reads none of its arguments but the context's")]
                    budget,
                )
            }
        }
        // #[gamma::skip(logical.and_remove_left, reason = "only a chip whose runs end sets an end bit or an end flag, so the other operand is false where ENDS_RUNS is")]
        Ok(Some(change)) if Bus::<C>::ENDS_RUNS && change.ends_run() => SLOW_ENDED,
        Ok(_) => 0,
        // invariant-not-enforced: space-is-the-bus (specs/architecture/memory.md): as above.
        // SAFETY: the caller's contract, which is `refused`'s.
        Err(BusFault { .. }) => unsafe {
            refused::<I, C, FORM>(entry, address, word, value, budget)
        },
    }
}

/// The end of [`read`] or [`write()`] whose one transfer the bus refused: at one of the core's own registers
/// ([`Translate::OWN`]), which no target holds, the architecture's answer ([`own`]) at the run's cycle of its
/// instruction's start, `value` a store's; else, or where it refuses too, the chip's test of the stores of its
/// reactions and wake-ups ([`Faults::REACTED`]), then the bus fault at `address`. Out of the access's path, with the
/// helper's arguments, so that the helper reaches it by a tail call and keeps no frame for the call of a chip with
/// connections, models, or masters; the bus's access is made, so it redoes nothing. A store's budget and word give that
/// cycle, and a load's their sum in the context's `before`, which both of its routes here hold: the load keeps neither
/// through its route, so its arguments go unread.
///
/// # Safety
/// As [`entered`]'s.
#[cold]
#[inline(never)]
unsafe extern "C" fn refused<I: Translate, C: Chip, const FORM: usize>(
    entry: *mut Context,
    address: u32,
    word: u64,
    value: u32,
    budget: i64,
) -> u64 {
    // SAFETY: the caller's contract, which is `entered`'s.
    let (context, space) = unsafe { entered::<C>(entry) };
    // #[gamma::skip(cond.always_true, reason = "a shortcut: the architecture refuses an address outside its own")]
    if I::OWN.contains(&address) {
        let form = Form::<FORM>::FORM;
        let at = started(context, form.direction(), (word, budget));
        // SAFETY: the caller's contract: the context's `state` is the state of the core being run, an `I::State`, which
        // neither `context` nor `space` refers to.
        let answer = unsafe { own::<I>(context.state, (address, form), value, at) };
        if let Some(answer) = answer {
            return answer;
        }
    }
    (Faults::<C>::REACTED)(context, space);
    // #[gamma::skip(expr.increment, reason = "bit 0 of the answer, which the generated code doesn't read")]
    faulted::<FORM>(context, FaultKind::Bus, address)
}

/// The run's cycle at which the instruction of an access starts: a store's from the word and the budget of its
/// arguments, a load's from the context's `before`, their sum. Not generic, so that one instance runs both directions,
/// as [`own`].
#[inline]
const fn started(
    context: &Context,
    direction: Direction,
    (word, budget): (u64, i64),
) -> CycleCount {
    let before = before(context, direction, (word, budget));
    // The run's first cycle is at or before the access's (`access-in-run`), so the operation modulo 2^64 is exact.
    CycleCount::new((cycle(context, before).get()).wrapping_sub(context.first.get()))
}

/// The sum of the budget and the word of an access, from which its cycle follows, for a function that an access leaves
/// its path to: a store's from its arguments, a load's from the context, where [`read`] stored it. Not generic, as
/// [`started`].
#[inline]
const fn before(context: &Context, direction: Direction, (word, budget): (u64, i64)) -> u64 {
    match direction {
        Direction::Read => context.before,
        Direction::Write => budget.cast_unsigned().wrapping_add(word),
    }
}

/// The access of `form` at `address`, aligned, as it is wherever the bus was asked, and inside [`Translate::OWN`],
/// which the architecture answers from the state at `state`, its instruction starting at the run's cycle `at`: a load's
/// value; or 0 for a store of `value`, with
/// [`SLOW_ENDED`] where the architecture asks for the engine at the boundary after the instruction; `None` where it is
/// a bus fault. Generic over the architecture alone, so that one instance runs both directions (`FAILED_APPROACHES.md`,
/// "llvm-cov counts the best single instantiation").
///
/// # Safety
/// `state` is the context's `state`: the state of the core being run, an `I::State`, which nothing else refers to
/// during the call.
unsafe fn own<I: Translate>(
    state: *mut u8,
    (address, form): (u32, AccessForm),
    value: u32,
    at: CycleCount,
) -> Option<u64> {
    // SAFETY: the caller's contract: [`pointers`] made the pointer from the `&mut I::State` of the architecture's
    // value, which the run holds; while the code runs nothing makes a reference to that value, and `entered` gives the
    // helpers no reference to the state, so this is the one reference to it during the call.
    let state = unsafe { &mut *state.cast::<I::State>() };
    Transfer::new(address, form.width()).and_then(|transfer| match form.direction() {
        Direction::Read => I::read_own(state, transfer, at).map(u64::from),
        Direction::Write => {
            let asks = I::write_own(state, transfer, value, at);
            // #[gamma::skip(literal.int_increment, reason = "bit 0 of a store's answer, which the generated code doesn't read")]
            asks.map(|asks| if asks { SLOW_ENDED } else { 0 })
        }
    })
}

/// The end of [`write()`] where a target accepted the store inside its translated range: a change of the code, and the
/// exit patched ([`patch_exit`]). Out of the store's path, with the helper's arguments, so that [`write()`] reaches it
/// by a tail call and keeps no frame; the bus's write is made, so it redoes nothing.
///
/// # Safety
/// As [`entered`]'s.
#[cold]
#[inline(never)]
unsafe extern "C" fn wiped<C: Chip>(entry: *mut Context, _: u32, _: u64, _: u32, _: i64) -> u64 {
    // SAFETY: the caller's contract, which is `entered`'s.
    let (context, space) = unsafe { entered::<C>(entry) };
    space.code.changed();
    patch_exit(context);
    // Opaque, so that the compiler doesn't fold the constant into `write`, which keeps the call a tail call there.
    core::hint::black_box(0)
}

/// The end of [`write()`] where a target accepted the store inside its translated range and the store ended the core's
/// run: a change of the code, and no patch, since the instruction leaves by the end ([`SLOW_ENDED`]), after which the
/// next run's key check flushes the code. As [`wiped`], with the helper's arguments.
///
/// # Safety
/// As [`entered`]'s.
#[cold]
#[inline(never)]
unsafe extern "C" fn wiped_ended<C: Chip>(
    entry: *mut Context,
    _: u32,
    _: u64,
    _: u32,
    _: i64,
) -> u64 {
    // SAFETY: the caller's contract, which is `entered`'s.
    let (_, space) = unsafe { entered::<C>(entry) };
    space.code.changed();
    // #[gamma::skip(expr.increment, reason = "bit 0 of the answer, which the generated code doesn't read")]
    core::hint::black_box(SLOW_ENDED)
}

/// The store of [`write()`] off its path, split or refused, from the start, through the core's write: out of the aligned
/// path, with the helper's arguments, so that [`write()`] reaches it by a tail call.
///
/// # Safety
/// As [`entered`]'s.
#[cold]
#[inline(never)]
unsafe extern "C" fn write_cold<I: Translate, C: Chip, const FORM: usize>(
    entry: *mut Context,
    address: u32,
    word: u64,
    value: u32,
    budget: i64,
) -> u64 {
    // SAFETY: the caller's contract, which is `entered`'s.
    let (context, space) = unsafe { entered::<C>(entry) };
    let form = Form::<FORM>::FORM;
    match I::align(address, form.width(), form.align()).transfers() {
        Ok((transfers, then)) => {
            // On a copy of the clock, since the access's end writes the context.
            let clock = context.clock;
            let before = budget.cast_unsigned().wrapping_add(word);
            let at = AccessInstant::new(&clock, cycle(context, before));
            split_write::<C>(context, space, &transfers, (then, address, value), at)
        }
        Err(kind) => faulted::<FORM>(context, kind, address),
    }
}

/// Patches `jmp exit` over the end of the instruction whose exit of a change of code, `exit`, the context names: the
/// access's own, or, after a load that wrote none, an earlier access's (`patched-exit`). The end is the target of the
/// `jmp` just before the exit, which the block writes there and never runs. The instruction completes its other
/// transfers, reaches the jump, and leaves; the flush after the exit drops the block. Then it serializes, since the code
/// is written at another address than it runs at (Intel SDM 325462-093, vol. 3A §11.3).
///
/// Where the context names no exit, 0, no code follows the instruction, or the access is a load that wrote none and no
/// exit was written since the last flush: the instruction may end in a branch, which the indirect table could lead into
/// a block the access changed. The table is emptied instead, so that the branch misses and returns to the engine, whose
/// key check flushes the blocks: the change takes effect at the next instruction; after a load that wrote no exit, at
/// the code's next return to the engine.
fn patch_exit(context: &mut Context) {
    let exit = context.exit;
    if exit == 0 {
        context.empty_table(context.code_run + stubs::MISS);
        return;
    }
    let at = |addr: usize| {
        context
            .code_write
            .wrapping_add(addr.wrapping_sub(context.code_run))
    };
    // invariant-not-enforced: patched-exit (specs/architecture/access-site.md): `exit` is the address of an exit of a
    // block that the arena holds: only the arena's code writes the word, with an exit of its own block; the arena only
    // appends until `Engine::flush`, its one reset, which sets the word to 0; and no flush runs while the code does.
    // The 5 bytes before it are its `jmp rel32` to the end of its instruction, which nothing writes again, and the 5
    // bytes there are free to overwrite once the code changed: the fresh key flushes them before the engine enters any
    // block, and no jump of the running code lands inside them (`no-jump-into-a-patch`).
    // SAFETY: the write map holds the arena's bytes at the offsets of the run map, initialized, and maps them while the
    // engine lives; the code runs on this thread, inside the access's call, and reaches the 5 bytes only after the
    // return, at their start; no reference to the arena's bytes is alive during the run, whose entry holds the memory
    // by `&mut`, so the slice of the 5 bytes is the only one, and it ends with `put`.
    let (end, jump) = unsafe {
        let back = at(exit - 4).cast::<i32>().read_unaligned();
        let end = exit.wrapping_add_signed(back as isize);
        (end, core::slice::from_raw_parts_mut(at(end), arena::JUMP))
    };
    put(jump, end, arena::jump(end, exit).into_iter());
    serialize();
}

/// The host address of a helper, its provenance exposed: the generated code calls it with the context it is entered
/// with.
fn address(helper: unsafe extern "C" fn(*mut Context, u32, u64, u32, i64) -> u64) -> usize {
    (helper as *const ()).expose_provenance()
}

/// What the engine's code reaches of a chip type: the helpers, whether a load may change translated code, whether the
/// code reads its limits from the context, since the chip lists an interceptor, the map, the routines of its small ranges,
/// and the refresh of the map's words for the bus the core runs on.
#[derive(Debug)]
pub(crate) struct Chipset {
    pub(crate) access: AccessTable,
    pub(crate) reads_change: bool,
    pub(crate) ends_runs: bool,
    pub(crate) intercepts: bool,
    pub(crate) map: Map,
    pub(crate) routines: Option<Routines>,
    refresh: unsafe fn(*mut Context, &mut Map),
}

impl Chipset {
    /// Writes the map's words for the bus of the context of `stack`, its `space` written: each memory's host
    /// address; the bus's page table; and the routines' table's entries that changed into `memory`, at `table`.
    pub(crate) fn refresh(
        &mut self,
        stack: &mut CodeStack,
        (memory, table): (&mut CodeMemory, usize),
    ) {
        // SAFETY: the engine calls it in `execute` after writing the context's `space`, the bus of a `Tracked<Bus<C>>`
        // of this chipset's `C` (invariant `space-is-the-bus`), which the run borrows mutably, and before it enters the
        // code; nothing else refers to the context, the bus, or its tracking.
        unsafe { (self.refresh)(stack.base(), &mut self.map) };
        self.map
            .write_table(|at, bytes| memory.write(table + at, bytes.into_iter()));
    }
}

/// The error of routines that don't assemble, `error` the assembler's.
#[expect(
    clippy::needless_pass_by_value,
    reason = "the function `map_err` takes, which hands the error by value"
)]
fn unassembled(error: dynasmrt::DynasmError) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("the map's routines: {error}"),
    )
}

/// The chipset of the architecture `I` and the chip type `C`; its map empty where `map` is false, the fast path off.
///
/// # Errors
/// [`io::ErrorKind::InvalidData`] where the routines don't assemble: a short jump out of its range.
pub(crate) fn chipset<I: Translate, C: Chip>(map: bool) -> io::Result<Chipset> {
    let map = if map { Map::of::<C>() } else { Map::default() };
    routine::write(&map.small, Bus::<C>::INTERCEPTS)
        .map_err(unassembled)
        .map(|routines| Chipset {
            access: helpers::<I, C>(),
            reads_change: Bus::<C>::READS_CHANGE,
            // #[gamma::skip(logical.or_remove_left, reason = "the one architecture has registers of its own, so the other operand is true")]
            ends_runs: Bus::<C>::ENDS_RUNS || !I::OWN.is_empty(),
            intercepts: Bus::<C>::INTERCEPTS,
            map,
            routines,
            refresh: refresh::<C>,
        })
}

/// [`Map::refresh`] for the bus of the context `entry`, a `Bus<C>`: its region's address; and its page table.
///
/// # Safety
/// As [`entered`]'s.
unsafe fn refresh<C: Chip>(entry: *mut Context, map: &mut Map) {
    // SAFETY: the caller's contract, which is `entered`'s.
    let (context, space) = unsafe { entered::<C>(entry) };
    let region = space.bus.region_mut().as_mut_ptr().expose_provenance() as u64;
    map.refresh(context, region);
    // invariant-not-enforced: table-is-the-bus-s (specs/architecture/access-site.md): the engine calls it at an entry with
    // another bus or code key than the last.
    context.routes = space.bus.routes();
}

/// The host addresses of [`read`] and [`write()`] for the architecture `I` and the chip type `C`, one per form, in the
/// order of [`AccessForm::ALL`].
fn helpers<I: Translate, C: Chip>() -> AccessTable {
    AccessTable::new([
        address(read::<I, C, 0>),
        address(write::<I, C, 1>),
        address(read::<I, C, 2>),
        address(read::<I, C, 3>),
        address(write::<I, C, 4>),
        address(write::<I, C, 5>),
        address(read::<I, C, 6>),
        address(read::<I, C, 7>),
        address(write::<I, C, 8>),
        address(write::<I, C, 9>),
    ])
}

#[cfg(test)]
mod tests {
    use sim::Budget;
    use sim::memory::{
        Access, CallbackRange, MemoryView, Model, Shape, Target, TargetId, View, Width,
    };
    use sim::time::{Clock, Cycles1, Freq, Instant, SimDuration};
    use sim_arch_armv8m::{Armv8m, Armv8mConfig, Fpu, PriorityBits};
    use sim_model_bench::memory::Flash;

    use super::*;
    use crate::{Core, TrackedBus, Translator};

    /// The bytes of a memory of the tests.
    const SIZE: usize = 1 << 16;

    #[test]
    fn a_write_shows_at_the_address_the_code_runs_at_and_sets_the_flag() {
        let mut memory = CodeMemory::new(SIZE).expect("a code memory of SIZE bytes maps");
        assert_eq!((memory.code(4), memory.written()), (&[0; 4][..], false));
        memory.write(1, [0xAA, 0xBB].into_iter());
        assert_eq!(memory.code(4), [0, 0xAA, 0xBB, 0]);
        assert_eq!(memory.code(4).as_ptr(), memory.base());
        assert!(memory.written());
    }

    #[test]
    fn a_write_and_a_code_up_to_the_end_are_allowed() {
        let mut memory = CodeMemory::new(SIZE).expect("a code memory of SIZE bytes maps");
        memory.write(SIZE - 2, [0xAA, 0xBB].into_iter());
        assert_eq!(memory.code(SIZE).len(), SIZE);
        assert_eq!(memory.code(SIZE)[SIZE - 2..], [0xAA, 0xBB]);
    }

    /// Whether `access` of a memory of `SIZE` bytes panics.
    fn refused(access: impl FnOnce(&mut CodeMemory)) -> bool {
        let mut memory = CodeMemory::new(SIZE).expect("a code memory of SIZE bytes maps");
        let access = core::panic::AssertUnwindSafe(|| access(&mut memory));
        std::panic::catch_unwind(access).is_err()
    }

    #[test]
    fn a_memory_file_the_host_refuses_is_an_error() {
        // memfd_create(2): EINVAL for a name longer than 249 bytes.
        let name = std::ffi::CString::new([b'a'; 250]).expect("a name without a nul byte");
        let error = memfd(&name).expect_err("memfd_create refuses a name of 250 bytes");
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn an_error_names_the_file_or_the_mapping_it_is_about() {
        // A length past the largest file offset has no memory file; /dev/null can't be mapped (mmap(2): ENODEV).
        let null = File::open("/dev/null").expect("/dev/null opens");
        for (error, name) in [
            (
                CodeMemory::new(usize::MAX).expect_err("no memory file of usize::MAX bytes"),
                "memory file",
            ),
            (
                map_run(&null, SIZE).expect_err("/dev/null has no executable mapping"),
                "executable mapping",
            ),
            (
                map_write(&null, SIZE).expect_err("/dev/null has no writable mapping"),
                "writable mapping",
            ),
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

    /// Without valgrind the client request is the magic no-op: it gives back its default and leaves the code it names
    /// as it was (valgrind.h, `VALGRIND_DO_CLIENT_REQUEST_EXPR`). Under valgrind (`./x memcheck`), valgrind takes the
    /// request and writes `rdx`, so the result isn't the default. Valgrind's own `RUNNING_ON_VALGRIND` (request
    /// 0x1001, valgrind.h) tells the two apart: 0 natively, the depth of valgrinds under one.
    #[test]
    fn the_client_request_changes_nothing_natively_and_reaches_valgrind_under_it() {
        let mut memory = CodeMemory::new(SIZE).expect("a code memory of SIZE bytes maps");
        memory.write(0, [0xC3, 0x90].into_iter());
        let request = [DISCARD_TRANSLATIONS, memory.base().addr(), 2, 0, 0, 0];
        let valgrind = client_request(0, &[0x1001, 0, 0, 0, 0, 0]) != 0;
        assert_eq!(
            client_request(0xD15C_A4D0, &request) == 0xD15C_A4D0,
            !valgrind
        );
        assert_eq!(memory.code(2), [0xC3, 0x90]);
    }

    /// Valgrind recognizes a client request by its bytes alone: the preamble `rol rdi` by 3, 13, 61, and 51, then
    /// `xchg rbx, rbx` (valgrind.h of valgrind 3.22, amd64). The compiled request holds them, in this order.
    #[test]
    fn the_client_request_is_valgrind_s_byte_sequence() {
        const SEQUENCE: [u8; 19] = [
            0x48, 0xC1, 0xC7, 0x03, 0x48, 0xC1, 0xC7, 0x0D, 0x48, 0xC1, 0xC7, 0x3D, 0x48, 0xC1,
            0xC7, 0x33, 0x48, 0x87, 0xDB,
        ];
        let function = client_request as fn(usize, &[usize; 6]) -> usize;
        // SAFETY: the function's code lies in the test binary's text, mapped readable for the process's life; the
        // 256 bytes from its start lie inside the text, which is far longer.
        let code = unsafe { core::slice::from_raw_parts(function as *const u8, 256) };
        assert!(code.windows(SEQUENCE.len()).any(|w| w == SEQUENCE));
    }

    #[test]
    fn a_code_longer_than_the_memory_is_refused() {
        assert!(refused(|m| drop(m.code(SIZE + 1).to_vec())));
        assert!(refused(|m| drop(m.code(usize::MAX).to_vec())));
    }

    /// The instant of an access: the edge of `end` less the budget, less the word, 107 - (40 + 10) = 57 cycles at
    /// 160 MHz; past the instants' range, the last instant, and at the last edge, that edge; a negative budget, as in a
    /// run that ends inside a block, gives back its cycles.
    #[test]
    fn an_access_is_at_the_edge_of_its_cycle_and_past_the_range_at_the_last_instant() {
        let mut stack = CodeStack::new(0).expect("a code stack maps");
        let context = stack.context_mut();
        context.clock = CoreClock::new(Clock::new(
            Freq::from_hz(160_000_000).expect("160 MHz is a frequency"),
            Instant::from_ps(0),
        ));
        context.end = CycleCount::new(107);
        assert_eq!(instant(context, 40, 10), Instant::from_ps(57 * 6_250));
        context.end = CycleCount::new(u64::MAX / 6_250 + 1);
        assert_eq!(instant(context, 0, 0), Instant::MAX);
        assert_eq!(
            instant(context, 1, 0),
            Instant::from_ps(u64::MAX / 6_250 * 6_250)
        );
        context.end = CycleCount::new(1);
        assert_eq!(instant(context, -2, 3), Instant::from_ps(0));
    }

    /// Routines that don't assemble, a short jump out of its range, are an error of invalid data that names them.
    #[test]
    fn routines_that_don_t_assemble_are_an_error_that_names_them() {
        let error = unassembled(dynasmrt::DynasmError::ImpossibleRelocation(
            dynasmrt::TargetKind::Dynamic(sim::Assembler::new(0).new_dynamic_label()),
        ));
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(
            error.to_string().starts_with("the map's routines: "),
            "{error}"
        );
    }

    /// An offset that isn't its field's, as an 8-bit one of a field past byte 127, is another address.
    #[test]
    fn the_offsets_are_the_fields() {
        assert_eq!(usize::try_from(BUDGET), Ok(offset_of!(Context, budget)));
        for field in [offset_of!(Context, pc), offset_of!(Context, table)] {
            assert_eq!(usize::try_from(offset(field)), Ok(field));
        }
    }

    /// The indirect table lies at offset 208, a multiple of 16, the size of its entries, so that each entry lies in one
    /// 16-byte line (specs/planned/memory-access/site-layout.md at 53b89502d, "What changes"); the context holds 66 096
    /// bytes (specs/planned/dma/interceptors-engine.md at `70e57ea9b`, "Tests that decide 'done'").
    #[test]
    fn the_table_lies_at_offset_208_a_multiple_of_its_entries() {
        let table = offset_of!(Context, table);
        assert_eq!((table, table % 16), (208, 0));
        assert_eq!(size_of::<Context>(), 66_096);
    }

    /// The chip of the MXCSR test: the code's flash.
    struct CodeOnly;

    impl Chip for CodeOnly {
        type State = Flash<0x100>;
        const TARGETS: &'static [Target<Flash<0x100>>] = &[Target {
            base: 0,
            shape: Shape::of::<Flash<0x100>>(),
            read: sim::memory::read,
            write: sim::memory::write,
        }];
    }

    /// Three sums on the native paths, IXC set, which MXCSR's control bits would change: S8, a subnormal difference,
    /// which FTZ flushes; S9, of a subnormal operand, which DAZ does; and S10, inexact and rounded up, which another
    /// rounding changes and an unmasked exception traps.
    fn sums() -> [u32; 3] {
        let config = Armv8mConfig {
            priority_bits: PriorityBits::Four,
            dsp: true,
        };
        let mut arch = Armv8m::new(config, |_| Cycles1::ONE)
            .expect("a valid configuration")
            .with_fpu(Fpu::FPV5_SINGLE);
        let mut bus = Bus::<CodeOnly>::new(Flash);
        // VSUB s8, s0, s1; VADD s9, s2, s1; VADD s10, s3, s4; B to itself.
        let program: [u16; 7] = [0xEE30, 0x4A60, 0xEE71, 0x4A20, 0xEE31, 0x5A82, 0xE7FE];
        let program = program.map(u16::to_le_bytes);
        let flash = bus.view_mut(0).expect("the flash has a view");
        flash[..14].copy_from_slice(program.as_flattened());
        let state = arch.state_mut();
        (state.t, state.control) = (1, 1 << 2);
        state.fp.set_cpacr(0xF << 20);
        state.fp.set_fpscr(1 << 4);
        let mut registers = [0; 32];
        registers[..5].copy_from_slice(&[0x0080_0001, 0x0080_0000, 1, 0x3F80_0000, 0x33C0_0000]);
        state.fp.set_s(registers);
        let mut core = Core::new(arch);
        let mut bus = TrackedBus::new(bus);
        let budget = Budget {
            clock: CoreClock::PICOSECONDS,
            first: CycleAt::ZERO,
            cycles: CycleCount::new(3),
        };
        let mut translator = Translator::new().expect("the translator builds");
        translator.run(&mut core, &mut bus, budget);
        let left = core.arch.state().fp.s();
        [left[8], left[9], left[10]]
    }

    /// [`sums`] into `to`: a function that the assembly of [`with_mxcsr`] calls.
    extern "C" fn sums_into(to: &mut [u32; 3]) {
        *to = sums();
    }

    /// MXCSR's default, as [`stubs`] loads it.
    const DEFAULT: u32 = 0x1F80;

    /// [`sums`] as a host program calls it whose MXCSR is `word`, with the word that the CPU held before the call and
    /// the one after it.
    fn with_mxcsr(word: u32) -> ([u32; 3], [u32; 2]) {
        let mut sums = [0; 3];
        let mut words = [word, 0, 0, DEFAULT];
        // SAFETY: the block leaves MXCSR at the default, which Rust assumes. The function it calls gets the reference
        // that its signature names, on the stack that the block finds aligned; the call's registers are clobbered, and
        // r12, which it keeps, points to the four words. Rust computes with no float in it, so MXCSR reaches the
        // generated code alone.
        unsafe {
            let () = asm!(
                "ldmxcsr [r12]",
                "stmxcsr [r12 + 4]",
                "call {called}",
                "stmxcsr [r12 + 8]",
                "ldmxcsr [r12 + 12]",
                called = sym sums_into,
                in("rdi") &raw mut sums,
                in("r12") words.as_mut_ptr(),
                clobber_abi("C"),
            );
        }
        (sums, [words[1], words[2]])
    }

    /// A run gives the default's results whatever MXCSR its thread has, and leaves the word as it was: FTZ, DAZ, the
    /// other roundings, inexact and every exception unmasked, and all of them with sticky flags. With the default's
    /// control bits the run may add sticky flags. Valgrind models the rounding alone (`./x memcheck`): it holds the
    /// default for a word that differs in another bit, and the test compares with the word held.
    #[test]
    fn a_run_computes_with_the_default_mxcsr_and_leaves_the_host_s() {
        let native = client_request(0, &[0x1001, 0, 0, 0, 0, 0]) == 0;
        for word in [
            DEFAULT, 0x1FBF, 0x9F80, 0x1FC0, 0x3F80, 0x5F80, 0x7F80, 0x0F80, 0x0000, 0xFFC0, 0xFFFF,
        ] {
            let (sums, [held, left]) = with_mxcsr(word);
            assert_eq!(sums, [1, 0x0080_0001, 0x3F80_0001], "MXCSR {word:#x}");
            assert!(!native || held == word, "MXCSR {word:#x}: {held:#x} held");
            let sticky = if held & !0x3F == DEFAULT { 0x3F } else { 0 };
            assert_eq!(left & !sticky, held & !sticky, "MXCSR {word:#x}");
        }
    }

    /// The code stack's mapping and its guard's protection each name themselves in an error: a mapping larger than
    /// the address space; a protection mprotect(2) refuses, a bit x86-64 doesn't know (EINVAL).
    #[test]
    fn an_error_of_the_code_stack_names_its_mapping_or_its_guard() {
        let map = map_stack(GUARD).expect("a code stack with its guard maps");
        for (error, name) in [
            (
                map_stack(usize::MAX).expect_err("no code stack of usize::MAX bytes"),
                "mapping",
            ),
            (
                protect(&map, 0x10).expect_err("mprotect refuses the protection 0x10"),
                "guard",
            ),
        ] {
            let start = format!("the code stack's {name}: ");
            assert!(error.to_string().starts_with(&start), "{error}");
        }
    }

    /// 8 bytes, code in the first word: a write of the last arms the wake-up of its model a picosecond later, which
    /// stores into the code, and a read of it is refused.
    #[derive(Clone, Debug, PartialEq)]
    struct Rewritten;

    impl MemoryView for Rewritten {
        const SIZE: u32 = 8;
        const BACKED: u32 = 8;
        const RANGES: &'static [CallbackRange] = &[CallbackRange {
            start: 4,
            end: 8,
            read: true,
            write: true,
        }];

        fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
            Err(BusFault::new())
        }

        fn write(
            &mut self,
            view: &mut View<'_>,
            _: usize,
            access: Access,
            _: u32,
        ) -> Result<(), BusFault> {
            view.wake_at(Some(access.instant() + SimDuration::from_ps(1)));
            Ok(())
        }
    }

    /// A chip of [`Rewritten`] at 0 with its model, so that an access that faults tests the bus's record.
    struct RewrittenChip;

    impl Chip for RewrittenChip {
        type State = Rewritten;
        const TARGETS: &'static [Target<Rewritten>] = &[Target {
            base: 0,
            shape: Shape::of::<Rewritten>(),
            read: sim::memory::read,
            write: sim::memory::write,
        }];
        const MODELS: &'static [Model<Rewritten>] = &[Model::at(&[0], |_, view, _| {
            let _ = view.store(0, Width::W32, 1);
        })];
    }

    /// Where an access changed code, a context without an exit shows the patch as an empty table (`patched-exit`): a
    /// split access empties it where it completed, not where a transfer or the core refused it.
    #[test]
    fn a_split_access_that_changed_code_patches_only_where_it_completed() {
        let mut stack = CodeStack::new(0).expect("a code stack maps");
        let context = stack.context_mut();
        let refused = fault(Direction::Read, FaultKind::Bus, 4);
        for (done, then, patched) in [
            (Ok(7), None, true),
            (Ok(7), Some(FaultKind::Unaligned), false),
            (Err(refused), None, false),
            (Err(refused), Some(FaultKind::Unaligned), false),
        ] {
            context.table[1] = Entry::new(4, 8);
            let answer = ended(context, done, (Direction::Read, then, 4), code::CHANGED);
            assert_eq!(answer, if patched { 7 } else { SLOW_FAULT });
            assert_eq!(context.table[1].pc == 0, patched, "{done:?}, {then:?}");
        }
    }

    /// A refused load of one transfer, whose model's wake-up, due before it, stored into translated code, changes the code
    /// and patches no exit (`patched-exit`): the table of a context without one keeps its entries.
    #[test]
    fn a_refused_access_that_changed_code_patches_no_exit() {
        let mut stack = CodeStack::new(0).expect("a code stack maps");
        let context = stack.context_mut();
        context.table[1] = Entry::new(4, 8);
        let (mut code, mut bus) = (Code::new(), Bus::<RewrittenChip>::new(Rewritten));
        let id = TargetId::holding::<RewrittenChip>(0).expect("the window holds address 0");
        code.widen(id, 0, Width::W32);
        let word = Transfer::new(4, Width::W32).expect("address 4 is aligned");
        bus.write(word, 1, || Instant::from_ps(0))
            .expect("the callback accepts the store");
        assert!(bus.read(word, || Instant::from_ps(2)).is_err());
        let key = code.key();
        reacted(
            context,
            Space {
                code: &mut code,
                bus: &mut bus,
            },
        );
        assert_ne!(code.key(), key);
        assert_eq!(context.table[1].pc, 4);
    }
}
