//! The arena: one fixed piece of executable memory ([`CodeMemory`]), filled from its start; no address is ever
//! writable and executable at once (W^X): the memory is mapped twice, and a write goes through the other map. The
//! stubs stay at its start; a flush forgets the blocks after them.

use std::io;

use crate::native::CodeMemory;

/// The alignment of each placed piece of code, a 64-byte line of the host's caches: a block's hot code touches the fewest
/// lines from a line's start, and where a block starts doesn't depend on the lengths of the blocks placed before it
/// (specs/planned/lean-code/spikes/placement.md). Each block starts at its own multiple of it, so an arena of `bytes`
/// holds at most `bytes / ALIGN` blocks: the translation cache and the boundary store reserve room for that many, so a
/// block's entry never grows them.
pub(crate) const ALIGN: usize = 64;

/// The bytes of a jump with a 32-bit displacement, and of an unchained exit's patch site.
pub(crate) const JUMP: usize = 5;

/// The fewest bytes of an arena, 256 KiB: past the stubs it holds any block of the cap (the largest, 48 stores of 14
/// registers, takes under 128 KiB, which a test checks on the smallest arena).
const MIN: usize = 256 << 10;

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
                "an arena holds at least 256 KiB and less than 2 GiB",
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

    /// The end of the code last placed, before its alignment.
    pub(crate) const fn end(&self) -> usize {
        self.end
    }

    /// Forgets the code placed last, at the offset `at`, the code before it ending at `end`.
    pub(crate) const fn take_back(&mut self, at: usize, end: usize) {
        self.used = at;
        self.end = end;
    }

    /// Writes a jump to the host address `target` over the patch site at the host address `site`, an unchained exit's
    /// 5-byte NOP.
    pub(crate) fn patch(&mut self, site: usize, target: usize) {
        // invariant-not-enforced: nop-exit (nop-exit.md): `site` is the start of an unchained exit's patch site, the
        // 5 bytes of its NOP, which the jump overwrites whole.
        self.memory
            .write(site - self.base(), jump(site, target).into_iter());
    }

    /// Writes a jump to the offset `target` over the bytes at the offset `at`; the bytes it was written over.
    pub(crate) fn divert(&mut self, at: usize, target: usize) -> [u8; JUMP] {
        let mut kept = [0; JUMP];
        kept.copy_from_slice(&self.code()[at..at + JUMP]);
        self.restore(at, jump(at, target));
        kept
    }

    /// Writes back the bytes at the offset `at` that [`Arena::divert`] wrote over.
    pub(crate) fn restore(&mut self, at: usize, bytes: [u8; JUMP]) {
        self.memory.write(at, bytes.into_iter());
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

/// The bytes of `jmp rel32` (E9) at `at` to `target`, both addresses or both offsets of one arena: the displacement is
/// from the jump's end.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the arena is smaller than 2 GiB: the displacement's low 32 bits are its rel32"
)]
pub(crate) const fn jump(at: usize, target: usize) -> [u8; JUMP] {
    let [a, b, c, d] = (target.wrapping_sub(at + JUMP) as u32).to_le_bytes();
    [0xE9, a, b, c, d]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_sets_the_written_flag() {
        let mut arena = Arena::new(MIN).expect("an arena of the least size maps");
        assert!(!arena.written());
        arena.place([0xC3].into_iter());
        assert!(arena.written());
    }

    #[test]
    fn a_patch_sets_the_written_flag() {
        let mut arena = Arena::new(MIN).expect("an arena of the least size maps");
        let base = arena.base();
        arena.patch(base, base + 4);
        assert!(arena.written());
    }

    #[test]
    fn code_taken_back_leaves_its_place_to_the_next_code() {
        let mut arena = Arena::new(MIN).expect("an arena of the least size maps");
        arena.place([1, 2, 3].into_iter());
        let end = arena.end();
        let at = arena.place([4; 100].into_iter());
        arena.take_back(at, end);
        assert_eq!(arena.code(), [1, 2, 3]);
        assert_eq!(arena.place([5].into_iter()), at);
        assert_eq!(arena.code()[at..], [5]);
    }

    #[test]
    fn a_patch_writes_a_jump_over_the_site_to_its_target() {
        let mut arena = Arena::new(MIN).expect("an arena of the least size maps");
        arena.place(0..32_u8);
        let base = arena.base();
        // jmp rel32 (E9) at the site 2 to 24 and to 0: from the site's end at 7.
        for (target, rel) in [(24, 17_i32), (0, -7)] {
            arena.patch(base + 2, base + target);
            assert_eq!(arena.code()[2], 0xE9);
            assert_eq!(arena.code()[3..7], rel.to_le_bytes());
            assert_eq!(arena.code()[..2], [0, 1]);
            assert!(arena.code()[7..].iter().copied().eq(7..32));
        }
    }

    #[test]
    fn a_diverted_jump_leads_to_its_target_and_is_written_back() {
        let mut arena = Arena::new(MIN).expect("an arena of the least size maps");
        arena.place(0..32_u8);
        // jmp rel32 (E9) at 2 to 24 and to 0: from its end at 7.
        for (target, rel) in [(24, 17_i32), (0, -7)] {
            assert_eq!(arena.divert(2, target), [2, 3, 4, 5, 6]);
            assert_eq!(arena.code()[2], 0xE9);
            assert_eq!(arena.code()[3..7], rel.to_le_bytes());
            assert_eq!((arena.code()[1], arena.code()[7]), (1, 7));
            arena.restore(2, [2, 3, 4, 5, 6]);
        }
        assert_eq!(arena.code()[..8], [0, 1, 2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn the_code_ends_at_the_last_byte_placed_before_its_alignment() {
        let mut arena = Arena::new(MIN).expect("an arena of the least size maps");
        arena.place([1, 2, 3].into_iter());
        assert_eq!(arena.code(), [1, 2, 3]);
        assert_eq!(arena.place([4, 5].into_iter()), ALIGN);
        assert_eq!(arena.code().len(), ALIGN + 2);
        assert_eq!(arena.code()[ALIGN..], [4, 5]);
        assert_eq!(arena.next(), arena.base() + 2 * ALIGN);
    }
}
