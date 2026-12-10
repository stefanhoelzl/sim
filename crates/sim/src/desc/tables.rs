//! The decode tables, computed at compile time from an ISA's instruction entries, type-erased.
//!
//! The 16-bit table has one entry per halfword. The 32-bit tables cover the first halfwords from the lowest one a
//! 32-bit pattern matches: each has a group, the set of encodings whose first halfword matches, and each group a
//! table in one pool, indexed by the bits of the second halfword its encodings fix, gathered. An entry packs the
//! instruction and the encoding; in every entry the most specific pattern wins, the one with the most fixed bits, but
//! where its SEE names the word, which goes to the next pattern that matches it.
//! Each pattern enumerates the entries it matches, so the work is the patterns' coverage. Which table decodes an
//! instruction is the ISA's [`Isa::length`](super::Isa::length).

use super::decode::{Decode, Decoded, Encoding, InstructionEntry, Pattern, Record};
use super::isa::Isa;

/// The number of halfwords: the entries of the 16-bit table.
pub const HALFWORDS: usize = 0x1_0000;

/// The most first halfwords the 32-bit tables cover, from the lowest one a 32-bit pattern matches.
pub const SPAN: usize = 0x2000;

/// The most groups of first halfwords.
pub const MAX_GROUPS: usize = 1024;

/// The most encodings of an ISA.
pub const MAX_ENCODINGS: usize = 1024;

/// The most instructions of an ISA, and the most encodings of one, that an entry packs.
const MAX_INSTRUCTIONS: usize = 0x7FF;
const MAX_PER_INSTRUCTION: usize = 32;

const SET_WORDS: usize = MAX_ENCODINGS / 64;

/// A set of encodings, by their index in the ISA's order.
type Set = [u64; SET_WORDS];

/// The slots of the groups' hash table.
const HASH_SLOTS: usize = 2 * MAX_GROUPS;

/// A group of first halfwords: the second-halfword bits its encodings fix, and its table's offset in the pool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Group {
    mask2: u16,
    offset: u32,
}

/// The entry of encoding `encoding` of instruction `instruction`: never 0.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the checks bound both below 16 bits"
)]
const fn pack(instruction: usize, encoding: usize) -> u16 {
    // compile-time: the tables' sizes.
    assert!(
        instruction < MAX_INSTRUCTIONS && encoding < MAX_PER_INSTRUCTION,
        "more instructions, or encodings of one, than a table entry packs"
    );
    ((instruction + 1) << 5 | encoding) as u16
}

/// The next subset of `free` after `s`, or `None` after `free` itself.
const fn next_subset(s: u32, free: u32) -> Option<u32> {
    if s == free {
        None
    } else {
        Some(s.wrapping_sub(free) & free)
    }
}

/// The number of fixed bits of `pattern`.
#[expect(clippy::cast_possible_truncation, reason = "at most 32 fixed bits")]
const fn fixed(pattern: Pattern) -> u8 {
    pattern.mask().count_ones() as u8
}

/// Puts `entry` of a pattern of `count` fixed bits into the slot `k` of `table`, if it is more specific.
const fn place(table: &mut [u16], counts: &mut [u8], k: usize, (entry, count): (u16, u8)) {
    if table[k] == 0 || count > counts[k] {
        table[k] = entry;
        counts[k] = count;
    }
}

/// The 16-bit table of `instructions`: per halfword, the packed instruction and encoding that match it, or 0.
///
/// # Panics
/// At compile time, where the table is built, if an ISA has more instructions or encodings than an entry packs.
#[must_use]
#[expect(
    clippy::large_stack_arrays,
    reason = "a const fn whose arrays live in const evaluation: the tables are statics"
)]
pub const fn table16<I: Isa>(instructions: &[&InstructionEntry<I>]) -> [u16; HALFWORDS] {
    let mut table = [0; HALFWORDS];
    let mut counts = [0; HALFWORDS];
    let mut i = 0;
    while i < instructions.len() {
        let encodings = instructions[i].encodings();
        let mut j = 0;
        while j < encodings.len() {
            let p = encodings[j].pattern();
            if p.bits() == 16 {
                place16(&mut table, &mut counts, p, pack(i, j));
            }
            j += 1;
        }
        i += 1;
    }
    table
}

/// Puts the 16-bit pattern `p`'s `entry` into every halfword it matches, but those of its SEE.
const fn place16(table: &mut [u16], counts: &mut [u8], p: Pattern, entry: u16) {
    let free = !p.mask() & 0xFFFF;
    let mut s = Some(0);
    while let Some(bits) = s {
        let hw = p.value() | bits;
        if !p.sees(hw) {
            place(table, counts, hw as usize, (entry, fixed(p)));
        }
        s = next_subset(bits, free);
    }
}

/// Each encoding of `instructions` in order: its instruction, its index there, and its pattern.
#[expect(
    clippy::large_stack_arrays,
    reason = "a const fn whose arrays live in const evaluation: the tables are statics"
)]
const fn flat<I: Isa>(
    instructions: &[&InstructionEntry<I>],
) -> ([(u16, Pattern); MAX_ENCODINGS], usize) {
    let mut out = [(0, Pattern::new(0, 0, 0)); MAX_ENCODINGS];
    let mut n = 0;
    let mut i = 0;
    while i < instructions.len() {
        let encodings = instructions[i].encodings();
        let mut j = 0;
        while j < encodings.len() {
            // compile-time: the tables' sizes.
            assert!(n < MAX_ENCODINGS, "more encodings than MAX_ENCODINGS");
            out[n] = (pack(i, j), encodings[j].pattern());
            n += 1;
            j += 1;
        }
        i += 1;
    }
    (out, n)
}

/// The lowest first halfword a 32-bit pattern of `encodings` matches, or `HALFWORDS` without one.
const fn lowest(encodings: &[(u16, Pattern)]) -> usize {
    let mut low = HALFWORDS;
    let mut k = 0;
    while k < encodings.len() {
        let p = encodings[k].1;
        let first = (p.value() >> 16) as usize;
        if p.bits() == 32 && first < low {
            low = first;
        }
        k += 1;
    }
    low
}

/// Per first halfword from `low` on, the set of 32-bit encodings that match it, but those whose SEE, in the first
/// halfword, names it, and the second-halfword bits they fix.
#[expect(
    clippy::large_stack_arrays,
    reason = "a const fn whose arrays live in const evaluation: the tables are statics"
)]
const fn per_first(encodings: &[(u16, Pattern)], low: usize) -> ([Set; SPAN], [u16; SPAN]) {
    let mut sets = [[0; SET_WORDS]; SPAN];
    let mut masks = [0; SPAN];
    let mut k = 0;
    while k < encodings.len() {
        let p = encodings[k].1;
        if p.bits() == 32 {
            add_first(&mut sets, &mut masks, (k, p), low);
        }
        k += 1;
    }
    (sets, masks)
}

/// Adds the 32-bit encoding `k` of the pattern `p` to the set of each first halfword from `low` on it matches, but those
/// its SEE names, and its second-halfword bits to their masks.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the low half of a mask is 16 bits"
)]
const fn add_first(
    sets: &mut [Set; SPAN],
    masks: &mut [u16; SPAN],
    (k, p): (usize, Pattern),
    low: usize,
) {
    let (free, v1) = (!(p.mask() >> 16) & 0xFFFF, p.value() >> 16);
    let mut s = Some(0);
    while let Some(bits) = s {
        if !p.sees((v1 | bits) << 16) {
            let h = (v1 | bits) as usize - low;
            sets[h][k / 64] |= 1 << (k % 64);
            masks[h] |= p.mask() as u16;
        }
        s = next_subset(bits, free);
    }
}

const fn set_eq(a: &Set, b: &Set) -> bool {
    let mut i = 0;
    while i < SET_WORDS {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

const fn set_hash(a: &Set) -> usize {
    let mut h = 0u64;
    let mut i = 0;
    while i < SET_WORDS {
        h = (h ^ a[i]).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        i += 1;
    }
    (h >> 32) as usize % HASH_SLOTS
}

/// The shape of the 32-bit tables of an ISA.
///
/// It holds the lowest first halfword they cover, the group of each first halfword, the groups and their encodings,
/// and the pool's size. Only `const`: its sets are for the pool.
#[derive(Clone, Debug)]
pub struct Plan {
    low: usize,
    first: [u16; SPAN],
    groups: [Group; MAX_GROUPS],
    sets: [Set; MAX_GROUPS],
    group_count: usize,
    pool_len: usize,
}

impl Plan {
    /// The plan of the 32-bit encodings of `instructions`.
    ///
    /// # Panics
    /// At compile time, where the plan is built, if the encodings exceed [`MAX_ENCODINGS`], their groups
    /// [`MAX_GROUPS`], or the first halfwords they match [`SPAN`].
    #[must_use]
    #[expect(
        clippy::large_stack_arrays,
        reason = "a const fn whose arrays live in const evaluation: the plan is a constant"
    )]
    pub const fn new<I: Isa>(instructions: &[&InstructionEntry<I>]) -> Self {
        let (encodings, n) = flat(instructions);
        let encodings = encodings.split_at(n).0;
        let low = lowest(encodings);
        let mut plan = Self {
            low,
            first: [0; SPAN],
            groups: [Group {
                mask2: 0,
                offset: 0,
            }; MAX_GROUPS],
            sets: [[0; SET_WORDS]; MAX_GROUPS],
            group_count: 0,
            pool_len: 0,
        };
        let (sets, masks) = per_first(encodings, plan.checked_low());
        let mut slots = [0u16; HASH_SLOTS];
        let mut h = 0;
        while h < plan.span() {
            plan.first[h] = plan.group_of(&mut slots, &sets[h], masks[h]);
            h += 1;
        }
        plan
    }

    /// The lowest first halfword, the start of `per_first`.
    const fn checked_low(&self) -> usize {
        // compile-time: the tables' sizes.
        assert!(
            HALFWORDS - self.low <= SPAN,
            "the 32-bit patterns match more first halfwords than SPAN"
        );
        if self.low == HALFWORDS { 0 } else { self.low }
    }

    /// The group of the set `set` with the second-halfword bits `mask2`, added if new.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the groups and the pool are bounded by the checks"
    )]
    const fn group_of(&mut self, slots: &mut [u16; HASH_SLOTS], set: &Set, mask2: u16) -> u16 {
        let mut slot = set_hash(set);
        while slots[slot] != 0 {
            let g = slots[slot] as usize - 1;
            if set_eq(&self.sets[g], set) {
                return g as u16;
            }
            slot = (slot + 1) % HASH_SLOTS;
        }
        // compile-time: the tables' sizes.
        assert!(
            self.group_count < MAX_GROUPS,
            "more groups of first halfwords than MAX_GROUPS"
        );
        let g = self.group_count;
        self.sets[g] = *set;
        self.groups[g] = Group {
            mask2,
            offset: self.pool_len as u32,
        };
        self.pool_len += 1 << mask2.count_ones();
        self.group_count += 1;
        slots[slot] = g as u16 + 1;
        g as u16
    }

    /// The lowest first halfword the 32-bit tables cover.
    #[must_use]
    pub const fn low(&self) -> usize {
        self.low
    }

    /// The number of first halfwords the 32-bit tables cover.
    #[must_use]
    pub const fn span(&self) -> usize {
        HALFWORDS - self.low
    }

    /// The group of each first halfword from [`Plan::low`] on; `N` is [`Plan::span`].
    ///
    /// # Panics
    /// At compile time, where the table is built, if `N` isn't the span.
    #[must_use]
    pub const fn first<const N: usize>(&self) -> [u16; N] {
        // compile-time: the tables' sizes.
        assert!(N == self.span(), "first: N isn't the span");
        let mut out = [0; N];
        let mut h = 0;
        while h < N {
            out[h] = self.first[h];
            h += 1;
        }
        out
    }

    /// The number of groups.
    #[must_use]
    pub const fn group_count(&self) -> usize {
        self.group_count
    }

    /// The groups; `N` is [`Plan::group_count`].
    ///
    /// # Panics
    /// At compile time, where the table is built, if `N` isn't the number of groups.
    #[must_use]
    pub const fn groups<const N: usize>(&self) -> [Group; N] {
        // compile-time: the tables' sizes.
        assert!(
            N == self.group_count,
            "groups: N isn't the number of groups"
        );
        let mut out = [Group {
            mask2: 0,
            offset: 0,
        }; N];
        let mut g = 0;
        while g < N {
            out[g] = self.groups[g];
            g += 1;
        }
        out
    }

    /// The number of entries of the groups' tables.
    #[must_use]
    pub const fn pool_len(&self) -> usize {
        self.pool_len
    }

    /// The groups' tables of `instructions`, in one pool; `N` is [`Plan::pool_len`].
    ///
    /// # Panics
    /// At compile time, where the table is built, if `N` isn't the pool's size.
    #[must_use]
    pub const fn pool<I: Isa, const N: usize>(
        &self,
        instructions: &[&InstructionEntry<I>],
    ) -> [u16; N] {
        // compile-time: the tables' sizes.
        assert!(N == self.pool_len, "pool: N isn't the pool's size");
        let (encodings, _) = flat(instructions);
        let mut pool = [0; N];
        let mut counts = [0; N];
        let mut g = 0;
        while g < self.group_count {
            self.place_group(&mut pool, &mut counts, g, &encodings);
            g += 1;
        }
        pool
    }

    /// Puts each member of group `g` into the group's table.
    const fn place_group(
        &self,
        pool: &mut [u16],
        counts: &mut [u8],
        g: usize,
        encodings: &[(u16, Pattern)],
    ) {
        let mut k = 0;
        while k < MAX_ENCODINGS {
            if self.sets[g][k / 64] & 1 << (k % 64) != 0 {
                self.place32(pool, counts, g, encodings[k]);
            }
            k += 1;
        }
    }

    /// Puts the 32-bit pattern of `entry`, a member of group `g`, into every entry of the group's table it matches.
    const fn place32(
        &self,
        pool: &mut [u16],
        counts: &mut [u8],
        g: usize,
        (entry, p): (u16, Pattern),
    ) {
        let Group { mask2, offset } = self.groups[g];
        let (m2, v2) = (p.mask() & 0xFFFF, p.value() & 0xFFFF);
        let free = mask2 as u32 & !m2;
        let mut s = Some(0);
        while let Some(bits) = s {
            let k = offset as usize + gather(v2 | bits, mask2 as u32) as usize;
            place(pool, counts, k, (entry, fixed(p)));
            s = next_subset(bits, free);
        }
    }
}

/// The bits of `x` under `mask`, gathered at the low end.
const fn gather(x: u32, mask: u32) -> u32 {
    let mut out = 0;
    let mut m = mask;
    let mut k = 0;
    while m != 0 {
        if x & m & m.wrapping_neg() != 0 {
            out |= 1 << k;
        }
        m &= m - 1;
        k += 1;
    }
    out
}

/// The 32-bit tables, from a [`Plan`]: its lowest first halfword, its `first`, its `groups`, and its `pool`.
#[derive(Clone, Copy, Debug)]
pub struct Wide {
    low: usize,
    first: &'static [u16],
    groups: &'static [Group],
    pool: &'static [u16],
}

impl Wide {
    /// The 32-bit tables of `plan`, built from it: `first`, `groups`, and `pool`.
    #[must_use]
    pub const fn new(
        plan: &Plan,
        first: &'static [u16],
        groups: &'static [Group],
        pool: &'static [u16],
    ) -> Self {
        Self {
            low: plan.low,
            first,
            groups,
            pool,
        }
    }

    /// The packed entry of `hw1:hw2`, or 0.
    fn entry(&self, hw1: u16, hw2: u16) -> u16 {
        let Some(h) = usize::from(hw1).checked_sub(self.low) else {
            return 0;
        };
        let group = self.groups[usize::from(self.first[h])];
        let k = group.offset as usize + gather(u32::from(hw2), u32::from(group.mask2)) as usize;
        self.pool[k]
    }
}

/// The decoder of an ISA: its instructions and its tables, computed at compile time.
#[derive(Debug)]
pub struct Tables<I: Isa> {
    instructions: &'static [&'static InstructionEntry<I>],
    table16: &'static [u16; HALFWORDS],
    wide: Wide,
}

/// An instruction and one of its encodings.
type Found<I> = (&'static InstructionEntry<I>, &'static Encoding<I>);

/// The indices of the instruction and its encoding of a packed entry, `None` for 0.
fn indices(entry: u16) -> Option<(usize, usize)> {
    Some((
        usize::from(entry >> 5).checked_sub(1)?,
        usize::from(entry & 31),
    ))
}

impl<I: Isa> Tables<I> {
    /// The decoder of `instructions` with their tables: [`table16`] and the [`Wide`] tables of a [`Plan`].
    #[must_use]
    pub const fn new(
        instructions: &'static [&'static InstructionEntry<I>],
        table16: &'static [u16; HALFWORDS],
        wide: Wide,
    ) -> Self {
        Self {
            instructions,
            table16,
            wide,
        }
    }

    /// The instructions.
    #[must_use]
    pub const fn instructions(&self) -> &'static [&'static InstructionEntry<I>] {
        self.instructions
    }

    /// The indices of the instruction in [`Tables::instructions`] and of the encoding in its entry, for the 16-bit
    /// instruction `hw`: what a translator finds an encoding's lowering by.
    #[must_use]
    pub fn find16(&self, hw: u16) -> Option<(usize, usize)> {
        indices(self.table16[usize::from(hw)])
    }

    /// As [`Tables::find16`], for the 32-bit instruction `hw1:hw2`.
    #[must_use]
    pub fn find32(&self, hw1: u16, hw2: u16) -> Option<(usize, usize)> {
        indices(self.wide.entry(hw1, hw2))
    }

    /// The instruction and the encoding of a packed entry.
    fn unpack(&self, entry: u16) -> Option<Found<I>> {
        let (i, e) = indices(entry)?;
        let instruction = self.instructions[i];
        Some((instruction, &instruction.encodings()[e]))
    }

    /// The instruction and the encoding of the 16-bit instruction `hw`.
    #[must_use]
    pub fn lookup16(&self, hw: u16) -> Option<Found<I>> {
        self.unpack(self.table16[usize::from(hw)])
    }

    /// The instruction and the encoding of the 32-bit instruction `hw1:hw2`.
    #[must_use]
    pub fn lookup32(&self, hw1: u16, hw2: u16) -> Option<Found<I>> {
        self.unpack(self.wide.entry(hw1, hw2))
    }

    /// The record of the 16-bit instruction `hw`.
    ///
    /// # Errors
    /// [`Decode::Undefined`] where no encoding matches, else the encoding's [`Decode`].
    pub fn decode16(&self, hw: u16) -> Decoded<Record<I>> {
        self.lookup16(hw)
            .map_or(Err(Decode::Undefined), |(_, e)| e.decode(u32::from(hw)))
    }

    /// The record of the 32-bit instruction `hw1:hw2`.
    ///
    /// # Errors
    /// [`Decode::Undefined`] where no encoding matches, else the encoding's [`Decode`].
    pub fn decode32(&self, hw1: u16, hw2: u16) -> Decoded<Record<I>> {
        let insn = u32::from(hw1) << 16 | u32::from(hw2);
        self.lookup32(hw1, hw2)
            .map_or(Err(Decode::Undefined), |(_, e)| e.decode(insn))
    }
}
