//! The routines of the chip's small plain ranges (specs/planned/memory-access/fast-path.md, "The routines"): per
//! direction and width, one routine of the chip, written once per translator, after the stubs, that serves an access to
//! any small range; a site's cold path calls it through a context word.
//!
//! In, the address in eax and a store's value in edx; it clobbers rax, rcx, rdx, and the host flags, which the access
//! spilled before; out, CF set where it served the access, a load's value in eax zero-extended, CF clear where it
//! didn't, eax and edx as they came in (`routine-carry`). A hit's CF comes from its leaf's `cmp` and survives the `mov`s
//! after it; every miss ends in a failed `cmp` or `test`, CF clear, and a `ret`.
//!
//! ```text
//!  cmp eax, base ; jae right                the tree over windows, split by weight: a window its range count, a gap 16
//!  ├► gap leaf: ret (clc first where reached by a jae not taken)
//!  └► window leaf: test al, w - 1 ; jnz miss  (a halfword or a word) ; the tree over its own ranges
//!        └► range leaf: lea ecx, [rax - base] ; cmp ecx, [rip + limit] ; jae own
//!                       mov rdx, [rip + host] ; mov eax, [rdx + rcx] ; own: ret
//! ```
//!
//! The leaves are the windows of the targets that have small ranges, those that overlap one, and the gaps of 64 KiB or
//! more between them; an address in a smaller gap goes on to the window below it and misses in a range's limit test,
//! and an address below a range's base wraps past every limit, so no lower bound is tested. Each small range's words,
//! its host address and its limits, lie in a table after the routines ([`crate::map::ENTRY`] bytes each), which the
//! routines read rip-relative and the engine writes at a refresh. Every jump is to a dynasm label, which the assembler
//! resolves: a jump inside a leaf, or over a subtree of at most [`SHORT_LEAVES`] leaves, is short; a short jump out of
//! range is the assembler's error when the routines are written, at the translator's creation.

use dynasmrt::{DynamicLabel, DynasmApi, DynasmLabelApi, dynasm};
use sim::memory::{MapAccess, Width};
use sim::{Assembler, MapRange};

use crate::map::Source;

/// The most range leaves, a gap leaf counted as one, of a subtree that a short jump passes over: the writer's choice,
/// which labels don't express. The largest leaf, a word's with its alignment test, is under 32 bytes.
const SHORT_LEAVES: usize = 3;

/// The fewest bytes of a gap between windows that is a leaf of its own.
const GAP: u64 = 64 << 10;

/// The weight of a gap leaf in the tree over windows, against a window's, its count of ranges.
const GAP_WEIGHT: usize = 16;

/// The widths, in the order of the routines' slots.
const WIDTHS: [Width; 3] = [Width::W8, Width::W16, Width::W32];

/// The routines written: their code, the offset of each in it, the loads' per width then the stores', and the offset
/// of the table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Routines {
    pub(crate) code: Vec<u8>,
    pub(crate) entries: [usize; 6],
    pub(crate) table: usize,
}

/// The table's labels of a small range: its host address, its read limits, and its write limits, per width.
#[derive(Clone, Copy, Debug)]
struct Words {
    host: DynamicLabel,
    read: [DynamicLabel; 3],
    write: [DynamicLabel; 3],
}

/// A leaf of the tree over windows: a gap that no range lies in, from its base on, or a window from its base on and
/// the indices of its ranges.
#[derive(Clone, Debug)]
enum Leaf {
    Gap(u32),
    Window(u32, Vec<usize>),
}

impl Leaf {
    const fn base(&self) -> u32 {
        match self {
            Self::Gap(base) | Self::Window(base, _) => *base,
        }
    }

    const fn weight(&self) -> usize {
        match self {
            Self::Gap(_) => GAP_WEIGHT,
            Self::Window(_, ranges) => ranges.len(),
        }
    }

    /// The range leaves it holds, a gap counted as one.
    const fn leaves(&self) -> usize {
        match self {
            Self::Gap(_) => 1,
            Self::Window(_, ranges) => ranges.len(),
        }
    }
}

/// How the code reaches a leaf: by a `jae` taken, CF clear, or by one not taken, CF set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reached {
    Taken,
    Fell,
}

/// The routine of one direction and width: the small ranges, their words, and the access.
struct Writer<'a> {
    sources: &'a [Source],
    words: &'a [Words],
    width: Width,
    write: bool,
}

/// `jae` to `label`, short if `short`.
fn jae(asm: &mut Assembler, label: DynamicLabel, short: bool) {
    if short {
        dynasm!(asm ; .arch x64 ; jae BYTE =>label);
    } else {
        dynasm!(asm ; .arch x64 ; jae =>label);
    }
}

/// `jnz` to `label`, short if `short`.
fn jnz(asm: &mut Assembler, label: DynamicLabel, short: bool) {
    if short {
        dynasm!(asm ; .arch x64 ; jnz BYTE =>label);
    } else {
        dynasm!(asm ; .arch x64 ; jnz =>label);
    }
}

/// The index that splits `leaves` into two halves of the nearest weights, both nonempty.
fn split(leaves: &[Leaf]) -> usize {
    let total: usize = leaves.iter().map(Leaf::weight).sum();
    let mut sum = 0;
    let halves = leaves[..leaves.len() - 1]
        .iter()
        .enumerate()
        .map(|(k, leaf)| {
            sum += leaf.weight();
            ((2 * sum).abs_diff(total), k + 1)
        });
    halves.min().map_or(1, |(_, at)| at)
}

impl Writer<'_> {
    /// Writes the tree over `leaves`, reached as `reached`.
    fn tree(&self, asm: &mut Assembler, leaves: &[Leaf], reached: Reached) {
        match leaves {
            [Leaf::Gap(_)] => {
                if reached == Reached::Fell {
                    dynasm!(asm ; .arch x64 ; clc);
                }
                dynasm!(asm ; .arch x64 ; ret);
            }
            [Leaf::Window(_, ranges)] => self.window(asm, ranges),
            _ => {
                let at = split(leaves);
                let right = asm.new_dynamic_label();
                let base = leaves[at].base().cast_signed();
                let short = leaves[..at].iter().map(Leaf::leaves).sum::<usize>() <= SHORT_LEAVES;
                dynasm!(asm ; .arch x64 ; cmp eax, DWORD base);
                jae(asm, right, short);
                self.tree(asm, &leaves[..at], Reached::Fell);
                dynasm!(asm ; .arch x64 ; =>right);
                self.tree(asm, &leaves[at..], Reached::Taken);
            }
        }
    }

    /// Writes a window's leaf: for a halfword or a word, the alignment tested once, `test al, width - 1; jnz miss`,
    /// then the tree over its ranges.
    fn window(&self, asm: &mut Assembler, ranges: &[usize]) {
        let low: i8 = match self.width {
            Width::W8 => 0,
            Width::W16 => 1,
            _ => 3,
        };
        if low == 0 {
            self.ranges(asm, ranges);
            return;
        }
        let miss = asm.new_dynamic_label();
        dynasm!(asm ; .arch x64 ; test al, low);
        jnz(asm, miss, ranges.len() <= SHORT_LEAVES);
        self.ranges(asm, ranges);
        dynasm!(asm ; .arch x64 ; =>miss ; ret);
    }

    /// The tree over a window's `ranges`, sorted by base, halves split by `cmp eax, base; jae`, each leaf a range's
    /// test that returns, served or not.
    fn ranges(&self, asm: &mut Assembler, ranges: &[usize]) {
        if let [k] = ranges {
            self.range(asm, *k);
            return;
        }
        let (left, right) = ranges.split_at(ranges.len() / 2);
        let label = asm.new_dynamic_label();
        let base = self.sources[right[0]].base.cast_signed();
        dynasm!(asm ; .arch x64 ; cmp eax, DWORD base);
        jae(asm, label, left.len() <= SHORT_LEAVES);
        self.ranges(asm, left);
        dynasm!(asm ; .arch x64 ; =>label);
        self.ranges(asm, right);
    }

    /// The leaf of range `k`: its limit test, its access, and a `ret`, served or not.
    fn range(&self, asm: &mut Assembler, k: usize) {
        let (own, words) = (asm.new_dynamic_label(), self.words[k]);
        let base = self.sources[k].base.wrapping_neg().cast_signed();
        let w = MapRange::limit(self.width);
        let limit = if self.write {
            words.write[w]
        } else {
            words.read[w]
        };
        dynasm!(asm ; .arch x64 ; lea ecx, [rax + base] ; cmp ecx, DWORD [=>limit]);
        jae(asm, own, true);
        let host = words.host;
        match (self.write, self.width) {
            (false, Width::W8) => {
                dynasm!(asm ; .arch x64 ; mov rdx, QWORD [=>host] ; movzx eax, BYTE [rdx + rcx]);
            }
            (false, Width::W16) => {
                dynasm!(asm ; .arch x64 ; mov rdx, QWORD [=>host] ; movzx eax, WORD [rdx + rcx]);
            }
            (false, _) => {
                dynasm!(asm ; .arch x64 ; mov rdx, QWORD [=>host] ; mov eax, DWORD [rdx + rcx]);
            }
            (true, Width::W8) => {
                dynasm!(asm ; .arch x64 ; mov rax, QWORD [=>host] ; mov BYTE [rax + rcx], dl);
            }
            (true, Width::W16) => {
                dynasm!(asm ; .arch x64 ; mov rax, QWORD [=>host] ; mov WORD [rax + rcx], dx);
            }
            (true, _) => {
                dynasm!(asm ; .arch x64 ; mov rax, QWORD [=>host] ; mov DWORD [rax + rcx], edx);
            }
        }
        dynasm!(asm ; .arch x64 ; =>own ; ret);
    }
}

/// The leaves of the tree over the windows of the small ranges `ranges`, sorted by base: each window with its ranges,
/// windows that overlap one, and a gap of [`GAP`] bytes or more before the first, between two, and after the last.
fn leaves(sources: &[Source], ranges: &[usize]) -> Vec<Leaf> {
    let mut windows: Vec<(u32, u64, Vec<usize>)> = Vec::new();
    for &k in ranges {
        let (lo, hi) = sources[k].window;
        match windows.last_mut() {
            Some(last) if u64::from(lo) < last.1 => {
                last.1 = last.1.max(hi);
                last.2.push(k);
            }
            _ => windows.push((lo, hi, vec![k])),
        }
    }
    let mut leaves = Vec::new();
    // Past the last window; none where it reaches the top of the address space, after which no address lies.
    let mut end = Some(0);
    for (lo, hi, ranges) in windows {
        if let Some(from) = end
            && u64::from(lo - from) >= GAP
        {
            leaves.push(Leaf::Gap(from));
        }
        leaves.push(Leaf::Window(lo, ranges));
        end = u32::try_from(hi).ok();
    }
    if let Some(from) = end
        && (1 << 32) - u64::from(from) >= GAP
    {
        leaves.push(Leaf::Gap(from));
    }
    leaves
}

/// The routines of the small ranges `sources`, sorted by base, then their table, 64-byte aligned, its entries zero
/// until a refresh; none where there is no small range.
///
/// # Errors
/// The assembler's, where a short jump's target lies out of its range ([`SHORT_LEAVES`] too large for a leaf).
pub(crate) fn write(sources: &[Source]) -> Result<Option<Routines>, dynasmrt::DynasmError> {
    if sources.is_empty() {
        return Ok(None);
    }
    let mut asm = Assembler::new(0);
    let words: Vec<Words> = sources
        .iter()
        .map(|_| Words {
            host: asm.new_dynamic_label(),
            read: core::array::from_fn(|_| asm.new_dynamic_label()),
            write: core::array::from_fn(|_| asm.new_dynamic_label()),
        })
        .collect();
    let mut entries = [0; 6];
    for (write, slots) in [(false, 0), (true, 3)] {
        let ranges: Vec<usize> = (0..sources.len())
            .filter(|&k| !write || sources[k].access == MapAccess::ReadWrite)
            .collect();
        let tree = leaves(sources, &ranges);
        for (w, &width) in WIDTHS.iter().enumerate() {
            entries[slots + w] = asm.offset().0;
            let writer = Writer {
                sources,
                words: &words,
                width,
                write,
            };
            if ranges.is_empty() {
                dynasm!(asm ; .arch x64 ; clc ; ret);
            } else {
                writer.tree(&mut asm, &tree, Reached::Taken);
            }
        }
    }
    dynasm!(asm ; .arch x64 ; .align 64);
    let table = asm.offset().0;
    for words in &words {
        dynasm!(asm ; .arch x64 ; =>words.host ; .u64 0);
        for &label in words.read.iter().chain(&words.write) {
            dynasm!(asm ; .arch x64 ; =>label ; .u32 0);
        }
    }
    asm.finalize().map(|code| {
        Some(Routines {
            code,
            entries,
            table,
        })
    })
}
