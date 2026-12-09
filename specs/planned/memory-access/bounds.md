# Feature 11: the repeated bounds checks

Status: built, on memory-access; agreed by the human (2026-12-04; [Decisions](#decisions)), after its design read
([Changes](#changes-after-the-design-read)). Milestone: [memory-access](README.md). It builds on feature 10's path
([chip-type.md](chip-type.md)). The code it cites is 64614ccf8's, memory-access's tip with features 1 to 10, the base
of the numbers.

Oracle tests: 64614ccf8 `tests/vectors/thumb/` `crates/sim-isa-armv8m/tests/isa/main.rs`
`crates/sim-model-cortex-m/tests/benchmarks/` `crates/sim-model-bench/tests/benchmarks/`
`bench/firmware/coremark-port/expected.txt` `bench/firmware/membench/expected.txt` `bench/firmware/code-in-ram/`
`crates/sim-model-cortex-m/tests/unit/end_to_end.rs` `crates/sim-engine/tests/props/`

## Goal
An access checks each fact of its bounds once, with the same answers, pieces, faults, and changes of code. No new crate
interface type, no change to the peripheral API, and no `unsafe` in `sim`. Done when:
- the [targets](#speed) hold, `generated` and the guest cycles are equal, and `./x bench --write` wrote
  `bench/numbers.toml` anew;
- the oracle tests pass with their data and assertions unedited;
- `./x gate` passes.

Out: the fast path (12 and on), the helper's frame (`A-frameless-helper`, [ideas](../../backlog/ideas.md)), and the
checks that only `unsafe` or a change of the peripheral API removes ([Alternatives rejected](#alternatives-rejected)).

## Public API
None. No crate interface changes: `Window` and `Routes` are private to `sim::memory`.

## The checks an access pays
Found in the release build of `examples/profile` (callgrind's runner) by disassembling `read::<Armv8m, CpuOnly, 6>` and
`write::<…, 9>`; an aligned access to the flash or the SRAM, the bench peripherals alike through arm 2:

| # | Check | Site | Instructions | The same fact as |
|---|---|---|---|---|
| 1 | the call site tests the fault bit | block.rs:1015 | `bt`, `jc` | the helper's result, a decision, not a bound |
| 2 | alignment, `Piece::new` in `Translate::align` | memory_map.rs:27-32, memory.rs:650-656 | `test`, `jne` | none |
| 3 | the slot, `slots[addr >> 24]` | memory.rs:934-936 | no check: a `u8` index of 256 | none |
| 4 | the arm, `slot.is(I)` | memory.rs:1110-1157, :1195-1242 | `cmp`, `je` per arm | none: the route |
| 5 | the window's lower bound, `checked_sub(base)` | memory.rs:550 | `cmp`, `jb` | **repeated:** the slot, for a window based at a multiple of 16 MB (the flash, the SRAM), and the bisection always |
| 6 | the window's upper bound | memory.rs:551-552 | `lea`, `cmp`, `ja` (LLVM folds the `u64` sum by the alignment of 2) | none in general |
| 7 | the model's slice, `bytes.get(range)` | memory.rs:330-346 | `lea`, `cmp` with the `Vec`'s length, `ja` | **repeated** with 6 where the model is as long as its window (every product chip's flash and SRAM; the bench peripherals' decode, peripherals.rs:107-119); not where it is shorter (wide.rs:143) |
| 8 | a write: the target's marks, `marks[index]` | memory.rs:1285 | `cmp` with the `Vec`'s length, `jb` to a panic | **repeated:** the arm's `I < C::TARGETS.len()` (memory.rs:626), from which `Soc::new` builds the marks (:1002-1005) |
| 9 | a write over a target with a mark: `bits.get(first / 64)` in `covers` | memory.rs:879 | `shr`, `cmp`, `jae` | **repeated** with 6: the bits are sized from the window (:846-848); every flash write, and in `membench-code` every SRAM write |
| 10 | the window's and the model's `Err`, tested again by the helper | memory.rs:976-978, native.rs:524-527 | `cmp`, `je` | the fault decided at 6 or 7: LLVM's layout, not a bound |

`target::<C>(index)` (memory.rs:957-961) folds for an arm's constant index; the rare paths' checks (bisection, `peek`,
`marked`) are cold.

## What changes
| Step | File | Change |
|---|---|---|
| C1 | sim memory.rs:549-553 | `Window::offset` takes `addr.wrapping_sub(self.base)` and compares the end, in `u64`, with the clamp `min(size, 2^32 - base)`, the bytes of the window an address reaches: an address below the base gives an offset past the clamp, so check 6 decides both bounds and check 5 goes, for every window. On an arm, base and size are constants and the clamp folds: LLVM emits `lea`, `cmp`, `ja` in place of five instructions (disassembled). On the indexed paths (past eight arms, the rare paths, `route`) it costs a `min` |
| C1 | memory.rs:548 | the doc says why the clamp makes one compare exact |
| C3 | memory.rs:895-922 | `Routes.marks` becomes `arm_marks: [Marks; ARMS]`, the targets of the arms, a `Marks::new(0, false)` past the description (no allocation), and `more_marks: Vec<Marks>`, those past them; `marks(index)` and `marks_mut(index)` pick by `index.checked_sub(ARMS)`; `code_changed` clears both. For an arm's constant index the choice and the index fold: check 8 goes |
| C3 | memory.rs:1052, :1061, :1285 | the three uses through `marks` and `marks_mut` |
| all | `bench/numbers.toml`, measurement/split.py | the numbers; `split.py`'s ranges of memory.rs |

Checks 7 and 9 stay ([Alternatives rejected](#alternatives-rejected)); 1, 2, 3, 4, and 10 aren't bounds.

## Why C1 is exact
A target sees an access only through the route: the slot of the address's 16 MB names its window, or the bisection
finds the last window based at or below the address (memory.rs:926-953).
1. Through the bisection the address is at least the base: the wrapped offset is the offset.
2. Through a slot, the address's 16 MB holds a byte of the window, and the window's first 16 MB is its base's
   (`regions`, :556-559), so an address below the base is at most `base % 2^24` below it. Its wrapped offset is then
   at least `2^32 - base % 2^24`, which is at least `2^32 - base`, the clamp's bound: refused, whatever the size.
3. Nothing today's code holds is lost: an aligned piece of a held access has `addr + width` at most 2^32, so its
   offset plus its width is at most `2^32 - base`.

So C1 answers as today for every window, with no invariant of its own. Without the clamp, one window does differ: a
window in the first 16 MB whose end lies past 2^32 gets region 0's slot, and an address below its base wraps into its
size ([Tests](#tests-that-decide-done), the window from the bottom).

## Invariants not enforced by types
- **`route-index`** stays: `more_marks` holds the targets past the arms, by the same index. Nothing new. Reshaped by
  feature 13: the arms and the slots gave way to a comparison tree, and `route-index` went ([route.md](route.md)).

## Tests that decide "done"
| Test | File | Mutations that fail it (run on the prototype) |
|---|---|---|
| Row 11's, existing: a window past 2^32 holds the last address and not address 0 (feature 10 wrote it; it passes before and after) | sim tests/unit/route.rs:269-307 | alone: `regions` with `wrapping_add` in place of `saturating_add`, so the window has no slot |
| New, first: the window from the bottom, 0xFF00_0008 bytes at 0x00FF_FFFC, whose end lies past 2^32, refuses each width at 0, 4, and its base less 4, where address 0 wraps to offset 0xFF00_0004, inside its size; and holds the last address, at offset 0xFF00_0004 less the width. It passes on today's code (run) | route.rs | alone: the clamp dropped back to `size` |
| Existing, the routes of every description at every window end, less and plus one access | route.rs:201-252, wide.rs:64-101 | C1's end summed in 32 bits (`offset.wrapping_add(width)`): 20 and more of route.rs and wide.rs |
| Existing, the marks in each of `Wide`'s ten targets | wide.rs:164, :235; code.rs | `more_marks[index - ARMS + 1]`: wide's target 9, the two "in each target" tests, route.rs's `many`; every arm on `arm_marks[0]`: code.rs:114, whose two targets are marked at overlapping offsets (wide.rs's tests stay in one target, so they can't catch it) |

- The oracle tests hold the stored cycles, the ISA vectors, and 5a's firmware at every slicing; the allocation tests
  pass unedited (an empty `Marks` allocates nothing).
- Coverage: `marks` and `marks_mut` have two arms each, which `Wide`'s ten targets reach in one instance; `Routes`
  isn't generic. The prototype, with the new test, passes sim's 221 unit tests.

## Speed
Host instructions saved per access, `./x bench` on 64614ccf8 with each candidate alone, its window delta divided by the
accesses of [instant.md](instant.md#speed) (807 554 / 954 517 / 215 249 / 1 060 801); CoreMark / `embench-statemate` /
`membench-arrays-dot` / `membench-registers-poll-short`:

| Candidate | Saved per access | The 55 in sum | Range of the 55 |
|---|---:|---:|---|
| C1, the window's two compares as one, with the clamp | 2.05 / 1.85 / 2.85 / 2.85 | -2.65 % | -4.47 % `embench-nsichneu` to -0.98 % `membench-arrays-biquad` |
| C3, the arms' marks in an array | 0.93 / 2.57 / 0.34 / 0.40 | -1.48 % | -3.58 % `embench-statemate` to -0.01 % `membench-registers-poll-long`; `membench-code` -1.79 % |
| C1 with the clamp, and C3 | 2.98 / 4.42 / 3.19 / 3.24 | -4.12 % | -6.15 % `embench-statemate` to -1.41 % `membench-arrays-biquad`; `membench-code` -4.48 % |
| C1 without the clamp ([rejected](#alternatives-rejected)); with C3 | 2.42 / 2.10 / 3.01 / 3.75; 3.35 / 4.67 / 3.35 / 4.14 | -3.03 %; -4.51 % | |
| C2, check 6 left to the target ([rejected](#alternatives-rejected)) | 3.18 / 2.46 / 4.81 / 3.80 | -3.74 % | -5.95 % `embench-nsichneu` to -1.30 % `membench-arrays-biquad` |
| P5, a write's `Access` made past the marks' test ([rejected](#alternatives-rejected)) | -15.15 / -40.13 / -5.38 / -6.48 | +24.49 % | every window higher |

The base is `bench/numbers.toml`'s numbers exactly. Each row but P5 has `generated` equal on all 55 and every window
lower; no guest cycle changes. C3 saves more on `embench-statemate` than its one `cmp` per write: LLVM lays out the
write's arms otherwise once no panic path follows them.

**The clamp's cost.** The clamp costs 0.16 to 0.90 per access against C1 without it (0.39 % over the 55, every window
a little higher), but not by its own instructions: on every arm it folds into the same `lea`, `cmp`, `ja`, with the
constant 4 lower (0xBFFFC for 0xBFFFF), and the write helpers are instruction for instruction the same (disassembled,
`bench-machine-profile`, forms 7 and 9). The read helpers' layout differs: a read's success path takes one `jmp` more
to the shared test of its `Err`, where without the clamp LLVM duplicates that test. A form of the clamp in 32 bits,
`size.min(base.wrapping_neg())` with base 0 apart, measured the same within 0.35 per access. Against today's code the
clamp saves everywhere: no window rises.

Target: C1 with the clamp and C3 within 0.3 per access of the third row on each of the four, every window lower,
`generated` equal.
A step more than 0.3 short goes to the lead ([principles](../../architecture/principles.md#measured-not-assumed)).

## Steps
Commits in the author's worktree, which the lead squashes: the test of the window from the bottom, on today's code (it
passes); C1 with the clamp and its doc; C3; `split.py`, `bench/numbers.toml`. C1 and C3 are each measured on the four
benchmarks. The prototype is on the branches `feature-11-draft-c1clamp` (with the test), `-c3`, and `-c1clamp-c3`, not
merged; `-c1`, `-c13`, and `-c1clamp2` hold the forms measured beside it.

## Alternatives rejected
- **C2, check 6 left to the target** (memory.rs:976, :1283 take only the lower bound): 0.6 to 2.0
  more per access than C1 with the clamp, but a target sees offsets past its window, which `Access::offset`'s doc
  ("within the target's window", memory.rs:237, [concept.md](concept.md)) rules out: a change of the peripheral API,
  and sim's tests of the windows fail (code.rs:74-75, and every route test). Not combined with C1, which it overlaps.
- **Check 7 removed in the model:** `get_unchecked` in `array` and `set` is `unsafe` in `sim`, ruled out since feature
  8. A `Ram` or `Flash` sized in its type (`Box<[u8; N]>`) lets LLVM fold check 7 against a window of the same
  constant size, but changes a public model's type and its 85 constructors. Its saving is about C2's.
- **Check 9 removed:** the bits' length is known only at run time; only `unsafe` or bits sized in a type remove it. It
  runs only over a target with a mark.
- **C1 without the clamp**, comparing with `size`: 0.16 to 0.90 more per access, but exact only under a new named
  invariant on a window's size (at most 4 GB less 16 MB), asserted in every description's test, since the window from
  the bottom would hold address 0.
- **P5, a write's instant made only past the marks' test**, as `read_at`'s is: LLVM then no longer inlines the write
  path, and every window rises, by 55.9 % on `embench-statemate`.
- **A chip-wide flag of any mark** in place of the per-target one: the flash is always fetched, so it is always set.

## Risks
- LLVM's choices: C3's saving on `embench-statemate` is layout, which a later change can undo without a failed test;
  `./x bench` is the check. So is the read's extra `jmp` with the clamp.

## Mechanisms added, each with what it replaces
The wrapped offset against the clamp: the window's two compares. `arm_marks` and `more_marks`: `Routes.marks`.

## What it deletes
`Window::offset`'s `checked_sub`; `Routes.marks` and its three index expressions.

## Decisions
The human's, 2026-12-04, each as the draft recommended; on 3, no `unsafe`, whatever it saves:
1. **C1 with the clamp, or no C1.** Recommended: C1 with the clamp. Why: 1.9 to 2.9 per access, every window lower,
   exact for every window with no new invariant.
2. **C3, the marks of the arms in an array of eight.** Recommended: yes. Why: 0.3 to 2.6 per access, private to
   `Routes`, no allocation.
3. **The checks that stay**, 7 and 9, the model's and the marks' own. Recommended: they stay; C2's change of the
   peripheral API and a `Ram` sized in its type are not worth 1 per access before the fast path is decided. Why: the
   fast path (12 and on) may skip the model for RAM and flash altogether.

## Changes after the design read
The lead's findings (2026-12-04), each rewriting the section it names:
- C1 compares with the clamp `min(size, 2^32 - base)`, and the named invariant, its description assertions, and the
  third point of the argument go ([What changes](#what-changes), [Why C1 is exact](#why-c1-is-exact),
  [Speed](#speed), [Decisions](#decisions)).
- The test of the largest window becomes the window from the bottom, with the mutant it kills
  ([Tests](#tests-that-decide-done)).

## Commits not kept
The commit this note names that neither main nor memory-access holds (64614ccf8) was a prototype, spike, baseline, or
state before a rebase; it wasn't kept, and the numbers here stand.
