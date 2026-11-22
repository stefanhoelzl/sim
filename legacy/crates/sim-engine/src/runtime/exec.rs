//! Executable memory for `cranelift-jit` that packs translated blocks densely (jit-memory.md "Machine bits").
//!
//! `cranelift-jit`'s own providers start a fresh host page at every `finalize_definitions`, and the JIT
//! finalizes each block on its own, so every block cost a 4 KiB page. [`CodeMemory`] instead continues in
//! the page of the previous block: an allocation makes its pages writable again (W^X: never writable and
//! executable at once) and `finalize` makes them executable. Making a page with finalized code writable is
//! sound because code is only installed through `CodeModule::install(&mut self)`, while generated code only
//! runs inside `Runtime::enter(&mut self)`: both need the runtime exclusively, so no generated code executes
//! (on any thread) while one of its pages is writable.

use std::ffi::c_void;
use std::io;

use cranelift_jit::{BranchProtection, JITMemoryKind, JITMemoryProvider};
use cranelift_module::{ModuleError, ModuleResult};
use region::{Allocation, Protection};

/// Size of the host mappings code is carved from (only touched pages use physical memory).
const CHUNK: usize = 256 << 10;

/// Bump allocator over host mappings for generated code; freed all at once.
pub(super) struct CodeMemory {
    chunks: Vec<Allocation>,
    /// Next free byte of the last chunk (host address).
    next: usize,
    /// End of the last chunk (host address).
    end: usize,
    /// `(host address, length)` of the allocations since the last `finalize`.
    pending: Vec<(usize, usize)>,
    /// Changes page protections (`region::protect`; tests inject failures).
    protect: Protect,
}

/// Signature of `region::protect` for bytes.
pub(super) type Protect = unsafe fn(*const u8, usize, Protection) -> region::Result<()>;

// SAFETY: the mappings are owned exclusively by this value (like a `Vec`'s buffer); the raw pointers inside
// `Allocation` are never shared, so moving the value to another thread moves the sole owner.
unsafe impl Send for CodeMemory {}

impl CodeMemory {
    pub(super) fn new() -> Self {
        Self::with_protect(region::protect::<u8>)
    }

    /// Memory whose protection changes go through `protect`.
    pub(super) const fn with_protect(protect: Protect) -> Self {
        Self {
            chunks: Vec::new(),
            next: 0,
            end: 0,
            pending: Vec::new(),
            protect,
        }
    }

    /// Host address for `size` bytes at `align` in the last chunk, if they fit.
    const fn fit(&self, size: usize, align: usize) -> Option<usize> {
        let start = self.next.next_multiple_of(align);
        if start + size <= self.end {
            Some(start)
        } else {
            None
        }
    }

    /// Starts a new chunk with room for `size` bytes at `align`; returns their address.
    fn new_chunk(&mut self, size: usize, align: usize) -> io::Result<usize> {
        let chunk = region::alloc(CHUNK.max(size + align), Protection::READ_WRITE)
            .map_err(io::Error::other)?;
        let base = chunk.as_ptr::<u8>() as usize;
        self.end = base + chunk.len();
        self.chunks.push(chunk);
        Ok(base.next_multiple_of(align))
    }
}

impl JITMemoryProvider for CodeMemory {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "Cranelift alignments are small powers of two"
    )]
    /// # Errors
    /// No host memory, or the pages cannot be made writable (e.g. the mapping-count limit); the caller
    /// (`CodeModule::install`) then discards all code.
    fn allocate(&mut self, size: usize, align: u64, kind: JITMemoryKind) -> io::Result<*mut u8> {
        // Generated blocks are self-contained functions: no data objects, GOT or PLT.
        let JITMemoryKind::Executable = kind else {
            return Err(io::ErrorKind::Unsupported.into());
        };
        let (size, align) = (size.max(1), align as usize);
        let start = match self.fit(size, align) {
            Some(start) => start,
            None => self.new_chunk(size, align)?,
        };
        // SAFETY: `start .. start + size` lies in a live chunk; the pages may hold finalized code of earlier
        // blocks, which cannot run while they are writable (see the module documentation).
        unsafe { (self.protect)(start as *const u8, size, Protection::READ_WRITE) }
            .map_err(io::Error::other)?;
        self.next = start + size;
        self.pending.push((start, size));
        Ok(start as *mut u8)
    }

    unsafe fn free_memory(&mut self) {
        self.chunks.clear();
        self.pending.clear();
        (self.next, self.end) = (0, 0);
    }

    /// Makes the pending allocations executable. Branch protection (BTI) is never requested: the ISA
    /// flags leave `use_bti` off.
    ///
    /// # Errors
    /// The pages cannot be made executable (e.g. `SELinux` without `execmem`, the mapping-count limit); the caller
    /// (`CodeModule::install`) then discards all code.
    fn finalize(&mut self, _: BranchProtection) -> ModuleResult<()> {
        for (start, size) in self.pending.drain(..) {
            #[expect(
                clippy::expect_used,
                reason = "invariant-not-enforced: host-resources icache maintenance on own live mappings"
            )]
            // SAFETY: the range lies in a live chunk; `pipeline_flush_mt` follows below.
            unsafe { wasmtime_jit_icache_coherence::clear_cache(start as *const c_void, size) }
                .expect("instruction cache can be cleared");
            // SAFETY: as in `allocate`; the code written into the range is complete (relocations done).
            unsafe { (self.protect)(start as *const u8, size, Protection::READ_EXECUTE) }.map_err(
                |e| ModuleError::Allocation {
                    err: io::Error::other(e),
                },
            )?;
        }
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: host-resources a pipeline flush of this process"
        )]
        wasmtime_jit_icache_coherence::pipeline_flush_mt().expect("pipeline can be flushed");
        Ok(())
    }
}
