# Feature 11: the repeated bounds checks

Status: draft; its [Decisions](#decisions) wait for the human. Milestone: [memory-access](README.md). It builds on
feature 10's path ([chip-type.md](chip-type.md)). The code it cites is 64614ccf8's, memory-access's tip with features 1
to 10, the base of the numbers.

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
| C1 | sim memory.rs:550 | `Window::offset` takes `addr.wrapping_sub(self.base)`: an address below the base gives an offset past the window, so check 6 decides both bounds and check 5 goes, for every window. LLVM emits `lea`, `cmp`, `ja` in place of five instructions |
| C1 | memory.rs:548, models.md's `description-sorted` beside it | the doc states [`window-under-4080-mb`](#invariants-not-enforced-by-types) |
| C3 | memory.rs:895-922 | `Routes.marks` becomes `arm_marks: [Marks; ARMS]`, the targets of the arms, a `Marks::new(0, false)` past the description (no allocation), and `more_marks: Vec<Marks>`, those past them; `marks(index)` and `marks_mut(index)` pick by `index.checked_sub(ARMS)`; `code_changed` clears both. For an arm's constant index the choice and the index fold: check 8 goes |
| C3 | memory.rs:1052, :1061, :1285 | the three uses through `marks` and `marks_mut` |
| all | `bench/numbers.toml`, measurement/split.py | the numbers; `split.py`'s ranges of memory.rs |

Checks 7 and 9 stay ([Alternatives rejected](#alternatives-rejected)); 1, 2, 3, 4, and 10 aren't bounds.

## Why C1 is exact
A target sees an access only through the route: the slot of the address's 16 MB names its window, or the bisection
finds the last window based at or below the address (memory.rs:926-953).
1. Through the bisection the address is at least the base: the wrapped offset is the offset.
2. Through a slot, the address's 16 MB holds a byte of the window, and the window's first 16 MB is its base's
   (`regions`, :556-559), so the address is at most `base % 2^24`, less than 16 MB, below the base. Its wrapped offset
   is then above 2^32 - 2^24, and the window doesn't hold it unless its size is above 4 GB less 16 MB.
3. A window whose end lies past 2^32 has no slot below 16 MB, since `regions` saturates at the last 16 MB, and the
   bisection never names it for an address below its base. So address 0 never reaches it: row 11's test.

So C1 answers as today for every window of at most 0xFF00_0000 bytes. A larger one is no microcontroller's, and is
the named exception below. `Window::offset` alone would hold address 0 in row 11's window; the route keeps it out.

## Invariants not enforced by types
- **`window-under-4080-mb`**, new: every window's size is at most 4 GB less 16 MB. No type carries it: the
  description is constant data the chip's author writes, as for `description-sorted` and `even-ends`
  ([helper.md](helper.md#invariants-not-enforced-by-types)). Exit: an access up to 16 MB below the base of a larger
  window reaches its target at an offset above 2^32 - 2^24; a model checks its own bounds, so a fault or a wrong value,
  never memory. Site: `Window::offset`'s doc, a comment `// invariant-not-enforced: window-under-4080-mb …` at its
  `wrapping_sub`. Tests: one assertion in each description's test, beside `even-ends`' (route.rs:174-196, wide.rs:103,
  and the rest of [helper.md](helper.md#invariants-not-enforced-by-types)'s list); the test of the largest window
  below.
- **`route-index`** stays: `more_marks` holds the targets past the arms, by the same index.

## Tests that decide "done"
| Test | File | Mutations that fail it (run on the prototype) |
|---|---|---|
| Row 11's, existing: a window past 2^32 holds the last address and not address 0 (feature 10 wrote it; it passes before and after) | sim tests/unit/route.rs:269-307 | alone: `regions` with `wrapping_add` in place of `saturating_add`, so the window has no slot |
| New, first: the largest window `window-under-4080-mb` allows, 0xFF00_0000 bytes at 0x0040_0000, refuses each width at 0, at the base less 4, and past its end, and holds its first and last access | route.rs | `Window::offset` with `addr.saturating_sub(base)` in place of the wrap: address 0 held at offset 0 |
| Existing, the routes of every description at every window end, less and plus one access | route.rs:201-252, wide.rs:64-101 | C1's end summed in 32 bits (`offset.wrapping_add(width)`): 20 and more of route.rs and wide.rs |
| Existing, the marks in each of `Wide`'s ten targets | wide.rs:164, :235; code.rs | `more_marks[index - ARMS + 1]`: wide's target 9, the two "in each target" tests, route.rs's `many`; every arm on `arm_marks[0]`: code.rs's four marks tests and wide.rs:235 |

- The oracle tests hold the stored cycles, the ISA vectors, and 5a's firmware at every slicing; the allocation tests
  pass unedited (an empty `Marks` allocates nothing).
- Coverage: `marks` and `marks_mut` have two arms each, which `Wide`'s ten targets reach in one instance; `Routes`
  isn't generic. The prototype passes sim's 220 unit tests.

## Speed
Host instructions saved per access, `./x bench` on 64614ccf8 with each candidate alone, its window delta divided by the
accesses of [instant.md](instant.md#speed) (807 554 / 954 517 / 215 249 / 1 060 801); CoreMark / `embench-statemate` /
`membench-arrays-dot` / `membench-registers-poll-short`:

| Candidate | Saved per access | The 55 in sum | Range of the 55 |
|---|---:|---:|---|
| C1, the window's two compares as one | 2.42 / 2.10 / 3.01 / 3.75 | -3.03 % | -4.47 % `embench-nsichneu` to -1.03 % `membench-arrays-biquad` |
| C3, the arms' marks in an array | 0.93 / 2.57 / 0.34 / 0.40 | -1.48 % | -3.58 % `embench-statemate` to -0.01 % `membench-registers-poll-long`; `membench-code` -1.79 % |
| C1 and C3 | 3.35 / 4.67 / 3.35 / 4.14 | -4.51 % | -6.50 % `embench-statemate` to -1.45 % `membench-arrays-biquad`; `membench-code` -4.71 % |
| C2, check 6 left to the target ([rejected](#alternatives-rejected)) | 3.18 / 2.46 / 4.81 / 3.80 | -3.74 % | -5.95 % `embench-nsichneu` to -1.30 % `membench-arrays-biquad` |
| P5, a write's `Access` made past the marks' test ([rejected](#alternatives-rejected)) | -15.15 / -40.13 / -5.38 / -6.48 | +24.49 % | every window higher |

The base is `bench/numbers.toml`'s numbers exactly. Each row but P5 has `generated` equal on all 55 and every window
lower; no guest cycle changes. C3 saves more on `embench-statemate` than its one `cmp` per write: LLVM lays out the
write's arms otherwise once no panic path follows them.

Target: C1 and C3 within 0.3 per access of the third row on each of the four, every window lower, `generated` equal.
A step more than 0.3 short goes to the lead ([principles](../../architecture/principles.md#measured-not-assumed)).

## Steps
Commits in the author's worktree, which the lead squashes: the test of the largest window and the invariant's
assertions, on today's code (they pass); C1 with its doc and site; C3; `split.py`, `bench/numbers.toml`. C1 and C3 are
each measured on the four benchmarks. The prototype is on the branches `feature-11-draft-c1`, `-c3`, and `-c13`, not
merged.

## Alternatives rejected
- **C2, check 6 left to the target** (memory.rs:976, :1283 take only the lower bound): 0.05 to 1.8 more
  per access than C1 on the four, but a target sees offsets past its window, which `Access::offset`'s doc ("within
  the target's window", memory.rs:237, [concept.md](concept.md)) rules out: a change of the peripheral API, and sim's tests of the
  windows fail (code.rs:74-75, and every route test). Not combined with C1, which it overlaps.
- **Check 7 removed in the model:** `get_unchecked` in `array` and `set` is `unsafe` in `sim`, ruled out since feature
  8. A `Ram` or `Flash` sized in its type (`Box<[u8; N]>`) lets LLVM fold check 7 against a window of the same
  constant size, but changes a public model's type and its 85 constructors. Its saving is about C2's.
- **Check 9 removed:** the bits' length is known only at run time; only `unsafe` or bits sized in a type remove it. It
  runs only over a target with a mark.
- **C1 only for windows based at a multiple of 16 MB**, a branch on the arm's constant base: exact by the route alone,
  no new invariant, but the bench peripherals (0x4040_0000) keep both compares. Not measured.
- **P5, a write's instant made only past the marks' test**, as `read_at`'s is: LLVM then no longer inlines the write
  path, and every window rises, by 55.9 % on `embench-statemate`.
- **A chip-wide flag of any mark** in place of the per-target one: the flash is always fetched, so it is always set.

## Risks
- LLVM's choices: C3's saving on `embench-statemate` is layout, which a later change can undo without a failed test;
  `./x bench` is the check.
- `window-under-4080-mb` adds a third description invariant beside `description-sorted` and `even-ends`; the public API
  for building machines would check all three.

## Mechanisms added, each with what it replaces
The wrapped offset: the window's two compares. `arm_marks` and `more_marks`: `Routes.marks`.

## What it deletes
`Window::offset`'s `checked_sub`; `Routes.marks` and its three index expressions.

## Decisions
For the human; each with the draft's recommendation:
1. **C1 with the named invariant `window-under-4080-mb`**, or C1 only for windows based at a multiple of 16 MB, or no
   C1. Recommended: C1 with the invariant. Why: 2.1 to 3.8 per access, every window lower, and no window of a
   microcontroller comes near 4 GB.
2. **C3, the marks of the arms in an array of eight.** Recommended: yes. Why: 0.3 to 2.6 per access, private to
   `Routes`, no allocation.
3. **The checks that stay**, 7 and 9, the model's and the marks' own. Recommended: they stay; C2's change of the
   peripheral API and a `Ram` sized in its type are not worth 1 per access before the fast path is decided. Why: the
   fast path (12 and on) may skip the model for RAM and flash altogether.
4. **A `const` check of the description** (`description-sorted`, `even-ends`, and the new one at compile time), which
   needs the human's approval per the coding guidelines. Recommended: not in this feature. Why: the tests check each
   description today, and the public API for building machines decides where descriptions are validated.
