//! The arena: one fixed mapping of executable memory (dynasmrt's `ExecutableBuffer`), filled from its start; never
//! writable and executable at once: each write makes it writable, then executable again (W^X). The stubs stay at its
//! start; a flush forgets the blocks after them.

use std::io;

use dynasmrt::ExecutableBuffer;
use dynasmrt::mmap::MutableBuffer;

/// The alignment of each placed piece of code.
const ALIGN: usize = 16;

/// The fewest bytes of an arena: past the stubs it holds any block of the cap (the largest, 48 stores of 14
/// registers, takes under an eighth of it).
const MIN: usize = 1 << 20;

/// The bytes every arena is below, 2 GiB: a chained jump's rel32 reaches any address of it from any other.
const MAX: usize = 1 << 31;

/// The executable memory of a translator.
#[derive(Debug)]
pub(crate) struct Arena {
    buffer: ExecutableBuffer,
    size: usize,
    used: usize,
    fixed: usize,
}

impl Arena {
    /// An empty arena of `size` bytes, at least `MIN` and less than `MAX`.
    ///
    /// # Errors
    /// [`io::ErrorKind::InvalidInput`] for a size outside those bounds; the error of the mapping.
    pub(crate) fn new(size: usize) -> io::Result<Self> {
        if !(MIN..MAX).contains(&size) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "an arena holds at least 1 MiB and less than 2 GiB",
            ));
        }
        ExecutableBuffer::new(size).map(|buffer| Self {
            buffer,
            size,
            used: 0,
            fixed: 0,
        })
    }

    /// The host address of the arena's first byte.
    pub(crate) fn base(&self) -> usize {
        self.buffer.as_ptr().addr()
    }

    /// The host address of the byte at `offset`, with the mapping's provenance.
    pub(crate) fn at(&self, offset: usize) -> *const u8 {
        self.buffer.as_ptr().wrapping_add(offset)
    }

    /// The bytes from the arena's start to the end of the code last placed.
    pub(crate) fn code(&self) -> &[u8] {
        &self.buffer
    }

    /// The host address the next code goes to.
    pub(crate) fn next(&self) -> usize {
        self.base() + self.used
    }

    /// Whether `len` bytes of code fit after what the arena holds.
    pub(crate) const fn fits(&self, len: usize) -> bool {
        self.used + len <= self.size
    }

    /// Writes the bytes of `code` at [`Arena::next`], which [`Arena::fits`] them; their offset.
    pub(crate) fn place(&mut self, code: impl ExactSizeIterator<Item = u8>) -> usize {
        let (at, len) = (self.used, code.len());
        self.alter(|m| {
            m.set_len(at + len);
            for (byte, value) in m[at..].iter_mut().zip(code) {
                *byte = value;
            }
        });
        self.used = (at + len).next_multiple_of(ALIGN);
        at
    }

    /// Points the 32-bit displacement of the jump at host address `field` to the host address `target`.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the arena is smaller than 2 GiB: the displacement's low 32 bits are its rel32"
    )]
    pub(crate) fn patch(&mut self, field: usize, target: usize) {
        let rel = target.wrapping_sub(field + 4) as u32;
        let at = field - self.base();
        self.alter(|m| m[at..at + 4].copy_from_slice(&rel.to_le_bytes()));
    }

    /// Keeps what the arena holds across flushes: the stubs.
    pub(crate) const fn fix(&mut self) {
        self.fixed = self.used;
    }

    /// Forgets the code after the fixed part.
    pub(crate) const fn reset(&mut self) {
        self.used = self.fixed;
    }

    /// Runs `write` on the arena made writable and not executable, then makes it executable and not writable.
    fn alter(&mut self, write: impl FnOnce(&mut MutableBuffer)) {
        let buffer = core::mem::take(&mut self.buffer);
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: mprotect-succeeds (a change of the protection of the arena's own \
                      mapping, which splits no other mapping)"
        )]
        let mut writable = buffer.make_mut().expect("the arena becomes writable");
        write(&mut writable);
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: mprotect-succeeds (a change of the protection of the arena's own \
                      mapping, which splits no other mapping)"
        )]
        let executable = writable.make_exec().expect("the arena becomes executable");
        self.buffer = executable;
    }
}
