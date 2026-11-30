//! The arena: one fixed piece of executable memory ([`CodeMemory`]), filled from its start; no address is ever
//! writable and executable at once (W^X): the memory is mapped twice, and a write goes through the other map. The
//! stubs stay at its start; a flush forgets the blocks after them.

use std::io;

use crate::native::CodeMemory;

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
    memory: CodeMemory,
    size: usize,
    used: usize,
    /// The end of the code last placed, before its alignment.
    end: usize,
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
        CodeMemory::new(size).map(|memory| Self {
            memory,
            size,
            used: 0,
            end: 0,
            fixed: 0,
        })
    }

    /// The host address of the arena's first byte.
    pub(crate) fn base(&self) -> usize {
        self.memory.base().addr()
    }

    /// The host address of the byte at `offset`, with the mapping's provenance.
    pub(crate) fn at(&self, offset: usize) -> *const u8 {
        self.memory.base().wrapping_add(offset)
    }

    /// The bytes from the arena's start to the end of the code last placed.
    pub(crate) fn code(&self) -> &[u8] {
        self.memory.code(self.end)
    }

    /// The memory of the code, which a run enters.
    pub(crate) const fn memory(&mut self) -> &mut CodeMemory {
        &mut self.memory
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
        self.memory.write(at, code);
        self.end = at + len;
        self.used = self.end.next_multiple_of(ALIGN);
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
        self.memory.write(at, rel.to_le_bytes().into_iter());
    }

    /// Whether code was written, or a run started, since the last entry.
    #[cfg(test)]
    pub(crate) const fn written(&self) -> bool {
        self.memory.written()
    }

    /// Keeps what the arena holds across flushes: the stubs.
    pub(crate) const fn fix(&mut self) {
        self.fixed = self.used;
    }

    /// Forgets the code after the fixed part.
    pub(crate) const fn reset(&mut self) {
        self.used = self.fixed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_sets_the_written_flag() {
        let mut arena = Arena::new(MIN).unwrap();
        assert!(!arena.written());
        arena.place([0xC3].into_iter());
        assert!(arena.written());
    }

    #[test]
    fn a_patch_sets_the_written_flag() {
        let mut arena = Arena::new(MIN).unwrap();
        let base = arena.base();
        arena.patch(base, base + 4);
        assert!(arena.written());
    }

    #[test]
    fn the_code_ends_at_the_last_byte_placed_before_its_alignment() {
        let mut arena = Arena::new(MIN).unwrap();
        arena.place([1, 2, 3].into_iter());
        assert_eq!(arena.code(), [1, 2, 3]);
        assert_eq!(arena.place([4, 5].into_iter()), ALIGN);
        assert_eq!(arena.code().len(), ALIGN + 2);
        assert_eq!(arena.code()[ALIGN..], [4, 5]);
        assert_eq!(arena.next(), arena.base() + 2 * ALIGN);
    }
}
