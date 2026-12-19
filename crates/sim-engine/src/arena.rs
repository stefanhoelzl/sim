//! The arena: one fixed piece of executable memory ([`CodeMemory`]), filled from its start; no address is ever
//! writable and executable at once (W^X): the memory is mapped twice, and a write goes through the other map. The
//! stubs stay at its start; a flush forgets the blocks after them.
//!
//! # The patch sites
//! A direct exit not yet chained, and a raise of an exception's, is a patch site, the 5-byte NOP `0F 1F 44 00 00`
//! (Intel SDM 325462-093, vol. 2B, NOP, "Recommended Multi-Byte Sequence of NOP Instruction"), then a jump to its
//! cold code ([`sim::BlockOut::exit_direct`]). The cold code leaves the address past the NOP in the context and
//! returns with [`sim::ExitReason::Unchained`]; the engine writes `jmp rel32` to the target's block over the NOP
//! ([`Arena::patch`], [`jump`]), and the jump after the site never runs again. A partial exit's cold code starts with
//! the same NOP, where the block's check leads, which the engine overwrites with a jump to the block's stepping
//! version.
//!
//! ```text
//!  unchained:  give_back ; nop5      ; after: jmp cold   cold: pc, `after` into the context; Unchained
//!  chained:    give_back ; jmp block ; after: jmp cold   (the jump after `after` never runs)
//! ```
//!
//! The site holds no branch until the chain: a branch whose target the chain rewrote kept the host's prediction of the
//! cold code at that address, which the decoder corrected on every pass, in some runs for a whole benchmark's window
//! (`specs/planned/memory-access/nop-exit.md` at `53b89502d`, the spike). The engine patches from Rust, after the run
//! has left the generated code, and a run's entry holds the memory by `&mut`, so no code runs while it writes and the
//! 5-byte write needs no atomicity; the write marks the memory written, and the next entry runs `CPUID` before the
//! changed code ([`crate::native::enter`]).
//!
//! # Invariants not enforced by types
//! - **`nop-exit`** (`sim` exec/block.rs, `BlockOut::exit_direct` and the partial exit's cold code; [`Arena::patch`];
//!   `Engine::patch_to`): the 5 bytes before an unchained or a partial exit's `after` are the NOP until the engine
//!   writes `E9` and the rel32 over all 5; after that only a flush, which drops the block, changes them. An access that
//!   changed translated code at a block's last instruction may patch over part of the NOP that follows it; that block
//!   leaves with [`sim::ExitReason::CodeChanged`] and the flush drops it, so no chain reaches the site. No type carries
//!   it: machine code. Exit: a patch 1 byte off writes into the instruction before the site, or a rel32 after a NOP's
//!   opcode runs torn code. Tests: `sim`'s `an_unchained_exit_is_a_nop_then_a_jump_to_its_cold_code` and
//!   `a_partial_exit_starts_with_a_nop_which_the_check_s_jump_leads_to`;
//!   `a_patch_writes_a_jump_over_the_site_to_its_target`; the engine's
//!   `the_stubs_and_a_patch_set_the_written_flag_and_an_entry_clears_it` and
//!   `a_patch_to_the_version_writes_over_the_partial_exit_s_nop_and_keeps_the_check`.

use std::io;

use crate::native::CodeMemory;

/// The alignment of each placed piece of code, a 64-byte line of the host's caches: a block's hot code touches the fewest
/// lines from a line's start, and where a block starts doesn't depend on the lengths of the blocks placed before it
/// (specs/planned/lean-code/spikes/placement.md at 983c36404). Each block starts at its own multiple of it, so an arena of `bytes`
/// holds at most `bytes / ALIGN` blocks: the translation cache and the boundary store reserve room for that many, so a
/// block's entry never grows them.
pub(crate) const ALIGN: usize = 64;

/// The bytes of a jump with a 32-bit displacement, and of an unchained exit's patch site.
pub(crate) const JUMP: usize = 5;

/// The fewest bytes of an arena, 512 KiB: past the stubs and the routines it holds any block of the cap with its
/// stepping version on a chip with one read-write memory. The largest there, 48 stores of 14 registers, takes 322 752
/// bytes with its version and the stubs, which a test holds under three quarters of the smallest arena: a quarter,
/// 128 KiB, stays for a chip's routines, of which the U585's take about 62 KB. A chip with more memories writes more,
/// 429 888 bytes with 4 and 596 544 with 8, which this arena doesn't hold; a translator's own has 64 MiB.
const MIN: usize = 512 << 10;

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
                "an arena holds at least 512 KiB and less than 2 GiB",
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

    /// Writes a jump to the host address `target` over the patch site at the host address `site`, an unchained or a
    /// partial exit's 5-byte NOP.
    pub(crate) fn patch(&mut self, site: usize, target: usize) {
        // invariant-not-enforced: nop-exit (crates/sim-engine/src/arena.rs): `site` is the start of an unchained or a
        // partial exit's patch site, the 5 bytes of its NOP, which the jump overwrites whole.
        self.memory
            .write(site - self.base(), jump(site, target).into_iter());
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
pub(crate) const fn jump(at: usize, target: usize) -> [u8; JUMP] {
    let [a, b, c, d] = displacement(at + JUMP, target);
    [0xE9, a, b, c, d]
}

/// The bytes of the rel32 of a jump that ends at `end` and leads to `target`, both in one arena.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the arena is smaller than 2 GiB: the displacement's low 32 bits are its rel32"
)]
const fn displacement(end: usize, target: usize) -> [u8; 4] {
    (target.wrapping_sub(end) as u32).to_le_bytes()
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
