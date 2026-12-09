# Feature 9: the instant of an access

Status: built, on memory-access; agreed by the human (2026-12-03; [Decisions](#decisions)); its design read's findings
are in ([Changes after the design read](#changes-after-the-design-read)).
Milestone: [memory-access](README.md). It builds on feature 8's helper ([slow-path.md](slow-path.md)). The code it cites
is eeb8c3801's, memory-access on main 1aa3b4289, the base of the numbers.

Oracle tests: eeb8c3801 `tests/vectors/thumb/` `crates/sim-isa-armv8m/tests/isa/main.rs`
`crates/sim-model-cortex-m/tests/benchmarks/` `crates/sim-model-bench/tests/benchmarks/`
`bench/firmware/coremark-port/expected.txt` `bench/firmware/membench/expected.txt` `bench/firmware/code-in-ram/`
`crates/sim-model-cortex-m/tests/unit/end_to_end.rs`

## Goal
The same exact instant in fewer host instructions. Done when:
- the [targets](#speed) hold, and `./x bench --write` wrote `bench/numbers.toml` anew;
- the oracle tests pass with their data and assertions unedited, the benchmark tests with their stored cycles;
- `./x gate` passes, and the engine's tests pass under memcheck with `--smc-check=all`, since `native.rs` changes.

Out: a rule on the last cycle and an edge without its overflow check (the study's B3, B4), `Access`, the peripheral
API, `sim::time`, and an instant computed only where a target asks (feature 10).

## Public API
None. One crate interface changes: the access word in `Layout.access` (block.rs:433) is a `u64`.

## What changes
| Step | File | Change |
|---|---|---|
| B1 | sim-engine native.rs:92-95, :185-186 | `Context.end: CycleAt` replaces `cycle` and `start`: the cycle of the run's entry plus the budget it starts with, so the cycle at which the budget is 0 |
| B1 | sim-engine lib.rs:532-533 | `execute` sets `end` to `core.budget.now() + CycleCount::new(start.unsigned_abs())`, beside the clock: typed, and no new import (the study's untyped form imports `CycleAt`, which breaks the test build) |
| B1 | native.rs:393-404 | `instant(context, budget, word)`: the edge of `end` less (budget plus word), both `wrapping`, `Instant::MAX` where `edge` gives `None` |
| B1 | native.rs:43-45, :648-652 | `Entry` is `#[repr(C, align(16))]`, so the indirect table stays at offset 96 and the context keeps its size (both measured: 65 632 bytes); a test of its own, `the_table_lies_at_offset_96_a_multiple_of_its_entries`, checks the offset, that it is a multiple of 16, and the size (the author, since `the_offsets_are_the_fields` is another feature's test) |
| B2 | native.rs:525, :73-75 | the helper doesn't store the budget and passes it to `instant`; the field's doc says what it holds |
| W | native.rs:516-523, :544 | the helper's parameter `word: u64`, and `address`'s type |
| W | sim block.rs:433, :967-971 | the docs of `Layout.access` and `call` state the [contract](#invariants-not-enforced-by-types); the generated code stays |
| B1 | sim block.rs:969-970; lib.rs:532; native.rs:393-398, :631-632 | these sentences on the budget at the entry go, for the cycle as `end` less the budget less the word; lib.rs:532 cites this note |
| all | [concept.md](concept.md#time), bullets 1 to 3; measurement/split.py:26-47 | the text of `end`; the line ranges, redone as in feature 8 |

Stay: block.rs:304-305 and :690-691, true as they are; helper.md and models.md, records of built features.

## Why the cycle is right
All numbers are cycles; `left` is the deadline less now, at least 1 at each entry. `run_with` tests `has_time` before it
calls `resumed` (lib.rs:466), which tests nothing itself, and at each turn of its loop before `enter` and `once` (:475);
`partial` tests it at each turn (:573). `start` is the smaller of `left - 1` and `i64::MAX` (:529).
1. `end` is now plus `start`, at most the deadline less 1, so at most `u64::MAX - 1`: the sum never saturates.
2. In the code, the budget is `end` less the cycle at the block's start, less the block's max (`begin`; at an entry
   past the check, `at.charged` takes off what is left of the max). The word is the max less the cycles before the
   instruction, and an exit gives back the max less its own cost. So `end` less (budget plus word) is the cycle
   at which the instruction starts. This is an equality, by the code that counts; it holds modulo 2^64, whatever the
   budget's sign. The budget is negative in a run that ends inside a block. A side exit there gives back the max less
   its own cost; where the sum is still negative, the next block's check fails, since it takes off at least 1 (`sub`,
   `js`), and the block gives it back and leaves with `Partial`: none of its accesses runs.
3. That cycle is at least now, and at most `end`. Past a block's check the budget isn't negative, and neither is the
   word. Past no check, an instruction runs only if fewer than `left` cycles come before it: `inside` stops the run at
   the first boundary at or after the deadline (boundaries.rs:128-145), and a span holds only instructions whose
   boundaries are before it. A run never goes on from a boundary whose cycles saturate, since `find` leaves it out
   (boundaries.rs:118-123): the cycles `inside` takes off are exact. Where `start` is clamped, the budget is far above
   any block's charge.
4. So the result lies from now to `u64::MAX - 1`, where a value modulo 2^64 is the value: the wrapping operations are
   exact. Today's form gives the same number. A block whose cycles saturate counts the saturated ones in both.

**The net is lost.** Today a negative difference becomes a huge `u64` and, by the saturating addition, mostly
`Instant::MAX`; a cycle before the run's entry would become a plausible earlier instant. Nothing replaces it. It
caught one direction only, a cycle past the end being as plausible today; points 1 to 3 have no state that reaches
it; and a check would be one for the product's own invariant
([coding guidelines](../../architecture/coding-guidelines.md#type-driven-design)). The tests below are the check.

**The stale budget.** During a helper's call, `Context.budget` holds the budget of the run's entry. Its only readers
are the entry stubs, before the code, and `execute`, after it; every exit passes the exit stub, which stores r15
(stubs.rs:50-56). Today's stored value is no "now" either: it lacks the block's max. A later "now" inside a model call
is the access's instant, never this field; an event that moves the deadline, out of the milestone's scope, moves
r15 and `end` together.

## Invariants not enforced by types
- **`access-in-run`**: an access's cycle is from now to `end` at the run's entry. No type carries it: the budget
  is a host register of generated code. Exit: a wrong instant, never memory. Site: in `instant`,
  `// invariant-not-enforced: access-in-run …`, a comment without a check.
  Tests: the extremes, the split and boundary runs.
- **`word-zero-extended`**: rdx holds the word as 64 bits. The call site loads it by a 32-bit `mov`, which clears the
  upper half (Intel SDM 325462, vol. 1 §3.4.1.1); the word is at most `BlockCycles::MAX`, 2^23 - 1, so a
  sign-extending load would give the same value. No type carries it: the call is machine code. Exit: a wrong instant;
  any 64 bits are a valid `u64`. Site: at `call`'s `mov edx`, `// invariant-not-enforced: word-zero-extended …`.
  Tests, unedited: the two byte tests of block.rs:1628 and :1676 (`ba imm32`) and `assert_access`
  (translate/tests.rs:739) show another encoding. This draft's `mov rdx, imm32` in its place failed all three, as
  bytes, and no instant.

## Tests that decide "done"
Each instant is worked out from the test's costs. The results below are this draft's, of the engine's unit tests on the
study's patch of the three changes; the author repeats each mutation on the final code and reports which test fails.

| Test | File | Mutations that fail it |
|---|---|---|
| New, the extremes: 1 Hz, 3 200 Hz, 160 MHz, 10^12 Hz; starts around 0, 2^63, the last edge, and `u64::MAX`; slices of 1, 3, 200, and to the line's end; every class costs 1 cycle | instants.rs | alone in failing: `end` from the deadline without the clamp; `end` set once in `run_with`. With native.rs's test: 0 in place of `Instant::MAX`; `edge` without its overflow check (`sim`'s tests too) |
| Existing, a run split at every cycle, a run entered at a boundary | instants.rs, unedited | `end` kept from an earlier entry; `end` less `charged`; a negative budget clamped or added with saturation |
| Existing, the whole run, the `STM`, the saturated block; helper.rs's instants | unedited | `end` one later; the context's budget in place of r15; the word ignored |
| Existing, changed: `an_access_is_at_the_edge_of_its_cycle_…` (feature 3's) | native.rs:631-643 | the same 57 periods and `Instant::MAX`, from `end`; plus the last edge, and a negative budget. Fails by: 0 in place of `Instant::MAX`; no overflow check; the sum with saturation |

- The extremes' program is split by a branch: `MOVS`, `LDR`, `B` past a `BKPT`, `STR`, `MOVS`, `STRH`, `BKPT`, its
  accesses at cycles 1, 4, and 6 from the start. The first exit returns unchained, so the `STR` and the `STRH` lie in a
  second entry. In the run from 0 at 10^12 Hz to the line's end, `start` is clamped at both entries, and `end` moves
  with now; an unclamped `end` is the deadline less 1 at each entry, where setting it once shows nothing.
- The extremes pass on today's code too, in both forms (run at 643969e59, whose `sim` and `sim-engine` are the base's),
  so the test comes first. Its first form, as one test, took 0.28 s of CPU without coverage, near the 300 ms limit, and
  nested too deep for clippy: one test per clock and slice, by `sim_test_support::test_each!`.
- The study's native case (`end` `u64::MAX`, budget -3, word 2, expecting `Instant::MAX`) goes: it breaks
  `access-in-run` and gives instant 0. Budget -2 and word 3 stay.
- `saturating_sub` in place of the last `wrapping_sub` fails no test: by `access-in-run` the two are equal.
- Other authors' test: as in features 3 to 8, the author drafts its edit, uncommitted; the lead commits it.
- The oracle tests hold the stored cycles, the ISA vectors, and 5a's firmware at every slicing; the allocation tests
  pass unedited.

## Speed
Host instructions saved per access, measured on the base with this draft's three steps, the typed `end` and `align(16)`
from B1 on, in one source directory; `bench.py`'s `measure_all` on all 55 benchmarks, the accesses from `split.py`.
CoreMark / `embench-statemate` / `membench-arrays-dot` / `membench-registers-poll-short`, 807 554 / 954 517 / 215 249 /
1 060 801 accesses; each row includes those above it:

| Step | Saved per access | Windows of the four, M | The 55 in sum |
|---|---:|---:|---:|
| base | | 96.51 / 107.53 / 45.62 / 145.32 | |
| B1 | 4.0 / 4.0 / 3.8 / 4.0 | 93.28 / 103.72 / 44.79 / 141.08 | -3.18 % |
| and B2 | 5.0 / 5.0 / 4.8 / 5.0 | 92.48 / 102.76 / 44.58 / 140.02 | -3.98 % |
| and W | 6.0 / 6.0 / 5.8 / 6.0 | 91.67 / 101.81 / 44.36 / 138.96 | -4.77 % |

The base is `bench/numbers.toml`'s numbers exactly. At each step `generated` is equal on all 55, the table at offset
96, every window is lower (after W by 2.00 %, `membench-arrays-biquad`, to 5.50 %, `embench-nsichneu`), and no
guest cycle changes. `split.py`, its native.rs ranges moved to the draft's lines, leaves at most 2.01 % unattributed on
the four; the instant falls from 9.0 to 5.0 per access, the call by 1.0.

Target: the last row within 0.1 per access on each, every window lower, `generated` equal, and no guest cycle changed.
A step more than 0.1 short goes to the lead before the next
([principles](../../architecture/principles.md#measured-not-assumed)).

## Steps
Commits in the author's worktree, which the lead squashes: the extremes test, on today's code; B1 with `align(16)`,
its offset check, and native.rs's test; B2; W with its docs; `split.py`, concept.md, `bench/numbers.toml`. Each from
B1 on is measured on the four benchmarks.

## Risks
- The fields between `end` and the table drop by 8: no displacement of the code changes its length (`generated` is
  equal, [Speed](#speed)).
- Fat LTO may allot registers otherwise than in this draft: the targets per step show it.

## Mechanisms added, each with what it replaces
`Context.end`: `Context.cycle` and `.start`. The helper's budget parameter in `instant`: the stored budget.

## What it deletes
`Context.cycle` and `Context.start`; the helper's store of the budget; `instant`'s saturating sum and its comment on a
negative difference; the word's zero-extension in the helper.

## Decisions
- B1, B2, and W; not B3, B4; no lazy instant here (the human, 2026-12-03). Why: 6.0 host instructions an access without
  anything new in `sim::time`; a lazy instant belongs where a target asks for it, feature 10.
- The lost net is accepted (the human, 2026-12-03): a cycle before the run's entry would give a plausible earlier
  instant; the argument and the tests are the check. No run-time check and no debug assertion, which the coding
  guidelines rule out for the product's own invariants.
- `Entry` is `#[repr(C, align(16))]` (the lead, 2026-12-03): the table stays at offset 96 for 8 bytes of padding and no
  instruction.

## Changes after the design read
The lead accepted every finding (2026-12-03); each rewrites the section it names:
- The extremes' program has a branch, for a second entry of a clamped run, and the mutation "`end` set once in
  `run_with`"; which mutations the extremes alone fail ([Tests](#tests-that-decide-done)).
- `align(16)` in B1, with its check, and the text of the moved table gone ([What changes](#what-changes),
  [Risks](#risks)).
- The base, the cited lines, and the numbers at the rebased tip, and the target `generated` equal and Rust lower
  ([Speed](#speed)).
- The two sites' comments, the word below 2^23, and the tests that show another encoding
  ([Invariants](#invariants-not-enforced-by-types)).
- `has_time`'s callers, the negative budget at a side exit, and the boundaries left out
  ([Why the cycle is right](#why-the-cycle-is-right)).
- The sentences that go and those that stay ([What changes](#what-changes)).

## Commits not kept
The commits this note names that neither main nor memory-access holds (eeb8c3801, 1aa3b4289 and 643969e59) were
prototypes, spikes, baselines, or states before a rebase; they weren't kept, and the numbers here stand.
